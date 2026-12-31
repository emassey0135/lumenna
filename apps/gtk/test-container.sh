#!/usr/bin/env bash
# The GTK app's UI tests on a Mac, in a throwaway Linux container of OrbStack's (or Docker's):
# built there, then each test file in a headless session of its own, all at once.
#
#   apps/gtk/test-container.sh                    everything
#   apps/gtk/test-container.sh test_tasks         a file, a class or a test, as unittest names them
#   ORCA=1 apps/gtk/test-container.sh test_tasks  with Orca running too
#
# This checkout is mounted read-only, uncommitted changes and all; what is built is kept in two
# volumes (lumenna-gtk-target, lumenna-cargo), and each file's log in target/gtk-container. Ubuntu
# 26.04, for GTK 4.22 (a tree item's place is told only from then), and because Arch, which CI
# runs these on, has no image for ARM.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
image=lumenna-gtk-tests
logs=$root/target/gtk-container
rm -rf "$logs"
mkdir -p "$logs"

# The portal, since GTK opens an address through it wherever there is one, as on CI and most desktops.
# Ubuntu's language packs leave out GNOME's en_US catalogue, whose 12-hour clock a test reads.
docker build --quiet --tag "$image" - > /dev/null <<'IMAGE'
FROM ubuntu:26.04
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl pkg-config libgtk-4-dev libadwaita-1-dev \
    mutter dbus dbus-x11 at-spi2-core gir1.2-atspi-2.0 gir1.2-gtk-4.0 python3-gi \
    gsettings-desktop-schemas fonts-dejavu-core orca speech-dispatcher locales gettext \
    xdg-desktop-portal xdg-desktop-portal-gtk evolution-data-server \
  && locale-gen en_US.UTF-8 \
  && mkdir -p /usr/share/locale/en_US/LC_MESSAGES \
  && printf "msgid \"'24h'\"\nmsgstr \"'12h'\"\n" \
    | msgfmt -o /usr/share/locale/en_US/LC_MESSAGES/gsettings-desktop-schemas.mo - \
  && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
IMAGE

# At the path it has here. Two checkouts share what they depend on; their own crates are built again for
# whichever is built next, since cargo takes one's for the other's wherever its files are the older.
exec docker run --rm --init --shm-size 1g \
  --volume "$root:$root:ro" --volume "$logs:/logs" \
  --volume lumenna-gtk-target:/target --volume lumenna-cargo:/opt/cargo/registry \
  --env CARGO_TARGET_DIR=/target --env PYTHONDONTWRITEBYTECODE=1 --env ORCA="${ORCA:-}" \
  --workdir "$root/apps/gtk/tests/ui" "$image" bash -c '
set -uo pipefail
# Copied out while no other run is building: a run in another checkout builds to the same place.
flock /target/.lumenna-lock sh -c "
  if [ \"\$(cat /target/.lumenna-checkout 2> /dev/null)\" != \"'"$root"'\" ]; then
    cargo clean --quiet --workspace --manifest-path ../../../../Cargo.toml && echo \"'"$root"'\" > /target/.lumenna-checkout
  fi &&
  cargo build --locked --quiet --manifest-path ../../../../Cargo.toml -p lumenna-gtk -p lumenna-cli &&
  cp /target/debug/lumenna-gtk /target/debug/lum /tmp/" || exit 1
export LUMENNA_GTK=/tmp/lumenna-gtk LUM=/tmp/lum
[ $# -gt 0 ] || set -- $(ls test_*.py | sed "s/\.py$//")
names=("$@")
for name in "${names[@]}"; do
  ./headless.sh python3 -m unittest -v "$name" > "/logs/$name.log" 2>&1 &
  running[$!]=$name
done
failed=0
for process in "${!running[@]}"; do
  name=${running[$process]}
  if wait "$process"; then
    echo "ok     $name: $(grep -E "^Ran " "/logs/$name.log" | tail -1)"
  else
    failed=1
    echo "FAILED $name: $(grep -E "^Ran " "/logs/$name.log" | tail -1)"
    sed -n "/^======/,\$p" "/logs/$name.log"
  fi
done
exit $failed
' tests "$@"
