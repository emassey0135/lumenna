#!/bin/bash
# Builds Lumenna's Rust core for an Apple platform and regenerates its Swift bindings: the
# Crux app's and its device's, through BoltFFI, compiled into the LumennaApp framework.
#
#   apps/apple/build-core.sh [iphonesimulator|iphoneos|macosx|watchsimulator|watchos] [Debug|Release]
#
# Xcode runs this before every build, passing nothing: it reads PLATFORM_NAME and
# CONFIGURATION from Xcode's environment. Cargo does nothing when nothing changed, so an
# unchanged core costs a second or two.
#
# Cargo runs in a clean environment. Xcode exports SDKROOT, deployment targets and linker
# variables for the app's platform, and Cargo's build scripts — which compile for the Mac —
# pick them up and fail in confusing ways.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PLATFORM="${1:-${PLATFORM_NAME:-iphonesimulator}}"
CONFIGURATION="${2:-${CONFIGURATION:-Debug}}"

# What Lumenna is, as Cargo.toml says it now (metadata.sh). Xcode read the version and name from
# Generated/Metadata.xcconfig as the build began, so a build begun before Cargo.toml changed
# would say the old ones: it stops, the file written again for the next build.
"$ROOT/apps/apple/metadata.sh"
if [ -n "${MARKETING_VERSION:-}" ]; then
  said="$(sed -n 's/^MARKETING_VERSION = //p' "$ROOT/apps/apple/Generated/Metadata.xcconfig")|$(sed -n 's/^LUMENNA_NAME = //p' "$ROOT/apps/apple/Generated/Metadata.xcconfig")"
  if [ "$said" != "$MARKETING_VERSION|${LUMENNA_NAME:-}" ]; then
    echo "error: Cargo.toml now says ${said/|/ and }, which this build began without; build again" >&2
    exit 1
  fi
fi

# The Mac app and the watch's are built for every architecture Xcode asks for (ARCHS: for a
# release Apple silicon and Intel, and 64-bit watches and 32-bit; for a debug build the Mac's
# own, and 64-bit watches) and the libraries joined into one.
ARCHS="${ARCHS:-arm64}"
# The watch's core has no network of its own: watchOS allows no sockets outside an audio
# session, so it syncs through its iPhone (crates/host/src/link.rs), and Iroh is left out.
#
# The library is crates/ffi's: the Crux app and the device beside it, with the command
# surface the Mac serves while it holds the device's endpoint.
FEATURES=(--features rpc)
WATCH=
GENERATED="$ROOT/apps/apple/Generated"
case "$PLATFORM" in
  watchsimulator|watchos) FEATURES=(--no-default-features); WATCH=1; GENERATED="$ROOT/apps/apple/Generated/Watch" ;;
esac
case "$PLATFORM" in
  iphonesimulator) TARGETS=aarch64-apple-ios-sim ;;
  iphoneos) TARGETS=aarch64-apple-ios ;;
  watchsimulator) TARGETS=aarch64-apple-watchos-sim ;;
  watchos)
    TARGETS=
    for arch in $ARCHS; do
      case "$arch" in
        arm64) TARGETS="$TARGETS aarch64-apple-watchos" ;;
        # The watches watchOS 26 is the last for (Series 6 to 8, the second SE, the first Ultra).
        arm64_32) TARGETS="$TARGETS arm64_32-apple-watchos" ;;
        *) echo "error: no Rust target for the watch architecture $arch" >&2; exit 1 ;;
      esac
    done
    ;;
  # Named rather than left to the host build, so the Mac app's library is built against
  # its deployment target.
  macosx)
    TARGETS=
    for arch in $ARCHS; do
      case "$arch" in
        arm64) TARGETS="$TARGETS aarch64-apple-darwin" ;;
        x86_64) TARGETS="$TARGETS x86_64-apple-darwin" ;;
        *) echo "error: no Rust target for the Mac architecture $arch" >&2; exit 1 ;;
      esac
    done
    ;;
  *) echo "error: no Rust target for platform $PLATFORM" >&2; exit 1 ;;
