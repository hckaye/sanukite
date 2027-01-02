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
SANUKITE_LANGUAGE=ja "$app/Contents/MacOS/Sanukite" > "$work/app.log" 2>&1 &
pid=$!
passed=
cleanup() {
    if [[ -z "$passed" ]]; then
        echo 'Output of the app:'
        tail -n 40 "$work/app.log" || true
        ls -la "$support" "$support/Vaults" "$support/Vaults/ノート" "$state" 2>&1 || true
        ls -t "$reports" 2>/dev/null | grep -i sanukite | head -n 3 || true
    fi
    if [[ -z "$passed" && -x "$work/ui" ]] && kill -0 "$pid" 2>/dev/null; then
        echo 'What the app shows:'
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
        if "$@" > "$work/waited" 2>&1; then return 0; fi
        kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; return 1; }
        sleep 0.5
    done
    echo "Timed out waiting for $*"
    cat "$work/waited" || true
    return 1
}
await "$work/windows" "$pid"
"$work/windows" "$pid"
# The app makes a Vault of its own on the first launch and opens it through the Rust core
# it links, which then keeps a folder of state for that Vault.
await test -d "$support/Vaults/ノート"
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
typed() { grep -rqF 'keys sent by system events' "$support/Vaults/ノート"; }
await typed

# The elements of the window, read through the accessibility interface. A request names an
# element by its role and by a text a person reads on it. System Events cannot find the
# buttons that SwiftUI draws by their text: they answer for a description that the list of
# their attributes leaves out.
cat > "$work/ui.swift" <<'SWIFT'
import ApplicationServices
import Foundation

let arguments = CommandLine.arguments
guard arguments.count >= 3, let pid = pid_t(arguments[1]) else {
    FileHandle.standardError.write(Data("usage: ui <pid> <request> ...\n".utf8))
    exit(2)
}
let app = AXUIElementCreateApplication(pid)

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}
func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}
func text(_ value: CFTypeRef?) -> String? {
    if let string = value as? String { return string }
    if let string = value as? NSAttributedString { return string.string }
    if let number = value as? NSNumber { return number.stringValue }
    return nil
}
func children(_ element: AXUIElement) -> [AXUIElement] {
    (attribute(element, "AXChildren") as? [AXUIElement]) ?? []
}
func role(_ element: AXUIElement) -> String { text(attribute(element, "AXRole")) ?? "" }

// The texts by which a person would name an element. A field of a form is named by the
// text beside it.
func labels(_ element: AXUIElement, after before: AXUIElement?) -> [String] {
    var found = ["AXTitle", "AXDescription", "AXValue", "AXPlaceholderValue", "AXHelp"].compactMap {
        text(attribute(element, $0))
    }
    if let title = attribute(element, "AXTitleUIElement"), CFGetTypeID(title) == AXUIElementGetTypeID() {
        found += ["AXValue", "AXTitle"].compactMap { text(attribute(title as! AXUIElement, $0)) }
    }
    if role(element) == "AXTextField", let before, role(before) == "AXStaticText",
       let beside = text(attribute(before, "AXValue")) {
        found.append(beside)
    }
    return found
}
func walk(_ element: AXUIElement, depth: Int = 0, after before: AXUIElement? = nil,
          _ visit: (AXUIElement, Int, AXUIElement?) -> Void) {
    visit(element, depth, before)
    guard depth < 60 else { return }
    var last: AXUIElement?
    for child in children(element) {
        walk(child, depth: depth + 1, after: last, visit)
        last = child
    }
}

