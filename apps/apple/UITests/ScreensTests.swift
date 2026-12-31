import XCTest

/// Takes pictures of the iPhone and iPad app for scripts/screens/ios.sh, which puts the invented
/// Vault in place and names the folder for the pictures. Without that folder nothing runs here.
/// A step that finds no button leaves the pictures of the other steps.
final class ScreensTests: XCTestCase {
    private let app = XCUIApplication()
    private var folder = ""
    private var look = ""
    private var number = 0

    override func setUpWithError() throws {
        let environment = ProcessInfo.processInfo.environment
        folder = environment["SANUKITE_SCREENS"] ?? ""
        look = environment["SANUKITE_LOOK"] ?? "ja-light"
        try XCTSkipIf(folder.isEmpty, "No folder for pictures")
        continueAfterFailure = true
    }

    func testTour() throws {
        if look == "first-launch" {
            start(language: "ja", theme: "light", vault: nil)
            picture("first")
            return
        }
        let parts = look.split(separator: "-").map(String.init)
        start(language: parts[0], theme: parts[1], vault: "研究ノート")
        let japanese = parts[0] == "ja"
        func word(_ ja: String, _ en: String) -> String { japanese ? ja : en }
        let close = word("閉じる", "Close")

        picture("start")
        if tap(word("ノートを開く", "Open Note")) || tap(word("検索", "Search")) {
            picture("open-note")
            type("海辺のフィールドワーク")
            picture("search")
            let row = app.descendants(matching: .any)
                .matching(NSPredicate(format: "label BEGINSWITH %@", "プロジェクト/海辺")).firstMatch
            let named = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "海辺のフィールドワーク")).firstMatch
            if row.waitForExistence(timeout: 3), row.isHittable { row.tap() }
            else if named.exists, named.isHittable { named.tap() }
            pause(2)
        }
        shut(close)
        picture("live")
        command("reading view", "read")
        app.swipeUp()
        app.swipeUp()
        picture("read-end")
        command("live preview", nil)
        for (words, name) in [("find in note", "find"), ("outline and links", "outline"), ("graph view", "graph"),
                              ("tags", "tags"), ("bookmarks", "bookmarks"), ("properties", "properties"),
                              ("drafts and history", "history"), ("change history", "changes"),
                              ("manage vaults", "vaults"), ("sync settings", "sync"),
                              ("daily notes and templates", "daily-notes")] {
            command(words, name)
            shut(close)
        }
        if tap(word("コマンドを開く", "Open Commands")) {
            picture("commands")
            shut(close)
        }
        if tap(word("設定", "Settings")) {
            picture("settings")
            app.swipeUp()
            picture("settings-end")
            shut(close)
        }
        if tap(word("新規ノート", "New Note")) {
            picture("new-note")
            let editor = app.textViews.firstMatch
            if editor.waitForExistence(timeout: 5) {
                editor.tap()
                pause(1.5)
                picture("typing")
                editor.typeText("[[")
                pause(1)
                picture("link-suggestions")
            }
        }
        XCUIDevice.shared.orientation = .landscapeLeft
        pause(1.5)
        picture("landscape")
        XCUIDevice.shared.orientation = .portrait
    }

    private func start(language: String, theme: String, vault: String?) {
        app.launchEnvironment["SANUKITE_LANGUAGE"] = language
        app.launchArguments = ["-theme", theme, "-AppleLanguages", "(\(language))"]
        if let vault { app.launchArguments += ["-vault", vault] }
        if let size = ProcessInfo.processInfo.environment["SANUKITE_TEXT_SIZE"] {
            app.launchArguments += ["-UIPreferredContentSizeCategoryName", size]
        }
        app.launch()
        pause(5)
    }
    private func pause(_ seconds: TimeInterval) { Thread.sleep(forTimeInterval: seconds) }
    private func picture(_ name: String) {
        print("Step \(name) at \(Date())")
        pause(0.8)
        number += 1
        let kind = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        let file = String(format: "%@/%@-%@-%02d-%@.png", folder, kind, look, number, name)
        do { try XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: file)) }
        catch { XCTFail("Could not write \(file): \(error)") }
    }
    @discardableResult private func tap(_ label: String) -> Bool {
        let button = app.buttons[label].firstMatch
        guard button.waitForExistence(timeout: 4), button.isHittable else {
            print("No button \(label)")
            return false
        }
        button.tap()
        pause(1)
        return true
    }
    private func type(_ text: String) {
        let field = app.textFields.firstMatch
        guard field.waitForExistence(timeout: 4) else { return }
        field.tap()
        field.typeText(text)
        pause(1)
    }
    /// Runs a command by its English name, which finds it in either language.
    private func command(_ words: String, _ name: String?) {
        guard tap("コマンドを開く") || tap("Open Commands") else { return }
        let search = app.textFields["commands.search"]
        guard search.waitForExistence(timeout: 4) else { return }
        search.tap()
        search.typeText(words + "\n")
        pause(1.5)
        if let name { picture(name) }
    }
    private func shut(_ close: String) {
        let button = app.navigationBars.buttons[close].firstMatch
        if button.exists, button.isHittable { button.tap() }
        pause(0.8)
    }
}
