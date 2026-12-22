#!/usr/bin/env bash
# Launch the Mac app that the job built, wait for its window and its first Vault, type into
# the note and save it, then use its menus, its Vault panel and its sync panel through the
# accessibility interface, as a person at the keyboard would. The app keeps its state in the
# home folder and in the keychain, and the keys go to whatever is in front, so this runs on
# a disposable runner only.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]] ||
    { echo 'Requires a disposable GitHub-hosted runner'; exit 1; }
products="$(xcodebuild -project apps/apple/Sanukite.xcodeproj -scheme Sanukite-Mac -configuration Debug \
    -showBuildSettings | awk -F' = ' '$1 ~ /^ *BUILT_PRODUCTS_DIR$/ { print $2; exit }')"
app="$products/Sanukite.app"
test -x "$app/Contents/MacOS/Sanukite"
test -x "$app/Contents/MacOS/sanukite-plugin"
# The Server that the app connects to, and the command line that acts as a second device.
cargo build --locked -p sanukite --bin sanukite -p sanukite-server --bin sanukite-server
server=target/debug/sanukite-server
cli=target/debug/sanukite
support="$HOME/Library/Application Support/Sanukite"
# The Rust core keeps the state of each Vault here, for the app and for the command line.
state="$HOME/Library/Application Support/org.Sanukite.Sanukite/vaults"
reports="$HOME/Library/Logs/DiagnosticReports"
[[ ! -e "$support" ]] || { echo 'The home folder already has state of the app'; exit 1; }
work="$(mktemp -d "$RUNNER_TEMP/sanukite-mac.XXXXXXXX")"

# The windows of a process, as the window server lists them for any program.
cat > "$work/windows.swift" <<'SWIFT'
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
let windows = (listed as? [[String: Any]] ?? []).filter {
    ($0[kCGWindowOwnerPID as String] as? Int) == pid && ($0[kCGWindowLayer as String] as? Int) == 0
}
var wide = false
for window in windows {
    let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
    let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
    let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
    print("window \(width) x \(height)")
    if width >= 760 && height >= 480 { wide = true }
}
exit(wide ? 0 : 1)
SWIFT
xcrun swiftc -O "$work/windows.swift" -o "$work/windows"

touch "$work/started"
"$app/Contents/MacOS/Sanukite" > "$work/app.log" 2>&1 &
pid=$!
passed=
cleanup() {
    if [[ -z "$passed" ]]; then
        echo 'Output of the app:'
        tail -n 40 "$work/app.log" || true
        ls -la "$support" "$support/Vaults" "$support/Vaults/メモ" "$state" 2>&1 || true
        ls -t "$reports" 2>/dev/null | grep -i sanukite | head -n 3 || true
    fi
    if [[ -z "$passed" && -e "$work/ui.applescript" ]] && kill -0 "$pid" 2>/dev/null; then
        echo 'What the app shows in front:'
        ui dump || true
        echo 'Programs with a window:'
        osascript -e 'tell application "System Events" to get name of every process whose visible is true' || true
    fi
    if [[ -n "${serving:-}" ]]; then kill "$serving" 2>/dev/null || true; wait "$serving" 2>/dev/null || true; fi
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT
await() {
    local limit=$((SECONDS + 90))
    while (( SECONDS < limit )); do
        if "$@" > /dev/null 2>&1; then return 0; fi
        kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; return 1; }
        sleep 0.5
    done
    echo "Timed out waiting for $*"
    return 1
}
await "$work/windows" "$pid"
"$work/windows" "$pid"
# The app makes a Vault of its own on the first launch and opens it through the Rust core
# it links, which then keeps a folder of state for that Vault.
await test -d "$support/Vaults/メモ"
opened() { [[ -n "$(find "$state" -mindepth 1 -maxdepth 1 -newer "$work/started" 2>/dev/null)" ]]; }
await opened
sleep 10
kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; exit 1; }
"$work/windows" "$pid" > /dev/null
# Keys as from a keyboard, which the images of the hosted runners let osascript send through
# System Events. The app starts on a new note with the keyboard in its text, and the phrase
# begins with a digit so that no correction of the system rewrites it.
osascript - "$pid" '7 keys sent by system events' <<'OSA'
on run argv
    tell application "System Events"
        set frontmost of (first process whose unix id is ((item 1 of argv) as integer)) to true
        delay 2
        keystroke (item 2 of argv)
        delay 1
        keystroke "s" using command down
    end tell
end run
OSA
typed() { grep -rqF 'keys sent by system events' "$support/Vaults/メモ"; }
await typed

