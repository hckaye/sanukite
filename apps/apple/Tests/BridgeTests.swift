import XCTest
import UIKit
@testable import Sanukite

final class BridgeTests: XCTestCase {
    #if SANUKITE_SYNC_TEST && targetEnvironment(simulator)
    func testServerSyncRequiresApprovalAfterReopen() async throws {
        let staged = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("generated/test-invite")
        let invite = try String(contentsOf: staged, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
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
        parsed.styles(in: visible, reading: true) { kind, range in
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
        let editor = Editor.Coordinator(desk)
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
    private func waitForDesk(_ desk: Desk) async throws {
        let deadline = ContinuousClock.now + .seconds(3)
        while (desk.busy || desk.searching) && ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertFalse(desk.busy || desk.searching)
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
}
