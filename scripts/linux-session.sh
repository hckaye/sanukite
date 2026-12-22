#!/bin/sh
# Five checks of the GTK client that need more of a desktop session than the smoke test:
#   ibus           Japanese input through IBus with Mozc, inside an isolated Xvfb
#   fcitx          the same input through Fcitx 5 with Mozc
#   wayland        typing, saving and the clipboard on the Wayland backend, under a headless sway
#   fcitx-wayland  the Japanese input on that backend, where GTK and Fcitx 5 meet through sway
#   fcitx-wayland-start  that sway offers the note to the input method in each of 20 starts
# Only ephemeral fixtures are used, on a bus of the test alone that starts no other service.
# Needs dbus-daemon and procps, then xdotool and dwm for the first two, with ibus, ibus-gtk4
# and ibus-mozc or with fcitx5, fcitx5-frontend-gtk4 and fcitx5-mozc, and sway and wtype for
# the last two, with wl-clipboard for the third and fcitx5, fcitx5-modules and fcitx5-mozc
# for the fourth.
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
            if [ "$mode" = wayland ]; then
                echo "Clipboard: $(wl-paste --no-newline 2>&1 | head -n 5 || :)"
            else
                echo "Notes: $(ls notes 2>&1 | tr '\n' ' ')"
                echo "Input method: $(fcitx5-remote -n 2>&1 || :), state $(fcitx5-remote 2>&1 || :)"
                echo 'Text input between the client and sway:'
                grep 'zwp_text_input_v3' wire.log | sed 's/^\[[ 0-9.]*\] *//' | tail -n 60 || :
                echo 'Other output of the client:'
                grep -v '^\[' wire.log | tail -n 25 || :
            fi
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

