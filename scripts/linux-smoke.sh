#!/bin/sh
# Run inside an isolated Xvfb. Only ephemeral fixtures are used.
set -eu
desktop=$(cd "$1" && pwd)
bin=$(cd "${2:-$1}" && pwd)
work=$(mktemp -d /tmp/sanukite-smoke.XXXXXXXX)
export HOME="$work" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache"
export XDG_CONFIG_HOME="$work/config" XDG_RUNTIME_DIR="$work/run"
export GSK_RENDERER=cairo GDK_BACKEND=x11 GTK_A11Y=none GSETTINGS_BACKEND=memory
unset SANUKITE_OFFICIAL_CONFIG
umask 077
mkdir "$work/run" "$work/notes"
cd "$work"
cleanup() {
    if [ -n "${client:-}" ]; then kill "$client" 2>/dev/null || :; wait "$client" 2>/dev/null || :; fi
    if [ -n "${server:-}" ]; then kill "$server" 2>/dev/null || :; wait "$server" 2>/dev/null || :; fi
    cd /
    rm -rf -- "$work"
}
trap cleanup EXIT
wait_for() {
    n=0
    while ! "$@" >/dev/null 2>&1; do
        n=$((n+1))
        if [ "$n" -gt 70 ]; then
            echo "Timed out waiting for $1"
            if [ -n "${window:-}" ]; then xdotool getwindowname "$window" || :; fi
            return 1
        fi
        sleep 0.3
    done
}
echo 'Testing QuickJS worker and CLI'
result=$(printf '%s' '["function upper({selection}) { return {replacement:selection.toUpperCase()} }","upper","sample"]' | "$desktop/sanukite-plugin")
test "$result" = '{"replacement":"SAMPLE"}'
result=$(printf '%s' '["function inspect({selection}) { return {items:[{title:selection}]} }","inspect","<plain>"]' | "$desktop/sanukite-plugin")
test "$result" = '{"items":[{"title":"<plain>"}]}'
echo '# Seed' > notes/target.md
echo 'uniquefind' >> notes/target.md
printf '\n- [x] **keptmarker**\n\n![[pixel.png]]\n\n' >> notes/target.md
printf '```md\n- [ ] literalmarker\n```\n\n' >> notes/target.md
# One synthetic pixel exercises a local embed without requiring any network.
printf '\211\120\116\107\015\012\032\012\000\000\000\015\111\110\104\122\000\000\000\001\000\000\000\001\010\004\000\000\000\265\034\014\002\000\000\000\013\111\104\101\124\170\332\143\144\370\017\000\001\005\001\001\047\030\343\146\000\000\000\000\111\105\116\104\256\102\140\202' > notes/pixel.png
printf '{"op":"index","root":"%s/notes"}' "$work" | "$bin/sanukite" call
echo 'Testing Server with a single-use invite on loopback'
"$bin/sanukite-server" --data "$work/server" --bind 127.0.0.1 --port "${SANUKITE_TEST_PORT:-0}" --show-invite > server.log &
server=$!
wait_for grep -q '^sanukite://pair' server.log
pair() {
    invite=$(grep '^sanukite://pair' server.log)
    printf '{"op":"pair","root":"%s/%s","device":"Xvfb","invite":"%s","review":true}' "$work" "$1" "$invite" | "$bin/sanukite" call > "$1.json"
    grep -q '"credentials":' "$1.json"
    printf '{"op":"status","root":"%s/%s"}' "$work" "$1" | "$bin/sanukite" call | grep -q '"review":true'
}
sync_call() {
    # Carry the escaped credential straight from the local pairing reply into stdin.
    credentials=$(grep -o '"credentials":"{.*}"' "$1.json")
    printf '{"op":"%s","root":"%s/%s",%s}' "$2" "$work" "$1" "$credentials" | "$bin/sanukite" call
}
approve_first_sync() {
    printf '{"op":"syncDetails","root":"%s/%s"}' "$work" "$1" | "$bin/sanukite" call > queue.json
    grep -q '"review":true' queue.json
    grep -q '"items":\[' queue.json
    # Reopening the Vault or retrying sync must not bypass the approval.
    sync_call "$1" sync > paused.json
    grep -q '"review":true' paused.json
    grep -q '"sent":0' paused.json
    grep -q '"received":0' paused.json
    sync_call "$1" syncPreview > preview.json
    grep -q "\"action\":\"$2\"" preview.json
    grep -q "\"localCount\":$3" preview.json
    grep -q "\"remoteCount\":$4" preview.json
    token=$(grep -o '"token":"[^"]*"' preview.json)
    printf '{"op":"approveSync","root":"%s/%s",%s}' "$work" "$1" "$token" | "$bin/sanukite" call | grep -q '"ok":true'
    printf '{"op":"status","root":"%s/%s"}' "$work" "$1" | "$bin/sanukite" call | grep -q '"review":false'
}
pair notes
"$bin/sanukite-server" --data "$work/server" devices | grep -q Xvfb
if [ -n "${SANUKITE_TEST_PORT:-}" ] && [ -f /e1000.ko ]; then
    # Use a private, disposable QEMU network. Both clients use exactly the
    # same certificate, port and endpoint. The relay only carries TLS bytes.
    insmod /e1000.ko
    ip addr add 10.0.2.15/24 dev eth0
    ip link set eth0 up
    nc -ll -p 47173 -e /bin/nc 127.0.0.1 "$SANUKITE_TEST_PORT" &
    client=$!
    printf '共通の原稿 🌸\r\n' > notes/target.md
    approve_first_sync notes create 2 0
    sync_call notes sync | grep -q '"sent":2'
    sha256sum notes/pixel.png
    "$bin/sanukite-server" --data "$work/server" --show-invite pair | grep '^sanukite://pair'
    echo SANUKITE_PAIR_READY
    received() { sync_call notes sync > reply.json && test -f "notes/$1"; }
    wait_for received windows.md
    grep -q 'Windows から' notes/windows.md
    printf 'Linux で編集 🌸\r\n' > notes/target.md
    sync_call notes sync | grep -q '"sent":1'
    echo SANUKITE_LINUX_EDIT
    received_copy() {
        sync_call notes sync > reply.json && grep -q 'Windows で編集' notes/target*.md
    }
    wait_for received_copy
    grep -q 'Linux で編集' notes/target.md
    id=$("$bin/sanukite-server" --data "$work/server" devices | awk '$3=="WindowsFixture" {print $1}')
    test -n "$id"
    "$bin/sanukite-server" --data "$work/server" revoke "$id"
    echo SANUKITE_WINDOWS_REVOKED
    # The host stops this disposable VM only after observing a rejected sync.
    wait "$server"
    exit 1
