#!/usr/bin/env bash
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../.."
out="$(mktemp -d)"
device="$(xcrun simctl list devices available --json | python3 -c '
import json, sys
devices = json.load(sys.stdin)["devices"]
print(next(d["udid"] for os, group in devices.items() if ".iOS-" in os for d in group if d["name"].startswith("iPhone")))')"
xcrun simctl boot "$device"; xcrun simctl bootstatus "$device" -b > /dev/null
build() { xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug ONLY_ACTIVE_ARCH=YES ARCHS=arm64 \
    -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO "$@"; }
build -quiet build-for-testing || exit 1
app="$(build -showBuildSettings 2>/dev/null | awk -F' = ' '$1 ~ /^ *BUILT_PRODUCTS_DIR$/ { print $2; exit }')/Sanukite.app"
xcrun simctl install "$device" "$app"
data="$(xcrun simctl get_app_container "$device" app.sanukite data)"
sh "$here/vault.sh" "$data/Library/Application Support/Sanukite/Vaults/研究ノート"
watch() {
    local n=0 busy=0 p
    while sleep 3; do
        p="$(pgrep -f 'Sanukite\.app/Sanukite' | head -n 1)" || { busy=0; continue; }
        if ps -o %cpu= -p "$p" | awk '{ exit !($1 > 80) }'; then busy=$((busy + 1)); else busy=0; fi
        if ((busy == 3)); then n=$((n + 1)); echo "busy $n at $(date)" >> "$out/busy.log"; sample "$p" 2 -file "$out/busy-$n.txt" > /dev/null 2>&1; busy=0; fi
    done
}
watch & watcher=$!
TEST_RUNNER_SANUKITE_SCREENS="$out" TEST_RUNNER_SANUKITE_LOOK=ja-light build -only-testing:SanukiteUITests/ProbeTests test-without-building > "$out/probe.log" 2>&1
kill "$watcher"
grep -E '^(Probe|No button|Test Case)|error:|EXECUTE|hang|Hang' "$out/probe.log"
cat "$out/busy.log"
for f in $(ls "$out"/busy-*.txt | head -n 8); do echo "=== $f"; awk '/^Call graph/ {on=1} on' "$f" | cut -c1-210 | head -n 330; done
