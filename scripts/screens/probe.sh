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
# When the app does not answer 30 seconds after the tap, it is ended with a report of what it was doing.
watch() {
    while sleep 2; do
        for t in "$out"/tapped-*; do
            [ -e "$t" ] || continue
            n="${t##*/tapped-}"
            [ -e "$out/answers-$n" ] || [ -e "$out/killed-$n" ] && continue
            age=$(( $(date +%s) - $(stat -f %m "$t") ))
            if [ "$age" -gt 30 ]; then
                touch "$out/killed-$n"
                p="$(pgrep -f 'Sanukite\.app/Sanukite' | head -n 1)" || continue
                echo "hung $n: $(ps -o %cpu=,time=,state= -p "$p")" >> "$out/busy.log"
                kill -ABRT "$p"
            fi
        done
    done
}
watch & watcher=$!
for round in 1 2 3 4; do
    rm -f "$out"/tapped-* "$out"/answers-* "$out"/killed-*
    xcrun simctl uninstall "$device" app.sanukite || true
    xcrun simctl install "$device" "$app"
    data="$(xcrun simctl get_app_container "$device" app.sanukite data)"
    sh "$here/vault.sh" "$data/Library/Application Support/Sanukite/Vaults/研究ノート"
    TEST_RUNNER_SANUKITE_SCREENS="$out" TEST_RUNNER_SANUKITE_LOOK=ja-light build -only-testing:SanukiteUITests/ScreensTests test-without-building > "$out/probe.log" 2>&1
    grep -E '^(Step (settings|new|typ|land)|Test Case)|error:|EXECUTE' "$out/probe.log"
done
kill "$watcher"
cat "$out/busy.log"
sleep 15
ls -t "$reports" | head
python3 - "$reports" <<'P'
import glob, json, os, sys
for path in sorted(glob.glob(sys.argv[1] + "/Sanukite-*.ips"), key=os.path.getmtime)[-3:]:
    body = open(path).read().split("\n", 1)[1]
    r = json.loads(body)
    images = r["usedImages"]
    print("===", os.path.basename(path), r.get("termination"))
    for n, t in enumerate(r["threads"]):
        if n and n > 8: break
        print("--- thread", n, t.get("name") or t.get("queue"))
        for f in t["frames"][: 140 if n == 0 else 12]:
            print("  ", images[f["imageIndex"]].get("name"), f.get("symbol"), f.get("sourceFile") or "", f.get("sourceLine") or "")
P