esac
case "$CONFIGURATION" in
  Release|AppStore) PROFILE_FLAG=--release; PROFILE=release ;;
  *) PROFILE_FLAG=; PROFILE=debug ;;
esac

DEVELOPER="${DEVELOPER_DIR:-$(xcode-select -p)}"
# The cargo the caller's PATH finds, kept through the clean environment: Homebrew's rustup puts
# its cargo in /opt/homebrew/opt/rustup/bin, never linked into /opt/homebrew/bin, and a machine
# with it has none in ~/.cargo/bin.
# BoltFFI's the same way: wherever `cargo install` or the machine put it.
FOUND_CARGO="$(command -v cargo 2>/dev/null || true)"
FOUND_BOLTFFI="$(command -v boltffi 2>/dev/null || true)"
CARGO_PATH="${FOUND_CARGO:+$(dirname "$FOUND_CARGO"):}${FOUND_BOLTFFI:+$(dirname "$FOUND_BOLTFFI"):}$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin"
# The deployment targets are project.yml's, which Xcode hands this script; the numbers here are
# only for a run by hand, outside Xcode. Cargo's own profile settings go through too
# (CARGO_PROFILE_RELEASE_LTO): CI's say how fast to build.
PROFILE_SETTINGS=()
while IFS= read -r setting; do PROFILE_SETTINGS+=("$setting"); done < <(env | grep '^CARGO_PROFILE_' || true)
clean() {
  env -i HOME="$HOME" USER="${USER:-}" ${PROFILE_SETTINGS[@]+"${PROFILE_SETTINGS[@]}"} \
    PATH="$CARGO_PATH" \
    DEVELOPER_DIR="$DEVELOPER" IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}" \
    MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}" \
    WATCHOS_DEPLOYMENT_TARGET="${WATCHOS_DEPLOYMENT_TARGET:-26.0}" \
    "$@"
}
cargo() { clean cargo "$@"; }

# Rust ships no standard library for the 32-bit watches (a tier 3 target), so theirs is built from
# its source, which only nightly does: `nightly`, or the one LUMENNA_NIGHTLY names (release.yml's).
# Looked for before anything is built, and never installed from here: rustup would fetch a missing
# toolchain by itself, in the middle of Xcode's build and without the source.
NIGHTLY="${LUMENNA_NIGHTLY:-nightly}"
case "$TARGETS" in
  *arm64_32*)
    SYSROOT="$(clean env RUSTUP_AUTO_INSTALL=0 rustc "+$NIGHTLY" --print sysroot 2>/dev/null || true)"
    if [ -z "$SYSROOT" ] || [ ! -d "$SYSROOT/lib/rustlib/src/rust/library" ]; then
      echo "error: the 32-bit Apple Watches' core needs Rust's $NIGHTLY toolchain with its source: rustup toolchain install $NIGHTLY --component rust-src. To build for 64-bit watches alone, give xcodebuild EXCLUDED_ARCHS=arm64_32" >&2
      exit 1
    fi
    ;;
esac

cd "$ROOT"
# The static library alone: crates/ffi is an rlib too, for the Rust apps, and rustc builds an
# artifact made beside an rlib without whole-program optimization. Built alone, the Mac's core
# was 34.5 MB an architecture rather than 186 MB, and the framework a third smaller.
for target in $TARGETS; do
  case "$target" in
    arm64_32-*) cargo "+$NIGHTLY" rustc -Zbuild-std=std -p lumenna-ffi --lib --crate-type staticlib $PROFILE_FLAG "${FEATURES[@]}" --target "$target" ;;
    *) cargo rustc -p lumenna-ffi --lib --crate-type staticlib $PROFILE_FLAG "${FEATURES[@]}" --target "$target" ;;
  esac