let windows = (attribute(app, "AXWindows") as? [AXUIElement]) ?? []
// What the app shows in front: the sheet opened last, or else its window.
func surface() -> AXUIElement {
    var area = windows.first
    for window in windows {
        walk(window) { element, _, _ in
            if role(element) == "AXSheet" { area = element }
        }
    }
    guard let area else { fail("The app has no window") }
    return area
}
// The last words of a request: "last" takes the last element that fits, and "within" takes
// one that has the text as a part of what it is named by.
let options = Set(arguments.dropFirst(5))
func find(_ kind: String, _ wanted: String) -> AXUIElement {
    var hit: AXUIElement?
    walk(surface()) { element, _, before in
        guard options.contains("last") || hit == nil, role(element) == kind else { return }
        let names = labels(element, after: before)
        if options.contains("within") ? names.contains(where: { $0.contains(wanted) }) : names.contains(wanted) {
            hit = element
        }
    }
    guard let hit else { fail("No \(kind) is named \(wanted)") }
    return hit
}
func center(_ element: AXUIElement) -> CGPoint? {
    guard let position = attribute(element, "AXPosition"), let size = attribute(element, "AXSize") else {
        return nil
    }
    var point = CGPoint.zero
    var extent = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(size as! AXValue, .cgSize, &extent) else { return nil }
    return CGPoint(x: point.x + extent.width / 2, y: point.y + extent.height / 2)
}

switch arguments[2] {
case "has" where arguments.count >= 5:
    _ = find(arguments[3], arguments[4])
case "inside" where arguments.count >= 5:
    // The whole of it is in the window.
    func area(_ element: AXUIElement) -> CGRect? {
        guard let middle = center(element), let size = attribute(element, "AXSize") else { return nil }
        var extent = CGSize.zero
        guard AXValueGetValue(size as! AXValue, .cgSize, &extent) else { return nil }
        return CGRect(x: middle.x - extent.width / 2, y: middle.y - extent.height / 2, width: extent.width, height: extent.height)
    }
    guard let window = windows.first, let whole = area(window), let part = area(find(arguments[3], arguments[4])) else {
        fail("The element has no place on the screen")
    }
    if !whole.insetBy(dx: -1, dy: -1).contains(part) { fail("The element is at \(part), and the window at \(whole)") }
case "press" where arguments.count >= 5:
    let element = find(arguments[3], arguments[4])
    if let enabled = attribute(element, "AXEnabled") as? Bool, !enabled { fail("The element is not enabled") }
    let result = AXUIElementPerformAction(element, "AXPress" as CFString)
    if result != .success { fail("The element was not pressed: error \(result.rawValue)") }
case "focus" where arguments.count >= 5:
    let element = find(arguments[3], arguments[4])
    _ = AXUIElementSetAttributeValue(element, "AXFocused" as CFString, kCFBooleanTrue)
    usleep(300_000)
    if (attribute(element, "AXFocused") as? Bool) != true {
        // An element that does not take the keyboard this way takes it from a click.
        guard let point = center(element) else { fail("The element has no place on the screen") }
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?
                .post(tap: .cghidEventTap)
            usleep(80_000)
        }
    }
case "sheets":
    var count = 0
    for window in windows {
        walk(window) { element, _, _ in
            if role(element) == "AXSheet" { count += 1 }
        }
    }
    print(count)
case "dump":
    for window in windows {
        walk(window) { element, depth, before in
            var parts = [role(element)]
            if let subrole = text(attribute(element, "AXSubrole")) { parts.append(subrole) }
            if let enabled = attribute(element, "AXEnabled") as? Bool, !enabled { parts.append("(not enabled)") }
            let names = labels(element, after: before).filter { !$0.isEmpty }.map {
                String($0.prefix(80)).replacingOccurrences(of: "\n", with: " / ")
            }
            print(String(repeating: "  ", count: depth) + parts.joined(separator: " ")
                + (names.isEmpty ? "" : " | " + names.joined(separator: "; ")))
        }
    }
default:
    fail("Unknown request")
}
SWIFT
xcrun swiftc -O "$work/ui.swift" -o "$work/ui"
ui() { "$work/ui" "$pid" "$@"; }

# The menus and the keyboard, through System Events. The words of a request reach the script
# through a file, which it reads as UTF-8.
cat > "$work/keys.applescript" <<'OSA'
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

