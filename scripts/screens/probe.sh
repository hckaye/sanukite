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
reports="$HOME/Library/Logs/DiagnosticReports"
watch() {
    while sleep 2; do
        for t in "$out"/tapped-*; do
            [ -e "$t" ] || continue
            n="${t##*/tapped-}"
            [ -e "$out/answers-$n" ] && continue
            [ -e "$out/killed-tour" ] && continue
            age=$(( $(date +%s) - $(stat -f %m "$t") ))
            if [ "$age" -gt 30 ]; then
                p="$(pgrep -f 'Sanukite\.app/Sanukite' | head -n 1)" || continue
                echo "hung in round $n: $(ps -o %cpu=,time=,state= -p "$p")" >> "$out/busy.log"
                sample "$p" 2 -file "$out/sample.txt" > /dev/null 2>&1 &
                sampler=$!
                ( sleep 60; kill "$sampler" ) 2>/dev/null &
                wait "$sampler"
                kill -ABRT "$p"
                sleep 45
                touch "$out/killed-tour"
            fi
        done
    done
}
watch & watcher=$!
report() {
    python3 - "$reports" <<'P'
import glob, json, os, sys
for path in sorted(glob.glob(sys.argv[1] + "/Sanukite-*.ips"), key=os.path.getmtime)[-1:]:
    r = json.loads(open(path).read().split("\n", 1)[1])
    images = r["usedImages"]
    print("===", os.path.basename(path), r.get("termination"))
    for n, t in enumerate(r["threads"]):
        if n > 10: break
        print("--- thread", n, t.get("name") or t.get("queue"))
        for f in t["frames"][: 200 if n == 0 else 14]:
            print("  ", images[f["imageIndex"]].get("name"), f.get("symbol"), f.get("sourceFile") or "", f.get("sourceLine") or "")
P
}
found=0
for round in 1 2; do
    [ "$found" -ge 1 ] && break
    rm -f "$out"/iphone-*.png "$out"/tapped-* "$out"/answers-* "$out"/killed-*
    xcrun simctl uninstall "$device" app.sanukite || true
    xcrun simctl install "$device" "$app"
    data="$(xcrun simctl get_app_container "$device" app.sanukite data)"
    sh "$here/vault.sh" "$data/Library/Application Support/Sanukite/Vaults/研究ノート"
    TEST_RUNNER_SANUKITE_SCREENS="$out" TEST_RUNNER_SANUKITE_LOOK=ja-light build -only-testing:SanukiteUITests/ProbeTests/testLoop test-without-building > "$out/probe.log" 2>&1 &
    tour=$!
    touch "$out/going"
    for i in $(seq 1 260); do
        sleep 5
        kill -0 "$tour" 2>/dev/null || break
        if [ -e "$out/killed-tour" ]; then sleep 20; break; fi
    done
    rm -f "$out/going"
    kill "$tour" 2>/dev/null; wait "$tour" 2>/dev/null
    echo "round $round"
    grep -E '^(Step|Probe|No button|Test Case)|error:|EXECUTE' "$out/probe.log" | tail -n 6
    ls -t "$out"/iphone-*.png | head -n 1
    if [ -e "$out/killed-tour" ]; then found=$((found + 1)); tail -n 1 "$out/busy.log"; report; echo "=== sample"; grep -v "^$" "$out/sample.txt" | cut -c1-240 | head -n 420; xcrun simctl shutdown "$device"; xcrun simctl boot "$device"; xcrun simctl bootstatus "$device" -b > /dev/null; fi
done
kill "$watcher"
exit 0
