import WebKit
import XCTest
@testable import Sanukite

/// The scripts of an HTML app of the vault, in the web view that the app shows. The desk has no
/// window here, so a test closes what would lie over the page itself.
final class PageScriptTests: XCTestCase {
    @MainActor
    private func open(_ files: [String: String], _ entry: String) async throws -> Desk {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        for (path, text) in files {
            let file = root.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: file)
        }
        let desk = Desk()
        desk.core = Core(root: root, external: false)
        desk.ready = true
        desk.openSource(entry)
        try await settle(desk) { desk.panel == .app }
        return desk
    }
    @MainActor
    private func settle(_ desk: Desk, _ done: @MainActor () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(30)
        while ContinuousClock.now < deadline {
            if await done() || !desk.problem.isEmpty { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTAssertEqual(desk.problem, "")
    }
    @MainActor
    private func allow(_ desk: Desk) async throws {
        desk.runPage()
        guard case .grant? = desk.pageRun.sheet else { return XCTFail("nothing asked for the permission") }
        desk.grantPage()
        desk.pageSheetClosed()
        try await settle(desk) { desk.pageRun.running || desk.pageRun.leaky }
        XCTAssertFalse(desk.pageRun.leaky, "the web view was not seen to stay inside the page")
        XCTAssertTrue(desk.pageRun.running)
    }
    @MainActor
    private func text(_ view: WKWebView?) async -> String {
        let found = try? await view?.evaluateJavaScript("document.getElementById('out').textContent")
        return found as? String ?? ""
    }

    @MainActor
    func testOnlyTheAllowedVersionRunsAndAChangeOrARevocationStopsIt() async throws {
        let desk = try await open(["app/index.html": "<p id=out>still</p><script src=main.js></script>",
                                   "app/main.js": "document.title = 1\n"], "app/index.html")
        let page = try XCTUnwrap(desk.page)
        XCTAssertTrue(page.scripts && page.canGrant)
        XCTAssertFalse(page.granted)
        XCTAssertFalse(desk.pageRun.running || desk.pageRun.starting)
        // Without the question of the app nothing is allowed.
        desk.grantPage()
        XCTAssertFalse(desk.page?.granted == true)
        do {
            try await desk.core.run("appPick", ["session": page.session, "path": "memo.md"])
            XCTFail("a page that may not run got a note")
        } catch {}

        try await allow(desk)
        let display = desk.pageDisplay
        desk.stopPage()
        XCTAssertFalse(desk.pageRun.running)
        XCTAssertNotEqual(desk.pageDisplay, display)
        XCTAssertTrue(desk.page?.granted == true)
        // An allowed version starts again without a question.
        desk.runPage()
        XCTAssertNil(desk.pageRun.sheet)
        try await settle(desk) { desk.pageRun.running }
        XCTAssertTrue(desk.pageRun.running)

        try Data("document.title = 2\n".utf8).write(to: desk.core.root.appendingPathComponent("app/main.js"))
        desk.checkSource()
        try await settle(desk) { desk.page != nil && desk.page?.session != page.session }
        XCTAssertFalse(desk.pageRun.running || desk.pageRun.starting)
        XCTAssertFalse(desk.page?.granted == true)

        try await allow(desk)
        desk.revokePage()
        XCTAssertFalse(desk.pageRun.running)
        try await settle(desk) { desk.page?.granted == false }
        let again = try await desk.core.get(HtmlPage.self, "appOpen", ["path": "app/index.html"])
        XCTAssertFalse(again.granted)
        desk.closePanel()
        XCTAssertNil(desk.page)
    }

    @MainActor
    func testARunningPageReadsOnlyThePickedNoteAndItsEditWaitsForTheApproval() async throws {
        let script = """
        const out = document.getElementById('out');
        const tried = attempt => attempt.then(() => 'yes', () => 'no');
        (async () => {
          const results = [
            await tried(sanukite.readNote('memo.md')),
            await tried(fetch('https://sanukite.invalid/')),
            typeof RTCPeerConnection, typeof navigator.clipboard,
            String(document.execCommand('copy')), String(window.open('index.html')),
          ];
          sanukite.onEvent(event => { out.textContent = event.event + ' ' + event.version; });
          const note = await sanukite.pickNote();
          const read = await sanukite.readNote(note.id);
          await sanukite.proposeEdit(note.id, read.version, read.text + 'added\\n');
          results.push(note.name, String(note.id !== 'memo.md'), await tried(sanukite.proposeEdit(note.id, 'old', 'x')));
          out.textContent = results.join(' ');
        })();
        """
        let desk = try await open(["app/index.html": "<p id=out>still</p><script src=main.js></script>",
                                   "app/main.js": script, "memo.md": "one\n"], "app/index.html")
        let shown = try XCTUnwrap(desk.page), vault = try XCTUnwrap(desk.sourceVault)
        func display(run: Bool) -> (PageView, PageView.Handler, WKWebView) {
            let view = PageView(desk: desk, page: desk.page ?? shown, vault: vault, run: run, shown: true)
            let handler = view.makeCoordinator()
            return (view, handler, view.make(handler))
        }
        // Without the permission the page is drawn and its script stays off.
        let still = display(run: false)
        try await settle(desk) { await self.text(still.2) == "still" }
        try await Task.sleep(for: .milliseconds(500))
        let unchanged = await text(still.2)
        XCTAssertEqual(unchanged, "still")
        PageView.dismantle(still.2, still.1)

        try await allow(desk)
        var running: (PageView, PageView.Handler, WKWebView)? = display(run: true)
        try await settle(desk) { desk.pageRun.pick != nil }
        XCTAssertEqual(desk.pageRun.pick?.notes, ["memo.md"])
        desk.choosePageNote("memo.md")
        desk.pageSheetClosed()
        try await settle(desk) { await self.text(running?.2) != "still" }
        let results = await text(running?.2)
        XCTAssertEqual(results, "no no undefined undefined false null memo true no")

        // The edit waits, and the file is as it was.
        let id = try XCTUnwrap(desk.pageRun.waiting.first)
        guard case .review(let proposal)? = desk.pageRun.sheet else { return XCTFail("nothing asked about the edit") }
        XCTAssertEqual(proposal.id, id)
        let memo = vault.root.appendingPathComponent("memo.md")
        XCTAssertEqual(try String(contentsOf: memo, encoding: .utf8), "one\n")
        let saved = try await vault.get(Note.self, "approve", ["id": id])
        XCTAssertEqual(try String(contentsOf: memo, encoding: .utf8), "one\nadded\n")
        desk.notifyPage()
        try await settle(desk) { await self.text(running?.2) != results }
        let told = await text(running?.2)
        XCTAssertEqual(told, "saved " + saved.version)

        // The web view goes with the panel, and its process with the web view.
        weak var left = running?.2
        if let running { PageView.dismantle(running.2, running.1) }
        running = nil
        desk.closePanel()
        try await settle(desk) { left == nil }
        XCTAssertNil(left)
    }
}
