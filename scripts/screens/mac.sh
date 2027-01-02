#!/usr/bin/env bash
# Take pictures of the Mac app that the job built. The app keeps its state in the home folder and
# the keys go to whatever is in front, so this runs on a disposable runner only.
# The screen of a runner has 1024 x 768 points, so the window has 980 x 700 and the Dock hides.
# Usage: mac.sh <Sanukite.app> <folder for the pictures> <look>
# A look is first-launch, or a language and a theme, as ja-dark.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
[[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]] ||
    { echo 'Requires a disposable GitHub-hosted runner'; exit 1; }
app="$1/Contents/MacOS/Sanukite"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
support="$HOME/Library/Application Support/Sanukite"
pid=
stop() {
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    pid=
}
trap stop EXIT
script() {
    osascript - "$pid" "$@" <<'OSA'
on run argv
    set request to item 2 of argv
    tell application "System Events"
        set proc to first process whose unix id is ((item 1 of argv) as integer)
        set frontmost of proc to true
        delay 0.3
        if request is "size" then
            set position of window 1 of proc to {20, 40}
            set size of window 1 of proc to {(item 3 of argv) as integer, (item 4 of argv) as integer}
        else if request is "type" then
            keystroke (item 3 of argv)
        else if request is "code" then
            key code ((item 3 of argv) as integer)
        else if request is "command" then
            keystroke (item 3 of argv) using command down
        else if request is "sidebar" then
            keystroke "s" using {command down, control down}
        end if
        delay 0.8
    end tell
end run
OSA
}
defaults write com.apple.dock autohide -bool true
killall Dock || true
number=0
picture() {
    kill -0 "$pid" 2>/dev/null || { echo "The app ended before $1"; tail -n 20 "$out/$name.log"; exit 1; }
    sleep 0.6
    number=$((number + 1))
    screencapture -x -R20,40,980,700 "$(printf '%s/%s-%02d-%s.png' "$out" "$name" "$number" "$1")"
}
# A step that fails leaves the pictures of the others.
try() { "$@" > /dev/null || echo "$name: could not run $*"; }
# Run a command by its English name, which finds it in either language.
run() {
    try script command p
    try script type "$2"
    try script code 36
    sleep 1
    picture "$1"
    try script code 53
    sleep 0.6
}
start() {
    stop
    name="mac-$1"
    number=0
    rm -rf "$support" "$HOME/Library/Application Support/org.Sanukite.Sanukite"
    if [[ "$1" != first-launch ]]; then sh "$here/vault.sh" "$support/Vaults/研究ノート"; fi
    SANUKITE_LANGUAGE="$2" "$app" -vault 研究ノート -theme "$3" > "$out/$name.log" 2>&1 &
    pid=$!
    sleep 7
    try script size 980 700
}
tour() {
    picture start
    try script command o
    picture open-note
    printf '海辺のフィールドワーク' | pbcopy
    try script command v
    sleep 1
    picture search
    # Return opens the first result.
    try script code 36
    sleep 1.5
    # What was looked for is selected. The right arrow leaves only the caret.
    try script code 124
    picture live
    try script command 3
    picture read
    try script code 121
    picture read-end
    try script command 2
    picture source
    try script command 1
    try script code 121
    picture live-end
    try script command f
    picture find
    try script code 53
    try script command p
    picture commands
    try script code 53
    local panel
    for panel in graph tags bookmarks properties 'outline and links' 'drafts and history' \
        'suggested changes' 'switch vault' 'sync and conflicts'; do
        run "${panel// /-}" "$panel"
    done
    try script command ,
    sleep 1
    picture settings
    try script command w
    try script command n
    sleep 1
    picture new-note
    try script type '[['
    picture link-suggestions
    try script code 53
    # The smallest window, with a note and then with the sidebar over it.
    try script command '['
    try script size 560 400
    sleep 1
    picture narrow
    try script sidebar
    picture narrow-sidebar
}
look="$3"
if [[ "$look" == first-launch ]]; then
    start first-launch ja light
    picture first
else
    start "$look" "${look%-*}" "${look#*-}"
    tour
fi
