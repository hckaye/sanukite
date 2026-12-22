#!/usr/bin/env bash
# Launch the Mac app that the job built and wait for its window and its first Vault.
# The app keeps its state in the home folder, so this runs on a disposable runner only.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]] ||
    { echo 'Requires a disposable GitHub-hosted runner'; exit 1; }
products="$(xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-Mac -configuration Debug \
    -showBuildSettings | awk -F' = ' '$1 ~ /^ *BUILT_PRODUCTS_DIR$/ { print $2; exit }')"
app="$products/Sanukite.app"
test -x "$app/Contents/MacOS/Sanukite"
test -x "$app/Contents/MacOS/sanukite-plugin"
support="$HOME/Library/Application Support/Sanukite"
# The Rust core keeps the state of each Vault here, for the app and for the command line.
state="$HOME/Library/Application Support/org.Sanukite.Sanukite/vaults"
reports="$HOME/Library/Logs/DiagnosticReports"
[[ ! -e "$support" ]] || { echo 'The home folder already has state of the app'; exit 1; }
work="$(mktemp -d "$RUNNER_TEMP/sanukite-mac.XXXXXXXX")"

# The windows of a process, as the window server lists them for any program.
cat > "$work/windows.swift" <<'SWIFT'
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
let windows = (listed as? [[String: Any]] ?? []).filter {
    ($0[kCGWindowOwnerPID as String] as? Int) == pid && ($0[kCGWindowLayer as String] as? Int) == 0
}
var wide = false
for window in windows {
    let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
    let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
    let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
    print("window \(width) x \(height)")
    if width >= 760 && height >= 480 { wide = true }
}
exit(wide ? 0 : 1)
SWIFT
xcrun swiftc -O "$work/windows.swift" -o "$work/windows"

touch "$work/started"
"$app/Contents/MacOS/Sanukite" > "$work/app.log" 2>&1 &
pid=$!
passed=
cleanup() {
    if [[ -z "$passed" ]]; then
        echo 'Output of the app:'
        tail -n 40 "$work/app.log" || true
        ls -la "$support" "$support/Vaults" "$state" 2>&1 || true
        ls -t "$reports" 2>/dev/null | grep -i sanukite | head -n 3 || true
    fi
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT
await() {
    for _ in {1..120}; do
        if "$@" > /dev/null 2>&1; then return 0; fi
        kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; return 1; }
        sleep 0.5
    done
    echo "Timed out waiting for $*"
    return 1
}
await "$work/windows" "$pid"
"$work/windows" "$pid"
# The app makes a Vault of its own on the first launch and opens it through the Rust core
# it links, which then keeps a folder of state for that Vault.
await test -d "$support/Vaults/メモ"
opened() { [[ -n "$(find "$state" -mindepth 1 -maxdepth 1 -newer "$work/started" 2>/dev/null)" ]]; }
await opened
sleep 10
kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; exit 1; }
"$work/windows" "$pid" > /dev/null
if ls "$reports" 2>/dev/null | grep -qi '^Sanukite'; then echo 'The app left a crash report'; exit 1; fi
passed=1
echo SANUKITE_MAC_LAUNCH_OK