done
case "$PLATFORM" in
  macosx) UNIVERSAL="$ROOT/target/universal-apple-darwin/$PROFILE" ;;
  watchos) UNIVERSAL="$ROOT/target/universal-apple-watchos/$PROFILE" ;;
  *) UNIVERSAL= ;;
esac
if [ -n "$UNIVERSAL" ]; then
  # One library for every architecture asked for, where the target links it from.
  mkdir -p "$UNIVERSAL"
  LIBS=()
  for target in $TARGETS; do LIBS+=("$ROOT/target/$target/$PROFILE/liblumenna_ffi.a"); done
  lipo -create "${LIBS[@]}" -output "$UNIVERSAL/liblumenna_ffi.a"
fi
if [ "$PLATFORM" = macosx ]; then
  # `lum`, for every architecture asked for too, which the direct download carries in
  # Contents/MacOS: one program on the Mac for the command line, a cask's link and a Claude
  # Desktop extension to run, updated with the app and signed with it (project.yml's Put lum in
  # the app). The App Store edition carries none.
  if [ "${LUMENNA_EDITION:-direct}" != appstore ]; then
    for target in $TARGETS; do
      cargo build -p lumenna-cli --bin lum $PROFILE_FLAG --target "$target"
    done
    BINS=()
    for target in $TARGETS; do BINS+=("$ROOT/target/$target/$PROFILE/lum"); done
    mkdir -p "$GENERATED/Mac"
    lipo -create "${BINS[@]}" -output "$GENERATED/Mac/lum"
  fi
fi

# The watch's bindings are made in a target directory of their own, so the two do not undo
# each other.
HOST_TARGET="$ROOT/target"
[ -n "$WATCH" ] && HOST_TARGET="$ROOT/target/watch-host"

# The Crux app's Swift, generated by BoltFFI from crates/ffi's own source, with the same
# features as the library (the watch's without the network), and its C half as the module
# LumennaAppFFI (crates/ffi/boltffi.toml), found through the map beside its header.
# The target directory is given as the environment, since BoltFFI passes its cargo arguments to
# `cargo metadata` too, which takes no target directory.
boltffi() {
  env -i HOME="$HOME" USER="${USER:-}" \
    PATH="$CARGO_PATH" DEVELOPER_DIR="$DEVELOPER" \
    CARGO_TARGET_DIR="$HOST_TARGET" boltffi "$@"
}
APP_GENERATED="$GENERATED/App"
mkdir -p "$APP_GENERATED/include"
# With the command surface the Mac serves (`App.serveCommands`), whose Swift the phone shares;
# the watch's has no network at all.
APP_FEATURES=(--cargo-arg=--features=rpc)
[ -n "$WATCH" ] && APP_FEATURES=(--cargo-arg=--no-default-features)
# Afresh each time, so a file it no longer writes (the crate's old name's) does not stay; but put
# in place only when it differs, so an unchanged core does not have Xcode compile the framework's
# Swift again.
FRESH="$APP_GENERATED/swift.fresh"
rm -rf "$FRESH"
(cd "$ROOT/crates/ffi" && boltffi generate swift -q -o "$FRESH" ${APP_FEATURES[@]+"${APP_FEATURES[@]}"})
if diff -rq "$FRESH" "$APP_GENERATED/swift" >/dev/null 2>&1; then
  rm -rf "$FRESH"
else
  rm -rf "$APP_GENERATED/swift"
  mv "$FRESH" "$APP_GENERATED/swift"
  cp "$APP_GENERATED/swift/boltffi.h" "$APP_GENERATED/include/"
fi
MAP='module LumennaAppFFI {
    header "boltffi.h"
    export *
}'
# Rewritten only when it differs, for the same reason.
if [ "$(cat "$APP_GENERATED/include/module.modulemap" 2>/dev/null)" != "$MAP" ]; then
  printf '%s\n' "$MAP" > "$APP_GENERATED/include/module.modulemap"
fi