# The menus and the elements of the window, through System Events. A request names an element
# by its role and by a text a person reads on it. The words of a request reach the script
# through a file, which it reads as UTF-8.
cat > "$work/ui.applescript" <<'OSA'
-- What the app shows in front: its window, or the sheet that covers it.
on surfaceOf(proc)
    tell application "System Events"
        set areaRef to window 1 of proc
        repeat while (count of sheets of areaRef) > 0
            set areaRef to sheet 1 of areaRef
        end repeat
        return areaRef
    end tell
end surfaceOf

on clipped(longText)
    if (length of longText) > 80 then return (text 1 thru 80 of longText) & "..."
    return longText
end clipped

-- The texts by which a person would name an element.
on labelsOf(elRef, forDisplay)
    set found to {}
    set labelKinds to {"name", "description", "title", "value", "help", "placeholder"}
    repeat with n from 1 to 6
        set rawValue to missing value
        try
            tell application "System Events"
                if n is 1 then
                    set rawValue to name of elRef
                else if n is 2 then
                    set rawValue to description of elRef
                else if n is 3 then
                    set rawValue to title of elRef
                else if n is 4 then
                    set rawValue to value of elRef
                else if n is 5 then
                    set rawValue to help of elRef
                else
                    set rawValue to value of attribute "AXPlaceholderValue" of elRef
                end if
            end tell
        end try
        if rawValue is not missing value then
            set shown to missing value
            try
                set shown to rawValue as text
            end try
            if shown is not missing value then
                if forDisplay then
                    set end of found to (item n of labelKinds) & "=" & my clipped(shown)
                else
                    set end of found to shown
                end if
            end if
        end if
    end repeat
    return found
end labelsOf

on elementNamed(proc, roleName, wantedLabel, whichOne)
    set hitElement to missing value
    set areaRef to my surfaceOf(proc)
    tell application "System Events" to set everything to entire contents of areaRef
    repeat with el in everything
        set elRef to contents of el
        set roleText to ""
        try
            tell application "System Events" to set roleText to (role of elRef) as text
        end try
        if roleText is roleName then
            if (my labelsOf(elRef, false)) contains wantedLabel then
                set hitElement to elRef
                if whichOne is not "last" then exit repeat
            end if
        end if
    end repeat
    if hitElement is missing value then error "No " & roleName & " is named " & wantedLabel
    return hitElement
end elementNamed

on pressElement(elRef)
    tell application "System Events"
        set usable to true
        try
            set usable to enabled of elRef
        end try
        if usable is not true then error "The element is not enabled"
        try
            perform action "AXPress" of elRef
        on error
            click elRef
        end try
    end tell
end pressElement

on focusElement(proc, elRef)
    tell application "System Events"
        set frontmost of proc to true
        try
            set focused of elRef to true
        end try
        set nowFocused to false
        try
            set nowFocused to focused of elRef
        end try
        if nowFocused is not true then click elRef
    end tell
end focusElement

on chooseMenu(proc, wantedLabel)
    tell application "System Events"
        repeat with barItem in (menu bar items of menu bar 1 of proc)
            set barRef to contents of barItem
            if exists (menu item wantedLabel of menu 1 of barRef) then
                set menuEntry to menu item wantedLabel of menu 1 of barRef
                if (enabled of menuEntry) is not true then error "The menu item " & wantedLabel & " is not enabled"
                click menuEntry
                return (name of barRef) as text
            end if
        end repeat
    end tell
    error "No menu has the item " & wantedLabel
end chooseMenu

on sheetDepth(proc)
    set depth to 0
    tell application "System Events"
        set areaRef to window 1 of proc
        repeat while (count of sheets of areaRef) > 0
            set areaRef to sheet 1 of areaRef
            set depth to depth + 1
        end repeat
    end tell
    return depth
end sheetDepth

on describe(proc)
    set areaRef to my surfaceOf(proc)
    tell application "System Events"
        set report to "In front: " & ((role of areaRef) as text) & linefeed
        set everything to entire contents of areaRef
    end tell
    repeat with el in everything
        set elRef to contents of el
        set rowText to ""
        tell application "System Events"
            try
                set rowText to (role of elRef) as text
            end try
            try
                set rowText to rowText & " " & ((subrole of elRef) as text)
            end try
            try
                if (enabled of elRef) is not true then set rowText to rowText & " (not enabled)"
            end try
        end tell
        set AppleScript's text item delimiters to "; "
        set rowText to rowText & " | " & ((my labelsOf(elRef, true)) as text)
        set AppleScript's text item delimiters to ""
        if rowText starts with "AXButton" then
            try
                tell application "System Events" to set attrNames to name of every attribute of elRef
                tell application "System Events" to set actionNames to name of every action of elRef
                set AppleScript's text item delimiters to ","
                set rowText to rowText & " <" & (attrNames as text) & "> <" & (actionNames as text) & ">"
                set AppleScript's text item delimiters to ""
            end try
        end if
        set report to report & rowText & linefeed
    end repeat
    return report
end describe

