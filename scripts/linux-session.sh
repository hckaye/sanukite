#!/bin/sh
# Twelve checks of the GTK client that need more of a desktop session than the smoke test:
#   ibus           Japanese input through IBus with Mozc, inside an isolated Xvfb
#   fcitx          the same input through Fcitx 5 with Mozc
#   wayland        typing, saving and the clipboard on the Wayland backend, under a headless sway
#   fcitx-wayland  the Japanese input on that backend, where GTK and Fcitx 5 meet through sway
#   fcitx-wayland-start  that sway offers the note to the input method in each of 20 starts
#   ibus-wayland   the Japanese input on that backend through the module of IBus for GTK
#   fcitx-switch   three input methods of Fcitx 5 in turn, and one turned off in a composition
#   ibus-switch    two engines of IBus in turn, also in the middle of a composition
#   fcitx-candidates  that the list of candidates of Fcitx 5 is under the line of the caret
#   ibus-candidates   the same for the list that Mozc draws itself under IBus
#   ibus-gnome     the Japanese input and the list of candidates under a GNOME Shell with no screen
#   names          that each control has a name for a screen reader, asked over AT-SPI
# Only ephemeral fixtures are used, on a bus of the test alone that starts no other service.
# Needs dbus-daemon and procps, then xdotool and dwm for the first two and for the seventh to
# the tenth, with ibus, ibus-gtk4 and ibus-mozc or with fcitx5, fcitx5-frontend-gtk4 and
# fcitx5-mozc, and sway and wtype for the third to the sixth, with wl-clipboard for the third,
# fcitx5, fcitx5-modules and fcitx5-mozc for the fourth and fifth, and ibus, ibus-gtk4 and
# ibus-mozc for the sixth. The eleventh needs gnome-shell, ibus and ibus-mozc,
# and the last one at-spi2-core, xdotool, dwm and what the client needs for an HTML app. The
# pictures of the ninth and the tenth need xwd.
set -eu
export SANUKITE_LANGUAGE=ja
desktop=$(cd "$1" && pwd)
mode=$2
# The input method of a check on Xvfb.
method=${mode%-switch}
method=${method%-candidates}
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
        if [ "$method" = ibus ] || [ "$method" = fcitx ]; then
            echo "Focused window: $(xdotool getwindowfocus getwindowname 2>&1 | head -n 1 || :)"
            echo "Notes: $(ls notes 2>&1 | tr '\n' ' ')"
            if [ "$method" = ibus ]; then
                echo "Engine: $(ibus engine 2>&1 || :)"
                if [ "$mode" = ibus-candidates ]; then
                    echo "The last place of the caret that the client told IBus: $(grep -A 4 'member=SetCursorLocation' trace.log | grep int32 | tail -n 4 | sed 's/.*int32 //' | tr '\n' ' ')"
                    echo "The window of Mozc: $(xdotool search --onlyvisible --name '^mozc_renderer$' 2>/dev/null | head -n 1 | xargs -r xdotool getwindowgeometry 2>&1 | tr '\n' ' ')"
                fi
                echo "Name of IBus on the session bus: $(gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.freedesktop.IBus 2>&1 || :)"
            else
                echo "Input method: $(fcitx5-remote -n 2>&1 || :), state $(fcitx5-remote 2>&1 || :)"
                if [ "$mode" = fcitx-candidates ]; then
                    echo "The last place of the caret that the client told Fcitx: $(grep -A 4 'member=SetCursorRect' trace.log | grep int32 | tail -n 4 | sed 's/.*int32 //' | tr '\n' ' ')"
                    echo "The window of Fcitx: $(xdotool search --onlyvisible --class fcitx 2>/dev/null | head -n 1 | xargs -r xdotool getwindowgeometry 2>&1 | tr '\n' ' ')"
                fi
                if [ "$mode" = fcitx-switch ]; then
                    echo "Input methods of the group: $(gdbus call --session --dest org.fcitx.Fcitx5 --object-path /controller --method org.fcitx.Fcitx.Controller1.InputMethodGroupInfo Default 2>&1 || :)"
                    echo 'The last keys that reached Fcitx, each with its code, its modifiers and whether it was released:'
                    grep -A 4 'member=ProcessKeyEvent' trace.log | grep -E 'uint32|boolean' | paste - - - - | tail -n 12 || :
                fi
            fi
            echo "Input module in the client: $(grep -c "im-$method" "/proc/${client:-0}/maps" 2>/dev/null || :) mappings"
            echo 'Calls to the input method on its bus:'
            grep -o 'member=[A-Za-z]*' trace.log | sort | uniq -c | sort -rn | head -n 30 || :
            grep -E 'member=(CreateInputContext|FocusIn|FocusOut|ProcessKeyEvent|SetGlobalEngine)|object path "/org/freedesktop/IBus/InputContext|string "(gtk|fake|ibus)' trace.log | sed 's/time=[0-9.]* //' | cut -c1-200 | head -n 60 || :
            find "$work" -maxdepth 4 \( -path '*mozc*' -o -path '*/ibus/bus/*' -o -path '*fcitx5*' \) | head -n 20 || :
        elif [ "$mode" = names ]; then
            echo "Focused window: $(xdotool getwindowfocus getwindowname 2>&1 | head -n 1 || :)"
            echo "Windows: $(xdotool search --onlyvisible --name '' 2>/dev/null | while read -r id; do xdotool getwindowname "$id"; done | tr '\n' '|')"
            echo 'The last controls:'
            cat controls 2>/dev/null || :
        elif [ "$mode" = ibus-gnome ]; then
            echo "Windows, with a mark at the one that has the keyboard: $(cat titles 2>&1 | tr '\n' '|')"
            echo "Notes: $(ls notes 2>&1 | tr '\n' ' ')"
            echo "Engine: $(ibus engine 2>&1 || :)"
            for question in 'Main.layoutManager._startingUp' 'global.stage.get_frame_counter()' \
                'Main.actionMode' 'Main.overview.visible' 'Main.sessionMode.currentMode' \
                'Main.panel.statusArea.keyboard._inputSourceManager._mruSources.map(source => source.id)' \
                'Main.panel.statusArea.keyboard._inputSourceManager.currentSource.id' \
                "new imports.gi.Gio.Settings({schema_id: 'org.gnome.desktop.wm.keybindings'}).get_strv('switch-input-source')" \
                'global.stage.key_focus ? global.stage.key_focus.toString() : null' \
                'global.display.focus_window ? global.display.focus_window.get_title() : null'; do
                echo "$question: $(gdbus call --session --timeout 20 --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$question" 2>&1 || :)"
            done
            echo 'The last keys that reached IBus, each with its symbol, its code and its modifiers, and the answers:'
            grep -A 3 -E 'member=ProcessKeyEvent|^method return' trace.log | grep -E 'uint32|boolean' | tail -n 40 | tr '\n' ' ' | sed 's/   *uint32/ uint32/g; s/boolean/\n boolean/g' || :
            echo
            echo 'Text input between the client and the shell:'
            grep 'zwp_text_input_v3' wire.log | sed 's/^\[[ 0-9.]*\] *//' | tail -n 12 || :
        elif [ -n "${SWAYSOCK:-}" ]; then
            echo 'Windows:'
            swaymsg -t get_tree 2>&1 | grep -E '"(name|focused)":' || :
            if [ "$mode" = wayland ]; then
                echo "Clipboard: $(wl-paste --no-newline 2>&1 | head -n 5 || :)"
            elif [ "$mode" = ibus-wayland ]; then
                echo "Notes: $(ls notes 2>&1 | tr '\n' ' ')"
                echo "Engine: $(ibus engine 2>&1 || :)"
                echo "Input module in the client: $(grep -c 'im-ibus' "/proc/${client:-0}/maps" 2>/dev/null || :) mappings"
                echo 'Calls to the input method on its bus:'
                grep -o 'member=[A-Za-z]*' trace.log | sort | uniq -c | sort -rn | head -n 30 || :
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
        for log in client.log sway.log shell.log input.log; do
            if [ -s "$log" ]; then echo "$log:"; grep -v '^ \|^$' "$log" | tail -n 25; fi
        done
        ps -eo pid,ppid,args | grep -E 'ibus|fcitx|mozc|sway|gnome|sanukite|portal' | grep -v grep || :
    fi
    # The end of each helper is awaited. In a run with Fcitx, whose helpers were only told to
    # end, the folder got a new entry while it was being removed.
    for helper in "${client:-}" "${compositor:-}" "${trace:-}" "${input:-}" "${manager:-}"; do
        if [ -n "$helper" ]; then
            kill "$helper" 2>/dev/null || :
            wait "$helper" 2>/dev/null || :
            # The IBus that GNOME Shell started is no child of this script to wait for.
            n=0
            while kill -0 "$helper" 2>/dev/null && [ "$n" -lt 50 ]; do
                n=$((n+1))
                sleep 0.1
            done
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
    for daemon in "${bus:-}" "${system:-}"; do
        if [ -n "$daemon" ]; then kill "$daemon" 2>/dev/null || :; fi
    done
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
# With SANUKITE_PICTURES set, a check on Xvfb puts the screen into its output at a few
# moments, for a person to look at: scripts/linux-smoke.ps1 -Pictures saves each as a file.
picture() {
    if [ -n "${SANUKITE_PICTURES:-}" ]; then
        echo "PICTURE_BEGIN $1"
        if [ -n "${2:-}" ]; then xwd -id "$2" -silent; else xwd -root -silent; fi | gzip -9 | base64
        echo "PICTURE_END $1"
    fi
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
ibus_settings() {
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
}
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
# A GNOME Shell without a screen takes the place of sway. It starts IBus itself, as it does in
# a session without the unit of systemd for IBus, and reads its input sources from a file of
# settings: Mozc first, then the keyboard of the United States.
start_gnome() {
    unset DISPLAY GTK_IM_MODULE XMODIFIERS
    mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"
    printf "[org/gnome/desktop/input-sources]\nsources=[('ibus', 'mozc-jp'), ('xkb', 'us')]\n" > "$XDG_CONFIG_HOME/glib-2.0/settings/keyfile"
    # The shell ends at its start without a system bus. This one is of the test alone and has
    # no service on it, so the shell finds no login manager, network or battery.
    sed "s/<type>session</<type>system</; s|unix:tmpdir=[^<]*|unix:path=$XDG_RUNTIME_DIR/system|" bus.conf > system.conf
    set -- $(dbus-daemon --config-file="$work/system.conf" --fork --print-pid=1)
    system=$1
    DBUS_SYSTEM_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/system" GSETTINGS_BACKEND=keyfile NO_AT_BRIDGE=1 gnome-shell --headless --no-x11 --virtual-monitor 1400x900 --unsafe-mode > shell.log 2>&1 &
    compositor=$!
    socket() { ls "$XDG_RUNTIME_DIR"/wayland-?; }
    await socket
    WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-? | head -1)")
    export WAYLAND_DISPLAY
}
# The shell runs a line of JavaScript for the test, which it does in its unsafe mode only.
shell() {
    answer=$(gdbus call --session --timeout 60 --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1" 2>&1) || :
    case $answer in
        '(true,'*) ;;
        *) echo "The shell answered $answer to $1"; return 1 ;;
    esac
}
# What japanese_input needs from the keyboard and the windows of a session under GNOME Shell.
# The keys come from a keyboard that the shell makes inside itself, as its keyboard on the
# screen does, so they pass the input method of the shell on their way to the window.
gnome_input() {
    cat > keys.js <<'KEYS'
(() => {
    const {Clutter, Gio, GLib, Shell} = imports.gi;
    const keyboard = Clutter.get_default_backend().get_default_seat()
        .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
    const wait = time => new Promise(done => GLib.timeout_add(GLib.PRIORITY_DEFAULT, time, () => {
        done();
        return GLib.SOURCE_REMOVE;
    }));
    const key = (value, state) => keyboard.notify_keyval(GLib.get_monotonic_time(), value, state);
    const named = name => name.length === 1 ? Clutter.unicode_to_keysym(name.codePointAt(0)) : Clutter[`KEY_${name}`];
    const tap = async name => {
        key(named(name), Clutter.KeyState.PRESSED);
        await wait(40);
        key(named(name), Clutter.KeyState.RELEASED);
    };
    global.sanukite = {
        async type(text) {
            for (const letter of text) {
                await tap(letter);
                await wait(150);
            }
        },
        tap,
        async chord(modifier, name) {
            key(named(modifier), Clutter.KeyState.PRESSED);
            await wait(100);
            await tap(name);
            await wait(100);
            key(named(modifier), Clutter.KeyState.RELEASED);
        },
        titles(path) {
            const windows = global.get_window_actors().map(actor => actor.meta_window);
            const focus = global.display.focus_window;
            GLib.file_set_contents(path, windows.map(window => `${window === focus ? '*' : ' '}${window.get_title()}\n`).join(''));
        },
        // Where the shell has the caret of the client, its list of candidates and the
        // window with the keyboard, as values for the script of the test.
        candidates(path) {
            const list = Main.layoutManager.uiGroup.get_children()
                .find(actor => actor.style_class === 'candidate-popup-boxpointer');
            const caret = list._dummyCursor;
            const [left, top] = list.get_transformed_position();
            const [wide, high] = list.get_transformed_size();
            const surface = global.display.focus_window.get_buffer_rect();
            const values = {
                VISIBLE: list.visible ? 1 : 0, LEFT: left, TOP: top, WIDE: wide, HIGH: high,
                CARET_X: caret.x, CARET_Y: caret.y, CARET_W: caret.width, CARET_H: caret.height,
                SURFACE_X: surface.x, SURFACE_Y: surface.y,
            };
            GLib.file_set_contents(path, Object.entries(values).map(([name, value]) => `${name}=${Math.round(value)}\n`).join(''));
        },
        // What the shell draws, as a PNG file.
        async picture(path) {
            const stream = Gio.File.new_for_path(path).replace(null, false, Gio.FileCreateFlags.NONE, null);
            await new Promise((done, failed) => new Shell.Screenshot().screenshot(false, stream, (shot, result) => {
                try {
                    shot.screenshot_finish(result);
                    done();
                } catch (error) {
                    failed(error);
                }
            }));
            stream.close(null);
        },
        // The next input source, chosen as its entry in the menu of the top bar chooses it.
        next() {
            const manager = Main.panel.statusArea.keyboard._inputSourceManager;
            const sources = Object.values(manager.inputSources);
            sources[(manager.currentSource.index + 1) % sources.length].activate(true);
        },
    };
    return true;
})()
KEYS
    shell "eval(new TextDecoder().decode(imports.gi.GLib.file_get_contents('$work/keys.js')[1]))"
    type_text() { shell "global.sanukite.type('$1')"; }
    press() { shell "global.sanukite.tap('$1')"; }
    compose() {
        type_text "$1"
        shift
        for key do
            sleep 1
            press "$key"
        done
    }
    with_ctrl() { shell "global.sanukite.chord('Control_L', '$1')"; }
    # The titles of the windows of the shell, one in a line after a mark for the one that has
    # the keyboard.
    titles() { shell "global.sanukite.titles('$work/titles')" && cut -c2- titles; }
    shown() { titles | grep -Eq -- "$1"; }
    confirm() { press Tab; sleep 0.3; press Tab; sleep 0.3; press Return; }
}
# The list of candidates that GNOME Shell draws itself, at the place of the caret that the
# client told it through the text input of Wayland. A session under the shell defines the keys.
gnome_candidates() {
    # The places of the caret that the client told since a line of its log, counted from the
    # corner of its window: x, y, width and height, one place in a line.
    told() { tail -n "+$(($1 + 1))" wire.log | grep -o 'set_cursor_rectangle([-0-9, ]*)' | sed 's/.*(//; s/)//; s/,//g'; }
    measure() { shell "global.sanukite.candidates('$work/candidates')" && . ./candidates; }
    listed() { measure && test "$VISIBLE" = 1; }
    gone() { measure && test "$VISIBLE" = 0; }
    # The shell has the caret where the client told it last, and its list begins right under
    # that line. GTK 4.14 tells a place together with each change of a composition, and it is
    # the place that the caret had before that change. So the left end of the list is at one
    # of the places that the client told while it composed this text: at the last one in some
    # runs, and in others at the one before, where the list then stayed.
    under() {
        set -- $(told "$1" | tail -n 1)
        echo "The client told $1,$2 with a height of $4 in its window at $SURFACE_X,$SURFACE_Y; the shell has the caret at $CARET_X,$CARET_Y and its candidates at $LEFT,$TOP"
        test "$CARET_X" = $((SURFACE_X + $1))
        test "$CARET_Y" = $((SURFACE_Y + $2))
        test "$CARET_H" = "$4"
        test "$TOP" = $((CARET_Y + CARET_H))
    }
    beside() { told "$1" | cut -d' ' -f1 | grep -Fxq "$((LEFT - SURFACE_X))"; }
    # With SANUKITE_PICTURES set, the screen of the shell goes into the output as a PNG file.
    shot() {
        if [ -n "${SANUKITE_PICTURES:-}" ]; then
            shell "global.sanukite.picture('$work/$1.png')"
            echo "PICTURE_BEGIN $1 png"
            base64 "$1.png"
            echo "PICTURE_END $1"
        fi
    }
    echo 'Listing the candidates of a conversion under the line of the caret'
    with_ctrl End
    press Return
    sleep 1
    from=$(wc -l < wire.log)
    type_text nihongo
    sleep 1
    press space
    sleep 1
    # The second Space opens the list.
    press space
    await listed
    sleep 1
    measure
    shot gnome-candidates
    under "$from"
    beside "$from"
    press Escape
    sleep 1
    press Escape
    await gone
    echo 'Listing the candidates under the filter of the palette'
    with_ctrl p
    await shown '^コマンド$'
    sleep 1
    from=$(wc -l < wire.log)
    type_text ya
    sleep 1
    press space
    sleep 1
    press space
    await listed
    sleep 1
    measure
    shot gnome-palette-candidates
    under "$from"
    beside "$from"
    press Escape
    sleep 1
    press Escape
    await gone
    shown '^コマンド$' > /dev/null
    press Escape
    closed() { ! shown '^コマンド$'; }
    await closed
    sleep 1
    with_ctrl s
    sleep 2
    # Nothing of the two conversions that were given up is in the note.
    test "$(grep -c . notes/*.md)" = 4
}
# What japanese_input needs from the keyboard and the windows of a session under sway.
sway_input() {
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
}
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
    echo 'Choosing a command by kanji in the filter of the palette, then naming the note in kanji'
    with_ctrl p
    await shown '^コマンド$'
    sleep 1
    # One command alone has the word for a name in its own. The Return that commits the kanji
    # leaves the palette open, and the next one runs the command.
    compose namae space Return
    sleep 1
    shown '^コマンド$' > /dev/null
    press Return
    await shown '^名前を変更$'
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
# The count of the lines of the note that are exactly a text, or that match a pattern.
lines() { grep -Fxc -- "$1" notes/*.md || :; }
matching() { grep -Exc -- "$1" notes/*.md || :; }
# Three input methods of Fcitx in turn, with a line typed in each, and then a change in the
# middle of a composition. Fcitx 5.1.7 comes with no key set for the next input method
# (EnumerateForwardKeys). Control with Space turns the input method off and on, and each
# further Space goes to the next one as long as Control stays down. A session on Xvfb defines
# the keys as for japanese_input.
fcitx_switching() {
    current() { test "$(fcitx5-remote -n)" = "$1"; }
    # Space so many times while Control stays down, and the input methods that Fcitx names
    # after each.
    spaces() {
        visited=
        xdotool keydown Control_L
        sleep 0.3
        n=0
        while [ "$n" -lt "$1" ]; do
            n=$((n+1))
            xdotool key space
            sleep 1
            visited="$visited $(fcitx5-remote -n)"
        done
        xdotool keyup Control_L
        sleep 1
        echo "Fcitx went through:$visited"
    }
    # The keys that a US keyboard labels y and z, by their codes. The German layout swaps
    # the two letters.
    y_and_z() { xdotool key --delay 150 29 52; }
    await current mozc
    sleep 3
    press Hiragana
    sleep 2
    echo 'Typing a line in each of three input methods'
    compose nihongo Return
    sleep 1
    press Return
    spaces 3
    test "$visited" = ' keyboard-us mozc keyboard-de'
    y_and_z
    sleep 1
    press Return
    toggle
    await current keyboard-us
    y_and_z
    sleep 1
    press Return
    spaces 3
    test "$visited" = ' keyboard-de keyboard-us mozc'
    compose nihongo space Return
    sleep 1
    with_ctrl s
    await shown '\.md .*Sanukite'
    four() { test "$(lines 'にほんご')$(lines zy)$(lines yz)$(lines '日本語')" = 1111; }
    await four
    test "$(cat notes/*.md | wc -l)" -le 4
    echo 'Turning the input method off in the middle of a composition'
    press Return
    type_text kana
    sleep 1
    toggle
    await current keyboard-us
    y_and_z
    sleep 1
    with_ctrl s
    # With Fcitx 5.0.21 and 5.1.7 the kana were gone. 5.1.7 answered the key with an empty
    # composition and no text to commit. The check takes a line with or without the kana.
    # The keys after the change reach the note, and the note is saved.
    kept() { test "$(matching '(かな)?yz')" = 2; }
    await kept
    echo "The line typed across the change: $(grep -Ex '(かな)?yz' notes/*.md | tail -n 1)"
    echo 'Composing again after the change'
    press Return
    toggle
    await current mozc
    compose nihongo Return
    sleep 1
    with_ctrl s
    again() { test "$(lines 'にほんご')" = 2; }
    await again
    # Nothing was committed a second time, and no key passed the input method by.
    test "$(lines '日本語')" = 1
    test "$(grep -c '[a-z]' notes/*.md)" = 3
    test "$(cat notes/*.md | wc -l)" -le 6
}
# The place of the caret that the client tells the input method, and the window with the
# candidates of a conversion, which is put at that place. Fcitx draws that window itself. Under
# IBus without its panel it is a window of Mozc. A session on Xvfb defines the keys as for
# japanese_input.
candidates() {
    # The last place of the caret that the client told the input method on the bus: x, y,
    # width and height, counted from the corner of the screen. The window with the candidates
    # is on the screen only while it has something to show.
    if [ "$method" = ibus ]; then
        place() { grep -A 4 'member=SetCursorLocation' trace.log | grep int32 | tail -n 4 | sed 's/.*int32 //' | tr '\n' ' '; }
        listed() { xdotool search --onlyvisible --name '^mozc_renderer$'; }
    else
        place() { grep -A 4 'member=SetCursorRect' trace.log | grep int32 | tail -n 4 | sed 's/.*int32 //' | tr '\n' ' '; }
        listed() { xdotool search --onlyvisible --class fcitx; }
    fi
    gone() { ! listed; }
    corner() { xdotool getwindowgeometry --shell "$(listed | head -n 1)"; }
    # A point lies in the window that getwindowgeometry described last.
    inside() {
        test "$1" -ge "$X"
        test "$1" -lt $((X + WIDTH))
        test "$2" -ge "$Y"
        test "$2" -lt $((Y + HEIGHT))
    }
    # The list of Fcitx begins at the left end of a place of the caret, right under its line.
    # The window of Mozc begins right under that line too, and a little to the left of the
    # place, with the numbers of its candidates in front of them.
    under() {
        test "$Y" = $(($2 + $4))
        if [ "$method" = ibus ]; then
            test "$X" -le "$1"
            test $((X + WIDTH)) -gt "$1"
        else
            test "$X" = "$1"
        fi
    }
    await engine
    sleep 3
    press Hiragana
    sleep 2
    echo 'Clicking at a place of the caret that the client told the input method'
    compose aiueo Return
    sleep 1
    press Return
    compose kakikukeko Return
    sleep 1
    # The caret goes behind the second letter of the first line.
    xdotool key --delay 200 Up Home Right Right
    sleep 1
    set -- $(place)
    x=$1 y=$2 height=$4
    eval "$(xdotool getwindowgeometry --shell "$window")"
    echo "The caret at $x,$y with a height of $height, in the window at $X,$Y of $WIDTH by $HEIGHT"
    inside "$x" "$y"
    # The pointer goes there first, and the click comes in a call of its own. In the one run
    # where a single call moved the pointer and clicked, the caret stayed where it was.
    xdotool mousemove $((x + 1)) $((y + height / 2))
    sleep 1
    with_ctrl End
    sleep 1
    xdotool click 1
    sleep 1
    # A letter typed with the input method off shows where the click put the caret.
    toggle
    await state 1
    type_text x
    sleep 1
    toggle
    await state 2
    with_ctrl s
    await shown '\.md .*Sanukite'
    marked() { test "$(lines 'あいxうえお')$(lines 'かきくけこ')" = 11; }
    await marked
    echo 'Listing the candidates of a conversion under the line of the caret'
    with_ctrl End
    press Return
    sleep 1
    set -- $(place)
    x=$1 y=$2
    type_text nihongo
    sleep 1
    press space
    sleep 1
    # The second Space opens the list.
    press space
    await listed
    sleep 1
    set -- $(place)
    eval "$(corner)"
    echo "The conversion at $1,$2 with a height of $4, the candidates at $X,$Y"
    picture candidates
    # The conversion starts where the caret was in the empty line.
    test "$1" = "$x"
    test "$2" = "$y"
    under "$@"
    # The first Escape goes back from the candidates to the kana, and the second gives the
    # kana up. Nothing is left to show then.
    press Escape
    sleep 1
    press Escape
    await gone
    echo 'Listing the candidates under the filter of the palette'
    with_ctrl p
    await shown '^コマンド$'
    sleep 1
    palette=$(xdotool search --onlyvisible --name '^コマンド$' | head -n 1)
    picture palette "$palette"
    type_text ya
    sleep 1
    press space
    sleep 1
    press space
    await listed
    sleep 1
    set -- $(place)
    eval "$(xdotool getwindowgeometry --shell "$palette")"
    echo "The filter at $1,$2 with a height of $4, in the palette at $X,$Y of $WIDTH by $HEIGHT"
    inside "$1" "$2"
    eval "$(corner)"
    echo "The candidates at $X,$Y"
    picture palette-candidates
    under "$@"
    press Escape
    sleep 1
    press Escape
    await gone
    # The palette is still open, and the third Escape closes it.
    shown '^コマンド$' > /dev/null
    press Escape
    closed() { ! shown '^コマンド$'; }
    await closed
    sleep 1
    with_ctrl s
    sleep 2
    # Nothing of the two conversions that were given up is in the note.
    test "$(grep -c . notes/*.md)" = 2
    marked
}
# Two engines of IBus in turn, changed with its command, with a line typed in each, and then a
# change in the middle of a composition.
ibus_switching() {
    # IBus 1.5.29 reports a failure after it has set an engine that keeps the keyboard
    # layout, so the engine is read back.
    chosen() { test "$(ibus engine)" = "$1"; }
    choose() { ibus engine "$1" || :; await chosen "$1"; }
    await engine
    sleep 3
    press Hiragana
    sleep 2
    echo 'Typing a line in each of two engines, changed with the command of IBus'
    compose nihongo Return
    sleep 1
    press Return
    choose xkb:us::eng
    sleep 1
    type_text direct
    sleep 1
    press Return
    choose mozc-jp
    sleep 2
    press Hiragana
    sleep 2
    compose nihongo space Return
    sleep 1
    with_ctrl s
    await shown '\.md .*Sanukite'
    three() { test "$(lines 'にほんご')$(lines direct)$(lines '日本語')" = 111; }
    await three
    test "$(cat notes/*.md | wc -l)" -le 3
    echo 'Changing the engine in the middle of a composition'
    press Return
    type_text kana
    sleep 1
    choose xkb:us::eng
    sleep 1
    type_text abc
    sleep 1
    with_ctrl s
    # IBus 1.5.29 committed the kana of the composition. The check takes a line with or
    # without them. The keys after the change reach the note, and the note is saved.
    kept() { test "$(matching '(かな)?abc')" = 1; }
    await kept
    echo "The line typed across the change: $(grep -Ex '(かな)?abc' notes/*.md | tail -n 1)"
    echo 'Composing again after the change'
    press Return
    choose mozc-jp
    sleep 2
    press Hiragana
    sleep 2
    compose nihongo Return
    sleep 1
    with_ctrl s
    again() { test "$(lines 'にほんご')" = 2; }
    await again
    # Nothing was committed a second time, and no key passed the engine by.
    test "$(lines '日本語')" = 1
    test "$(grep -c '[a-z]' notes/*.md)" = 2
    test "$(cat notes/*.md | wc -l)" -le 5
}

if [ "$method" = ibus ] || [ "$method" = fcitx ]; then
    # The mode in which the input method handles keys is left to the client, as in a session
    # of a person.
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    export GDK_BACKEND=x11 GTK_IM_MODULE=$method XMODIFIERS=@im=$method
    if [ "$method" = ibus ]; then
        echo "Starting $(ibus version) with Mozc beside GTK on Xvfb"
        ibus_settings
        ibus-daemon --replace --panel=disable > input.log 2>&1 &
        input=$!
        await ibus list-engine
        # The messages on the bus of IBus go to a log, which a failed run counts by call.
        dbus-monitor --address "$(ibus address)" > trace.log 2>&1 &
        trace=$!
    else
        echo "Starting Fcitx $(fcitx5 --version) with Mozc beside GTK on Xvfb"
        fcitx_settings
        if [ "$mode" = fcitx-switch ]; then
            # A third input method, after Mozc in the order of the group.
            sed -i 's/^\[GroupOrder\]$/[Groups\/0\/Items\/2]\nName=keyboard-de\nLayout=\n\n[GroupOrder]/' "$XDG_CONFIG_HOME/fcitx5/profile"
        fi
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
    if [ "$method" = ibus ]; then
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
    case $mode in
        fcitx-switch) fcitx_switching ;;
        fcitx-candidates|ibus-candidates) candidates ;;
        ibus-switch) ibus_switching ;;
        *) japanese_input ;;
    esac
    if grep -q 'is not supported' client.log; then echo 'The library of IBus dropped a notice of the engine'; exit 1; fi
elif [ "$mode" = names ]; then
    echo 'Reading the names that the client gives to a screen reader, on Xvfb'
    export GDK_BACKEND=x11 GTK_A11Y=atspi
    /usr/libexec/at-spi-bus-launcher --launch-immediately --a11y=1 > input.log 2>&1 &
    trace=$!
    address() { gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress; }
    await address
    readers=$(address | sed "s/^('//; s/',)$//")
    "$(command -v dwm || command -v dwm.default)" &
    manager=$!
    sleep 1
    mkdir notes/apps
    printf '# First\n\n[Second](second.md)\n\n- [ ] A task\n' > notes/first.md
    printf '# Second\n' > notes/second.md
    printf '<!doctype html><title>Page title</title><script src="page.js"></script><p>Words of the page</p><button>Press</button><input>\n' > notes/apps/page.html
    printf '// Nothing\n' > notes/apps/page.js
    "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    await xdotool search --onlyvisible --name 'Sanukite'
    focused() { xdotool getwindowfocus getwindowname 2>/dev/null | grep -q -- "$1"; }
    root=/org/a11y/atspi/accessible/root
    ask() {
        DBUS_SESSION_BUS_ADDRESS="$readers" gdbus call --session --timeout 10 --dest "$1" --object-path "$2" --method "$3" ${4+"$4" "$5"} 2>&1
    }
    app=
    registered() {
        app=$(ask org.a11y.atspi.Registry "$root" org.a11y.atspi.Accessible.GetChildren | grep -o "':1\.[0-9]*'" | tail -n 1 | tr -d "'")
        test -n "$app"
    }
    await registered
    await focused 'Sanukite'
    plain() { sed "s/^(<\{0,1\}['\"]//; s/['\"]>\{0,1\},)\$//"; }
    # One line for each control that shows: its role, 1 if the keyboard can be on it, its name.
    walk() {
        # Each child is a name on the bus and a path. A page answers from a process of its own.
        for child in $(ask "$1" "$2" org.a11y.atspi.Accessible.GetChildren | grep -o "'[^']*', objectpath '/[^']*'\|'[^']*', '/[^']*'" | sed "s/', objectpath '/=/; s/', '/=/; s/'//g"); do
            path=${child#*=}
            child=${child%%=*}
            state=$(ask "$child" "$path" org.a11y.atspi.Accessible.GetState | sed 's/^(\[uint32 \([0-9]*\),.*/\1/')
            case $state in ''|*[!0-9]*) continue ;; esac
            # AT-SPI counts "showing" as state 25 and "focusable" as state 11. The first object of
            # a page does not say that it shows. The ones below it do.
            [ $((state >> 25 & 1)) = 1 ] || [ "$child" != "$app" ] || continue
            echo "$(ask "$child" "$path" org.a11y.atspi.Accessible.GetRoleName | plain)|$((state >> 11 & 1))|$(ask "$child" "$path" org.freedesktop.DBus.Properties.Get org.a11y.atspi.Accessible Name | plain)"
            walk "$child" "$path"
        done
    }
    # A name needs a letter, a digit, a kana or a kanji. The last two begin with the bytes E3 to
    # E9 in UTF-8, and the arrows and pictures on the buttons with E2 or EF.
    letters="[A-Za-z0-9$(printf '\343')-$(printf '\351')]"
    nameless=0
    page=
    seen() {
        sleep 1
        walk "$app" "$root" > controls
        echo "$1: $(wc -l < controls) controls, $(grep -c '^[^|]*|1|' controls) of them for the keyboard"
        shift
        while IFS='|' read -r role keyboard name; do
            case $role in
                # WebKit leaves the role of its objects empty here. Their names are up to the page.
                '') continue ;;
                # GTK can put the keyboard on the frame that scrolls. The control is inside it.
                generic|panel|filler|'scroll pane') continue ;;
                application|dialog|label) [ "$keyboard" = 1 ] || continue ;;
                button|'toggle button'|'check box'|'text box'|'search box'|'combo box'|list|'list item') ;;
                *) [ "$keyboard" = 1 ] || continue ;;
            esac
            # WebKit has a text view of GTK in the page view, to look up the keys of an edit. It
            # marks that view as hidden, and GTK 4.14 takes the mark away when the view shows.
            if [ -n "$page" ] && [ "$role|$name" = 'text box|' ]; then page=; continue; fi
            if ! printf '%s\n' "$name" | LC_ALL=C grep -q "$letters"; then
                echo "  No name to speak: $role \"$name\""
                nameless=$((nameless+1))
            fi
        done < controls
        for name in "$@"; do
            grep -Fq "|1|$name" controls || { echo "  Missing for the keyboard: $name"; nameless=$((nameless+1)); }
        done
    }
    pick() {
        xdotool key "$1"
        await focused "$2"
        sleep 1
        if [ -n "${3-}" ]; then
            xdotool type --delay 200 "$3"
            sleep 1
            xdotool key Return
        fi
    }
    last_button() {
        eval "$(xdotool getwindowgeometry --shell "$(xdotool getwindowfocus)")"
        xdotool mousemove $((X + WIDTH - 44)) $((Y + HEIGHT - 17)) click 1
    }
    sleep 2
    seen 'The window' ノートを検索 '保管庫のノート' 'Markdown 本文' '表示モード: ライブプレビュー' 新規ノート 新規フォルダー サイドバー 戻る 集中モード 'アウトラインとリンク' タスクを挿入 first second 設定 書式 ノート内を検索
    xdotool key ctrl+h
    seen 'Find and replace' 置換 ノート内を検索 置換後の文字列
    xdotool key Escape
    pick ctrl+comma '^設定$'
    seen 'Appearance settings' 既定値に戻す 適用
    for label in 本文のフォント コードのフォント '文字サイズ' テーマ '言語（再起動後に反映）'; do
        grep -Fq "|$label" controls || { echo "Missing setting: $label"; nameless=$((nameless+1)); }
    done
    xdotool key Escape
    await focused 'Sanukite'
    xdotool key ctrl+e
    seen 'The window that shows the note for reading' '表示モード: 閲覧' 閲覧
    xdotool key ctrl+e
    xdotool key ctrl+grave
    seen 'The window with the agent' 'AI パネル: Codex' メッセージ 停止 送信
    xdotool key ctrl+grave
    pick ctrl+p '^コマンド$'
    seen 'The commands' コマンドを検索 コマンド
    xdotool key Escape
    await focused 'Sanukite'
    # Opens the form of a place to synchronize with, up to the point where it asks for an account.
    place() {
        pick ctrl+p '^コマンド$' 同期と競合
        await focused '^同期先$'
        sleep 1
        [ -z "${2-}" ] || seen 'The places to synchronize with' 同期先を検索 同期先 'Sanukite Server'
        xdotool type --delay 100 "$1"
        sleep 1
        xdotool key Return
        await focused '^同期先への接続$'
        sleep 1
        last_button
        sleep 2
    }
    place Server list
    await focused '^Sanukite Server$'
    seen 'The form of a Server' 招待リンク PIN
    xdotool key Escape
    await focused '·  Sanukite'
    for name in Dropbox GitHub Google; do
        place "$name"
        seen "The form of $name" 'クライアント ID'
        xdotool key Escape
        await focused '·  Sanukite'
    done
    xdotool key ctrl+shift+f
    xdotool type --delay 50 second
    sleep 2
    xdotool key Return
    await focused 'second.md'
    # The version before this change is the one that the history offers.
    xdotool key ctrl+End
    xdotool type --delay 50 later
    xdotool key ctrl+s
    await grep -Fq later notes/second.md
    sleep 1
    pick ctrl+p '^コマンド$' 下書き
    await focused '^下書きと履歴$'
    seen 'The earlier versions' '下書きと履歴を検索' '下書きと履歴'
    xdotool key Return
    await focused '^別のノートを作成$'
    seen 'An earlier version' 内容
    xdotool key Escape
    await focused '·  Sanukite'
    pick F2 '^名前を変更$'
    seen 'The form for a new name' 名前
    xdotool type --delay 50 moved
    sleep 1
    last_button
    await focused 'moved.md'
    sleep 1
    pick ctrl+p '^コマンド$' 承認
    await focused '^承認履歴$'
    seen 'The approved changes' 'first.md を選択' 変更の内容 差分
    xdotool key Escape
    await focused '·  Sanukite'
    pick ctrl+p '^コマンド$' HTML
    await focused '^HTML アプリとソース$'
    seen 'The HTML apps' 'HTML アプリとソースを検索' 'HTML アプリとソース'
    xdotool key Return
    await focused '^page.html'
    sleep 5
    page=1
    # The last two come from the process of the page, through its sandbox.
    seen 'An HTML app' ソース 'この版を実行…' 'Page title' Press
    xdotool key ctrl+e
    seen 'The source of an HTML app' ソース '編集するファイル: page.html'
    [ "$nameless" = 0 ] || { echo "$nameless controls have no name to speak"; exit 1; }
    if grep -q 'Gtk-CRITICAL' client.log; then echo 'GTK reports a mistake of the client'; exit 1; fi
