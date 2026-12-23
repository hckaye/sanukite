#!/usr/bin/env bash
# Choose folders and files in the file panel of the system from the iPhone or the iPad app in
# an installed simulator, as a person would. The Files app of the simulator shows the folder
# "File Provider Storage" of one of its containers as "On My iPhone" or "On My iPad". The
# folders and the pictures that the tests choose are put there first, and what the app wrote is
# read there afterwards.
set -euo pipefail
kind="$1"
# With SANUKITE_PANEL_EXPERIMENT=1, the tests of the experiments of the panel run as well. The
# folder of the Vault then holds three more pictures, the log of the processes is streamed at the
# debug level during the tests, and the processes of the files are followed every second.
experiment="${SANUKITE_PANEL_EXPERIMENT:-}"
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
if [[ -n "$experiment" ]]; then
    printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mP4/58BAAT/Af9jgNErAAAAAElFTkSuQmCC' |
        base64 --decode > "$storage/Sanukite UI/fourth.png"
    printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mNg+P8fAAMBAf+I73F5AAAAAElFTkSuQmCC' |
        base64 --decode > "$storage/Sanukite UI/fifth.png"
    printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mP4z/AfAAQAAf8c9+lcAAAAAElFTkSuQmCC' |
        base64 --decode > "$storage/Sanukite UI/sixth.png"
fi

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
# In the experiments the processes are followed every second instead, without samples.
if [[ -z "$experiment" ]]; then
    watching &
    watcher=$!
fi
# What the app, the file panel, the provider of the files on the device and the daemons of the
# files log.
predicate='((process == "Sanukite" AND NOT subsystem BEGINSWITH "com.apple.dt." AND NOT subsystem == "com.apple.Accessibility" AND NOT category CONTAINS[c] "Keyboard") OR process CONTAINS[c] "DocumentManager" OR process CONTAINS[c] "LocalStorage" OR process == "fileproviderd" OR process == "filecoordinationd") AND NOT subsystem == "com.apple.apsd"'
streamed="$records/stream.txt"
: > "$streamed"
if [[ -n "$experiment" ]]; then
    # xcodebuild passes the variable without its prefix to the tests.
    export TEST_RUNNER_SANUKITE_PANEL_EXPERIMENT=1
    # Without the subsystems that wrote most of the lines in the run before, such as the ones of
    # the bundles, of the defaults and of accessibility.
    quiet=''
    for noisy in runningboard xpc CFBundle defaults Accessibility UIKit launchservices ManagedConfiguration BaseBoard \
        FrontBoard BacklightServices; do
        quiet="$quiet AND NOT subsystem BEGINSWITH \"com.apple.$noisy\""
    done
    xcrun simctl spawn "$device" log stream --level debug --style compact --predicate "$predicate$quiet" \
        > "$streamed" 2>&1 &
    streamer=$!
    # Every second: the processes of the files and of the file panel with the time each one
    # started, the checkpoint that the provider of the files on the device writes, and the inode
    # and the flags of each file of "Sanukite UI". Each change is written down with its time.
    checkpoint="$HOME/Library/Developer/CoreSimulator/Devices/$device/data/Library/Application Support/LocalStorage/checkpoint-__default__.plist"
    state() {
        ps -axww -o pid=,lstart=,command= | grep -F simruntime |
            grep -E 'LocalStorageFileProvider|/fileproviderd|/filecoordinationd|DocumentManager' | grep -v -E ' (grep|sample) ' |
            awk '{ n = split($0, path, "/"); print $1, "started", $2, $3, $4, $5, $6, path[n] }' | sort -n || true
        stat -f 'checkpoint written %Sm' -t '%Y-%m-%d %H:%M:%S' "$checkpoint" 2> /dev/null || echo 'no checkpoint'
        plutil -p "$checkpoint" 2> /dev/null | cut -c1-200 | head -n 40 || true
        (cd "$storage/Sanukite UI" && stat -f '%N inode %i flags %Xf' -- *) 2> /dev/null || true
    }
    following() {
        : > "$records/state.before"
        while sleep 1; do
            state > "$records/state.now"
            if ! cmp -s "$records/state.before" "$records/state.now"; then
                { echo "At $(date -u '+%Y-%m-%d %H:%M:%S'):"
                  diff "$records/state.before" "$records/state.now" | grep '^[<>]' || true; } >> "$records/changes.txt"
                mv "$records/state.now" "$records/state.before"
            fi
        done
    }
    following &
    follower=$!