on describeMenus(proc)
    set report to ""
    tell application "System Events"
        repeat with barItem in (menu bar items of menu bar 1 of proc)
            set barRef to contents of barItem
            set rowText to ""
            try
                set rowText to (name of barRef) as text
            end try
            set rowText to rowText & ":"
            try
                repeat with menuEntry in (menu items of menu 1 of barRef)
                    try
                        set rowText to rowText & " [" & ((name of menuEntry) as text) & "]"
                    end try
                end repeat
            end try
            set report to report & rowText & linefeed
        end repeat
    end tell
    return report
end describeMenus

on run argv
    set request to paragraphs of (do shell script "cat " & quoted form of (item 2 of argv))
    set wantedAction to item 1 of request
    tell application "System Events" to set proc to first process whose unix id is ((item 1 of argv) as integer)
    if wantedAction is "menu" then
        return my chooseMenu(proc, item 2 of request)
    else if wantedAction is "has" then
        my elementNamed(proc, item 2 of request, item 3 of request, "first")
        return "found"
    else if wantedAction is "press" then
        set whichOne to "first"
        if (count of request) > 3 then set whichOne to item 4 of request
        my pressElement(my elementNamed(proc, item 2 of request, item 3 of request, whichOne))
        return "pressed"
    else if wantedAction is "focus" then
        my focusElement(proc, my elementNamed(proc, item 2 of request, item 3 of request, "first"))
        return "focused"
    else if wantedAction is "type" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            keystroke (item 2 of request)
            delay 1
        end tell
        return "typed"
    else if wantedAction is "enter" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            key code 36
            delay 0.5
        end tell
        return "typed"
    else if wantedAction is "paste" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            keystroke "v" using command down
            delay 1
        end tell
        return "pasted"
    else if wantedAction is "sheets" then
        return my sheetDepth(proc)
    else if wantedAction is "dump" then
        return my describe(proc)
    else if wantedAction is "menus" then
        return my describeMenus(proc)
    end if
    error "Unknown request " & wantedAction
end run
OSA
ui() {
    printf '%s\n' "$@" > "$work/request"
    osascript "$work/ui.applescript" "$pid" "$work/request"
}
closed() { [[ "$(ui sheets)" == 0 ]]; }
# The same elements read with the accessibility interface itself, to compare.
cat > "$work/ax.swift" <<'SWIFT'
import ApplicationServices
import Foundation

let pid = pid_t(CommandLine.arguments[1])!
print("trusted \(AXIsProcessTrusted())")
let app = AXUIElementCreateApplication(pid)
func attr(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}
func text(_ value: CFTypeRef?) -> String? {
    if let string = value as? String { return string }
    if let string = value as? NSAttributedString { return string.string }
    if let number = value as? NSNumber { return number.stringValue }
    return nil
}
func walk(_ element: AXUIElement, _ depth: Int) {
    let role = text(attr(element, "AXRole")) ?? "?"
    var parts: [String] = []
    for key in ["AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPlaceholderValue", "AXIdentifier", "AXHelp"] {
        if let found = text(attr(element, key)), !found.isEmpty { parts.append("\(key)=\(found.prefix(60))") }
    }
    if role == "AXButton" {
        var names: CFArray?
        AXUIElementCopyAttributeNames(element, &names)
        parts.append("names=" + ((names as? [String]) ?? []).joined(separator: ","))
    }
    print(String(repeating: "  ", count: depth) + role + " " + parts.joined(separator: "; "))
    if depth < 40, let children = attr(element, "AXChildren") as? [AXUIElement] {
        for child in children { walk(child, depth + 1) }
    }
}
if let windows = attr(app, "AXWindows") as? [AXUIElement] {
    for window in windows { walk(window, 0) }
} else {
    print("no windows")
}
SWIFT
xcrun swiftc -O "$work/ax.swift" -o "$work/ax" || true
saved() { grep -rqF -- "$1" "$2"; }
vault="$support/Vaults/メモ"

# What the menus and the panels are made of, before anything depends on it.
echo '--- menus'
ui menus || true
echo '--- window'
ui dump || true
ui menu 'ノートを開く' || true
sleep 3
echo '--- list of notes'
ui dump || true
ui press AXButton '閉じる' || ui enter || true
sleep 2
ui menu '同期' || true
sleep 3
echo '--- sync panel'
ui dump || true
echo '--- the same through the accessibility interface'
if [[ -x "$work/ax" ]]; then "$work/ax" "$pid" || true; fi
ui press AXButton '閉じる' || ui enter || true
sleep 2
ui menu 'コマンド' || true
sleep 3
echo '--- commands'
ui dump || true
ui press AXButton '閉じる' || ui enter || true
sleep 2
ui press AXButton 'Vault と設定' || true
sleep 3
echo '--- Vault panel'
ui dump || true
ui press AXButton '閉じる' || ui enter || true
sleep 2
echo "--- sheets: $(ui sheets || true)"
security list-keychains || true
security show-keychain-info || true

