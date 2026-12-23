import XCTest

/// Chooses folders and a file in the file panel of the system from the iPhone and iPad app.
/// Before the test, scripts/ios-files.sh puts the folder "Sanukite UI", with a note and a
/// picture, and the empty folder "Sanukite Export" in the place that the Files app shows as
/// "On My iPhone" or "On My iPad". After the test, the script reads what the app wrote there.
final class FilePanelTests: XCTestCase {
    private let app = XCUIApplication()
    /// The place of the device in the file panel, in English and in Japanese.
    private let places = ["On My iPhone", "On My iPad", "このiPhone内", "このiPad内"]
    private var described = false

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func testChoosingFoldersAndAFile() {
        app.launch()
        let settings = app.buttons["Vault と設定"]
        expect(settings, "the button of the Vault and the settings")

        XCTContext.runActivity(named: "Opening a chosen folder as a Vault") { _ in
            settings.tap()
            tap(app.buttons["OS 同期フォルダを開く"], "the button that opens a folder")
            browse(to: "Sanukite UI")
            tap(element(exactly(["Open", "開く"]), "the button that opens the folder"), "the button Open")
            // A folder that no note of the app was opened in before opens on the list of its notes.
            _ = element(starting(["既存のノート.md"]), "the note of the folder in the list")
            closePanel()
            let editor = app.textViews["Markdown 本文"]
            tap(editor, "the text of the note")
            editor.typeText("12 typed in the chosen folder")
            saved("12 typed in the chosen folder")
        }
        XCTContext.runActivity(named: "Attaching a picture chosen in the file panel") { _ in
            tap(app.buttons["コマンドを開く"], "the button of the commands")
            tap(app.buttons["添付を挿入"], "the button that inserts an attachment")
            browse(to: "Sanukite UI")
            tap(element(starting(["attached"]), "the picture in the folder"), "the picture")
            saved("![[添付/attached.png]]")
        }
        XCTContext.runActivity(named: "Exporting the Vault to a chosen folder") { _ in
            settings.tap()
            tap(app.buttons["別のフォルダに書き出す"], "the button that exports the Vault")
            browse(to: "Sanukite Export")
            tap(element(exactly(["Open", "開く"]), "the button that chooses the folder"), "the button Open")
            expect(app.staticTexts["フォルダを書き出しました"], "the report of the export")
            closePanel()
        }
    }

    /// Goes in the file panel to the place of the device, and into the folder there.
    private func browse(to folder: String) {
        let panel = NSCompoundPredicate(orPredicateWithSubpredicates: [
            exactly(["Cancel", "キャンセル", "Open", "開く", "Browse", "ブラウズ"]), starting(places),
        ])
        if find(panel, timeout: 30) == nil { XCTFail("No file panel opened\n\(app.debugDescription)") }
        if !described {
            described = true
            print("The file panel as it opened\n\(app.debugDescription)")
        }
        var place = find(starting(places), timeout: 5)
        // When the panel shows no place of the device, its tab that browses is tried, twice
        // at most.
        for _ in 0..<2 where place == nil {
            guard let browse = find(exactly(["Browse", "ブラウズ"]), timeout: 2) else { break }
            browse.tap()
            place = find(starting(places), timeout: 5)
        }
        guard let found = place else {
            XCTFail("The file panel shows no place of the device\n\(app.debugDescription)")
            return
        }
        found.tap()
        tap(element(starting([folder]), "the folder \(folder)"), "the folder \(folder)")
    }

    /// Labels or identifiers that are one of the names.
    private func exactly(_ names: [String]) -> NSPredicate {
        NSPredicate(format: "label IN %@ OR identifier IN %@", argumentArray: [names, names])
    }
    /// Labels that begin with one of the names.
    private func starting(_ names: [String]) -> NSPredicate {
        NSCompoundPredicate(orPredicateWithSubpredicates: names.map {
            NSPredicate(format: "label BEGINSWITH %@", argumentArray: [$0])
        })
    }
    /// The first element that fits and can be tapped, within the time.
    private func find(_ predicate: NSPredicate, timeout: TimeInterval) -> XCUIElement? {
        let query = app.descendants(matching: .any).matching(predicate)
        let end = Date().addingTimeInterval(timeout)
        repeat {
            for index in 0..<query.count {
                let candidate = query.element(boundBy: index)
                if candidate.exists && candidate.isHittable { return candidate }
            }
            Thread.sleep(forTimeInterval: 0.5)
        } while Date() < end
        return nil
    }
    private func element(_ predicate: NSPredicate, _ what: String) -> XCUIElement {
        if let found = find(predicate, timeout: 30) { return found }
        XCTFail("The app shows no \(what)\n\(app.debugDescription)")
        return app.descendants(matching: .any).matching(predicate).firstMatch
    }
    private func expect(_ element: XCUIElement, _ what: String) {
        if !element.waitForExistence(timeout: 30) { XCTFail("The app shows no \(what)\n\(app.debugDescription)") }
    }
    private func tap(_ element: XCUIElement, _ what: String) {
        expect(element, what)
        element.tap()
    }
    /// The button in the bar of the panel that closes it. The line of a message has a button
    /// of the same name.
    private func closePanel() {
        let close = app.navigationBars.buttons["閉じる"].firstMatch
        tap(close, "the button that closes the panel")
        let end = Date().addingTimeInterval(15)
        while close.exists && Date() < end { Thread.sleep(forTimeInterval: 0.5) }
        if close.exists { XCTFail("The panel stays open\n\(app.debugDescription)") }
    }
    /// Waits for the text in the note, and for the line that says the note is saved.
    private func saved(_ text: String) {
        let editor = app.textViews["Markdown 本文"]
        let end = Date().addingTimeInterval(30)
        while !((editor.value as? String)?.contains(text) ?? false) && Date() < end {
            Thread.sleep(forTimeInterval: 0.5)
        }
        if !((editor.value as? String)?.contains(text) ?? false) {
            XCTFail("The note has no \(text)\n\(app.debugDescription)")
        }
        // The app saves a note 300 ms after its last change. Until then the line can still
        // say that the version before was saved.
        Thread.sleep(forTimeInterval: 1)
        expect(app.staticTexts["端末に保存済み"], "the line that says the note is saved")
    }
}
