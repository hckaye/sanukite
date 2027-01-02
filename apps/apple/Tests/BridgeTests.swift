import AuthenticationServices
import CoreText
import ImageIO
import PDFKit
import SwiftUI
import XCTest
import UIKit
@testable import Sanukite

final class BridgeTests: XCTestCase {
    #if SANUKITE_SYNC_TEST && targetEnvironment(simulator)
    @MainActor
    func testServerSyncRequiresApprovalAfterReopen() async throws {
        let staged = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("generated/test-invite")
        let invite = try String(contentsOf: staged, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        let desk = Desk()
        desk.panel = .sync
        desk.scanner = true
        desk.pairingPin = "1234"
        await desk.readInvitation(invite, session: desk.panelSession)
        XCTAssertTrue(desk.invite == invite)
        XCTAssertTrue(desk.pairingPin.isEmpty)
        XCTAssertFalse(desk.scanner)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let core = Core(root: root, external: false)
        defer {
            try? Secret.put(root.path, nil)
            try? FileManager.default.removeItem(at: root)
        }
        let target = try await core.get([String: String].self, "inspectInvite", ["invite": invite])
        let pair = try await core.get(Connected.self, "pair", [
            "invite": invite, "device": "iOS Simulator", "review": true
        ])
        XCTAssertEqual(try XCTUnwrap(target["origin"]), pair.origin)
        try Secret.put(root.path, pair.credentials)
        let reopened = Core(root: root, external: false)
        XCTAssertThrowsError(try reopened.checkFolderSync())
        let unapproved = try reopened.decoded(SyncStatus.self, "status", [:])
        XCTAssertTrue(unapproved.linked)
        XCTAssertFalse(unapproved.allowsBackgroundSync)
        let credential = ["credentials": try XCTUnwrap(Secret.get(root.path))]
        let held = try await reopened.get(SyncResult.self, "sync", credential)
        XCTAssertTrue(held.review)
        XCTAssertEqual(held.received, 0)
        let file = root.appendingPathComponent("旅.md")
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
        let preview = try await reopened.get(SyncPreview.self, "syncPreview", credential)
        XCTAssertEqual(preview.action, .open)
        XCTAssertEqual(preview.remoteCount, 1)
        try await reopened.run("approveSync", ["token": preview.token])
        XCTAssertTrue(try reopened.decoded(SyncStatus.self, "status", [:]).allowsBackgroundSync)
        let received = try await reopened.get(SyncResult.self, "sync", credential)
        XCTAssertEqual(received.received, 1)
        XCTAssertEqual(try Data(contentsOf: file), Data("讃岐 🌸\r\n".utf8))
        let original = try await reopened.get(Note.self, "read", ["path": "旅.md"])
        try await reopened.run("save", ["path": "旅.md", "text": "iOS で更新 🌸\r\n", "version": original.version])
        try await reopened.run("save", ["path": "返信.md", "text": "iOS で追記 🌸\n", "version": ""])
        let sent = try await reopened.get(SyncResult.self, "sync", credential)
        XCTAssertEqual(sent.pending, 0)
        XCTAssertEqual(sent.conflicts, 0)
    }
    #endif

    @MainActor
    func testBackgroundSyncOnlyUsesApprovedLocalVaultsWithoutUnresolvedChanges() throws {
        let info = Bundle.main.infoDictionary
        XCTAssertTrue((info?["BGTaskSchedulerPermittedIdentifiers"] as? [String])?.contains(BackgroundSync.identifier) == true)
        XCTAssertTrue((info?["UIBackgroundModes"] as? [String])?.contains("fetch") == true)
        let url = Core.local.appendingPathComponent("個人")
        XCTAssertEqual(BackgroundSync.localName(Core(root: url, external: false)), "個人")
        XCTAssertNil(BackgroundSync.localName(Core(root: url, external: false, selected: true)))
        XCTAssertNil(BackgroundSync.localName(Core(root: url, external: true)))
        XCTAssertNil(BackgroundSync.localName(.scratch))
        XCTAssertNil(BackgroundSync.localName(Core(root: Core.base, external: false)))
        var state: [String: Any] = ["linked": true, "review": false, "pending": 1,
                                    "pendingDeletes": 0, "conflicts": 0, "drafts": 0]
        func permitted() throws -> Bool {
            let data = try JSONSerialization.data(withJSONObject: state)
            return try JSONDecoder().decode(SyncStatus.self, from: data).allowsBackgroundSync
        }
        XCTAssertTrue(try permitted())
        for key in ["pendingDeletes", "conflicts", "drafts"] {
            state[key] = 1
            XCTAssertFalse(try permitted())
            state[key] = 0
        }
        state["review"] = true
        XCTAssertFalse(try permitted())
        state["review"] = false
        state["linked"] = false
        XCTAssertFalse(try permitted())
    }

    @MainActor
    func testCameraFailureAndCancelledScanKeepThePastedInvitation() async {
        let desk = Desk()
        desk.panel = .sync
        desk.invite = "pasted"
        let session = desk.panelSession
        desk.scanner = true
        await desk.readInvitation("https://example.invalid/", session: session)
        XCTAssertEqual(desk.invite, "pasted")
        XCTAssertEqual(desk.problem, tr("Invalid invitation link."))
        XCTAssertFalse(desk.scanner)
        desk.scanner = true
        await desk.readInvitation(nil, session: session)
        XCTAssertEqual(desk.invite, "pasted")
        XCTAssertEqual(desk.problem, tr("Camera unavailable. Enter the invitation link instead."))
        desk.scanner = true
        desk.panel = nil
        XCTAssertFalse(desk.scanner)
        desk.panel = .sync
        desk.scanner = true
        desk.problem = ""
        await desk.readInvitation(nil, session: session)
        XCTAssertTrue(desk.scanner)
        XCTAssertTrue(desk.problem.isEmpty)
    }

    @MainActor
    func testPaletteSearchAndLineEditsKeepTheSelection() throws {
        // Words are found in any order, but never single letters of them.
        XCTAssertEqual(CommandFilter(" ＶＡＵＬＴ\u{3000}sea ").rank("保管庫を検索", "Search Vault"), 3)
        XCTAssertNil(CommandFilter(" ＳＶ ").rank("保管庫を検索", "Search Vault"))
        XCTAssertEqual(CommandFilter("タグ").rank("タグ", "Tags"), 0)
        XCTAssertNil(CommandFilter("link").rank("Bookmarks"))

        func edit(_ action: String, _ source: String, _ selection: NSRange) throws -> NoteEdit? {
            let desk = Desk(), editor = InsertRecorder()
            desk.ready = true
            desk.source = source
            desk.selection = selection
            desk.editor = editor
            XCTAssertEqual(desk.format(action), !editor.edits.isEmpty)
            return editor.edits.first
        }
        func applied(_ edit: NoteEdit, to source: String) -> String {
            (source as NSString).replacingCharacters(in: edit.range, with: edit.replacement)
        }
        let source = "前\r\n一👩🏽‍💻\r\n二e\u{301}\r\n後"
        let selected = (source as NSString).range(of: "一👩🏽‍💻\r\n二e\u{301}")
        let indent = try XCTUnwrap(edit("indent", source, selected))
        let result = applied(indent, to: source)
        XCTAssertEqual(result, "前\r\n    一👩🏽‍💻\r\n    二e\u{301}\r\n後")
        XCTAssertEqual((result as NSString).substring(with: indent.selection), "一👩🏽‍💻\r\n    二e\u{301}")
        let reverse = try XCTUnwrap(edit("outdent", result, indent.selection))
        XCTAssertEqual(reverse.selection, selected)
        let restored = applied(reverse, to: result)
        XCTAssertTrue(restored.utf8.elementsEqual(source.utf8))
        XCTAssertNil(try edit("outdent", source, selected))
        let task = try XCTUnwrap(edit("tasks", source, selected))
        XCTAssertEqual(applied(task, to: source), "前\r\n- [ ] 一👩🏽‍💻\r\n- [ ] 二e\u{301}\r\n後")
        // Only what differs is replaced, and the same format again takes the marks away.
        XCTAssertEqual(task.range.location, selected.location)

        let words = "海と空", sea = NSRange(location: 0, length: 1)
        let bold = try XCTUnwrap(edit("bold", words, sea))
        XCTAssertEqual(applied(bold, to: words), "**海**と空")
        XCTAssertEqual(bold.selection, NSRange(location: 2, length: 1))
        let plain = try XCTUnwrap(edit("bold", "**海**と空", bold.selection))
        XCTAssertEqual(applied(plain, to: "**海**と空"), words)
        let heading = try XCTUnwrap(edit("heading1", "一\n## 海", NSRange(location: 6, length: 0)))
        XCTAssertEqual(heading.range, NSRange(location: 3, length: 1))
        XCTAssertEqual(heading.replacement, "")
        // Whole lines that are selected do not take the line below them along.
        let list = try XCTUnwrap(edit("bullets", "海\n空", NSRange(location: 0, length: 2)))
        XCTAssertEqual(applied(list, to: "海\n空"), "- 海\n空")
        XCTAssertEqual(Set(NoteStyle.groups.joined()), Set(NoteStyle.allCases))
    }

    /// The other clients have the same names in the same order, less what their system does not have.
    @MainActor
    func testTheListOfCommandsHasTheNamesAndTheOrderOfEveryClient() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), preferences = EditorPreferences(defaults: defaults)
        desk.core = Core(root: root, external: false)
        var chosen: [FileChoice] = []
        func list() -> [CommandItem] {
            PaletteCommands(desk: desk, preferences: preferences, choose: { chosen.append($0) }, openSettings: {}).items
                .filter { $0.id != "Take a Photo…" }
        }
        // A note without a file has no name, no place and no link yet.
        desk.ready = true
        let grey = Set(list().filter { !$0.enabled }.map(\.id))
        XCTAssertTrue(grey.isSuperset(of: ["Rename…", "Move to…", "Duplicate", "Copy Link", "Copy Path", "Share File…",
                                           "Unlinked Mentions", "Open Tasks in Selection", "Back", "Expand All"]))
        XCTAssertFalse(list().contains { $0.id == "Add Bookmark" })

        for name in ["a.md", "b.md"] {
            try await desk.core.run("save", ["path": name, "text": name, "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        let commands = list()
        XCTAssertEqual(commands.map(\.id), [
            "New Note", "New Tab", "New Folder", "Open Note", "Search Notes", "Open Today’s Note", "Bookmarks", "Add Bookmark",
            "Insert Template…", "Properties", "Tags", "Graph", "Unlinked Mentions",
            "Find in Note", "Replace", "Next Match", "Previous Match",
            "Bold", "Italic", "Strikethrough", "Inline Code", "Plain Text", "Heading 1", "Heading 2", "Heading 3",
            "Numbered List", "Bulleted List", "Insert Task", "Quote", "Code Block", "Table",
            "Insert Row Above", "Insert Row Below", "Delete Row", "Insert Column Before", "Insert Column After", "Delete Column",
            "Align Left", "Align Center", "Align Right", "Horizontal Line", "Web Link",
            "Insert Link", "Attach File…", "Add Photo…", "Paste as plain text", "Toggle Task", "Move Line Up", "Move Line Down",
            "Save", "Rename…", "Move to…", "Duplicate", "Copy Link", "Copy Path", "Share Text…", "Share File…",
            "Export as PDF…", "Delete…",
            "Next Tab", "Previous Tab", "Move Tab Left", "Move Tab Right", "Pin Tab", "Close Other Tabs", "All Open Tabs",
            "Close Tab", "Reopen Closed Tab",
            "Back", "Forward", "Live Preview", "Source", "Split View", "Reading View", "Toggle Reading View", "Focus Mode",
            "Sidebar", "Outline and Links", "Collapse All", "Expand All", "Larger Text", "Smaller Text", "Default Text Size",
            "Switch Vault…", "Open Folder…", "New Vault…", "Export Vault…", "HTML Apps and Source", "Sync and Conflicts",
            "Drafts and History", "Restore Deleted Notes", "Suggested Changes", "Approval History", "Open Tasks in Selection",
            "Convert Bullets to a Markdown List",
            "AI Panel", "AI Settings", "Settings", "Keyboard Shortcuts", "Manual", "About Sanukite",
        ])
        for command in commands { XCTAssertNotNil(AppLanguage.japanese[command.id], command.id) }
        // Commands of a table stand behind the others, also where more of their name was typed.
        XCTAssertEqual(commands.filter(\.ofTable).map(\.id), TableStep.allCases.map(\.name))
        let found = CommandFilter("delete").commands(commands).map(\.id)
        XCTAssertEqual(found, ["Delete…", "Restore Deleted Notes", "Delete Row", "Delete Column"])
        XCTAssertEqual(CommandFilter("insert").commands(commands).map(\.id),
                       ["Insert Template…", "Insert Task", "Insert Link", "Quote", "Code Block", "Table", "Horizontal Line",
                        "Insert Row Above", "Insert Row Below", "Insert Column Before", "Insert Column After"])
        // The note comes before its lines, in either language.
        XCTAssertEqual(CommandFilter("move").commands(commands).map(\.id),
                       ["Move to…", "Move Tab Left", "Move Tab Right", "Move Line Up", "Move Line Down"])
        let named = commands.map { item in
            CommandItem(id: item.id, title: AppLanguage.japanese[item.id] ?? item.id, part: item.part, enabled: item.enabled,
                        ofTable: item.ofTable, ofLine: item.ofLine) {}
        }
        for words in ["移動", "動", "move"] {
            XCTAssertEqual(CommandFilter(words).commands(named).map(\.id),
                           ["Move to…", "Move Tab Left", "Move Tab Right", "Move Line Up", "Move Line Down"], words)
        }
        // Who wants to put something in finds it by that word too, and its name stays.
        for (words, name) in [("insert table", "Table"), ("insert quote", "Quote"), ("code insert", "Code Block"), ("insert line", "Horizontal Line")] {
            XCTAssertEqual(CommandFilter(words).commands(commands).first?.id, name, words)
        }
        for style in NoteStyle.allCases { if let name = style.otherName { XCTAssertNotNil(AppLanguage.japanese[name], name) } }
        func run(_ name: String) throws { try XCTUnwrap(list().first { $0.id == name && $0.enabled }, name).perform() }
        try run("Open Folder…")
        try run("Export Vault…")
        XCTAssertEqual(chosen, [.vault(osSync: true), .export])
        try run("Move Tab Left")
        XCTAssertEqual(desk.tabs, ["b.md", "a.md"])
        desk.mode = .source
        try run("Toggle Reading View")
        XCTAssertEqual(desk.mode, .read)
        try run("Toggle Reading View")
        XCTAssertEqual(desk.mode, .source)
        // A name is asked for once the sheet with the list has gone.
        desk.panel = .commands
        try run("Rename…")
        XCTAssertNil(desk.panel)
        XCTAssertNil(desk.fileAction)
        desk.panelClosed()
        XCTAssertEqual(desk.fileAction?.entry?.path, "b.md")
        // An iPhone has neither a second column nor a sidebar.
        desk.wide = false
        XCTAssertTrue(Set(list().map(\.id)).isDisjoint(with: ["Split View", "Focus Mode", "Sidebar"]))
    }

    @MainActor
    func testACopyIsMadeBesideTheNoteAtOnce() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), copy = tr("{0} copy", "朝")
        desk.core = Core(root: root, external: false)
        desk.ready = true
        try await desk.core.run("save", ["path": "旅/朝.md", "text": "本文", "version": ""])
        for name in ["旅/\(copy).md", "旅/\(copy) 1.md"] {
            desk.duplicate(VaultEntry(path: "旅/朝.md", kind: .note))
            try await waitForDesk(desk, inventory: true)
            XCTAssertEqual(desk.problem, "")
            XCTAssertEqual(desk.note.path, name)
            XCTAssertEqual(desk.note.text, "本文")
        }
    }

    @MainActor
    func testEnterGoesOnWithListsAndKeepsItsMeaningElsewhere() {
        func enter(_ text: String) -> String? {
            let desk = Desk(), editor = InsertRecorder()
            desk.ready = true
            desk.editor = editor
            let caret = NSRange(location: text.utf16.count, length: 0)
            guard desk.format("enter", at: caret, in: text as NSString), let edit = editor.edits.first else { return nil }
            let result = (text as NSString).replacingCharacters(in: edit.range, with: edit.replacement)
            XCTAssertEqual(edit.selection, NSRange(location: result.utf16.count, length: 0))
            return result
        }
        XCTAssertEqual(enter("本文\n- 海"), "本文\n- 海\n- ")
        XCTAssertEqual(enter("  9. 海"), "  9. 海\n  10. ")
        XCTAssertEqual(enter("- [x] 海"), "- [x] 海\n- [ ] ")
        XCTAssertEqual(enter("> 海"), "> 海\n> ")
        XCTAssertEqual(enter("- 海\n- "), "- 海\n\n")
        XCTAssertEqual(enter("前\n\n- 海\n  - 波\n  - "), "前\n\n- 海\n  - 波\n- ")
        XCTAssertNil(enter("本文"))
        XCTAssertNil(enter("2026年の海"))
        XCTAssertFalse(NoteLines(before: "本文 - ", selected: "", after: "").mayContinue)
        XCTAssertFalse(NoteLines(before: "- 海\n", selected: "", after: "").mayContinue)
        // Enter writes over what is selected, but not over a cell.
        func takes(_ text: String, _ selected: String) -> Bool {
            let place = (text as NSString).range(of: selected), desk = Desk()
            guard let found = NoteLines.at(place, in: text as NSString) else { return false }
            return desk.takesEnter(found.lines, at: place, in: text as NSString)
        }
        XCTAssertFalse(takes("- 海", "海"))
        XCTAssertTrue(takes("| a |\n  | 海 |", "海"))
        XCTAssertTrue(takes("| 海 |", "| 海"))
        XCTAssertTrue(takes("> | a |\n> | 海 |", "海"))
        XCTAssertFalse(takes("| 海 |\n| 波 |", "海 |\n| 波"))
    }

    @MainActor
    func testARowIsOneInAQuoteAndWithoutABarAtItsStart() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let bare = "前\n\n名 | 数\n--|--\n海 | 1\n\n後 | 先" as NSString, quoted = "> | 名 | 数 |\n> |--|--|\n> | 海 | 1 |"
        let tables = try await parsed(bare as String).tables
        XCTAssertEqual(tables.count, 1)
        func row(_ word: String, _ tables: [NoteTable]) -> Bool { Markdown.isRow(bare.range(of: word).location, in: bare, of: tables) }
        for word in ["名", "数", "--|--", "海"] {
            XCTAssertTrue(row(word, tables), word)
            XCTAssertFalse(row(word, []), word)
        }
        for word in ["前", "後"] { XCTAssertFalse(row(word, tables), word) }
        XCTAssertTrue(Markdown.isRow((quoted as NSString).range(of: "海").location, in: quoted as NSString))
        XCTAssertFalse(Markdown.isRow(2, in: "> 引用"))
        // A link that is completed there keeps its bar from the edge of the cell.
        let link = Markdown.completion("[[旅/海]]", in: "名 | [[う|あの海]]", caret: 7, tables: tables)
        XCTAssertEqual(link?.link, "[[旅/海\\|あの海]]")