on run argv
    set request to paragraphs of (do shell script "cat " & quoted form of (item 2 of argv))
    set wantedAction to item 1 of request
    tell application "System Events" to set proc to first process whose unix id is ((item 1 of argv) as integer)
    if wantedAction is "menu" then
        return my chooseMenu(proc, item 2 of request)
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
    else if wantedAction is "all" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            keystroke "a" using command down
            delay 0.5
        end tell
        return "selected"
    else if wantedAction is "tab" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            key code 48
            delay 0.5
        end tell
        return "typed"
    else if wantedAction is "escape" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            key code 53
            delay 0.5
        end tell
        return "typed"
    else if wantedAction is "end" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            key code 125 using command down
            delay 0.5
        end tell
        return "typed"
    else if wantedAction is "folder" then
        tell application "System Events"
            set frontmost of proc to true
            delay 0.5
            keystroke "g" using {command down, shift down}
            delay 1.5
        end tell
        return "typed"
    end if
    error "Unknown request " & wantedAction
end run
OSA
keys() {
    printf '%s\n' "$@" > "$work/request"
    osascript "$work/keys.applescript" "$pid" "$work/request" > /dev/null
}
closed() { [[ "$(ui sheets)" == 0 ]]; }
opened() { [[ "$(ui sheets)" != 0 ]]; }
# The press of a button that closes a dialog or opens a panel acts, and can still report an
# error: the one that ends the connection reported error -25205, and the one for the vaults
# error -25200 while its panel stood there. What follows decides.
confirm() { ui press AXButton "$1" 2> /dev/null || :; }
saved() { grep -rqF -- "$1" "$2"; }
vault="$support/Vaults/ノート"
# The window reports a problem as a line with a button that dismisses it.
settled() {
    if ui has AXButton '閉じる' > /dev/null 2>&1; then
        echo 'The app reports a problem'
        return 1
    fi
}
settled

echo 'Inserting a task from the menu of the note, and saving from the menu'
ui focus AXTextArea 'Markdown 本文'
keys enter
keys menu 'タスクを挿入'
keys type '4 after the menu'
keys menu '保存'
await saved '- [ ] 4 after the menu' "$vault"

echo 'Changing the view from the menu: the reading view takes no text, the source view does'
keys menu '閲覧'
keys type '5 typed in the reading view'
keys menu 'ソース'
keys enter
keys type '6 typed in the source view'
keys menu '保存'
await saved '6 typed in the source view' "$vault"
if grep -rqF '5 typed in the reading view' "$support/Vaults"; then
    echo 'The reading view took text from the keyboard'
    exit 1
fi
keys menu 'ライブプレビュー'
settled

echo 'Opening the list of notes from the menu, and closing it'
keys menu 'ノートを開く'
await opened
await ui has AXTextField 'ノートを検索'
ui press AXButton '閉じる' last
await closed

echo 'Making a second Vault in the Vault panel, writing there, and returning to the first'
confirm '保管庫'
await ui has AXTextField '新しい保管庫の名前'
ui focus AXTextField '新しい保管庫の名前'
keys type Second
await ui press AXButton '作成'
await test -d "$support/Vaults/Second"
await closed
ui focus AXTextArea 'Markdown 本文'
keys type '2 in the second vault'
keys menu '保存'
await saved '2 in the second vault' "$support/Vaults/Second"
confirm '保管庫'
await ui press AXButton 'ノート'
await closed
ui focus AXTextArea 'Markdown 本文'
keys enter
keys type '3 back in the first vault'
keys menu '保存'
await saved '3 back in the first vault' "$vault"
if grep -rqF '3 back in the first vault' "$support/Vaults/Second"; then
    echo 'The text went to the Vault that was left'
    exit 1
fi
settled