echo 'Inserting a task from the menu of the note, and saving from the menu'
ui focus AXTextArea 'Markdown 本文'
ui enter
ui menu 'タスクを挿入'
ui type '4 after the menu'
ui menu '保存'
await saved '- [ ] 4 after the menu' "$vault"

echo 'Changing the view from the menu: the reading view takes no text, the source view does'
ui menu '閲覧'
ui type '5 typed in the reading view'
ui menu '原文'
ui enter
ui type '6 typed in the source view'
ui menu '保存'
await saved '6 typed in the source view' "$vault"
if grep -rqF '5 typed in the reading view' "$support/Vaults"; then
    echo 'The reading view took text from the keyboard'
    exit 1
fi
ui menu 'ライブ'

echo 'Opening the list of notes from the menu, and closing it'
ui menu 'ノートを開く'
await ui has AXTextField 'ノート・別名・本文を検索'
ui press AXButton '閉じる'
await closed

echo 'Making a second Vault in the Vault panel, writing there, and returning to the first'
ui press AXButton 'Vault と設定'
await ui has AXTextField '新しい Vault 名'
ui focus AXTextField '新しい Vault 名'
ui type Second
await ui press AXButton '作成'
await test -d "$support/Vaults/Second"
await closed
ui focus AXTextArea 'Markdown 本文'
ui type '2 in the second vault'
ui menu '保存'
await saved '2 in the second vault' "$support/Vaults/Second"
ui press AXButton 'Vault と設定'
await ui press AXButton 'メモ'
await closed
ui focus AXTextArea 'Markdown 本文'
ui enter
ui type '3 back in the first vault'
ui menu '保存'
await saved '3 back in the first vault' "$vault"
if grep -rqF '3 back in the first vault' "$support/Vaults/Second"; then
    echo 'The text went to the Vault that was left'
    exit 1
fi

echo 'Connecting to a Server in the sync panel, and approving the first sync'
"$server" --data "$work/server" --bind 127.0.0.1 --port 0 --show-invite > "$work/invite" &
serving=$!
invited() { grep -q '^sanukite://pair' "$1"; }
await invited "$work/invite"
kept() { security find-generic-password -s app.sanukite.server > /dev/null 2>&1; }
if kept; then echo 'The keychain already has credentials of the app'; exit 1; fi
await ui has AXButton '端末のみ'
# The invitation goes through the clipboard, as from a message, and leaves it afterwards.
grep '^sanukite://pair' "$work/invite" | tr -d '\n' | pbcopy
ui menu '同期'
await ui has AXTextField '招待文字列'
ui focus AXTextField '招待文字列'
ui paste
pbcopy < /dev/null
await ui press AXButton '接続して内容を確認' last
await ui press AXButton '同期を開始'
await kept
listed() { "$server" --data "$work/server" devices | grep -q Apple; }
await listed

echo 'Receiving the notes of the app on a second device, and a note of that device in the app'
mkdir "$work/replica"
export REPLICA="$work/replica"
"$server" --data "$work/server" --show-invite pair > "$work/second"
grep '^sanukite://pair' "$work/second" |
    jq -Rc '{op:"pair",root:env.REPLICA,device:"Checker",invite:.}' | "$cli" call |
    jq -ec '{op:"sync",root:env.REPLICA,credentials:.data.credentials} | select(.credentials)' > "$work/sync"
replicate() { "$cli" call < "$work/sync" | jq -e '.ok' > /dev/null; }
received() { replicate && grep -rqF -- "$1" "$work/replica"; }
await received '7 keys sent by system events'
printf 'written by the command line\n' > "$work/replica/from the command line.md"
replicate
await cmp -s "$work/replica/from the command line.md" "$vault/from the command line.md"

echo 'Sending a later change with the sync command of the menu'
ui press AXButton '閉じる'
await closed
ui focus AXTextArea 'Markdown 本文'
ui enter
ui type '8 sent after the connection'
ui menu '保存'
await saved '8 sent after the connection' "$vault"
ui menu '同期'
await received '8 sent after the connection'
await ui has AXButton '同期済み'

echo 'Ending the connection in the sync panel, which removes the credentials from the keychain'
ui press AXButton '同期済み'
await ui has AXButton '今すぐ同期'
await ui press AXButton '接続を解除'
await ui press AXButton '解除する'
await ui has AXTextField '招待文字列'
released() { ! kept; }
await released
ui press AXButton '閉じる'
await closed
await ui has AXButton '端末のみ'
kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; exit 1; }
if ls "$reports" 2>/dev/null | grep -qi '^Sanukite'; then echo 'The app left a crash report'; exit 1; fi
passed=1
echo SANUKITE_MAC_LAUNCH_OK
