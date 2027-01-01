#!/usr/bin/env bash
# Take pictures of the Android app in a disposable emulator.
# Usage: android.sh <folder for the pictures>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"
out="$(cd "$1" && pwd)"
[[ "$(adb get-serialno)" =~ ^emulator-[0-9]+$ ]] || exit 1
cd "$here/../.."
apk=apps/android/app/build/outputs/apk
adb install -r -t "$apk/debug/app-debug.apk"
adb install -r -t "$apk/androidTest/debug/app-debug-androidTest.apk"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
sh "$here/vault.sh" "$work/vaults/研究ノート"
# look <name> <width x height> <dots per inch> <text size>
look() {
    adb shell pm clear app.sanukite > /dev/null
    adb shell wm size "$2"
    adb shell wm density "$3"
    adb shell settings put system font_scale "$4"
    if [[ "$1" != first-launch ]]; then
        tar -C "$work" -cf - vaults | adb shell -T 'run-as app.sanukite sh -c "mkdir -p files && tar -C files -xf -"'
    fi
    adb shell am instrument -w -e class app.sanukite.ScreensTest -e sanukiteScreens "$1" \
        app.sanukite.test/androidx.test.runner.AndroidJUnitRunner | tee "$work/results"
    adb exec-out run-as app.sanukite tar -C files/screens -cf - . | tar -C "$out" -xf -
    grep -Eq '^OK \([1-9][0-9]* tests?\)' "$work/results"
}
# Another app of the emulator that does not answer would stand in front of every picture.
adb shell settings put global hide_error_dialogs 1
failed=0
look first-launch 1080x2280 440 1.0 || failed=1
look ja-light 1080x2280 440 1.0 || failed=1
look ja-dark 1080x2280 440 1.0 || failed=1
look en-light 1080x2280 440 1.0 || failed=1
look ja-light-large 720x1440 320 2.0 || failed=1
look ja-light-tablet 1600x2560 320 1.0 || failed=1
adb shell settings delete global hide_error_dialogs > /dev/null
adb shell wm size reset
adb shell wm density reset
adb shell settings put system font_scale 1.0
ls "$out"
exit "$failed"
