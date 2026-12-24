import XCTest

/// Chooses folders and files in the file panel of the system from the iPhone and iPad app.
/// Before the tests, scripts/ios-files.sh puts the folder "Sanukite UI", with a note and two
/// pictures, the folder "Sanukite Pictures" with another picture, and the empty folders
/// "Sanukite Export" and "Sanukite Again" in the place that the Files app shows as "On My
/// iPhone" or "On My iPad". After the tests, the script reads what the app wrote there. The
/// tests run in the order of their names. Each one launches the app again, and the app then
/// opens the folder chosen last. For the experiments of the panel, the script puts three more
/// pictures into "Sanukite UI" and sets SANUKITE_PANEL_EXPERIMENT; the tests of the experiments
/// are skipped without it.
final class FilePanelTests: XCTestCase {
    private let app = XCUIApplication()
    /// The place of the device in the file panel, in English and in Japanese.
    private let places = ["On My iPhone", "On My iPad", "このiPhone内", "このiPad内"]

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func test1ChoosingAFolderAsAVault() {
        launch()
        choose("Sanukite UI")
        // A folder that no note of the app was opened in before opens on the list of its notes.
        _ = element(starting(["既存のノート.md"]), "the note of the folder in the list")
        closePanel()
        let editor = app.textViews["Markdown 本文"]
        tap(editor, "the text of the note")
        editor.typeText("12 typed in the chosen folder")
        saved("12 typed in the chosen folder")
    }

    /// The picture lies in a folder that was never a Vault.
    func test2AttachingAPictureOfAnotherFolder() {
        launch()
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        attach("second", from: "Sanukite Pictures")
    }

    /// The picture lies in the folder that is open as the Vault. In the runs before, the file
    /// panel of the iPad simulator did not take the pictures of that folder in the first minutes
    /// of the tests and took them later (docs/verification.md), so the file gets a tap every 30
    /// seconds until the panel takes it, ten taps at most. When the panel takes none, the test
    /// prints so and does not fail, so that it does not run again. scripts/ios-files.sh checks
    /// whether the app inserted the picture.
    func test3AttachingAPictureOfTheVault() {
        launch()
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        openPanel(from: "Sanukite UI")
        var taken = pick("attached", within: 30)
        var taps = 1
        while !taken && taps < 10 {
            taken = pick("attached", within: 30)
            taps += 1
        }
        if taken {
            saved("![[添付/attached.png]]")
        } else {
            print("The file panel did not take the picture of the folder open as the Vault\n\(app.debugDescription)")
        }
    }

    /// An experiment: the picture is tapped 30 seconds after the panel shows the folder.
    func test3BAttachingAPictureOfTheVaultAfterAWait() throws {
        try experiment()
        launch()
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        openPanel(from: "Sanukite UI")
        print("Waiting 30 s in the folder before the tap on the file fourth")
        Thread.sleep(forTimeInterval: 30)
        attachIfTaken("fourth")
    }

    /// An experiment: the app reads the folder with coordinated reads of its metadata only.
    func test3CAttachingAPictureOfTheVaultWithReadsOfMetadata() throws {
        try experiment()
        launch(reads: "metadataOnly")
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        openPanel(from: "Sanukite UI")
        attachIfTaken("fifth")
    }

    /// An experiment: the app does not coordinate its access to the folder.
    func test3DAttachingAPictureOfTheVaultWithoutCoordination() throws {
        try experiment()
        launch(reads: "uncoordinated")
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        openPanel(from: "Sanukite UI")
        attachIfTaken("sixth")
    }

    func test4ExportingTheVault() {
        launch()
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        tap(app.buttons["Vault と設定"], "the button of the Vault and the settings")
        tap(app.buttons["別のフォルダに書き出す"], "the button that exports the Vault")
        browse(to: "Sanukite Export")
        tap(element(exactly(["Open", "開く"]), "the button that chooses the folder"), "the button Open")
        expect(app.staticTexts["フォルダを書き出しました"], "the report of the export")
        closePanel()
    }

    /// The panel opens twice in one launch of the app: for a folder, then for a picture.
    func test5AttachingAfterChoosingAFolder() {
        launch()
        choose("Sanukite Again")
        expect(app.navigationBars["ノートを開く"], "the list of the notes of the folder")
        closePanel()
        attach("second", from: "Sanukite Pictures")
    }

