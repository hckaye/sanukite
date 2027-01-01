#!/usr/bin/env bash
# Starts both previews on an emulator: android-upgrade.sh NEW [BEFORE]. Each is a folder with the
# APKs of a release. With BEFORE, the new ones go over the old ones, which needs the same key, and
# a file that the old app left has to stay.
set -euo pipefail
[[ "$(adb get-serialno)" =~ ^emulator-[0-9]+$ ]] || { echo 'Requires an emulator' >&2; exit 1; }
aapt="$ANDROID_HOME/build-tools/36.0.0/aapt2"
start() {
    adb logcat -c
    adb shell am start -W -n "$1/app.sanukite.MainActivity"
    sleep 15
    if ! adb shell pidof "$1" > /dev/null; then
        echo "::error::$1 did not stay open"
        adb logcat -d -t 400 '*:E'
        exit 1
    fi
    adb shell dumpsys activity activities | grep -E 'ResumedActivity' | grep -F "$1/"
}
for config in Release Debug; do
    apk="$1/Sanukite-Android-$config.apk"
    id=app.sanukite.preview
    if [[ "$config" == Debug ]]; then id+=.debug; fi
    before="${2:-}/Sanukite-Android-$config.apk"
    if [[ -n "${2:-}" && -e "$before" ]]; then
        adb install "$before"
        start "$id"
        if [[ "$config" == Debug ]]; then adb shell "run-as $id sh -c 'mkdir -p files; echo kept > files/upgrade-check'"; fi
        adb shell am force-stop "$id"
    fi
    adb install -r "$apk"
    start "$id"
    if [[ "$config" == Debug && -e "$before" ]]; then
        [[ "$(adb shell run-as "$id" cat files/upgrade-check)" == kept* ]]
    fi
    wanted="$("$aapt" dump badging "$apk" | sed -n "s/^package: .*versionName='\([^']*\)'.*/\1/p")"
    adb shell dumpsys package "$id" | grep -F "versionName=$wanted"
done
