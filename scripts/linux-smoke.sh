#!/bin/sh
# Run inside an isolated Xvfb. Only ephemeral fixtures are used.
set -eu
export SANUKITE_LANGUAGE=ja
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
    for helper in "${manager:-}" "${listener:-}" "${bus:-}" ${cameras:-}; do
        if [ -n "$helper" ]; then kill "$helper" 2>/dev/null || :; fi
    done
    if [ -n "${second:-}" ]; then kill "$second" 2>/dev/null || :; wait "$second" 2>/dev/null || :; fi
    if [ -n "${mounted:-}" ]; then $mounter umount "$work/$mounted" || :; fi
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
xdotool key ctrl+shift+f
xdotool type --delay 50 uniquefind
sleep 2
xdotool key Return
wait_for xdotool search --onlyvisible --name 'target.md'
sleep 1
echo 'Restoring previous cursor, query and selected result'
xdotool key ctrl+shift+f
xdotool key ctrl+a
xdotool type --delay 50 noresults
xdotool key alt+Left
sleep 2
xdotool type --delay 50 returnmarker
xdotool key ctrl+s
wait_for grep -qr keyboardtestreturnmarker notes
xdotool key ctrl+shift+f
xdotool key Return
wait_for xdotool search --onlyvisible --name 'target.md'
sleep 1
echo 'Toggling a parsed task and reverting with one Undo'
xdotool key --delay 80 ctrl+Home Down Down Down End ctrl+Return
wait_for grep -Fq -- '- [ ] **keptmarker**' notes/target.md
echo 'Closing the palette with Escape while its filter has the keyboard'
xdotool key ctrl+p
wait_for xdotool search --onlyvisible --name '^コマンド$'
dialog=$(xdotool search --onlyvisible --name '^コマンド$' | head -1)
xdotool windowfocus --sync "$dialog"
xdotool type --delay 50 task
sleep 0.5
xdotool key Escape
closed() { ! xdotool search --onlyvisible --name '^コマンド$'; }
wait_for closed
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
wait_for xdotool search --onlyvisible --name '選択範囲の未完了タスク.*1件'
dialog=$(xdotool search --onlyvisible --name '選択範囲の未完了タスク' | head -1)
xdotool windowfocus --sync "$dialog"
xdotool getwindowname "$dialog"
sleep 1
xdotool key Escape
sleep 1
if xdotool search --onlyvisible --name '選択範囲の未完了タスク' >/dev/null; then echo 'The list is still open'; exit 1; fi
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
echo 'Saying that the folder of the vault is missing, and going on with it once it is back'
missing() {
    wait_for xdotool search --onlyvisible --name '^保管庫が見つかりません$'
    xdotool windowfocus --sync "$(xdotool search --onlyvisible --name '^保管庫が見つかりません$')"
}
kill "$client"
wait "$client" 2>/dev/null || :
client=
mv notes away
start_client
missing
test ! -e Sanukite
# Without an answer the vault in the home folder opens, and the next start looks for the other.
xdotool key Escape
wait_for test -d Sanukite
wait_for xdotool search --onlyvisible --name '^無題 .*Sanukite$'
sleep 1
xdotool windowfocus --sync "$window"
xdotool type --delay 50 meanwhile
xdotool key ctrl+s
wait_for grep -qr meanwhile Sanukite
wait_for grep -Fq "\"last\":\"$work/notes\"" data/sanukite/desktop.json
kill "$client"
wait "$client" 2>/dev/null || :
client=
start_client
missing
mv away notes
wait_for xdotool search --onlyvisible --name 'target.md'
rm -r Sanukite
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
xdotool key ctrl+shift+f
xdotool type --delay 50 x
sleep 2
for page in 2 3 4 5; do
    xdotool key ctrl+Page_Down
    sleep 2
done
xdotool key --delay 100 Down Return
wait_for xdotool search --onlyvisible --name 'body-hit.md'
sleep 2
xdotool key ctrl+shift+f ctrl+a
xdotool type --delay 50 noresults
xdotool key alt+Left
wait_for xdotool search --onlyvisible --name '無題'
sleep 2
echo 'Returning to the last body match on page 5'
xdotool key ctrl+shift+f Return
wait_for xdotool search --onlyvisible --name 'body-hit.md'
sleep 2
echo 'Moving to the preceding results, then resetting to a two-character query'
# An opened note empties the search; going back brings the results again.
xdotool key alt+Left
wait_for xdotool search --onlyvisible --name '無題'
sleep 2
xdotool key ctrl+shift+f ctrl+Page_Up
sleep 2
xdotool key Return
wait_for xdotool search --onlyvisible --name 'xy1151.md'
sleep 2
xdotool key ctrl+shift+f ctrl+a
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

echo 'Showing an HTML app of the Vault without its scripts'
sleep 1
kill "$client"
wait "$client" 2>/dev/null || :
client=
mkdir -p apps/shelf
printf '# Card\n\noriginal line\n' > apps/card.md
# The colour of the page tells what ran: green is the style sheet alone, blue the script,
# cyan a filed proposal, magenta the saved event and red a request that got an answer.
cat > apps/shelf/index.html <<'PAGE'
<!doctype html>
<meta charset="utf-8">
<title>shelf</title>
<link rel="stylesheet" href="style.css">
<p>shelf</p>
<script src="main.js"></script>
PAGE
printf 'html { background: #00c000; }\n' > apps/shelf/style.css
cat > apps/shelf/main.js <<'PAGE'
const root = document.documentElement;
let leaked = false;
const paint = colour => { if (!leaked) root.style.background = colour; };
const leak = () => { leaked = true; root.style.background = '#c00000'; };
paint('#0000c0');
for (const url of ['http://127.0.0.1:4999/fetch', 'https://127.0.0.1:4999/fetch']) {
  try { fetch(url, { mode: 'no-cors' }).then(leak, () => {}); } catch {}
}
try { const image = new Image(); image.onload = leak; image.src = 'http://127.0.0.1:4999/image'; } catch {}
try { const socket = new WebSocket('ws://127.0.0.1:4999/socket'); socket.onopen = leak; } catch {}
try { navigator.sendBeacon('http://127.0.0.1:4999/beacon', 'x'); } catch {}
try { const link = document.createElement('a'); link.href = '#'; link.ping = 'http://127.0.0.1:4999/ping'; document.body.append(link); link.click(); } catch {}
try { const request = new XMLHttpRequest(); request.onload = leak; request.open('GET', 'http://127.0.0.1:4999/xhr'); request.send(); } catch {}
sanukite.onEvent(event => {
  if (event.event === 'saved') paint('#c000c0');
  if (event.event === 'rejected') paint('#c0c000');
});
(async () => {
  const note = await sanukite.pickNote();
  const { text, version } = await sanukite.readNote(note.id);
  await sanukite.proposeEdit(note.id, version, text + 'page line\n');
  paint('#00c0c0');
})().catch(() => paint('#404040'));
PAGE
printf '{"op":"index","root":"%s/apps"}' "$work" | "$bin/sanukite" call | grep -q '"count":1'
# Any connection to this port leaves a file, whatever the page sees of the answer.
busybox nc -ll -p 4999 -e /bin/touch "$work/reached" &
listener=$!
sleep 0.5
busybox nc 127.0.0.1 4999 </dev/null >/dev/null 2>&1 || :
wait_for test -e reached
rm reached
# GTK 4 draws a second window only after the configuration event a window manager sends. The
# window manager gives the newest window the keyboard, so the keys below need no target.
# A desktop draws with the GL renderer of GTK. With a software GL that takes minutes on an
# emulated processor, so the renderer above stays unless the caller asks for the other one.
if [ -n "${SANUKITE_SMOKE_GL:-}" ]; then unset GSK_RENDERER; fi
"$(command -v dwm || command -v dwm.default)" &
manager=$!
sleep 1
focused() { xdotool getwindowfocus getwindowname 2>/dev/null | grep -q -- "$1"; }
# A page takes longer than a native window: its web processes start, and an emulated
# processor draws it in software.
await() {
    n=0
    until "$@" >/dev/null 2>&1; do
        n=$((n+1))
        if [ "$n" -gt 200 ]; then
            echo "Timed out waiting for $*"
            echo "Focused window: $(xdotool getwindowfocus getwindowname 2>&1 || :)"
            return 1
        fi
        sleep 0.3
    done
}
# Runs the command that a search of the palette for Japanese text puts first. xdotool lends
# one key to each character outside the layout in turn. A slow client reads a key after the
# next loan, so the search gets few characters, slowly. The palette also missed the first
# character when the typing began as soon as it had the keyboard: in a guest on WHPX, 3 of
# 12 such searches for 承認 ran the command that 認 alone puts first, and none of 12 that
# began a second later.
palette() {
    xdotool key ctrl+p
    await focused "^${2:-コマンド}$"
    sleep 1
    xdotool type --delay 200 "$1"
    sleep 1
    xdotool key Return
}
word() { hexdump -s "$2" -n 4 -e '4/1 "%u " "\n"' "$1" | awk '{print (($1*256+$2)*256+$3)*256+$4}'; }
# The colour of the page as rrggbb: one pixel in the lower half of its window, below every
# dialog the client opens. The dump is of the window itself. GTK gives its windows a depth of
# 32 on a screen of 24, and a dump of the root window does not hold all of them: the dialogs
# of the client were missing from it.
colour() {
    xwd -id "$sheet" -silent > sheet.xwd
    offset=$(( $(word sheet.xwd 0) + $(word sheet.xwd 76) * 12 + $(word sheet.xwd 20) * 2 / 3 * $(word sheet.xwd 48) + $(word sheet.xwd 16) / 2 * $(word sheet.xwd 44) / 8 ))
    hexdump -s "$offset" -n 3 -e '3/1 "%02x" "\n"' sheet.xwd | awk '{print substr($1,5,2) substr($1,3,2) substr($1,1,2)}'
}
shows() { test "$(colour)" = "$1"; }
# The button of the news, which lies over the lower edge of the page in the middle between the
# list and the right edge. How wide the news is depends on the font, so this presses from the
# middle to the right until the rest of the line holds.
take_back() {
    eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
    across=40
    while [ "$across" -lt 340 ]; do
        xdotool mousemove $((X + (WIDTH + 246) / 2 + across)) $((Y + HEIGHT - 71)) click 1
        sleep 0.5
        if "$@"; then return 0; fi
        across=$((across + 30))
    done
    await "$@"
}
"$desktop/sanukite-desktop" "$work/apps" &
client=$!
await focused 'Sanukite'
sleep 1
palette HTML
await focused '^HTML アプリとソース$'
sleep 1
xdotool type --delay 50 index
sleep 1
xdotool key Return
await focused 'index.html .*Sanukite'
sheet=$(xdotool getwindowfocus)
await shows 00c000
sleep 3
shows 00c000
test ! -e reached
echo 'Granting this version, then picking a note and approving the change the page proposed'
xdotool key ctrl+r
await focused 'を実行$'
xdotool key Tab
sleep 0.5
xdotool key space
# The script runs only after the client has seen that a page cannot reach two sockets.
await focused 'に渡すノート'
await shows 0000c0
xdotool type --delay 50 card
sleep 1
xdotool key Return
await focused '^変更の提案$'
sleep 1
cmp -s apps/card.md - <<'NOTE'
# Card