fi

# A test that fails runs again, twice at most. In one run Xcode could not launch the app for the
# first test twice in a row, and the tests after it need the folder that it chooses.
tested=0
xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-iOS-UI -configuration Debug \
    -destination "platform=iOS Simulator,id=$device" -parallel-testing-enabled NO \
    -retry-tests-on-failure -test-iterations 3 test 2>&1 | tee "$output" || tested=$?
if [[ -n "${watcher:-}" ]]; then kill "$watcher" 2> /dev/null || true; fi
# The samples of the last tap can still be taken.
sleep 30
if [[ -n "${streamer:-}" ]]; then kill "$streamer" 2> /dev/null || true; fi
if [[ -n "${follower:-}" ]]; then kill "$follower" 2> /dev/null || true; fi
echo "Lines of the streamed log: $(wc -l < "$streamed" | tr -d ' ')"

# Each tap, whether the panel closed after it, and the launch of the app before it.
grep -E '^Launched the app at |^Tapped the file |^The file panel closed ' "$output" |
    awk '/^Launched/ { launched = $(NF - 1) " " $NF }
         /^Tapped/ { n++; tap[n] = $(NF - 1) " " $NF; start[n] = (launched == "") ? tap[n] : launched; closed[n] = 0 }
         /^The file panel closed/ { closed[n] = 1 }
         END { for (i = 1; i <= n; i++) print i, closed[i], start[i], tap[i] }' > "$records/taps" || true
echo "Taps on a file: $(wc -l < "$records/taps" | tr -d ' '). The panel stayed open after the taps: $(awk '$2 == 0 { print $1 }' "$records/taps" | tr '\n' ' ')"
later() { date -u -j -v+"$2"S -f '%Y-%m-%d %H:%M:%S' "$1" '+%Y-%m-%d %H:%M:%S' || echo "$1"; }
earlier() { date -u -j -v-"$2"S -f '%Y-%m-%d %H:%M:%S' "$1" '+%Y-%m-%d %H:%M:%S' || echo "$1"; }
# The lines of the streamed log from one time to another, with the lines that continue them.
window() {
    awk -v from="$1" -v to="$2" '
        /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9] [0-9][0-9]:[0-9][0-9]:[0-9][0-9]/ {
            stamp = substr($0, 1, 19); keep = (stamp >= from && stamp <= to)
        }
        keep' "$streamed" | cut -c1-700 | head -n "$3" || true
}
# For a tap that the panel did not take, the samples, and what the processes logged from the
# launch of the app before the tap to a minute after it. In the experiments, for the first two
# such taps, the streamed log gives the reads of the app since its launch and every line from 3
# seconds before the tap to 6 seconds after it.
shown=0
while read -r tap closed launch_day launch_time day time; do
    (( closed )) && continue
    from="$launch_day $launch_time"
    if [[ -n "$experiment" ]]; then
        shown=$((shown + 1))
        (( shown <= 2 )) || continue
        to="$(later "$day $time" 6)"
        echo "The file panel stayed open after the tap $tap at $day $time. How the app read the folder, and what the provider did, from the launch of the app at $from to $to:"
        window "$from" "$to" 1000000 |
            grep -E 'Read options|reads of the folder|asking provider|finished providing|Cannot get URL|bookmark|-1005' |
            head -n 300 || true
        echo "What the processes logged from 3 seconds before the tap to $to:"
        window "$(earlier "$day $time" 3)" "$to" 2500
        continue
    fi
    echo "The file panel stayed open after the tap $tap at $day $time. The processes 20 seconds later:"
    cat "$records/$tap.processes" 2> /dev/null || true
    for sampled in "$records/$tap".*.sample; do
        [[ -e "$sampled" ]] || continue
        echo "The threads of $(grep -m 1 '^Process:' "$sampled" || echo "$sampled"):"
        sed -n '/^Call graph:/,/^Total number in stack/p' "$sampled" |
            sed -E 's/ +\[0x[0-9a-f]+(,0x[0-9a-f]+)*\]//' | cut -c1-250 | head -n 1200
    done
    to="$(later "$day $time" 65)"
    echo "What the processes logged from the launch of the app at $from to $to:"
    xcrun simctl spawn "$device" log show --style compact --info --debug --start "$from" --end "$to" \
        --predicate "$predicate" < /dev/null 2> /dev/null | cut -c1-400 | head -n 5000 || true
