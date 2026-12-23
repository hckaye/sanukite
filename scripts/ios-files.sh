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
folders=("$storage/Sanukite UI" "$storage/Sanukite Pictures" "$storage/Sanukite Export" "$storage/Sanukite Again")
rm -rf "${folders[@]}"
mkdir "${folders[@]}"
printf '# 既存のノート\n\n11 written before the folder was chosen\n' > "$storage/Sanukite UI/既存のノート.md"
# Two pictures of one pixel each, of two colours.
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite UI/attached.png"
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mPQqr/yHwAE0QJ94jqzegAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite Pictures/second.png"

# While the tests run, the threads of the app are sampled every 10 seconds, and the frames that
# coordinate access to files are kept with the time.
coordination="$(mktemp)"
snapshot="$(mktemp)"
sampling() {
    local pid
    while sleep 10; do
        pid="$(pgrep -n -f "$device/.*/Sanukite.app/Sanukite" || true)"
        [[ -n "$pid" ]] || continue
        sample "$pid" 1 -file "$snapshot" > /dev/null 2>&1 || continue
        grep -F 'NSFileCoordinator' "$snapshot" | sed -E 's/ +\[0x[0-9a-f]+(,0x[0-9a-f]+)*\]//' |
            sort | uniq -c | sed "s/^/$(date +%T) /" || true
    done
}
sampling > "$coordination" &
sampler=$!

tested=0
started="$(date '+%Y-%m-%d %H:%M:%S')"
xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug \
    -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO test || tested=$?
kill "$sampler" 2> /dev/null || true
wait "$sampler" 2> /dev/null || true
echo 'Frames of the app that coordinated access to files, as sampled every 10 seconds:'
tail -n 200 "$coordination"

# With the extended attributes, which the system adds to a file chosen in the panel.
ls -laR@ "${folders[@]}"
echo 'What the processes of the file panel and of the files on the device logged while the tests ran:'
xcrun simctl spawn "$device" log show --style compact --info --start "$started" --predicate \
    'subsystem CONTAINS[c] "DocumentManager" OR subsystem CONTAINS[c] "FileProvider" OR process CONTAINS[c] "DocumentManager" OR process CONTAINS[c] "FileProvider" OR process == "fileproviderd" OR process == "filecoordinationd" OR process == "Sanukite"' \
    2> /dev/null | grep -E -i 'error|fail|denied|timed out|timeout|block|wait|attached|second|Sanukite' | tail -n 300 || true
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
expect written '![[添付/second.png]]' "$storage/Sanukite UI"
expect cmp "$storage/Sanukite Pictures/second.png" "$storage/Sanukite UI/添付/second.png"
expect written '12 typed in the chosen folder' "$storage/Sanukite Export"
expect written '![[添付/attached.png]]' "$storage/Sanukite Export"
expect written '![[添付/second.png]]' "$storage/Sanukite Export"
expect written '![[添付/second.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite Pictures/second.png" "$storage/Sanukite Again/添付/second.png"
if (( tested != 0 || failed != 0 )); then exit 1; fi
echo "The $kind app opened the chosen folders, attached the chosen pictures and exported to the chosen folder"
