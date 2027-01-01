import XCTest

final class ProbeTests: XCTestCase {
    private let app = XCUIApplication()
    override func setUpWithError() throws {
        try XCTSkipIf((ProcessInfo.processInfo.environment["SANUKITE_SCREENS"] ?? "").isEmpty)
        continueAfterFailure = false
    }
    private func mark(_ what: String) {
        let folder = ProcessInfo.processInfo.environment["SANUKITE_SCREENS"] ?? ""
        try? Data().write(to: URL(fileURLWithPath: folder + "/" + what + "-" + "\(loop)"))
    }
    private func say(_ words: String) { print("Probe \(words) at \(Date())") }
    private func button(_ label: String) -> XCUIElement { app.buttons.matching(NSPredicate(format: "label == %@", label)).firstMatch }
    private func tap(_ label: String) {
        let query = app.buttons.matching(NSPredicate(format: "label == %@", label))
        let end = Date().addingTimeInterval(6)
        repeat {
            for index in 0..<query.count where query.element(boundBy: index).isHittable { query.element(boundBy: index).tap(); sleep(1); return }
            usleep(300_000)
        } while Date() < end
        XCTFail("No button \(label)")
    }
    private func open() {
        app.launchEnvironment["SANUKITE_LANGUAGE"] = "ja"
        app.launchArguments = ["-theme", "light", "-AppleLanguages", "(ja)", "-vault", "研究ノート"]
        app.launch()
        sleep(4)
        tap("検索")
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "海辺のフィールドワーク")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 8))
        row.tap()
        sleep(3)
        say("opened")
    }
    private func command(_ words: String) {
        tap("コマンドを開く")
        let search = app.textFields["commands.search"]
        XCTAssertTrue(search.waitForExistence(timeout: 10))
        search.tap(); search.typeText(words + "\n")
        sleep(2)
    }
    private func close() {
        let button = app.navigationBars.buttons["閉じる"].firstMatch
        if button.exists, button.isHittable { button.tap() }
        sleep(1)
    }
    private func newNote(_ name: String) {
        say("\(name): new note")
        mark("tapped")
        tap("新規ノート")
        say("\(name): tapped")
        let done = app.textViews.firstMatch.waitForExistence(timeout: 10)
        say("\(name): \(done)")
        app.textViews.firstMatch.tap()
        mark("answers")
        say("\(name): answers")
    }
    func testLoop() {
        open()
        for round in 1...30 {
            command("reading view")
            tap("設定"); app.swipeUp(); close()
            loop = round
            mark("tapped")
            tap("新規ノート")
            let done = app.textViews.firstMatch.waitForExistence(timeout: 10)
            app.textViews.firstMatch.tap()
            mark("answers")
            say("round \(round) \(done)")
            app.textViews.firstMatch.typeText("a\n")
            let old = app.buttons.matching(NSPredicate(format: "label == %@", "海辺のフィールドワーク")).firstMatch
            if old.exists { old.tap() }
            sleep(2)
        }
    }
    private var loop = 0
    func testAATour() {
        open(); command("reading view")
        for words in ["find in note", "outline and links", "graph", "tags", "drafts and history", "suggested changes", "switch vault", "properties",
                      "bookmarks", "sync and conflicts"] { command(words); close() }
        tap("コマンドを開く"); close()
        tap("設定"); app.swipeUp(); close()
        newNote("tour")
    }
    func testAFromLive() { open(); newNote("live") }
    func testBFromReading() { open(); command("reading view"); newNote("reading") }
    func testCAfterFind() { open(); command("reading view"); command("find in note"); command("graph"); close(); newNote("find") }
    func testDAfterFindInLive() { open(); command("find in note"); command("graph"); close(); newNote("find in live") }
    func testEAfterSettings() {
        open(); command("reading view")
        tap("設定"); sleep(1); app.swipeUp(); close()
        newNote("settings")
    }
    func testFAfterPanels() {
        open(); command("reading view")
        for words in ["outline and links", "graph", "tags", "switch vault", "properties", "bookmarks"] { command(words); close() }
        newNote("panels")
    }
}
