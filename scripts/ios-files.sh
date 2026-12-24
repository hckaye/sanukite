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
# Only this simulator runs during the tests. The processes of the simulator are then found by
# their names, and no simulator of the steps before shares the processors of the runner.
xcrun simctl shutdown all || true
xcrun simctl boot "$device" || true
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
# Three pictures of one pixel each, of three colours.
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite UI/attached.png"
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mPQqr/yHwAE0QJ94jqzegAAAABJRU5ErkJggg==' |
    base64 --decode > "$storage/Sanukite Pictures/second.png"
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mNgYPgPAAEDAQA2dBFAAAAAAElFTkSuQmCC' |
    base64 --decode > "$storage/Sanukite UI/third.png"

# The test prints a line for each tap on a file. 20 seconds after the tap, the processes of the
# app, of the file panel and of the files on the device are sampled.
records="$(mktemp -d)"
output="$records/test.txt"
: > "$output"
processes='Sanukite\.app/Sanukite|DocumentManager|LocalStorage|/fileproviderd|/filecoordinationd'
record() {
    local pid
    ps -axww -o pid=,stat=,%cpu=,command= | grep -E "simruntime|Devices/$device" | grep -E "$processes" |
        grep -v -E ' (grep|sample) ' | cut -c1-250 > "$records/$1.processes" || true
    for pid in $(awk '{ print $1 }' "$records/$1.processes"); do
        if sample "$pid" 1 -file "$records/$1.$pid.sample" > /dev/null 2>&1; then
            echo "Sampled $pid" >> "$records/$1.processes"
        else
            echo "Could not sample $pid" >> "$records/$1.processes"
        fi
    done
}
watching() {
    local seen=0 count
    while sleep 1; do
        count="$(grep -c '^Tapped the file ' "$output" || true)"
        while (( seen < count )); do
            seen=$((seen + 1))
            (sleep 20; record "$seen") &
        done
    done
}
watching &
watcher=$!
# What the app, the file panel, the provider of the files on the device and the daemons of the
# files log.
predicate='((process == "Sanukite" AND NOT subsystem BEGINSWITH "com.apple.dt." AND NOT subsystem == "com.apple.Accessibility" AND NOT category CONTAINS[c] "Keyboard") OR process CONTAINS[c] "DocumentManager" OR process CONTAINS[c] "LocalStorage" OR process == "fileproviderd" OR process == "filecoordinationd") AND NOT subsystem == "com.apple.apsd"'

# A test that fails runs again, twice at most. In one run Xcode could not launch the app for the
# first test twice in a row, and the tests after it need the folder that it chooses.
tested=0
xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug \
    -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO \
    -retry-tests-on-failure -test-iterations 3 test 2>&1 | tee "$output" || tested=$?
kill "$watcher" 2> /dev/null || true
# The samples of the last tap can still be taken.
sleep 30

# Each tap, whether the panel closed after it, and the launch of the app before it.
grep -E '^Launched the app at |^Tapped the file |^The file panel closed ' "$output" |
    awk '/^Launched/ { launched = $(NF - 1) " " $NF }
         /^Tapped/ { n++; tap[n] = $(NF - 1) " " $NF; start[n] = (launched == "") ? tap[n] : launched; closed[n] = 0 }
         /^The file panel closed/ { closed[n] = 1 }
         END { for (i = 1; i <= n; i++) print i, closed[i], start[i], tap[i] }' > "$records/taps" || true
echo "Taps on a file: $(wc -l < "$records/taps" | tr -d ' '). The panel stayed open after the taps: $(awk '$2 == 0 { print $1 }' "$records/taps" | tr '\n' ' ')"
later() { date -u -j -v+"$2"S -f '%Y-%m-%d %H:%M:%S' "$1" '+%Y-%m-%d %H:%M:%S' || echo "$1"; }
# For the first two taps that the panel did not take, the samples, and what the processes logged
# from the launch of the app before the tap to a minute after it.
shown=0
while read -r tap closed launch_day launch_time day time; do
    (( closed )) && continue
    shown=$((shown + 1))
    (( shown <= 2 )) || continue
    from="$launch_day $launch_time"
    echo "The file panel stayed open after the tap $tap at $day $time. The processes 20 seconds later:"
    cat "$records/$tap.processes" 2> /dev/null || true
    # awk reads to the end of what it is given. head leaves after the lines it prints, and the
    # commands before it then fail to write, which ends this script: it did so in a run where
    # the threads of the app took more than 1200 lines.
    for sampled in "$records/$tap".*.sample; do
        [[ -e "$sampled" ]] || continue
        echo "The threads of $(grep -m 1 '^Process:' "$sampled" || echo "$sampled"):"
        sed -n '/^Call graph:/,/^Total number in stack/p' "$sampled" |
            sed -E 's/ +\[0x[0-9a-f]+(,0x[0-9a-f]+)*\]//' | cut -c1-250 | awk 'NR <= 1200'
    done
    to="$(later "$day $time" 65)"
    echo "What the processes logged from the launch of the app at $from to $to:"
    xcrun simctl spawn "$device" log show --style compact --info --debug --start "$from" --end "$to" \
        --predicate "$predicate" < /dev/null 2> /dev/null | cut -c1-400 | awk 'NR <= 5000' || true
done < "$records/taps"

# With the extended attributes, which the system adds to a file chosen in the panel.
ls -laR@ "${folders[@]}"
failed=0
expect() {
    if ! "$@"; then
        echo "Not so: $*"
        failed=1
    fi
}
written() { grep -rqF -- "$1" "$2"; }
expect written '12 typed in the chosen folder' "$storage/Sanukite UI"
expect written '![[添付/second.png]]' "$storage/Sanukite UI"
expect cmp "$storage/Sanukite Pictures/second.png" "$storage/Sanukite UI/添付/second.png"
expect written '12 typed in the chosen folder' "$storage/Sanukite Export"
expect written '![[添付/second.png]]' "$storage/Sanukite Export"
# The picture of the folder open as the Vault.
if grep -q '^The file panel closed .* on the file attached' "$output"; then
    expect written '![[添付/attached.png]]' "$storage/Sanukite UI"
    expect cmp "$storage/Sanukite UI/attached.png" "$storage/Sanukite UI/添付/attached.png"
    expect written '![[添付/attached.png]]' "$storage/Sanukite Export"
else
    echo 'Not so: the file panel took the picture of the folder open as the Vault'
    failed=1
fi
expect written '![[添付/second.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite Pictures/second.png" "$storage/Sanukite Again/添付/second.png"
expect written '![[添付/third.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite UI/third.png" "$storage/Sanukite Again/添付/third.png"
if (( tested != 0 || failed != 0 )); then exit 1; fi
echo "The $kind app opened the chosen folders, attached the chosen pictures and exported to the chosen folder"