elif [ "$mode" = wayland ]; then
    echo 'Starting GTK on Wayland under a headless sway'
    start_sway
    GDK_BACKEND=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    titled() { titles | grep -Eq -- "$1"; }
    await titled 'Sanukite'
    sleep 2
    # A desktop finds the entry of its menu, and with it the icon, by this name.
    swaymsg -t get_tree | grep -Eq '"app_id": ?"org\.sanukite\.Desktop"' || { echo 'The window does not name org.sanukite.Desktop'; exit 1; }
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
    echo 'Pasting a part of a web page as Markdown'
    printf '<h2>Tides</h2><p>See <a href="https://example.com/a">the page</a></p><ul><li>high</li></ul>' | wl-copy --type text/html
    keys -M ctrl -k End -m ctrl
    keys -k Return
    keys -M ctrl v -m ctrl
    sleep 1
    keys -M ctrl s -m ctrl
    await grep -Fxq '## Tides' notes/*.md
    await grep -Fxq 'See [the page](https://example.com/a)' notes/*.md
    await grep -Fxq -- '- high' notes/*.md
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
    sway_input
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
elif [ "$mode" = ibus-wayland ]; then
    echo "Starting $(ibus version) with Mozc beside GTK on Wayland under a headless sway"
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    start_sway
    export XDG_SESSION_TYPE=wayland
    ibus_settings
    ibus-daemon --replace --panel=disable > input.log 2>&1 &
    input=$!
    await ibus list-engine
    dbus-monitor --address "$(ibus address)" > trace.log 2>&1 &
    trace=$!
    # GTK speaks to IBus with the module of IBus, on the bus of IBus, and not through sway.
    GDK_BACKEND=wayland GTK_IM_MODULE=ibus "$desktop/sanukite-desktop" "$work/notes" > client.log 2>&1 &
    client=$!
    sway_input
    engine() { ibus engine mozc-jp; test "$(ibus engine)" = mozc-jp; }
    toggle() { keys -k Zenkaku_Hankaku; }
    state() { sleep 1; }
    await shown 'Sanukite'
    sleep 2
    japanese_input
    if grep -q 'is not supported' client.log; then echo 'The library of IBus dropped a notice of the engine'; exit 1; fi
    if ! grep -q 'member=CommitText' trace.log; then
        echo 'The text did not come from IBus on its bus'
        exit 1
    fi
elif [ "$mode" = ibus-gnome ]; then
    echo "Starting $(gnome-shell --version) without a screen, with $(ibus version) and Mozc, beside GTK on Wayland"
    unset IBUS_ENABLE_SYNC_MODE FCITX_ENABLE_SYNC_MODE
    export XDG_SESSION_TYPE=wayland
    ibus_settings
    start_gnome
    # The shell answers before it has ended its start. Until then the test only asks it whether
    # it has, and makes its keyboard afterwards. In two starts, the keyboard was made while the
    # shell did not show its stage yet, and the shell then drew no frame and never ended its
    # start. In Clutter 46.2 the stage schedules no frame while an event waits in its queue and
    # an update is marked as scheduled, and a frame that comes while the stage is hidden leaves
    # that mark set.
    started() { shell "Main.layoutManager._startingUp ? (() => { throw new Error('The shell is starting'); })() : true"; }
    await started
    gnome_input
    # The shell starts with its overview open, where keys go to its search.
    shell 'Main.overview.hide()'
    # The IBus that the shell started for this home.
    spawned() {
        for pid in $(pgrep -x ibus-daemon); do
            if tr '\0' '\n' 2>/dev/null < "/proc/$pid/environ" | grep -Fxq "HOME=$work"; then
                input=$pid
                return 0
            fi
        done
        return 1
    }
    await spawned
    await ibus address
    dbus-monitor --address "$(ibus address)" > trace.log 2>&1 &
    trace=$!
    # GTK is left to choose how it reaches the input method, and what it says to the shell
    # goes to a log.
    WAYLAND_DEBUG=1 GDK_BACKEND=wayland "$desktop/sanukite-desktop" "$work/notes" > client.log 2> wire.log &
    client=$!
    engine() { test "$(ibus engine)" = mozc-jp; }
    # The other input source is chosen as in the menu of the top bar. The keys of GNOME for
    # it are Super with Space, which the shell hands to the input method first, and Mozc
    # takes them as a space while it composes kana: the last step reports that.
    toggle() { shell 'global.sanukite.next()'; }
    state() {
        case $1 in
            1) test "$(ibus engine)" = xkb:us::eng ;;
            *) test "$(ibus engine)" = mozc-jp ;;
        esac
    }
    await shown 'Sanukite'
    sleep 2
    japanese_input
    if ! grep -q 'zwp_text_input_v3[@#][0-9]*\.commit_string' wire.log; then
        echo 'The text did not come through the text input of Wayland'
        exit 1
    fi
    gnome_candidates
    # Reported and not judged. It leaves the note with whatever the keys put into it.
    shell "global.sanukite.chord('Super_L', 'space')"
    sleep 2
    with_ctrl s
    sleep 2
    echo "After Super with Space the input source is $(ibus engine 2>/dev/null), and the last line of the note has $(tail -n 1 notes/*.md | od -An -c | tr -s ' \n' ' ')"
else
    echo "Unknown check: $mode"
    exit 2
fi
passed=1
echo SANUKITE_SESSION_OK