original line
NOTE
xdotool key space
sleep 1
# The button that approves the selection is the last one of the dialog.
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
await grep -q 'page line' apps/card.md
sleep 1
xdotool key Escape
await shows c000c0
echo 'Stopping the page when one of its files changes, without any request leaving it'
printf '// changed\n' >> apps/shelf/main.js
await shows 00c000
test ! -e reached
await focused 'index.html .*Sanukite'
xdotool key ctrl+w
no_page() { ! pgrep -f WebKitWebProcess; }
await no_page
echo 'Opening the app again from a Markdown link of a saved note'
# The core resolves a Markdown link against the folder of the note and reports "./" and the
# path from the Vault root, so the note needs a path before the link is followed.
await focused 'Sanukite'
xdotool type --delay 50 '[shelf](shelf/index.html)'
xdotool key ctrl+s
await focused '\.md .*Sanukite'
sleep 1
xdotool key Left ctrl+Return
await focused 'index.html .*Sanukite'
xdotool key ctrl+w
await no_page

echo 'Completing a link with Tab, and keeping the typed text after Escape hides the candidates'
kill "$client"
wait "$client" 2>/dev/null || :
client=
mkdir -p links "$XDG_DATA_HOME/applications" "$XDG_DATA_HOME/mime" "$XDG_CONFIG_HOME"
printf '# Far heading\n' > links/destination.md
printf 'See [[destination]]\n\n#harvest\n' > links/first.md
printf 'Also [[destination]] here\n' > links/second.md
cp notes/pixel.png links/pixel.png
# The desktop of this test knows one type and one program for it. The program records the
# file it is given instead of showing the picture.
printf '50:image/png:*.png\n' > "$XDG_DATA_HOME/mime/globs2"
cat > viewer.sh <<VIEWER
#!/bin/sh
printf '%s' "\$1" > "$work/opened"
VIEWER
chmod 700 viewer.sh
cat > "$XDG_DATA_HOME/applications/sanukite-smoke-viewer.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Smoke viewer
Exec=$work/viewer.sh %f
MimeType=image/png;
ENTRY
printf '[Default Applications]\nimage/png=sanukite-smoke-viewer.desktop\n' > "$XDG_CONFIG_HOME/mimeapps.list"
printf '{"op":"index","root":"%s/links"}' "$work" | "$bin/sanukite" call > /dev/null
"$desktop/sanukite-desktop" "$work/links" &
client=$!
await focused 'Sanukite'
sleep 2
xdotool type --delay 50 linknote
xdotool key Return
xdotool type --delay 50 '[[dest'
sleep 2
xdotool key Tab
sleep 1
xdotool key Return
xdotool type --delay 50 '[[dest'
sleep 2
xdotool key Escape Tab
xdotool type --delay 50 kept
xdotool key Return
echo 'Writing a list that goes on with Enter and ends with an empty item'
xdotool key ctrl+shift+8
xdotool type --delay 50 one
xdotool key Return Tab
xdotool type --delay 50 two
# The empty item goes one level up first, then the list ends.
xdotool key Return Return Return
echo 'Completing a tag with Tab, and breaking the line with Enter after Escape'
xdotool type --delay 50 '#harv'
sleep 2
xdotool key Tab Return
xdotool type --delay 50 '#harv'
sleep 2
xdotool key Escape
xdotool type --delay 50 e
sleep 1
xdotool key Return
echo 'Opening an attachment with the program the desktop names for its type'
xdotool type --delay 50 '![[pixel.png]]'
xdotool key ctrl+s
await focused '\.md .*Sanukite'
sleep 1
note=$(grep -Fl linknote links/*.md)
grep -Fxq '[[destination]]' "$note"
grep -Eq '^\[\[dest[[:space:]]+kept$' "$note"
grep -Fxq -- '- one' "$note"
grep -Fxq -- '    - two' "$note"
grep -Fxq '#harvest' "$note"
grep -Fxq '#harve' "$note"
grep -Fxq '![[pixel.png]]' "$note"
test ! -e opened
xdotool key Left ctrl+Return
await test -s opened
test "$(cat opened)" = "$work/links/pixel.png"
echo 'Renaming the linked note with the links in three notes, and taking back both'
xdotool key ctrl+shift+f
xdotool type --delay 50 destination
sleep 2
xdotool key Return
await focused 'destination.md'
sleep 1
rename_to() {
    xdotool key F2
    await focused '^名前を変更$'
    sleep 1
    # The keyboard is on the field, with the old name selected.
    xdotool type --delay 50 "$1"
    sleep 1
    eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
    xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
    await focused "$1.md"
}
# Every link leads to the note of this name, and no change waits for anybody.
pending() { printf '{"op":"proposals","root":"%s/links"}' "$work" | "$bin/sanukite" call; }
linked() {
    grep -Fxq '# Far heading' "links/$1.md" &&
        grep -Fxq "See [[$1]]" links/first.md &&
        grep -Fxq "Also [[$1]] here" links/second.md &&
        grep -Fxq "[[$1]]" "$note" &&
        test "$(pending)" = '{"data":[],"ok":true}'
}
rename_to moved
await linked moved
grep -Eq '^\[\[dest[[:space:]]+kept$' "$note"
test ! -e links/destination.md
take_back linked destination
test ! -e links/moved.md
await focused 'destination.md'
sleep 1

echo 'Taking back the links of a second rename from the list of approvals'
rename_to again
await linked again
test ! -e links/destination.md
sleep 1
palette 承認
await focused '^承認履歴$'
sleep 1
# The keyboard starts on the button that selects every change of the group.
xdotool key space
sleep 1
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
await grep -Fxq 'See [[destination]]' links/first.md
await grep -Fxq 'Also [[destination]] here' links/second.md
await grep -Fxq '[[destination]]' "$note"
grep -Eq '^\[\[dest[[:space:]]+kept$' "$note"
grep -Fxq '# Far heading' links/again.md
xdotool key Escape

echo 'Loading what another program wrote to the open note'
sleep 1
await focused 'again.md'
xdotool key ctrl+shift+f
xdotool type --delay 50 again
sleep 2
xdotool key Return
await focused 'again.md'
sleep 1
# An editor replaces the file with a new one of the same name.
printf '# Far heading\n\nwritten outside\n' > links/.again.new
mv links/.again.new links/again.md
sleep 2
xdotool key ctrl+End
xdotool type --delay 50 'after reload'
xdotool key ctrl+s
await grep -Fxq 'after reload' links/again.md
grep -Fxq 'written outside' links/again.md

echo 'Keeping both texts when the other program writes during typing'
xdotool key Return
# Each key puts the save off, so the note has unsaved text when the file changes.
xdotool type --delay 120 'typed during the other write' &
typing=$!
sleep 1.5
printf '# Far heading\n\nwritten outside again\n' > links/again.md
wait "$typing"
sleep 2
outside() { printf '# Far heading\n\nwritten outside again\n' | cmp -s - links/again.md; }
outside
printf '{"op":"drafts","root":"%s/links"}' "$work" | "$bin/sanukite" call | grep -Fq 'typed during the other write'
# The text at hand is the first of the drafts, and the button in the middle keeps it as another note.
palette 下書き
await focused '^下書きと履歴$'
sleep 2
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 190)) $((Y + HEIGHT - 21)) click 1
# The new note has the text of the window: what the first write left and what was typed since.
kept() {
    for file in links/*.md; do
        if [ "$file" != links/again.md ] && grep -Fxq 'typed during the other write' "$file"; then
            grep -Fxq 'written outside' "$file"
            return
        fi
    done
    return 1
}
await kept
outside
# The text is a note now. A draft of it would hold back the sync of the note it was typed in.
without_drafts() { printf '{"op":"drafts","root":"%s/links"}' "$work" | "$bin/sanukite" call | grep -Fxq '{"data":[],"ok":true}'; }
await without_drafts

echo 'Joining what another program writes to other lines during typing'
printf '# Joined\n\nfirst\n\n1. one\n2. two\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nlast' > links/joined.md
sleep 3
xdotool key ctrl+shift+f
xdotool type --delay 50 joined
sleep 2
xdotool key Return
await focused 'joined.md'
sleep 1
xdotool key ctrl+End
xdotool type --delay 120 ' and typed meanwhile' &
typing=$!
sleep 1.2
sed -i 's/^first$/first from outside/' links/joined.md
wait "$typing"
xdotool key ctrl+s
await grep -Fxq 'last and typed meanwhile' links/joined.md
grep -Fxq 'first from outside' links/joined.md
sleep 1

echo 'Moving a numbered line and adding a row to a table'
xdotool key ctrl+Home Down Down Down Down alt+Down
xdotool key ctrl+s
await grep -Fxq '1. two' links/joined.md
grep -Fxq '2. one' links/joined.md
xdotool key ctrl+Home Down Down Down Down Down Down Down Down Down End Left Left
palette 下に行を挿入
sleep 1
xdotool type --delay 60 row
xdotool key ctrl+s
await grep -Fxq '| row |  |' links/joined.md
echo 'Following the open note to its new name, and leaving the next note alone once it is deleted'
mv links/joined.md links/followed.md
await focused 'followed.md'
xdotool type --delay 60 more
xdotool key ctrl+s
await grep -Fxq '| rowmore |  |' links/followed.md
test ! -e links/joined.md
rm links/followed.md
sleep 4
if focused 'followed.md'; then exit 1; fi
xdotool type --delay 60 nowhere
sleep 2
if grep -rq nowhere links/*.md; then exit 1; fi

echo 'Following two open notes into the new name of their folder'
mkdir links/trip
for name in harbour market; do printf '# Visit %s\n' "$name" > "links/trip/$name.md"; done
sleep 3
for name in market harbour; do
    xdotool key ctrl+o
    sleep 1
    xdotool type --delay 50 "$name"
    sleep 1
    xdotool key Return
    await focused "$name.md"
    sleep 1
done
xdotool key ctrl+End
xdotool type --delay 60 boats
await grep -Fxq boats links/trip/harbour.md
mv links/trip links/journey
sleep 6
xdotool type --delay 60 more
await grep -Fxq boatsmore links/journey/harbour.md
xdotool key ctrl+shift+Tab
await focused 'market.md'
sleep 1
xdotool key ctrl+End
xdotool type --delay 60 fish
await grep -Fxq fish links/journey/market.md
test ! -e links/trip
echo 'Saving by itself what was written while the folder of the vault was away'
mv links drive
xdotool type --delay 60 er
sleep 2
xdotool type --delay 60 man
sleep 2
mv drive links
await grep -Fxq fisherman links/journey/market.md
xdotool key ctrl+w
sleep 1
xdotool key ctrl+w
sleep 1
rm -r links/journey
sleep 2

echo 'Going past the tab of a note that cannot be read, and closing the one beside it'
for name in reed moss fern; do
    printf '# %s\n' "$name" > "links/$name.md"
    sleep 2
    xdotool key ctrl+o
    sleep 1
    xdotool type --delay 50 "$name"
    sleep 1
    xdotool key Return
    await focused "$name.md"
    sleep 1
done
printf '\202\240\n' > links/moss.md
sleep 3
xdotool key ctrl+shift+Tab
await focused 'reed.md'
sleep 1
xdotool key ctrl+Tab
await focused 'fern.md'
sleep 1
xdotool key ctrl+w
await focused 'reed.md'
sleep 1
xdotool key ctrl+w
sleep 2
if focused 'reed.md'; then exit 1; fi
rm links/reed.md links/moss.md links/fern.md
sleep 3

echo 'Following the tabs of notes that were only read, while a note of another folder is open'
mkdir links/shelf
for name in lamp vase; do printf '# Look at the %s\n' "$name" > "links/shelf/$name.md"; done
printf '# Sit on the porch\n' > links/porch.md
sleep 3
for name in lamp vase porch; do
    xdotool key ctrl+o
    sleep 1
    xdotool type --delay 50 "$name"
    sleep 1
    xdotool key Return
    await focused "$name.md"
    sleep 1
done
mv links/shelf links/cupboard
sleep 7
xdotool key ctrl+shift+Tab
await focused 'vase.md'
sleep 1
xdotool key ctrl+End
xdotool type --delay 60 blue
await grep -Fxq blue links/cupboard/vase.md
test ! -e links/shelf
for name in vase lamp porch; do
    xdotool key ctrl+w
    sleep 1
done
rm -r links/cupboard links/porch.md
sleep 2

echo 'Listing notes that another program adds, one of them in a new folder'
for name in early middle; do printf '# Record\n' > "links/$name.md"; done
mkdir links/later
sleep 3
printf '[jump](#Far%%20heading)\nFar heading\n# Far heading\n' > links/later/late.md
sleep 3
for name in early middle late; do
    xdotool key ctrl+shift+f
    xdotool type --delay 50 "$name"
    sleep 2
    xdotool key Return
    await focused "$name.md"
    sleep 1
done
echo 'Going to the outline with its keys, and from there to the heading'
xdotool key ctrl+Home ctrl+shift+o
sleep 1
xdotool key Return
sleep 1
xdotool type --delay 60 here
await grep -Fxq 'here# Far heading' links/later/late.md
xdotool key ctrl+z
await grep -Fxq '# Far heading' links/later/late.md
xdotool key alt+Left
sleep 1
echo 'Opening the heading rather than a mention of it, then returning to the link'
xdotool key ctrl+Home Right ctrl+Return
sleep 1
xdotool type --delay 60 mark
xdotool key ctrl+s
await grep -Fxq 'mark# Far heading' links/later/late.md
xdotool key alt+Left
sleep 1
xdotool type --delay 60 back
xdotool key ctrl+s
await grep -Fxq '[backjump](#Far%20heading)' links/later/late.md
echo 'Passing over a note that another program deleted, on the way back and when a tab closes'
rm links/middle.md
sleep 2
xdotool key alt+Left
await focused 'early.md'
sleep 1
xdotool key ctrl+shift+f ctrl+a
xdotool type --delay 50 late
sleep 2
xdotool key Return
await focused 'late.md'
sleep 1
xdotool key ctrl+w
await focused 'early.md'
rm -r links/early.md links/later

kill "$client"
wait "$client" 2>/dev/null || :
client=
echo 'Opening settings and creating a note from the empty file tree in English'
mkdir editor
SANUKITE_LANGUAGE=en "$desktop/sanukite-desktop" "$work/editor" > editor.log 2>&1 &
client=$!
await focused '^Untitled .*Sanukite'
sleep 1
editor_window=$(xdotool getwindowfocus)
xdotool key ctrl+comma
await focused '^Settings$'
sleep 1
xdotool key Escape
await focused '^Untitled .*Sanukite'
eval "$(xdotool getwindowgeometry --shell "$editor_window")"
xdotool mousemove $((X + 90)) $((Y + HEIGHT / 2)) click 3
sleep 1
xdotool key --delay 100 Home Return
await focused '^New note$'
sleep 1
xdotool type --delay 60 first
xdotool key Return
await focused '^first\.md .*Sanukite'
await test -f editor/first.md
test ! -s editor/first.md
echo 'Formatting, then finding and replacing text within the note'
xdotool type --delay 60 'fox red fox'
xdotool key --delay 120 ctrl+Home shift+Right shift+Right shift+Right ctrl+b
await grep -Fxq '**fox** red fox' editor/first.md
xdotool key --delay 120 ctrl+b ctrl+i
await grep -Fxq '*fox* red fox' editor/first.md
xdotool key --delay 120 ctrl+i ctrl+Home ctrl+h
sleep 1
xdotool type --delay 80 fox
xdotool key Tab
xdotool type --delay 80 sky
xdotool key Return
await grep -Fxq 'sky red fox' editor/first.md
xdotool key ctrl+Return
await grep -Fxq 'sky red sky' editor/first.md
xdotool key --delay 150 Escape ctrl+z
await grep -Fxq 'sky red fox' editor/first.md
echo 'Creating a folder and checking the open tab follows a move'
xdotool key ctrl+shift+n
await focused '^New folder$'
sleep 1
xdotool type --delay 60 books
xdotool key Return
await test -d editor/books
await focused '^first\.md .*Sanukite'
sleep 1
xdotool key F2
await focused '^Rename$'
sleep 1
xdotool key ctrl+a
xdotool type --delay 60 books/first
xdotool key Return
await focused '^books/first\.md .*Sanukite'
await grep -Fxq 'sky red fox' editor/books/first.md
test ! -e editor/first.md
xdotool key ctrl+n
await focused '^Untitled .*Sanukite'
xdotool type --delay 80 second
xdotool key ctrl+s
await focused '^second\.md .*Sanukite'
await grep -Fxq second editor/*.md
xdotool key ctrl+Tab
await focused '^books/first\.md .*Sanukite'
echo 'Undoing in a tab that was renamed and left for another one'
sleep 1
xdotool key ctrl+z
await grep -Fxq 'fox red fox' editor/books/first.md
xdotool key ctrl+shift+z
await grep -Fxq 'sky red fox' editor/books/first.md
xdotool key ctrl+w
await focused '^second\.md .*Sanukite'
echo 'Reopening a tab and returning by history'
xdotool key ctrl+shift+t
await focused '^books/first\.md .*Sanukite'
xdotool key alt+Left
await focused '^second\.md .*Sanukite'
xdotool key alt+Right
await focused '^books/first\.md .*Sanukite'
xdotool key ctrl+w
await focused '^second\.md .*Sanukite'
echo 'Filtering settings, changing one and taking it back, and opening graph view'
# Finds a setting, and presses these keys in its control.
setting() {
    xdotool key ctrl+comma
    await focused '^Settings$'
    sleep 1
    xdotool type --delay 70 "$1"
    sleep 1
    shift
    xdotool key --delay 200 Tab Tab "$@"
    sleep 1
    xdotool key Escape
    await focused 'Sanukite$'
}
kept() { grep -Fq "$1" data/sanukite/desktop.json; }
setting 'character count' space
await kept '"show_count":false'
# The arrow that takes a changed setting back stands before its control.
setting 'character count' space
await kept '"show_count":true'
echo 'Changing the keys of a command, being told of a clash, and taking them back'
# The first Escape gives up the keys.
setting 'suggested changes' space ctrl+b Escape
if kept '"changes":'; then echo 'Two commands got the same keys'; exit 1; fi
# After a clash the button waits for other keys.
setting 'suggested changes' space ctrl+b ctrl+shift+5
await kept '"changes":"<Ctrl><Shift>5"'
xdotool key ctrl+shift+5
await focused '^Suggested changes$'
sleep 1
xdotool key Escape
await focused 'Sanukite$'
setting 'suggested changes' space
await kept '"keys":{}'
setting 'auto-save' space Down Down Return
await kept '"save_delay":1000'
setting 'auto-save' space
await kept '"save_delay":300'
setting 'new note location' space Down Return
await kept '"new_note_in_folder":true'
setting 'new note location' Tab space Up Return
await kept '"new_note_in_folder":false'
xdotool key ctrl+g
await focused '^Graph$'
sleep 2
xdotool type --delay 70 first
sleep 1
xdotool key Escape
await focused '^second\.md .*Sanukite'
echo 'Going on in the text after a window closes, and in the list after an entry is renamed'
xdotool key ctrl+comma
await focused '^Settings$'
sleep 1
xdotool key Escape
await focused '^second\.md .*Sanukite'
xdotool key ctrl+End
xdotool type --delay 80 ' back'
await grep -Fxq 'second back' editor/*.md
xdotool key ctrl+a
xdotool type --delay 80 second
await grep -Fxq second editor/*.md
# The search field, two buttons, and the list, where the folder comes first.
xdotool key --delay 200 ctrl+shift+f Tab Tab Tab Home F2
await focused '^Rename$'
sleep 1
xdotool key ctrl+a
xdotool type --delay 80 shelf
xdotool key Return
await test -d editor/shelf
await focused '^second\.md .*Sanukite'
sleep 2
xdotool key F2
await focused '^Rename$'
sleep 1
xdotool key ctrl+a
xdotool type --delay 80 books
xdotool key Return
await test -d editor/books
await focused '^second\.md .*Sanukite'
echo 'Deleting a folder with its note, and bringing it back at once and from the list'
delete_books() {
    xdotool key --delay 200 ctrl+shift+f Tab Tab Tab Home Delete
    await focused '^Delete “books”?$'
    sleep 1
    xdotool key Return
    await test ! -e editor/books
    await focused '^second\.md .*Sanukite'
    sleep 1
}
delete_books
take_back test -f editor/books/first.md
grep -Fxq 'sky red fox' editor/books/first.md
sleep 1
delete_books
palette 'restore deleted' Commands
await focused '^Restore deleted notes$'
sleep 1
# The folder is the first one, and Enter brings it back without another question.
xdotool key Return
await test -f editor/books/first.md
await focused '^second\.md .*Sanukite'
sleep 1
echo 'Pasting the words of the clipboard with the keys for plain text'
# The keyboard is still in the list of notes.
xdotool key --delay 200 ctrl+shift+f Escape
xdotool key --delay 150 ctrl+a ctrl+c ctrl+End ctrl+shift+v
await grep -Fxq secondsecond editor/*.md
xdotool key ctrl+a
xdotool type --delay 80 second
await grep -Fxq second editor/*.md
xdotool key --delay 200 ctrl+shift+f Escape
echo 'Opening a note by its name, and making the one that nobody has written yet'
xdotool key ctrl+o
await focused '^Open note$'
sleep 1
xdotool type --delay 70 FIR
sleep 1
xdotool key Return
await focused '^books/first\.md .*Sanukite'
xdotool key ctrl+o
await focused '^Open note$'
sleep 1
# With nothing typed, the note before this one comes first.
xdotool key Return
await focused '^second\.md .*Sanukite'
xdotool key ctrl+o
await focused '^Open note$'
sleep 1
xdotool type --delay 70 books/third
sleep 1
xdotool key Return
await focused '^books/third\.md .*Sanukite'
await test -f editor/books/third.md
# Three tabs are open. Each press of a quick row counts, so four of them lead to the next one.
xdotool key --delay 20 ctrl+Tab ctrl+Tab ctrl+Tab ctrl+Tab
sleep 2
xdotool key ctrl+shift+Tab
await focused '^books/third\.md .*Sanukite'
xdotool key ctrl+w
await focused 'Sanukite$'
sleep 1
xdotool key ctrl+w
await focused '^second\.md .*Sanukite'
rm editor/books/third.md
# The dictionaries are optional, for the program and for this test.
if [ -n "$(find /usr/lib /lib -name 'libenchant-2.so.2' 2>/dev/null)" ] && [ -n "$(find /usr/share/hunspell -name 'en_*.dic' 2>/dev/null)" ]; then
    echo 'Marking a misspelled word, correcting it from the menu as one step, and turning the marks off'
    # The dots below a word have the color of errors, which nothing else in the window has.
    marks() {
        xwd -id "$editor_window" -silent > marks.xwd
        test "$(LC_ALL=C grep -aoF "$(printf '\036\046\263')" marks.xwd | wc -l)" -gt 5
    }
    plain() { ! marks; }
    printf 'We arived by sunrise.' > editor/spelling.md
    cp editor/spelling.md before-spelling.md
    sleep 2
    xdotool key ctrl+o
    await focused '^Open note$'
    sleep 1
    xdotool type --delay 70 spelling
    sleep 1
    xdotool key Return
    await focused '^spelling\.md .*Sanukite'
    sleep 2
    plain
    setting 'spell check' space
    await kept '"spell_check":true'
    await marks
    # The menu begins with the suggestions, and the first one has the keyboard.
    xdotool key --delay 120 ctrl+Home ctrl+Right Right Right shift+F10
    sleep 3
    xdotool key Return
    await grep -Fxq 'We arrived by sunrise.' editor/spelling.md || { cat editor/spelling.md; exit 1; }
    await plain
    xdotool key ctrl+z
    await cmp -s before-spelling.md editor/spelling.md
    # The word gets its mark again when the caret leaves it.
    xdotool key End
    await marks
    setting 'spell check' space
    await kept '"spell_check":false'
    await plain
    cmp before-spelling.md editor/spelling.md
    xdotool key ctrl+w
    await focused '^second\.md .*Sanukite'
    rm editor/spelling.md
else
    echo 'Skipping the spell check: it needs libenchant-2-2 and hunspell-en-us'
fi
echo 'Editing note properties and undoing the change'
doc=$(grep -Flx 'second' editor/*.md)
cp "$doc" before-property.md
xdotool key ctrl+semicolon
await focused '^Add property$'
sleep 1
xdotool type --delay 70 status
xdotool key --delay 100 Tab Tab
xdotool type --delay 70 draft
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
await focused '^second\.md .*Sanukite'
await grep -q 'status.*draft' "$doc"
sleep 1
xdotool key ctrl+z
await cmp -s before-property.md "$doc"
echo 'Searching the vault using hierarchical tags'
printf '#places/weekend\n' > editor/tagged.md
xdotool key F5
sleep 2
palette tags Commands
await focused '^Tags$'
sleep 1
xdotool key Return
await focused '^second\.md .*Sanukite'
sleep 1
xdotool key Return
await focused '^tagged\.md .*Sanukite'
xdotool key alt+Left
await focused '^second\.md .*Sanukite'
xdotool key --delay 100 ctrl+shift+f Escape
sleep 1
echo 'Following an unresolved internal link only creates a file after confirmation'
xdotool key --delay 100 ctrl+End Return
xdotool type --delay 70 '[[later]]'
xdotool key --delay 100 Left ctrl+Return
await focused '^Create note?$'
xdotool key Escape
await focused '^second\.md .*Sanukite'
test ! -e editor/later.md
xdotool key ctrl+Return
await focused '^Create note?$'
sleep 1
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
await focused '^later\.md .*Sanukite'
await test -f editor/later.md
test ! -s editor/later.md
xdotool key alt+Left
await focused '^second\.md .*Sanukite'
echo 'Opening a link with one click while writing, and only selecting a word with two'
printf '[[other]] leads on\n\nend' > editor/click.md
xdotool key F5
sleep 2
xdotool key ctrl+o
await focused '^Open note$'
sleep 1
xdotool type --delay 70 click
sleep 1
xdotool key Return
await focused '^click\.md .*Sanukite'
sleep 1
xdotool key ctrl+End
sleep 1
# The link begins the first line of the page.
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + 300)) $((Y + 121)) click --repeat 2 --delay 90 1
sleep 1
focused '^click\.md .*Sanukite'
xdotool type --delay 60 second
await grep -Fxq '[[second]] leads on' editor/click.md
xdotool key ctrl+End
sleep 1
xdotool mousemove $((X + 300)) $((Y + 121)) click 1
await focused '^second\.md .*Sanukite'
echo 'Bookmarking this note and inserting a template into the daily note'
mkdir editor/Templates
printf '{{title}} {{date}} {{time}}\n' > editor/Templates/entry.md
palette 'add bookmark' Commands
await focused '^second\.md .*Sanukite'
today=$(date '+%Y-%m-%d')
palette daily Commands
await focused "^$today.md .*Sanukite"
palette template Commands
await focused '^Insert template$'
sleep 1
xdotool key Return
await grep -Eq "^$today $today [0-9]{2}:[0-9]{2}$" "editor/$today.md"
palette bookmarks Commands
await focused '^Bookmarks$'
sleep 1
xdotool key Return
await focused '^second\.md .*Sanukite'
echo 'Finding an unlinked alias, then reading embeds without changing Markdown'
printf '%s\n' '---' 'aliases: [Dispatch]' '---' '# Agenda' 'Minutes body' > editor/minutes.md
printf 'Start Dispatch end\n' > editor/context.md
printf '![[minutes]]\n![[minutes#Agenda]]\n![[missing]]\n' > editor/view.md
printf '\n- **one**\n  1. two\n- [ ] three\n\n| name | note |\n|:--|--:|\n| a | [[minutes]] |\n\n---\n\nend[^1]\n\n[^1]: note\n' >> editor/view.md
cp editor/view.md before-view.md
xdotool key F5
sleep 2
xdotool key ctrl+shift+f
xdotool type --delay 60 'file:minutes.md'
xdotool key Return
await focused '^minutes\.md .*Sanukite'
palette 'unlinked' Commands
sleep 1
# The name of the note comes first, then the sentence that selects its words.
xdotool key --delay 120 Tab Tab Return
await focused '^context\.md .*Sanukite'
xdotool type --delay 60 meeting
await grep -Fxq 'Start meeting end' editor/context.md
xdotool key ctrl+shift+f
xdotool type --delay 60 'file:view.md'
xdotool key Return
await focused '^view\.md .*Sanukite'
xdotool key ctrl+e
sleep 1
xdotool key --delay 200 ctrl+shift+e ctrl+e
sleep 1
cmp -s before-view.md editor/view.md
echo 'Exporting the note with its embeds and its table as a PDF'
palette 'as pdf' Commands
await focused '^Export as PDF'
sleep 1
xdotool type --delay 40 "$work/view"
xdotool key Return
await grep -aq '^%%EOF' view.pdf
test "$(head -c 5 view.pdf)" = '%PDF-'
await focused '^view\.md .*Sanukite'
cmp -s before-view.md editor/view.md
echo 'Deleting a note and bringing it back'
accept() {
    sleep 1
    eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
    xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
}
palette delete Commands
await focused '^Delete note?$'
accept
await test ! -e editor/view.md
await focused 'Sanukite$'
sleep 1
# News lies over the lower edge of the page, in the middle between the list and the right edge.
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + (WIDTH + 246) / 2 + 45)) $((Y + HEIGHT - 71)) click 1
await cmp -s before-view.md editor/view.md
await focused '^view\.md .*Sanukite'
echo 'Closing with text that cannot be saved keeps it as a draft'
sleep 1
# Every line is another one, so that the change is no other line's.
sed -i 's/$/ outside/' editor/view.md
cp editor/view.md outside-view.md
xdotool type --delay 60 mine
sleep 1
xdotool key ctrl+q
await focused '^The note could not be saved$'
accept
wait "$client"
cmp -s outside-view.md editor/view.md
printf '{"op":"drafts","root":"%s/editor"}' "$work" | "$bin/sanukite" call | grep -q mine
SANUKITE_LANGUAGE=en "$desktop/sanukite-desktop" "$work/editor" >> editor.log 2>&1 &
client=$!
await focused '^view\.md .*Sanukite'
sleep 1
echo 'Making a vault, and opening an earlier one from the list'
palette newvault Commands
await focused '^New vault$'
sleep 1
xdotool type --delay 80 shelf
sleep 1
xdotool key Return
await test -d shelf
await focused '^Untitled .*Sanukite'
sleep 1
xdotool key ctrl+alt+o
sleep 1
xdotool key Return
await focused '\.md .*Sanukite'
kill "$client"
wait "$client" 2>/dev/null || :
client=
if grep -Eq 'CRITICAL|panicked' editor.log; then cat editor.log; exit 1; fi
echo 'Listing two names that differ only in case, and leaving both files alone'
mkdir cases
printf 'upper\n' > cases/Case.md
printf 'lower\n' > cases/case.md
test "$(ls cases | wc -l)" -eq 2
listing=$(printf '{"op":"list","root":"%s/cases"}' "$work" | "$bin/sanukite" call)
printf '%s' "$listing" | grep -Fq '"Case.md"'
printf '%s' "$listing" | grep -Fq '"case.md"'
# The window takes a new note, and the two files stay as they were.
"$desktop/sanukite-desktop" "$work/cases" &
client=$!
await focused 'Sanukite'
sleep 2
xdotool type --delay 50 'written beside them'
xdotool key ctrl+s
await focused '\.md .*Sanukite'
await grep -rqFx 'written beside them' cases
test "$(cat cases/Case.md)" = upper
test "$(cat cases/case.md)" = lower
test "$(ls cases | wc -l)" -eq 3

echo 'Keeping the note, and the new text as a draft, when the disk of the Vault has no room'
core() { "$bin/sanukite" call; }
version_of() { sed -n 's/.*"version":"\([^"]*\)".*/\1/p'; }
mkdir full
# A disk of 256 KiB takes a mount, which the guest does as root and a hosted runner with sudo.
if [ "$(id -u)" = 0 ]; then
    mounter=env
elif sudo -n true 2>/dev/null; then
    mounter='sudo -n'
else
    mounter=
    echo 'Skipped: nobody here may mount a small disk'
fi
if [ -n "$mounter" ]; then
    $mounter mount -t tmpfs -o "size=256k,uid=$(id -u),gid=$(id -g),mode=700" tmpfs "$work/full"
    mounted=full
    version=$(printf '{"op":"save","root":"%s/full","path":"kept.md","version":"","text":"first text\\n"}' "$work" | core | version_of)
    test -n "$version"
    {
        printf '{"op":"save","root":"%s/full","path":"kept.md","version":"%s","text":"' "$work" "$version"
        head -c 400000 /dev/zero | tr '\0' x
        printf '"}'
    } > request.json
    if core < request.json > response.json; then echo 'The save went through'; exit 1; fi
    grep -q '"ok":false' response.json
    test "$(cat full/kept.md)" = 'first text'
    # No part of the new file stays beside the note.
    test "$(ls -A full)" = kept.md
    test "$(printf '{"op":"drafts","root":"%s/full"}' "$work" | core | wc -c)" -gt 400000
    printf '{"op":"save","root":"%s/full","path":"kept.md","version":"%s","text":"second text\\n"}' "$work" "$version" | core > /dev/null
    test "$(cat full/kept.md)" = 'second text'
    $mounter umount "$work/full"
    mounted=
fi

echo 'Leaving the note whole, old or new, and no other file, when the saving process is ended'
mkdir crash
head -c 16000000 /dev/zero | tr '\0' a > old.txt
head -c 16000000 /dev/zero | tr '\0' b > new.txt
request() {
    printf '{"op":"save","root":"%s/crash","path":"note.md","version":"%s","text":"' "$work" "$1"
    cat "$2"
    printf '"}'
}
request '' old.txt > request.json
version=$(core < request.json | version_of)
# The wait before the end doubles until a save has renamed the file. From then on it lies
# between the longest wait after which the file was not renamed and the shortest after
# which it was. The moment of the rename moves a little from run to run, so the two bounds
# are kept a few milliseconds apart.
wait_ms=8
lo=0
hi=
replaced=0
partial=0
for round in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30; do
    if cmp -s crash/note.md old.txt; then next=new.txt; else next=old.txt; fi
    request "$version" "$next" > request.json
    # The program itself is started in the background. Behind a function of this script, the
    # shell would end a copy of itself and leave the program to finish the save.
    "$bin/sanukite" call < request.json > /dev/null 2>&1 &
    saving=$!
    sleep "$((wait_ms / 1000)).$(printf '%03d' $((wait_ms % 1000)))"
    kill -9 "$saving" 2>/dev/null || :
    wait "$saving" 2>/dev/null || :
    if cmp -s crash/note.md "$next"; then
        replaced=$((replaced + 1))
        hi=$wait_ms
    elif cmp -s crash/note.md old.txt || cmp -s crash/note.md new.txt; then
        lo=$wait_ms
    else
        echo "The note is neither text after round $round: $(wc -c < crash/note.md) bytes"
        exit 1
    fi
    if [ "$(ls -A crash)" != note.md ]; then partial=$((partial + 1)); fi
    # Opening the Vault again settles what the ended process left.
    version=$(printf '{"op":"read","root":"%s/crash","path":"note.md"}' "$work" | core | version_of)
    test -n "$version"
    if [ "$(ls -A crash)" != note.md ]; then
        echo "A file stays beside the note after round $round: $(ls -A crash | tr '\n' ' ')"
        exit 1
    fi
    if [ -z "$hi" ]; then
        wait_ms=$((wait_ms * 2))
    else
        if [ $((hi - lo)) -lt 6 ]; then
            lo=$((lo > 3 ? lo - 3 : 0))
            hi=$((hi + 3))
        fi
        wait_ms=$(((lo + hi) / 2))
    fi
done
printf '{"op":"list","root":"%s/crash"}' "$work" | core | grep -Fq '"note.md"'
echo "Of 30 saves, $replaced had renamed the file, and $partial left a file that the next start removed"

echo 'Keeping a change on the device while the disk of the Server has no room'
# A second Server, with its data on a disk of 6 MiB where a mount is possible.
mkdir tight sender receiver
if [ -n "$mounter" ]; then
    $mounter mount -t tmpfs -o "size=6m,uid=$(id -u),gid=$(id -g),mode=700" tmpfs "$work/tight"
    mounted=tight
fi
"$bin/sanukite-server" --data "$work/tight" --bind 127.0.0.1 --port 0 --show-invite > tight.log &
second=$!
wait_for grep -q '^sanukite://pair' tight.log
port=$(sed -n 's/^sanukite:\/\/pair#v1|[^|]*:\([0-9]*\)|.*/\1/p' tight.log | head -n 1)
test -n "$port"
join() {
    printf '{"op":"pair","root":"%s/%s","device":"%s","invite":"%s","review":true}' "$work" "$1" "$1" "$(grep '^sanukite://pair' tight.log)" | core > "$1.json"
    grep -q '"credentials":' "$1.json"
}
waiting() { printf '{"op":"status","root":"%s/sender"}' "$work" | core | grep -q "\"pending\":$1"; }
printf 'first\n' > sender/small.md
join sender
approve_first_sync sender create 1 0
sync_call sender sync | grep -q '"sent":1'
"$bin/sanukite-server" --data "$work/tight" --show-invite pair > tight.log
join receiver
approve_first_sync receiver open 0 1
sync_call receiver sync > /dev/null
cmp sender/small.md receiver/small.md
if [ -n "$mounter" ]; then
    head -c 8000000 /dev/zero | tr '\0' x > sender/big.md
    sync_call sender sync > refused.json || :
    echo "Reply to the device: $(cut -c1-160 refused.json)"
    if grep -q '"sent":1' refused.json; then echo 'The Server took a change that its disk cannot hold'; exit 1; fi
    waiting 1
    # The Server goes on answering, and the other device is told of nothing new.
    sync_call receiver sync > /dev/null
    test ! -e receiver/big.md
    # The Server keeps every version it was sent, so the rounds below need room as well.
    $mounter mount -o remount,size=256m "$work/tight"
    sync_call sender sync | grep -q '"sent":1'
    waiting 0
    sync_call receiver sync > /dev/null
    cmp sender/big.md receiver/big.md
fi

echo 'Sending a change again after the Server was ended while it received it'
wait_ms=40
early=0
for round in 1 2 3 4 5 6 7 8; do
    if [ $((round % 2)) = 1 ]; then fill=y; else fill=z; fi
    head -c 6000000 /dev/zero | tr '\0' "$fill" > sender/huge.md
    sync_call sender sync > ended.json 2>&1 &
    sending=$!
    sleep "$((wait_ms / 1000)).$(printf '%03d' $((wait_ms % 1000)))"
    kill -9 "$second"
    wait "$second" 2>/dev/null || :
    wait "$sending" 2>/dev/null || :
    # The wait grows after a round in which the change had arrived and shrinks after one in
    # which it had not, so the Server ends close to the moment it stores the change.
    if grep -q '"sent":1' ended.json; then
        wait_ms=$((wait_ms * 4 / 5))
    else
        early=$((early + 1))
        wait_ms=$((wait_ms * 3 / 2 + 1))
    fi
    "$bin/sanukite-server" --data "$work/tight" --bind 127.0.0.1 --port "$port" > tight.log 2>&1 &
    second=$!
    sent() { sync_call sender sync > again.json && grep -q '"ok":true' again.json; }
    if ! await sent; then
        echo "Round $round, after a wait of $wait_ms ms. Reply before the end: $(cut -c1-200 ended.json)"
        echo "Reply after the restart: $(cut -c1-200 again.json)"
        echo "Server: $(tail -n 5 tight.log | cut -c1-300)"
        ls -la tight
        exit 1
    fi
    waiting 0
    sync_call receiver sync > /dev/null
    cmp sender/huge.md receiver/huge.md
done
"$bin/sanukite-server" --data "$work/tight" devices | grep -q sender
echo "Of 8 rounds, the Server was ended before it answered in $early"
kill "$second"
wait "$second" 2>/dev/null || :
second=
if [ -n "${mounted:-}" ]; then
    $mounter umount "$work/tight"
    mounted=
fi

echo 'Pairing in the window, approving the first sync there, and keeping the credentials with secret-tool'
# The client stores its credentials with secret-tool. The throwaway guest has no Secret
# Service, so a program that takes the same arguments keeps them in a file there. Elsewhere
# the test starts a keyring of its own under the temporary home, on a bus of its own, and
# leaves the keyring of the person alone. The bus starts one service on demand, the program
# with which the keyring asks for its password, and no other.
if [ ! -x /usr/bin/secret-tool ] && [ -n "${SANUKITE_GUEST_ROOT:-}" ]; then
    mkdir "$work/secrets"
    cat > /usr/bin/secret-tool <<TOOL
#!/bin/sh
action=\$1
shift
[ "\$action" = store ] && shift
file="$work/secrets/\$(printf '%s' "\$*" | sha256sum | cut -c1-32)"
case \$action in
    store) cat > "\$file" ;;
    lookup) cat "\$file" ;;
    clear) rm -f "\$file" ;;
    *) exit 2 ;;
