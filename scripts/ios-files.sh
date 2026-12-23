#!/usr/bin/env bash
# Choose folders and files in the file panel of the system from the iPhone or the iPad app in
# an installed simulator, as a person would. The Files app of the simulator shows the folder
# "File Provider Storage" of one of its containers as "On My iPhone" or "On My iPad". The
# folders and the pictures that the tests choose are put there first, and what the app wrote is
# read there afterwards.
set -euo pipefail
kind="$1"
device="$(xcrun simctl list devices available --json | python3 -c '
import json, sys
devices = json.load(sys.stdin)["devices"]
print(next(d["udid"] for os, group in devices.items() if ".iOS-" in os
           for d in group if d["name"].startswith(sys.argv[1])))
' "$kind")"
xcrun simctl list devices available | grep -F "$device"
# The simulator can run already from the steps before.
xcrun simctl boot "$device" 2> /dev/null || true
xcrun simctl bootstatus "$device" -b > /dev/null
# The app starts as after its first installation, without a Vault that the tests before chose.
xcrun simctl uninstall "$device" app.sanukite || true

groups="$HOME/Library/Developer/CoreSimulator/Devices/$device/data/Containers/Shared/AppGroup"
identifiers() {
    local metadata
    for metadata in "$groups"/*/.com.apple.mobile_container_manager.metadata.plist; do
        printf '%s %s\n' "$(plutil -extract MCMMetadataIdentifier raw -o - "$metadata" 2> /dev/null || echo '?')" \
            "$(dirname "$metadata")"
    done
}
# awk reads every line, so that the list is never cut off while it is written.
place() {
    identifiers | awk '$1 == "group.com.apple.FileProvider.LocalStorage" && !found { sub(/^[^ ]+ /, ""); print; found = 1 }'
}
container="$(place)"
if [[ -z "$container" ]]; then
    # Without the container, the Files app is started once and the containers are read again.
    xcrun simctl launch "$device" com.apple.DocumentsApp || true
    sleep 10
    xcrun simctl terminate "$device" com.apple.DocumentsApp || true
    container="$(place)"
fi
if [[ -z "$container" ]]; then
    echo 'No container of the simulator belongs to the files on the device. The containers:'
    identifiers
    exit 1
fi
storage="$container/File Provider Storage"
echo "The files on the device: $storage"
mkdir -p "$storage"
ls -la "$storage"
folders=("$storage/Sanukite UI" "$storage/Sanukite Export" "$storage/Sanukite Again")
rm -rf "${folders[@]}"
mkdir "${folders[@]}"
printf '# 既存のノート\n\n11 written before the folder was chosen\n' > "$storage/Sanukite UI/既存のノート.md"
# Two pictures of one pixel each, of two colours.
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite UI/attached.png"
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mPQqr/yHwAE0QJ94jqzegAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite UI/second.png"

tested=0
xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug \
    -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO test || tested=$?

ls -laR "${folders[@]}"
failed=0
expect() {
    if ! "$@"; then
        echo "Not so: $*"
        failed=1
    fi
}
written() { grep -rqF -- "$1" "$2"; }
expect written '12 typed in the chosen folder' "$storage/Sanukite UI"
expect written '![[添付/attached.png]]' "$storage/Sanukite UI"
expect cmp "$storage/Sanukite UI/attached.png" "$storage/Sanukite UI/添付/attached.png"
expect written '12 typed in the chosen folder' "$storage/Sanukite Export"
expect written '![[添付/attached.png]]' "$storage/Sanukite Export"
expect written '![[添付/second.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite UI/second.png" "$storage/Sanukite Again/添付/second.png"
if (( tested != 0 || failed != 0 )); then exit 1; fi
echo "The $kind app opened the chosen folders, attached the chosen pictures and exported to the chosen folder"
