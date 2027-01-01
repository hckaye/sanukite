import XCTest

/// Takes pictures of the iPhone and iPad app for scripts/screens/ios.sh, which puts the invented
/// Vault in place and names the folder for the pictures. Without that folder nothing runs here.
/// A step that finds no button leaves the pictures of the other steps.
final class ScreensTests: XCTestCase {
    private let app = XCUIApplication()
    private var folder = ""
    private var look = ""
    private var number = 0
    private let began = Date()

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
        let begins = NSPredicate(format: "label BEGINSWITH %@", "海辺のフィールドワーク")
        if UIDevice.current.userInterfaceIdiom == .pad {
            // An upright iPad keeps its sidebar away until somebody asks for it.
            if tap(word("サイドバー", "Sidebar")) { picture("sidebar") }
            if let row = visible(app.buttons.matching(begins)) { row.tap() } else { print("No row of the note") }
            pause(2)
        } else {
            // The list of notes is a sheet, and the button for it is in the bar below the text.
            let sheet = app.navigationBars[word("ノートを開く", "Open Note")]
            for label in [word("検索", "Search"), word("ノートを開く", "Open Note")] where !sheet.exists {
                if tap(label) { _ = sheet.waitForExistence(timeout: 8) }
            }
            picture("open-note")
            if sheet.exists {
                if let field = visible(app.textFields.matching(NSPredicate(format: "placeholderValue == %@", word("ノートを検索", "Search Notes")))) {
                    write("海辺のフィールドワーク", in: field)
                }
                pause(1)
                picture("search")
                if let row = visible(app.buttons.matching(begins)) { row.tap() }
                pause(2)
            }
        }
        shut(close)
        picture("live")
        command("reading view", "read")
        for (words, name) in [("find in note", "find"), ("outline and links", "outline"), ("graph", "graph"),
                              ("tags", "tags"), ("drafts and history", "history"), ("suggested changes", "changes"),
                              ("switch vault", "vaults"), ("properties", "properties"), ("bookmarks", "bookmarks"),
                              ("sync and conflicts", "sync")] {
            // A slow simulator leaves the pictures of the last steps out, and the job still ends well.
            if Date().timeIntervalSince(began) > 900 {
                print("No time for \(name)")
                continue
            }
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
        try? Data().write(to: URL(fileURLWithPath: folder + "/tapped-tour"))
        if tap(word("新規ノート", "New Note")) {
            picture("new-note")
            let editor = app.textViews.firstMatch
            if editor.waitForExistence(timeout: 5) {
                try? Data().write(to: URL(fileURLWithPath: folder + "/answers-tour"))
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
    /// The first element of several that somebody could touch. A sidebar that is away and the page below a sheet can
    /// have elements of the same name.
    private func visible(_ query: XCUIElementQuery, timeout: TimeInterval = 5) -> XCUIElement? {
        let end = Date().addingTimeInterval(timeout)
        repeat {
            for index in 0..<query.count {
                let element = query.element(boundBy: index)
                if element.exists, element.isHittable { return element }
            }
            pause(0.3)
        } while Date() < end
        return nil
    }
    @discardableResult private func tap(_ label: String) -> Bool {
        guard let button = visible(app.buttons.matching(NSPredicate(format: "label == %@", label))) else {
            print("No button \(label)")
            return false
        }
        button.tap()
        pause(1)
        return true
    }
    /// A slow simulator loses letters, so what arrived is looked at.
    private func write(_ text: String, in field: XCUIElement) {
        for _ in 0..<3 {
            field.tap()
            if let old = field.value as? String, !old.isEmpty, old != field.placeholderValue {
                field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: old.count))
            }
            field.typeText(text)
            let end = Date().addingTimeInterval(3)
            while (field.value as? String) != text && Date() < end { pause(0.2) }
            if (field.value as? String) == text { return }
        }
        print("The field has \(field.value ?? "nothing") in place of \(text)")
    }
    /// Runs a command by its English name, which finds it in either language.
    private func command(_ words: String, _ name: String?) {
        guard tap("コマンドを開く") || tap("Open Commands") else { return }
        let search = app.textFields["commands.search"]
        guard search.waitForExistence(timeout: 4) else { return }
        write(words, in: search)
        search.typeText("\n")
        pause(1.5)
        if let name { picture(name) }
    }
    private func shut(_ close: String) {
        let button = app.navigationBars.buttons[close].firstMatch
        if button.exists, button.isHittable { button.tap() }
        pause(0.8)
    }
}