echo 'Connecting to a Server in the sync panel, and approving the first sync'
"$server" --data "$work/server" --bind 127.0.0.1 --port 0 --show-invite > "$work/invite" &
serving=$!
invited() { grep -q '^sanukite://pair' "$1"; }
await invited "$work/invite"
kept() { security find-generic-password -s app.sanukite.server > /dev/null 2>&1; }
if kept; then echo 'The keychain already has credentials of the app'; exit 1; fi
# A vault of this device shows no state of a sync in its header.
unsynced() { ! ui has AXButton '同期済み' > /dev/null 2>&1; }
unsynced
# The invitation goes through the clipboard, as from a message, and leaves it afterwards.
grep '^sanukite://pair' "$work/invite" | tr -d '\n' | pbcopy
keys menu '同期'
await ui has AXTextField '招待リンク'
ui focus AXTextField '招待リンク'
keys paste
pbcopy < /dev/null
await ui press AXButton '接続' last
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
ui press AXButton '閉じる' last
await closed
ui focus AXTextArea 'Markdown 本文'
keys enter
keys type '8 sent after the connection'
keys menu '保存'
await saved '8 sent after the connection' "$vault"
keys menu '同期'
await received '8 sent after the connection'
await ui has AXButton '同期済み'

echo 'Ending the connection in the sync panel, which removes the credentials from the keychain'
confirm '同期済み'
await ui has AXButton '今すぐ同期'
await ui press AXButton '接続を解除'
await ui has AXButton '解除'
confirm '解除'
await ui has AXTextField '招待リンク'
released() { ! kept; }
await released
ui press AXButton '閉じる' last
await closed
await unsynced
settled

# Each stage that follows runs by itself. One that fails shows the window, and the next one
# still runs.
failed=0
attempt() {
    local name="$1" body
    body="$(cat)"
    echo "$name"
    ( eval "$body" ) &
    if wait $!; then return 0; fi
    failed=$((failed + 1))
    echo "FAILED: $name"
    ui dump || true
    local turn
    for turn in 1 2 3 4 5; do
        if closed; then break; fi
        keys escape || true
        ui press AXButton '閉じる' last > /dev/null 2>&1 || true
        sleep 1
    done
    return 0
}
# A new note with the keyboard in its text.
fresh() {
    keys menu '新規ノート'
    await ui has AXStaticText '新規ノート'
    ui focus AXTextArea 'Markdown 本文'
}
bullets() { grep -rqF -- '・香川' "$vault" && ! grep -rqF -- '- 香川' "$vault"; }
# The file panel of the system, with a path typed into its field for a place. The field comes
# on a sheet of its own. The first time, the sheet has the text Go to Folder. Later it opens on
# the path typed before, and that text is empty.
choose() {
    await ui has AXButton 'Cancel'
    local before
    before="$(ui sheets)"
    keys folder
    deeper() { (( $(ui sheets) > before )); }
    await deeper
    keys all
    keys type "$1"
    keys enter
    await ui has AXButton 'Cancel'
    sleep 2
    ui dump
    await ui press AXButton 'Open'
}
# The proposal that turns the bullets of the note into a list of Markdown, with its box ticked.
convert() {
    ui focus AXTextArea 'Markdown 本文'
    keys all
    keys menu 'コマンド'
    await ui press AXButton '中黒を箇条書きに変換'
    await ui press AXButton '全選択'
}

attempt 'Listing the open tasks of a selection with a command of the app' <<'STAGE'
fresh
keys menu 'タスクを挿入'
keys type '9 listed by the command'
keys menu '保存'
await saved '- [ ] 9 listed by the command' "$vault"
keys all
keys menu 'コマンド'
await ui press AXButton '選択範囲の未完了タスク'
await ui has AXStaticText '9 listed by the command'
await ui press AXButton '閉じる' last
await closed
STAGE

