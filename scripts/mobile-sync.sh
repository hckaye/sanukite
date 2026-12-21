#!/usr/bin/env bash
# Run on a hosted runner, using only its loopback interface and disposable test data.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]] ||
    { echo 'Requires a disposable GitHub-hosted runner'; exit 1; }
platform="$1"
case "$platform" in
    Android)
        [[ "$(adb get-serialno)" =~ ^emulator-[0-9]+$ ]] || exit 1
        apk=apps/android/app/build/outputs/apk
        adb install -t "$apk/debug/app-debug.apk"
        adb install -t "$apk/androidTest/debug/app-debug-androidTest.apk"
        ;;
    iOS) [[ "$2" =~ ^[A-Fa-f0-9-]+$ ]] || exit 1 ;;
    *) exit 1 ;;
esac
cargo build --locked -p sanukite --bin sanukite -p sanukite-server --bin sanukite-server

umask 077
work="$(mktemp -d "$RUNNER_TEMP/sanukite-mobile.XXXXXXXX")"
mkdir "$work/notes"
export XDG_DATA_HOME="$work/state"
server=target/debug/sanukite-server
cli=target/debug/sanukite
cleanup() {
    if [[ -n "${pid:-}" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi
    if [[ "$platform" == Android ]]; then adb reverse --remove tcp:47173 || true; fi
    if [[ -n "${staged:-}" ]]; then rm -f -- "$staged"; fi
    rm -rf -- "$work"
}
trap cleanup EXIT
"$server" --data "$work/server" --bind 127.0.0.1 --port 47173 --auth qr,pin --show-invite > "$work/first" &
pid=$!
for _ in {1..100}; do
    if grep -q '^sanukite://pair' "$work/first"; then break; fi
    kill -0 "$pid"
    sleep 0.1
done
export TEST_VAULT="$work/notes"
printf '讃岐 🌸\r\n' > "$TEST_VAULT/旅.md"
grep '^sanukite://pair' "$work/first" |
    jq -Rc '{op:"pair",root:env.TEST_VAULT,device:env.RUNNER_OS,invite:.}' |
    "$cli" call | jq -ec '{op:"sync",root:env.TEST_VAULT,credentials:.data.credentials} | select(.credentials)' > "$work/sync"
sync_host() {
    "$cli" call < "$work/sync" | jq -e --argjson expected "${1:-0}" '.ok and .data.conflicts == $expected' > /dev/null
}
sync_host
# Leave a local edit unsent while the mobile client edits the same original line.
printf 'PC で更新 🌸\r\n' > "$TEST_VAULT/旅.md"
invite() { "$server" --data "$work/server" --show-invite pair --method qr; }
# Keep invitations out of argv, build artifacts and test reports.
if [[ "$platform" == Android ]]; then
    adb reverse tcp:47173 tcp:47173
    invite | adb shell -T 'run-as app.sanukite sh -c "mkdir -p files && cat > files/test-invite"'
    adb shell am instrument -w -e sanukiteSync true app.sanukite.test/androidx.test.runner.AndroidJUnitRunner |
        tee "$work/results"
    grep -Eq '^OK \([1-9][0-9]* tests?\)' "$work/results"
    micros=$(adb shell -T 'run-as app.sanukite cat files/markdown-list-micros')
    [[ "$micros" =~ ^[0-9]+$ ]]
    echo "Sanukite markdown-list first bundled command $micros us"
else
    staged="$PWD/apps/apple/generated/test-invite"
    invite > "$staged"
    xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS -configuration Debug \
        -destination "platform=iOS Simulator,id=$2" -parallel-testing-enabled NO \
        'SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) SANUKITE_SYNC_TEST' test
fi
"$server" --data "$work/server" devices | grep -q "$platform"
sync_host 1
printf '%s で追記 🌸\n' "$platform" | cmp - "$TEST_VAULT/返信.md"
jq -nc '{op:"conflicts",root:env.TEST_VAULT}' | "$cli" call |
    jq -ec 'select(.ok and (.data | length) == 1 and .data[0].path == "旅.md")
        | {op:"resolveConflict",root:env.TEST_VAULT,id:.data[0].id,choice:"both"}' |
    "$cli" call | jq -e '.ok' > /dev/null
sync_host
printf '%s で更新 🌸\r\n' "$platform" | cmp - "$TEST_VAULT/旅.md"
printf 'PC で更新 🌸\r\n' | cmp - "$TEST_VAULT/旅 ("*.md
echo "$RUNNER_OS → $platform → $RUNNER_OS approved sync and offline conflict recovery passed over loopback TLS"