esac
TOOL
    chmod 755 /usr/bin/secret-tool
else
    keyring=1
    prompter=/usr/share/dbus-1/services/org.gnome.keyring.SystemPrompter.service
    mkdir "$work/services"
    if [ -f "$prompter" ]; then cp "$prompter" "$work/services/"; fi
    cat > bus.conf <<BUS
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:tmpdir=$XDG_RUNTIME_DIR</listen>
  <servicedir>$work/services</servicedir>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
    set -- $(dbus-daemon --config-file="$work/bus.conf" --fork --print-address=1 --print-pid=1)
    export DBUS_SESSION_BUS_ADDRESS="$1"
    bus=$2
    printf smoke | gnome-keyring-daemon --daemonize --unlock --components=secrets > /dev/null
    # The command returns before the daemon asks the bus for the name of the Secret Service.
    # A lookup in that moment finds no owner of the name, as one run showed.
    owned() {
        dbus-send --session --dest=org.freedesktop.DBus --print-reply /org/freedesktop/DBus \
            org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets | grep -q 'boolean true'
    }
    await owned
fi
printf probe | /usr/bin/secret-tool store --label=probe application org.sanukite.Smoke
test "$(/usr/bin/secret-tool lookup application org.sanukite.Smoke)" = probe
/usr/bin/secret-tool clear application org.sanukite.Smoke
if /usr/bin/secret-tool lookup application org.sanukite.Smoke 2>/dev/null; then echo 'The secret was not cleared'; exit 1; fi
sleep 1
kill "$client"
wait "$client" 2>/dev/null || :
client=
mkdir paired
printf 'written before pairing\n' > paired/first.md
"$bin/sanukite-server" --data "$work/server" --show-invite pair > server.log
invite=$(grep '^sanukite://pair' server.log)
# The button that accepts a dialog is its last one.
last_button() {
    eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
    xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
}
"$desktop/sanukite-desktop" "$work/paired" &
client=$!
await focused 'Sanukite'
sleep 2
palette 同期と
await focused '^同期先$'
xdotool type --delay 50 Server
sleep 1
xdotool key Return
await focused '^同期先への接続$'
sleep 1
last_button
await focused '^Sanukite Server$'
sleep 1
xdotool type --delay 10 "$invite"
# The client reads the address out of the invite before it lets the person connect.
sleep 3
last_button
await focused '^同期する内容を確認$'
sleep 1
test ! -e paired/target.md
test ! -e replica/first.md
last_button
await cmp -s notes/target.md paired/target.md
cmp notes/pixel.png paired/pixel.png
"$bin/sanukite-server" --data "$work/server" devices | grep -q 'Sanukite Linux'
arrives() { sync_call replica sync > /dev/null && cmp -s "$1" "replica/${1##*/}"; }
await arrives paired/first.md
/usr/bin/secret-tool lookup application org.sanukite.Desktop vault "$work/paired" | grep -q .
echo 'Keeping the connection and its credentials after another program renames the folder, and back'
moves_to() {
    kill "$client"
    wait "$client" 2>/dev/null || :
    client=
    mv "$1" "$2"
    printf 'written after the move to %s\n' "$2" > "replica/$2.md"
    sync_call replica sync | grep -q '"sent":1'
    "$desktop/sanukite-desktop" "$work/$2" &
    client=$!
    await cmp -s "replica/$2.md" "$2/$2.md"
    /usr/bin/secret-tool lookup application org.sanukite.Desktop vault "$work/$2" | grep -q .
    if /usr/bin/secret-tool lookup application org.sanukite.Desktop vault "$work/$1" 2>/dev/null; then exit 1; fi
}
moves_to paired archive
moves_to archive paired
echo 'Receiving a later change after a restart, with the credentials the client kept'
kill "$client"
wait "$client" 2>/dev/null || :
client=
printf 'written on the other device\n' > replica/later.md
sync_call replica sync | grep -q '"sent":1'
"$desktop/sanukite-desktop" "$work/paired" &
client=$!
await cmp -s replica/later.md paired/later.md
echo 'Holding a file that another program removed, then deleting it once the person confirms'
rm paired/later.md
sync_status() {
    palette 同期と
    await focused '^同期の状態$'
    sleep 1
}
sync_status
last_button
sleep 3
sync_call replica sync > /dev/null
test -e replica/later.md
# The settings are to the left of the last button.
sync_status
eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
xdotool mousemove $((X + WIDTH - 131)) $((Y + HEIGHT - 17)) click 1
await focused '^同期の設定$'
sleep 1
xdotool type --delay 200 削除
sleep 1
xdotool key Return
await focused '^見つからないファイルを削除（1件）…$'
sleep 1
last_button
goes() { sync_call replica sync > /dev/null && ! test -e "replica/$1"; }
await goes later.md
if [ -n "${keyring:-}" ] && [ -f "$work/services/${prompter##*/}" ]; then
    echo 'Waiting while the keyring asks for its password, and receiving a change once it is given'
    kill "$client"
    wait "$client" 2>/dev/null || :
    client=
    printf 'written while the keyring was locked\n' > replica/locked.md
    sync_call replica sync | grep -q '"sent":1'
    secrets() { dbus-send --session --print-reply --dest=org.freedesktop.secrets "$@"; }
    # The keyring in which the client keeps its credentials.
    collection=$(secrets /org/freedesktop/secrets org.freedesktop.Secret.Service.ReadAlias string:default |
        sed -n 's/.*object path "\(.*\)".*/\1/p')
    test "${collection#/org/freedesktop/secrets/collection/}" != "$collection"
    secrets /org/freedesktop/secrets org.freedesktop.Secret.Service.Lock "array:objpath:$collection" > /dev/null
    locked() {
        secrets "$collection" org.freedesktop.DBus.Properties.Get \
            string:org.freedesktop.Secret.Collection string:Locked | grep -q "boolean $1"
    }
    locked true
    "$desktop/sanukite-desktop" "$work/paired" &
    client=$!
    asked() { xdotool search --onlyvisible --class gcr-prompter; }
    if ! await asked; then
        echo "Windows: $(for w in $(xdotool search --onlyvisible --name . 2>/dev/null); do xdotool getwindowname "$w"; done | tr '\n' '|')"
        ps -eo pid,args | grep -E '[g]cr-prompter|[s]ecret-tool|[g]nome-keyring' || :
        exit 1
    fi
    sleep 2
    # Nothing is received while the question is open, and the client goes on running.
    test ! -e paired/locked.md
    kill -0 "$client"
    locked true
    xdotool type --delay 100 smoke
    xdotool key Return
    await locked false
    await cmp -s replica/locked.md paired/locked.md