fcitx_settings() {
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
}
# Fcitx answers on the bus. Its tool has a check of that from 5.1 on, and 5.0 only tells
# the state of the input method, which fails as long as nothing answers.
fcitx_running() { fcitx5-remote --check || fcitx5-remote; }
start_sway() {
    unset DISPLAY GTK_IM_MODULE XMODIFIERS
    printf 'xwayland disable\n' > sway.conf
    WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway --config sway.conf > sway.log 2>&1 &
    compositor=$!
    socket() { ls "$XDG_RUNTIME_DIR"/wayland-? "$XDG_RUNTIME_DIR"/sway-ipc.*.sock; }
    await socket
    WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
    SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock | head -1)
    export WAYLAND_DISPLAY SWAYSOCK
}
# The titles of the windows that sway has, one in a line.
titles() { swaymsg -t get_tree | grep -o '"name": \{0,1\}"[^"]*"' | sed 's/^"name": \{0,1\}"//; s/"$//'; }
# wtype brings a keyboard with a layout of its own for each call. A key sent in the same
# moment is read with the layout before it, so every call waits first.
keys() { wtype -s 300 "$@"; }
# The steps of Japanese input, the same for every input method and display. A session
# defines engine, type_text, press, compose, with_ctrl, shown, confirm, toggle and state with
# its tools. compose types a text and then presses keys, a second apart, as one composition.
japanese_input() {
    await engine
    # The engine starts its conversion server before it takes the first key.
    sleep 3
    # The key that a Japanese keyboard has for kana. It also leaves direct input.
    press Hiragana
    sleep 2
    echo 'Committing kana as typed, then a conversion to kanji'
    compose nihongo Return
    sleep 1
    press Return
    compose nihongo space Return
    sleep 1
    with_ctrl s
    await shown '\.md .*Sanukite'
    saved() { grep -Fxq "$1" notes/*.md; }
    await saved 'にほんご'
    await saved '日本語'
    test "$(cat notes/*.md | wc -l)" -le 2
    if grep -q '[a-z]' notes/*.md; then echo 'Keys reached the note without the input method'; exit 1; fi
    echo 'Choosing a command by kana in the filter of the palette, then naming the note in kanji'
    with_ctrl p
    await shown '^コマンド$'
    sleep 1
    # One command alone has this kana in its name. The Return that commits the kana leaves
    # the palette open, and the next one runs the command.
    compose ya Return
    sleep 1
    shown '^コマンド$' > /dev/null
    press Return
    await shown '^名前・場所を変更$'
    sleep 1
    # The field starts with the old name selected, so the kanji replace it.
    compose nihongo space Return
    sleep 1
    confirm
    await test -f notes/日本語.md
    grep -Fxq 'にほんご' notes/日本語.md
    echo 'Closing the palette with Escape while the input method is on'
    with_ctrl p
    await shown '^コマンド$'
    sleep 1
    press Escape
    closed() { ! shown '^コマンド$'; }
    await closed
    echo 'Turning the input method off with its key for one line, and on again'
    sleep 1
    with_ctrl End
    press Return
    toggle
    await state 1
    type_text direct
    sleep 1
    press Return
    toggle
    await state 2
    compose nihongo Return
    sleep 1
    with_ctrl s
    await saved direct
    twice() { test "$(grep -Fxc 'にほんご' notes/日本語.md)" = 2; }
    await twice
    # The line typed with the input method off is the only one with letters.
    test "$(grep -c '[a-z]' notes/日本語.md)" = 1
}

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
        fcitx_settings
        fcitx5 -D > input.log 2>&1 &
        input=$!
        await fcitx_running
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
    type_text() { xdotool type --delay 150 "$1"; }
    press() { xdotool key "$1"; }
    compose() {
        type_text "$1"
        shift
        for key do
            sleep 1
            press "$key"
        done
    }
    with_ctrl() { xdotool key "ctrl+$1"; }
    shown() { xdotool search --onlyvisible --name "$1"; }
    # The button that accepts is the last one of the dialog.
    confirm() {
        eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
        xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
    }
    if [ "$mode" = ibus ]; then
        # The engine is chosen with the keyboard in the note, as a person switches it. IBus
        # 1.5.29 reports a failure after it has set an engine that keeps the keyboard layout,
        # as Mozc does, so the engine is read back and the status is left unused.
        engine() { ibus engine mozc-jp; test "$(ibus engine)" = mozc-jp; }
        # The key of a Japanese keyboard that Mozc takes to leave kana and to come back. The
        # layout of the test has no such key, so xdotool lends it one for the time of the
        # delay, which leaves GTK the time to read the name of the key.
        toggle() { xdotool key --delay 200 Zenkaku_Hankaku; }
        # Mozc does not tell which of the two it is in.
        state() { sleep 1; }
    else
        # Fcitx names the input method of the field that has the keyboard.
        engine() { test "$(fcitx5-remote -n)" = mozc; }
        toggle() { with_ctrl space; }
        # 1 with the input method off in the field that has the keyboard, 2 with it on.
        state() { test "$(fcitx5-remote)" = "$1"; }
    fi
    japanese_input
    if grep -q 'is not supported' client.log; then echo 'The library of IBus dropped a notice of the engine'; exit 1; fi
elif [ "$mode" = wayland ]; then
    echo 'Starting GTK on Wayland under a headless sway'
    start_sway
    GDK_BACKEND=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    titled() { titles | grep -Eq -- "$1"; }
    await titled 'Sanukite'
    sleep 2
    echo 'Typing, saving and using the clipboard in both directions'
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
elif [ "$mode" = fcitx-wayland ]; then
    echo "Starting Fcitx $(fcitx5 --version) with Mozc beside GTK on Wayland under a headless sway"
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    start_sway
    # A session on Wayland tells its programs so.
    export XDG_SESSION_TYPE=wayland
    fcitx_settings
    # Fcitx finds sway by the name of its socket and takes the place of its input method.
    fcitx5 -D > input.log 2>&1 &
    input=$!
    await fcitx_running
    # GTK speaks to the input method through sway, with the protocol of Wayland for text
    # input, and not through the module of Fcitx. What the two say goes to a log.
    WAYLAND_DEBUG=1 GDK_BACKEND=wayland GTK_IM_MODULE=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2> wire.log &
    client=$!
    type_text() { keys -d 150 "$1"; }
    press() { keys -k "$1"; }
    # Under sway 1.7 the window loses the keyboard and gets it back at each call of wtype,
    # and GTK drops a composition in progress at that moment. So one call types a
    # composition and ends it.
    compose() {
        text=$1
        shift
        for key do
            set -- "$@" -s 1000 -k "$key"
            shift
        done
        keys -d 150 "$text" "$@"
    }
    with_ctrl() {
        case $1 in
            ?) keys -M ctrl "$1" -m ctrl ;;
            *) keys -M ctrl -k "$1" -m ctrl ;;
        esac
    }
    shown() { titles | grep -Eq -- "$1"; }
    # No tool of this session moves a pointer. From the field, the keyboard reaches the
    # button that cancels and then the one that accepts. sway 1.7 ended with a fault in
    # wlroots when the dialog closed after the keyboard of the last call was gone, so
    # this call stays until the dialog has closed.
    confirm() { keys -k Tab -s 300 -k Tab -s 300 -k Return -s 3000; }
    engine() { test "$(fcitx5-remote -n)" = mozc; }
    toggle() { with_ctrl space; }
    state() { test "$(fcitx5-remote)" = "$1"; }
    await shown 'Sanukite'
    sleep 2
    japanese_input
    if ! grep -q 'zwp_text_input_v3[@#][0-9]*\.commit_string' wire.log; then
        echo 'The text did not come through the text input of Wayland'
        exit 1
    fi
elif [ "$mode" = fcitx-wayland-start ]; then
    echo "Starting the client 20 times beside Fcitx $(fcitx5 --version) with Mozc on Wayland under a headless sway"
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    start_sway
    export XDG_SESSION_TYPE=wayland
    fcitx_settings
    fcitx5 -D > input.log 2>&1 &
    input=$!
    await fcitx_running
    shown() { titles | grep -Eq -- "$1"; }
    hidden() { ! shown 'Sanukite'; }
    # sway tells the text input of the client that its window has the keyboard, and GTK turns
    # the input method on only after that. sway tells it when the window gets the keyboard,
    # so the client has to ask for its text input before the window has a frame to show.
    offered() { grep -q 'zwp_text_input_v3@[0-9]*\.enter(' wire.log; }
    # The line of the log with the first message of a kind.
    first() { grep -n -m 1 -- "$1" wire.log | cut -d: -f1; }
    round=0
    while [ "$round" -lt 20 ]; do
        round=$((round+1))
        WAYLAND_DEBUG=1 GDK_BACKEND=wayland GTK_IM_MODULE=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2> wire.log &
        client=$!
        await shown 'Sanukite'
        await offered
        # The client asks before it accepts the first size of its window, and draws after.
        asked=$(first 'get_text_input(')
        sized=$(first 'ack_configure(')
        if [ -z "$asked" ] || [ -z "$sized" ] || [ "$asked" -gt "$sized" ]; then
            echo "Start $round: the text input was asked for in line ${asked:-none} and the window was sized in line ${sized:-none}"
            exit 1
        fi
        kill "$client"
        wait "$client" 2>/dev/null || :
        client=
        await hidden
    done
    echo 'The client asked for its text input before its window had a size, and sway offered it the keyboard, in 20 of 20 starts'
else
    echo "Unknown check: $mode"
    exit 2
fi
passed=1
echo SANUKITE_SESSION_OK