fi
echo 'Starting GTK on Xvfb'
start_client() {
    "$desktop/sanukite-desktop" "$work/${1:-notes}" &
    client=$!
    wait_for xdotool search --onlyvisible --name 'Sanukite'
    window=$(xdotool search --onlyvisible --name 'Sanukite' | head -1)
    xdotool windowfocus --sync "$window"
    xdotool getwindowname "$window"
    sleep 1
}
start_client
echo 'Typing in the source view'
xdotool type --delay 50 keyboardtest
xdotool key ctrl+s
wait_for grep -qr keyboardtest notes
wait_for xdotool search --onlyvisible --name '\.md .*Sanukite'
sleep 1
echo 'Selecting an indexed note in GTK'
xdotool key ctrl+o
xdotool type --delay 50 uniquefind
sleep 2
xdotool key Return
wait_for xdotool search --onlyvisible --name 'target.md'
sleep 1
echo 'Restoring previous cursor, query and selected result'
xdotool key ctrl+o
xdotool key ctrl+a
xdotool type --delay 50 noresults
xdotool key alt+Left
sleep 2
xdotool type --delay 50 returnmarker
xdotool key ctrl+s
wait_for grep -qr keyboardtestreturnmarker notes
xdotool key ctrl+o
xdotool key Return
wait_for xdotool search --onlyvisible --name 'target.md'
sleep 1
echo 'Toggling a parsed task and reverting with one Undo'
xdotool key --delay 80 ctrl+Home Down Down Down End ctrl+Return
wait_for grep -Fq -- '- [ ] **keptmarker**' notes/target.md
echo 'Showing the selection as a read-only task list without replacing text'
cp notes/target.md before-list.md
xdotool key ctrl+a ctrl+p
wait_for xdotool search --onlyvisible --name '^コマンド$'
dialog=$(xdotool search --onlyvisible --name '^コマンド$' | head -1)
xdotool windowfocus --sync "$dialog"
xdotool type --delay 50 taskList
sleep 1
xdotool key Return
# The marker inside the code fence is not a second task.
wait_for xdotool search --onlyvisible --name '未完了タスクの一覧.*1 件'
dialog=$(xdotool search --onlyvisible --name '未完了タスクの一覧' | head -1)
xdotool windowfocus --sync "$dialog"
xdotool getwindowname "$dialog"
sleep 1
xdotool key Escape
sleep 1
if xdotool search --onlyvisible --name '未完了タスクの一覧' >/dev/null; then echo 'The list is still open'; exit 1; fi
xdotool windowfocus --sync "$window"
sleep 1
cmp before-list.md notes/target.md
echo 'Restoring the original task with one Undo after closing the list'
xdotool key ctrl+Home
xdotool key ctrl+z
wait_for grep -Fq -- '- [x] **keptmarker**' notes/target.md
echo 'Leaving the same marker inside a code fence untouched'
xdotool key --delay 80 ctrl+Home Down Down Down Down Down Down Down Down End ctrl+Return
echo 'Opening native split view with local PNG and Markdown task'
xdotool key ctrl+shift+e
sleep 1
echo 'Ensuring reading mode blocks edits'
xdotool key ctrl+e
sleep 1
xdotool type --delay 50 forbidden
xdotool key ctrl+e
xdotool key ctrl+End
xdotool type --delay 50 savedmarker
xdotool key ctrl+s
wait_for grep -q savedmarker notes/target.md
grep -Fq -- '- [x] **keptmarker**' notes/target.md
grep -Fq -- '- [ ] literalmarker' notes/target.md
grep -Fq '![[pixel.png]]' notes/target.md
grep -Fq '# Seed' notes/target.md
if grep -q forbidden notes/target.md; then echo 'Read-only mode accepted input'; exit 1; fi
echo 'Read persisted Markdown using the CLI'
printf '{"op":"read","root":"%s/notes","path":"target.md"}' "$work" | "$bin/sanukite" call | grep -q savedmarker
echo 'Relaunching after process termination'
kill "$client"
wait "$client" 2>/dev/null || :
client=
start_client
wait_for xdotool search --onlyvisible --name 'target.md'
xdotool key ctrl+End
xdotool type --delay 50 reopened
xdotool key ctrl+s
wait_for grep -q savedmarkerreopened notes/target.md
echo 'Reviewing the initial upload and approving it over TLS'
approve_first_sync notes create 3 0
grep -q '"path":"target.md"' queue.json
sync_call notes sync
mkdir replica
"$bin/sanukite-server" --data "$work/server" --show-invite pair > server.log
pair replica
echo 'Reviewing the initial download to an empty replica'
approve_first_sync replica open 0 3
test ! -f replica/target.md
sync_call replica sync
cmp notes/target.md replica/target.md
cmp notes/pixel.png replica/pixel.png
grep -qr keyboardtest replica

