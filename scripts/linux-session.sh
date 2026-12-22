#!/bin/sh
# Japanese input through IBus on an isolated Xvfb, then the Wayland backend of GTK under a
# headless sway. Only ephemeral fixtures are used, with a bus of the test alone.
# Needs xdotool, dbus-daemon, ibus, ibus-gtk4, ibus-mozc, sway, wtype and wl-clipboard.
set -eu
desktop=$(cd "$1" && pwd)
work=$(mktemp -d /tmp/sanukite-session.XXXXXXXX)
export HOME="$work" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache"
export XDG_CONFIG_HOME="$work/config" XDG_RUNTIME_DIR="$work/run"
export GSK_RENDERER=cairo GTK_A11Y=none GSETTINGS_BACKEND=memory
unset SANUKITE_OFFICIAL_CONFIG WAYLAND_DISPLAY SWAYSOCK
umask 077
mkdir "$work/run" "$work/ime" "$work/wayland"
cd "$work"
passed=
cleanup() {
    if [ -z "$passed" ]; then
        # What the next reader of a failed run needs: where the keyboard was and what was saved.
        echo "Focused window: $(xdotool getwindowfocus getwindowname 2>&1 || :)"
        echo "Engine: $(ibus engine 2>&1 || :)"
        echo "Engines: $(ibus list-engine 2>&1 | grep -i -A 3 japanese || :)"
        for note in ime/*.md wayland/*.md; do
            if [ -f "$note" ]; then echo "$note:"; od -c "$note" | head -n 12; fi
        done
        for log in client.log sway.log ibus.log; do
            if [ -s "$log" ]; then echo "$log:"; tail -n 25 "$log"; fi
        done
        if [ -n "${SWAYSOCK:-}" ]; then swaymsg -t get_tree 2>&1 | grep '"name"' || :; fi
    fi
    if [ -n "${input:-}" ]; then ibus exit >/dev/null 2>&1 || :; fi
    for helper in "${client:-}" "${compositor:-}" "${bus:-}"; do
        if [ -n "$helper" ]; then kill "$helper" 2>/dev/null || :; fi
    done
    cd /
    rm -rf -- "$work"
}
trap cleanup EXIT
await() {
    n=0
    until "$@" >/dev/null 2>&1; do
        n=$((n+1))
        if [ "$n" -gt 100 ]; then
            echo "Timed out waiting for $*"
            return 1
        fi
        sleep 0.3
    done
}
set -- "$desktop" $(dbus-daemon --session --fork --print-address=1 --print-pid=1)
export DBUS_SESSION_BUS_ADDRESS="$2"
bus=$3

echo 'Starting IBus with Mozc beside GTK on Xvfb'
export GTK_IM_MODULE=ibus XMODIFIERS=@im=ibus
# Mozc starts in direct input unless its settings for IBus ask for kana.
mkdir -p "$XDG_CONFIG_HOME/mozc"
cat > "$XDG_CONFIG_HOME/mozc/ibus_config.textproto" <<'MOZC'
engines {
  name : "mozc-jp"
  longname : "Mozc"
  layout : "default"
  layout_variant : ""
  layout_option : ""
  rank : 80
}
active_on_launch: True
MOZC
ibus-daemon --daemonize --replace --panel=disable > ibus.log 2>&1
input=1
await ibus list-engine
engine() { ibus engine mozc-jp && test "$(ibus engine)" = mozc-jp; }
await engine
"$desktop/sanukite-desktop" "$work/ime" > client.log 2>&1 &
client=$!
await xdotool search --onlyvisible --name 'Sanukite'
window=$(xdotool search --onlyvisible --name 'Sanukite' | head -1)
xdotool windowfocus --sync "$window"
# The engine starts with the first key it is asked about.
sleep 3
echo 'Committing kana as typed, then a conversion to kanji'
xdotool type --delay 150 nihongo
sleep 1
xdotool key Return
sleep 1
xdotool key Return
xdotool type --delay 150 nihongo
sleep 1
xdotool key space
sleep 1
xdotool key Return
sleep 1
xdotool key ctrl+s
await xdotool search --onlyvisible --name '\.md .*Sanukite'
saved() { grep -Fxq "$1" ime/*.md; }
await saved 'にほんご'
await saved '日本語'
test "$(cat ime/*.md | wc -l)" -le 2
if grep -q nihongo ime/*.md; then echo 'The keys reached the note without the input method'; exit 1; fi
kill "$client"
wait "$client" 2>/dev/null || :
client=
ibus exit
input=

echo 'Starting GTK on Wayland under a headless sway'
unset DISPLAY GTK_IM_MODULE XMODIFIERS
printf 'xwayland disable\n' > sway.conf
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway --config sway.conf > sway.log 2>&1 &
compositor=$!
socket() { ls "$XDG_RUNTIME_DIR"/wayland-? "$XDG_RUNTIME_DIR"/sway-ipc.*.sock; }
await socket
WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock | head -1)
export WAYLAND_DISPLAY SWAYSOCK
GDK_BACKEND=wayland "$desktop/sanukite-desktop" "$work/wayland" > client.log 2>&1 &
client=$!
titled() { swaymsg -t get_tree | grep -Eq "\"name\": ?\"[^\"]*$1"; }
await titled 'Sanukite'
sleep 2
echo 'Typing, saving and using the clipboard in both directions'
wtype -d 60 waylandtest
wtype -M ctrl s -m ctrl
await titled '\.md .*Sanukite'
await grep -Fxq waylandtest wayland/*.md
printf 'pasted from another program' | wl-copy
wtype -k Return
wtype -M ctrl v -m ctrl
sleep 1
wtype -M ctrl s -m ctrl
await grep -Fxq 'pasted from another program' wayland/*.md
wtype -M ctrl a -m ctrl
wtype -M ctrl c -m ctrl
copied() { test "$(wl-paste --no-newline)" = "$(printf 'waylandtest\npasted from another program')"; }
await copied
passed=1
echo SANUKITE_SESSION_OK