    /// The picture lies in the folder that was the Vault in the launches before the last one.
    /// The app does not open that folder in this launch, and no test tapped the picture before.
    func test6AttachingAPictureOfAFormerVault() {
        launch()
        expect(app.buttons["OS フォルダ"], "the label of a folder of the system")
        attach("third", from: "Sanukite UI")
    }

    /// Launches the app, with the way it reads the folder of the Vault for an experiment.
    private func launch(reads: String? = nil) {
        if let reads {
            app.launchArguments = ["-SanukiteFolderReads", reads]
            print("The app reads the folder of the Vault: \(reads)")
        }
        print("Launched the app at \(utc(Date()))")
        app.launch()
        expect(app.buttons["Vault と設定"], "the button of the Vault and the settings")
    }
    /// Opens a folder in the place of the device as the Vault.
    private func choose(_ folder: String) {
        tap(app.buttons["Vault と設定"], "the button of the Vault and the settings")
        tap(app.buttons["OS 同期フォルダを開く"], "the button that opens a folder")
        browse(to: folder)
        tap(element(exactly(["Open", "開く"]), "the button that opens the folder"), "the button Open")
    }
    /// Inserts a picture of a folder into the note, which is then saved.
    private func attach(_ name: String, from folder: String) {
        openPanel(from: folder)
        if !pick(name) {
            XCTFail("The file panel stays open 60 s after the tap on the file \(name)\n\(app.debugDescription)")
            return
        }
        saved("![[添付/\(name).png]]")
    }
    private var experimenting: Bool { ProcessInfo.processInfo.environment["SANUKITE_PANEL_EXPERIMENT"] == "1" }
    private func experiment() throws {
        if !experimenting { throw XCTSkip("An experiment of the file panel, which scripts/ios-files.sh asks for") }
    }
    /// Inserts a picture of the folder that the panel shows when the panel takes it, and
    /// otherwise prints that it did not.
    private func attachIfTaken(_ name: String) {
        if pick(name) {
            saved("![[添付/\(name).png]]")
        } else {
            print("The file panel did not take the picture \(name) of the folder open as the Vault")
        }
    }
    /// Opens the file panel for an attachment, in the folder.
    private func openPanel(from folder: String) {
        tap(app.buttons["コマンドを開く"], "the button of the commands")
        tap(app.buttons["添付を挿入"], "the button that inserts an attachment")
        browse(to: folder)
    }

    /// Goes in the file panel to the place of the device, and into the folder there.
    private func browse(to folder: String) {
        let panel = NSCompoundPredicate(orPredicateWithSubpredicates: [
            exactly(["Cancel", "キャンセル", "Open", "開く", "Browse", "ブラウズ"]), starting(places),
        ])
        if find(panel, timeout: 30) == nil { XCTFail("No file panel opened\n\(app.debugDescription)") }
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
    /// Chooses a file of the folder that the panel shows, by a tap on the file, and tells whether
    /// the panel closed within the time. The test prints when it tapped and how long the panel
    /// took to close. scripts/ios-files.sh looks at the processes of the simulator 20 seconds
    /// after each tap.
    private func pick(_ name: String, within timeout: TimeInterval = 60) -> Bool {
        let file = app.cells.matching(NSPredicate(format: "label BEGINSWITH %@", argumentArray: [name + ", "]))
            .firstMatch
        tap(file, "the file \(name)")
        let tapped = Date()
        print("Tapped the file \(name) at \(utc(tapped))")
        guard gone(file, within: timeout) else { return false }
        print(String(format: "The file panel closed %.1f s after the tap on the file %@",
                     Date().timeIntervalSince(tapped), name))
        return true
    }

    /// The time in UTC. The simulator has the clock of the Mac that runs it.
    private func utc(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss"
        return formatter.string(from: date)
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
    /// Whether the element is gone within the time.
    private func gone(_ element: XCUIElement, within timeout: TimeInterval = 15) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while element.exists && Date() < end { Thread.sleep(forTimeInterval: 0.5) }
        return !element.exists
    }
    /// The button in the bar of the panel that closes it. The line of a message has a button
    /// of the same name.
    private func closePanel() {
        let close = app.navigationBars.buttons["閉じる"].firstMatch
        tap(close, "the button that closes the panel")
        if !gone(close) { XCTFail("The panel stays open\n\(app.debugDescription)") }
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