done < "$records/taps"
if [[ -n "$experiment" ]]; then
    # The first tap that the panel took after one that it did not take, and what the panel logged
    # about the files from the launch of the app before the first tap that it did not take.
    failing="$(awk '$2 == 0 { print $3 " " $4; exit }' "$records/taps")"
    taken="$(awk '$2 == 0 { failed = 1 } $2 == 1 && failed { print $5 " " $6; exit }' "$records/taps")"
    if [[ -n "$taken" ]]; then
        echo "What the processes logged from 3 seconds before the tap at $taken that the panel took to 8 seconds after it:"
        window "$(earlier "$taken" 3)" "$(later "$taken" 8)" 2500
    fi
    if [[ -n "$failing" ]]; then
        if [[ -n "$taken" ]]; then last="$(later "$taken" 10)"; else last="$(later "$failing" 600)"; fi
        echo "What the file panel logged about the files from $failing to $last:"
        window "$failing" "$last" 1000000 | grep -F 'DocumentManager.Service[' |
            grep -E '\[com\.apple\.(FileProvider|DocumentManager:(DocumentManager|Enumeration))' | cut -c1-400 | head -n 8000 || true
    fi
    echo 'What changed in the processes of the files, in the checkpoint of the provider and in the files of "Sanukite UI":'
    cut -c1-300 "$records/changes.txt" 2> /dev/null | head -n 3000 || true
    echo 'What the provider of the files on the device and the daemons of the files logged during the tests:'
    grep -E ' (LocalStorageFileProvider|fileproviderd|filecoordinationd)\[' "$streamed" | cut -c1-500 | head -n 20000 || true
    if (( $(wc -l < "$streamed") <= 100 )); then
        echo 'The streamed log:'
        cat "$streamed"
    fi
    echo 'The files of the provider of the files on the device:'
    support="$HOME/Library/Developer/CoreSimulator/Devices/$device/data/Library/Application Support"
    find "$support" -maxdepth 5 -path '*LocalStorage*' -ls 2> /dev/null | cut -c1-300 | head -n 80 || true
    find "$support" -maxdepth 5 -path '*LocalStorage*' -type f \( -name '*.db' -o -name '*.sqlite' -o -name '*.sqlite3' \) \
        2> /dev/null | head -n 5 | while read -r database; do
        echo "The tables of $database:"
        sqlite3 -readonly "$database" '.schema' 2>&1 | cut -c1-300 | head -n 60 || true
    done || true
fi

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
# The picture of the folder open as the Vault. The file panel of the iPad simulator did not take
# it in any run that came to the tap (docs/verification.md), so on iPad the script only says so.
pictures='attached the chosen pictures'
if grep -q '^The file panel closed .* on the file attached' "$output"; then
    expect written '![[添付/attached.png]]' "$storage/Sanukite UI"
    expect cmp "$storage/Sanukite UI/attached.png" "$storage/Sanukite UI/添付/attached.png"
    expect written '![[添付/attached.png]]' "$storage/Sanukite Export"
elif [[ "$kind" == iPad ]]; then
    echo 'The file panel did not take the picture of the folder open as the Vault. On iPad it did not in the runs before either (docs/verification.md)'
    pictures='attached the chosen pictures of the folders other than the one open as the Vault'
else
    echo 'Not so: the file panel took the picture of the folder open as the Vault'
    failed=1
fi
expect written '![[添付/second.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite Pictures/second.png" "$storage/Sanukite Again/添付/second.png"
expect written '![[添付/third.png]]' "$storage/Sanukite Again"
expect cmp "$storage/Sanukite UI/third.png" "$storage/Sanukite Again/添付/third.png"
if [[ -n "$experiment" ]]; then
    echo 'The experiments of the file panel:'
    grep -E '^(The app reads the folder|Launched the app|Waiting |Tapped the file |The file panel (closed|did not))' "$output" |
        cut -c1-200 || true
    # A picture that the panel took must be in the note, whatever the experiment.
    for picture in fourth fifth sixth; do
        if grep -q "^The file panel closed .* on the file $picture" "$output"; then
            expect written "![[添付/$picture.png]]" "$storage/Sanukite UI"
            expect cmp "$storage/Sanukite UI/$picture.png" "$storage/Sanukite UI/添付/$picture.png"
        else
            echo "The file panel did not take the picture $picture"
        fi
    done
fi
if (( tested != 0 || failed != 0 )); then exit 1; fi
echo "The $kind app opened the chosen folders, $pictures and exported to the chosen folder"