        // Without lists that go on, Enter still goes from a selected cell to the one below.
        defaults.set(false, forKey: "continueLists")
        let desk = Desk(defaults: defaults), editor = InsertRecorder()
        desk.ready = true
        desk.editor = editor
        XCTAssertTrue(desk.format("enter", at: (quoted as NSString).range(of: "名"), in: quoted as NSString))
        XCTAssertEqual(editor.edits.first?.replacement, "")
        XCTAssertEqual(editor.edits.first?.selection, (quoted as NSString).range(of: "海"))
        XCTAssertFalse(desk.format("enter", at: NSRange(location: 4, length: 0), in: "- 海" as NSString))
    }

    @MainActor
    func testTabGoesFromCellToCellOfATable() throws {
        let desk = Desk(), editor = InsertRecorder()
        desk.ready = true
        desk.editor = editor
        let text = "前🌙\n\n| 名 | 数 |\n|--|--|\n| 海 | 1 |\n\n後" as NSString
        func tab(_ word: String, _ action: String = "indent") throws -> NoteEdit {
            editor.edits = []
            let place = text.range(of: word)
            XCTAssertTrue(desk.format(action, at: NSRange(location: place.location, length: 0), in: text))
            return try XCTUnwrap(editor.edits.first)
        }
        let next = try tab("海")
        XCTAssertEqual(next.range.length, 0)
        XCTAssertEqual(next.replacement, "")
        XCTAssertEqual(next.selection, text.range(of: "1"))
        XCTAssertEqual(try tab("海", "outdent").selection, text.range(of: "数"))
        // Tab selects a cell, and Enter goes on from there in the same way.
        editor.edits = []
        XCTAssertTrue(desk.format("enter", at: text.range(of: "名"), in: text))
        XCTAssertEqual(editor.edits.first?.replacement, "")
        XCTAssertEqual(editor.edits.first?.selection, text.range(of: "海"))
        let row = try tab("1")
        XCTAssertEqual(text.replacingCharacters(in: row.range, with: row.replacement),
                       "前🌙\n\n| 名 | 数 |\n|--|--|\n| 海 | 1 |\n|  |  |\n\n後")
    }

    @MainActor
    func testRowsAndColumnsOfATableChangeInOneStep() throws {
        let desk = Desk(), editor = InsertRecorder()
        desk.ready = true
        desk.editor = editor
        func change(_ step: TableStep, at word: String, in text: NSString) -> String? {
            editor.edits = []
            guard desk.format(step.rawValue, at: NSRange(location: text.range(of: word).location, length: 0), in: text) else { return nil }
            XCTAssertEqual(editor.edits.count, 1)
            return editor.edits.first.map { text.replacingCharacters(in: $0.range, with: $0.replacement) }
        }
        // All of a long table comes along, whichever row has the caret.
        let rows = (0..<3000).map { "| 行\($0) | \($0) |" }.joined(separator: "\n")
        let long = "前🌙\n\n| 名 | 数 |\n| --- | --- |\n\(rows)\n\n後" as NSString
        XCTAssertEqual(change(.alignRight, at: " 2999 |", in: long), long.replacingOccurrences(of: "| --- | --- |", with: "| --- | --: |"))
        XCTAssertEqual(change(.rowDelete, at: "行2999", in: long), long.replacingOccurrences(of: "\n| 行2999 | 2999 |", with: ""))
        let small = "| 名 |\n| --- |\n| 海 |" as NSString
        XCTAssertNil(change(.columnDelete, at: "海", in: small))
        XCTAssertNil(change(.rowBelow, at: "本", in: "本文"))

        XCTAssertEqual(TableStep.groups.flatMap { $0 }, TableStep.allCases)
        for step in TableStep.allCases { XCTAssertNotNil(AppLanguage.japanese[step.name], step.name) }
    }

    @MainActor
    func testTheCaretTellsWhichTableAndWhichTaskACommandIsAbout() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let source = "前🌙\n\n| 名 | 数 |\n|--|--|\n| 海 | 1 |\n\n- [ ] [[旅]]へ\n- [x] 後" as NSString
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "a.md", "text": source as String, "version": ""])
        desk.ready = true
        desk.go("a.md")
        try await waitForDesk(desk)
        let view = UITextView(usingTextLayoutManager: true), editor = Editor.Coordinator(desk, preview: false)
        view.text = source as String
        editor.view = view
        editor.document = desk.document
        editor.buffer.observe(view.textStorage)
        desk.editor = editor
        func settle() async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !desk.annotationsReady && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(desk.annotationsReady)
        }
        try await settle()
        for (word, inside) in [("前", false), ("名", true), ("海 | 1", true), ("数 |\n|--|--|\n| 海 | 1 |\n\n-", false), ("後", false)] {
            desk.selection = source.range(of: word)
            XCTAssertEqual(desk.inTable, inside, word)
            XCTAssertEqual(desk.offers(.rowBelow), inside, word)
        }
        // The heading and the dashes below it stay.
        for (word, goes) in [("名", false), ("--|--|", false), ("海 | 1", true), ("後", false)] {
            desk.selection = source.range(of: word)
            XCTAssertEqual(desk.offers(.rowDelete), goes, word)
        }
        desk.selection = source.range(of: "名")
        XCTAssertTrue(desk.offers(.columnDelete))
        // The key for a task alone leaves the link on its line where it is.
        desk.selection = NSRange(location: source.range(of: "旅").location, length: 0)
        view.selectedRange = desk.selection
        desk.tickTask()
        XCTAssertEqual(desk.note.path, "a.md")
        XCTAssertEqual(desk.source, source.replacingOccurrences(of: "- [ ]", with: "- [x]"))
        try await settle()
        desk.tickTask()
        XCTAssertEqual(desk.source, source as String)
        try await settle()
        desk.selection = NSRange(location: 0, length: 0)
        view.selectedRange = desk.selection
        desk.tickTask()
        XCTAssertEqual(desk.source, source as String)
    }

    @MainActor
    func testLinesChangePlacesWithTheirNeighbours() {
        let desk = Desk(), editor = InsertRecorder()
        desk.ready = true
        desk.editor = editor
        func move(_ action: String, _ selection: String, in text: NSString) -> String? {
            editor.edits = []
            guard desk.format(action, at: text.range(of: selection), in: text), let edit = editor.edits.first else { return nil }
            let result = text.replacingCharacters(in: edit.range, with: edit.replacement) as NSString
            XCTAssertEqual(result.substring(with: edit.selection), selection)
            return result as String
        }
        XCTAssertEqual(move("lineDown", "海", in: "空\n海🌙\n山\n川"), "空\n山\n海🌙\n川")
        XCTAssertEqual(move("lineUp", "海\n山", in: "空\n\n海\n山\n"), "空\n海\n山\n\n")
        XCTAssertEqual(move("lineUp", "二", in: "1. 一\n2. 二"), "1. 二\n2. 一")
        XCTAssertNil(move("lineUp", "空", in: "空\n海"))
        // Behind the line break at the end there is no line to change places with.
        XCTAssertNil(move("lineDown", "海", in: "空\n海\n"))
    }

    @MainActor
    func testTabCountsTheItemsBelowOn() {
        let desk = Desk(), editor = InsertRecorder(), text = "1. 一\n2. 二\n3. 三\n4. 四\n\n後" as NSString
        desk.ready = true
        desk.editor = editor
        XCTAssertTrue(desk.format("indent", at: NSRange(location: text.range(of: "二").location, length: 0), in: text))
        let edit = editor.edits.first
        XCTAssertEqual(edit.map { text.replacingCharacters(in: $0.range, with: $0.replacement) }, "1. 一\n    1. 二\n2. 三\n3. 四\n\n後")
    }

    @MainActor
    func testPropertiesEditUnsavedTextOnceAndRejectAStaleSnapshot() async throws {
        let text = "---\r\ntags: [a, b]\r\nnested:\r\n  key: true\r\n---\r\n日記🌙"
        let desk = Desk()
        desk.ready = true
        desk.source = text
        desk.selection = (text as NSString).range(of: "🌙")
        desk.panel = .properties
        let editor = InsertRecorder()
        desk.editor = editor
        let original = PropertySnapshot(desk)
        let fields = try await desk.core.get([NoteProperty].self, "properties", ["text": text])
        XCTAssertEqual(fields.first?.kind, "list")
        XCTAssertEqual(fields.first?.value, "a\nb")
        XCTAssertEqual(fields.last?.editable, false)
        try await original.apply(to: desk, name: "tags", kind: "list", value: "a\n仕事", originalName: "tags")
        XCTAssertEqual(editor.edits.count, 1)
        let operation = try XCTUnwrap(editor.edits.first)
        let updated = (text as NSString).replacingCharacters(in: operation.range, with: operation.replacement)
        XCTAssertTrue(updated.contains("仕事"))
        XCTAssertTrue(updated.hasSuffix("nested:\r\n  key: true\r\n---\r\n日記🌙"))
        XCTAssertEqual((updated as NSString).substring(with: operation.selection), "🌙")
        desk.source = updated
        do {
            try await original.apply(to: desk, name: "tags", kind: "list", value: "", originalName: "tags", remove: true)
            XCTFail("An outdated property edit was accepted")
        } catch is Failure {}
        XCTAssertEqual(editor.edits.count, 1)
    }

    @MainActor
    func testTagsGraphAndSearchUseIndexedNotesAndValidateUTF8Matches() async throws {
        let suite = UUID().uuidString
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        let source = "🌸e\u{301} 会議 #仕事/予定 [[出張]]"
        for (path, text) in [("今日.md", source), ("出張.md", "#仕事/出張"), ("日記.md", "記録")] {
            try await desk.core.run("save", ["path": path, "text": text, "version": ""])
        }
        try await desk.core.run("index")
        XCTAssertNoThrow(try desk.core.checkFolderSync())
        let tags = try await desk.core.get([VaultTag].self, "tags")
        XCTAssertEqual(tags.first?.tag, "仕事")
        XCTAssertEqual(tags.first?.count, 2)
        let graph = try await desk.core.get(NoteGraph.self, "graph", ["path": "今日.md", "depth": 1])
        XCTAssertEqual(Set(graph.nodes.map(\.path)), ["今日.md", "出張.md"])
        let center = try XCTUnwrap(graph.nodes.firstIndex(where: { $0.path == "今日.md" }))
        XCTAssertEqual(graph.neighbors(of: center).count, 1)
        var markdown = try await desk.core.get(Markdown.self, "parse", ["text": source, "path": "今日.md"])
        markdown.toUTF16(in: source)
        let marker = (source as NSString).range(of: "#仕事").location
        XCTAssertEqual(markdown.tag(at: marker, in: source as NSString), "仕事/予定")
        desk.ready = true
        desk.source = source
        desk.selection = (source as NSString).range(of: "会議")
        desk.searchVault()
        XCTAssertEqual(desk.query, "会議")
        desk.searchTag("仕事")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.query, "tag:#仕事")
        XCTAssertEqual(desk.hits.count, 2)
        desk.query = "content:会議"
        try await waitForDesk(desk)
        let hit = try XCTUnwrap(desk.hits.first)
        XCTAssertEqual(hit.selection(in: source), desk.selection)
        XCTAssertNil(hit.selection(in: "旧" + source))
    }

    @MainActor
    func testUnlinkedAliasAndHeadingEmbedKeepOriginalOffsets() async throws {
        let suite = UUID().uuidString
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        let source = "🌸\n![[旅#朝]]\n[[旅]]\n![[未作成]]\n# 終了\n[[日記]]"
        let trip = "---\naliases: [小旅行]\n---\n# 朝\n本文📝\n![[日記]]\n# 夜\n夜の記録"
        let diary = "🌸 小旅行 の予定"
        for (path, text) in [("目次.md", source), ("旅.md", trip), ("日記.md", diary)] {
            try await desk.core.run("save", ["path": path, "text": text, "version": ""])
        }
        try await desk.core.run("index")
        desk.ready = true
        desk.go("目次.md")
        try await waitForDesk(desk)
        let deadline = ContinuousClock.now + .seconds(3)
        while !desk.annotationsReady && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertNil(desk.embedRequest)
        desk.switchMode(.read)
        // The index can still be at work, and then the app asks again as well.
        for _ in 0..<300 where desk.reading == nil {
            await desk.loadEmbeds()
            if desk.reading == nil { try await Task.sleep(for: .milliseconds(10)) }
        }
        let reading = try XCTUnwrap(desk.reading)
        XCTAssertEqual(reading.blocks.count, 1)
        XCTAssertTrue(reading.text.contains("本文📝\n![[日記]]"))
        XCTAssertFalse(reading.text.contains("夜の記録"))
        XCTAssertTrue(reading.text.contains("![[未作成]]"))
        // The link inside the other note is one here too, and its note is not opened up.
        XCTAssertEqual(reading.markdown.links.map(\.target), ["旅#朝", "日記", "旅", "未作成", "日記"])
        XCTAssertEqual(reading.markdown.headings.map(\.title), desk.structure.headings.map(\.title))
        let storage = NSTextStorage(string: reading.text), shown = reading.text as NSString
        _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: reading.markdown,
                                   reading: true, embeds: reading.blocks, width: 600)
        XCTAssertEqual(storage.string, reading.text)
        func look<T>(_ key: NSAttributedString.Key, _ part: String) -> T? {
            storage.attribute(key, at: shown.range(of: part).location, effectiveRange: nil) as? T
        }
        let heading: UIFont? = look(.font, "朝\n本文"), sign: UIColor? = look(.foregroundColor, "# 朝")
        XCTAssertGreaterThan(try XCTUnwrap(heading).pointSize, NoteTypography().font.pointSize)
        XCTAssertEqual(sign?.cgColor.alpha, 0)
        let inset: NSParagraphStyle? = look(.paragraphStyle, "本文📝"), ground: UIColor? = look(.backgroundColor, "本文📝")
        XCTAssertEqual(inset?.headIndent, ReadingLayout.inset)
        XCTAssertNotNil(ground)
        let original = (source as NSString).range(of: "[[日記]]")
        let displayed = (reading.text as NSString).range(of: "[[日記]]", options: .backwards)
        XCTAssertEqual(reading.displayRange(original), displayed)
        XCTAssertEqual(reading.sourceRange(displayed), original)
        XCTAssertEqual(reading.markdown.links.last?.start, displayed.location)
        XCTAssertEqual(desk.source, source)
        XCTAssertFalse(desk.dirty)

        let page = try await desk.core.searchPage("mentions", ["path": "旅.md", "limit": 20])
        XCTAssertEqual(page.items.map(\.path), ["日記.md"])
        let hit = try XCTUnwrap(page.items.first)
        XCTAssertTrue(hit.snippet.contains("小旅行"))
        desk.go(hit.path, matching: hit)
        try await waitForDesk(desk)
        XCTAssertNil(desk.reading)
        XCTAssertEqual(desk.selection, (diary as NSString).range(of: "小旅行"))
        let saved = try await desk.core.get(Note.self, "read", ["path": "目次.md"])
        XCTAssertEqual(saved.text, source)

        let linked = try await desk.core.get(LinkedMentions.self, "linkedMentions", ["path": "日記.md", "limit": 30])
        XCTAssertEqual(linked.byNote.map(\.path), ["旅.md", "目次.md"])
        XCTAssertEqual(linked.notes, 2)
        let sentence = try XCTUnwrap(linked.items.last)
        XCTAssertEqual(sentence.snippet, sentence.lead + sentence.name + sentence.tail)
        desk.go(sentence.path, matching: sentence.hit)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "目次.md")
        XCTAssertEqual((source as NSString).substring(with: desk.selection), sentence.matchText)
    }

    func testLargeNoteCoalescesUTF16EditsWithoutNormalizingText() throws {
        let source = String(repeating: "日本語\r\n", count: 96_000) + "毎日 e\u{301} 👨🏽‍💻"
        let current = NSMutableString(string: source)
        var edits = TextEdits(length: current.length)
        func replace(_ term: String, _ replacement: String) {
            let old = current.range(of: term, options: .backwards)
            let delta = replacement.utf16.count - old.length
            current.replaceCharacters(in: old, with: replacement)
            edits.record(old, delta: delta, newLength: current.length)
        }
        replace("毎日", "きょう")
        replace("きょう", "今日")
        replace("👨🏽‍💻", "📝")
        replace("📝", "👨🏽‍💻")
        let change = try XCTUnwrap(edits.change(in: current))
        XCTAssertLessThan(change.replacement.count, 64)
        let result = try XCTUnwrap(change.applying(to: source))
        XCTAssertTrue(result.utf8.elementsEqual((current as String).utf8))
        XCTAssertNil(change.applying(to: "別のノート"))
    }

    func testLongNestedStylesAreClippedAndSmallScrollNeedsNoRepaint() throws {
        let source = String(repeating: "a", count: 60_000)
        var parsed = Markdown()
        parsed.spans = [Span(kind: "quote", start: 0, end: 55_000),
                        Span(kind: "strong", start: 30_000, end: 31_200),
                        Span(kind: "code", start: 50_000, end: 51_000)]
        parsed.links = [NoteLink(target: "長いリンク", start: 28_000, end: 40_000)]
        parsed.toUTF16(in: source)
        var window = Markdown.PaintWindow()
        let text = source as NSString
        let visible = try XCTUnwrap(window.update(text: text, force: true) { (30_000, 32_000) })
        var kinds: [String] = []
        parsed.styles(in: visible, linked: true) { kind, range in
            kinds.append(kind)
            XCTAssertEqual(NSIntersectionRange(range, visible), range)
        }
        XCTAssertEqual(kinds, ["quote", "strong", "underline"])
        XCTAssertNil(window.update(text: text, force: false) { (30_200, 32_200) })
        XCTAssertNotNil(window.update(text: text, force: false) { (50_000, 53_000) })
    }

    @MainActor
    func testSaveBeforeCaptureUsesLiveTextAndRejectsExternalOverwrite() async throws {
        let suite = UUID().uuidString
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        desk.core = Core(root: root, external: false)
        desk.note = Note(path: "記録.md", text: "", version: "")
        desk.ready = true
        let view = UITextView(usingTextLayoutManager: true)
        let editor = Editor.Coordinator(desk, preview: false)
        editor.view = view
        editor.document = desk.document
        editor.buffer.observe(view.textStorage)
        desk.editor = editor
        let first = String(repeating: "長文\n", count: 10_000)
        view.text = first
        editor.textViewDidChange(view)
        XCTAssertTrue(desk.needsSnapshot)
        try await desk.flush()
        XCTAssertFalse(desk.needsSnapshot)
        XCTAssertEqual(desk.note.text, first)
        try await desk.core.run("save", ["path": desk.note.path, "text": "外部", "version": desk.note.version])
        view.textStorage.replaceCharacters(in: NSRange(location: 0, length: 0), with: "再編集")
        editor.textViewDidChange(view)
        do { try await desk.flush(); XCTFail("外部の変更が優先される必要があります") } catch {}
        XCTAssertTrue(desk.dirty)
        XCTAssertEqual(desk.source, "再編集" + first)
        let saved = try await desk.core.get(Note.self, "read", ["path": desk.note.path])
        XCTAssertEqual(saved.text, "外部")
    }

    @MainActor
    func testChangesToDifferentLinesAreJoinedWhenTheNoteIsSaved() async throws {
        let suite = UUID().uuidString
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        // No save of its own comes in between.
        defaults.set(2000, forKey: "saveDelay")
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "旅.md", "text": "一\n二\n三\n四\n五\n", "version": ""])
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        let view = UITextView(usingTextLayoutManager: true), editor = Editor.Coordinator(desk, preview: false)
        view.text = desk.source
        editor.view = view
        editor.document = desk.document
        editor.buffer.observe(view.textStorage)
        desk.editor = editor
        let page = desk.document, file = root.appendingPathComponent("旅.md")
        func type(_ words: String, before line: String) {
            view.textStorage.replaceCharacters(in: NSRange(location: view.textStorage.mutableString.range(of: line).location, length: 0), with: words)
            view.selectedRange = view.textStorage.mutableString.range(of: line)
            editor.textViewDidChange(view)
        }
        func written() throws -> String { try String(contentsOf: file, encoding: .utf8) }
        // Another program wrote a line at the top.
        try "零\n一\n二\n三\n四\n五\n".write(to: file, atomically: true, encoding: .utf8)
        type("第", before: "五")
        try await desk.flush()
        XCTAssertEqual(try written(), "零\n一\n二\n三\n四\n第五\n")
        XCTAssertEqual(view.text, try written())
        XCTAssertEqual(desk.note.text, view.text)
        XCTAssertFalse(desk.dirty)
        XCTAssertFalse(desk.saveFailed)
        XCTAssertEqual((view.text as NSString).substring(with: view.selectedRange), "五")
        // The page is the same one, so its steps can still be taken back.
        XCTAssertEqual(desk.document, page)

        // The next words come while the save is on its way.
        try "零\n壱\n二\n三\n四\n第五\n".write(to: file, atomically: true, encoding: .utf8)
        type("の", before: "五")
        let save = Task { try await desk.flush() }
        while desk.status != "Saving" { await Task.yield() }
        type("行", before: "五")
        try await save.value
        XCTAssertTrue(desk.dirty)
        XCTAssertTrue(view.text.contains("第の行五"))
        try await desk.flush()
        XCTAssertEqual(try written(), "零\n壱\n二\n三\n四\n第の行五\n")
        XCTAssertEqual(view.text, try written())
        XCTAssertFalse(desk.dirty)

        // Two texts for the same line are for the person to decide about.
        try "零\n壱\n二\n三\n四\n伍\n".write(to: file, atomically: true, encoding: .utf8)
        type("目", before: "五")
        do { try await desk.flush(); XCTFail("The newer line was replaced") } catch {}
        XCTAssertTrue(desk.saveFailed)
        XCTAssertTrue(desk.dirty)
        XCTAssertTrue(view.text.contains("第の行目五"))
        XCTAssertEqual(try written(), "零\n壱\n二\n三\n四\n伍\n")
    }

    @MainActor
    func testANoteThatCannotBeSavedDoesNotHoldThePersonBack() async throws {
        let suite = UUID().uuidString
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        for name in ["旅.md", "香川.md"] {
            try await desk.core.run("save", ["path": name, "text": "本文", "version": ""])
        }
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        try "外部".write(to: root.appendingPathComponent("旅.md"), atomically: true, encoding: .utf8)
        desk.changed()
        desk.snapshot("手元の文章", marked: false)
        do { try await desk.flush(); XCTFail("The newer file was replaced") } catch {}
        XCTAssertTrue(desk.saveFailed)
        // An action on this note still waits for its text.
        desk.setBookmark("香川.md", enabled: true)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "旅.md")
        XCTAssertEqual(desk.bookmarks, [])
        desk.go("香川.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "香川.md")
        XCTAssertFalse(desk.dirty)
        XCTAssertFalse(desk.saveFailed)
        XCTAssertTrue(desk.draftsWait)
        XCTAssertTrue(desk.problem.contains("旅"))
        let drafts = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(drafts.map(\.text), ["手元の文章"])
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("旅.md"), encoding: .utf8), "外部")
        // A copy of another note takes its place as well.
        desk.problem = ""
        desk.changed()
        desk.snapshot("手元の続き", marked: false)
        try "また外部".write(to: root.appendingPathComponent("香川.md"), atomically: true, encoding: .utf8)
        desk.duplicate(VaultEntry(path: "旅.md", kind: .note))
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "外部")
        XCTAssertTrue(desk.draftsWait)
        desk.go("香川.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "また外部")
        // A note that is not there cannot be opened, and nothing of this one is lost.
        desk.changed()
        desk.snapshot("続き", marked: false)
        try FileManager.default.removeItem(at: root.appendingPathComponent("香川.md"))
        desk.go("ない.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "香川.md")
        XCTAssertEqual(desk.source, "続き")
        desk.changed()
        desk.problem = ""
        XCTAssertFalse(desk.draftsWait)
    }

    @MainActor
    private func waitForDesk(_ desk: Desk, inventory: Bool = false) async throws {
        // A busy machine needs longer than a person would wait.
        let deadline = ContinuousClock.now + .seconds(15)
        while (desk.busy || desk.searching || (inventory && desk.indexing)) && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertFalse(desk.busy || desk.searching || (inventory && desk.indexing))
    }

    @MainActor
    private func confirmDeletion(_ desk: Desk, _ entry: VaultEntry? = nil) async throws {
        desk.requestDeletion(entry)
        try await waitForDesk(desk)
        desk.remove(try XCTUnwrap(desk.deletion))
    }

    @MainActor
    func testTheListOfShortcutsNamesEveryKeyOnce() throws {
        XCTAssertEqual(Set(Shortcuts.rows.map(\.name)).count, Shortcuts.rows.count)
        let given = Shortcuts.rows.map(\.usual).filter { !$0.isEmpty }
        XCTAssertEqual(Set(given).count, given.count)
        XCTAssertEqual(Shortcuts.usual("Heading 1").label, "⌥⌘1")
        XCTAssertEqual(NoteStyle.strike.usual.label, "⇧⌘X")
        XCTAssertEqual(AppCommand.previousTab.usual.label, "⌃⇧⇥")
        // The next match has ⌘G in every app, so the graph has another key.
        XCTAssertEqual(AppCommand.graph.usual.label, "⌃G")
        XCTAssertEqual(AppCommand.outline.usual.label, "⇧⌘O")
        XCTAssertEqual(Shortcuts.usual("Paste as plain text").label, "⌥⇧⌘V")
        XCTAssertFalse(KeyChord.pastePlain.assignable)
        for row in Shortcuts.rows { XCTAssertNotNil(AppLanguage.japanese[row.name], row.name) }
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let preferences = EditorPreferences(defaults: defaults), desk = Desk(defaults: defaults)
        preferences.resizeText(1, telling: desk)
        XCTAssertEqual(preferences.typography.size, 18)
        XCTAssertEqual(desk.news?.text, tr("Text Size: {0}", 18))
        for _ in 0..<40 { preferences.resizeText(-1, telling: nil) }
        XCTAssertEqual(preferences.typography.size, EditorPreferences.textSizes.lowerBound)
        preferences.resizeText(0, telling: nil)
        XCTAssertEqual(preferences.typography.size, 17)
    }

    @MainActor
    func testAKeyIsGivenToOneCommandAndStaysOutOfTheMenus() throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let preferences = EditorPreferences(defaults: defaults)
        XCTAssertEqual(preferences.menuKey(.newNote)?.key.character, "n")
        XCTAssertEqual(preferences.menuKey(.newNote)?.modifiers, .command)
        XCTAssertNil(preferences.menuKey(.find))
        let key = KeyChord("j", [.command, .option])
        XCTAssertNil(preferences.assign(key, to: "Tags"))
        XCTAssertEqual(preferences.chord(for: "Tags"), key)
        // The menus of an iPad end the app when one of their keys is there already.
        XCTAssertNil(preferences.menuKey(.tags))
        XCTAssertEqual(preferences.assign(key, to: "Graph"), tr("Already assigned to “{0}”", tr("Tags")))
        XCTAssertEqual(preferences.assign(KeyChord("n", .command), to: "Graph"), tr("Already assigned to “{0}”", tr("New Note")))
        for refused in [KeyChord("c", .command), KeyChord("j", []), KeyChord("j", .option), KeyChord("\u{F702}", .command), KeyChord("a", .control)] {
            XCTAssertEqual(preferences.assign(refused, to: "Graph"), tr("Choose a different shortcut."), refused.label)
        }
        XCTAssertNil(preferences.assign(KeyChord.none, to: "New Note"))
        XCTAssertNil(preferences.menuKey(.newNote))
        XCTAssertNil(preferences.assign(KeyChord("n", .command), to: "Graph"))
        let restored = EditorPreferences(defaults: defaults)
        XCTAssertEqual(restored.keys, preferences.keys)
        XCTAssertEqual(restored.chord(for: "Graph").label, "⌘N")
        XCTAssertNil(restored.assign(KeyChord.none, to: "Graph"))
        XCTAssertNil(restored.assign(AppCommand.newNote.usual, to: "New Note"))
        XCTAssertNil(restored.keys["New Note"])
        // The second key of a task stands in the menu only, and belongs to no other command.
        XCTAssertEqual(preferences.menuKey(.task)?.key.character, "l")
        XCTAssertEqual(preferences.assign(AppCommand.task.usual, to: "Graph"), tr("Choose a different shortcut."))
        // So does the one that only ticks, until a command gets it.
        XCTAssertTrue(preferences.isFree(.tick))
        XCTAssertNil(preferences.assign(.tick, to: "Tags"))
        XCTAssertFalse(preferences.isFree(.tick))
        XCTAssertEqual(AppCommand.lineUp.usual.label + AppCommand.lineDown.usual.label, "⌥⌘↑⌥⌘↓")
        // A key that was given to a command under its former name stays with it.
        defaults.set(try JSONEncoder().encode(["Task List": key, "Toggle a Task or Follow a Link": KeyChord.none]), forKey: "shortcuts")
        XCTAssertEqual(EditorPreferences(defaults: defaults).keys, ["Insert Task": key, "Toggle Task": KeyChord.none])
        XCTAssertEqual(KeyChord("\u{F700}", [.command, .option]).input, UIKeyCommand.inputUpArrow)
        XCTAssertEqual(KeyChord("x", [.command, .shift]).flags, [.command, .shift])
    }

    @MainActor
    func testTheWritingChoicesAreKeptAndReachTheDesk() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let preferences = EditorPreferences(defaults: defaults)
        XCTAssertEqual(preferences.writing, WritingChoices())
        XCTAssertNil(preferences.column)
        preferences.writing.indent = 2
        preferences.writing.delay = 1000
        preferences.writing.view = .source
        preferences.writing.limitsWidth = true
        XCTAssertEqual(EditorPreferences(defaults: defaults).writing, preferences.writing)
        XCTAssertEqual(try XCTUnwrap(preferences.column), preferences.typography.font.pointSize * 38)
        for group in SettingGroup.allCases {
            for name in [group.rawValue] + group.lines { XCTAssertNotNil(AppLanguage.japanese[name], name) }
        }

        let desk = Desk(defaults: defaults), editor = InsertRecorder()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.editor = editor
        // The first item of a list has nothing to stand under.
        desk.source = "- 香川"
        desk.selection = NSRange(location: 4, length: 0)
        _ = desk.format("indent")
        XCTAssertTrue(editor.edits.isEmpty)
        desk.source = "- 四国\n- 香川"
        desk.selection = NSRange(location: 9, length: 0)
        XCTAssertTrue(desk.format("indent"))
        XCTAssertEqual(editor.edits.last?.replacement, "  ")
        XCTAssertTrue(desk.format("enter"))
        preferences.writing.continuesLists = false
        XCTAssertFalse(desk.format("enter"))
        desk.begin(in: .split)
        XCTAssertTrue(desk.splitPreview)
        desk.begin(in: .read)
        XCTAssertEqual(desk.mode, .read)
        XCTAssertFalse(desk.splitPreview)
        preferences.writing = WritingChoices()
        XCTAssertNil(defaults.object(forKey: "defaultView"))

        try await desk.core.run("createFolder", ["path": "日記"])
        try await desk.core.run("save", ["path": "日記/朝.md", "text": "本文", "version": ""])
        desk.go("日記/朝.md")
        try await waitForDesk(desk)
        desk.newNotesBeside = true
        desk.go()
        try await waitForDesk(desk)
        XCTAssertTrue(desk.note.path.hasPrefix("日記/"))
        desk.newNotesBeside = false
        desk.go()
        try await waitForDesk(desk)
        XCTAssertFalse(desk.note.path.contains("/"))
        XCTAssertEqual(desk.attachmentPath("a.png"), tr("Attachments") + "/a.png")
        desk.attachmentFolder = ""
        XCTAssertEqual(desk.attachmentPath("a.png"), "a.png")
        XCTAssertEqual(Desk.folderPath(" 資料/画像/ "), "資料/画像")
        for wrong in ["../外", "a//b", ".隠し", "a:b"] { XCTAssertNil(Desk.folderPath(wrong), wrong) }
    }

    @MainActor
    func testEveryTabKeepsItsWayBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), view = UITextView(usingTextLayoutManager: true), buffer = EditorBuffer()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        for name in ["a.md", "b.md"] { try await desk.core.run("save", ["path": name, "text": "本文", "version": ""]) }
        func open(_ name: String) async throws {
            desk.go(name)
            try await waitForDesk(desk)
            view.text = desk.source
            buffer.load(length: view.textStorage.length)
        }
        func write(_ text: String, over range: NSRange) {
            view.textStorage.replaceCharacters(in: range, with: text)
            desk.changed()
            buffer.capture(desk, in: view.textStorage, marked: false)
        }
        buffer.observe(view.textStorage)
        try await open("a.md")
        write("🌸", over: NSRange(location: 2, length: 0))
        write("讃岐", over: NSRange(location: 0, length: 2))
        XCTAssertEqual(desk.source, "讃岐🌸")
        XCTAssertEqual(desk.journal.steps.map(\.location), [2, 0])
        try await open("b.md")
        XCTAssertTrue(desk.journal.steps.isEmpty)
        try await open("a.md")
        XCTAssertEqual(desk.journal.steps.count, 2)
        for step in desk.journal.steps.reversed() {
            XCTAssertNotNil(view.textStorage.reverse(step, attributes: [:]))
        }
        XCTAssertEqual(view.textStorage.string, "本文")
        // The text is another one, so the step finds nothing to take back.
        XCTAssertNil(view.textStorage.reverse(desk.journal.steps[1], attributes: [:]))

        // A note that gives its tab to another one keeps its steps for the way back.
        desk.closeTab("b.md")
        desk.visit("b.md", inNewTab: false)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.tabs, ["b.md"])
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.tabs, ["a.md"])
        XCTAssertEqual(desk.journal.steps.count, 2)
        view.text = desk.source
        buffer.load(length: view.textStorage.length)

        // Another program wrote into the note in the meantime.
        try await open("b.md")
        try "外部".write(to: root.appendingPathComponent("a.md"), atomically: true, encoding: .utf8)
        try await open("a.md")
        XCTAssertEqual(desk.source, "外部")
        XCTAssertTrue(desk.journal.steps.isEmpty)
    }

    func testTheJournalJoinsWordsAndForgetsWhatIsTooLarge() throws {
        func change(_ location: Int, _ old: Int, _ new: String, in length: Int) -> TextEdits.Change {
            TextEdits.Change(originalLength: length, range: NSRange(location: location, length: old), replacement: Array(new.utf16))
        }
        let start = ContinuousClock.now
        var journal = TextJournal("")
        journal.add(change(0, 0, "ab", in: 0), after: "ab", at: start)
        journal.add(change(2, 0, "c", in: 2), after: "abc", at: start + .milliseconds(200))
        XCTAssertEqual(journal.steps.map(\.new), [Array("abc".utf16)])
        journal.add(change(3, 0, "d", in: 3), after: "abcd", at: start + .seconds(5))
        XCTAssertEqual(journal.steps.count, 2)
        // Taking the last step back leaves the one before.
        journal.add(change(3, 1, "", in: 4), after: "abc", at: start + .seconds(6))
        XCTAssertEqual(journal.steps.count, 1)
        journal.add(nil, after: "別の文章", at: start + .seconds(7))
        XCTAssertTrue(journal.steps.isEmpty)
        XCTAssertEqual(journal.base, "別の文章")
        for n in 0..<300 {
            journal.add(change(0, 0, "x", in: 4 + n), after: String(repeating: "x", count: n + 1) + "別の文章", at: start + .seconds(10 + 2 * n))
        }
        XCTAssertEqual(journal.steps.count, TextJournal.longest)
    }

    @MainActor
    func testANameWithoutANoteIsOfferedAndTheLastNotesComeFirst() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        for name in ["朝.md", "昼.md", "夜.md"] {
            try await desk.core.run("save", ["path": name, "text": name, "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        desk.refreshLibrary()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.recent, ["昼.md", "朝.md"])
        XCTAssertEqual(desk.creatable("旅"), "旅.md")
        XCTAssertEqual(desk.creatable("旅/讃岐.md"), "旅/讃岐.md")
        for typed in ["朝", "tag:#旅", "-旅", "", "a//b", "[x]"] { XCTAssertNil(desk.creatable(typed), typed) }
        // The rows of a search and the offer belong to the words that they were looked up for.
        desk.query = "旅"
        XCTAssertFalse(desk.answered)
        try await waitForDesk(desk)
        XCTAssertTrue(desk.answered)
        XCTAssertEqual(desk.offered, "旅.md")
        desk.query = "朝"
        XCTAssertEqual(desk.offered, "旅.md")
        try await waitForDesk(desk)
        XCTAssertNil(desk.offered)
        XCTAssertEqual(desk.hits.map(\.path), ["朝.md"])
        desk.query = ""
        XCTAssertTrue(desk.hits.isEmpty)
        XCTAssertFalse(desk.answered)
    }

    func testALargeVaultKnowsItsNamesAtOnce() {
        let tree = VaultTree(files: (0..<10_000).map { "旅/A\($0).md" } + ["図.png"])
        XCTAssertTrue(tree.contains("旅/A42.md"))
        XCTAssertFalse(tree.contains("旅/a42.md"))
        XCTAssertTrue(tree.takes("旅/a42.MD"))
        for name in ["a42", "旅/A9999"] { XCTAssertTrue(tree.hasNote(named: name), name) }
        for name in ["図", "図.png", "A10000", "旅"] { XCTAssertFalse(tree.hasNote(named: name), name) }
    }

    func testAPlaceStaysAtItsWordsWhenTheTextChangesElsewhere() throws {
        let before = "朝\n昼の🌸海\n夜\n", after = "前書き\n朝\n昼の🌸山の海\n夜\n"
        XCTAssertNil(TextMove(from: before, to: before))
        let move = try XCTUnwrap(TextMove(from: before, to: after))
        func place(_ part: String, _ text: String) -> Int { (text as NSString).range(of: part).location }
        XCTAssertEqual((before as NSString).replacingCharacters(in: move.range, with: move.replacement), after)
        for part in ["朝", "昼", "海", "夜"] { XCTAssertEqual(move.place(place(part, before)), place(part, after), part) }
        func selected(_ part: String) -> String {
            (after as NSString).substring(with: move.place((before as NSString).range(of: part)))
        }
        XCTAssertEqual(selected("昼の🌸"), "昼の🌸")
        XCTAssertEqual(selected("の🌸海"), "の🌸山の海")
        let old = Position(path: "a.md", index: place("海", before), scroll: 3, spot: PageSpot(line: place("夜", before), below: 12))
        let now = move.place(old)
        XCTAssertEqual(now.index, place("海", after))
        XCTAssertEqual(now.length, 0)
        XCTAssertEqual(now.spot, PageSpot(line: place("夜", after), below: 12))
        // A place in a line that is gone comes to where the line was.
        let shorter = try XCTUnwrap(TextMove(from: "a\nb\nc\n", to: "a\nc\n"))
        XCTAssertEqual([0, 2, 3, 4, 6].map { shorter.place($0) }, [0, 2, 2, 2, 4])
        // Parts that are too long to compare line by line still keep what is around them.
        let many = "頭\n" + (0..<2_000).map { "行 \($0)\n" }.joined() + "末\n"
        let much = try XCTUnwrap(TextMove(from: many, to: many.replacingOccurrences(of: "行", with: "列")))
        XCTAssertEqual(much.place(0), 0)
        XCTAssertEqual(much.place(place("末", many)), place("末", many))
    }

    func testOnlyFilesThatAListShowsAreHeardOf() {
        XCTAssertEqual(pathInFolder("/private/var/保管庫/旅/朝.md", "/var/保管庫"), "旅/朝.md")
        XCTAssertEqual(pathInFolder("/var/保管庫/朝.md", "/private/var/保管庫"), "朝.md")
        for path in ["/var/保管庫", "/var/保管庫/.sanukite/a", "/var/保管庫/旅/.隠し.md", "/var/保管庫2/朝.md"] {
            XCTAssertNil(pathInFolder(path, "/var/保管庫"), path)
        }
    }

    func testTheCaretBeginsBelowTheProperties() {
        func begins(_ text: String) -> String { (text as NSString).substring(from: Markdown.afterProperties(in: text)) }
        XCTAssertEqual(begins("---\ntags: [海]\n---\n本文"), "本文")
        XCTAssertEqual(begins("---\r\na: b\r\n---\r\n\r\n本文"), "\r\n本文")
        XCTAssertEqual(begins("---\na: b\n---"), "")
        for text in ["", "本文", "---\n本文", "----\na\n---\n", "本文\n---\na: b\n---\n"] { XCTAssertEqual(begins(text), text, text) }
    }

    @MainActor
    func testTheMatchesOfTheSearchBarAreFoundInTheText() {
        let text = "a A Ａ é e" as NSString
        func places(_ words: String, _ count: Int) -> [Int] {
            Editor.Coordinator.places(of: words, count: count, in: text).map(\.location)
        }
        XCTAssertEqual(places("a", 2), [0, 2])
        XCTAssertEqual(places("a", 3), [0, 2, 4])
        XCTAssertEqual(places("e", 1), [8])
        XCTAssertEqual(places("e", 2), [6, 8])
        XCTAssertEqual(places("e", 5), [])
        XCTAssertEqual(places("", 1), [])
    }

    @MainActor
    func testANoteThatAnotherProgramTookAwayMakesWayForItsNeighbour() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done())
        }
        for name in ["朝.md", "昼.md", "夜.md"] {
            try await desk.core.run("save", ["path": name, "text": "一行目\n本文\n", "version": ""])
        }
        for name in ["朝.md", "昼.md", "夜.md", "昼.md"] {
            desk.go(name)
            try await waitForDesk(desk)
        }
        // Another program wrote a line above the caret.
        desk.selection = NSRange(location: 4, length: 2)
        try "見出し\n一行目\n本文\n".write(to: root.appendingPathComponent("昼.md"), atomically: true, encoding: .utf8)
        desk.folderChanged(["昼.md"])
        try await settle { desk.note.text.hasPrefix("見出し") }
        XCTAssertEqual((desk.source as NSString).substring(with: desk.selection), "本文")
        XCTAssertFalse(desk.dirty)
        XCTAssertFalse(desk.takesKeyboard)
        // And then took the note away, and brought another one. What is typed on goes into none of them.
        let editor = InsertRecorder()
        desk.editor = editor
        try FileManager.default.removeItem(at: root.appendingPathComponent("昼.md"))
        try "本文".write(to: root.appendingPathComponent("外.md"), atomically: true, encoding: .utf8)
        desk.folderChanged(["昼.md", "外.md"])
        try await settle { desk.note.path != "昼.md" }
        XCTAssertEqual(desk.note.path, "夜.md")
        XCTAssertEqual(desk.tabs, ["朝.md", "夜.md"])
        XCTAssertEqual(desk.news?.text, tr("“{0}” was deleted.", "昼"))
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(editor.released, 1)
        XCTAssertTrue(desk.leavesKeyboard)
        try await settle { desk.tree.contains("外.md") }
        // The notice brings it back to its place, although only another program had written this text.
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.path, "昼.md")
        XCTAssertEqual(desk.note.text, "見出し\n一行目\n本文\n")
        XCTAssertEqual((desk.source as NSString).substring(with: desk.selection), "本文")
        XCTAssertEqual(desk.tabs, ["朝.md", "昼.md", "夜.md"])
        XCTAssertFalse(desk.leavesKeyboard)
        for name in ["朝.md", "昼.md", "夜.md"] { try FileManager.default.removeItem(at: root.appendingPathComponent(name)) }
        desk.folderChanged(nil)
        try await settle { desk.note.version.isEmpty }
        XCTAssertTrue(desk.tabs.isEmpty)
    }

    @MainActor
    func testANoteThatAnotherProgramMovedIsFollowed() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite), files = FileManager.default
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? files.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), editor = InsertRecorder()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func place(_ name: String) -> URL { root.appendingPathComponent(name) }
        for name in ["夜.md", "朝.md"] {
            try await desk.core.run("save", ["path": name, "text": name + "\n本文\n", "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        desk.editor = editor
        desk.selection = NSRange(location: 5, length: 2)
        let page = desk.document
        try files.createDirectory(at: place("旅"), withIntermediateDirectories: true)
        try files.moveItem(at: place("朝.md"), to: place("旅/朝.md"))
        desk.folderChanged(["朝.md", "旅/朝.md"])
        try await settle { desk.note.path == "旅/朝.md" }
        XCTAssertEqual(desk.news?.text, tr("“{0}” is now “{1}”.", "朝", "旅/朝"))
        XCTAssertEqual(desk.tabs, ["夜.md", "旅/朝.md"])

        // A file that is gone for a moment only changes nothing.
        desk.news = nil
        try files.moveItem(at: place("旅/朝.md"), to: place("外.txt"))
        desk.folderChanged(["旅/朝.md"])
        try await settle { desk.missed != nil }
        try files.moveItem(at: place("外.txt"), to: place("旅/朝.md"))
        try await settle { desk.missed == nil }
        XCTAssertEqual(desk.note.path, "旅/朝.md")
        XCTAssertNil(desk.news)

        // What is typed meanwhile goes along.
        try files.moveItem(at: place("旅/朝.md"), to: place("昼.md"))
        desk.folderChanged(["旅/朝.md", "昼.md"])
        try await settle { desk.missed != nil }
        desk.changed()
        desk.snapshot("朝.md\n本文\n続き\n", marked: false)
        try await settle { desk.note.path == "昼.md" && !desk.dirty }
        XCTAssertEqual(desk.news?.text, tr("“{0}” is now “{1}”.", "朝", "昼"))
        XCTAssertEqual(try String(contentsOf: place("昼.md"), encoding: .utf8), "朝.md\n本文\n続き\n")
        XCTAssertTrue(desk.core.lacks("旅/朝.md"))
        let drafts = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(drafts.count, 0)
        XCTAssertEqual(desk.document, page)
        XCTAssertEqual(desk.selection, NSRange(location: 5, length: 2))
        XCTAssertEqual(editor.released, 0)
        XCTAssertEqual(desk.problem, "")
    }

    @MainActor
    func testANoteThatChangedBeforeAnotherProgramMovedItIsFollowed() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite), files = FileManager.default
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? files.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(20)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func place(_ name: String) -> URL { root.appendingPathComponent(name) }
        func write(_ name: String, _ text: String) throws { try text.write(to: place(name), atomically: true, encoding: .utf8) }
        for name in ["旅/昼.md", "旅/夜.md", "旅/朝.md"] {
            try await desk.core.run("save", ["path": name, "text": name + "\n", "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        // A tab whose note changed since it was last on the screen goes along. Another note with the name of one
        // that is gone does not take its place.
        try write("旅/昼.md", "昼\n続き\n")
        try await desk.core.run("index")
        try files.moveItem(at: place("旅"), to: place("記録"))
        try write("記録/夜.md", "別の文\n")
        desk.folderChanged(nil)
        try await settle { desk.tabs == ["記録/昼.md", "記録/朝.md"] }
        XCTAssertEqual(desk.note.path, "記録/朝.md")
        XCTAssertEqual(desk.closed.map(\.path), ["旅/夜.md"])

        // The open note shows what was written in it before.
        try write("記録/朝.md", "朝\n続き\n")
        try await desk.core.run("index")
        try files.moveItem(at: place("記録/朝.md"), to: place("朝.md"))
        desk.folderChanged(["記録/朝.md", "朝.md"])
        try await settle { desk.note.path == "朝.md" && desk.note.text == "朝\n続き\n" }
        XCTAssertEqual(desk.tabs, ["記録/昼.md", "朝.md"])
        XCTAssertFalse(desk.dirty)
        XCTAssertEqual(desk.problem, "")
    }

    @MainActor
    func testTheOtherTabsGoAlongWhenAnotherProgramMovesTheirFolder() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite), files = FileManager.default
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? files.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(20)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func place(_ name: String) -> URL { root.appendingPathComponent(name) }
        for name in ["旅/朝.md", "旅/昼.md", "旅/夜.md", "旅/朝.md"] {
            if !files.fileExists(atPath: place(name).path) {
                try await desk.core.run("save", ["path": name, "text": name + "\n", "version": ""])
            }
            desk.go(name)
            try await waitForDesk(desk)
        }
        XCTAssertEqual(desk.tabs, ["旅/朝.md", "旅/昼.md", "旅/夜.md"])
        // One of the notes got another name besides.
        try files.moveItem(at: place("旅"), to: place("記録"))
        try files.moveItem(at: place("記録/夜.md"), to: place("星.md"))
        desk.folderChanged(nil)
        try await settle { desk.tabs == ["記録/朝.md", "記録/昼.md", "星.md"] }
        XCTAssertEqual(desk.note.path, "記録/朝.md")
        XCTAssertEqual(desk.closed.count, 0)
        XCTAssertEqual(desk.problem, "")

        // A tab whose note nobody finds can be opened again once its file is back.
        try files.moveItem(at: place("星.md"), to: place("外.txt"))
        desk.folderChanged(["星.md"])
        try await settle { desk.tabs == ["記録/朝.md", "記録/昼.md"] }
        XCTAssertEqual(desk.closed.map(\.path), ["星.md"])
        desk.reopenTab()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "記録/朝.md")
        XCTAssertEqual(desk.closed.map(\.path), ["星.md"])
        try files.moveItem(at: place("外.txt"), to: place("星.md"))
        desk.reopenTab()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "星.md")
        XCTAssertEqual(desk.tabs, ["記録/朝.md", "記録/昼.md", "星.md"])
        XCTAssertEqual(desk.closed.count, 0)

        // A note that is chosen where it was opens where it is, and so does the way back.
        try files.moveItem(at: place("記録/昼.md"), to: place("午後.md"))
        desk.go("記録/昼.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "午後.md")
        XCTAssertEqual(desk.tabs, ["記録/朝.md", "午後.md", "星.md"])
        XCTAssertEqual(desk.news?.text, tr("“{0}” is now “{1}”.", "昼", "午後"))
        try files.moveItem(at: place("星.md"), to: place("月.md"))
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "月.md")
        XCTAssertEqual(desk.tabs, ["記録/朝.md", "午後.md", "月.md"])
    }

    @MainActor
    func testASaveGoesToTheNewPlaceOfANoteThatAnotherProgramMoved() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite), files = FileManager.default
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? files.removeItem(at: root)
        }
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(20)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func write(_ text: String) {
            desk.changed()
            desk.snapshot(text, marked: false)
        }
        func place(_ name: String) -> URL { root.appendingPathComponent(name) }
        try await desk.core.run("save", ["path": "朝.md", "text": "本文\n", "version": ""])
        // A folder without any file counts as one that is away.
        try await desk.core.run("save", ["path": "隣.md", "text": "隣\n", "version": ""])
        desk.go("朝.md")
        try await waitForDesk(desk)
        try files.moveItem(at: place("朝.md"), to: place("昼.md"))
        write("本文\n続き\n")
        try await desk.flush()
        XCTAssertEqual(desk.note.path, "昼.md")
        XCTAssertFalse(desk.dirty || desk.saveFailed)
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(try String(contentsOf: place("昼.md"), encoding: .utf8), "本文\n続き\n")
        XCTAssertTrue(desk.core.lacks("朝.md"))
        // The text that the save could not write to the old place is no longer among those that were not saved.
        let drafts = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(drafts.count, 0)

        // Nobody knows where the note is. It is told once that was looked for, and not again with every pause.
        try files.removeItem(at: place("昼.md"))
        write("本文\n続き\n末\n")
        desk.checkpoint(finished: false)
        XCTAssertEqual(desk.problem, "")
        try await settle { !desk.problem.isEmpty }
        XCTAssertTrue(desk.dirty && desk.saveFailed)
        XCTAssertEqual(desk.note.path, "昼.md")
        desk.problem = ""
        write("本文\n続き\n末\nまた\n")
        try await settle { desk.missed != nil }
        try await settle { desk.missed == nil }
        XCTAssertEqual(desk.problem, "")
        // Its file comes back, and the text goes into it.
        try "本文\n続き\n".write(to: place("昼.md"), atomically: true, encoding: .utf8)
        try await settle { desk.missed == nil }
        try await desk.flush()
        XCTAssertEqual(try String(contentsOf: place("昼.md"), encoding: .utf8), "本文\n続き\n末\nまた\n")
        XCTAssertFalse(desk.saveFailed)
    }

    @MainActor
    func testTheNoteOfTheLastTimeIsLookedForAtTheNextStart() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = Core.local.appendingPathComponent(suite), files = FileManager.default
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? files.removeItem(at: root)
        }
        defaults.set(suite, forKey: "vault")
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(20)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func start() async -> Desk {
            let desk = Desk(defaults: defaults)
            await desk.start()
            return desk
        }
        let first = Desk(defaults: defaults)
        first.core = Core(root: root, external: false)
        first.ready = true
        for name in ["旅/朝.md", "旅/昼.md"] {
            try await first.core.run("save", ["path": name, "text": name + "\n", "version": ""])
            first.go(name)
            try await waitForDesk(first)
        }
        first.selection = NSRange(location: 2, length: 0)
        first.remember()
        try files.moveItem(at: root.appendingPathComponent("旅"), to: root.appendingPathComponent("記録"))
        let second = await start()
        try await settle { second.note.path == "記録/昼.md" && second.tabs == ["記録/朝.md", "記録/昼.md"] }
        XCTAssertEqual(second.selection.location, 2)
        XCTAssertEqual(second.news?.text, tr("“{0}” is now “{1}”.", "旅/昼", "記録/昼"))
        XCTAssertEqual(second.problem, "")

        // One that is gone for good makes way for its neighbour, and the person hears of it.
        try files.removeItem(at: root.appendingPathComponent("記録/昼.md"))
        let third = await start()
        try await settle { third.note.path == "記録/朝.md" }
        XCTAssertEqual(third.news?.text, tr("“{0}” was deleted.", "昼"))
        XCTAssertEqual(third.tabs, ["記録/朝.md"])
        XCTAssertEqual(third.closed.map(\.path), ["記録/昼.md"])
        XCTAssertTrue(third.leavesKeyboard)
    }

    @MainActor
    func testTheFirstPathOfANoteNeverStandsForAnotherNote() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.go()
        try await waitForDesk(desk)
        // A menu that is open holds this path.
        let held = VaultEntry(path: desk.note.path, kind: .note)
        desk.changed()
        desk.snapshot("朝\n", marked: false)
        try await desk.flush()
        XCTAssertEqual(desk.note.path, "朝.md")
        desk.apply(.rename(held), to: "夜.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "夜.md")
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "朝.md")
        desk.apply(.rename(held), to: "夜.md")
        try await waitForDesk(desk)
        // Another note takes the name that the first one had.
        try await desk.core.run("save", ["path": "朝.md", "text": "別の朝\n", "version": ""])
        try await confirmDeletion(desk, held)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.news?.text, tr("Deleted {0}.", "夜"))
        XCTAssertTrue(desk.core.lacks("夜.md"))
        XCTAssertFalse(desk.core.lacks("朝.md"))
        desk.requestDeletion(held)
        try await waitForDesk(desk)
        XCTAssertNil(desk.deletion)
        XCTAssertFalse(desk.core.lacks("朝.md"))
    }

    @MainActor
    func testAPageBeginsWithItsLooks() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let desk = Desk(defaults: defaults), text = "# 朝\n\n> [!tip]- 潮\n> 引き潮\n"
        desk.core = Core(root: FileManager.default.temporaryDirectory.appendingPathComponent(suite), external: false)
        desk.ready = true
        let note = Note(path: "朝.md", text: text, version: "1")
        // A busy machine can need longer than a page waits.
        var looks: Markdown?
        for _ in 0..<20 where looks == nil { looks = await desk.looks(of: note) }
        XCTAssertEqual(looks?.headings.map(\.shown), ["朝"])
        let place = (text as NSString).range(of: "引き潮")
        desk.show(note, at: Position(path: note.path, index: place.location, scroll: 0, length: place.length), looks: looks)
        XCTAssertTrue(desk.annotationsReady)
        XCTAssertEqual(desk.structure.callouts.map { desk.isClosed($0) }, [false])
        // Without them, the page is not held back.
        desk.show(Note(path: "昼.md", text: "昼", version: "2"))
        XCTAssertFalse(desk.looksReady)
        // The source has none.
        desk.mode = .source
        let none = await desk.looks(of: note)
        XCTAssertNil(none)
        desk.changed()
    }

    @MainActor
    func testTwoWindowsOfAVaultSeeWhatTheOtherOneDoes() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        let one = Desk(defaults: defaults), other = Desk(defaults: defaults), apart = Desk(defaults: defaults)
        for desk in [one, other] { desk.core = Core(root: root, external: false) }
        apart.core = Core(root: root.appendingPathComponent("別"), external: false)
        try await one.core.run("save", ["path": "海.md", "text": "海の記録\n本文\n", "version": ""])
        try await one.core.run("save", ["path": "山.md", "text": "山の記録\n", "version": ""])
        for desk in [one, other] {
            desk.ready = true
            desk.go("海.md")
            try await waitForDesk(desk)
            desk.refreshLibrary()
            try await settle { desk.tree.contains("海.md") }
        }
        apart.ready = true
        other.selection = NSRange(location: 5, length: 2)
        let page = other.document
        one.changed()
        one.snapshot("見出し\n海の記録\n本文\n", marked: false)
        try await one.flush()
        try await settle { other.note.text.hasPrefix("見出し") }
        XCTAssertEqual((other.source as NSString).substring(with: other.selection), "本文")
        XCTAssertEqual(other.note.version, one.note.version)
        XCTAssertTrue(apart.note.text.isEmpty)

        // The list and the open note follow a new name, and the page stays.
        let shown = other.document
        XCTAssertNotEqual(shown, page)
        one.apply(.rename(VaultEntry(path: "海.md", kind: .note)), to: "瀬戸内.md")
        try await waitForDesk(one)
        try await settle { other.note.path == "瀬戸内.md" && other.tree.contains("瀬戸内.md") }
        XCTAssertEqual(other.document, shown)
        XCTAssertEqual(other.tabs, ["瀬戸内.md"])
        one.apply(.newFolder(""), to: "旅")
        try await waitForDesk(one)
        try await settle { other.tree.folders == ["旅"] }
        other.changed()
        other.snapshot("見出し\n海の記録\n本文\n追記\n", marked: false)
        try await other.flush()
        try await settle { one.note.text.hasSuffix("追記\n") }

        try await confirmDeletion(one)
        try await settle { other.note.path != "瀬戸内.md" }
        XCTAssertEqual(other.news?.text, tr("“{0}” was deleted.", "瀬戸内"))
        XCTAssertEqual(one.problem + other.problem, "")
    }

    @MainActor
    func testAMessageAboutASaveGoesOnceTheNoteIsSaved() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite), file = root.appendingPathComponent("旅.md")
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "旅.md", "text": "本文", "version": ""])
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        try "外部".write(to: file, atomically: true, encoding: .utf8)
        desk.changed()
        desk.snapshot("手元", marked: false)
        do { try await desk.flush(); XCTFail("The newer file was replaced") }
        catch { desk.problem = tr("Could not save: {0}", error.localizedDescription) }
        XCTAssertTrue(desk.saveFailed)
        try "本文".write(to: file, atomically: true, encoding: .utf8)
        try await desk.flush()
        XCTAssertFalse(desk.saveFailed)
        XCTAssertEqual(desk.problem, "")
        // Another message stays.
        desk.problem = "別の知らせ"
        desk.changed()
        desk.snapshot("手元の続き", marked: false)
        try await desk.flush()
        XCTAssertEqual(desk.problem, "別の知らせ")
    }

    @MainActor
    func testCalloutsFoldAndCommentsStayOutOfTheReadingView() async throws {
        let source = "> [!tip]- 題 **太** %%x%%\n> 本文\n\n前 %%秘密%% 後\n\n%%\n行\n%%\n\n> [!note]+\n> 続き\n\n終 <u>下線</u>\n"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source), text = source as NSString
        XCTAssertEqual(markdown.callouts.map(\.name), ["題 太", "Note"])
        XCTAssertEqual(markdown.callouts.map(\.closed), [true, false])
        XCTAssertEqual(markdown.callouts.map { text.substring(with: $0.body) }, ["> 本文\n", "> 続き\n"])
        func look<T>(_ key: NSAttributedString.Key, _ part: String) -> T? {
            storage.attribute(key, at: text.range(of: part).location, effectiveRange: nil) as? T
        }
        func seen(_ part: String) -> Bool {
            let colour: UIColor? = look(.foregroundColor, part)
            return colour?.cgColor.alpha != 0
        }
        func flat(_ part: String) -> Bool {
            let style: NSParagraphStyle? = look(.paragraphStyle, part)
            return style?.maximumLineHeight == 0.01
        }
        func arrow(_ part: String) -> Bool? { look(.foldArrow, part) }
        func reveal(_ part: String) -> LiveReveal { LiveReveal(text.range(of: part), in: text, of: markdown) }
        func paint(live: LiveReveal? = nil, folded: (FoldingCallout) -> Bool = { $0.closed }) {
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown,
                                       reading: live == nil, live: live, width: 600, folded: folded)
            XCTAssertEqual(storage.string, source)
        }
        paint()
        for part in ["本文", "%%x%%", "秘密", "行"] { XCTAssertFalse(seen(part), part) }
        for part in ["題", "前 ", " 後", "続き", "終"] { XCTAssertTrue(seen(part), part) }
        XCTAssertTrue(flat("本文") && flat("行"))
        XCTAssertFalse(flat("前 ") || flat("続き"))
        XCTAssertEqual(arrow("> [!tip]"), true)
        XCTAssertEqual(arrow("> [!note]"), false)
        XCTAssertNil(arrow("前 "))
        let capital: String? = look(.glyph, "note"), line: Int? = look(.underlineStyle, "下線")
        XCTAssertEqual(capital, "N")
        XCTAssertEqual(line, 1)
        paint { _ in false }
        XCTAssertTrue(seen("本文"))
        XCTAssertEqual(arrow("> [!tip]"), false)

        // Live preview shows the comments muted, and opens the callout with the caret.
        paint(live: reveal("終"))
        XCTAssertFalse(seen("本文"))
        let muted: UIColor? = look(.foregroundColor, "秘密")
        XCTAssertEqual(muted, Look.muted)
        paint(live: reveal("本文"))
        XCTAssertTrue(seen("本文"))
        XCTAssertNotEqual(reveal("本文"), reveal("終"))
        XCTAssertEqual(arrow("> [!tip]"), false)
    }

    @MainActor
    func testAFoldIsKeptWhileItsNoteIsOpenAndASearchOpensIt() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), text = "---\ntags: [海]\n---\n> [!tip]-\n> 潮\n\n後\n"
        desk.core = Core(root: root, external: false)
        for (name, words) in [("海.md", text), ("山.md", "本文")] { try await desk.core.run("save", ["path": name, "text": words, "version": ""]) }
        desk.ready = true
        desk.mode = .read
        func open(_ name: String) async throws -> FoldingCallout? {
            desk.go(name)
            try await waitForDesk(desk)
            let deadline = ContinuousClock.now + .seconds(10)
            while !desk.annotationsReady && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            return desk.structure.callouts.first
        }
        var found = try await open("海.md")
        var callout = try XCTUnwrap(found)
        XCTAssertEqual(desk.mode, .read)
        XCTAssertEqual(desk.selection.location, (text as NSString).range(of: "> [!tip]").location)
        XCTAssertTrue(desk.isClosed(callout))
        desk.fold(callout, closed: false)
        XCTAssertFalse(desk.isClosed(callout))
        XCTAssertFalse(desk.dirty)
        _ = try await open("山.md")
        found = try await open("海.md")
        callout = try XCTUnwrap(found)
        XCTAssertTrue(desk.isClosed(callout))
        desk.jump((text as NSString).range(of: "後").location)
        XCTAssertTrue(desk.isClosed(callout))
        desk.jump((text as NSString).range(of: "潮").location)
        XCTAssertFalse(desk.isClosed(callout))
        // A blank note is there to be written in.
        desk.go()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.mode, .live)
    }

    @MainActor
    func testTheNameOfACharacterShowsTheCharacter() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let core = Core(root: root, external: false)
        let source = "🌙 &amp; 山 &copy;\n`&amp;` \\&amp; &#10;\n\n| &lt;b&gt; | `&amp;` |\n|--|--|\n| 海 | &#x1F30A; |\n"
        let markdown = try core.parse(source, path: "a.md"), text = source as NSString
        XCTAssertEqual(markdown.entities.map { text.substring(with: $0.range) + $0.text },
                       ["&amp;&", "&copy;©", "&lt;<", "&gt;>", "&#x1F30A;🌊"])
        let storage = NSTextStorage(string: source), all = NSRange(location: 0, length: storage.length)
        func paint(reading: Bool, live: LiveReveal? = nil) {
            _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: reading, live: live, width: 600)
            XCTAssertEqual(storage.string, source)
        }
        func glyph(_ part: String) -> String? {
            storage.attribute(.glyph, at: text.range(of: part).location, effectiveRange: nil) as? String
        }
        func points(_ part: String, _ inside: Int) -> CGFloat? {
            (storage.attribute(.font, at: text.range(of: part).location + inside, effectiveRange: nil) as? UIFont)?.pointSize
        }
        for reading in [true, false] {
            paint(reading: reading, live: reading ? nil : .nothing)
            XCTAssertEqual(glyph("&amp; 山"), "&")
            XCTAssertEqual(glyph("&copy;"), "©")
            XCTAssertNil(glyph("&amp;`"))
            XCTAssertNil(glyph("&#10;"))
            XCTAssertGreaterThan(points("&copy;", 0) ?? 0, 9)
            XCTAssertLessThan(points("&copy;", 1) ?? 9, 1)
            XCTAssertEqual(ReadingLayout.words(of: text.range(of: "&lt;b&gt;"), in: storage).string, "<lt;b>gt;")
            XCTAssertEqual(ReadingLayout.words(of: text.range(of: "&#x1F30A;"), in: storage).string, "🌊x1F30A;")
        }
        // The line with the caret is as it is written.
        paint(reading: false, live: LiveReveal(NSRange(location: 0, length: 0), in: text, of: markdown))
        XCTAssertNil(glyph("&copy;"))
        XCTAssertEqual(glyph("&lt;"), "<")
        XCTAssertEqual(markdown.opening(at: text.range(of: "copy;").location, in: text), text.range(of: "&copy;").location)

        let link = "![[旅]]\n終", near = link as NSString, parsed = try core.parse(link, path: "a.md")
        var trip = NoteEmbed(target: "旅", path: "旅.md", text: "一 &lt; 二", truncated: false)
        trip.looks = try core.parse(trip.text, path: trip.path)
        let page = try XCTUnwrap(EmbeddedReading(source: near, parsed: parsed, links: parsed.embedLinks(in: near), previews: [trip]))
        XCTAssertEqual(page.markdown.entities.map { (page.text as NSString).substring(with: $0.range) + $0.text }, ["&lt;<"])
    }

    @MainActor
    func testACellBreaksItsLineWhereTheNoteSaysSo() async throws {
        let source = "| 名前 | b |\n|--|--|\n| x<br>y | `<br>` |\n"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source), text = source as NSString
        for reading in [true, false] {
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: reading,
                                       live: reading ? nil : .nothing, width: 600)
            XCTAssertEqual(storage.string, source)
            let row = try XCTUnwrap(storage.attribute(.drawing, at: text.range(of: "| x").location, effectiveRange: nil) as? LineDrawing)
            // The words stay as long as their source.
            XCTAssertEqual(row.pieces.first?.text.string, "x\u{2028}\u{200B}\u{200B}\u{200B}y")
            XCTAssertEqual(row.pieces.last?.text.string, "`<br>`")
        }
    }

    @MainActor
    func testFormulasInCellsCountForTheWidthsOfTheirColumns() async throws {
        let source = "| $v$ | b |\n|--|--|\n| `$x$` $x$ と $a \\| b$ | $$ y $$ |\n"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source), text = source as NSString
        let all = NSRange(location: 0, length: storage.length), typography = NoteTypography()
        XCTAssertEqual(markdown.math.map(\.tex), ["v", "x", "a | b", "y"])
        XCTAssertEqual(markdown.math.map { text.substring(with: NSRange(location: $0.start, length: $0.end - $0.start)) },
                       ["$v$", "$x$", "$a \\| b$", "$$ y $$"])
        XCTAssertEqual(markdown.math.map(\.display), [false, false, false, true])
        // The caret opens the table as a whole.
        XCTAssertEqual(markdown.blocks.map(\.range), [NSRange(location: markdown.tables[0].start, length: markdown.tables[0].end - markdown.tables[0].start)])
        let second = NSMaxRange(text.range(of: "`$x$` ")), bar = text.range(of: "$a").location
        let image = UIGraphicsImageRenderer(size: CGSize(width: 10, height: 10)).image { _ in }
        func paint(_ breadth: CGFloat?, reading: Bool = false, width: CGFloat = 600) {
            let picture = breadth.map { FormulaPicture(image: image, size: CGSize(width: $0, height: 20), depth: 4, whole: $0, room: 600) }
            _ = typography.apply(to: storage, in: all, markdown: markdown, reading: reading, live: reading ? nil : .nothing, width: width,
                                 formula: { _, _, _ in picture })
            XCTAssertEqual(storage.string, source)
        }
        func font(_ place: Int) -> UIFont? { storage.attribute(.font, at: place, effectiveRange: nil) as? UIFont }
        for reading in [true, false] {
            // Code without its signs until the picture is there.
            paint(nil, reading: reading)
            XCTAssertEqual(font(second + 1), typography.codeFont)
            XCTAssertLessThan(try XCTUnwrap(font(second)).pointSize, 1)
            paint(30, reading: reading)
            let drawn = markdown.math.filter { storage.attribute(.formula, at: $0.start, effectiveRange: nil) is PlacedFormula }
            XCTAssertEqual(drawn.count, 4)
            XCTAssertNil(storage.attribute(.formula, at: text.range(of: "$x$").location, effectiveRange: nil))
            XCTAssertLessThan(try XCTUnwrap(font(bar + 1)).pointSize, 1)
        }
        func edge() throws -> CGFloat {
            try XCTUnwrap(storage.attribute(.folded, at: 0, effectiveRange: nil) as? FoldedBlock).columns[1]
        }
        paint(30)
        let narrow = try edge()
        paint(90)
        XCTAssertEqual(try edge() - narrow, 120, accuracy: 2)
        // The columns of a table that a page cannot hold wrap, in the reading view too.
        paint(200, reading: true, width: 500)
        XCTAssertNotNil(storage.attribute(.drawing, at: text.range(of: "| `").location, effectiveRange: nil) as? LineDrawing)
        XCTAssertNotNil(storage.attribute(.folded, at: 0, effectiveRange: nil) as? FoldedBlock)
        paint(300, width: 300)
        let row = try XCTUnwrap(storage.attribute(.drawing, at: text.range(of: "| `").location, effectiveRange: nil) as? LineDrawing)
        XCTAssertFalse(markdown.math.contains { storage.attribute(.formula, at: $0.start, effectiveRange: nil) != nil })
        let cell = try XCTUnwrap(row.pieces.first)
        let place = second - text.range(of: "`$x$`").location
        let attachment = try XCTUnwrap(cell.text.attribute(.attachment, at: place, effectiveRange: nil) as? NSTextAttachment)
        XCTAssertLessThanOrEqual(attachment.bounds.width, cell.area.width)
        XCTAssertEqual(row.attachment.accessibilityLabel, "$x$ x と a | b y")
    }

    @MainActor
    func testADeletedAttachmentComesBackWithTheNotice() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), bytes = Data("%PDF-1.7\n".utf8)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        try await desk.core.run("attach", ["path": "資料/報告.pdf", "base64": bytes.base64EncodedString()])
        desk.go()
        try await waitForDesk(desk)
        let file = root.appendingPathComponent("資料/報告.pdf")
        try await confirmDeletion(desk, VaultEntry(path: "資料/報告.pdf", kind: .attachment))
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(try Data(contentsOf: file), bytes)
        // Later the list of what was deleted has it too.
        try await confirmDeletion(desk, VaultEntry(path: "資料/報告.pdf", kind: .attachment))
        try await waitForDesk(desk, inventory: true)
        let missing = try await desk.core.get([String].self, "missingNotes", ["includeAttachments": true])
        XCTAssertEqual(missing, ["資料/報告.pdf"])
        let last = try await desk.core.get(MissingFile.self, "missingNote", ["path": "資料/報告.pdf"])
        XCTAssertNil(last.text)
        XCTAssertEqual(last.size, Int64(bytes.count))
        desk.restoreMissing(last)
        try await waitForDesk(desk, inventory: true)
        XCTAssertNil(desk.news)
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(try Data(contentsOf: file), bytes)
    }

    @MainActor
    func testAttachmentsStandAmongTheNotesWhenSomebodyWantsThemThere() async throws {
        let files = ["a.png", "文/d.md", "文/e.pdf", "絵/b.png", "絵/c.mp3"]
        let plain = VaultTree(folders: ["文", "絵"], files: files, sources: ["x.html"])
        XCTAssertEqual(plain.rows(collapsed: []).map(\.path), ["文", "文/d.md", "文/e.pdf", "絵", "絵/b.png", "絵/c.mp3", "a.png", "x.html"])
        let short = plain.rows(collapsed: [], attachments: false)
        XCTAssertEqual(short.map(\.title), ["文", "d", "絵", tr("{0} attachments", 2), "x.html"])
        XCTAssertEqual(short[3].parent, "絵")
        XCTAssertNil(short[3].link)
        XCTAssertEqual(plain.rows(collapsed: ["絵"], attachments: false).map(\.path), ["文", "文/d.md", "絵", "x.html"])
        // The ending stays, whatever somebody writes.
        let rename = FileAction.rename(VaultEntry(path: "絵/b.PNG", kind: .attachment))
        XCTAssertEqual(rename.suggestedName, "b.PNG")
        for (typed, path) in [("浜辺", "絵/浜辺.PNG"), ("浜辺.png", "絵/浜辺.png"), ("浜辺.jpg", "絵/浜辺.jpg.PNG")] {
            XCTAssertEqual(rename.destination(folder: rename.folder, name: typed), path)
        }
        XCTAssertNil(rename.destination(folder: rename.folder, name: "b"))
        XCTAssertNil(rename.destination(folder: rename.folder, name: ".png"))

        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("attach", ["path": "絵/海.png", "base64": Data("絵".utf8).base64EncodedString()])
        try await desk.core.run("save", ["path": "旅.md", "text": "![[絵/海.png]]\n", "version": ""])
        try await desk.core.run("createFolder", ["path": "添付"])
        try await desk.core.run("index")
        desk.ready = true
        desk.refreshLibrary()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.treeRows.map(\.kind), [.folder, .folder, .hidden, .note])
        desk.openEntry(try XCTUnwrap(desk.treeRows.first { $0.kind == .hidden }))
        XCTAssertTrue(desk.showsAttachments)
        XCTAssertTrue(defaults.bool(forKey: "showAttachments." + root.path))
        let picture = try XCTUnwrap(desk.treeRows.first { $0.path == "絵/海.png" })
        XCTAssertEqual(VaultDrag.source([VaultDrag(session: desk.syncID, path: picture.path)], in: desk)?.link, "![[絵/海.png]]")
        // The links in the notes with it go along, and back with it.
        desk.apply(.move(picture), to: "添付/海.png")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertTrue(desk.tree.contains("添付/海.png"))
        XCTAssertEqual(desk.news?.text, tr("Moved “{0}” and updated links in 1 note.", "海.png"))
        XCTAssertNil(desk.news?.review)
        XCTAssertNil(desk.panel)
        let page = root.appendingPathComponent("旅.md")
        XCTAssertEqual(try String(contentsOf: page, encoding: .utf8), "![[添付/海.png]]\n")
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(try String(contentsOf: page, encoding: .utf8), "![[絵/海.png]]\n")
        let proposals = try await desk.core.get([Proposal].self, "proposals")
        XCTAssertEqual(proposals.map(\.after), [])
        XCTAssertTrue(desk.tree.contains("絵/海.png"))
        desk.requestDeletion(picture)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.deletion?.links, 1)
        desk.showAttachments(false)
        XCTAssertEqual(desk.treeRows.map(\.kind), [.folder, .folder, .hidden, .note])
    }

    @MainActor
    func testTheAIPanelAnswersThroughAnAPIAndKeepsItsTextWhenItCloses() async throws {
        XCTAssertEqual(AIService.offered, [.openai])
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.toggleAssistant()
        XCTAssertTrue(desk.assistant.isOpen)
        desk.assistant.draft = "讃岐について"
        XCTAssertFalse(desk.assistant.canSend)
        // Who wants to send already reads what to do first, and the message stays as it is.
        XCTAssertFalse(desk.assistant.explains)
        desk.assistant.explain()
        XCTAssertTrue(desk.assistant.explains && desk.assistant.needsSettings)
        XCTAssertEqual(desk.assistant.needs, AssistantPanel.purpose)
        XCTAssertEqual(desk.assistant.draft, "讃岐について")
        XCTAssertTrue(desk.assistant.turns.isEmpty)
        // A key that nobody wants to keep is only in the panel.
        XCTAssertTrue(AssistantPreferences().savesKey)
        let endpoint = APIEndpoint(address: "https://example.invalid/v1", format: .chat)
        desk.assistant.connect(endpoint, key: "鍵", saving: false)
        XCTAssertEqual(desk.assistant.apiKey, "鍵")
        XCTAssertFalse(desk.assistant.preferences.savesKey)
        XCTAssertNil(try Secret.get(endpoint.account))
        // The model is still missing, which the settings do not have.
        XCTAssertFalse(desk.assistant.needsSettings)
        XCTAssertEqual(desk.assistant.needs, tr("Enter a model ID."))
        desk.assistant.preferences.model = "m"
        XCTAssertNil(desk.assistant.needs)
        XCTAssertTrue(desk.assistant.canSend)
        desk.toggleAssistant()
        XCTAssertFalse(desk.assistant.isOpen)
        XCTAssertEqual(desk.assistant.draft, "讃岐について")
        // A narrow window has the panel on a sheet.
        desk.wide = false
        desk.toggleAssistant()
        XCTAssertEqual(desk.panel, .assistant)
        XCTAssertFalse(desk.assistant.isOpen)
        let options = try await desk.core.get(AgentOptions.self, "agentOptions", ["agent": "openai", "model": ""])
        XCTAssertFalse(options.efforts.isEmpty)
    }

    @MainActor
    func testTranslationsAndEditorPreferences() throws {
        XCTAssertEqual(AppLanguage.japanese["Vault"], "保管庫")
        XCTAssertEqual(AppLanguage.japanese["New Note"], "新規ノート")
        let rendered = tr("{0} · {1}", "{1}", "done")
        XCTAssertTrue(rendered.hasPrefix("{1}"))
        XCTAssertTrue(rendered.hasSuffix("done"))
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let options = EditorPreferences(defaults: defaults)
        XCTAssertEqual(options.language, .system)
        options.language = .ja
        options.theme = .dark
        options.typography = NoteTypography(family: "Helvetica Neue", size: 22, spacing: 6)
        let legacy = Data(#"{"family":"Helvetica Neue","size":22,"spacing":6}"#.utf8)
        XCTAssertEqual(try JSONDecoder().decode(NoteTypography.self, from: legacy), options.typography)
        options.typography.codeFamily = "Courier"
        let restored = EditorPreferences(defaults: defaults)
        XCTAssertEqual(restored.language, .ja)
        XCTAssertEqual(restored.theme, .dark)
        XCTAssertEqual(restored.typography, options.typography)

        let content = "**強調** 本文"
        let storage = NSTextStorage(string: content)
        let range = NSRange(location: 0, length: storage.length)
        var markdown = Markdown()
        markdown.spans = [Span(kind: "strong", start: 0, end: 6)]
        for reading in [true, false] {
            _ = restored.typography.apply(to: storage, in: range, markdown: markdown, reading: reading)
            XCTAssertEqual(storage.string, content)
            let ink = try XCTUnwrap(storage.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor)
            XCTAssertEqual(ink.cgColor.alpha == 0, reading)
            let font = try XCTUnwrap(storage.attribute(.font, at: 7, effectiveRange: nil) as? UIFont)
            XCTAssertEqual(font.pointSize, restored.typography.font.pointSize)
            let style = try XCTUnwrap(storage.attribute(.paragraphStyle, at: 7, effectiveRange: nil) as? NSParagraphStyle)
            XCTAssertEqual(style.lineSpacing, 6)
        }
        options.typography = NoteTypography()
        XCTAssertEqual(EditorPreferences(defaults: defaults).typography, NoteTypography())
    }

    func testTheLineBeingLookedForGetsItsPlaceOnThePage() {
        func wanted(_ aim: PageAim, _ below: CGFloat) -> CGFloat { aim.wanted(below: below, height: 20, page: 400) }
        // What can be seen well does not move, and everything else goes near the top.
        XCTAssertEqual(wanted(.show, 200), 200)
        XCTAssertEqual(wanted(.show, 900), 80)
        XCTAssertEqual(wanted(.show, 390), 80)
        XCTAssertEqual(wanted(.show, -5), 80)
        // The caret keeps two lines of room.
        XCTAssertEqual(wanted(.caret, 200), 200)
        XCTAssertEqual(wanted(.caret, 390), 340)
        XCTAssertEqual(wanted(.caret, 5), 40)
        XCTAssertEqual(wanted(.below(17), 300), 17)
        // Beside a keyboard, a low page still has a place for the line.
        XCTAssertEqual(PageAim.caret.wanted(below: 70, height: 20, page: 60), 25)
    }

    @MainActor
    func testThePageComesToALineAndStaysWhenLinesAboveItGrow() async throws {
        let text = (0..<200).map { "行 \($0)\n" }.joined(), page = LongPage(text), hold = PageHold()
        hold.page = page
        func start(_ line: Int) -> Int { (text as NSString).range(of: "行 \(line)\n").location }
        func below(_ line: Int) throws -> CGFloat { try XCTUnwrap(page.place(of: start(line))).top - page.pageTop }
        hold.hold(start(120), .show)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertGreaterThan(page.pageTop, 0)
        XCTAssertEqual(try below(120), 60, accuracy: 2)
        // A line that can be seen leaves the page where it is.
        let top = page.pageTop
        hold.hold(start(123), .show)
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(page.pageTop, top, accuracy: 2)
        hold.release()
        page.caretPlace = start(121)
        let spot = try XCTUnwrap(page.spot(withCaret: true))
        XCTAssertEqual(spot.line, start(121))
        XCTAssertLessThanOrEqual(try XCTUnwrap(page.spot(withCaret: false)).line, start(118))
        // The lines above become higher, as they do when their styles come.
        hold.keep(withCaret: true) {
            page.text.addAttribute(.font, value: UIFont.systemFont(ofSize: 30), range: NSRange(location: 0, length: start(119)))
        }
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(try below(121), CGFloat(spot.below), accuracy: 2)
        // Whoever scrolls has the page.
        page.handMoves = true
        hold.hold(start(10), .show)
        XCTAssertEqual(try below(121), CGFloat(spot.below), accuracy: 2)
    }

    @MainActor
    func testLivePreviewShowsTheMarksOfTheLineWithTheCaret() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = "# 題\n**太字**と[[海|波]]\n> 引用\n- 項目\n  - [ ] 用事\n```js\nlet a\n```\n\n---\n\n> [!note] 前提\n"
        var markdown = try await Core(root: root, external: false).get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        markdown.toUTF16(in: source)
        let storage = NSTextStorage(string: source), text = source as NSString, all = NSRange(location: 0, length: text.length)
        func place(_ part: String) -> Int { text.range(of: part).location }
        func paint(_ caret: Int?) {
            let reveal = caret.map { LiveReveal(NSRange(location: $0, length: 0), in: text, of: markdown) } ?? .nothing
            _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: false, live: reveal, width: 600)
            XCTAssertEqual(storage.string, source)
        }
        func seen(_ part: String) -> Bool {
            (storage.attribute(.foregroundColor, at: place(part), effectiveRange: nil) as? UIColor)?.cgColor.alpha != 0
        }
        func size(_ part: String) -> CGFloat? {
            (storage.attribute(.font, at: place(part), effectiveRange: nil) as? UIFont)?.pointSize
        }
        func glyph(_ part: String) -> String? { storage.attribute(.glyph, at: place(part), effectiveRange: nil) as? String }
        paint(nil)
        for mark in ["# 題", "**太字", "**と", "[[海", "]]", "> 引用", "- [ ]", "```js", "---", "> [!note]", "[!note]"] { XCTAssertFalse(seen(mark), mark) }
        for word in ["題", "太字", "波", "引用", "項目", "用事", "let a", "前提"] { XCTAssertTrue(seen(word), word) }
        // A callout and its title keep their colour also on the line with the caret.
        for caret in [nil, place("前提")] {
            paint(caret)
            XCTAssertEqual(seen("[!note]"), caret != nil)
            XCTAssertEqual((storage.attribute(.callout, at: place("> [!note]"), effectiveRange: nil) as? CalloutMarks)?.kinds, ["callout-blue"])
            XCTAssertEqual(storage.attribute(.foregroundColor, at: place("前提"), effectiveRange: nil) as? UIColor, CodeColors.all["code-name"])
        }
        XCTAssertEqual(storage.attribute(.foregroundColor, at: place("let a"), effectiveRange: nil) as? UIColor, CodeColors.all["code-keyword"])
        paint(nil)
        XCTAssertEqual(glyph("- 項目"), "•")
        XCTAssertEqual(glyph("[ ] 用事"), "☐")
        // The indentation of a list and the lines of the fences keep their room.
        XCTAssertEqual(size("  - [ ]"), NoteTypography().font.pointSize)
        XCTAssertGreaterThan(try XCTUnwrap(size("```js")), 1)
        let heading = try XCTUnwrap(size("題"))
        paint(place("題"))
        XCTAssertTrue(seen("# 題"))
        XCTAssertEqual(size("題"), heading)
        XCTAssertFalse(seen("**太字"))
        paint(place("太字"))
        XCTAssertFalse(seen("# 題"))
        for mark in ["**太字", "[[海", "]]"] { XCTAssertTrue(seen(mark), mark) }
        // A bullet and a box stay until the caret touches them.
        paint(place("項目"))
        XCTAssertEqual(glyph("- 項目"), "•")
        paint(place("- 項目"))
        XCTAssertNil(glyph("- 項目"))
        paint(place("用事") + 1)
        XCTAssertEqual(glyph("[ ] 用事"), "☐")
        XCTAssertFalse(seen("- [ ]"))
        paint(place("[ ] 用事"))
        XCTAssertNil(glyph("[ ] 用事"))
        XCTAssertTrue(seen("- [ ]"))
        paint(place("let a"))
        XCTAssertFalse(seen("```js"))
        paint(place("```js"))
        XCTAssertTrue(seen("```js"))
        paint(place("---"))
        XCTAssertTrue(seen("---"))
    }

    @MainActor
    func testMarkedWordsHaveAGroundAndPropertiesAreNoCode() async throws {
        let source = "---\ntags: [海]\ndate: 2024\n---\n\nここは==大事==です\n\n| ==潮== | 数 |\n|--|--|\n| a | 1 |\n"
        let markdown = try await parsed(source), text = source as NSString, storage = NSTextStorage(string: source)
        func paint(_ caret: Int?, reading: Bool = false) {
            let live = caret.map { LiveReveal(NSRange(location: $0, length: 0), in: text, of: markdown) } ?? .nothing
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: text.length), markdown: markdown, reading: reading,
                                       live: reading ? nil : live, width: 600)
            XCTAssertEqual(storage.string, source)
        }
        func place(_ part: String) -> Int { text.range(of: part).location }
        func value<T>(_ key: NSAttributedString.Key, _ part: String) -> T? {
            storage.attribute(key, at: place(part), effectiveRange: nil) as? T
        }
        func seen(_ part: String) -> Bool {
            let colour: UIColor? = value(.foregroundColor, part)
            return colour?.cgColor.alpha != 0
        }
        func marked(_ part: String) -> Bool? { value(.marked, part) }
        for reading in [true, false] {
            paint(nil, reading: reading)
            XCTAssertEqual(marked("大事"), true)
            XCTAssertEqual(marked("潮"), true)
            XCTAssertNil(marked("です"))
            for sign in ["==大事", "==です", "==潮"] { XCTAssertFalse(seen(sign), sign) }
            // The names stand back, and the lines around them are gone or only a line.
            let name: UIColor? = value(.foregroundColor, "tags"), word: UIColor? = value(.foregroundColor, "海]")
            XCTAssertEqual(name, Look.muted)
            XCTAssertEqual(word, Look.text)
            XCTAssertFalse(seen("[海]"))
            let ground: UIColor? = value(.backgroundColor, "海]"), style: NSParagraphStyle? = value(.paragraphStyle, "date")
            XCTAssertNil(ground)
            XCTAssertEqual(style?.headIndent, 0)
            XCTAssertFalse(seen("---\ntags"))
            XCTAssertFalse(seen("---\n\nここ"))
        }
        // The words keep their ground where somebody writes, and properties are plain text there.
        paint(place("大事"))
        XCTAssertTrue(seen("==大事"))
        XCTAssertEqual(marked("大事"), true)
        paint(place("date"))
        for part in ["---\ntags", "---\n\nここ", "tags"] { XCTAssertTrue(seen(part), part) }
        let plain: UIColor? = value(.foregroundColor, "tags")
        XCTAssertEqual(plain, Look.text)
        // What a drawing shows has the ground in its own text.
        let words = NSMutableAttributedString(string: "潮", attributes: [.marked: true])
        ReadingLayout.groundMarked(words)
        XCTAssertNotNil(words.attribute(.backgroundColor, at: 0, effectiveRange: nil))
    }

    @MainActor
    func testAQuoteHasABarAndCodeAGroundAndJapaneseLeans() async throws {
        let source = "> 潮が引く\n> > 波\n\n岩場の*足元 foot*と`靴`と[[海]]\n\n```js\nlet x\n```\n"
        let markdown = try await parsed(source), text = source as NSString, storage = NSTextStorage(string: source)
        func value<T>(_ key: NSAttributedString.Key, _ part: String) -> T? {
            storage.attribute(key, at: text.range(of: part).location, effectiveRange: nil) as? T
        }
        func lean(_ part: String) -> CGFloat? {
            let font: UIFont? = value(.font, part)
            return font.map { CTFontGetMatrix($0 as CTFont).c }
        }
        for reading in [true, false] {
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: text.length), markdown: markdown, reading: reading,
                                       live: reading ? nil : .nothing, width: 600)
            XCTAssertEqual(storage.string, source)
            let words: UIColor? = value(.foregroundColor, "潮が"), one: QuoteBars? = value(.quoted, "潮が"), two: QuoteBars? = value(.quoted, "波")
            XCTAssertEqual(words, Look.text)
            XCTAssertEqual(one?.count, 1)
            XCTAssertEqual(two?.count, 2)
            let outside: QuoteBars? = value(.quoted, "岩場")
            XCTAssertNil(outside)
            let code: Bool? = value(.inlineCode, "靴"), listing: Bool? = value(.inlineCode, "let x"), plain: Bool? = value(.inlineCode, "岩場")
            XCTAssertEqual(code, true)
            XCTAssertNil(listing)
            XCTAssertNil(plain)
            let edge: CGFloat? = value(.listing, "let x"), none: CGFloat? = value(.listing, "岩場")
            XCTAssertNotNil(edge)
            XCTAssertNil(none)
            let line: Int? = value(.underlineStyle, "海")
            XCTAssertEqual(line, 1)
            XCTAssertEqual(lean("足元") ?? 0, 0.2, accuracy: 0.01)
            XCTAssertEqual(lean("foot") ?? 1, 0, accuracy: 0.01)
            XCTAssertEqual(lean("岩場") ?? 1, 0, accuracy: 0.01)
        }
        // The line of the quote is drawn by its paragraph.
        let layout = NSTextLayoutManager(), content = NSTextContentStorage(), glyphs = GlyphParagraphs()
        content.textStorage = storage
        content.addTextLayoutManager(layout)
        layout.delegate = glyphs
        layout.textContainer = NSTextContainer(size: CGSize(width: 300, height: 0))
        layout.ensureLayout(for: layout.documentRange)
        var bars: [Int] = [], codes = 0, listings: [CGFloat] = []
        layout.enumerateTextLayoutFragments(from: layout.documentRange.location, options: [.ensuresLayout]) { fragment in
            bars.append((fragment as? BlockFragment)?.bars.count ?? 0)
            codes += (fragment as? BlockFragment)?.codes.count ?? 0
            if let edge = (fragment as? BlockFragment)?.listing { listings.append(edge) }
            return true
        }
        XCTAssertEqual(Array(bars.prefix(4)), [1, 2, 0, 0])
        // Both fences and the line between them have one ground, which begins at the edge of the text.
        XCTAssertEqual(listings, [0, 0, 0])
        XCTAssertEqual(codes, 1)
    }

    @MainActor
    func testTheCountIsAboutASelectionOnlyWhileTheTextHasTheKeyboard() async throws {
        let desk = Desk(), editor = InsertRecorder()
        desk.editor = editor
        desk.source = "朝の船と海"
        desk.selection = NSRange(location: 0, length: 1)
        func counted(_ wanted: Bool) async throws -> TextCounts? {
            let deadline = ContinuousClock.now + .seconds(3)
            while desk.counts?.selected != wanted && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            return desk.counts
        }
        desk.recount()
        let whole = try await counted(false)
        XCTAssertEqual(whole?.characters, 5)
        editor.hasKeyboard = true
        desk.countAgain()
        let part = try await counted(true)
        XCTAssertEqual(part?.characters, 1)
        editor.hasKeyboard = false
        desk.countAgain()
        let again = try await counted(false)
        XCTAssertEqual(again?.characters, 5)
    }

    @MainActor
    func testTheHeaderAndTheRowAboveTheKeyboardSayWhatTheyAre() {
        // A vault of this device shows nothing, and every other state has a symbol that the system knows.
        for quiet in ["On This Device", "Checking…"] { XCTAssertNil(SyncSign(quiet)) }
        for state in ["Synced Folder", "Synced", "Syncing", "Waiting to Send", "Needs Attention", "Sign In Again"] {
            XCTAssertNotNil(SyncSign(state).flatMap { UIImage(systemName: $0.image) }, state)
        }
        XCTAssertEqual(SyncSign("Needs Attention")?.asks, true)
        XCTAssertEqual(SyncSign("Synced")?.asks, false)
        XCTAssertEqual(WritingTool.allCases.prefix(11).map(\.name), ["Undo", "Redo", "Insert Link", "Insert Task", "Attach", "Indent", "Outdent",
                                                                    "Heading 1", "Heading 2", "Heading 3", "Plain Text"])
        for tool in WritingTool.allCases {
            XCTAssertNotNil(AppLanguage.japanese[tool.name], tool.name)
            XCTAssertNotNil(UIImage(systemName: tool.symbol), tool.name)
        }
        XCTAssertTrue(KeyboardWatch.isOpen(CGRect(x: 0, y: 500, width: 400, height: 370), height: 870))
        XCTAssertFalse(KeyboardWatch.isOpen(CGRect(x: 0, y: 800, width: 400, height: 69), height: 870))
        XCTAssertFalse(KeyboardWatch.isOpen(CGRect(x: 0, y: 870, width: 400, height: 370), height: 870))
        XCTAssertEqual(Heading(title: "題", level: 3, start: 0).indent, 24)
        XCTAssertEqual(NoteProperty(name: "tags", kind: "list", value: "調査\n海", editable: true).shown, "調査, 海")
    }

    @MainActor
    func testLinksInThePropertiesLookLikeLinks() async throws {
        let source = "---\nurl: https://example.org\nlinks:\n  - \"[[旅|夏の旅]]\"\n  - 海\n---\n\n本文"
        let markdown = try await parsed(source), text = source as NSString, storage = NSTextStorage(string: source)
        func paint(_ caret: Int?, reading: Bool = false) {
            let live = caret.map { LiveReveal(NSRange(location: $0, length: 0), in: text, of: markdown) } ?? .nothing
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: text.length), markdown: markdown, reading: reading,
                                       live: reading ? nil : live, width: 600)
            XCTAssertEqual(storage.string, source)
        }
        func colour(_ part: String) -> UIColor? {
            storage.attribute(.foregroundColor, at: text.range(of: part).location, effectiveRange: nil) as? UIColor
        }
        func glyph(_ part: String) -> String? {
            storage.attribute(.glyph, at: text.range(of: part).location, effectiveRange: nil) as? String
        }
        for reading in [true, false] {
            paint(nil, reading: reading)
            for link in ["https", "夏の旅"] { XCTAssertEqual(colour(link), Look.jade, link) }
            for sign in ["\"[[", "[[旅", "旅|", "]]\"", "\"\n"] { XCTAssertEqual(colour(sign)?.cgColor.alpha, 0, sign) }
            XCTAssertEqual(glyph("- \""), "•")
            XCTAssertEqual(glyph("- 海"), "•")
            XCTAssertEqual(colour("海"), Look.text)
            let line = storage.attribute(.underlineStyle, at: text.range(of: "https").location, effectiveRange: nil) as? Int
            XCTAssertEqual(line, 1)
        }
        // With the caret in them they are as they are written.
        paint(text.range(of: "海").location)
        for sign in ["\"[[", "[[旅", "旅|", "]]\""] { XCTAssertNotEqual(colour(sign)?.cgColor.alpha, 0, sign) }
        XCTAssertNil(glyph("- 海"))
        XCTAssertEqual(markdown.webLink(at: text.range(of: "example").location)?.address, "https://example.org")
        XCTAssertEqual(markdown.links.first?.target, "旅")
    }

    @MainActor
    func testALongLineHasNoLooksAndAPictureInTheTextNoAddress() async throws {
        let letters = String(repeating: "**あ** ![[b.png]] $x$ ", count: 3000)
        let data = "data:image/png;base64," + String(repeating: "iVBOR/+", count: 9000)
        let source = "# 朝\n\n\(letters)\n\n![](\(data))\n\n![海](\(data))\n\n![[a.png]]\n\n| a | b |\n|--|--|\n| \(letters) | c |\n"
        let markdown = try await parsed(source), text = source as NSString
        XCTAssertEqual(markdown.long.count, 4)
        XCTAssertEqual(markdown.tables.count, 0)
        XCTAssertEqual(markdown.math.count, 0)
        XCTAssertEqual(markdown.pictures(in: text).map(\.target), ["a.png"])
        XCTAssertEqual(markdown.names.map { text.substring(with: $0.name) }, ["image/png", "海", "a.png"])
        XCTAssertEqual(markdown.blocks.map { String(text.substring(with: $0.range).prefix(8)) }, ["![](data", "![海](dat", "![[a.png"])
        let storage = NSTextStorage(string: source), place = text.range(of: letters).location
        _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: text.length), markdown: markdown, reading: true, width: 600)
        // The system can take another font for some letters, but nothing is bold, hidden or a link.
        let plain = NSRange(location: place, length: letters.utf16.count)
        for key in [NSAttributedString.Key.foregroundColor, .underlineStyle, .backgroundColor, .marked] {
            var same = NSRange()
            _ = storage.attribute(key, at: place, longestEffectiveRange: &same, in: plain)
            XCTAssertEqual(same, plain, key.rawValue)
        }
        storage.enumerateAttribute(.font, in: plain) { value, range, stop in
            guard let font = value as? UIFont, font.pointSize > 1, !font.fontDescriptor.symbolicTraits.contains(.traitBold) else {
                XCTFail("The letters at \(range) have a look")
                stop.pointee = true
                return
            }
        }
        let address = storage.attribute(.font, at: text.range(of: "iVBOR").location, effectiveRange: nil) as? UIFont
        XCTAssertLessThan(try XCTUnwrap(address).pointSize, 1)
        // The outline has room for some words only.
        for (title, label) in [("朝", "朝"), ("![](\(data))", "![](data:image/png…"), (String(repeating: "長", count: 300), String(repeating: "長", count: 200) + "…")] {
            XCTAssertEqual(Heading.label(title), label)
        }
    }

    @MainActor
    func testAnotherNoteIsDrawnWithItsLooksInTheLivePreview() async throws {
        let source = "前\n\n![[旅]]\n", body = "# 朝\n- **船**と[[港|みなと]]\n\n![[山]]"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source)
        var note = NoteEmbed(target: "旅", path: "旅.md", text: body, truncated: false)
        note.looks = try await parsed(body)
        XCTAssertFalse(note.waits)
        _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: false,
                                   live: .nothing, width: 600, note: { _ in note })
        XCTAssertEqual(storage.string, source)
        let drawing = try XCTUnwrap(storage.attribute(.drawing, at: 3, effectiveRange: nil) as? LineDrawing)
        let words = try XCTUnwrap(drawing.pieces.first).text, text = words.string as NSString
        func font(_ part: String) -> UIFont? {
            words.attribute(.font, at: text.range(of: part).location, effectiveRange: nil) as? UIFont
        }
        XCTAssertTrue(words.string.hasPrefix("旅\n# 朝\n• "))
        XCTAssertGreaterThan(try XCTUnwrap(font("朝")).pointSize, NoteTypography().font.pointSize)
        for sign in ["# 朝", "**船", "[[港", "![[山"] { XCTAssertLessThan(try XCTUnwrap(font(sign)).pointSize, 1, sign) }
        XCTAssertEqual(drawing.attachment.accessibilityLabel, "旅\n朝\n• 船とみなと\n\n山")
        for link in ["みなと", "山"] {
            XCTAssertEqual(words.attribute(.foregroundColor, at: text.range(of: link).location, effectiveRange: nil) as? UIColor, Look.jade)
        }
    }

    @MainActor
    func testAnotherNoteShowsItsCodeItsFormulasAndItsCallouts() async throws {
        let source = "![[旅]]\n", body = "> [!note] 題\n> 一\n> 二\n\n後 $x^2$\n\n```\n船\n```\n\n| 名 | 数 |\n|--|--:|\n| 瀬戸内 | 1 |"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source), typography = NoteTypography()
        var note = NoteEmbed(target: "旅", path: "旅.md", text: body, truncated: false)
        note.looks = try await parsed(body)
        _ = typography.apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: false,
                             live: .nothing, width: 600, note: { _ in note })
        let drawing = try XCTUnwrap(storage.attribute(.drawing, at: 0, effectiveRange: nil) as? LineDrawing)
        // The lines of a callout are one piece, so its bar has no gaps.
        XCTAssertEqual(drawing.pieces.map { $0.marks != nil }, [false, true, false, false, false, false])
        // A row of the table is a piece too, and its lines meet those of the next one.
        let lines = drawing.pieces.compactMap(\.row)
        XCTAssertEqual(lines.map { $0.lines.heading }, [true, false])
        XCTAssertEqual(lines.map { $0.lines.last }, [false, true])
        XCTAssertEqual(lines[0].area.maxY, lines[1].area.minY, accuracy: 1)
        XCTAssertEqual(lines[0].area.width, lines[1].area.width)
        let callout = drawing.pieces[1], rest = drawing.pieces[2], text = rest.text.string as NSString
        XCTAssertEqual(callout.text.string.components(separatedBy: "\n").count, 3)
        XCTAssertEqual(callout.marks?.area, CGRect(x: ReadingLayout.inset, y: callout.area.minY, width: 600 - ReadingLayout.inset, height: callout.area.height))
        XCTAssertEqual(rest.area.minY, callout.area.maxY)
        XCTAssertEqual(drawing.size.height, lines[1].area.maxY + 1)
        func look<T>(_ key: NSAttributedString.Key, _ part: String) -> T? {
            rest.text.attribute(key, at: text.range(of: part).location, effectiveRange: nil) as? T
        }
        // A formula without a picture looks like code, without its signs.
        let formula: UIFont? = look(.font, "x^2"), sign: UIFont? = look(.font, "$x")
        XCTAssertEqual(formula, typography.codeFont)
        XCTAssertLessThan(try XCTUnwrap(sign).pointSize, 1)
        // The ground of the code can be told from that of the note.
        let code: UIColor? = look(.backgroundColor, "船"), ground: UIColor? = look(.backgroundColor, "後")
        XCTAssertEqual(code?.cgColor.alpha ?? 0, ReadingLayout.deepGround, accuracy: 0.01)
        XCTAssertEqual(ground?.cgColor.alpha ?? 0, ReadingLayout.ground, accuracy: 0.01)
        // The cells of a column end one below the other.
        func right(_ part: String) throws -> CGFloat {
            let row = try XCTUnwrap(drawing.pieces.first { $0.row != nil && $0.text.string.contains(part) }).text
            return row.attributedSubstring(from: NSRange(location: 0, length: NSMaxRange((row.string as NSString).range(of: part)))).size().width
        }
        XCTAssertEqual(try right("数"), try right("1"), accuracy: 1.5)

        // In the reading view it is the same.
        let whole = source as NSString
        let page = try XCTUnwrap(EmbeddedReading(source: whole, parsed: markdown, links: markdown.embedLinks(in: whole), previews: [note]))
        let shown = NSTextStorage(string: page.text), words = page.text as NSString
        _ = typography.apply(to: shown, in: NSRange(location: 0, length: shown.length), markdown: page.markdown, reading: true,
                             embeds: page.blocks, width: 600)
        XCTAssertEqual(shown.attribute(.font, at: words.range(of: "x^2").location, effectiveRange: nil) as? UIFont, typography.codeFont)
        let deep = shown.attribute(.backgroundColor, at: words.range(of: "船").location, effectiveRange: nil) as? UIColor
        XCTAssertEqual(deep?.cgColor.alpha ?? 0, ReadingLayout.deepGround, accuracy: 0.01)

        // With its picture a formula stands in the text, in both views.
        let image = UIGraphicsImageRenderer(size: CGSize(width: 10, height: 10)).image { _ in }
        let picture = FormulaPicture(image: image, size: CGSize(width: 30, height: 20), depth: 4, whole: 30, room: 600)
        _ = typography.apply(to: shown, in: NSRange(location: 0, length: shown.length), markdown: page.markdown, reading: true,
                             embeds: page.blocks, width: 600, formula: { _, _, _ in picture })
        XCTAssertNotNil(shown.attribute(.formula, at: words.range(of: "$x^2$").location, effectiveRange: nil) as? PlacedFormula)
        _ = typography.apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: false,
                             live: .nothing, width: 600, formula: { _, _, _ in picture }, note: { _ in note })
        let card = try XCTUnwrap(storage.attribute(.drawing, at: 0, effectiveRange: nil) as? LineDrawing)
        let last = card.pieces[2].text, place = (last.string as NSString).range(of: "x^2$").location - 1
        XCTAssertNotNil(last.attribute(.attachment, at: place, effectiveRange: nil) as? NSTextAttachment)
    }

    func testAnEditPaintsOnlyWhatLooksDifferent() async throws {
        func change(_ before: String, _ after: String) async throws -> LookChange? {
            let old = try await parsed(before), new = try await parsed(after)
            return LookChange(from: old, before, to: new, after)
        }
        let rest = (0..<50).map { "- **項目 \($0)** と[[海]]\n" }.joined()
        let one = try await change("# 題\n\n文\n\n" + rest, "# 題\n\n文字\n\n" + rest)
        XCTAssertEqual(one?.edit, NSRange(location: 6, length: 0))
        XCTAssertEqual(one?.delta, 1)
        XCTAssertEqual(one?.parts, [NSRange(location: 6, length: 1)])
        // The last sign makes the word bold, from its first sign on.
        let bold = try await change("前 **太字* 後\n\n" + rest, "前 **太字** 後\n\n" + rest)
        XCTAssertEqual(bold?.parts.first?.location, 2)
        XCTAssertLessThanOrEqual(NSMaxRange(try XCTUnwrap(bold?.parts.last)), 8)
        // Typing inside a block of code leaves its other lines alone.
        let code = try await change("```\na\nb\nc\n```\n", "```\na\nbb\nc\n```\n")
        XCTAssertEqual(code?.parts, [NSRange(location: 7, length: 1)])
        // A fence changes everything after it, and a word taken away changes nothing else.
        let fence = try await change("前\n``\n\n# 題\n", "前\n```\n\n# 題\n")
        XCTAssertEqual(NSMaxRange(try XCTUnwrap(fence?.parts.last)), 11)
        let less = try await change("一二三\n" + rest, "一三\n" + rest)
        XCTAssertEqual(less?.edit, NSRange(location: 1, length: 1))
        XCTAssertEqual(less?.delta, -1)
        XCTAssertEqual(less?.parts, [NSRange(location: 1, length: 0)])
        let much = try await change(rest + rest + rest, "```\n" + rest + rest + rest)
        XCTAssertNil(much)

        // The page paints whole lines, and those of the caret with them.
        let text = "一\n二二\n三\n四\n" as NSString
        let edit = LookChange(edit: NSRange(location: 3, length: 0), delta: 1, parts: [NSRange(location: 3, length: 1)])
        var window = Markdown.PaintWindow()
        XCTAssertEqual(window.parts(of: edit, besides: [NSRange(location: 7, length: 2)], in: text),
                       [NSRange(location: 2, length: 3), NSRange(location: 7, length: 2)])
        // Of a long note only a part is painted, and that part grows with the text in it.
        let long = String(repeating: "a", count: 9) + "\n", source = String(repeating: long, count: 6_000) as NSString
        XCTAssertNil(window.parts(of: edit, besides: [], in: source))
        let part = try XCTUnwrap(window.update(text: source, force: true) { (30_000, 32_000) })
        let inside = LookChange(edit: NSRange(location: 31_000, length: 0), delta: 1, parts: [NSRange(location: 31_000, length: 1)])
        XCTAssertEqual(window.parts(of: inside, besides: [NSRange(location: 0, length: 5)], in: source),
                       [NSRange(location: 31_000, length: 10)])
        XCTAssertEqual(NSMaxRange(window.clip(NSRange(location: 0, length: source.length))), NSMaxRange(part) + 1)
        XCTAssertNil(window.parts(of: edit, besides: [], in: source))
    }

    @MainActor
    func testTheLooksFollowTheTypingWithoutAPause() async throws {
        let suite = UUID().uuidString
        let desk = Desk(defaults: try XCTUnwrap(UserDefaults(suiteName: suite))), page = LooksRecorder()
        desk.core = Core(root: FileManager.default.temporaryDirectory.appendingPathComponent(suite), external: false)
        desk.ready = true
        desk.editor = page
        defer { desk.changed() }
        // Each key comes before a pause would have ended.
        for end in 1...12 {
            page.text = String("# 朝の船と海".prefix(end))
            desk.changed()
            desk.followTyping { page.text }
            try await Task.sleep(for: .milliseconds(30))
        }
        XCTAssertGreaterThan(page.painted, 0)
        let deadline = ContinuousClock.now + .seconds(3)
        while !desk.looksReady && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(desk.structure.headings.map(\.shown), ["朝の船と海"])
        // The desk does not have the text yet, so nothing acts on the two together.
        XCTAssertFalse(desk.annotationsReady)
        XCTAssertEqual(Desk.rest(after: .milliseconds(90), length: 100_000), .zero)
        XCTAssertEqual(Desk.rest(after: .milliseconds(90), length: 300_000), .milliseconds(270))
        XCTAssertEqual(Desk.rest(after: .seconds(2), length: 300_000), .seconds(1))
    }

    @MainActor
    func testTheOutlineAndTheOtherViewFollowThePage() {
        let part = PagePart(), headings = [4, 40, 90].map { Heading(title: "題", start: $0) }
        part.saw(0, byHand: true, headings)
        XCTAssertNil(part.heading)
        part.saw(41, byHand: false, headings)
        XCTAssertEqual(part.heading, 1)
        // The heading that somebody went to is the present one until a hand moves the page.
        part.choose(90, of: headings)
        part.saw(60, byHand: false, headings)
        XCTAssertEqual(part.heading, 2)
        part.saw(60, byHand: true, headings)
        XCTAssertEqual(part.heading, 1)
        // Above the first heading, that one is the present one as soon as it is on the page.
        part.saw(0, byHand: true, headings, end: 3)
        XCTAssertNil(part.heading)
        part.saw(0, byHand: true, headings, end: 60)
        XCTAssertEqual(part.heading, 0)
        part.saw(0, byHand: false, [], end: 60)
        XCTAssertNil(part.heading)
        part.clear()
        XCTAssertNil(part.heading)

        let split = SplitScroll(), now = Date()
        XCTAssertTrue(split.leads(preview: false, byHand: false, at: now))
        // The reading view never moves the text by itself, and an answer is not answered.
        XCTAssertFalse(split.leads(preview: true, byHand: false, at: now))
        XCTAssertTrue(split.leads(preview: true, byHand: true, at: now))
        split.answered(preview: false, at: now)
        XCTAssertFalse(split.leads(preview: false, byHand: false, at: now))
        XCTAssertTrue(split.leads(preview: false, byHand: true, at: now))
        split.answered(preview: false, at: now)
        XCTAssertTrue(split.leads(preview: false, byHand: false, at: now.addingTimeInterval(1)))

        let text = (0..<200).map { "行 \($0)\n" }.joined(), page = LongPage(text)
        if let layout = page.textLayoutManager { layout.ensureLayout(for: layout.documentRange) }
        XCTAssertEqual(page.partOnScreen, 0)
        let end = page.place(of: page.endOnScreen ?? 0)
        XCTAssertEqual(end?.top ?? 0, page.pageTop + page.pageHeight, accuracy: 50)
        page.pageTop = 1000
        let place = page.place(of: page.partOnScreen ?? 0)
        XCTAssertEqual((place?.top ?? 0) - page.pageTop, 75, accuracy: 25)
    }

    @MainActor
    func testANarrowWindowPutsTheOutlineOverTheTextAndEscapeGoesBackOneStep() throws {
        var room = SideRoom()
        XCTAssertFalse(room.outlineCovers(besideSidebar: true))
        room.window = CGSize(width: 1000, height: 700)
        XCTAssertFalse(room.outlineCovers(besideSidebar: true))
        XCTAssertFalse(room.isUpright)
        room.window.width = 900
        XCTAssertTrue(room.outlineCovers(besideSidebar: true))
        XCTAssertFalse(room.outlineCovers(besideSidebar: false))
        room.outline = room.widestOutline(besideSidebar: false)
        XCTAssertFalse(room.outlineCovers(besideSidebar: false), "The edge stops before the text gets too narrow")
        room.window.width = 760
        XCTAssertEqual(room.widestSidebar, 340)
        XCTAssertFalse(room.isSlim)
        // The sidebar keeps its width in another window, and has room for a name in every one.
        XCTAssertEqual([265, 145, 400].map { SideRoom.held($0, widest: room.widestSidebar) }, [265, 210, 340])
        room.window.width = 600
        XCTAssertTrue(room.isSlim)
        // The tools of the header leave one after the other, and the commands still have them.
        XCTAssertEqual([0, 420, 560, 1200].map { SideRoom.tools(in: $0) }, [4, 0, 1, 4])

        let suite = UUID().uuidString, defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: FileManager.default.temporaryDirectory.appendingPathComponent(suite), external: false)
        XCTAssertFalse(desk.stepBack())
        desk.focusMode = true
        desk.cover = .outline
        XCTAssertTrue(desk.stepBack())
        XCTAssertNil(desk.cover)
        XCTAssertTrue(desk.focusMode)
        XCTAssertTrue(desk.stepBack())
        XCTAssertFalse(desk.focusMode)
        XCTAssertFalse(desk.stepBack())
        // Another note closes the panel over the text.
        desk.cover = .sidebar
        desk.show(Note(path: "海.md", text: "", version: "1"))
        XCTAssertNil(desk.cover)
        desk.changed()
    }

    func testNotesAndFoldersAreFoundByWordsInAnyOrder() {
        let notes = ["旅/夏の船.md", "船と夏.md", "船/夏.md", "夏 船.md", "山.md", "夏 船出.md"]
        let filter = CommandFilter("夏\u{3000}船")
        XCTAssertTrue(filter.isSeveralWords)
        XCTAssertEqual(filter.notes(notes, others: ["山.md": ["船の夏"]]),
                       ["夏 船.md", "夏 船出.md", "旅/夏の船.md", "船と夏.md", "船/夏.md", "山.md"])
        XCTAssertEqual(CommandFilter("船夏").notes(notes), [])
        XCTAssertEqual(CommandFilter("").notes(notes), notes)
        for question in ["tag:#海 船", "\"夏 船\" 海", "海 -船", "海 OR 船", "海"] {
            XCTAssertFalse(CommandFilter(question).isSeveralWords, question)
        }
        func hit(_ path: String) -> Hit {
            Hit(path: path, snippet: "文", lead: "文", name: "", tail: "", matchStart: nil, matchEnd: nil, matchText: nil)
        }
        let page = [hit("本文.md"), hit("船と夏.md")]
        let joined = Hit.joined(named: ["夏 船.md", "船と夏.md"], page: page, first: true)
        XCTAssertEqual(joined.map(\.path), ["夏 船.md", "船と夏.md", "本文.md"])
        XCTAssertEqual(joined.map(\.snippet), ["", "文", "文"])
        XCTAssertEqual(Hit.joined(named: ["船と夏.md"], page: page, first: false).map(\.path), ["本文.md"])
        XCTAssertEqual(Hit.joined(named: [], page: page, first: false).map(\.path), ["本文.md", "船と夏.md"])
    }

    private func parsed(_ source: String) async throws -> Markdown {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        var markdown = try await Core(root: root, external: false).get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        markdown.toUTF16(in: source)
        return markdown
    }
    /// Paints the live preview with ready pictures, as the editors do.
    @MainActor private func paintLive(_ storage: NSTextStorage, _ markdown: Markdown, _ selection: NSRange?, width: CGFloat = 600) {
        let text = storage.mutableString
        let reveal = selection.map { LiveReveal($0, in: text, of: markdown) } ?? .nothing
        let picture = NotePicture(image: UIImage(), size: CGSize(width: 40, height: 100), room: 600, whole: true)
        let formula = FormulaPicture(image: UIImage(), size: CGSize(width: 30, height: 20), depth: 4, whole: 30, room: 600)
        _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: false,
                                   live: reveal, width: width, formula: { _, _, _ in formula },
                                   picture: { link, _ in link.target.contains("ない") ? NotePicture.State.unreadable : .drawn(picture) },
                                   note: { $0.target == "旅" ? NoteEmbed(target: "旅", path: "旅.md", text: "朝の船\n", truncated: false) : nil })
    }

    @MainActor
    func testLivePreviewDrawsTheBlocksThatTheCaretDoesNotTouch() async throws {
        let source = "前\n\n| 名前 | 数 |\n|:--|--:|\n| a | 1000 |\n\n文 $x$ と ![[海.png]] です\n\n$$\ny\n$$\n\n![[海.png|40]]\n\n"
            + "![[旅|船旅]]\n\n![[ない.png]] ![[山]]\n\n注[^1]\n\n[^1]: 脚注\n"
        let markdown = try await parsed(source), storage = NSTextStorage(string: source), text = source as NSString
        func place(_ part: String) -> Int { text.range(of: part).location }
        let table = "| 名前", formula = "$x$", inline = "![[海.png]]", lines = "$$\ny", picture = "![[海.png|40]]", note = "![[旅"
        let all = [table, formula, inline, lines, picture, note]
        func drawn(_ selection: NSRange?) -> [String] {
            paintLive(storage, markdown, selection)
            XCTAssertEqual(storage.string, source)
            return all.filter { storage.attribute(.folded, at: place($0), effectiveRange: nil) != nil }
        }
        func at(_ caret: Int) -> [String] { drawn(NSRange(location: caret, length: 0)) }
        func seen(_ part: String) -> Bool {
            (storage.attribute(.foregroundColor, at: place(part), effectiveRange: nil) as? UIColor)?.cgColor.alpha != 0
        }
        XCTAssertEqual(drawn(nil), all)
        // The name of what cannot be shown stands for it, and a picture that is not there says so.
        XCTAssertNil(storage.attribute(.folded, at: place("![[ない"), effectiveRange: nil))
        for part in ["ない.png", "山]]", "名前", "1000"] { XCTAssertTrue(seen(part), part) }
        for part in [table, formula, inline, "y\n$$", picture, note, "[^1]", "![[ない", "![[山]]"] { XCTAssertFalse(seen(part), part) }
        let told = storage.attribute(.drawing, at: NSMaxRange(text.range(of: "ない.png")), effectiveRange: nil) as? LineDrawing
        XCTAssertEqual(told?.pieces.first?.text.string, " " + tr("Image not found."))
        XCTAssertNil(storage.attribute(.drawing, at: NSMaxRange(text.range(of: "山", options: .backwards)), effectiveRange: nil))
        XCTAssertNotNil(storage.attribute(.baselineOffset, at: place("1]"), effectiveRange: nil))
        XCTAssertEqual(at(place("前")), all)
        func without(_ part: String) -> [String] { all.filter { $0 != part } }
        // The caret opens a block from everywhere on its lines, and one between words only when it touches it.
        XCTAssertEqual(at(place("1000")), without(table))
        XCTAssertTrue(seen(table))
        XCTAssertEqual(at(place("|:--")), without(table))
        XCTAssertEqual(at(place("文")), all)
        XCTAssertEqual(at(place(formula)), without(formula))
        XCTAssertEqual(at(place(formula) + 3), without(formula))
        XCTAssertEqual(at(place(" です")), without(inline))
        XCTAssertEqual(at(place("y\n")), without(lines))
        XCTAssertEqual(at(place("40]]")), without(picture))
        XCTAssertEqual(at(place("船旅")), without(note))
        XCTAssertEqual(drawn(NSRange(location: 0, length: text.length)), [])
        _ = at(place("注"))
        XCTAssertTrue(seen("[^1]"))
        _ = at(place("ない.png"))
        for part in ["![[ない", "ない.png"] { XCTAssertTrue(seen(part), part) }
        // Nothing is painted again for a step that changes nothing.
        func reveal(_ caret: Int) -> LiveReveal { LiveReveal(NSRange(location: caret, length: 0), in: text, of: markdown) }
        XCTAssertEqual(reveal(place("文")), reveal(place("文") + 1))
        XCTAssertNotEqual(reveal(place("文")), reveal(place(formula)))
        // A table is measured again only when something about it changes.
        func block() -> FoldedBlock? { storage.attribute(.folded, at: place(table), effectiveRange: nil) as? FoldedBlock }
        paintLive(storage, markdown, nil)
        let first = try XCTUnwrap(block())
        paintLive(storage, markdown, NSRange(location: 0, length: 0))
        XCTAssertTrue(block() === first)
        paintLive(storage, markdown, nil, width: 500)
        XCTAssertFalse(block() === first)
        // The last line of a text keeps its height, since the empty line after it looks like it.
        let end = "式\n\n$$\ny\n$$\n", tail = NSTextStorage(string: end)
        let ending = try await parsed(end)
        paintLive(tail, ending, NSRange(location: tail.length, length: 0))
        XCTAssertNotNil(tail.attribute(.folded, at: 3, effectiveRange: nil))
        XCTAssertEqual((tail.attribute(.font, at: tail.length - 1, effectiveRange: nil) as? UIFont)?.pointSize, NoteTypography().font.pointSize)
        XCTAssertEqual((tail.attribute(.paragraphStyle, at: tail.length - 1, effectiveRange: nil) as? NSParagraphStyle)?.maximumLineHeight, 0)
    }

    @MainActor
    func testATapOnADrawnBlockGoesToTheEndOfItsSource() async throws {
        let long = String(repeating: "潮だまり", count: 30)
        let source = "| 名前 | 数 |\n|:--|--:|\n| a | 1000 |\n\n文 $x$ と ![[海.png]] です\n\n![[海.png|40]]\n\n![[旅]]\n\n"
            + "| 場所 | メモ |\n|--|--|\n| 浜 | \(long)[[海]] |\n\n後\n"
        let page = LongPage(source), markdown = try await parsed(source), text = source as NSString
        paintLive(page.text, markdown, nil, width: 290)
        let layout = try XCTUnwrap(page.textLayoutManager)
        layout.ensureLayout(for: layout.documentRange)
        func place(_ part: String) -> Int { text.range(of: part).location }
        func end(_ part: String) -> Int { NSMaxRange(text.range(of: part)) }
        func tap(_ part: String, x: CGFloat, down: CGFloat? = nil) throws -> BlockHit? {
            let line = try XCTUnwrap(page.place(of: place(part)))
            return page.block(at: CGPoint(x: x, y: line.top + (down ?? line.height / 2)))
        }
        let small = try XCTUnwrap(page.text.attribute(.folded, at: 0, effectiveRange: nil) as? FoldedBlock)
        XCTAssertEqual(small.columns.count, 2)
        XCTAssertEqual(try tap("| a", x: 12)?.place, end("| a"))
        XCTAssertEqual(try tap("| a", x: small.columns[1] + 9)?.place, end("1000"))
        XCTAssertEqual(try tap("| 名前", x: 280)?.place, end("数"))
        let row = try XCTUnwrap(try tap("| a", x: 12)), top = try XCTUnwrap(page.place(of: place("| a"))).top
        XCTAssertTrue(row.table)
        XCTAssertNil(row.index)
        XCTAssertEqual(row.below, top, accuracy: 1)
        // Between words, only the place of the picture belongs to it.
        let hits = Set(try stride(from: 5, to: 290, by: 5).compactMap { try tap("文 $x$", x: CGFloat($0))?.place })
        XCTAssertEqual(hits, [end("$x$"), end("![[海.png]]")])
        XCTAssertNil(try tap("後", x: 10))
        // Something high makes way for a line at the finger.
        let picture = try XCTUnwrap(try tap("![[海.png|40]]", x: 20, down: 70))
        XCTAssertEqual(picture.place, end("![[海.png|40]]"))
        XCTAssertFalse(picture.table)
        let line = try XCTUnwrap(page.place(of: place("![[海.png|40]]")))
        XCTAssertGreaterThan(line.height, 95)
        XCTAssertGreaterThan(picture.below, line.top + 40)
        XCTAssertLessThan(picture.below, line.top + 70)
        XCTAssertEqual(try tap("![[旅]]", x: 30)?.place, end("![[旅]]"))
        // A wide table wraps its columns, and still knows the letter under the finger.
        let start = place("| 浜")
        let wide = try XCTUnwrap(page.text.attribute(.folded, at: start, effectiveRange: nil) as? FoldedBlock)
        let drawing = try XCTUnwrap(page.text.attribute(.drawing, at: start, effectiveRange: nil) as? LineDrawing)
        XCTAssertLessThanOrEqual(drawing.size.width, 290)
        XCTAssertGreaterThan(drawing.size.height, 60)
        XCTAssertEqual(drawing.pieces.last?.text.string, long + "[[海]]")
        let cell = try XCTUnwrap(try tap("| 浜", x: 5 + wide.columns[1] + 14, down: 12))
        XCTAssertEqual(cell.place, end("[[海]]"))
        XCTAssertEqual(cell.index, place(long))
        XCTAssertEqual(try tap("| 浜", x: 12)?.place, end("| 浜"))
        XCTAssertEqual(page.text.string, source)
    }

    @MainActor
    func testTheWidestColumnsWrapFirstAndALongNoteDrawsWholeBlocks() throws {
        XCTAssertEqual(ReadingLayout.share([80, 120], in: 300), [80, 120])
        let widths = ReadingLayout.share([80, 500, 300], in: 400)
        XCTAssertEqual(widths[0], 80)
        XCTAssertEqual(widths[1], widths[2])
        XCTAssertLessThanOrEqual(widths.reduce(0, +), 400)
        XCTAssertEqual(ReadingLayout.share([CGFloat](repeating: 200, count: 10), in: 300), [CGFloat](repeating: 64, count: 10))

        let picture = "![[a.png]]\n", source = String(repeating: "一\n", count: 20_000) + String(repeating: picture, count: 70) + "| a |\n|--|\n| b |\n"
        let text = source as NSString, table = text.range(of: "| a |\n|--|\n| b |")
        var markdown = Markdown()
        markdown.links = (0..<70).map { NoteLink(target: "a.png", start: 40_000 + $0 * 11, end: 40_010 + $0 * 11) }
        func cell(_ part: String) -> NoteTable.Cell {
            let place = text.range(of: part)
            return NoteTable.Cell(text: part, start: place.location, end: NSMaxRange(place))
        }
        markdown.tables = [NoteTable(start: table.location, end: NSMaxRange(table), align: ["left"], rows: [[cell(" a ")], [cell(" b ")]])]
        markdown.findBlocks(in: text)
        // No more pictures than in the reading view.
        XCTAssertEqual(markdown.blocks.count, 61)
        XCTAssertEqual(markdown.drawable(in: NSRange(location: 40_005, length: 30)).map(\.start), [40_011, 40_022])
        XCTAssertEqual(markdown.drawable(in: NSRange(location: 0, length: 30_000)), [])
        let cut = NSRange(location: table.location + 8, length: 2)
        XCTAssertEqual(markdown.whole(cut, in: text), NSRange(location: table.location, length: table.length + 1))
        XCTAssertEqual(markdown.whole(NSRange(location: 10, length: 20), in: text), NSRange(location: 10, length: 20))
        // A table that is too large stays as it is written.
        markdown.links = []
        markdown.tables[0].rows = [[NoteTable.Cell]](repeating: [cell(" a ")], count: 3001)
        markdown.findBlocks(in: text)
        XCTAssertEqual(markdown.blocks, [])
    }

    @MainActor
    func testATableShowsLooksAndLinksOfItsPartsOnly() async throws {
        let source = "| **太い**字 | [[海\\|波]]の音 |\n|--|--|\n| a\\|b | [w](https://example.com)と |\n"
        let markdown = try await parsed(source), text = source as NSString
        for reading in [true, false] {
            let storage = NSTextStorage(string: source)
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: reading,
                                       live: reading ? nil : .nothing, width: 600)
            XCTAssertEqual(storage.string, source)
            func colour(_ part: String) -> UIColor? {
                storage.attribute(.foregroundColor, at: text.range(of: part).location, effectiveRange: nil) as? UIColor
            }
            for part in ["**太い", "[[海", "\\|b", "[w]", "](https"] { XCTAssertEqual(colour(part)?.cgColor.alpha, 0, part) }
            for part in ["波", "w]"] { XCTAssertEqual(colour(part), Look.jade, part) }
            for part in ["太い", "字", "の音", "|b", "と |"] { XCTAssertEqual(colour(part), Look.text, part) }
        }
    }

    @MainActor
    func testLivePreviewGetsTheTextOfOtherNotes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let core = Core(root: root, external: false), book = EmbedBook()
        for (path, text) in [("目次.md", "![[旅]]\n"), ("旅.md", "朝の船\n")] {
            try await core.run("save", ["path": path, "text": text, "version": ""])
        }
        try await core.run("index")
        let ready = expectation(description: "notes")
        book.changed = { ready.fulfill() }
        XCTAssertNil(book.preview("旅", path: "目次.md", core: core))
        XCTAssertNil(book.preview("山", path: "目次.md", core: core))
        await fulfillment(of: [ready], timeout: 20)
        XCTAssertEqual(book.preview("旅", path: "目次.md", core: core)?.shown, "朝の船")
        XCTAssertNil(book.preview("山", path: "目次.md", core: core))
        XCTAssertEqual(NoteEmbed.name("![[旅#朝]]"), "旅#朝")
        XCTAssertEqual(NoteEmbed.name("![[旅|船旅]]"), "船旅")
        book.forget()
        XCTAssertNil(book.preview("旅", path: "目次.md", core: core))
    }

    @MainActor
    func testLinksThatLeadNowhereLookDifferentUntilTheirNoteIsThere() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "海.md", "version": "", "text": "波\n"])
        let source = "[[海]] [[山]]\n"
        desk.ready = true
        desk.note = Note(path: "地図.md", text: "", version: "")
        desk.changed()
        desk.snapshot(source, marked: false)
        func wait(_ missing: Set<String>) async throws {
            let deadline = ContinuousClock.now + .seconds(3)
            while desk.structure.missing != missing && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(desk.structure.missing, missing)
        }
        try await wait(["山"])
        let storage = NSTextStorage(string: source), text = source as NSString
        for reading in [true, false] {
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: desk.structure,
                                       reading: reading, live: reading ? nil : .nothing)
            func value<T>(_ key: NSAttributedString.Key, _ word: String) -> T? {
                storage.attribute(key, at: text.range(of: word).location, effectiveRange: nil) as? T
            }
            let lost: UIColor? = value(.foregroundColor, "山"), found: UIColor? = value(.foregroundColor, "海")
            XCTAssertEqual(lost, Look.muted)
            XCTAssertEqual(found, Look.jade)
            let line: Int? = value(.underlineStyle, "山")
            XCTAssertEqual(line, 1)
        }
        try await desk.core.run("save", ["path": "山.md", "version": "", "text": "峰\n"])
        desk.refreshLibrary()
        try await wait([])
    }

    func testNamesHaveNoEndingAndObjectionsComeInWords() {
        let deep = VaultEntry(file: "旅/讃岐.md"), top = VaultEntry(file: "日記.md")
        XCTAssertEqual(deep.kind, .note)
        XCTAssertEqual(deep.shown, "旅/讃岐")
        XCTAssertEqual(deep.hint, "旅/讃岐")
        XCTAssertEqual(top.hint, "")
        XCTAssertEqual(VaultEntry(file: "添付/海.png").shown, "添付/海.png")
        XCTAssertEqual(Markdown.shownTarget("./仕事/記録.md#議題"), "仕事/記録#議題")
        XCTAssertEqual(Markdown.shownTarget("v1.2 リリース"), "v1.2 リリース")
        let action = FileAction.newNote("")
        XCTAssertTrue(action.objection(to: "a/b").contains("/"))
        XCTAssertFalse(action.objection(to: ".a").isEmpty)
        for name in ["", " ", "旅"] { XCTAssertEqual(action.objection(to: name), "") }
        XCTAssertEqual(FileAction.rename(deep).origin, "旅/讃岐.md")
        XCTAssertEqual(FileAction.duplicate(deep).origin, "")
        XCTAssertEqual(LinkCandidate(newNote: "新しい旅 ")?.insert, "新しい旅")
        XCTAssertNil(LinkCandidate(newNote: "#見出し"))
        XCTAssertNil(LinkCandidate(newNote: " "))
    }

    func testADeletionTellsWhatLinksToTheNote() {
        func words(_ links: Int, synced: Bool = false) -> [String] {
            PendingDeletion(entry: VaultEntry(file: "海.md"), version: "1", links: links, vault: UUID(), session: UUID(), document: 1)
                .consequences(synced: synced).components(separatedBy: "\n")
        }
        let back = tr("“Restore Deleted Notes” brings it back.")
        XCTAssertEqual(words(0), [back])
        XCTAssertEqual(words(1), [tr("1 note links to it."), back])
        XCTAssertEqual(words(3, synced: true), [tr("{0} notes link to it.", 3), tr("This note will also be deleted on synced devices."), back])
    }

    func testASharedPageBecomesALink() throws {
        let page = try XCTUnwrap(URL(string: "https://example.com/a(b)"))
        XCTAssertEqual(SharedInbox.body(title: nil, address: page, text: "[速報] 会議"),
                       "[\\[速報\\] 会議](<https://example.com/a(b)>)")
        XCTAssertEqual(SharedInbox.body(title: "題名", address: page, text: "題名"), "[題名](<https://example.com/a(b)>)")
        XCTAssertEqual(SharedInbox.body(title: "題名", address: page, text: "引用した文"),
                       "[題名](<https://example.com/a(b)>)\n\n引用した文")
        XCTAssertEqual(SharedInbox.body(title: nil, address: page, text: page.absoluteString), page.absoluteString)
        XCTAssertEqual(SharedInbox.body(title: "題名", address: nil, text: "一行目\r\n二行目 "), "題名\n\n一行目\n二行目")
        XCTAssertEqual(SharedInbox.body(title: nil, address: nil, text: nil), "")
        XCTAssertEqual(QuickEntry(url: QuickEntry.daily.url), .daily)
        XCTAssertNil(QuickEntry(url: page))
    }

    func testTheSharedColoursAreReadableOnBothPages() {
        func light(_ colour: UIColor, _ style: UIUserInterfaceStyle) -> CGFloat {
            var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0
            colour.resolvedColor(with: UITraitCollection(userInterfaceStyle: style)).getRed(&red, green: &green, blue: &blue, alpha: nil)
            let linear = [red, green, blue].map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
            return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
        }
        func contrast(_ one: UIColor, _ other: UIColor, _ style: UIUserInterfaceStyle) -> CGFloat {
            let found = [light(one, style), light(other, style)].sorted()
            return (found[1] + 0.05) / (found[0] + 0.05)
        }
        for style in [UIUserInterfaceStyle.light, .dark] {
            for page in [UIColor.systemBackground, .secondarySystemBackground, Look.page, Look.panel] {
                for text in [Look.text, Look.jade, Look.muted, Look.danger, Look.warning] {
                    XCTAssertGreaterThanOrEqual(contrast(text, page, style), 4.5)
                }
            }
            XCTAssertGreaterThanOrEqual(contrast(Look.ink, Look.fill, style), 4.5)
        }
    }

    @MainActor
    func testReadingViewColoursCode() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = "```js\nlet x = 'a' // 注\n```\n"
        var markdown = try await Core(root: root, external: false).get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        markdown.toUTF16(in: source)
        let storage = NSTextStorage(string: source)
        let all = NSRange(location: 0, length: storage.length)
        func colour(_ part: String) -> UIColor? {
            storage.attribute(.foregroundColor, at: (source as NSString).range(of: part).location, effectiveRange: nil) as? UIColor
        }
        _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: true, width: 600)
        for (part, kind) in [("let", "code-keyword"), ("'a'", "code-string"), ("// 注", "code-comment")] {
            XCTAssertEqual(colour(part), CodeColors.all[kind])
        }
        XCTAssertEqual(colour("x ="), Look.text)
        _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: false, width: 600)
        XCTAssertEqual(colour("let"), Look.text)
    }

    @MainActor
    func testNoteBecomesPdf() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let core = Core(root: root, external: false)
        let made = try PdfFile.make(core, path: "", text: "# 旅の記録\n\n本文 $x^2$ 漢字\n\n![[ない.png]]\n", typography: NoteTypography())
        XCTAssertEqual(made.name, "旅の記録.pdf")
        XCTAssertEqual(made.pages, 1)
        XCTAssertEqual(made.missing, ["ない.png"])
        XCTAssertEqual(made.unknown, "")
        let document = try XCTUnwrap(PDFDocument(url: made.url))
        XCTAssertTrue(document.string?.contains("旅の記録") == true && document.string?.contains("漢字") == true)
        let pixel = try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="))
        XCTAssertNotNil(PdfFile.png(pixel))
        XCTAssertNil(PdfFile.png(Data("x".utf8)))
    }

    func testASharedPictureKeepsItsSizeUpToTheLimit() throws {
        // Grain, because an even colour needs hardly any bytes.
        let width = 3000, height = 40
        var state: UInt32 = 7
        let grain = Data((0..<width * height).map { _ -> UInt8 in
            state = state &* 1_664_525 &+ 1_013_904_223
            return UInt8(state >> 24)
        })
        let provider = try XCTUnwrap(CGDataProvider(data: grain as CFData))
        let image = try XCTUnwrap(CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: width,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.none.rawValue),
            provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent))
        let drawn = NSMutableData()
        let target = try XCTUnwrap(CGImageDestinationCreateWithData(drawn, "public.tiff" as CFString, 1, nil))
        CGImageDestinationAddImage(target, image, nil)
        XCTAssertTrue(CGImageDestinationFinalize(target))
        func longest(_ png: Data) throws -> Int {
            XCTAssertEqual(AttachmentSource.kind(of: png), "png")
            let source = try XCTUnwrap(CGImageSourceCreateWithData(png as CFData, nil))
            return try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil)).width
        }
        let whole = try XCTUnwrap(PdfFile.png(drawn as Data, within: AttachmentSource.largest))
        XCTAssertEqual(try longest(whole), width)
        let limit = whole.count / 2, smaller = try XCTUnwrap(PdfFile.png(drawn as Data, within: limit))
        XCTAssertLessThanOrEqual(smaller.count, limit)
        let side = try longest(smaller)
        XCTAssertTrue(side > 1000 && side < width, String(side))
        // A page of a PDF needs no more than this.
        XCTAssertEqual(try longest(try XCTUnwrap(PdfFile.png(drawn as Data))), 2400)
    }

    @MainActor
    func testReadingViewDrawsFormulasAndCallouts() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = "式 $x^2$ と $\\no$\n\n> [!warning] 注意\n> 本文\n\n$$\n\\frac{1}{2}\n$$\n"
        let core = Core(root: root, external: false)
        var markdown = try await core.get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        markdown.toUTF16(in: source)
        let storage = NSTextStorage(string: source), text = source as NSString
        let all = NSRange(location: 0, length: storage.length)
        let book = FormulaBook()
        func paint() {
            _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: true, width: 600) {
                book.picture($0, size: $1, room: $2, core: core)
            }
        }
        let ready = expectation(description: "formulas")
        book.changed = { ready.fulfill() }
        paint()
        await fulfillment(of: [ready], timeout: 20)
        paint()
        XCTAssertEqual(storage.string, source)
        let inline = try XCTUnwrap(storage.attribute(.formula, at: text.range(of: "$x").location, effectiveRange: nil) as? PlacedFormula)
        XCTAssertGreaterThan(inline.picture.size.height, 8)
        XCTAssertNil(storage.attribute(.formula, at: text.range(of: "$\\no").location, effectiveRange: nil))
        XCTAssertNotNil(storage.attribute(.formula, at: text.range(of: "$$").location, effectiveRange: nil))
        let shown = try XCTUnwrap(GlyphParagraphs().textContentStorage(content(storage), textParagraphWith: text.paragraphRange(for: NSRange(location: 0, length: 0))))
        XCTAssertNotNil(shown.attributedString.attribute(.attachment, at: text.range(of: "$x").location, effectiveRange: nil))
        let title = text.range(of: "注意").location
        XCTAssertEqual((storage.attribute(.callout, at: title, effectiveRange: nil) as? CalloutMarks)?.kinds, ["callout-orange"])
        XCTAssertEqual(storage.attribute(.foregroundColor, at: title, effectiveRange: nil) as? UIColor, CodeColors.all["code-number"])
        XCTAssertEqual(storage.attribute(.foregroundColor, at: text.range(of: "本文").location, effectiveRange: nil) as? UIColor, Look.text)

        // A note and another one in it have different room for the same long formula, and each keeps its picture.
        let long = NoteFormula(start: 0, end: 1, display: false, alone: false, heading: 0,
                               tex: (0..<40).map { "x_{\($0)}" }.joined(separator: " + "))
        func picture(_ room: CGFloat) -> FormulaPicture? { book.picture(long, size: 17, room: room, core: core) }
        let both = expectation(description: "both rooms")
        book.changed = { both.fulfill() }
        XCTAssertNil(picture(300))
        XCTAssertNil(picture(260))
        await fulfillment(of: [both], timeout: 20)
        XCTAssertEqual(picture(300)?.breaks, true)
        XCTAssertEqual(picture(260)?.breaks, true)
        XCTAssertNotNil(picture(300))
    }

    @MainActor
    func testReadingViewDrawsPicturesUprightAndNamesTheUnreadableOnes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let core = Core(root: root, external: false)
        // Wider than high in the file, and taken with the device on its side.
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let photo = UIGraphicsImageRenderer(size: CGSize(width: 1600, height: 800), format: format).image { page in
            UIColor.systemBlue.setFill()
            page.fill(CGRect(x: 0, y: 0, width: 1600, height: 800))
        }
        let bytes = NSMutableData()
        let target = try XCTUnwrap(CGImageDestinationCreateWithData(bytes, "public.jpeg" as CFString, 1, nil))
        CGImageDestinationAddImage(target, try XCTUnwrap(photo.cgImage), [kCGImagePropertyOrientation: 6] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(target))
        try await core.run("attach", ["path": "添付/写真.jpg", "base64": (bytes as Data).base64EncodedString()])

        let source = "![[写真.jpg|海辺]]\n\n![](添付/ない.png) と [[写真.jpg]]\n\n![](https://example.com/a.png)\n"
        var markdown = try await core.get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        markdown.toUTF16(in: source)
        let storage = NSTextStorage(string: source), text = source as NSString
        XCTAssertEqual(markdown.pictures(in: text).count, 2)
        let book = PictureBook()
        func paint(_ width: CGFloat) {
            _ = NoteTypography().apply(to: storage, in: NSRange(location: 0, length: storage.length), markdown: markdown, reading: true,
                                       width: width, picture: { book.picture($0.target, room: $1, core: core) })
        }
        paint(200)
        let deadline = ContinuousClock.now + .seconds(20)
        while book.picture("./添付/ない.png", room: 200, core: core) == nil && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        paint(200)
        XCTAssertEqual(storage.string, source)
        let placed = try XCTUnwrap(storage.attribute(.picture, at: 0, effectiveRange: nil) as? PlacedPicture)
        XCTAssertEqual(placed.label, "海辺")
        XCTAssertEqual(placed.picture.size, CGSize(width: 200, height: 400))
        XCTAssertFalse(placed.picture.fits(300))
        XCTAssertTrue(placed.picture.fits(120))
        let shown = try XCTUnwrap(GlyphParagraphs().textContentStorage(content(storage), textParagraphWith: text.paragraphRange(for: NSRange(location: 0, length: 0))))
        let attachment = try XCTUnwrap(shown.attributedString.attribute(.attachment, at: 0, effectiveRange: nil) as? NSTextAttachment)
        XCTAssertEqual(attachment.bounds.size, CGSize(width: 200, height: 400))
        XCTAssertEqual(attachment.accessibilityLabel, "海辺")
        // Only the name of a file that is not there stays on the page.
        func alpha(_ part: String) -> CGFloat? {
            (storage.attribute(.foregroundColor, at: text.range(of: part).location, effectiveRange: nil) as? UIColor)?.cgColor.alpha
        }
        XCTAssertEqual(alpha("ない.png"), 1)
        XCTAssertEqual(alpha("添付/ない"), 0)
        XCTAssertNil(storage.attribute(.picture, at: text.range(of: "![](添付").location, effectiveRange: nil))
        XCTAssertNil(storage.attribute(.picture, at: text.range(of: "![](https").location, effectiveRange: nil))
        XCTAssertEqual(alpha("a.png"), 1)
        XCTAssertEqual(alpha("https"), 0)
    }

    func testAPictureIsNamedByItsWordsOrItsFile() {
        func name(_ raw: String) -> [String] {
            let found = Markdown.pictureName(raw as NSString)
            return [(raw as NSString).substring(with: found.file), found.label]
        }
        XCTAssertEqual(name("![[添付/海.png]]"), ["海.png", "海.png"])
        XCTAssertEqual(name("![[海.png|200]]"), ["海.png", "海.png"])
        XCTAssertEqual(name("![[海.png|夏の海|200x100]]"), ["海.png", "夏の海"])
        XCTAssertEqual(name("![夏の海](<添付/海 2.png>)"), ["海 2.png", "夏の海"])
        XCTAssertEqual(name("![](a%20b.png#x)"), ["a%20b.png", "a b.png"])
    }

    @MainActor
    func testAPictureTakesTheWidthThatTheNoteGives() throws {
        func width(_ raw: String) -> CGFloat? { Markdown.pictureWidth(raw as NSString) }
        XCTAssertEqual(width("![[海.png|200]]"), 200)
        XCTAssertEqual(width("![[添付/海.png|夏の海|320x100]]"), 320)
        for raw in ["![[海.png]]", "![[海.png|夏 2026]]", "![[海.png|0]]", "![[海.png|x]]", "![200](海.png)"] { XCTAssertNil(width(raw), raw) }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let small = UIGraphicsImageRenderer(size: CGSize(width: 100, height: 50), format: format).image { page in
            UIColor.systemBlue.setFill()
            page.fill(CGRect(x: 0, y: 0, width: 100, height: 50))
        }
        let picture = try XCTUnwrap(NotePicture.decode(try XCTUnwrap(small.pngData()), room: 200))
        XCTAssertEqual(PlacedPicture(picture, room: 200, exact: true, label: "").attachment.bounds.size, CGSize(width: 200, height: 100))
        XCTAssertEqual(PlacedPicture(picture, room: 200, exact: false, label: "").attachment.bounds.size, CGSize(width: 100, height: 50))
        XCTAssertEqual(PlacedPicture(picture, room: 40, exact: true, label: "").attachment.bounds.size, CGSize(width: 40, height: 20))
    }

    private func content(_ storage: NSTextStorage) -> NSTextContentStorage {
        let result = NSTextContentStorage()
        result.textStorage = storage
        return result
    }

    @MainActor
    func testReadingViewLinesUpTablesAndKeepsTheSource() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = "- 項目\n  - [x] 済み\n\n| 名前 | 数 |\n|:--|--:|\n| **長い名前** | 1 |\n| a | 1000 |\n\n---\n\n本文[^1]\n"
        var markdown = try await Core(root: root, external: false).get(Markdown.self, "parse", ["text": source, "path": "表.md"])
        markdown.toUTF16(in: source)
        let text = source as NSString
        let table = try XCTUnwrap(markdown.tables.first)
        XCTAssertEqual(table.align, ["left", "right"])
        XCTAssertEqual(table.start, text.range(of: "| 名前").location)
        XCTAssertEqual(table.rows.map { $0.map(\.text) }, [["名前", "数"], ["長い名前", "1"], ["a", "1000"]])
        let storage = NSTextStorage(string: source)
        let all = NSRange(location: 0, length: storage.length)
        _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: true, width: 600)
        XCTAssertEqual(storage.string, source)
        func value<T>(_ key: NSAttributedString.Key, _ part: String, offset: Int = 0) throws -> T {
            try XCTUnwrap(storage.attribute(key, at: text.range(of: part).location + offset, effectiveRange: nil) as? T)
        }
        XCTAssertEqual(try value(.glyph, "- 項目"), "•")
        XCTAssertEqual(try value(.glyph, "[x]"), "☑")
        let outer: NSParagraphStyle = try value(.paragraphStyle, "- 項目")
        let nested: NSParagraphStyle = try value(.paragraphStyle, "  - [x]")
        XCTAssertGreaterThan(nested.headIndent, outer.headIndent)
        let bar: UIColor = try value(.foregroundColor, "| 名前")
        XCTAssertEqual(bar.cgColor.alpha, 0)
        let gap: CGFloat = try value(.kern, " 1 |")
        XCTAssertGreaterThan(gap, 0)
        // Every row has the same lines around its cells, and only the last one has a line below.
        let rows: [RowLines] = try ["| 名前", "| **長", "| a"].map { try value(.tableRow, $0) }
        XCTAssertEqual(rows.map(\.heading), [true, false, false])
        XCTAssertEqual(rows.map(\.last), [false, false, true])
        XCTAssertEqual(rows[0].edges.count, 3)
        XCTAssertEqual(rows[0].edges, rows[2].edges)
        XCTAssertNil(storage.attribute(.tableRow, at: text.range(of: "|:--").location, effectiveRange: nil))
        _ = NoteTypography().apply(to: storage, in: all, markdown: markdown, reading: false, width: 600)
        XCTAssertNil(storage.attribute(.glyph, at: 0, effectiveRange: nil))
    }

    @MainActor
    func testFolderOperationsPreserveOpenNotesAndPositions() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.apply(.newFolder(""), to: "旅")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.treeRows, [VaultEntry(path: "旅", kind: .folder)])
        let create = FileAction.newNote("旅")
        XCTAssertNil(create.destination(folder: create.folder, name: "../a"))
        let path = try XCTUnwrap(create.destination(folder: create.folder, name: "朝"))
        desk.apply(create, to: path)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.path, "旅/朝.md")
        XCTAssertEqual(desk.note.text, "")
        let item = VaultDrag(session: desk.syncID, path: path)
        XCTAssertEqual(VaultDrag.source([item], in: desk)?.path, path)
        XCTAssertEqual(VaultDrag.source([item], in: desk)?.link, "[[./旅/朝]]")
        XCTAssertEqual(VaultEntry(path: "添付/画像.png", kind: .attachment).link, "![[添付/画像.png]]")
        XCTAssertNil(VaultDrag.source([item, item], in: desk))
        XCTAssertNil(VaultDrag.source([VaultDrag(session: UUID(), path: path)], in: desk))
        desk.setBookmark(path, enabled: true)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.bookmarks, [path])
        desk.changed()
        desk.snapshot("朝🌅の記録", marked: false)
        desk.selection = NSRange(location: 1, length: 2)
        desk.scroll = 82
        desk.apply(.duplicate(VaultEntry(path: path, kind: .note)), to: "旅/夕.md")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.text, "朝🌅の記録")
        desk.toggleFolder("旅")
        XCTAssertEqual(desk.treeRows.map(\.path), ["旅"])
        desk.apply(.move(VaultEntry(path: "旅", kind: .folder)), to: "日記")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(desk.note.path, "日記/夕.md")
        XCTAssertEqual(desk.tabs, ["日記/朝.md", "日記/夕.md"])
        XCTAssertEqual(desk.bookmarks, ["日記/朝.md"])
        XCTAssertEqual(desk.stack.last?.position.path, "日記/朝.md")
        XCTAssertEqual(desk.treeRows.count, 3)
        desk.cycleTab(-1)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "日記/朝.md")
        XCTAssertEqual(desk.selection, NSRange(location: 1, length: 2))
        XCTAssertEqual(desk.scroll, 82)
        desk.closeTab("日記/朝.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "日記/夕.md")
        let morning = VaultEntry(path: "日記/朝.md", kind: .note)
        desk.requestDeletion(morning)
        try await waitForDesk(desk)
        let request = try XCTUnwrap(desk.deletion)
        let file = root.appendingPathComponent(morning.path)
        try "外部で編集".write(to: file, atomically: true, encoding: .utf8)
        desk.remove(request)
        try await waitForDesk(desk)
        XCTAssertFalse(desk.problem.isEmpty)
        XCTAssertEqual(try String(contentsOf: file, encoding: .utf8), "外部で編集")
        desk.problem = ""
        try await confirmDeletion(desk, morning)
        try await waitForDesk(desk, inventory: true)
        XCTAssertTrue(desk.bookmarks.isEmpty)
        XCTAssertEqual(desk.note.path, "日記/夕.md")
        try await confirmDeletion(desk)
        try await waitForDesk(desk, inventory: true)
        try await confirmDeletion(desk, VaultEntry(path: "日記", kind: .folder))
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertTrue(desk.treeRows.isEmpty)
        XCTAssertTrue(desk.tabs.isEmpty)
    }

    @MainActor
    func testTheListIsSortedAndRemembersItsOrder() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("createFolder", ["path": "旅"])
        for (name, age) in [("第10回.md", 30.0), ("第2回.md", 20.0), ("第1回.md", 10.0)] {
            try await desk.core.run("save", ["path": name, "text": name, "version": ""])
            try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSinceNow: -age * 60)],
                                                  ofItemAtPath: root.appendingPathComponent(name).path)
        }
        desk.ready = true
        desk.refreshLibrary()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.treeRows.map(\.path), ["旅", "第1回.md", "第2回.md", "第10回.md"])
        desk.sortList(by: .nameDescending)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.treeRows.map(\.path), ["旅", "第10回.md", "第2回.md", "第1回.md"])
        XCTAssertEqual(defaults.string(forKey: "sort." + root.path), "nameDescending")
        desk.sortList(by: .changed)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.treeRows.map(\.path), ["旅", "第1回.md", "第2回.md", "第10回.md"])
        var tree = desk.tree
        tree.addNote("第5回.md", sort: .changed)
        XCTAssertEqual(tree.rows(collapsed: []).map(\.path)[1], "第5回.md")
        tree = VaultTree(folders: ["旅"], files: ["第1回.md", "第10回.md"], sources: ["a.html"])
        tree.addNote("第5回.md")
        tree.addNote("第11回.md")
        XCTAssertEqual(tree.rows(collapsed: []).map(\.path), ["旅", "第1回.md", "第5回.md", "第10回.md", "第11回.md", "a.html"])
    }

    @MainActor
    func testTabsKeepTheirPlacesAndTheWayForwardReturns() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        for name in ["a.md", "b.md", "c.md", "d.md"] {
            try await desk.core.run("save", ["path": name, "text": name, "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        XCTAssertEqual(desk.tabs, ["a.md", "b.md", "c.md", "d.md"])
        desk.pinTab("c.md")
        XCTAssertEqual(desk.tabs, ["c.md", "a.md", "b.md", "d.md"])
        XCTAssertFalse(desk.moveTab("d.md", to: "c.md"))
        XCTAssertTrue(desk.moveTab("d.md", to: "a.md"))
        XCTAssertEqual(desk.tabs, ["c.md", "d.md", "a.md", "b.md"])
        XCTAssertNil(desk.neighbour(of: "d.md", -1))
        XCTAssertEqual(desk.neighbour(of: "d.md", 1), "a.md")
        desk.restoreTabs()
        XCTAssertEqual(desk.tabs, ["c.md", "d.md", "a.md", "b.md"])
        XCTAssertEqual(desk.pinned, ["c.md"])

        desk.back()
        try await waitForDesk(desk)
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "b.md")
        XCTAssertEqual(desk.ahead.map(\.position.path), ["d.md", "c.md"])
        desk.forward()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "c.md")
        XCTAssertEqual(desk.stack.last?.position.path, "b.md")
        // Another way from here gives up the one that was ahead.
        desk.go("a.md")
        try await waitForDesk(desk)
        XCTAssertTrue(desk.ahead.isEmpty)
        desk.forward()
        XCTAssertFalse(desk.busy)

        desk.closeOtherTabs("b.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "b.md")
        XCTAssertEqual(desk.tabs, ["c.md", "b.md"])
        desk.reopenTab()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "a.md")
        XCTAssertEqual(desk.tabs, ["c.md", "a.md", "b.md"])
        // A tab with a fixed place has one again.
        desk.closeTab("c.md")
        XCTAssertEqual(desk.pinned, [])
        desk.reopenTab()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "c.md")
        XCTAssertEqual(desk.tabs, ["c.md", "a.md", "b.md"])
        XCTAssertEqual(desk.pinned, ["c.md"])
        desk.go("a.md")
        try await waitForDesk(desk)
        // A note from a list or a link takes the tab of the open one, and the way back returns it.
        desk.closeTab("b.md")
        desk.visit("b.md", inNewTab: false)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.tabs, ["c.md", "b.md"])
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "a.md")
        XCTAssertEqual(desk.tabs, ["c.md", "a.md"])
        desk.visit("b.md", inNewTab: true)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.tabs, ["c.md", "a.md", "b.md"])
    }

    @MainActor
    func testDailyNoteAndTemplateUseTheLocalCalendar() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        let local = DateComponents(year: 2024, month: 2, day: 29, hour: 7, minute: 8)
        let now = try XCTUnwrap(calendar.date(from: local))
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.openDailyNote(now: now)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.path, "2024-02-29.md")
        XCTAssertEqual(desk.note.text, "")
        desk.changed()
        desk.snapshot("記録", marked: false)
        desk.openDailyNote(now: now)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.text, "記録")
        XCTAssertEqual(desk.tabs, ["2024-02-29.md"])

        let name = "Templates/ログ.md"
        try await desk.core.run("save", ["path": name, "version": "", "text": "{{title}} {{date}} {{time}}"])
        let paths = try await desk.core.get([String].self, "templateList")
        XCTAssertEqual(paths, [name])
        // Without a folder for templates, the notes of the vault are not offered in their place.
        XCTAssertTrue(NoteOptions().hasTemplates(paths))
        XCTAssertFalse(NoteOptions().hasTemplates(paths + ["2024-02-29.md"]))
        XCTAssertFalse(NoteOptions().hasTemplates([]))
        XCTAssertTrue(NoteOptions(templateFolder: "定型").hasTemplates([]))
        let editor = InsertRecorder()
        desk.editor = editor
        desk.panel = .templates
        desk.composing = true
        desk.insertTemplate(name, now: now)
        XCTAssertTrue(editor.snippets.isEmpty)
        XCTAssertEqual(desk.panel, .templates)
        desk.composing = false
        desk.problem = ""
        desk.insertTemplate(name, now: now)
        try await waitForDesk(desk)
        XCTAssertEqual(editor.snippets, ["2024-02-29 2024-02-29 07:08"])
        XCTAssertNil(desk.panel)
        // A note that has no name yet leaves the place of the title empty.
        desk.go()
        try await waitForDesk(desk)
        desk.panel = .templates
        desk.insertTemplate(name, now: now)
        try await waitForDesk(desk)
        XCTAssertEqual(editor.snippets.last, " 2024-02-29 07:08")

        try await desk.core.run("createFolder", ["path": "日記"])
        let custom = "定型/朝.md"
        try await desk.core.run("save", ["path": custom, "version": "", "text": "{{date}} {{time}}"])
        let options = NoteOptions(dailyFolder: "日記", dailyTemplate: custom, templateFolder: "定型",
                                  dateFormat: "YYYY/MM/YYYY-MM-DD")
        try await options.save(to: desk.core)
        let stored = try await desk.core.get(NoteOptions.self, "noteOptions")
        XCTAssertEqual(stored, options)
        let templates = try await desk.core.get([String].self, "templateList")
        XCTAssertEqual(templates, [custom])
        desk.openDailyNote(now: now)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.path, "日記/2024/02/2024-02-29.md")
        XCTAssertEqual(desk.note.text, "2024-02-29 07:08")
    }

    @MainActor
    func testTheFirstLineNamesANewNoteWhenItIsFinished() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        let place = "2026-01-02 030405-678.md"
        desk.note = Note(path: place, text: "", version: "")
        desk.ready = true
        func write(_ text: String, finished: Bool) async throws {
            desk.changed()
            desk.snapshot(text, marked: false)
            try await desk.flush(finished: finished)
        }
        try await write("# 買い物", finished: false)
        XCTAssertTrue(desk.dirty)
        XCTAssertEqual(desk.note.path, place)
        XCTAssertEqual(desk.status, "Draft saved")
        let drafts = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(drafts.map(\.text), ["# 買い物"])
        let files = try await desk.core.get([String].self, "list")
        XCTAssertEqual(files, [])
        try await write("# 買い物\n", finished: false)
        XCTAssertFalse(desk.dirty)
        XCTAssertEqual(desk.note.path, "買い物.md")
        XCTAssertEqual(desk.source, "# 買い物\n")
        XCTAssertEqual(desk.tabs, ["買い物.md"])
        // A later first line renames nothing, and leaving a note finishes its line.
        try await write("# 牛乳\n", finished: true)
        XCTAssertEqual(desk.note.path, "買い物.md")
        desk.note = Note(path: place, text: "", version: "")
        try await write("買い物", finished: true)
        XCTAssertEqual(desk.note.path, "買い物 2.md")
    }

    @MainActor
    func testARestoredDraftBecomesANoteAndLeavesTheDrafts() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        for text in ["古い原稿", "新しい原稿"] {
            try await desk.core.run("draft", ["path": "旅.md", "version": text, "text": text])
        }
        desk.ready = true
        let drafts = try await desk.core.get([Version].self, "drafts")
        let chosen = try XCTUnwrap(drafts.first { $0.text == "古い原稿" })
        desk.recover("古い原稿", draft: chosen.id)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "古い原稿")
        XCTAssertFalse(desk.note.version.isEmpty)
        let left = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(left.map(\.text), ["新しい原稿"])

        // Unsaved text that becomes a note of its own leaves no draft either.
        desk.source = "手元の原稿"
        desk.dirty = true
        desk.recover(desk.source)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "手元の原稿")
        let last = try await desk.core.get([Version].self, "drafts")
        XCTAssertEqual(last.map(\.text), ["新しい原稿"])
    }

    @MainActor
    func testAnEarlierVersionReturnsInPlaceAndCanBeTakenBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        let long = "---\ntags: [海]\n---\n\n" + String(repeating: "夏の海の記録。", count: 20)
        let first = try await desk.core.get(Note.self, "save", ["path": "海.md", "text": long, "version": ""])
        try await desk.core.run("save", ["path": "海.md", "text": "短い", "version": first.version])
        desk.ready = true
        desk.go("海.md")
        try await waitForDesk(desk)
        func open() async throws {
            desk.history()
            let deadline = ContinuousClock.now + .seconds(3)
            while desk.panel != .history && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        }
        try await open()
        let version = try XCTUnwrap(desk.records.first)
        XCTAssertFalse(version.isDraft)
        XCTAssertEqual(version.text, long)
        XCTAssertTrue(version.beginning.hasPrefix("夏の海"))
        let rows = try await desk.core.get(ConflictComparison.self, "compare", ["before": "短い", "after": "長い"])
        XCTAssertEqual(rows.rows.map(\.kind), ["local", "remote"])
        XCTAssertNil(rows.legend)
        desk.returnTo(version, instead: desk.note)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, long)
        XCTAssertNil(desk.panel)
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "短い")
        // Another program wrote into the note after the person chose the version.
        try await open()
        let seen = desk.note
        try await desk.core.run("save", ["path": "海.md", "text": "外部", "version": seen.version])
        desk.returnTo(version, instead: seen)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.problem, tr("The note changed since then."))
        let kept = try await desk.core.get(Note.self, "read", ["path": "海.md"])
        XCTAssertEqual(kept.text, "外部")
    }

    @MainActor
    func testAnEarlierVersionStaysWithItsNoteWhenAnotherOneComesToTheScreen() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        let long = String(repeating: "夏の海の記録。", count: 20)
        let first = try await desk.core.get(Note.self, "save", ["path": "海.md", "text": long, "version": ""])
        try await desk.core.run("save", ["path": "海.md", "text": "短い", "version": first.version])
        let other = try await desk.core.get(Note.self, "save", ["path": "山.md", "text": "山の記録", "version": ""])
        desk.ready = true
        desk.go("海.md")
        try await waitForDesk(desk)
        desk.history()
        let deadline = ContinuousClock.now + .seconds(15)
        while desk.panel != .history && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        let version = try XCTUnwrap(desk.records.first)
        XCTAssertEqual(desk.home(of: version), "海.md")
        // Another device took the note away, and its neighbour came under the open sheet.
        desk.show(other, keepPanel: true, byHand: false)
        XCTAssertEqual(desk.panel, .history)
        XCTAssertEqual(desk.home(of: version), "海.md")
        desk.returnTo(version, instead: other)
        try await waitForDesk(desk)
        let untouched = try await desk.core.get(Note.self, "read", ["path": "山.md"])
        XCTAssertEqual(untouched.text, "山の記録")
        let sea = try await desk.core.get(Note.self, "read", ["path": "海.md"])
        desk.returnTo(version, instead: sea)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "海.md")
        XCTAssertEqual(desk.note.text, long)
    }

    @MainActor
    func testTheLinksFollowARenamedNoteAndItIsFoundOnTheWayBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        for (name, text) in [("朝.md", "本文"), ("昼.md", "本文"), ("夜.md", "[[朝]]\n")] {
            try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("index")
        desk.ready = true
        for name in ["朝.md", "昼.md", "夜.md", "朝.md"] {
            desk.go(name)
            try await waitForDesk(desk)
        }
        desk.apply(.rename(VaultEntry(path: desk.note.path, kind: .note)), to: "夜明け.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "夜明け.md")
        XCTAssertNil(desk.panel)
        XCTAssertEqual(desk.news?.text, tr("Renamed “{0}” and updated links in 1 note.", "夜明け"))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("夜.md"), encoding: .utf8), "[[夜明け]]\n")
        try FileManager.default.removeItem(at: root.appendingPathComponent("昼.md"))
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "夜.md")
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "夜明け.md")
    }

    func testTheNextSuggestionComesAfterSomeWereApproved() {
        func item(_ id: String, _ source: String) -> Proposal {
            Proposal(id: id, before: "", after: "", path: id + ".md", source: source, version: "1")
        }
        var list = ReviewList(items: [item("b1", "b"), item("a1", "a"), item("a2", "a"), item("a3", "a")])
        list.focus = "a1"
        XCTAssertEqual(list.sources, ["a", "b"])
        XCTAssertFalse(list.hasAll(of: "a"))
        list.turnAll(of: "a")
        XCTAssertEqual(list.selected, ["a1", "a2", "a3"])
        XCTAssertTrue(list.hasAll(of: "a"))
        XCTAssertFalse(list.hasAll(of: "b"))
        list.selected.remove("a3")
        list.complete("a1")
        XCTAssertEqual(list.focus, "a3")
        list.complete("a2")
        XCTAssertEqual(list.focus, "a3")
        XCTAssertEqual(list.selected, [])
        // Nothing is chosen, so the button chooses the one that is left.
        XCTAssertFalse(list.hasAll(of: "a"))
        list.turnAll(of: "a")
        XCTAssertEqual(list.selected, ["a3"])
        list.complete("a3")
        XCTAssertEqual(list.focus, "b1")
        XCTAssertFalse(list.hasAll(of: "a"))
        list.complete("b1")
        XCTAssertEqual(list.focus, "b1")
        XCTAssertFalse(list.hasAll(of: "b"))
    }

    @MainActor
    func testASuggestionForADeletedNoteSaysThatItWasDeleted() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "朝.md", "text": "本文\n", "version": ""])
        try await desk.core.run("save", ["path": "夜.md", "text": "[[朝]]\n", "version": ""])
        try await desk.core.run("index")
        desk.ready = true
        // Like one of a plugin, this waits for a decision.
        let note = try await desk.core.get(Note.self, "read", ["path": "朝.md"])
        try await desk.core.run("rename", ["path": note.path, "version": note.version, "to": "夜明け.md", "suggestLinks": true])
        let item = try await desk.core.get([Proposal].self, "proposals")
        XCTAssertEqual(item.map(\.path), ["夜.md"])
        let suggestion = try XCTUnwrap(item.first)
        let before = await desk.loss(of: suggestion)
        XCTAssertNil(before)
        try FileManager.default.removeItem(at: root.appendingPathComponent("夜.md"))
        desk.panel = .changes
        let told = Mark()
        desk.reviewBatch([suggestion], action: .approve) { _, words, done in
            told.words = words
            told.done = done
        }
        try await waitForDesk(desk)
        XCTAssertFalse(told.done)
        XCTAssertEqual(told.words, tr("“{0}” was deleted.", "夜"))
    }

    @MainActor
    func testARenamedNoteStaysOnThePageAndGetsTheKeyboardBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), editor = InsertRecorder()
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "旅/朝.md", "text": "本文", "version": ""])
        desk.ready = true
        desk.go("旅/朝.md")
        try await waitForDesk(desk)
        desk.editor = editor
        desk.editorFocused = true
        desk.selection = NSRange(location: 1, length: 1)
        let page = desk.document
        func rename(_ entry: VaultEntry, to path: String) async throws {
            desk.fileAction = .rename(entry)
            desk.apply(.rename(entry), to: path)
            desk.fileAction = nil
            try await waitForDesk(desk)
            desk.returnFocus()
        }
        try await rename(VaultEntry(path: "旅/朝.md", kind: .note), to: "旅/夜明け.md")
        XCTAssertEqual(desk.note.path, "旅/夜明け.md")
        XCTAssertEqual(editor.focused, 1)
        try await rename(VaultEntry(path: "旅", kind: .folder), to: "日記")
        XCTAssertEqual(desk.note.path, "日記/夜明け.md")
        XCTAssertEqual(editor.focused, 2)
        XCTAssertEqual(desk.document, page)
        XCTAssertEqual(desk.selection, NSRange(location: 1, length: 1))
        XCTAssertEqual(desk.tabs, ["日記/夜明け.md"])
        // What was written since is saved under the new name.
        desk.changed()
        desk.snapshot("本文の続き", marked: false)
        try await desk.flush()
        let saved = try await desk.core.get(Note.self, "read", ["path": "日記/夜明け.md"])
        XCTAssertEqual(saved.text, "本文の続き")
    }

    @MainActor
    func testDeletionsAndMovesCanBeTakenBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        for (name, text) in [("朝.md", "本文"), ("夜.md", "[[朝]]\n")] {
            try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("index")
        desk.ready = true
        func undo() async throws {
            let news = try XCTUnwrap(desk.news)
            desk.news = nil
            try XCTUnwrap(news.undo)()
            try await waitForDesk(desk, inventory: true)
            XCTAssertEqual(desk.problem, "")
        }
        desk.go("朝.md")
        try await waitForDesk(desk)
        try await confirmDeletion(desk)
        try await waitForDesk(desk, inventory: true)
        XCTAssertTrue(desk.core.lacks("朝.md"))
        try await undo()
        XCTAssertEqual(desk.note.path, "朝.md")
        XCTAssertEqual(desk.note.text, "本文")

        desk.apply(.rename(VaultEntry(path: desk.note.path, kind: .note)), to: "夜明け.md")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.news?.text, tr("Renamed “{0}” and updated links in 1 note.", "夜明け"))
        try await undo()
        XCTAssertEqual(desk.note.path, "朝.md")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("夜.md"), encoding: .utf8), "[[朝]]\n")
        let proposals = try await desk.core.get([Proposal].self, "proposals")
        XCTAssertEqual(proposals.map(\.after), [])

        desk.apply(.newFolder(""), to: "旅")
        try await waitForDesk(desk, inventory: true)
        try await confirmDeletion(desk, VaultEntry(path: "旅", kind: .folder))
        try await waitForDesk(desk, inventory: true)
        XCTAssertFalse(desk.tree.folders.contains("旅"))
        try await undo()
        XCTAssertEqual(desk.tree.folders, ["旅"])
        desk.inform("済み")
        XCTAssertNil(desk.news?.undo)
    }

    @MainActor
    func testTheLinesOfATableMeetAndItsWordsStandInTheMiddle() async throws {
        let source = "前\n\n| 名前 | 数 |\n|:--|--:|\n| a | 1000 |\n| 海 | 2 |\n\n後\n"
        let page = LongPage(source), markdown = try await parsed(source), text = source as NSString
        paintLive(page.text, markdown, nil, width: 290)
        let layout = try XCTUnwrap(page.textLayoutManager)
        layout.ensureLayout(for: layout.documentRange)
        var areas: [CGRect] = []
        for part in ["| 名前", "| a", "| 海"] {
            let line = try XCTUnwrap(layout.line(at: text.range(of: part).location))
            let fragment = try XCTUnwrap(layout.textLayoutFragment(for: CGPoint(x: 0, y: line.top + line.height / 2)) as? BlockFragment)
            let area = try XCTUnwrap(fragment.rowArea), run = try XCTUnwrap(fragment.textLineFragments.first)
            let base = run.typographicBounds.minY + run.glyphOrigin.y, font = NoteTypography().font
            XCTAssertEqual(base - font.ascender - area.minY, area.maxY - base + font.descender, accuracy: 2, part)
            XCTAssertTrue(fragment.renderingSurfaceBounds.contains(area), part)
            areas.append(area.offsetBy(dx: 0, dy: fragment.layoutFragmentFrame.minY))
        }
        XCTAssertEqual(areas[0].maxY, areas[1].minY, accuracy: 1.1)
        XCTAssertEqual(areas[1].maxY, areas[2].minY, accuracy: 0.5)
        // The room at the edge of a row belongs to that row.
        for (area, part) in [(areas[1], "| a"), (areas[2], "| 海")] {
            for height in [area.minY + 1, area.maxY - 1] {
                XCTAssertEqual(page.block(at: CGPoint(x: 12, y: height + page.textTop))?.place, NSMaxRange(text.range(of: part)), part)
            }
        }
    }

    @MainActor
    func testAClickOpensALinkUnlessTheCaretIsInIt() async throws {
        let source = "[[海]] と [波](https://example.com) と #旅 と ![[a.png]] と https://example.org\n"
        let markdown = try await parsed(source), text = source as NSString
        func opened(_ part: String) -> String? {
            markdown.opened(at: text.range(of: part).location, in: text).map { text.substring(with: $0) }
        }
        XCTAssertEqual(opened("海"), "[[海]]")
        XCTAssertEqual(opened("波"), "[波](https://example.com)")
        XCTAssertEqual(opened("旅"), "#旅")
        XCTAssertEqual(opened("example.org"), "https://example.org")
        XCTAssertNil(opened("a.png"))
        XCTAssertNil(opened(" と"))
        let link = NSRange(location: 4, length: 6)
        for (selection, inside) in [(NSRange(location: 4, length: 0), false), (NSRange(location: 5, length: 0), true),
                                    (NSRange(location: 9, length: 0), true), (NSRange(location: 10, length: 0), false),
                                    (NSRange(location: 0, length: 4), false), (NSRange(location: 0, length: 5), true)] {
            XCTAssertEqual(link.isTouched(by: selection), inside)
        }
    }

    @MainActor
    func testACopiedPageIsPastedAsMarkdown() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let html = "<h2>海</h2><p><b>波</b>と<a href=\"https://example.com/\">浜</a></p>"
        XCTAssertEqual(CopiedPage(data: Data(html.utf8), plain: nil)?.html, html)
        XCTAssertEqual(CopiedPage(data: try XCTUnwrap(html.data(using: .utf16)), plain: nil)?.html, html)
        XCTAssertEqual(CopiedPage(data: try XCTUnwrap(html.data(using: .utf16LittleEndian)), plain: nil)?.html, html)
        XCTAssertNil(CopiedPage(data: Data(count: CopiedPage.largest + 1), plain: "海"))
        XCTAssertTrue(CopiedPage(html: html, plain: " https://example.com/a\n").isAddress)
        XCTAssertFalse(CopiedPage(html: html, plain: "海 https://example.com/a").isAddress)

        let desk = Desk(defaults: defaults), editor = InsertRecorder(), page = CopiedPage(html: html, plain: "海\r\n波と浜")
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.editor = editor
        desk.note = Note(path: "a.md", text: "", version: "")
        func write(_ text: String, caret: Int, length: Int = 0) {
            desk.source = text
            desk.selection = NSRange(location: caret, length: length)
        }
        func paste(_ page: CopiedPage) async throws -> NoteEdit? {
            let before = editor.edits.count
            guard desk.paste(page, over: desk.selection, in: desk.source as NSString) else { return nil }
            let deadline = ContinuousClock.now + .seconds(15)
            while editor.edits.count == before && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(editor.edits.count, before + 1)
            return editor.edits.last
        }
        write("前\n\n", caret: 3)
        let pasted = "## 海\n\n**波**と[浜](https://example.com/)"
        var edit = try await paste(page)
        XCTAssertEqual(edit?.replacement, pasted)
        XCTAssertEqual(edit?.range, NSRange(location: 3, length: 0))
        XCTAssertEqual(edit?.selection, NSRange(location: 3 + pasted.utf16.count, length: 0))
        // A page that says no more than its words comes as they are.
        edit = try await paste(CopiedPage(html: "<p>海</p>", plain: "海\r\n"))
        XCTAssertEqual(edit?.replacement, "海\n")
        // So it does in some code, in the properties and in a table.
        for (text, part) in [("```\nlet a\n```\n", "a\n"), ("```\nlet a\n", "a\n"), ("文 `code` と\n", "ode"), ("---\na: b\n---\n", "b\n"),
                             ("| a | b |\n|--|--|\n| c | d |\n", "d |")] {
            write(text, caret: (text as NSString).range(of: part).location)
            edit = try await paste(page)
            XCTAssertEqual(edit?.replacement, "海\n波と浜", text)
        }
        for (text, part) in [("```\nlet a\n```\n後\n", "後"), ("文 `code` と\n", "と"), ("---\na: b\n---\n後\n", "後")] {
            write(text, caret: (text as NSString).range(of: part).location)
            edit = try await paste(page)
            XCTAssertEqual(edit?.replacement, pasted, text)
        }
        // What was written while the page was read keeps its place, and the words come to the caret.
        write("前\n", caret: 2)
        XCTAssertTrue(desk.paste(page, over: desk.selection, in: desk.source as NSString))
        write("前に\n", caret: 3)
        let deadline = ContinuousClock.now + .seconds(15), count = editor.edits.count
        while editor.edits.count == count && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(editor.edits.last?.replacement, "海\n波と浜")
        XCTAssertEqual(editor.edits.last?.range, NSRange(location: 3, length: 0))
        // An address over some words, and a page for who wants none of this, are left to the system.
        write("海の記録", caret: 0, length: 1)
        edit = try await paste(CopiedPage(html: "<a href=\"https://example.com\">海</a>", plain: "https://example.com"))
        XCTAssertNil(edit)
        write("", caret: 0)
        var choices = WritingChoices(defaults)
        XCTAssertTrue(choices.pastesPages)
        choices.pastesPages = false
        choices.save(to: defaults)
        edit = try await paste(page)
        XCTAssertNil(edit)
    }

    @MainActor
    func testAFolderGoesWithWhatIsInItAndComesBackWithItsTabs() async throws {
        XCTAssertEqual(FolderContents(notes: 2, files: 5, folders: 1).consequences,
                       tr("{0} inside go with it. You can bring it back with “Restore Deleted Notes”.",
                          tr("{0} and {1}", tr("{0}, {1}", tr("{0} notes", 2), tr("{0} other files", 3)), tr("1 folder"))))
        XCTAssertEqual(FolderContents(notes: 1, files: 1, folders: 0).consequences,
                       tr("{0} inside goes with it. You can bring it back with “Restore Deleted Notes”.", tr("1 note")))

        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), trip = VaultEntry(path: "旅", kind: .folder)
        desk.core = Core(root: root, external: false)
        for path in ["旅/朝.md", "旅/昼.md", "家.md"] { try await desk.core.run("save", ["path": path, "text": path, "version": ""]) }
        try await desk.core.run("attach", ["path": "旅/絵/海.png", "base64": Data("絵".utf8).base64EncodedString()])
        desk.ready = true
        for path in ["旅/朝.md", "家.md", "旅/昼.md"] {
            desk.go(path)
            try await waitForDesk(desk)
        }
        desk.changed()
        desk.snapshot("旅/昼.md 続き", marked: false)
        desk.requestDeletion(trip)
        try await waitForDesk(desk)
        let request = try XCTUnwrap(desk.deletion)
        XCTAssertEqual([request.contents?.notes, request.contents?.files, request.contents?.folders], [2, 3, 1])
        desk.remove(request)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(desk.news?.text, tr("Deleted “{0}”.", "旅"))
        XCTAssertTrue(desk.core.lacks("旅"))
        XCTAssertEqual(desk.tabs, ["家.md"])
        XCTAssertEqual(desk.note.path, "家.md")
        XCTAssertFalse(desk.stack.contains { $0.position.path.hasPrefix("旅/") })
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(desk.tabs, ["旅/朝.md", "家.md", "旅/昼.md"])
        XCTAssertEqual(desk.note.text, "旅/昼.md 続き")
        XCTAssertTrue(desk.tree.contains("旅/絵/海.png"))

        // Later the list of what was deleted has it, and a file that came meanwhile stays.
        try await confirmDeletion(desk, trip)
        try await waitForDesk(desk, inventory: true)
        try await desk.core.run("save", ["path": "旅/朝.md", "text": "新しい", "version": ""])
        let gone = try await desk.core.get([DeletedFolder].self, "deletedFolders")
        XCTAssertEqual(gone.map(\.path), ["旅"])
        XCTAssertNotNil(gone.first?.date)
        let missing = try await desk.core.get([String].self, "missingNotes", ["includeAttachments": true])
        XCTAssertEqual(missing, ["旅/昼.md", "旅/絵/海.png"])
        desk.restoreFolder(try XCTUnwrap(gone.first))
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.news?.text, tr("1 file has a newer file in its place and was not restored."))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("旅/朝.md"), encoding: .utf8), "新しい")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("旅/昼.md"), encoding: .utf8), "旅/昼.md 続き")
    }

    @MainActor
    func testALargeFileMovesAndGoesLikeTheOthers() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults), size = UInt64(AttachmentSource.largest + 1)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "記録.md", "text": "![[海.mp4]]", "version": ""])
        XCTAssertTrue(FileManager.default.createFile(atPath: root.appendingPathComponent("海.mp4").path, contents: nil))
        let handle = try FileHandle(forWritingTo: root.appendingPathComponent("海.mp4"))
        try handle.truncate(atOffset: size)
        try handle.close()
        desk.ready = true
        desk.go("記録.md")
        try await waitForDesk(desk)
        desk.apply(.rename(VaultEntry(path: "海.mp4", kind: .attachment)), to: "浜.mp4")
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        // The open note has the new link too.
        XCTAssertEqual(desk.note.text, "![[浜.mp4]]")
        try await confirmDeletion(desk, VaultEntry(path: "浜.mp4", kind: .attachment))
        try await waitForDesk(desk, inventory: true)
        XCTAssertTrue(desk.core.lacks("浜.mp4"))
        let kept = try await desk.core.get(MissingFile.self, "missingNote", ["path": "浜.mp4"])
        XCTAssertNil(kept.text)
        XCTAssertEqual(kept.size, Int64(size))
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.problem, "")
        XCTAssertFalse(desk.core.lacks("浜.mp4"))
    }

    @MainActor
    func testANoteWithUnsavedTextKeepsItsLinkUntilSomebodyDecides() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        for (path, text) in [("海.md", "本文"), ("一.md", "[[海]]"), ("二.md", "[[海]]")] {
            try await desk.core.run("save", ["path": path, "text": text, "version": ""])
        }
        let waits = try await desk.core.get(Note.self, "read", ["path": "二.md"])
        try await desk.core.run("draft", ["path": "二.md", "text": "書きかけ [[海]]", "version": waits.version])
        desk.ready = true
        desk.go("一.md")
        try await waitForDesk(desk)
        desk.apply(.rename(VaultEntry(path: "海.md", kind: .note)), to: "浜.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "[[浜]]")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("二.md"), encoding: .utf8), "[[海]]")
        XCTAssertNotNil(desk.news?.review)
        try XCTUnwrap(desk.news?.undo)()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.text, "[[海]]")
        let proposals = try await desk.core.get([Proposal].self, "proposals")
        XCTAssertEqual(proposals.map(\.id), [])
        XCTAssertFalse(desk.core.lacks("海.md"))
    }

    @MainActor
    func testAFolderLeavesTheListOfVaultsAndReturns() throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let trip = KnownFolder(path: "/Files/旅", bookmark: Data([1]), osSync: true)
        let work = KnownFolder(path: "/Files/仕事", bookmark: Data([2]), osSync: false)
        defaults.set(try JSONEncoder().encode([trip, work]), forKey: Desk.foldersKey)
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: URL(fileURLWithPath: work.path), external: false, selected: true)
        desk.loadVaults()
        XCTAssertEqual(Set(desk.vaultChoices.compactMap { $0.folder?.path }), [trip.path, work.path])
        let choices = desk.vaultChoices
        let open = try XCTUnwrap(choices.first { $0.name == "仕事" }), other = try XCTUnwrap(choices.first { $0.name == "旅" })
        XCTAssertTrue(desk.isOpen(open))
        desk.removeFromList(open)
        XCTAssertNil(desk.news)
        desk.removeFromList(other)
        XCTAssertEqual(desk.knownFolders, [work])
        try XCTUnwrap(desk.news?.undo)()
        XCTAssertEqual(Set(desk.knownFolders.map(\.path)), [trip.path, work.path])
        // Opening one again keeps a single line for it.
        desk.loadVaults(opened: Data([3]))
        XCTAssertEqual(desk.knownFolders.filter { $0.path == work.path }.map(\.bookmark), [Data([3])])
    }

    @MainActor
    func testADeletedNoteIsNotLookedForAtTheNextStart() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        XCTAssertFalse(Core(root: root, external: false).lacks("旅.md"))
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        for name in ["旅.md", "香川.md"] {
            try "本文".write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        XCTAssertNotNil(defaults.data(forKey: "position." + root.path))
        XCTAssertFalse(desk.core.lacks("旅.md"))
        try await confirmDeletion(desk)
        try await waitForDesk(desk)
        XCTAssertNil(defaults.data(forKey: "position." + root.path))
        XCTAssertTrue(desk.core.lacks("旅.md"))
        XCTAssertFalse(desk.core.lacks("香川.md"))
        let paths = try await desk.core.get([String].self, "missingNotes")
        XCTAssertEqual(paths, ["旅.md"])
        let archived = try await desk.core.get(MissingFile.self, "missingNote", ["path": "旅.md"])
        desk.restoreMissing(archived)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "旅.md")
        XCTAssertEqual(desk.note.text, "本文")
        XCTAssertFalse(desk.core.lacks("旅.md"))
    }

    @MainActor
    func testShortSearchPagesReturnToSelectedCandidate() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        for i in 0..<101 {
            let title = i < 30 ? "香川" : "旅"
            let file = root.appendingPathComponent("\(title)-\(i).md")
            try "香川 \(i)".write(to: file, atomically: true, encoding: .utf8)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("index")
        desk.ready = true
        desk.note = Note(path: "新規.md", text: "", version: "")
        desk.panel = .library
        desk.query = "香"
        try await waitForDesk(desk)
        let first = desk.hits.map(\.path)
        XCTAssertEqual(first.count, 50)
        desk.nextPage()
        try await waitForDesk(desk)
        let second = desk.hits.map(\.path)
        let chosen = try XCTUnwrap(second.dropFirst(20).first)
        desk.go(chosen, fromSearch: true)
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, chosen)
        // The words made way for the list, and Back brings them again.
        XCTAssertEqual(desk.query, "")
        XCTAssertTrue(desk.hits.isEmpty)
        desk.query = "香川"
        XCTAssertEqual(desk.searchPosition.offset, 0)
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.query, "香")
        XCTAssertEqual(desk.panel, .library)
        XCTAssertEqual(desk.resultAnchor, chosen)
        XCTAssertEqual(desk.searchPosition.offset, 50)
        XCTAssertEqual(desk.hits.map(\.path), second)
        desk.nextPage()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.hits.count, 1)
        XCTAssertFalse(desk.hasNextPage)
        XCTAssertEqual(Set(first + second + desk.hits.map(\.path)).count, 101)
        desk.previousPage()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.hits.map(\.path), second)
    }

    @MainActor
    func testFilesTimeoutReturnsToCallerAndKeepsNewNote() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let original = Data([1])
        defaults.set(original, forKey: "folder")
        let blocked = DispatchSemaphore(value: 0)
        let released = expectation(description: "late provider returned")
        let desk = Desk(defaults: defaults) { _, _ in
            defer { released.fulfill() }
            XCTAssertEqual(blocked.wait(timeout: .now() + 5), .success)
            return Core(root: Core.local.appendingPathComponent("旧 Vault"), external: false)
        }
        // The provider only receives permission to return after startup finishes.
        await desk.start()
        XCTAssertTrue(desk.ready && desk.core.isScratch && desk.canReconnect)
        XCTAssertTrue(desk.folderWaits)
        let path = desk.note.path
        desk.changed()
        desk.source = "接続を待たずに書く"
        blocked.signal()
        await fulfillment(of: [released], timeout: 2)
        await desk.start()
        XCTAssertEqual(desk.note.path, path)
        XCTAssertEqual(desk.source, "接続を待たずに書く")
        XCTAssertEqual(defaults.data(forKey: "lastFolder"), original)
    }

    @MainActor
    func testAMissingFolderIsNamedAndStaysTheVaultOfTheNextStart() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let bookmark = Data([7])
        defaults.set(bookmark, forKey: "folder")
        let known = [KnownFolder(path: "/Volumes/外付け/旅の記録", bookmark: bookmark, osSync: false),
                     KnownFolder(path: "/Volumes/外付け/仕事", bookmark: Data([8]), osSync: false)]
        defaults.set(try JSONEncoder().encode(known), forKey: Desk.foldersKey)
        let desk = Desk(defaults: defaults) { _, _ in
            guard FileManager.default.fileExists(atPath: root.path) else { throw Failure("missing") }
            return Core(root: root, external: false)
        }
        await desk.start()
        XCTAssertTrue(desk.core.isScratch && desk.folderWaits)
        XCTAssertTrue(desk.problem.contains("旅の記録"), desk.problem)
        // Another try says the same, and neither changes what the next start opens.
        desk.reconnect()
        try await waitForDesk(desk)
        XCTAssertTrue(desk.core.isScratch && desk.folderWaits)
        XCTAssertTrue(desk.problem.contains("旅の記録"), desk.problem)
        XCTAssertEqual(defaults.data(forKey: "folder"), bookmark)
        XCTAssertEqual(defaults.data(forKey: "lastFolder"), bookmark)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        desk.reconnect()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.core.root, root)
        XCTAssertEqual(desk.problem, "")
        XCTAssertFalse(desk.folderWaits)
    }

    @MainActor
    func testANoteThatCannotBeReadHoldsNeitherItsTabNorTheWayBack() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        desk.ready = true
        for name in ["a.md", "b.md", "c.md", "d.md"] {
            try await desk.core.run("save", ["path": name, "text": name, "version": ""])
            desk.go(name)
            try await waitForDesk(desk)
        }
        func spoil(_ name: String) throws { try Data([0x82, 0xa0]).write(to: root.appendingPathComponent(name)) }
        try spoil("c.md")
        // The way back leads past it, and the way forward as well.
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "b.md")
        func names(_ name: String) -> Bool {
            ["“\(name)”", "「\(name)」"].contains { desk.problem.hasPrefix($0) } && desk.problem.contains("UTF-8")
        }
        XCTAssertTrue(names("c"), desk.problem)
        desk.problem = ""
        XCTAssertEqual(desk.stack.map(\.position.path), ["a.md"])
        XCTAssertEqual(desk.ahead.map(\.position.path), ["d.md"])
        desk.forward()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "d.md")
        // So does the way through the tabs, in both directions. The note was named already.
        for (step, name) in [(-1, "b.md"), (1, "d.md")] {
            desk.cycleTab(step)
            try await waitForDesk(desk)
            XCTAssertEqual(desk.note.path, name)
            XCTAssertEqual(desk.problem, "")
        }
        // Who chooses it hears why it does not open.
        desk.go("c.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "d.md")
        XCTAssertTrue(desk.problem.contains("UTF-8"), desk.problem)
        desk.problem = ""
        // The tab beside it takes the place of a closed one. The one that cannot be read stays.
        desk.closeTab("d.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "b.md")
        XCTAssertEqual(desk.tabs, ["a.md", "b.md", "c.md"])
        XCTAssertEqual(desk.problem, "")
        // Without any that can be read, the page stays and the reason is told. The notes may be back later.
        try spoil("a.md")
        let before = desk.stack.map(\.position.path)
        XCTAssertEqual(before.last, "b.md")
        try spoil("b.md")
        desk.closeTab("b.md")
        try await waitForDesk(desk)
        XCTAssertTrue(desk.note.version.isEmpty && desk.source.isEmpty)
        XCTAssertEqual(desk.tabs, ["a.md", "c.md"])
        XCTAssertTrue(names("a"), desk.problem)
        try spoil("d.md")
        desk.back()
        try await waitForDesk(desk)
        XCTAssertTrue(desk.note.version.isEmpty && desk.source.isEmpty)
        XCTAssertTrue(names("b"), desk.problem)
        XCTAssertEqual(desk.stack.map(\.position.path), before)
        // One that could be read again meanwhile is named anew.
        desk.problem = ""
        try Data("戻った".utf8).write(to: root.appendingPathComponent("c.md"))
        try Data("本文".utf8).write(to: root.appendingPathComponent("b.md"))
        desk.go("c.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.source, "戻った")
        try spoil("c.md")
        desk.go()
        try await waitForDesk(desk)
        desk.back()
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "b.md")
        XCTAssertTrue(names("c"), desk.problem)
    }

    @MainActor
    func testALastNoteThatCannotBeReadDoesNotKeepItsFolderClosed() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try Data([0x82, 0xa0]).write(to: root.appendingPathComponent("読めない.md"))
        try Data("本文".utf8).write(to: root.appendingPathComponent("旅.md"))
        // A folder of somewhere else needs an access that the system of the test may not give.
        let access = root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        for selected in access ? [false, true] : [false] {
            let suite = UUID().uuidString
            let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
            defer { defaults.removePersistentDomain(forName: suite) }
            defaults.set(Data([7]), forKey: "folder")
            defaults.set(try JSONEncoder().encode(Position(path: "読めない.md", index: 0, scroll: 0)), forKey: "position." + root.path)
            let desk = Desk(defaults: defaults) { _, _ in Core(root: root, external: false, selected: selected) }
            // The first start on a busy machine takes long, and how long it waits is not what this looks at.
            desk.patience = .seconds(15)
            func check(_ step: String) {
                XCTAssertEqual(desk.core.root, root, step)
                XCTAssertTrue(desk.ready && desk.note.version.isEmpty && desk.source.isEmpty && !desk.folderWaits, step)
                XCTAssertTrue(desk.problem.contains("読めない") && desk.problem.contains("UTF-8"), step + desk.problem)
                XCTAssertNil(desk.panel, step)
            }
            await desk.start()
            check("start")
            try await waitForDesk(desk, inventory: true)
            check("list")
            desk.reconnect()
            try await waitForDesk(desk, inventory: true)
            check("reconnect")
        }
    }

    @MainActor
    func testTextThatWasNotSavedIsToldOfOnceAnotherNoticeIsGone() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let core = Core(root: root, external: false)
        try await core.run("save", ["path": "旅.md", "text": "本文", "version": ""])
        let note = try await core.get(Note.self, "read", ["path": "旅.md"])
        try await core.run("draft", ["path": "旅.md", "text": "手元の文章", "version": note.version])
        try Data([0x82, 0xa0]).write(to: root.appendingPathComponent("読めない.md"))
        defaults.set(Data([7]), forKey: "folder")
        defaults.set(try JSONEncoder().encode(Position(path: "読めない.md", index: 0, scroll: 0)), forKey: "position." + root.path)
        let desk = Desk(defaults: defaults) { _, _ in Core(root: root, external: false) }
        // The first start on a busy machine takes long, and how long it waits is not what this looks at.
        desk.patience = .seconds(15)
        await desk.start()
        try await waitForDesk(desk, inventory: true)
        XCTAssertTrue(desk.problem.contains("読めない"), desk.problem)
        XCTAssertFalse(desk.draftsWait)
        func settle() async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while desk.problem.isEmpty && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        }
        desk.problem = ""
        try await settle()
        XCTAssertEqual(desk.problem, tr("There is text that was not saved."))
        XCTAssertTrue(desk.draftsWait)
        // It is told once.
        desk.problem = ""
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(desk.problem, "")
    }

    @MainActor
    func testAnotherProblemOnlyStandsBeforeTextThatWasNotSaved() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let core = Core(root: root, external: false)
        let note = try await core.get(Note.self, "save", ["path": "旅.md", "text": "本文", "version": ""])
        try await core.run("draft", ["path": "旅.md", "text": "手元の文章", "version": note.version])
        let desk = Desk(defaults: defaults)
        desk.core = core
        desk.ready = true
        desk.problem = tr("There is text that was not saved.")
        desk.draftsWait = true
        for other in ["一つ目", "二つ目"] {
            desk.problem = other
            XCTAssertFalse(desk.draftsWait)
        }
        desk.problem = ""
        let deadline = ContinuousClock.now + .seconds(15)
        while desk.problem.isEmpty && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(desk.problem, tr("There is text that was not saved."))
        XCTAssertTrue(desk.draftsWait)
        // Who closes it has read it.
        desk.problem = ""
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(desk.problem, "")
    }

    @MainActor
    func testALostConnectionMakesNoNoticeAndAnotherFailureOfTheSyncOne() {
        let desk = Desk()
        // As `perform` does it with an error.
        func fail(_ error: Error, asked: Bool = false) {
            if desk.syncFailed(error, asked: asked) { desk.problem = error.localizedDescription }
        }
        fail(TemporaryFailure("遠い"))
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(desk.syncFailure, "遠い")
        XCTAssertEqual(desk.connection, "Waiting to Send")
        XCTAssertEqual(desk.syncTrouble.pause, .seconds(30))
        fail(Failure("満杯"))
        XCTAssertEqual(desk.problem, "満杯")
        XCTAssertEqual(desk.connection, "Needs Attention")
        XCTAssertEqual(desk.syncTrouble.pause, .seconds(90))
        // Closed once, it does not come back with the next save, also when the connection was lost in between.
        desk.problem = ""
        fail(TemporaryFailure("遠い"))
        fail(Failure("満杯"))
        XCTAssertEqual(desk.problem, "")
        // A sync that somebody asked for answers.
        fail(TemporaryFailure("遠い"), asked: true)
        XCTAssertEqual(desk.problem, "遠い")
        desk.syncWorked()
        XCTAssertEqual(desk.problem, "")
        XCTAssertNil(desk.syncFailure)
        // After a sync that worked, a failure is a new one. Another notice is not about the sync and stays.
        fail(Failure("満杯"))
        XCTAssertEqual(desk.problem, "満杯")
        desk.problem = "ほかのこと"
        desk.syncWorked()
        XCTAssertEqual(desk.problem, "ほかのこと")
    }

    @MainActor
    private func eventually(_ line: UInt = #line, _ done: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(15)
        while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(done(), line: line)
    }

    /// A window on a vault whose service is the given one.
    @MainActor
    private func window(_ root: URL, _ defaults: UserDefaults, _ service: FakeService, next: URL? = nil) -> Desk {
        let desk = Desk(defaults: defaults) { _, _ in Core(root: next ?? root, external: false) }
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.syncPhase = .active
        desk.transfer = { _, run in try await service.sync(run) }
        return desk
    }

    @MainActor
    func testTheWindowsOfAVaultShareOneSync() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        let service = FakeService()
        let one = window(root, defaults, service), other = window(root, defaults, service)
        let apart = window(root.appendingPathComponent("別"), defaults, service)
        one.sync()
        XCTAssertTrue(one.syncing && one.syncRun === other.syncRun)
        XCTAssertFalse(apart.syncing)
        // A window that only comes back is content with it.
        other.sync(joining: true)
        service.ends = 1
        try await eventually { !one.syncing && !other.syncing }
        XCTAssertEqual(service.begun, 1)
        XCTAssertEqual([one.connection, other.connection], ["Synced", "Synced"])

        // What is written meanwhile needs one more, and only one for both. Who asked gets its answer.
        one.sync()
        other.sync(asked: true)
        one.sync()
        service.ends = 2
        try await eventually { service.begun == 3 }
        XCTAssertTrue(one.syncing && one.syncRun === other.syncRun)
        service.answer = .failure(TemporaryFailure("遠い"))
        service.ends = 3
        try await eventually { !one.syncing && !other.syncing }
        XCTAssertEqual(service.begun, 3)
        XCTAssertEqual([one.connection, other.connection], ["Waiting to Send", "Waiting to Send"])
        XCTAssertEqual([one.syncFailure, other.syncFailure], ["遠い", "遠い"])
        XCTAssertEqual([one.problem, other.problem], ["", "遠い"])
    }

    @MainActor
    func testAWindowLeavesItsVaultWhileASyncRuns() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        defaults.set(Data([2]), forKey: "lastFolder")
        let here = root.appendingPathComponent("今"), next = root.appendingPathComponent("次")
        let service = FakeService()
        let one = window(here, defaults, service, next: next), other = window(here, defaults, service)
        one.sync()
        one.reconnect()
        try await waitForDesk(one)
        XCTAssertEqual(one.core.root, next)
        XCTAssertEqual(one.problem, "")
        XCTAssertFalse(one.syncing)
        // The other window still waits for the result, and gets it.
        XCTAssertTrue(other.syncing)
        service.ends = 1
        try await eventually { !other.syncing }
        XCTAssertEqual(other.connection, "Synced")
        XCTAssertEqual(service.begun, 1)
        XCTAssertNotEqual(one.connection, "Synced")
    }

    @MainActor
    func testDisconnectingStopsASyncThatRuns() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let service = FakeService()
        let one = window(root, defaults, service), other = window(root, defaults, service)
        try await one.core.run("save", ["path": "海.md", "text": "本文", "version": ""])
        other.sync()
        one.unlink()
        try await waitForDesk(one)
        XCTAssertEqual(one.problem + other.problem, "")
        for desk in [one, other] {
            XCTAssertFalse(desk.linked || desk.syncing)
            XCTAssertEqual(desk.connection, "On This Device")
        }
    }

    @MainActor
    func testAnOpenNoteThatCannotBeReadIsToldOfOnce() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let service = FakeService()
        service.ends = .max
        let desk = window(root, defaults, service), file = root.appendingPathComponent("海.md")
        try await desk.core.run("save", ["path": "海.md", "text": "本文", "version": ""])
        desk.go("海.md")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.note.path, "海.md")
        try await eventually { !desk.syncing }
        try Data([0x82, 0xa0]).write(to: file)
        desk.sync()
        try await eventually { !desk.problem.isEmpty }
        XCTAssertTrue(desk.problem.contains("海"), desk.problem)
        desk.problem = ""
        desk.sync()
        try await eventually { !desk.syncing }
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(desk.problem, "")
        // Who asks for a sync hears it, and so does everyone once it was readable in between.
        desk.sync(asked: true)
        try await eventually { !desk.problem.isEmpty }
        desk.problem = ""
        try Data("別の本文".utf8).write(to: file)
        desk.sync()
        try await eventually { desk.source == "別の本文" }
        try Data([0x82, 0xa0]).write(to: file)
        desk.sync()
        try await eventually { !desk.problem.isEmpty }
    }

    @MainActor
    func testAFailedPairingKeepsTheInvitationAndNotThePIN() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = window(root, defaults, FakeService())
        desk.syncPhase = .unlinked
        desk.panel = .sync
        desk.invite = "https://example.invalid/"
        desk.pairingPin = "1234"
        desk.pair()
        try await waitForDesk(desk)
        XCTAssertFalse(desk.problem.isEmpty)
        XCTAssertEqual(desk.invite, "https://example.invalid/")
        XCTAssertEqual(desk.pairingPin, "")
        XCTAssertEqual(desk.syncPhase, .unlinked)
    }

    @MainActor
    func testAConflictThatChangedIsReadAgainAndKeepsTheMergedText() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = window(root, defaults, FakeService())
        let gone = Version(id: "前", path: "旅.md", version: nil, text: nil, local: "手元", remote: "同期先",
                           choices: ["local", "manual"], until: nil, compare: nil)
        desk.panel = .conflicts
        desk.records = [gone]
        desk.merges[desk.mergeKey(gone)] = "合わせた文章"
        desk.settle(gone.id, choice: "manual", merged: "合わせた文章")
        try await waitForDesk(desk)
        XCTAssertFalse(desk.problem.isEmpty)
        XCTAssertTrue(desk.records.isEmpty)
        XCTAssertNil(desk.panel)
        XCTAssertEqual(desk.merges[desk.mergeKey(gone)], "合わせた文章")
    }

    func testTheLoopOfTheSyncsRestsLongWhereNoneIsToBegin() {
        XCTAssertEqual(SyncTrouble.rest(.seconds(90), spare: false), .seconds(30))
        XCTAssertEqual(SyncTrouble.rest(.seconds(12), spare: false), .seconds(12))
        XCTAssertEqual(SyncTrouble.rest(.seconds(-5), spare: false), .seconds(3))
        XCTAssertEqual(SyncTrouble.rest(.seconds(-5), spare: true), .seconds(60))
    }

    func testTheChoicesForAVaultFollowItsFolder() throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let old = root.appendingPathComponent("旧", isDirectory: true), new = root.appendingPathComponent("新", isDirectory: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        _ = try Core(root: old, external: false).process("save", ["path": "旅.md", "text": "本文", "version": ""])
        let plugins = Data("[]".utf8)
        defaults.set("modified", forKey: "sort." + old.path)
        defaults.set(plugins, forKey: "permissions." + old.path)
        try FileManager.default.moveItem(at: old, to: new)
        Core(root: new, external: false).followMove(defaults)
        XCTAssertEqual(defaults.string(forKey: "sort." + new.path), "modified")
        XCTAssertEqual(defaults.data(forKey: "permissions." + new.path), plugins)
        XCTAssertNil(defaults.object(forKey: "permissions." + old.path))
    }

    func testClosingTheBrowserOfASignInIsNoError() {
        XCTAssertTrue(ASWebAuthenticationSessionError(.canceledLogin).closesSignIn)
        XCTAssertFalse(ASWebAuthenticationSessionError(.presentationContextInvalid).closesSignIn)
        XCTAssertFalse(Failure("遠い").closesSignIn)
    }

    @MainActor
    func testASyncThatNobodyAskedForWaitsForTheWriting() async {
        let desk = Desk()
        XCTAssertTrue(desk.canSyncAlone)
        desk.changed()
        XCTAssertFalse(desk.canSyncAlone)
        desk.snapshot("か", marked: true)
        desk.dirty = false
        XCTAssertFalse(desk.canSyncAlone)
        desk.snapshot("蚊", marked: false)
        XCTAssertTrue(desk.canSyncAlone)
        desk.busy = true
        XCTAssertFalse(desk.canSyncAlone)
        // Without a service there is nothing to keep up.
        desk.busy = false
        await desk.keepSyncing()
        XCTAssertFalse(desk.syncing)
    }

    @MainActor
    func testEveryShareBecomesANoteAndNamesWhatCannotBeAttached() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let inbox = root.appendingPathComponent("共有", isDirectory: true), vault = root.appendingPathComponent("保管庫", isDirectory: true)
        try FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        func put(_ name: String, _ bytes: Data) throws -> URL {
            let file = inbox.appendingPathComponent(name)
            try bytes.write(to: file)
            return file
        }
        let pixel = try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="))
        let source = try XCTUnwrap(CGImageSourceCreateWithData(pixel as CFData, nil)), drawn = NSMutableData()
        let target = try XCTUnwrap(CGImageDestinationCreateWithData(drawn, "public.tiff" as CFString, 1, nil))
        CGImageDestinationAddImage(target, try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil)), nil)
        XCTAssertTrue(CGImageDestinationFinalize(target))
        let files = [try put("a.tiff", drawn as Data), try put("b.heif", Data([0, 0, 0, 0x18]) + Data("ftypheic".utf8)),
                     try put("c.dng", Data("x".utf8))]
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: vault, external: false)
        let late = SharedInbox.Refused(name: "d", reason: "遠い")
        let made = try await desk.noteOf(SharedInbox.Item(folder: inbox, text: "海の写真", files: files, refused: [late]))
        let text = try XCTUnwrap(made.note).text
        XCTAssertTrue(text.hasPrefix("海の写真\n\n![[") && text.contains("a.png]]") && text.contains("b.heic]]"), text)
        XCTAssertFalse(text.contains("c."), text)
        XCTAssertEqual(made.refused.count, 2)
        XCTAssertTrue(made.refused.first?.contains("遠い") == true && made.refused.last?.contains("c.dng") == true)
        // Without words and a picture there is nothing to write.
        let empty = try await desk.noteOf(SharedInbox.Item(folder: inbox, text: "", files: [files[2]]))
        XCTAssertNil(empty.note)
        XCTAssertEqual(empty.refused.count, 1)
        // A good picture waits for a vault that takes it.
        desk.core = Core(root: files[2].appendingPathComponent("保管庫"), external: false)
        do {
            _ = try await desk.noteOf(SharedInbox.Item(folder: inbox, text: "", files: [files[0]]))
            XCTFail("保存できない写真を受け取り済みにしてはいけません")
        } catch {}
    }

    @MainActor
    func testExplicitReconnectSupersedesPendingStartup() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(Data([1]), forKey: "folder")
        defaults.set(Data([2]), forKey: "lastFolder")
        let started = expectation(description: "previous folder is blocked")
        let blocked = DispatchSemaphore(value: 0)
        let selected = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let desk = Desk(defaults: defaults) { data, _ in
            if data == Data([1]) {
                started.fulfill()
                XCTAssertEqual(blocked.wait(timeout: .now() + 5), .success)
                return .scratch
            }
            return Core(root: selected, external: false)
        }
        let launch = Task { await desk.start() }
        await fulfillment(of: [started], timeout: 2)
        desk.reconnect()
        await launch.value
        try await waitForDesk(desk)
        blocked.signal()
        XCTAssertTrue(desk.ready && !desk.busy)
        XCTAssertEqual(desk.core.root, selected)
        XCTAssertEqual(defaults.string(forKey: "vault"), suite)
    }

    func testInlineActionsUseUTF16AndResolveRelativeLinks() async throws {
        let source = "# 週報 👨🏽‍💻\n\n- [ ] 共有\n\n[参照](../記録.md)\n"
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        var markdown = try await Core(root: root, external: false).get(Markdown.self, "parse",
            ["text": source, "path": "仕事/週報.md"])
        markdown.toUTF16(in: source)
        let text = source as NSString
        let marker = text.range(of: "[ ]").location
        let (range, replacement) = try XCTUnwrap(markdown.taskAt(marker, in: text))
        XCTAssertEqual(text.replacingCharacters(in: range, with: replacement),
                       source.replacingOccurrences(of: "[ ]", with: "[x]"))
        XCTAssertNil(markdown.taskAt(marker, in: source.replacingOccurrences(of: "[ ]", with: "[a]") as NSString))
        let link = try XCTUnwrap(markdown.links.first)
        XCTAssertEqual(link.target, "./記録.md")
        XCTAssertEqual(link.start, text.range(of: "[参照]").location)
    }

    @MainActor
    func testWebAddressesOpenInTheSystemAndTasksAreTickedInEveryView() async throws {
        let source = "[海](https://example.com/海) と mailto:a@example.com\n- [ ] https://example.org/a\n[悪](javascript:alert(1))\n"
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        var parsed = try await desk.core.get(Markdown.self, "parse", ["text": source, "path": "a.md"])
        parsed.toUTF16(in: source)
        let text = source as NSString
        XCTAssertEqual(parsed.web.map { text.substring(with: NSRange(location: $0.start, length: $0.end - $0.start)) }.last, "https://example.org/a")
        XCTAssertNil(WebLink(address: "javascript:alert(1)", start: 0, end: 1).url)
        XCTAssertNil(WebLink(address: "file:///etc/hosts", start: 0, end: 1).url)
        XCTAssertNotNil(WebLink(address: "mailto:a@example.com", start: 0, end: 1).url)
        let opened = Mark()
        desk.browse = { opened.address = $0 }
        desk.ready = true
        desk.mode = .read
        desk.note = Note(path: "a.md", text: "", version: "")
        let view = UITextView(usingTextLayoutManager: true)
        let editor = Editor.Coordinator(desk, preview: false)
        editor.view = view
        editor.document = desk.document
        editor.buffer.observe(view.textStorage)
        view.text = source
        view.isEditable = false
        desk.editor = editor
        desk.source = source
        desk.changed()
        desk.snapshot(source, marked: false)
        let deadline = ContinuousClock.now + .seconds(3)
        while !desk.annotationsReady && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        desk.open(try XCTUnwrap(desk.structure.webLink(at: 1)))
        XCTAssertEqual(opened.address?.host(), "example.com")
        // The note is only read, and its box is ticked all the same.
        let box = try XCTUnwrap(desk.structure.box(onLineOf: text.range(of: "example.org").location, in: text))
        XCTAssertEqual(text.substring(with: NSRange(location: box, length: 3)), "[ ]")
        XCTAssertTrue(desk.toggleTask(at: box))
        XCTAssertEqual(desk.source, source.replacingOccurrences(of: "[ ]", with: "[x]"))
        XCTAssertFalse(view.isEditable)
        XCTAssertTrue(desk.dirty)
        XCTAssertTrue(desk.sourceEditor === editor)
        desk.changed()
    }

    func testADropGoesBesideTheSignsThatThePageHides() async throws {
        let source = "---\ntags: [海]\n---\n## 題\n> - [ ] 項目\n1. 一つ\nこの**太い**字と[[海|うみ]]と![[図.png]]と[外](https://example.com)\n"
        let markdown = try await parsed(source), text = source as NSString
        /// The text around the place where a drop over the first letters of a part comes to.
        func dropped(_ part: String, _ inside: Int = 0) -> String {
            let place = markdown.opening(at: text.range(of: part).location + inside, in: text)
            return text.replacingCharacters(in: NSRange(location: place, length: 0), with: "¦")
        }
        func lands(_ at: String, _ part: String, _ inside: Int = 0) {
            XCTAssertTrue(dropped(part, inside).contains(at), "\(part) \(inside): " + dropped(part, inside))
        }
        for inside in 0...3 { lands("## ¦題", "## 題", inside) }
        for inside in [0, 1, 2, 3, 5, 7, 8] { lands("> - [ ] ¦項目", "> - [ ]", inside) }
        for inside in 0...2 { lands("1. ¦一つ", "1. 一つ", inside) }
        lands("項¦目", "目")
        lands("この¦**太い**", "**太い")
        lands("太¦い", "い**")
        for inside in 1...3 { lands("字と¦[[海|うみ]]", "[[海|", inside) }
        lands("[[海|うみ]]¦と", "み]]", 1)
        for inside in 1...3 { lands("と¦![[図.png]]と", "![[図", inside) }
        for inside in 1...2 { lands("と¦[外](", "[外]", inside) }
        for inside in [0, 2, 8] { lands("---¦\n## 題", "---\ntags", inside) }
    }

    func testADropKeepsToBlankLinesAndGoesBesideLinksInTheSourceToo() async throws {
        let source = "海\n\n[![図](a.png)](https://example.com) と https://example.org/a です\n[遠い\n島](島.md)\n\n終わり"
        let markdown = try await parsed(source), text = source as NSString
        let blank = text.range(of: "\n\n").location + 1
        XCTAssertEqual(markdown.opening(at: blank, in: text), blank)
        XCTAssertEqual(markdown.besideLink(blank), blank)
        XCTAssertEqual(Markdown.besideLink(blank, in: text), blank)
        // The end of a line and that of the note.
        for place in [1, text.length] {
            XCTAssertEqual(markdown.opening(at: place, in: text), place)
            XCTAssertEqual(Markdown.besideLink(place, in: text), place)
        }
        let link = text.range(of: "[![図](a.png)](https://example.com)"), address = text.range(of: "https://example.org/a")
        for (whole, near, edge) in [(link, link.location + 4, link.location), (link, NSMaxRange(link) - 3, NSMaxRange(link)),
                                    (address, address.location + 2, address.location), (address, NSMaxRange(address) - 1, NSMaxRange(address))] {
            XCTAssertTrue(NSLocationInRange(near, whole))
            XCTAssertEqual(markdown.opening(at: near, in: text), edge)
            XCTAssertEqual(markdown.besideLink(near), edge)
            XCTAssertEqual(Markdown.besideLink(near, in: text), edge)
        }
        // A link over two lines.
        let long = text.range(of: "[遠い\n島](島.md)")
        XCTAssertEqual(markdown.opening(at: NSMaxRange(long) - 2, in: text), NSMaxRange(long))
        XCTAssertEqual(markdown.opening(at: long.location + 3, in: text), long.location)
        XCTAssertEqual(markdown.opening(at: text.range(of: "島]").location, in: text), long.location)
        XCTAssertEqual(Markdown.besideLink(3, in: "a [[海|うみ]]" as NSString), 2)
        XCTAssertEqual(Markdown.besideLink(4, in: "- [ ] 海" as NSString), 4)
    }

    @MainActor
    func testAPlaceBelowTheLastLineIsToldFromOneInTheText() throws {
        for words in ["海\n\n山", "海\n山\n"] {
            let page = LongPage(words), last = try XCTUnwrap(page.place(of: page.text.length))
            XCTAssertFalse(page.isBelowText(CGPoint(x: 5, y: page.textTop + 2)))
            XCTAssertFalse(page.isBelowText(CGPoint(x: 5, y: last.top + last.height / 2)))
            XCTAssertTrue(page.isBelowText(CGPoint(x: 5, y: last.top + last.height + 40)))
        }
    }

    @MainActor
    func testATickLeavesTheReadingViewWithOtherNotesWhereItIs() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let source = "![[海]]\n\n- [ ] 一つ\n- [ ] 二つ\n"
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "海.md", "text": "海の記録\n", "version": ""])
        try await desk.core.run("save", ["path": "旅.md", "text": source, "version": ""])
        try await desk.core.run("index")
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        desk.mode = .read
        let view = UITextView(usingTextLayoutManager: true), editor = Editor.Coordinator(desk, preview: false)
        view.text = source
        view.isEditable = false
        editor.view = view
        editor.document = desk.document
        editor.buffer.observe(view.textStorage)
        desk.editor = editor
        func settle(_ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done())
        }
        try await settle { desk.annotationsReady && desk.embedRequest?.indexing == false }
        await desk.loadEmbeds()
        let page = try XCTUnwrap(desk.reading)
        XCTAssertTrue(page.text.contains("海の記録"))
        let reader = UITextView(usingTextLayoutManager: true), shown = Editor.Coordinator(desk, preview: false)
        reader.text = page.text
        shown.view = reader
        shown.document = desk.document
        shown.mode = .read
        let box = try XCTUnwrap(desk.structure.box(onLineOf: (source as NSString).range(of: "二つ").location, in: source as NSString))
        XCTAssertTrue(desk.toggleTask(at: box))
        // The box is ticked at once, and the other note stays between the lines.
        let ticked = page.text.replacingOccurrences(of: "- [ ] 二つ", with: "- [x] 二つ")
        XCTAssertEqual(desk.reading?.text, ticked)
        XCTAssertNil(desk.embedRequest)
        // The looks of the page are there before those of the new text.
        XCTAssertFalse(desk.looksReady)
        shown.reading = desk.reading
        reader.textStorage.become(ticked)
        shown.decorate()
        let mark = (ticked as NSString).range(of: "[x]").location
        XCTAssertEqual(reader.textStorage.attribute(.glyph, at: mark, effectiveRange: nil) as? String, "☑")
        await desk.loadEmbeds()
        XCTAssertEqual(desk.reading?.text, ticked)
        try await settle { desk.embedRequest?.indexing == false }
        await desk.loadEmbeds()
        XCTAssertEqual(desk.reading?.text, ticked)
        XCTAssertEqual(desk.source, source.replacingOccurrences(of: "- [ ] 二つ", with: "- [x] 二つ"))
        // Another change begins the page anew.
        desk.changed()
        XCTAssertNil(desk.reading)
        XCTAssertNil(page.replacing(NSRange(location: box, length: 3), with: ""))
        // Only what differs is written into a page.
        let storage = NSTextStorage(string: "海🌸の\n記録")
        for next in ["海🌷の\n記録", "海🌷の\n\n記録👍🏽", "", "朝"] {
            storage.become(next)
            XCTAssertEqual(storage.string, next)
        }
    }

    @MainActor
    func testTaskListUsesOnlySelectedTextAndClosesWithoutChangingNote() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        let selected = "- [ ] **資料**を送る\n- [x] 済み\n"
        let text = "- [ ] 範囲外 👨🏽‍💻\n" + selected + "- [ ] 範囲外\n"
        let note = try await desk.core.get(Note.self, "save", ["path": "日誌.md", "version": "", "text": text])
        desk.ready = true
        desk.note = note
        desk.source = text
        desk.selection = (text as NSString).range(of: selected)
        desk.panel = .commands
        desk.command(action: "taskList")
        try await waitForDesk(desk)
        XCTAssertEqual(desk.panel, .commandList)
        XCTAssertEqual(desk.commandList?.items.map(\.title), ["**資料**を送る"])
        XCTAssertNil(desk.proposal)
        desk.panel = nil
        XCTAssertNil(desk.commandList)
        let saved = try await desk.core.get(Note.self, "read", ["path": note.path])
        XCTAssertEqual(saved.version, note.version)
        XCTAssertEqual(saved.text, text)
    }

    func testNativeCommandRequiresApproval() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let core = Core(root: root, external: false)
        let path = "仕事/日誌.md"
        let source = "# 日本語 👨🏽‍💻\n・香川\n・讃岐\n"
        let created = try await core.get(Note.self, "save", ["path": path, "version": "", "text": source])
        var structure = try await core.get(Markdown.self, "parse", ["text": source])
        structure.toUTF16(in: source)
        XCTAssertEqual(structure.headings.first?.start, 0)
        let begin = try XCTUnwrap(source.firstIndex(of: "・"))
        let started = DispatchTime.now().uptimeNanoseconds
        let result = try await core.get(CommandResult.self, "command", [
            "path": path, "version": created.version, "command": "markdownList",
            "start": source[..<begin].utf8.count, "end": source.utf8.count
        ])
        let elapsedUs = (DispatchTime.now().uptimeNanoseconds - started) / 1_000
        guard case .proposal(let proposal) = result else { return XCTFail("置換提案が必要です") }
        let current = try await core.get(Note.self, "read", ["path": path])
        XCTAssertEqual(current.text, source)
        let saved = try await core.get(Note.self, "approve", ["id": proposal.id])
        XCTAssertEqual(saved.text, "# 日本語 👨🏽‍💻\n- 香川\n- 讃岐\n")
        print("Sanukite markdown-list first bundled command \(elapsedUs) us")
        let history = try await core.get([Proposal].self, "appliedProposals")
        XCTAssertEqual(history.first?.id, proposal.id)
        XCTAssertEqual(history.first?.version, created.version)
        let restored = try await core.get(Note.self, "undo", ["id": proposal.id])
        XCTAssertEqual(restored.text, source)
    }

    @MainActor
    func testOtherNotesStayBesideTheTextWhileSomebodyWrites() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let desk = Desk(), editor = InsertRecorder()
        desk.core = Core(root: root, external: false)
        for (name, text) in [("海.md", "海の記録\n"), ("旅.md", "![[海]]\n")] {
            try await desk.core.run("save", ["path": name, "text": text, "version": ""])
        }
        try await desk.core.run("index")
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        desk.editor = editor
        desk.mode = .live
        desk.splitPreview = true
        func settle(_ line: UInt = #line, _ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(), line: line)
        }
        func write(_ text: String) {
            desk.changed()
            desk.snapshot(text, marked: false)
        }
        try await settle { desk.embedRequest?.indexing == false }
        await desk.loadEmbeds()
        let page = try XCTUnwrap(desk.reading)
        XCTAssertTrue(page.text.contains("海の記録"))
        // The old page stays until the next one is ready.
        desk.changed()
        XCTAssertNil(desk.embedRequest)
        await desk.loadEmbeds()
        XCTAssertEqual(desk.reading?.id, page.id)
        desk.snapshot("![[海]]\n続き\n", marked: false)
        try await settle { desk.embedRequest?.indexing == false }
        XCTAssertEqual(desk.reading?.id, page.id)
        XCTAssertFalse(desk.pageIsCurrent)
        await desk.loadEmbeds()
        XCTAssertTrue(desk.pageIsCurrent)
        XCTAssertEqual(desk.reading?.text.contains("海の記録\n続き"), true)
        desk.mode = .read
        XCTAssertNotNil(desk.reading)
        desk.mode = .live
        // Alone on the screen, an old page would be taken for the note.
        write("![[海]]\n続き\nまた\n")
        XCTAssertNotNil(desk.reading)
        desk.mode = .read
        XCTAssertNil(desk.reading)
        desk.mode = .live
        try await settle { desk.embedRequest?.indexing == false }
        await desk.loadEmbeds()
        XCTAssertNotNil(desk.reading)
        write("続き\n")
        try await settle { desk.reading == nil }
    }

    @MainActor
    func testAPageShowsAllOfManyNotesAndCountsPicturesApart() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        let names = (1...20).map { "記録\($0)" }
        for name in names { try await desk.core.run("save", ["path": name + ".md", "text": name + "の本文\n", "version": ""]) }
        // Pictures and a note that comes twice do not take the places of others.
        let pictures = (1...9).map { "![[図\($0).png]]\n\n" }.joined()
        let text = pictures + (names + [names[0]]).map { "![[\($0)]]\n\n" }.joined()
        try await desk.core.run("save", ["path": "旅.md", "text": text, "version": ""])
        try await desk.core.run("index")
        desk.ready = true
        desk.go("旅.md")
        try await waitForDesk(desk)
        desk.mode = .read
        let deadline = ContinuousClock.now + .seconds(15)
        while desk.embedRequest?.indexing != false && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
        await desk.loadEmbeds()
        let page = try XCTUnwrap(desk.reading)
        XCTAssertEqual(page.blocks.count, 21)
        for name in names { XCTAssertTrue(page.text.contains(name + "の本文"), name) }
        // Beyond the first sixty, a note stays the link that it is.
        let many = (1...70).map { "![[記録\($0)]]" }.joined(separator: "\n") as NSString
        var looks = Markdown()
        looks.links = (1...70).map { number in
            let place = many.range(of: "![[記録\(number)]]")
            return NoteLink(target: "記録\(number)", start: place.location, end: NSMaxRange(place))
        }
        XCTAssertEqual(looks.embedLinks(in: many).count, 60)
    }

    func testLinkCandidatesCoverNotesAliasesAndHeadings() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let core = Core(root: root, external: false)
        let notes = [
            "仕事/会議.md": "---\naliases: [定例, ミーティング]\n---\n# 議題\n\n## 決定事項\n\n## 宿題 | 担当\n\n## 決定事項\n",
            "私用/会議.md": "# 町内会\n",
            "会議室の予約.md": "# 手順\n",
            "日記.md": "# 今日\n"
        ]
        for (path, text) in notes {
            try await core.run("save", ["path": path, "version": "", "text": text])
        }
        try await core.run("index")
        func ask(_ fields: [String: Any]) async throws -> [LinkCandidate] {
            try await core.get([LinkCandidate].self, "linkCandidates", fields)
        }
        // Exact titles first. The folder tells same-named notes apart.
        let names = try await ask(["query": "会議"])
        XCTAssertEqual(names.map(\.insert), ["仕事/会議", "私用/会議", "会議室の予約"])
        XCTAssertEqual(names.map(\.label), ["会議", "会議", "会議室の予約"])
        XCTAssertEqual(names.map(\.detail), ["仕事", "私用", ""])
        XCTAssertEqual(Set(names.map(\.kind)), ["note"])
        let limited = try await ask(["query": "会議", "limit": 1])
        XCTAssertEqual(limited.map(\.insert), ["仕事/会議"])
        let alias = try await ask(["query": "ミーティ"])
        XCTAssertEqual(alias, [LinkCandidate(insert: "仕事/会議|ミーティング", label: "ミーティング",
                                             detail: "仕事/会議", kind: "alias")])
        // Headings of another note. A title with link syntax cannot be a target.
        let headings = try await ask(["query": "仕事/会議#"])
        XCTAssertEqual(headings.map(\.insert), ["仕事/会議#議題", "仕事/会議#決定事項"])
        XCTAssertEqual(Set(headings.map(\.kind)), ["heading"])
        let byAlias = try await ask(["query": "定例#決定"])
        XCTAssertEqual(byAlias.map(\.insert), ["仕事/会議#決定事項"])
        // Headings of the edited note come from its unsaved text.
        let unsaved = try await ask(["query": "#下書", "path": "日記.md", "text": "# 今日\n## 下書きの見出し\n"])
        XCTAssertEqual(unsaved.map(\.insert), ["#下書きの見出し"])
        let saved = try await ask(["query": "今日", "path": "日記.md"])
        XCTAssertEqual(saved.map(\.insert), ["#今日"])
        let none = try await ask(["query": "存在しない"])
        XCTAssertTrue(none.isEmpty)
        do { _ = try await ask(["query": "a]]b"]); XCTFail("リンク記法を含む検索語は拒否される必要があります") } catch {}
    }

    func testCompletionQueryAndAttachmentTypeFollowTheBridgeRules() {
        XCTAssertEqual(Markdown.completionQuery(in: "本文 [[会議" as NSString, caret: 7), "会議")
        XCTAssertEqual(Markdown.completionQuery(in: "[[" as NSString, caret: 2), "")
        XCTAssertEqual(Markdown.completionQuery(in: "[[会議#決定" as NSString, caret: 7), "会議#決定")
        XCTAssertNil(Markdown.completionQuery(in: "本文" as NSString, caret: 2))
        XCTAssertNil(Markdown.completionQuery(in: "[[a]]b" as NSString, caret: 6))
        XCTAssertNil(Markdown.completionQuery(in: "[[a|b" as NSString, caret: 5))
        XCTAssertNil(Markdown.completionQuery(in: "[[a\nb" as NSString, caret: 5))
        // The bar is the caret. A link that was there before is replaced up to its end, and keeps the words for it.
        func completed(_ source: String, _ link: String = "[[旅/海]]") -> String? {
            let place = (source as NSString).range(of: "¦").location, text = source.replacingOccurrences(of: "¦", with: "") as NSString
            return Markdown.completion(link, in: text, caret: place).map { text.replacingCharacters(in: $0.range, with: $0.link) }
        }
        XCTAssertEqual(completed("朝 [[う¦ 夜"), "朝 [[旅/海]] 夜")
        XCTAssertEqual(completed("朝 [[う¦み]] 夜"), "朝 [[旅/海]] 夜")
        XCTAssertEqual(completed("朝 [[¦うみ|あの海]] 夜"), "朝 [[旅/海|あの海]] 夜")
        XCTAssertEqual(completed("[[う¦み|あの海]]", "[[旅/海|別の名]]"), "[[旅/海|あの海]]")
        XCTAssertEqual(completed("[[うみ¦#朝|あの海]]"), "[[旅/海#朝|あの海]]")
        XCTAssertEqual(completed("[[う¦み#朝]]"), "[[旅/海]]")
        XCTAssertEqual(completed("[[うみ¦#朝]]", "[[旅/海#夜]]"), "[[旅/海#夜]]")
        XCTAssertEqual(completed("[[う¦ [[山]]"), "[[旅/海]] [[山]]")
        XCTAssertEqual(completed("[[う¦\n山]]"), "[[旅/海]]\n山]]")
        XCTAssertNil(completed("本文¦"))
        // In a row of a table, the bar of a link has a backslash.
        XCTAssertEqual(completed("| [[う¦ | 1 |", "[[旅/海\\|別の名]]"), "| [[旅/海\\|別の名]] | 1 |")
        XCTAssertEqual(completed("  | [[う¦み\\|あの海]] |", "[[旅/海\\|別の名]]"), "  | [[旅/海\\|あの海]] |")
        XCTAssertEqual(completed("| [[うみ¦#朝\\|あの海]] |"), "| [[旅/海#朝\\|あの海]] |")
        XCTAssertEqual(Markdown.rowSafe("海|波\\|岸"), "海\\|波\\|岸")
        XCTAssertFalse(Markdown.isRow(4, in: "| 海\n本文"))
        XCTAssertEqual(Markdown.attachmentType("資料/報告.pdf#page=2"), "pdf")
        XCTAssertEqual(Markdown.attachmentType("撮影.HEIC|200"), "heic")
        XCTAssertEqual(Markdown.attachmentType("./添付/動き.gif"), "gif")
        XCTAssertNil(Markdown.attachmentType("会議#議題"))
        XCTAssertNil(Markdown.attachmentType("./仕事/会議.md#議題"))
    }

    func testAttachmentsResolveByLinkTargetAndImagesCheckContent() async throws {
        struct Picture: Decodable { let path, type, base64: String }
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let core = Core(root: root, external: false)
        func attach(_ path: String, _ bytes: Data) async throws {
            try await core.run("attach", ["path": path, "base64": bytes.base64EncodedString()])
        }
        func image(_ target: String) async throws -> Picture {
            try await core.get(Picture.self, "image", ["path": target])
        }
        func file(_ target: String) async throws -> AttachmentFile {
            try await core.get(AttachmentFile.self, "attachmentFile", ["path": target])
        }
        let webp = Data("RIFF".utf8) + Data([0x1a, 0, 0, 0]) + Data("WEBPVP8 ".utf8)
        let report = Data("%PDF-1.7\n".utf8)
        try await attach("添付/写真.webp", webp)
        try await attach("添付/撮影.heic", Data([0, 0, 0, 0x18]) + Data("ftypheic".utf8) + Data(count: 4))
        try await attach("資料/報告.pdf", report)
        try await attach("別/報告.pdf", Data("%PDF-1.4\n".utf8))
        try await attach("資料/偽物.gif", Data("<html>".utf8))
        // A wiki embed may name only the file. A Markdown link arrives as an exact "./" path.
        let found = try await image("写真.webp")
        XCTAssertEqual(found.path, "添付/写真.webp")
        XCTAssertEqual(found.type, "webp")
        XCTAssertEqual(found.base64, webp.base64EncodedString())
        let sized = try await image("撮影.heic|200")
        XCTAssertEqual(sized.path, "添付/撮影.heic")
        do { _ = try await image("./写真.webp"); XCTFail("./ は Vault 直下の完全なパスです") } catch {}
        do { _ = try await image("偽物.gif"); XCTFail("内容が拡張子と一致しない画像は拒否される必要があります") } catch {}
        do { _ = try await image("資料/報告.pdf"); XCTFail("PDF は画像として返せません") } catch {}
        do { _ = try await image("ない.png"); XCTFail("存在しない画像は拒否される必要があります") } catch {}
        let opened = try await file("資料/報告.pdf#page=2")
        XCTAssertEqual(opened.path, "資料/報告.pdf")
        XCTAssertEqual(opened.type, "pdf")
        XCTAssertEqual(opened.size, 9)
        XCTAssertEqual(try Data(contentsOf: URL(fileURLWithPath: opened.file)), report)
        let bare = try await file("写真.webp")
        XCTAssertEqual(bare.path, "添付/写真.webp")
        // Two files share the bare name, so only a path identifies one of them.
        do { _ = try await file("報告.pdf"); XCTFail("同名の添付は名前だけでは開けません") } catch {}
        do { _ = try await file("../資料/報告.pdf"); XCTFail("Vault の外は参照できません") } catch {}
        do { _ = try await file("ない.pdf"); XCTFail("存在しない添付は拒否される必要があります") } catch {}
        try await core.run("save", ["path": "記録.md", "version": "", "text": "本文"])
        do { _ = try await file("記録.md"); XCTFail("ノートは添付として開けません") } catch {}
    }

    @MainActor
    func testPicturesAndFilesBecomeAttachmentsWithNamesOfTheirOwn() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let outside = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: outside, withIntermediateDirectories: true)
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
            try? FileManager.default.removeItem(at: outside)
        }
        let desk = Desk(defaults: defaults), editor = InsertRecorder()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.editor = editor
        let report = outside.appendingPathComponent("報告.pdf"), folder = tr("Attachments") + "/"
        try Data("%PDF-1.7\n".utf8).write(to: report)
        desk.attach([.file(report)])
        try await waitForDesk(desk, inventory: true)
        try Data("%PDF-1.4\n".utf8).write(to: report)
        desk.attach([.file(report), .file(report)])
        try await waitForDesk(desk, inventory: true)
        // Another file of the same name gets a number, and the same one is not copied twice.
        XCTAssertEqual(editor.edits.map(\.replacement), ["![[\(folder)報告.pdf]]", "![[\(folder)報告 2.pdf]]\n![[\(folder)報告 2.pdf]]"])
        XCTAssertNil(desk.progress)
        XCTAssertEqual(desk.problem, "")

        let pixel = try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="))
        let taken = try await AttachmentSource.picture { pixel }.read(now: Date(timeIntervalSince1970: 0))
        XCTAssertTrue(taken.name.hasSuffix(".png"))
        XCTAssertEqual(taken.base64, pixel.base64EncodedString())
        XCTAssertEqual(AttachmentSource.kind(of: Data([0, 0, 0, 0x18]) + Data("ftypheic".utf8)), "heic")
        XCTAssertEqual(AttachmentSource.kind(of: Data([0, 0, 0, 0x18]) + Data("ftypavif".utf8)), "avif")
        XCTAssertNil(AttachmentSource.kind(of: Data("II*".utf8)))
        // One that cannot be read does not keep the others back.
        let note = outside.appendingPathComponent("旅.md")
        try Data("本文".utf8).write(to: note)
        desk.attach([.file(note), .picture { pixel }], at: 0)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(editor.edits.count, 3)
        XCTAssertTrue(editor.edits.last?.replacement.hasPrefix("![[" + folder) == true)
        // The word about the one that stays outside names it, and goes by itself.
        XCTAssertEqual(desk.news?.text, tr("“{0}” could not be attached. {1}", "旅.md", tr("Copy a note into the folder of the vault to open it here.")))
        XCTAssertEqual(desk.problem, "")
        // The core says why a file of another kind stays outside.
        let other = outside.appendingPathComponent("海.xyz")
        try Data("波".utf8).write(to: other)
        desk.attach([.file(other), .refused(name: "資料", reason: tr("Folders cannot be attached."))])
        try await waitForDesk(desk, inventory: true)
        let words = try XCTUnwrap(desk.news?.text).components(separatedBy: "\n")
        XCTAssertEqual(words.count, 2)
        XCTAssertTrue(words[0].contains("海.xyz"), words[0])
        XCTAssertTrue(["This file type can’t be attached.", "この種類のファイルは添付できません。"].contains { words[0].hasSuffix($0) }, words[0])
        XCTAssertEqual(words.last, tr("“{0}” could not be attached. {1}", "資料", tr("Folders cannot be attached.")))
        XCTAssertEqual(editor.edits.count, 3)
    }

    @MainActor
    func testLinksToFilesKeepTheBlockThatTheyMeetWhole() async throws {
        let desk = Desk(), editor = InsertRecorder()
        desk.ready = true
        desk.editor = editor
        /// The text after the links came to the sign, which then stands for the caret.
        func put(_ links: String, into marked: String) throws -> String {
            let sign = (marked as NSString).range(of: "¦")
            desk.source = (marked as NSString).replacingCharacters(in: sign, with: "")
            desk.selection = NSRange(location: sign.location, length: 0)
            let before = editor.edits.count
            XCTAssertTrue(desk.insertLinks(links))
            XCTAssertEqual(editor.edits.count, before + 1)
            let edit = try XCTUnwrap(editor.edits.last)
            // Nothing that was there is written again.
            XCTAssertEqual(edit.range.length, 0, marked)
            XCTAssertEqual(edit.selection.length, 0)
            let done = NSMutableString(string: desk.source)
            done.replaceCharacters(in: edit.range, with: edit.replacement)
            done.insert("¦", at: edit.selection.location)
            return done as String
        }
        let table = "🌊\n\n| 名 | 図 |\n|---|---|\n", two = "![[海.png|60]]\n![[山.png]]"
        XCTAssertEqual(try put(two, into: "海¦と山"), "海![[海.png|60]]\n![[山.png]]¦と山")
        XCTAssertEqual(try put(two, into: table + "| 海¦ | |\n\n終"), table + "| 海 ![[海.png\\|60]] ![[山.png]]¦ | |\n\n終")
        XCTAssertEqual(try put(two, into: table + "| 海 | |\n¦"), table + "| 海 | |\n\n![[海.png|60]]\n![[山.png]]¦")
        XCTAssertEqual(try put(two, into: "```\nx\n```¦\n終"), "```\nx\n```\n![[海.png|60]]\n![[山.png]]¦\n終")
        // Something that is let go over the properties goes below them.
        let noted = "---\ntags: 海\n---\n# 題", place = try await parsed(noted).opening(at: 5, in: noted as NSString)
        let marked = (noted as NSString).replacingCharacters(in: NSRange(location: place, length: 0), with: "¦")
        XCTAssertEqual(try put("[[./旅]]", into: marked), "---\ntags: 海\n---\n[[./旅]]¦\n# 題")
        // What is selected gives way to them.
        desk.source = "海と山"
        XCTAssertTrue(desk.insertLinks("![[a.png]]", at: NSRange(location: 1, length: 1)))
        XCTAssertEqual(editor.edits.last?.range, NSRange(location: 1, length: 1))
        XCTAssertEqual(editor.edits.last?.replacement, "![[a.png]]")
    }

    func testWordsAndCharactersAreCountedAsPeopleSeeThem() throws {
        let text = try XCTUnwrap(TextCounts.of("one two, three\nfour 👨🏽‍💻e\u{301}\n"))
        XCTAssertEqual(text.characters, 14 + 5 + 2)
        XCTAssertGreaterThanOrEqual(text.words, 4)
        XCTAssertFalse(text.selected)
        XCTAssertGreaterThan(try XCTUnwrap(TextCounts.of("明日は海へ行く")).words, 2)
        XCTAssertEqual(TextCounts.of("", selected: true), TextCounts(words: 0, characters: 0, selected: true))
    }

    @MainActor
    func testTypingAfterBracketsShowsCoreCandidatesForTheCurrentCaret() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "仕事/会議.md", "version": "", "text": "# 議題\n"])
        desk.note = Note(path: "日記.md", text: "", version: "")
        desk.ready = true
        let recorder = InsertRecorder()
        desk.editor = recorder
        func edit(_ text: String, caret: Int) async throws {
            desk.changed()
            desk.selection = NSRange(location: caret, length: 0)
            desk.snapshot(text, marked: false)
            let deadline = ContinuousClock.now + .seconds(3)
            while !desk.annotationsReady && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(10))
            }
            XCTAssertTrue(desk.annotationsReady)
        }
        let text = "次回は [[会"
        let caret = NSRange(location: (text as NSString).length, length: 0)
        try await edit(text, caret: caret.location)
        XCTAssertEqual(desk.matching.map(\.insert), ["仕事/会議"])
        XCTAssertEqual(desk.matching.first?.detail, "仕事")
        // The list opens next to the line where the typed name begins.
        XCTAssertEqual(desk.suggestionLine, CGRect(x: 60, y: 0, width: 1, height: 20))
        // A key accepts the chosen candidate only at the caret it was computed for.
        XCTAssertFalse(desk.completeChosen(at: NSRange(location: 0, length: 0)))
        XCTAssertFalse(desk.stepMatching(1, at: NSRange(location: 0, length: 0)))
        XCTAssertTrue(desk.stepMatching(1, at: caret))
        XCTAssertEqual(desk.matchingIndex, 0)
        XCTAssertTrue(recorder.inserted.isEmpty)
        XCTAssertTrue(desk.completeChosen(at: caret))
        XCTAssertEqual(recorder.inserted, ["[[仕事/会議]]"])
        XCTAssertTrue(desk.matching.isEmpty)
        // The list closes when the caret leaves the link without an edit.
        try await edit(text, caret: caret.location)
        XCTAssertEqual(desk.matching.count, 1)
        desk.selection = NSRange(location: 1, length: 0)
        desk.caretMoved()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertTrue(desk.matching.isEmpty)
        XCTAssertNil(desk.suggestionLine)
        // A name that no note has can be linked before its note is there.
        try await edit("[[旅先", caret: 4)
        XCTAssertEqual(desk.matching.map(\.label), [tr("Link to a new note: {0}", "旅先")])
        XCTAssertTrue(desk.completeChosen(at: NSRange(location: 4, length: 0)))
        XCTAssertEqual(recorder.inserted.last, "[[旅先]]")
        // Outside an open link the core is not asked and nothing is offered.
        try await edit(text + "]] の件", caret: caret.location + 5)
        XCTAssertTrue(desk.matching.isEmpty)
        XCTAssertFalse(desk.completeChosen(at: NSRange(location: caret.location + 5, length: 0)))
        // Brackets in code begin no link, so that a key there keeps its own meaning.
        for (code, typed) in [("```\nm = [[", "```\nm = [["), ("~~~sh\n[[ -f x ]]\n~~~\n", "~~~sh\n[[ -f x"), ("    [[会", "    [[会"),
                              ("海 `[[会` 山", "海 `[[会")] {
            try await edit(code, caret: (typed as NSString).length)
            XCTAssertTrue(desk.matching.isEmpty, code)
            XCTAssertFalse(desk.completeChosen(at: NSRange(location: (typed as NSString).length, length: 0)))
        }
        // Behind code, and in the properties, they do.
        for (words, typed) in [("```\nx\n```\n[[会", "```\nx\n```\n[[会"), ("`x` [[会", "`x` [[会"),
                               ("---\nup: \"[[会\"\n---\n", "---\nup: \"[[会")] {
            try await edit(words, caret: (typed as NSString).length)
            XCTAssertEqual(desk.matching.map(\.insert), ["仕事/会議"], words)
        }
    }

    @MainActor
    func testTypedTagsAreOfferedAndEscapeKeepsTheListClosed() async throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
        // The note is not saved in the middle of the test.
        defaults.set(2000, forKey: "saveDelay")
        let desk = Desk(defaults: defaults)
        defer {
            desk.changed()
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        desk.core = Core(root: root, external: false)
        try await desk.core.run("save", ["path": "庭.md", "version": "", "text": "#home/garden #home\n"])
        try await desk.core.run("save", ["path": "仕事/会議.md", "version": "", "text": "# 議題\n"])
        let own = try await desk.core.get(Note.self, "save", ["path": "山.md", "version": "", "text": "#山の道 #山の道具\n"])
        try await desk.core.run("index")
        desk.note = own
        desk.ready = true
        let recorder = InsertRecorder()
        desk.editor = recorder
        func edit(_ text: String, caret: Int? = nil) async throws -> NSRange {
            let place = NSRange(location: caret ?? text.utf16.count, length: 0)
            desk.changed()
            desk.selection = place
            desk.snapshot(text, marked: false)
            let deadline = ContinuousClock.now + .seconds(3)
            while !desk.annotationsReady && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(10))
            }
            XCTAssertTrue(desk.annotationsReady)
            return place
        }
        // A tag that only this note has is offered while its text has it, and is complete once it was taken.
        let both = "#山の道 #山の道具\n"
        var caret = try await edit(both + "#山の")
        XCTAssertEqual(desk.matching.map(\.label), ["#山の道", "#山の道具"])
        XCTAssertTrue(desk.completeChosen(at: caret))
        caret = try await edit(both + "#山の道")
        XCTAssertTrue(desk.matching.isEmpty)
        XCTAssertFalse(desk.completeChosen(at: caret))
        _ = try await edit(both + "#山の")
        XCTAssertEqual(desk.matching.count, 2)
        // The saved copy still has them, and the text has not.
        _ = try await edit("#山の")
        XCTAssertTrue(desk.matching.isEmpty)

        caret = try await edit("今日は #ho")
        XCTAssertEqual(desk.matching, [LinkCandidate(insert: "home", label: "#home", detail: "1", kind: "tag"),
                                       LinkCandidate(insert: "home/garden", label: "#home/garden", detail: "1", kind: "tag")])
        // The list opens where the letters begin, and the tag takes their place in one step.
        XCTAssertEqual(desk.suggestionLine, CGRect(x: 50, y: 0, width: 1, height: 20))
        XCTAssertTrue(desk.stepMatching(1, at: caret))
        XCTAssertTrue(desk.completeChosen(at: caret))
        XCTAssertEqual(recorder.edits.last?.range, NSRange(location: 5, length: 2))
        XCTAssertEqual(recorder.edits.last?.replacement, "home/garden")
        XCTAssertEqual(recorder.edits.last?.selection, NSRange(location: 16, length: 0))
        XCTAssertTrue(recorder.inserted.isEmpty && desk.matching.isEmpty)
        // Behind a complete tag Enter breaks the line.
        caret = try await edit("今日は #home")
        XCTAssertFalse(desk.completeChosen(at: caret))
        // A late click finds the caret elsewhere and writes nothing.
        caret = try await edit("今日は #ho")
        let taken = recorder.edits.count, late = try XCTUnwrap(desk.matching.first)
        desk.selection = NSRange(location: 1, length: 0)
        desk.complete(late)
        XCTAssertEqual(recorder.edits.count, taken)
        XCTAssertTrue(desk.matching.isEmpty)
        // Code has no tags, and brackets keep their headings.
        _ = try await edit("`#ho` x", caret: 4)
        XCTAssertTrue(desk.matching.isEmpty)
        _ = try await edit("[[仕事/会議#議")
        XCTAssertEqual(desk.matching.map(\.kind), ["heading"])

        // Escape closes the list for this tag or link. The next one gets its own.
        _ = try await edit("海 #ho")
        XCTAssertEqual(desk.matching.count, 2)
        XCTAssertTrue(desk.closeMatching())
        XCTAssertFalse(desk.closeMatching())
        caret = try await edit("海 #hom")
        XCTAssertTrue(desk.matching.isEmpty)
        XCTAssertFalse(desk.completeChosen(at: caret))
        _ = try await edit("海 #hom #ho")
        XCTAssertEqual(desk.matching.count, 2)
        _ = try await edit("[[会")
        XCTAssertEqual(desk.matching.map(\.insert), ["仕事/会議"])
        XCTAssertTrue(desk.closeMatching())
        caret = try await edit("[[会議")
        XCTAssertTrue(desk.matching.isEmpty)
        XCTAssertFalse(desk.completeChosen(at: caret))
        _ = try await edit("[[会議]] [[会")
        XCTAssertEqual(desk.matching.map(\.insert), ["仕事/会議"])
    }

    func testTheCoreIsAskedForTagsOnlyNearAHash() throws {
        func found(_ text: String) throws -> (line: String, mark: Int) {
            try XCTUnwrap(Markdown.tagLine(in: text as NSString, caret: text.utf16.count))
        }
        XCTAssertEqual(try found("海 #ho").line, "海 #ho")
        XCTAssertEqual(try found("海 #ho").mark, 2)
        XCTAssertEqual(try found("朝\n海 #ho").line, "海 #ho")
        for text in ["本文", "#", "# 題", "海 #ho と", "#ho\n海", "#" + String(repeating: "あ", count: 100)] {
            XCTAssertNil(Markdown.tagLine(in: text as NSString, caret: text.utf16.count), text)
        }
    }

    func testSuggestionsStayInsideTheEditorNextToTheLine() {
        let room = CGSize(width: 400, height: 300), list = CGSize(width: 320, height: 120)
        let top = CGRect(x: 40, y: 20, width: 1, height: 20), bottom = CGRect(x: 390, y: 260, width: 1, height: 20)
        XCTAssertEqual(suggestionPlace(line: top, list: list, in: room), CGRect(x: 40, y: 44, width: 320, height: 120))
        XCTAssertEqual(suggestionPlace(line: bottom, list: list, in: room), CGRect(x: 80, y: 136, width: 320, height: 120))
        // A narrow place, such as a phone with its keyboard open, shortens the list instead of covering the line.
        let small = suggestionPlace(line: CGRect(x: 0, y: 50, width: 1, height: 20), list: list, in: CGSize(width: 300, height: 140))
        XCTAssertEqual(small, CGRect(x: 0, y: 74, width: 300, height: 66))
    }

    @MainActor
    func testLinksPreviewAttachmentsAndConfirmNewNotesWithoutOverwriting() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: root)
        }
        let desk = Desk(defaults: defaults)
        desk.core = Core(root: root, external: false)
        try await desk.core.run("attach", [
            "path": "資料/報告.pdf", "base64": Data("%PDF-1.7\n".utf8).base64EncodedString()
        ])
        desk.ready = true
        func settle() async throws {
            let deadline = ContinuousClock.now + .seconds(3)
            while desk.quickLook == nil && desk.missingLink == nil && desk.problem.isEmpty && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(10))
            }
        }
        desk.resolve("報告.pdf#page=2")
        try await settle()
        XCTAssertEqual(desk.problem, "")
        let preview = try XCTUnwrap(desk.quickLook)
        XCTAssertEqual(try Data(contentsOf: preview), Data("%PDF-1.7\n".utf8))
        desk.closeQuickLook()
        XCTAssertNil(desk.quickLook)
        desk.resolve("ない.pdf")
        try await settle()
        XCTAssertNil(desk.quickLook)
        XCTAssertTrue(desk.problem.contains("ない.pdf"))
        XCTAssertNil(desk.missingLink)
        for target in ["../outside", "https://example.org", "missing.txt", "missing.png"] {
            desk.problem = ""
            desk.resolve(target)
            try await settle()
            XCTAssertNil(desk.missingLink)
            XCTAssertFalse(desk.problem.isEmpty)
        }
        desk.problem = ""
        desk.resolve("v1.2 リリース")
        try await settle()
        let title = try XCTUnwrap(desk.missingLink)
        XCTAssertEqual(title, "v1.2 リリース.md")
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent(title).path))
        desk.missingLink = nil
        desk.resolve("資料/旅")
        try await settle()
        let created = try XCTUnwrap(desk.missingLink)
        XCTAssertEqual(created, "資料/旅.md")
        desk.createLinkedNote(created)
        try await waitForDesk(desk, inventory: true)
        XCTAssertEqual(desk.note.path, created)
        XCTAssertEqual(desk.note.text, "")
        XCTAssertFalse(desk.note.version.isEmpty)

        desk.resolve("別の端末")
        try await settle()
        let raced = try XCTUnwrap(desk.missingLink)
        try await desk.core.run("save", ["path": raced, "version": "", "text": "先に保存"])
        desk.createLinkedNote(raced)
        try await waitForDesk(desk)
        XCTAssertFalse(desk.problem.isEmpty)
        let original = try await desk.core.get(Note.self, "read", ["path": raced])
        XCTAssertEqual(original.text, "先に保存")
        XCTAssertEqual(desk.note.path, created)
    }

    func testLinksToHtmlAppsAndSourcesResolveByPathFolderOrName() throws {
        let all = ["読書/本棚/index.html", "読書/本棚/main.js", "読書/style.css", "別/本棚/index.html", "設定.json"]
        XCTAssertEqual(Source.targets("設定.json", note: "読書/読書記録.md", all: all), ["設定.json"])
        XCTAssertEqual(Source.targets("本棚/index.html|表示", note: "読書/読書記録.md", all: all), ["読書/本棚/index.html"])
        XCTAssertEqual(Source.targets("/読書/本棚/index.html#top", note: "メモ.md", all: all), ["読書/本棚/index.html"])
        XCTAssertEqual(Source.targets("index.html", note: "メモ.md", all: all),
                       ["読書/本棚/index.html", "別/本棚/index.html"])
        XCTAssertEqual(Source.targets("./読書/本棚/index.html#top", note: "メモ.md", all: all), ["読書/本棚/index.html"])
        XCTAssertEqual(Source.targets("./本棚/index.html", note: "読書/読書記録.md", all: all), [])
        XCTAssertEqual(Source.targets("無い.css", note: "メモ.md", all: all), [])
        XCTAssertEqual(Source.targets("読書/本棚/index", note: "メモ.md", all: all), [])
        XCTAssertTrue(Source.isPage("本棚/INDEX.HTM"))
        XCTAssertFalse(Source.isPage("本棚/main.js"))
        let address = try XCTUnwrap(Source.address(host: "ab12", path: "本棚/a b#c?.html"))
        XCTAssertEqual(address.absoluteString, "sanukite-app://ab12/%E6%9C%AC%E6%A3%9A/a%20b%23c%3F.html")
        XCTAssertEqual(address.host, "ab12")
        XCTAssertNotEqual(Source.host(), Source.host())
    }

    func testOnlyWellFormedMessagesOfThePageItselfReachTheApp() throws {
        func sender(main: Bool = true, scheme: String = Source.scheme, host: String = "ab12", port: Int = 0) -> PageMessage.Sender {
            PageMessage.Sender(mainFrame: main, scheme: scheme, host: host, port: port)
        }
        func read(_ body: Any, _ from: PageMessage.Sender? = nil) -> PageMessage? {
            PageMessage(body, from: from ?? sender(), host: "ab12")
        }
        let edit: [String: Any] = ["seq": 3, "call": "proposeEdit", "id": "n", "version": "v", "text": "本文 🌸\u{2028}"]
        let message = try XCTUnwrap(read(edit))
        XCTAssertEqual(message.seq, 3)
        XCTAssertEqual(message.request as? [String: String],
                       ["call": "proposeEdit", "id": "n", "version": "v", "text": "本文 🌸\u{2028}"])
        XCTAssertNotNil(read(["seq": 1, "call": "pickNote"]))
        XCTAssertNotNil(read(["seq": 2, "call": "readNote", "id": "n"]))
        // A frame, another page, an earlier display of the same page.
        XCTAssertNil(read(edit, sender(main: false)))
        XCTAssertNil(read(edit, sender(scheme: "https")))
        XCTAssertNil(read(edit, sender(host: "cd34")))
        XCTAssertNil(read(edit, sender(host: "")))
        XCTAssertNil(read(edit, sender(port: 8080)))
        XCTAssertNil(PageMessage(edit, from: sender(host: ""), host: ""))
        // Another operation, a field too many or too few, or one of another kind.
        for (name, value) in [("call", "approve"), ("root", "/"), ("id", 5), ("text", ["a"]), ("seq", "3"),
                              ("seq", true), ("seq", Double.nan), ("version", NSNull())] as [(String, Any)] {
            var changed = edit
            changed[name] = value
            XCTAssertNil(read(changed), name)
        }
        for name in edit.keys {
            var changed = edit
            changed[name] = nil
            XCTAssertNil(read(changed), name)
        }
        XCTAssertNil(read("pickNote"))
        XCTAssertNil(read([edit]))
        var large = edit
        large["text"] = String(repeating: "a", count: PageMessage.limit - 2)
        XCTAssertNotNil(read(large))
        large["text"] = String(repeating: "あ", count: PageMessage.limit / 3)
        XCTAssertNil(read(large))

        XCTAssertEqual(Source.author("app/読書/本棚/index.html/0f3a"), tr("HTML App") + " · 読書/本棚/index.html")
        XCTAssertEqual(Source.author("app/0f3a"), "app/0f3a")
        XCTAssertEqual(Source.author("mcp"), "mcp")
    }

    @MainActor
    func testHtmlPagesOpenWithoutScriptsAndSourcesKeepTheirBytes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let folder = root.appendingPathComponent("読書/本棚")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let html = "<!doctype html>\r\n<link rel=\"stylesheet\" href=\"style.css\">\r\n<p>本棚 📚</p>\r\n<script src=\"main.js\"></script>\r\n"
        let entry = folder.appendingPathComponent("index.html")
        try Data(html.utf8).write(to: entry)
        try Data("p { color: teal }\n".utf8).write(to: folder.appendingPathComponent("style.css"))
        try Data("document.title = '動いた'\n".utf8).write(to: folder.appendingPathComponent("main.js"))
        try Data("# 読書記録\n\n[[本棚/index.html]]\n".utf8).write(to: root.appendingPathComponent("読書/読書記録.md"))
        let desk = Desk()
        let core = Core(root: root, external: false)
        desk.core = core
        desk.ready = true
        func settle(_ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(3)
            while !done() && desk.problem.isEmpty && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(10))
            }
        }
        desk.listSources()
        try await settle { desk.panel == .sources }
        XCTAssertEqual(desk.sources.sorted(), ["読書/本棚/index.html", "読書/本棚/main.js", "読書/本棚/style.css"])

        desk.openSource("読書/本棚/index.html")
        try await settle { desk.panel == .app }
        XCTAssertEqual(desk.problem, "")
        let page = try XCTUnwrap(desk.page)
        XCTAssertEqual(page.start, "index.html")
        XCTAssertTrue(page.scripts)
        // They wait for the permission of the person. PageScriptTests gives it.
        XCTAssertTrue(page.canGrant)
        XCTAssertFalse(page.granted || desk.pageRuns)
        XCTAssertEqual(page.sources.sorted(), ["読書/本棚/index.html", "読書/本棚/main.js", "読書/本棚/style.css"])
        XCTAssertFalse(desk.showsSource)
        // The host asks for every file under the policy that runs no script.
        let served = try await core.get(PageAsset.self, "appAsset",
            ["session": page.session, "path": "/index.html", "static": true])
        XCTAssertEqual(served.type, "text/html; charset=utf-8")
        XCTAssertEqual(Data(base64Encoded: served.base64), Data(html.utf8))
        XCTAssertTrue(served.policy.contains("script-src 'none'"))
        do {
            _ = try await core.get(PageAsset.self, "appAsset",
                ["session": page.session, "path": "/../%E8%AA%AD%E6%9B%B8%E8%A8%98%E9%8C%B2.md", "static": true])
            XCTFail("a file outside the page was served")
        } catch {}
        // Looking at the page and its source changes no byte.
        XCTAssertEqual(try Data(contentsOf: entry), Data(html.utf8))
        XCTAssertEqual(desk.sourceFile?.text, html.replacingOccurrences(of: "\r\n", with: "\n"))

        desk.showPage(false)
        XCTAssertTrue(desk.showsSource)
        desk.sourceText = try XCTUnwrap(desk.sourceFile?.text).replacingOccurrences(of: "本棚 📚", with: "本棚 📚 と積読")
        desk.sourceDirty = true
        // Unsaved source keeps the panel open until the person decides.
        desk.closePanel()
        XCTAssertEqual(desk.panel, .app)
        XCTAssertTrue(desk.sourceLeaving)
        desk.sourceLeaving = false
        desk.sourceNext = nil
        desk.saveSource()
        try await settle { !desk.sourceDirty && desk.page != nil && desk.page?.session != page.session }
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(try String(contentsOf: entry, encoding: .utf8), html.replacingOccurrences(of: "本棚 📚", with: "本棚 📚 と積読"))
        XCTAssertNotEqual(desk.page?.session, page.session)
        desk.closePanel()
        XCTAssertNil(desk.panel)
        XCTAssertNil(desk.page)
        XCTAssertNil(desk.sourceFile)
    }

    @MainActor
    func testCommandsOverUnsavedSourceWaitForTheDecisionAndASecondSaveIsIgnored() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let sheet = root.appendingPathComponent("style.css")
        let saved = "p { color: teal }\n", edited = "p { color: navy }\n"
        try Data(saved.utf8).write(to: sheet)
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        func settle(_ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(3)
            while !done() && desk.problem.isEmpty && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(10))
            }
        }
        desk.openSource("style.css")
        try await settle { desk.panel == .app }
        XCTAssertEqual(desk.problem, "")
        XCTAssertEqual(desk.sourceFile?.text, saved)

        // A command of the menu or the keyboard asks for another panel over unsaved source.
        desk.sourceText = edited
        desk.sourceDirty = true
        desk.present(.library)
        XCTAssertEqual(desk.panel, .app)
        XCTAssertTrue(desk.sourceLeaving)
        desk.sourceLeaving = false
        desk.settleSource(save: false)
        XCTAssertEqual(desk.panel, .library)
        XCTAssertNil(desk.sourceFile)
        XCTAssertEqual(try String(contentsOf: sheet, encoding: .utf8), saved)

        // A command that moves to another note waits the same way, and runs after the save.
        desk.openSource("style.css")
        try await settle { desk.panel == .app && desk.sourceFile != nil }
        XCTAssertEqual(desk.problem, "")
        desk.sourceText = edited
        desk.sourceDirty = true
        let moved = Mark()
        desk.transition { moved.done = true }
        XCTAssertTrue(desk.sourceLeaving)
        XCTAssertFalse(desk.busy)
        XCTAssertFalse(moved.done)
        desk.sourceLeaving = false
        desk.settleSource(save: true)
        // A second save arrives while the first is in flight. It would send the replaced version.
        desk.saveSource()
        try await settle { moved.done }
        XCTAssertEqual(desk.problem, "")
        XCTAssertTrue(moved.done)
        XCTAssertFalse(desk.sourceDirty)
        XCTAssertEqual(desk.sourceFile?.text, edited)
        XCTAssertEqual(try String(contentsOf: sheet, encoding: .utf8), edited)
    }

    @MainActor
    func testUnsavedSourceIsOfferedAgainAfterTheAppEnded() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer {
            KeptSource.forget("style.css", in: root.lastPathComponent)
            try? FileManager.default.removeItem(at: root)
        }
        let sheet = root.appendingPathComponent("style.css"), saved = "p { color: teal }\n", edited = "p { color: navy }\n"
        try Data(saved.utf8).write(to: sheet)
        func kept() -> [String] { KeptSource.all().filter { $0.vault == root.lastPathComponent }.map(\.text) }
        func opened() async throws -> Desk {
            let desk = Desk()
            desk.core = Core(root: root, external: false)
            desk.ready = true
            desk.openSource("style.css")
            let deadline = ContinuousClock.now + .seconds(15)
            while desk.panel != .app && desk.problem.isEmpty && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(desk.problem, "")
            return desk
        }
        func settle(_ done: () -> Bool) async throws {
            let deadline = ContinuousClock.now + .seconds(15)
            while !done() && ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done())
        }
        func write(_ desk: Desk) {
            desk.sourceText = edited
            desk.sourceDirty = true
        }
        var desk = try await opened()
        desk.keepSource()
        XCTAssertEqual(kept(), [])
        write(desk)
        desk.keepSource()
        XCTAssertEqual(kept(), [edited])
        // Another window leaves the changes to the one that they are written in.
        let other = try await opened()
        XCTAssertFalse(other.sourceDirty)
        other.endSource()
        // The app ends without a word.
        desk.endSource()

        desk = try await opened()
        XCTAssertTrue(desk.sourceDirty && desk.showsSource)
        XCTAssertEqual(desk.sourceText, edited)
        XCTAssertEqual(desk.sourceNotice, tr("Your unsaved changes from last time are here."))
        XCTAssertEqual(try String(contentsOf: sheet, encoding: .utf8), saved)
        desk.saveSource()
        try await settle { !desk.sourceDirty }
        XCTAssertEqual(try String(contentsOf: sheet, encoding: .utf8), edited)
        XCTAssertEqual(kept(), [])

        // What came into the file since is not written over, and who discards the changes is not asked again.
        try Data(saved.utf8).write(to: sheet)
        desk.endSource()
        desk = try await opened()
        write(desk)
        desk.keepSource()
        desk.endSource()
        let newer = "p { color: red }\n"
        try Data(newer.utf8).write(to: sheet)
        desk = try await opened()
        XCTAssertEqual(desk.sourceText, edited)
        XCTAssertTrue(desk.sourceNotice.contains(tr("The file was also edited elsewhere.")))
        desk.saveSource()
        try await settle { !desk.problem.isEmpty && !desk.sourceSaving }
        XCTAssertEqual(try String(contentsOf: sheet, encoding: .utf8), newer)
        XCTAssertEqual(kept(), [edited])
        desk.closePanel()
        desk.settleSource(save: false)
        XCTAssertNil(desk.panel)
        XCTAssertEqual(kept(), [])
        desk = try await opened()
        XCTAssertEqual(desk.sourceText, newer)
        XCTAssertFalse(desk.sourceDirty)
        desk.endSource()
    }
}

