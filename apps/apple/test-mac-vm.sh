#!/usr/bin/env bash
# The Mac app's UI tests in a throwaway macOS VM, built here first: run on the Mac in use they
# take its keyboard and what is in front. No window, no sound, and the VM is deleted after.
#
#   apps/apple/test-mac-vm.sh              everything
#   apps/apple/test-mac-vm.sh -only-testing:LumennaMacUITests/LumennaMacUITests/testX
#
# Needs Tart and the tart-xcode-runner plugin (github.com/novotnyllc/tart-xcode-runner), whose
# script is found in Claude Code's plugins or named by $TART_RUNNER, and its base image,
# `tart-xcui-base`. The result bundle's path is printed as `results:`.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
runner=${TART_RUNNER:-$(ls -d "$HOME"/.claude/plugins/cache/novotnyllc/tart-xcode-runner/*/skills/tart-xcode-runner/references/tart-runner 2> /dev/null | sort -V | tail -1 || true)}
[ -x "$runner" ] || { echo "error: no tart-runner; install the tart-xcode-runner plugin or set TART_RUNNER" >&2; exit 1; }

# Signed ad hoc: the VM has no identity, and an unsigned runner hangs before it connects.
xcodegen > /dev/null
build=$PWD/build/mac-vm
mkdir -p "$build"
if ! xcodebuild -project Lumenna.xcodeproj -scheme LumennaMac -destination 'platform=macOS' \
  -derivedDataPath "$build" CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= \
  PROVISIONING_PROFILE_SPECIFIER= build-for-testing > "$build/build.log" 2>&1; then
  grep -E 'error:' "$build/build.log" >&2 || tail -20 "$build/build.log" >&2
  exit 1
fi
(cd "$root" && cargo build --quiet -p lumenna-cli --bin lum)

# What the VM is given: the products, `lum`, and what to run. It copies them to its own disk.
payload=$(mktemp -d)
trap 'rm -rf "$payload"' EXIT
cp -Rc "$build/Build/Products" "$payload/Products"
cp -c "$root/target/debug/lum" "$payload/lum"
cat > "$payload/run.sh" <<'GUEST'
#!/bin/zsh
# $1 is the checkout the tests were built in: they look for `lum` there, by the path compiled in.
set -eu
debug=$1/target/debug; shift
# The image's own password, for a VM nothing outside it can reach.
print admin | sudo -S mkdir -p "$debug" 2> /dev/null
print admin | sudo -S cp lum "$debug/lum" 2> /dev/null
"$debug/lum" --version
# The other device of the pairing test. The runner is sandboxed and so is all it starts, which then
# cannot listen, so `lum` waits from here once the test names a store, taking its answers from a file. It
# holds none of this shell's output, which the VM would stay up for.
pairing=$HOME/Library/Containers/dev.emassey0135.lumenna.mac.uitests.xctrunner/Data/tmp/pairing
(
  until [ -s "$pairing/store" ]; do sleep 1; done
  tail -n +1 -f "$pairing/answers" | "$debug/lum" --profile "$(cat "$pairing/store")" pair --wait --local-only 2> "$pairing/said"
) < /dev/null > /dev/null 2>&1 &
export TEST_RUNNER_PAIRS=1
# Lumenna in the share menus, turned on as System Settings does: the sandboxed runner cannot.
pluginkit -a "$PWD"/Products/Debug/Lumenna.app/Contents/PlugIns/LumennaShareMac.appex
pluginkit -e use -i dev.emassey0135.lumenna.share
pluginkit -m -v -p com.apple.share-services -i dev.emassey0135.lumenna.share
export TEST_RUNNER_SHARES=1
# This VM's calendars, contacts and reminders, which nobody's are: the tests make what they read. The tests
# inside the app are allowed them, as System Settings would; the UI test takes that back, is asked, and allows it.
export TEST_RUNNER_DEVICE_DATA=1
# Where they are kept is another place in each macOS, so the service that keeps them says.
print admin | sudo -S true 2> /dev/null
allowed=$(sudo lsof -a -p "$(pgrep -x -U "$USER" tccd | head -1)" -Fn 2> /dev/null | sed -n 's/^n\(.*\/TCC\.db\)$/\1/p' | head -1)
for data in Calendar Reminders AddressBook; do
  sudo sqlite3 "$allowed" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version) VALUES ('kTCCService$data', 'dev.emassey0135.lumenna', 0, 2, 2, 1)"
done
killall tccd 2> /dev/null || true
xcodebuild test-without-building -xctestrun Products/*.xctestrun -destination 'platform=macOS' \
  -collect-test-diagnostics never -resultBundlePath "$TART_ARTIFACTS/Result.xcresult" \
  -test-timeouts-enabled YES -default-test-execution-time-allowance 180 \
  -maximum-test-execution-time-allowance 300 "$@" && ended=0 || ended=$?
cp ~/Library/Logs/DiagnosticReports/*.ips "$TART_ARTIFACTS" 2> /dev/null || true
log show --last 5m --predicate 'process CONTAINS "Lumenna" OR eventMessage CONTAINS "lumenna:"' --style compact > "$TART_ARTIFACTS/system.log" 2>&1 || true
exit $ended
GUEST
chmod +x "$payload/run.sh"

# Its whole log is in the results; here, how each test went and what a failure said.
log=$build/test.log
status=0
"$runner" run --repo "$payload" -- ./run.sh "$root" "$@" > "$log" 2>&1 || status=$?
grep -E "^(results|xcresult|error):|^Test Case .*(passed|failed|skipped)|Executed [0-9]+ test" "$log" || tail -20 "$log"
awk '/\.swift:[0-9]+: error: /{p=1} p&&/^ +t =|^[0-9]{4}-|^Test Case/{p=0} p' "$log"
exit "$status"
