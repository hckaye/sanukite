#!/bin/sh
# Take pictures of the Linux client. Run inside an isolated Xvfb. Only invented notes are shown.
# Usage: linux.sh <folder of sanukite-desktop> <folder for the pictures> <look>
# A look is first-launch, or a language and a theme, as ja-dark. Each one can run beside the others.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
desktop=$(cd "$1" && pwd)/sanukite-desktop
mkdir -p "$2"
out=$(cd "$2" && pwd)
work=$(mktemp -d /tmp/sanukite-screens.XXXXXXXX)
export HOME="$work" XDG_DATA_HOME="$work/data" XDG_STATE_HOME="$work/state" XDG_CACHE_HOME="$work/cache"
export XDG_CONFIG_HOME="$work/config" XDG_RUNTIME_DIR="$work/run"
export GSK_RENDERER=cairo GDK_BACKEND=x11 GTK_A11Y=none GSETTINGS_BACKEND=memory
umask 077
mkdir "$work/run"
client=
stop() {
    if [ -n "$client" ]; then kill "$client" 2>/dev/null || :; wait "$client" 2>/dev/null || :; fi
    client=
}
trap 'stop; rm -rf -- "$work"' EXIT
shown() { xdotool search --onlyvisible --name "$1" 2>/dev/null | tail -1; }
# start <name> <language> <theme> <first note, or nothing for the first launch>
start() {
    stop
    name=$1
    export SANUKITE_LANGUAGE="$2"
    vault="$work/$name/研究ノート"
    rm -rf "$work/data" "$work/state"
    mkdir -p "$vault" "$work/data/sanukite" "$work/state/sanukite"
    if [ -n "$4" ]; then
        sh "$here/vault.sh" "$vault"
        for state in data state; do
            printf '{"last":"%s","by_path":{"%s":{"root":"%s","active":"%s","tabs":["観察日誌.md","%s"],"edit_mode":"live"}},"preferences":{"language":"%s","theme":"%s"}}' \
                "$vault" "$vault" "$vault" "$4" "$4" "$2" "$3" > "$work/$state/sanukite/desktop.json"
        done
        "$desktop" "$vault" 2>>"$work/log" &
    else
        "$desktop" 2>>"$work/log" &
    fi
    client=$!
    tries=0
    while [ -z "$(shown Sanukite)" ]; do
        tries=$((tries + 1))
        if [ "$tries" -gt 100 ]; then echo "$name: no window"; cat "$work/log"; exit 1; fi
        sleep 0.2
    done
    window=$(shown Sanukite)
    xdotool windowfocus "$window"
    sleep 2
}
number=0
picture() {
    kill -0 "$client" 2>/dev/null || { echo "$name: the client ended before $1"; cat "$work/log"; exit 1; }
    number=$((number + 1))
    import -window root "$(printf '%s/%s-%02d-%s.png' "$out" "$name" "$number" "$1")"
}
keys() { xdotool key --delay 60 "$@"; sleep 0.7; }
write() { xdotool type --delay 40 "$1"; sleep 0.8; }
# A dialog has a window of its own, which gets the keyboard without a window manager only here.
front() {
    for id in $(xdotool search --onlyvisible --name . 2>/dev/null); do
        if [ "$id" != "$window" ]; then xdotool windowfocus "$id"; fi
    done
}
back() {
    keys Escape
    xdotool windowfocus "$window"
    sleep 0.3
}
# Run a command by the word that finds it in the palette.
run() {
    keys ctrl+p
    sleep 0.5
    front
    write "$1"
    keys Return
    sleep 0.8
    front
}
tour() {
    number=0
    picture live
    keys ctrl+End
    picture live-end
    keys ctrl+e
    picture read
    for _ in 1 2 3; do keys Next; done
    picture read-end
    keys ctrl+e ctrl+shift+e
    picture split
    run 'live preview'
    xdotool windowfocus "$window"
    keys ctrl+Home ctrl+o
    front
    write 12
    picture open-note
    back
    keys ctrl+shift+f
    write 2026
    picture search
    keys Escape
    xdotool windowfocus "$window"
    keys ctrl+f
    write 2
    picture find
    keys Escape ctrl+h
    picture replace
    keys Escape ctrl+p
    front
    picture commands
    back
    keys ctrl+comma
    sleep 0.6
    front
    picture settings
    back
    for action in history 'manage vaults' 'keyboard shortcuts' graph tags sync changes recovery missing extensions bookmarks properties; do
        run "$action"
        picture "$(printf %s "$action" | tr ' ' -)"
        back
    done
    keys ctrl+grave
    picture ai
    keys ctrl+grave ctrl+n
    picture new-note
    write '[['
    sleep 0.6
    picture link-suggestions
    keys Escape BackSpace BackSpace
    xdotool windowsize "$window" 640 700
    sleep 0.8
    picture narrow
    keys F11
    picture focus
}
look=$3
if [ "$look" = first-launch ]; then
    start linux-first-launch ja light ''
    picture first
else
    start "linux-$look" "${look%-*}" "${look#*-}" 'プロジェクト/海辺のフィールドワーク.md'
    tour
fi
