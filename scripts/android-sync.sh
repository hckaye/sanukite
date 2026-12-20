#!/usr/bin/env bash
# The CI-created emulator and server are both disposable. Use APKs built by Gradle.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "${GITHUB_ACTIONS:-}" == true && "$(adb get-serialno)" =~ ^emulator-[0-9]+$ ]] ||
    { echo 'Requires a disposable CI emulator'; exit 1; }
apk=apps/android/app/build/outputs/apk
adb install -t "$apk/debug/app-debug.apk"
adb install -t "$apk/androidTest/debug/app-debug-androidTest.apk"

umask 077
work="$(mktemp -d "$RUNNER_TEMP/sanukite-android.XXXXXXXX")"
mkdir "$work/notes"
export XDG_DATA_HOME="$work/state"
server=target/debug/sanukite-server
cli=target/debug/sanukite
cleanup() {
    if [[ -n "${pid:-}" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi
    adb reverse --remove tcp:47173 || true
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
    jq -Rc '{op:"pair",root:env.TEST_VAULT,device:"Linux",invite:.}' |
    "$cli" call | jq -ec '{op:"sync",root:env.TEST_VAULT,credentials:.data.credentials} | select(.credentials)' > "$work/sync"
sync_host() {
    "$cli" call < "$work/sync" | jq -e '.ok and .data.conflicts == 0' > /dev/null
}
sync_host
adb reverse tcp:47173 tcp:47173
# Keep the one-use invitation out of argv, logcat, build artifacts and test reports.
"$server" --data "$work/server" --show-invite pair --method qr |
    adb shell -T 'run-as app.sanukite sh -c "mkdir -p files && cat > files/test-invite"'
adb shell am instrument -w -e sanukiteSync true app.sanukite.test/androidx.test.runner.AndroidJUnitRunner |
    tee "$work/results"
grep -Eq '^OK \([1-9][0-9]* tests?\)' "$work/results"
"$server" --data "$work/server" devices | grep -q 'Android emulator'
sync_host
printf 'Android で追記 🌸\n' | cmp - "$TEST_VAULT/返信.md"
echo 'Linux → Android → Linux approved sync passed over loopback TLS'