/// Stands for a service. Each sync goes on until it may end.
@MainActor
private final class FakeService {
    private(set) var begun = 0
    /// How many syncs may end.
    var ends = 0
    var answer: Result<SyncResult, Error> = .success(
        SyncResult(pending: 0, conflicts: 0, drafts: 0, received: 0, held: 0, review: false))
    func sync(_ run: SyncRun) async throws -> SyncResult {
        begun += 1
        let turn = begun
        while ends < turn {
            guard !run.stopped else { throw CancellationError() }
            try await Task.sleep(for: .milliseconds(5))
        }
        return try answer.get()
    }
}

@MainActor
private final class Mark {
    var done = false
    var words = ""
    var address: URL?
}

/// A page of text without a window.
@MainActor private final class LongPage: NotePage {
    let text: NSTextStorage
    private let content = NSTextContentStorage(), layout = NSTextLayoutManager(), glyphs = GlyphParagraphs()
    var pageTop: CGFloat = 0
    let pageHeight: CGFloat = 300, lastTop: CGFloat = 100_000, textTop: CGFloat = 20
    var caretPlace = 0
    var handMoves = false
    var textLayoutManager: NSTextLayoutManager? { layout }
    init(_ words: String) {
        text = NSTextStorage(string: words, attributes: [.font: UIFont.systemFont(ofSize: 17)])
        content.textStorage = text
        content.addTextLayoutManager(layout)
        content.delegate = glyphs
        layout.delegate = glyphs
        layout.textContainer = NSTextContainer(size: CGSize(width: 300, height: 0))
    }
    func turn(to top: CGFloat) { pageTop = top }
}