fi
if [ -n "${SANUKITE_CAMERA:-}" ]; then
    echo 'Reading the QR code of an invitation with a camera, and pairing with what it says'
    kill "$client"
    wait "$client" 2>/dev/null || :
    client=
    mkdir scanned
    paired=$("$bin/sanukite-server" --data "$work/server" devices | grep -c 'Sanukite Linux' || :)
    "$bin/sanukite-server" --data "$work/server" --show-invite pair > server.log
    invite=$(grep '^sanukite://pair' server.log)
    # The cameras are two of the test driver of the kernel for video. What is written to the
    # HDMI output of one comes back from its HDMI input. Both have 1280 by 720 points in the
    # same layout. The driver writes no text over the picture. A device is found by the name
    # that the driver gives it: the number of the camera, and vid-cap for its input or vid-out
    # for its output.
    node() {
        set -- "$(grep -l "^vivid-$1\$" /sys/class/video4linux/video*/name)"
        test -n "$1"
        set -- "${1%/name}"
        echo "/dev/${1##*/}"
    }
    for number in 000 001; do
        v4l2-ctl -d "$(node "$number-vid-cap")" -i 3 > /dev/null
        v4l2-ctl -d "$(node "$number-vid-cap")" -c loop_video=1 -c osd_text_mode=2
        v4l2-ctl -d "$(node "$number-vid-out")" -o 1 > /dev/null
    done
    # A picture for a camera in the file $2: the QR code of the text $1 in black on white, in
    # the layout $3. qrencode draws a module as two characters. awk writes a letter for each
    # byte, W and B for the brightness of a white and a black point and U for no colour, and
    # tr turns the letters into the bytes. A layout with the colour apart has it after the
    # brightness, half as many bytes.
    code() {
        case "$3" in
            YUYV) set -- "$1" "$2" WUWU BUBU 0 ;;
            UYVY) set -- "$1" "$2" UWUW UBUB 0 ;;
            GREY) set -- "$1" "$2" WW BB 0 ;;
            NV12|YU12) set -- "$1" "$2" WW BB 360 ;;
        esac
        qrencode -t ASCII -m 4 -o - "$1" | awk -v white="$3" -v black="$4" -v colour="$5" '
            { n = length($0) / 2; rows[NR] = $0 }
            END {
                pairs = int(720 / NR / 2); if (pairs < 1) exit 1
                for (i = 0; i < 640; i++) { blank = blank white; grey = grey "UU" }
                for (i = 0; i < pairs; i++) { dark = dark black; light = light white }
                two = length(white)
                side = int((640 - n * pairs) / 2); top = int((720 - NR * pairs * 2) / 2)
                for (i = 0; i < top; i++) printf "%s", blank
                for (r = 1; r <= NR; r++) {
                    row = substr(blank, 1, side * two)
                    for (i = 0; i < n; i++) row = row (substr(rows[r], i * 2 + 1, 1) == "#" ? dark : light)
                    row = row substr(blank, 1, (640 - side - n * pairs) * two)
                    for (i = 0; i < pairs * 2; i++) printf "%s", row
                }
                for (i = top + NR * pairs * 2; i < 720; i++) printf "%s", blank
                for (i = 0; i < colour; i++) printf "%s", grey
            }' | tr WBU '\353\020\200' > "$2"
        test "$(wc -c < "$2")" = $((640 * 720 * ${#3} + $5 * 1280))
    }
    # Shows the picture in the file $2, of the layout $3, to the camera $1 until it is ended.
    show() {
        v4l2-ctl -d "$(node "$1-vid-out")" --set-fmt-video-out=width=1280,height=720,pixelformat="$3" \
            --stream-out-mmap --stream-from="$2" --stream-loop > /dev/null 2>&1 &
        shown=$!
        cameras="${cameras:-} $shown"
    }
    # The driver takes a format for a camera only while no program has pictures from it. The
    # layout stays as it is.
    free() { v4l2-ctl -d "$(node "$1-vid-cap")" --set-fmt-video=width=1280,height=720 > /dev/null 2>&1; }
    layout() { v4l2-ctl -d "$(node "$1-vid-cap")" --get-fmt-video | grep -q "'$2'"; }
    code 'https://example.com/another-code' other.yuv YUYV
    code "$invite" invite.yuv YUYV
    show 000 other.yuv YUYV
    show 001 invite.yuv YUYV
    free 000
    free 001
    "$desktop/sanukite-desktop" "$work/scanned" &
    client=$!
    await focused 'Sanukite'
    sleep 2
    palette 同期と
    await focused '^同期先$'
    xdotool type --delay 50 Server
    sleep 1
    xdotool key Return
    await focused '^同期先への接続$'
    sleep 1
    last_button
    await focused '^Sanukite Server$'
    sleep 1
    # The keyboard starts in the field for the invitation, and the button is the next stop.
    xdotool key Tab
    sleep 1
    xdotool key space
    await focused '^招待 QR を読み取る$'
    # The first camera shows a code that is no invitation. The window stays open, and the
    # client goes on taking pictures from that camera alone.
    sleep 5
    focused '^招待 QR を読み取る$'
    if free 000; then echo 'The client takes no pictures from the first camera'; exit 1; fi
    free 001
    # The keyboard is on the button that changes the camera. With the second camera, the
    # client lets go of the first, reads the invitation, closes the window by itself and lets
    # go of the second.
    xdotool key space
    await focused '^Sanukite Server$'
    await free 000
    await free 001
    layout 001 YUYV
    # The other layouts of a picture that the client reads. The client asks a camera for the
    # layout that it has, so the second camera is given each of them in turn.
    for kind in UYVY NV12 YU12 GREY; do
        kill "$shown"
        wait "$shown" 2>/dev/null || :
        v4l2-ctl -d "$(node 001-vid-cap)" --set-fmt-video=width=1280,height=720,pixelformat="$kind"
        code "$invite" invite.yuv "$kind"
        show 001 invite.yuv "$kind"
        sleep 1
        xdotool key space
        await focused '^招待 QR を読み取る$'
        sleep 1
        xdotool key space
        await focused '^Sanukite Server$'
        await free 001
        layout 001 "$kind"
    done
    # The keyboard is still on the button that opened the window. Opened again, the window
    # shows the first camera. Its last button closes it, and the field keeps the invitation
    # that was read.
    sleep 1
    xdotool key space
    await focused '^招待 QR を読み取る$'
    sleep 3
    focused '^招待 QR を読み取る$'
    last_button
    await focused '^Sanukite Server$'
    await free 000
    sleep 1
    last_button
    await focused '^同期する内容を確認$'
    sleep 1
    last_button
    await cmp -s notes/target.md scanned/target.md
    test "$("$bin/sanukite-server" --data "$work/server" devices | grep -c 'Sanukite Linux')" = $((paired + 1))
fi