attempt 'Converting a selection with a command, approving the proposal, and taking it back' <<'STAGE'
fresh
printf '・香川\n・讃岐\n' | LC_ALL=en_US.UTF-8 pbcopy
keys paste
pbcopy < /dev/null
keys menu '保存'
await saved '・香川' "$vault"
convert
await ui press AXButton '選択した変更を承認'
await ui has AXStaticText '承認済み' within
await saved '- 香川' "$vault"
await ui press AXButton '閉じる' last
await closed
keys menu 'コマンド'
await ui press AXButton '直前の変更を取り消す'
await bullets
await closed
STAGE

attempt 'Taking an approved change back in the history of approvals' <<'STAGE'
convert
await ui press AXButton '選択した変更を承認'
await saved '- 香川' "$vault"
await ui press AXButton '閉じる' last
await closed
keys menu '変更の提案'
await ui press AXRadioButton '承認履歴'
await ui press AXButton '全選択'
await ui press AXButton '選択した変更を取り消す'
await ui has AXStaticText '取り消し済み' within
await bullets
await ui press AXButton '閉じる' last
await closed
STAGE

attempt 'Rejecting a proposal' <<'STAGE'
convert
await ui press AXButton '却下'
await ui has AXStaticText '選択した1件の提案を却下しますか？'
confirm '却下'
await ui has AXStaticText '却下済み' within
await ui press AXButton '閉じる' last
await closed
bullets
STAGE

attempt 'Seeing the earlier versions of the note, renaming it and deleting it' <<'STAGE'
keys menu 'コマンド'
await ui press AXButton '下書きと履歴'
await ui press AXButton 'まで' within
await ui has AXButton 'この版に戻す'
await ui press AXButton '閉じる' last
await closed
old="$(grep -rlF -- '・香川' "$vault" | head -n 1)"
test -f "$old"
keys menu 'コマンド'
await ui press AXButton '名前を変更…'
await ui has AXTextField '名前'
ui focus AXTextField '名前'
keys all
keys type 'Renamed in the panel'
await ui press AXButton '名前を変更'
await test -f "$vault/Renamed in the panel.md"
test ! -e "$old"
await closed
keys menu 'コマンド'
await ui press AXButton '削除…'
await ui has AXButton '削除'
confirm '削除'
await test ! -e "$vault/Renamed in the panel.md"
await closed
STAGE

attempt 'Inserting a link from the menu, completing it with Tab, opening a note and going back' <<'STAGE'
fresh
keys menu 'リンクを挿入'
keys type 'from the comm'
await ui has AXButton 'from the command line'
keys tab
keys menu '保存'
await saved '[[from the command line]]' "$vault"
keys menu 'ノートを開く'
await opened
ui focus AXTextField 'ノートを検索'
keys type 'written by the command'
await ui press AXButton 'from the command line, written by the command line'
await closed
await ui has AXTextArea 'written by the command line' within
# Going back shows the note with the link, and the list of notes over it again.
keys menu '戻る'
await opened
await ui has AXButton 'from the command line, written by the command line'
await ui press AXButton '閉じる' last
await closed
await ui has AXTextArea '[[from the command line]]' within
STAGE

attempt 'Pasting a copied page as Markdown, and its words alone with the command for that' <<'STAGE'
page="$(printf '<h2>15 copied</h2><p>a <b>strong</b> word</p>' | xxd -p | tr -d '\n')"
osascript -e "set the clipboard to {«class HTML»:«data HTML$page», string:\"16 plain words\"}"
fresh
keys paste
keys menu '保存'
await saved 'a **strong** word' "$vault"
keys enter
keys menu 'コマンド'
await ui press AXButton '書式なしで貼り付け'
await closed
keys menu '保存'
await saved '16 plain words' "$vault"
pbcopy < /dev/null
STAGE

attempt 'Opening the first result of a search with Return, and closing the list with Escape' <<'STAGE'
fresh
keys menu 'ノートを開く'
await opened
await ui has AXTextField 'ノートを検索'
keys all
keys type 'written by the command'
await ui has AXButton 'from the command line, written by the command line'
keys enter
await closed
await ui has AXTextArea 'written by the command line' within
keys menu 'ノートを開く'
await opened
keys all
keys type 'written'
keys escape
await closed
STAGE

