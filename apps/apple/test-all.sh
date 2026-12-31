#!/usr/bin/env bash
# Every iOS UI test on a Pro-sized iPhone, the small "e" and an iPad at once, built once:
# what CI runs as three jobs, here as one xcodebuild. Each device's tests also share out
# over clones of it. Diagnostics collection is off: on a failure it held xcodebuild for ten
# minutes before reporting. A test is stopped after three minutes: one waiting forever held
# a whole run. Results go to $RESULTS (default /tmp/lumenna-ios.xcresult).
#
#   apps/apple/test-all.sh                 everything
#   apps/apple/test-all.sh -only-testing:LumennaUITests/SidebarUITests
set -euo pipefail
cd "$(dirname "$0")"
[ -d Lumenna.xcodeproj ] || xcodegen

newest() { xcrun simctl list devices available | grep -E "$1" | tail -1 | grep -oE '[0-9A-F]{8}-([0-9A-F]{4}-){3}[0-9A-F]{12}'; }
iphone=$(newest '^\s+iPhone [0-9]+ Pro \(')
ipad=$(newest '^\s+iPad Pro 11-inch')
# The smallest phone Xcode lists, where large text breaks layouts first. Xcode 27.2's newest iOS
# refused an SE ("Incompatible device").
small=$(newest '^\s+iPhone [0-9]+e \(')

# What the tests of this device's own calendars, contacts and reminders make and read
# (DeviceDataTests), which they skip where nobody was asked. The clones tests share out over are
# made of these devices, and keep it.
for device in "$iphone" "$small" "$ipad"; do
  xcrun simctl bootstatus "$device" -b >/dev/null
  for data in calendar reminders contacts; do
    xcrun simctl privacy "$device" grant "$data" dev.emassey0135.lumenna
  done
done

results=${RESULTS:-/tmp/lumenna-ios.xcresult}
rm -rf "$results"
xcodebuild -project Lumenna.xcodeproj -scheme Lumenna \
  -destination "platform=iOS Simulator,id=$iphone" \
  -destination "platform=iOS Simulator,id=$small" \
  -destination "platform=iOS Simulator,id=$ipad" \
  -maximum-concurrent-test-simulator-destinations 3 \
  -parallel-testing-enabled YES -parallel-testing-worker-count "${WORKERS:-2}" \
  -collect-test-diagnostics never -resultBundlePath "$results" \
  -test-timeouts-enabled YES -default-test-execution-time-allowance 180 -maximum-test-execution-time-allowance 300 \
  test "$@"
