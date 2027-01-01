#!/usr/bin/env bash
# Take pictures of the iPhone or iPad app in an installed simulator.
# Usage: ios.sh <iPhone|iPad> <folder for the pictures> <look>...
# A look is first-launch, or a language and a theme, as ja-dark.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
kind="$1"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
shift 2
cd "$here/../.."
device="$(xcrun simctl list devices available --json | python3 -c '
import json, sys
devices = json.load(sys.stdin)["devices"]
print(next(d["udid"] for os, group in devices.items() if ".iOS-" in os
           for d in group if d["name"].startswith(sys.argv[1])))
' "$kind")"
xcrun simctl list devices available | grep -F "$device"
xcrun simctl boot "$device" || true
xcrun simctl bootstatus "$device" -b > /dev/null
build() {
    xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug \
        -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO "$@"
}
build -quiet build-for-testing
app="$(build -showBuildSettings 2>/dev/null | awk -F' = ' '$1 ~ /^ *BUILT_PRODUCTS_DIR$/ { print $2; exit }')/Sanukite.app"
failed=0
tour() {
    local look="$1" tour limit result=0
    xcrun simctl uninstall "$device" app.sanukite || true
    xcrun simctl install "$device" "$app"
    if [[ "$look" != first-launch ]]; then
        local data
        data="$(xcrun simctl get_app_container "$device" app.sanukite data)"
        sh "$here/vault.sh" "$data/Library/Application Support/Sanukite/Vaults/研究ノート"
    fi
    TEST_RUNNER_SANUKITE_SCREENS="$out" TEST_RUNNER_SANUKITE_LOOK="$look" \
        build -only-testing:SanukiteUITests/ScreensTests test-without-building > "$out/$kind-$look.log" 2>&1 &
    tour=$!
    # A tour takes about five minutes. One that stops must not take the time of the others.
    ( sleep 600; echo "Stopped the look $look after 10 minutes"; kill "$tour" ) &
    limit=$!
    wait "$tour" || result=1
    kill "$limit" 2>/dev/null || true
    grep -E '^(Step|No button|Test Case)|error:|EXECUTE' "$out/$kind-$look.log" || true
    return "$result"
}
failed=0
for look in "$@"; do
    # The simulator stops to answer now and then, with every version of the app. These are pictures and no test.
    tour "$look" || { echo "Once more: $look"; tour "$look"; } || failed=1
done
ls "$out"
exit "$failed"