attempt 'Opening an HTML app of the Vault, changing its source, and seeing the change' <<'STAGE'
mkdir "$vault/Board"
printf '<!doctype html>\n<title>Board</title>\n<h1>11 drawn by the page</h1>\n' > "$vault/Board/index.html"
confirm '保管庫'
await ui press AXButton 'HTML アプリとソース'
await ui press AXButton 'Board/index.html'
await ui has AXStaticText '静的ページ'
await ui has AXStaticText '11 drawn by the page'
ui press AXButton 'ソース'
await ui has AXTextArea 'ソース'
ui focus AXTextArea 'ソース'
keys end
keys type '<p>12 typed in the source</p>'
await ui press AXButton '保存'
await saved '<p>12 typed in the source</p>' "$vault/Board"
ui press AXButton '表示'
await ui has AXStaticText '12 typed in the source'
ui dump
await ui press AXButton '閉じる' last
await closed
STAGE

attempt 'Running an HTML app, giving it a note, approving its edit, and taking the permission back' <<'STAGE'
mkdir "$vault/Runner"
printf 'before the app\n' > "$vault/Runner note.md"
cat > "$vault/Runner/index.html" <<'HTML'
<!doctype html>
<title>Runner</title>
<h1 id="out">18 without scripts</h1>
<script>
const out = document.getElementById('out');
(async () => {
  out.textContent = '18 with scripts';
  sanukite.onEvent(event => { out.textContent = '18 ' + event.event; });
  const note = await sanukite.pickNote();
  const read = await sanukite.readNote(note.id);
  await sanukite.proposeEdit(note.id, read.version, read.text + '18 written by the app\n');
})();
</script>
HTML
ui press AXButton '保管庫'
await ui press AXButton 'HTML アプリとソース'
await ui press AXButton 'Runner/index.html'
await ui has AXStaticText 'スクリプト停止中'
await ui has AXStaticText '18 without scripts'
ui press AXButton 'この版を実行…'
await ui has AXStaticText 'この保管庫で JavaScript を実行しますか？'
ui dump
await ui press AXButton 'この版を実行'
await ui press AXButton 'Runner note.md'
await ui press AXButton '全選択'
ui dump
if saved '18 written by the app' "$vault/Runner note.md"; then
    echo 'The edit was saved before the approval'
    exit 1
fi
await ui press AXButton '選択した変更を承認'
await saved '18 written by the app' "$vault/Runner note.md"
await ui press AXButton '閉じる' last
await ui has AXStaticText '18 saved'
await ui has AXStaticText '実行中'
ui press AXButton '停止'
await ui has AXStaticText '18 without scripts'
await ui press AXButton '実行許可を取り消す'
await ui has AXButton 'この版を実行…'
await ui press AXButton '閉じる' last
await closed
STAGE

attempt 'Opening the panel that asks an AI tool on a Mac without such a tool' <<'STAGE'
ui press AXButton 'AI パネル'
await ui has AXButton 'AI 設定'
ui dump
if ui has AXTextField 'メッセージ' > /dev/null 2>&1; then
    echo 'The panel asks for a message although no tool is installed'
    exit 1
fi
ui press AXButton '閉じる' last
asked() { ui has AXButton 'AI 設定' > /dev/null 2>&1; }
left() { ! asked; }
await left
STAGE

attempt 'Attaching a file chosen in the file panel of the system' <<'STAGE'
printf '%s' 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' |
    base64 --decode > "$work/attached.png"
fresh
keys menu 'コマンド'
await ui press AXButton 'ファイルを添付…'
choose "$work/attached.png"
await closed
keys menu '保存'
await saved '![[添付/attached.png]]' "$vault"
cmp "$work/attached.png" "$vault/添付/attached.png"
STAGE

