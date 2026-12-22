#!/bin/sh
# Three checks of the GTK client that need more of a desktop session than the smoke test:
#   ibus     Japanese input through IBus with Mozc, inside an isolated Xvfb
#   fcitx    the same input through Fcitx 5 with Mozc
#   wayland  typing, saving and the clipboard on the Wayland backend, under a headless sway
# Only ephemeral fixtures are used, on a bus of the test alone that starts no other service.
# Needs dbus-daemon and procps, then xdotool and dwm for the first two, with ibus, ibus-gtk4
# and ibus-mozc or with fcitx5, fcitx5-frontend-gtk4 and fcitx5-mozc, and sway, wtype and
# wl-clipboard for the third.
set -eu
desktop=$(cd "$1" && pwd)
mode=$2
work=$(mktemp -d /tmp/sanukite-session.XXXXXXXX)
export HOME="$work" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache"
export XDG_CONFIG_HOME="$work/config" XDG_RUNTIME_DIR="$work/run"
export GSK_RENDERER=cairo GTK_A11Y=none GSETTINGS_BACKEND=memory
unset SANUKITE_OFFICIAL_CONFIG WAYLAND_DISPLAY SWAYSOCK
umask 077
mkdir "$work/run" "$work/notes"
cd "$work"
passed=
cleanup() {
    if [ -z "$passed" ]; then
        # What the reader of a failed run needs: where the keyboard was and what was saved.
        if [ "$mode" = ibus ] || [ "$mode" = fcitx ]; then
            echo "Focused window: $(xdotool getwindowfocus getwindowname 2>&1 | head -n 1 || :)"
            echo "Notes: $(ls notes 2>&1 | tr '\n' ' ')"
            if [ "$mode" = ibus ]; then
                echo "Engine: $(ibus engine 2>&1 || :)"
                echo "Name of IBus on the session bus: $(gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.freedesktop.IBus 2>&1 || :)"
            else
                echo "Input method: $(fcitx5-remote -n 2>&1 || :), state $(fcitx5-remote 2>&1 || :)"
            fi
            echo "Input module in the client: $(grep -c "im-$mode" "/proc/${client:-0}/maps" 2>/dev/null || :) mappings"
            echo 'Calls to the input method on its bus:'
            grep -o 'member=[A-Za-z]*' trace.log | sort | uniq -c | sort -rn | head -n 30 || :
            grep -E 'member=(CreateInputContext|FocusIn|FocusOut|ProcessKeyEvent|SetGlobalEngine)|object path "/org/freedesktop/IBus/InputContext|string "(gtk|fake|ibus)' trace.log | sed 's/time=[0-9.]* //' | cut -c1-200 | head -n 60 || :
            find "$work" -maxdepth 4 \( -path '*mozc*' -o -path '*/ibus/bus/*' -o -path '*fcitx5*' \) | head -n 20 || :
        elif [ -n "${SWAYSOCK:-}" ]; then
            echo 'Windows:'
            swaymsg -t get_tree 2>&1 | grep -E '"(name|focused)":' || :
            echo "Clipboard: $(wl-paste --no-newline 2>&1 | head -n 5 || :)"
        fi
        for note in notes/*.md; do
            if [ -f "$note" ]; then echo "$note:"; od -c "$note" | head -n 12; fi
        done
        for log in client.log sway.log input.log; do
            if [ -s "$log" ]; then echo "$log:"; grep -v '^ \|^$' "$log" | tail -n 25; fi
        done
        ps -eo pid,ppid,args | grep -E 'ibus|fcitx|mozc|sway|sanukite|portal' | grep -v grep || :
    fi
    # The end of each helper is awaited. In a run with Fcitx, whose helpers were only told to
    # end, the folder got a new entry while it was being removed.
    for helper in "${client:-}" "${compositor:-}" "${trace:-}" "${input:-}" "${manager:-}"; do
        if [ -n "$helper" ]; then
            kill "$helper" 2>/dev/null || :
            wait "$helper" 2>/dev/null || :
        fi
    done
    if [ -n "${input:-}" ]; then
        # Mozc leaves its conversion server behind. Only the one of this home is ended.
        for pid in $(pgrep -x mozc_server || :); do
            if tr '\0' '\n' 2>/dev/null < "/proc/$pid/environ" | grep -Fxq "HOME=$work"; then
                kill "$pid" 2>/dev/null || :
                n=0
                while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do
                    n=$((n+1))
                    sleep 0.1
                done
            fi
        done
    fi
    if [ -n "${bus:-}" ]; then kill "$bus" 2>/dev/null || :; fi
    cd /
    if ! rm -rf -- "$work"; then
        echo 'Left in the folder of the test:'
        find "$work" | head -n 20
        ps -eo pid,ppid,args | grep -E 'ibus|fcitx|mozc|sway|sanukite' | grep -v grep || :
        exit 1
    fi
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
# The stock session bus starts any service a program asks for, such as the portals of the
# desktop, which then mount a folder under the runtime directory. This one starts none.
cat > bus.conf <<BUS
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <keep_umask/>
  <listen>unix:tmpdir=$XDG_RUNTIME_DIR</listen>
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

if [ "$mode" = ibus ] || [ "$mode" = fcitx ]; then
    # The mode in which the input method handles keys is left to the client, as in a session
    # of a person.
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    export GDK_BACKEND=x11 GTK_IM_MODULE=$mode XMODIFIERS=@im=$mode
    if [ "$mode" = ibus ]; then
        echo "Starting $(ibus version) with Mozc beside GTK on Xvfb"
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
        ibus-daemon --replace --panel=disable > input.log 2>&1 &
        input=$!
        await ibus list-engine
        # The messages on the bus of IBus go to a log, which a failed run counts by call.
        dbus-monitor --address "$(ibus address)" > trace.log 2>&1 &
        trace=$!
    else
        echo "Starting Fcitx $(fcitx5 --version) with Mozc beside GTK on Xvfb"
        # One group of input methods with Mozc as its choice, on in every field from the start.
        mkdir -p "$XDG_CONFIG_HOME/fcitx5"
        cat > "$XDG_CONFIG_HOME/fcitx5/profile" <<'PROFILE'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=mozc

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=mozc
Layout=

[GroupOrder]
0=Default
PROFILE
        printf '[Behavior]\nActiveByDefault=True\n' > "$XDG_CONFIG_HOME/fcitx5/config"
        fcitx5 -D > input.log 2>&1 &
        input=$!
        await fcitx5-remote --check
        # Fcitx talks with its clients on the session bus, which is the one of this test.
        dbus-monitor --session > trace.log 2>&1 &
        trace=$!
    fi
    # A window manager gives the window the focus as a desktop does.
    "$(command -v dwm || command -v dwm.default)" &
    manager=$!
    sleep 1
    "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    await xdotool search --onlyvisible --name 'Sanukite'
    window=$(xdotool search --onlyvisible --name 'Sanukite' | head -1)
    xdotool windowfocus --sync "$window"
    sleep 2
    if [ "$mode" = ibus ]; then
        # The engine is chosen with the keyboard in the note, as a person switches it. IBus
        # 1.5.29 reports a failure after it has set an engine that keeps the keyboard layout,
        # as Mozc does, so the engine is read back and the status is left unused.
        engine() { ibus engine mozc-jp; test "$(ibus engine)" = mozc-jp; }
    else
        # Fcitx names the input method of the field that has the keyboard.
        engine() { test "$(fcitx5-remote -n)" = mozc; }
    fi
    await engine
    # The engine starts its conversion server before it takes the first key.
    sleep 3
    # The key that a Japanese keyboard has for kana. It also leaves direct input.
    xdotool key Hiragana
    sleep 2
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
    saved() { grep -Fxq "$1" notes/*.md; }
    await saved 'にほんご'
    await saved '日本語'
    test "$(cat notes/*.md | wc -l)" -le 2
    if grep -q '[a-z]' notes/*.md; then echo 'Keys reached the note without the input method'; exit 1; fi
    echo 'Choosing a command by kana in the filter of the palette, then naming the note in kanji'
    xdotool key ctrl+p
    await xdotool search --onlyvisible --name '^コマンド$'
    sleep 1
    # One command alone has this kana in its name. The Return that commits the kana leaves
    # the palette open, and the next one runs the command.
    xdotool type --delay 150 ya
    sleep 1
    xdotool key Return
    sleep 1
    xdotool search --onlyvisible --name '^コマンド$' > /dev/null
    xdotool key Return
    await xdotool search --onlyvisible --name '^名前・場所を変更$'
    sleep 1
    # The field starts with the old name selected, so the kanji replace it.
    xdotool type --delay 150 nihongo
    sleep 1
    xdotool key space
    sleep 1
    xdotool key Return
    sleep 1
    eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
    xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
    await test -f notes/日本語.md
    grep -Fxq 'にほんご' notes/日本語.md
    echo 'Closing the palette with Escape while the input method is on'
    xdotool key ctrl+p
    await xdotool search --onlyvisible --name '^コマンド$'
    sleep 1
    xdotool key Escape
    closed() { ! xdotool search --onlyvisible --name '^コマンド$'; }
    await closed
    if grep -q 'is not supported' client.log; then echo 'The library of IBus dropped a notice of the engine'; exit 1; fi
elif [ "$mode" = wayland ]; then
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
    GDK_BACKEND=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    titled() { swaymsg -t get_tree | grep -Eq "\"name\": ?\"[^\"]*$1"; }
    await titled 'Sanukite'
    sleep 2
    echo 'Typing, saving and using the clipboard in both directions'
    # wtype brings a keyboard with a layout of its own for each call. A key sent in the same
    # moment is read with the layout before it, so every call waits first.
    keys() { wtype -s 300 "$@"; }
    keys -d 60 waylandtest
    keys -M ctrl s -m ctrl
    await titled '\.md .*Sanukite'
    await grep -Fxq waylandtest notes/*.md
    printf 'pasted from another program' | wl-copy
    keys -k Return
    keys -M ctrl v -m ctrl
    sleep 1
    keys -M ctrl s -m ctrl
    await grep -Fxq 'pasted from another program' notes/*.md
    keys -M ctrl a -m ctrl
    keys -M ctrl c -m ctrl
    copied() { test "$(wl-paste --no-newline)" = "$(printf 'waylandtest\npasted from another program')"; }
    await copied
else
    echo "Unknown check: $mode"
    exit 2
fi
passed=1
echo SANUKITE_SESSION_OK