/// An editor that only counts how often its text gets its looks.
@MainActor
private final class LooksRecorder: EditorLink {
    var text = "", painted = 0
    func restyle(_ change: LookChange?) { painted += 1 }
    func replace(_ edit: NoteEdit) -> Bool { false }
    func tick(_ range: NSRange, _ value: String) -> Bool { false }
    func capture() {}
    func insert(_ value: String, completion: Bool) {}
    func undo() {}
    func redo() {}
    func focus() {}
    func find(replace: Bool) {}
    func findMatch(_ step: Int) {}
    func line(at offset: Int) -> CGRect? { nil }
}

@MainActor
private final class InsertRecorder: EditorLink {
    var inserted: [String] = []
    var snippets: [String] = []
    var edits: [NoteEdit] = []
    func replace(_ edit: NoteEdit) -> Bool { edits.append(edit); return true }
    func tick(_ range: NSRange, _ value: String) -> Bool { false }
    func capture() {}
    func insert(_ value: String, completion: Bool) {
        if completion { inserted.append(value) } else { snippets.append(value) }
    }
    func undo() {}
    func redo() {}
    private(set) var focused = 0
    func focus() { focused += 1 }
    var hasKeyboard = false
    private(set) var released = 0
    func letGo() { released += 1 }
    func find(replace: Bool) {}
    func findMatch(_ step: Int) {}
    func line(at offset: Int) -> CGRect? { CGRect(x: offset * 10, y: 0, width: 1, height: 20) }
}