attempt 'Allowing an extension from a chosen folder, running it, and taking the permission back' <<'STAGE'
fresh
keys menu 'タスクを挿入'
keys type '14 listed by the extension'
keys menu '保存'
await saved '- [ ] 14 listed by the extension' "$vault"
keys all
keys menu 'コマンド'
await ui press AXButton 'プラグイン'
await ui press AXButton 'プラグインフォルダーを選択'
choose "$PWD/plugins/task-list"
await ui press AXButton 'この版を許可'
ui dump
await ui press AXButton '選択範囲の未完了タスク'
await ui has AXStaticText '14 listed by the extension'
ui dump
await ui press AXButton '閉じる' last
await closed
keys menu 'コマンド'
await ui press AXButton 'プラグイン'
await ui press AXButton '実行許可を取り消す'
allowed() { ui has AXButton '選択範囲の未完了タスク' > /dev/null 2>&1; }
revoked() { ! allowed; }
await revoked
await ui press AXButton '閉じる' last
await closed
STAGE

attempt 'Opening a chosen folder as a Vault, writing there, and exporting it to another folder' <<'STAGE'
mkdir "$work/folder" "$work/exported"
confirm '保管庫'
await ui press AXButton 'フォルダーを開く…'
choose "$work/folder"
# A folder that no note of the app was opened in before opens on the list of its notes.
await ui has AXTextField 'ノートを検索'
await ui press AXButton '閉じる' last
await closed
ui focus AXTextArea 'Markdown 本文'
keys type '13 in the chosen folder'
keys menu '保存'
await saved '13 in the chosen folder' "$work/folder"
confirm '保管庫'
await ui press AXButton '保管庫を書き出す…'
choose "$work/exported"
await saved '13 in the chosen folder' "$work/exported"
await ui has AXStaticText 'フォルダーを書き出しました。'
# The line of the message and the panel each have a button that closes, so the panel is left
# by the Vault that it opens.
await ui press AXButton 'ノート'
await closed
STAGE
attempt 'Making the window as small as it goes, where the sidebar lies over the text and nothing is cut' <<'STAGE'
shape() {
    osascript - "$pid" "$1" "$2" <<'OSA' > /dev/null
on run argv
    tell application "System Events" to tell (first process whose unix id is ((item 1 of argv) as integer))
        set size of window 1 to {(item 2 of argv) as integer, (item 3 of argv) as integer}
    end tell
end run
OSA
}
fresh
shape 400 300
sleep 2
await ui inside AXButton 'サイドバー'
await ui inside AXButton 'コマンドを開く'
await ui inside AXButton '戻る'
await ui inside AXButton '設定'
shape 980 640
sleep 2
await ui inside AXMenuButton 'ファイル操作'
await ui inside AXButton '分割表示'
await ui inside AXButton 'コマンドを開く'
await ui inside AXButton '設定'
STAGE
attempt 'Switching tabs and restoring the split preview after focus mode' <<'STAGE'
fresh
keys type '16 first tab'
keys menu '保存'
await saved '16 first tab' "$vault"
fresh
keys type '17 second tab'
keys menu '保存'
await saved '17 second tab' "$vault"
keys menu '前のタブ'
await ui has AXTextArea '16 first tab' within
keys menu '次のタブ'
await ui has AXTextArea '17 second tab' within
keys menu '分割表示'
await ui has AXTextArea 'プレビュー'
keys menu '集中モード'
previewHidden() { ! ui has AXTextArea 'プレビュー' > /dev/null 2>&1; }
await previewHidden
keys menu '集中モード'
await ui has AXTextArea 'プレビュー'
keys menu '分割表示'
await previewHidden
STAGE
if (( failed > 0 )); then echo "$failed stages failed"; exit 1; fi
settled
kill -0 "$pid" 2>/dev/null || { echo 'The app ended'; exit 1; }
if ls "$reports" 2>/dev/null | grep -qi '^Sanukite'; then echo 'The app left a crash report'; exit 1; fi
passed=1
echo SANUKITE_MAC_LAUNCH_OK