echo 'Paging past 200 short-query matches and restoring the exact selection'
kill "$client"
wait "$client" 2>/dev/null || :
client=
mkdir pages
n=1000
while [ "$n" -lt 1201 ]; do
    n=$((n+1))
    printf 'xy\n' > "pages/xy$n.md"
done
# The final result matches only by body, beyond the 201 filename matches.
printf 'xy\n' > pages/body-hit.md
printf '{"op":"index","root":"%s/pages"}' "$work" | "$bin/sanukite" call | grep -q '"count":202'
start_client pages
# Let the emulated GTK process finish its initial index refresh before paging.
sleep 3
xdotool key ctrl+o
xdotool type --delay 50 x
sleep 2
for page in 2 3 4 5; do
    xdotool key ctrl+Page_Down
    sleep 2
done
xdotool key --delay 100 ctrl+g Return
wait_for xdotool search --onlyvisible --name 'body-hit.md'
sleep 2
xdotool key ctrl+o ctrl+a
xdotool type --delay 50 noresults
xdotool key alt+Left
wait_for xdotool search --onlyvisible --name '無題のメモ'
sleep 2
echo 'Returning to the last body match on page 5'
xdotool key ctrl+o Return
wait_for xdotool search --onlyvisible --name 'body-hit.md'
sleep 2
echo 'Moving to the preceding results, then resetting to a two-character query'
xdotool key ctrl+o ctrl+Page_Up
sleep 2
xdotool key Return
wait_for xdotool search --onlyvisible --name 'xy1151.md'
sleep 2
xdotool key ctrl+o ctrl+a
xdotool type --delay 50 xy
sleep 2
xdotool key ctrl+Page_Down
sleep 2
xdotool key Return
wait_for xdotool search --onlyvisible --name 'xy1051.md'

echo 'Reopening a 1 MiB Japanese note with CRLF, combining accents and emoji'
sleep 1
kill "$client"
wait "$client" 2>/dev/null || :
client=
# 4,096 task lines of 256 bytes including CRLF. The non-ASCII clusters
# deliberately cross 256-byte checkpoints after newline normalization.
line='- [ ] **日本語** '
for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do line="$line"あいうえお; done
n=0
while [ "$n" -lt 4096 ]; do
    printf '%s\360\237\223\235e\314\201  \r\n' "$line"
    n=$((n+1))
done > reference.md
test "$(wc -c < reference.md)" -eq 1048576
cp reference.md pages/xy1051.md
start_client pages
wait_for xdotool search --onlyvisible --name 'xy1051.md'
sleep 2
echo 'Switching the last task during indexing and checking byte-for-byte Undo'
xdotool key --delay 150 ctrl+End Up End ctrl+Return
wait_for grep -Fq -- '- [x]' pages/xy1051.md
tail -n 1 pages/xy1051.md | grep -Fq -- '- [x]'
xdotool key ctrl+z
wait_for cmp reference.md pages/xy1051.md
echo 'Appending in split view without changing earlier text or line endings'
xdotool key ctrl+shift+e
sleep 1
xdotool key ctrl+End
xdotool type --delay 40 longedit
xdotool key ctrl+s
printf '%s' longedit >> reference.md
wait_for cmp reference.md pages/xy1051.md
