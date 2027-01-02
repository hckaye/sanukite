import Foundation
import SwiftUI
#if os(iOS)
import UIKit
#endif

enum Panel: String, Identifiable {
    case library, vault, commands, commandList, outline, sync, conflicts, preview, changes, history, syncHistory, ads
    case sources, app, missing, settings, bookmarks, templates, noteOptions, tags, graph, properties, pdf, shortcuts, assistant
    case newVault, openTabs, mentions, plugins, about
    var id: String { rawValue }
    var title: String {
        switch self {
        case .library: return tr("Open Note")
        case .vault: return tr("Vaults")
        case .commands: return tr("Commands")
        case .commandList: return tr("Command Results")
        case .outline: return tr("Outline and Links")
        case .sync: return tr("Sync")
        case .conflicts: return tr("Sync Conflicts")
        case .preview: return tr("Review Changes")
        case .changes: return tr("Suggested Changes")
        case .history: return tr("Drafts and History")
        case .missing: return tr("Restore Deleted Notes")
        case .syncHistory: return tr("Sanukite Sync History")
        case .ads: return tr("Ads")
        case .sources: return tr("HTML Apps and Source")
        case .app: return tr("HTML App")
        case .settings: return tr("Settings")
        case .bookmarks: return tr("Bookmarks")
        case .templates: return tr("Insert Template…")
        case .noteOptions: return tr("Daily Notes and Templates")
        case .tags: return tr("Tags")
        case .graph: return tr("Graph")
        case .properties: return tr("Properties")
        case .pdf: return tr("Export as PDF…")
        case .shortcuts: return tr("Keyboard Shortcuts")
        case .assistant: return tr("AI Panel")
        case .newVault: return tr("New Vault")
        case .openTabs: return tr("All Open Tabs")
        case .mentions: return tr("Unlinked Mentions")
        case .plugins: return tr("Plugins")
        case .about: return tr("About Sanukite")
        }
    }
}
enum Editing: String, CaseIterable {
    case live, source, read
    var title: String {
        switch self {
        case .live: return tr("Live Preview")
        case .source: return tr("Source")
        case .read: return tr("Reading View")
        }
    }
}
struct Position: Codable {
    var path: String
    var index: Int
    var scroll: Double
    var length: Int? = nil
    /// The line that the page shows, which stays right where styles or another width change the height of lines.
    var spot: PageSpot? = nil
    /// The place of its tab, once that is closed, and whether the tab had a fixed place.
    var tab: Int? = nil
    var pinned: Bool? = nil
}
struct SearchPosition: Equatable {
    struct Page: Equatable {
        let cursor: String
        let offset: Int
    }
    let query: String
    var pages: [Page] = []
    var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    var offset: Int { pages.last?.offset ?? 0 }
}
struct BackEntry {
    let position: Position
    let blank: Bool
    let search: SearchPosition?
    let anchor: String?
    let reopen: Bool

    func moved(using movedPath: (String) -> String) -> BackEntry {
        var place = position
        place.path = movedPath(place.path)
        return BackEntry(position: place, blank: blank, search: search,
                         anchor: anchor.map(movedPath), reopen: reopen)
    }
}

private struct VaultSnapshot {
    let core: Core
    let bookmark: Data?
    let position: Position?
    let note: Note?
    /// The note of the last time is gone from its place.
    let lost: Bool
    /// Why the note of the last time cannot be read although it is there.
    let unread: String?

    init(_ core: Core, defaults: UserDefaults, automatic: Bool) throws {
        self.core = core
        core.followMove(defaults)
        bookmark = core.selectedFolder ? try core.bookmark() : nil
        if core.external { try core.checkFolderSync() }
        let saved = defaults.data(forKey: "position." + core.root.path).flatMap {
            try? JSONDecoder().decode(Position.self, from: $0)
        }
        position = saved
        // The folder opens without a note that another app or device has deleted or moved. It is looked for then.
        let gone = saved.map { core.lacks($0.path) } ?? false
        var found: Note?, reason: String?
        if let saved, !gone {
            do { found = try core.decoded(Note.self, "read", ["path": saved.path]) }
            catch {
                // One note does not keep its folder closed. At the start, a folder that fails itself does not open.
                if automatic && core.selectedFolder { _ = try core.process("movedFrom") }
                reason = error.localizedDescription
            }
        }
        note = found
        lost = gone
        unread = reason
    }
}

@MainActor protocol EditorLink: AnyObject {
    func capture()
    /// Takes the word that an input method has not confirmed yet as it stands.
    func takeWord()
    /// Puts other lines into the text, as one step that can be taken back. False where the view does not have the text.
    func take(_ change: TextMove) -> Bool
    func insert(_ value: String, completion: Bool)
    @discardableResult func replace(_ edit: NoteEdit) -> Bool
    /// Pastes the words of the clipboard without their form.
    func pastePlain()
    /// Writes into the box of a task and moves neither the caret nor the page.
    func tick(_ range: NSRange, _ value: String) -> Bool
    func undo()
    func redo()
    func focus()
    func find(replace: Bool)
    /// Goes to the next match for 1 and to the one before for -1.
    func findMatch(_ step: Int)
    /// The line at a UTF-16 offset of the text, in the visible part of the editor.
    func line(at offset: Int) -> CGRect?
    /// The line to come back to, or nil while the view does not show the open note yet.
    var spot: PageSpot? { get }
    /// Goes where the view beside this one went.
    func follow(_ spot: PageSpot)
    /// Gives the lines that an edit changed their looks, or all of the page without one.
    func restyle(_ change: LookChange?)
    /// Gives the keyboard away, where the text has it.
    func letGo()
    /// The keyboard writes into this text, and what is selected there was selected by the person.
    var hasKeyboard: Bool { get }
    /// Puts the search bar of the system away that would stand over a sheet.
    func endFind()
}
extension EditorLink {
    var spot: PageSpot? { nil }
    func takeWord() {}
    func take(_ change: TextMove) -> Bool { false }
    func follow(_ spot: PageSpot) {}
    func restyle(_ change: LookChange?) {}
    func letGo() {}
    func pastePlain() {}
    var hasKeyboard: Bool { false }
    func endFind() {}
}

@MainActor final class Desk: ObservableObject {
    enum SyncPhase { case checking, unavailable, unlinked, missingKey, review, active }
    let cloud = Official()
    let assistant = AssistantPanel()
    /// The desks of all windows. They tell each other what they do in the same vault.
    static let windows = NSHashTable<Desk>.weakObjects()
    @Published var core = Core(root: Core.local.appendingPathComponent(tr("Notes")), external: false) {
        didSet { if core.owner != ObjectIdentifier(self) { core.owner = ObjectIdentifier(self) } }
    }
    @Published var localVaults: [String] = []
    @Published var knownFolders: [KnownFolder] = []
    @Published var note = Note(path: "", text: "", version: "")
    @Published var dirty = false
    @Published var busy = false
    @Published var status = "Loading…"
    @Published var connection = "On This Device"
    /// Why the last sync did not finish.
    @Published private(set) var syncFailure: String?
    @Published var problem = "" {
        didSet {
            // A notice that leads to the drafts tells of all of them. Another problem that takes its place only
            // stands before it.
            if draftsWait { draftsHeld = !problem.isEmpty }
            draftsWait = false
            folderWaits = false
            if !problem.isEmpty && problem != oldValue { announce(problem) }
            if problem.isEmpty && draftsHeld { seekDrafts() }
        }
    }
    /// The problem is about text under the drafts, so its line leads there.
    @Published var draftsWait = false
    /// The problem is about the folder that did not open, so its line offers to try again.
    @Published private(set) var folderWaits = false
    /// What was said about syncs that did not work.
    private(set) var syncTrouble = SyncTrouble()
    /// How the problem was put that is over once the note is saved.
    private var saveTroubles: [String] = []
    /// The last save of the open note did not work, and its text is still only here.
    @Published private(set) var saveFailed = false
    @Published var news: News?
    @Published var counts: TextCounts?
    var countJob: Task<Void, Never>?
    /// What the desk is busy with, where that can take a while.
    @Published var progress: String? {
        didSet { if let progress, progress != oldValue { announce(progress) } }
    }
    /// The panel of the system that is open for an attachment.
    @Published var attachWay: AttachWay?
    /// What comes over the note as soon as the sheet over it has closed.
    private var afterPanel: (@MainActor () -> Void)?
    /// The pointer rests on the news, perhaps on the way to its button.
    var newsHeld = false
    @Published var syncPhase = SyncPhase.checking
    @Published private(set) var syncID = UUID()
    @Published private(set) var provider = ""
    @Published private(set) var destination = ""
    var linked: Bool { syncPhase == .review || syncPhase == .active || syncPhase == .missingKey }
    var canWatch: Bool { syncPhase == .active && provider.isEmpty && !core.external }
    @Published var ready = false
    /// Whether the text of the note takes typing and insertions.
    var editable: Bool { ready && mode != .read && !busy }
    private(set) var panelSession = UUID()
    @Published var panel: Panel? {
        didSet {
            if oldValue != panel {
                if oldValue == nil {
                    #if os(iOS)
                    if !editorFocused { focused = nil }
                    sourceEditor?.endFind()
                    reader?.endFind()
                    #endif
                    keepFocus()
                }
                if panel != nil { sheetStands = true }
                panelSession = UUID()
                missingLink = nil
                deletion = nil
                if oldValue == .commandList { commandList = nil }
                if oldValue == .app { endSource() }
                if oldValue == .sync { scanner = false }
                if oldValue == .changes || oldValue == .preview { countWaiting() }
                if oldValue == .changes { approvalsFirst = false }
                // A preview belongs to the surface that opened it.
                closeQuickLook()
            }
        }
    }
    /// The list of the changes opens on those that were approved.
    private(set) var approvalsFirst = false
    @Published var mode = Editing.live {
        didSet {
            if mode != .read { written = mode }
            // The reading view alone begins with the text as it is now.
            else if reading != nil && !pageIsCurrent { reading = nil }
        }
    }
    /// The view that the note was written in last, for the way back from the reading view.
    private var written = Editing.live
    @Published var focusMode = false {
        didSet {
            if focusMode && cover != nil { cover = nil }
            if focusMode && panel == nil && !busy { editor?.focus() }
        }
    }
    /// The panel that lies over the text, in a window without room beside it.
    @Published var cover: SidePart?
    let part = PagePart()
    let scrolling = SplitScroll()
    @Published var splitPreview = false
    /// Whether the window has room beside and below the text. An iPhone, and a narrow window of an iPad, has none.
    @Published var wide = true
    /// Counts up when the sidebar is to come or to go. The window has it, not the desk.
    @Published private(set) var sidebarTurns = 0
    @Published var tabs: [String] = []
    @Published var pinned: Set<String> = []
    /// The tabs closed last, the latest at the end.
    @Published var closed: [Position] = []
    var tabPositions: [String: Position] = [:]
    @Published var document = 0
    /// Another note comes to the screen because a person asked for it, and the keyboard comes with it.
    private(set) var takesKeyboard = true
    /// The note took the place of one that vanished. What is typed on must not land in it.
    private(set) var leavesKeyboard = false
    private(set) var textGeneration = 0
    @Published var paint = 0
    let formulas = FormulaBook()
    let pictures = PictureBook()
    let embeds = EmbedBook()
    /// The looks of the text. They follow every key, so the views hear of them only with the next `paint`.
    private(set) var structure = Markdown()
    /// The callouts that were folded or opened by hand. What the note says about the others counts.
    var folding: [FoldKey: Bool] = [:]
    /// A place that somebody went to before the looks of the note are known.
    private var sought: Int?
    /// The text that they belong to.
    private var parsedText = ""
    @Published var reading: EmbeddedReading?
    /// The change of the text that the reading view has already. Beside the text, an older page stays until the next
    /// one is ready, so that other notes do not come and go with every pause in the typing.
    private var readRevision = -1
    @Published private(set) var searchPosition = SearchPosition(query: "")
    @Published private(set) var searching = false
    @Published private var nextCursor: String?
    var query: String {
        get { searchPosition.query }
        set { if newValue != searchPosition.query { selectSearch(SearchPosition(query: newValue)) } }
    }
    var hasNextPage: Bool { nextCursor?.isEmpty == false }
    @Published var hits: [Hit] = []
    /// The path for the words of the search, where no note has it yet.
    @Published private(set) var offered: String?
    /// The rows are those of some words, and not of an empty field.
    @Published private(set) var answered = false
    /// What was typed into conflicts, by their notes. It stays until they are resolved.
    var merges: [String: String] = [:]
    func mergeKey(_ record: Version) -> String { core.root.path + "/" + (record.path ?? record.id) }
    @Published var incoming = LinkedMentions()
    private var incomingPath: String?
    @Published var choices: [String] = []
    @Published var missingLink: String?
    @Published var deletion: PendingDeletion?
    /// A new name or place that the person is asked for, outside the list of notes.
    @Published var fileAction: FileAction? {
        didSet {
            guard oldValue == nil && fileAction != nil else { return }
            keepFocus()
            #if os(iOS)
            sourceEditor?.endFind()
            reader?.endFind()
            #endif
        }
    }
    /// The note whose text had the keyboard when something came over it.
    private var focused: Int?
    /// A sheet is still on the screen, although its panel may be closed already.
    private(set) var sheetStands = false
    private var choiceHeading: String?
    private var choiceTab = false
    /// What other programs did in the folder since the last look at it.
    private var heard: Set<String> = []
    private var heardMore = false
    private var hearing: Task<Void, Never>?
    /// The open note whose file is gone, until it is known what became of it.
    private(set) var missed: (path: String, version: String, look: UUID)?
    /// What a save said that found no file. It is told once nobody knows where the note is.
    private var missTrouble: String?
    /// The note whose loss was told. A pause in the typing does not tell it again.
    private var missTold: String?
    /// What a save left among the drafts whose file was gone.
    private var leftDraft: (path: String, version: String, text: String)?
    /// Other tabs whose files are gone, until it is known what became of them.
    var lostTabs: Set<String> = []
    var seeksTabs = false
    /// The notes that cannot be read and were named when something went past them, or when they were open.
    var toldUnread: Set<String> = []
    @Published private(set) var matching: [LinkCandidate] = []
    @Published private(set) var matchingIndex = 0
    /// Where the brackets or the "#" of the typed name stand.
    private var matchingMark: Int?
    /// The name that gets no candidates, since Escape closed them. After a tag was taken, only as long as it stays as it is.
    private var refused: (mark: Int, typed: String?)?
    /// The line where the typed name begins. The candidates open next to it.
    @Published private(set) var suggestionLine: CGRect?
    private var matchingCaret = 0
    private var matchingQuery = ""
    // Quick Look reads the file after the bridge call returns. A selected folder
    // stays accessible until the preview closes.
    @Published private(set) var quickLook: URL?
    // An HTML page of the Vault on display and the source file in its editor.
    @Published var sources: [String] = []
    @Published var pageEntry: String?
    @Published var page: HtmlPage?
    @Published var pageError = ""
    @Published var sourceFile: Note?
    @Published var sourceShown = false
    @Published var sourceDirty = false
    @Published var sourceNotice = ""
    @Published var sourceLeaving = false
    @Published var sourceLoad = 0
    /// Every display of a page has a web view of its own.
    @Published var pageDisplay = UUID()
    @Published var pageRun = PageRun()
    weak var pageBridge: PageBridge?
    var pageRest = PageRest()
    var sourceText = ""
    var sourceNext: (@MainActor () -> Void)?
    var sourceSaving = false
    /// The unsaved source is on the disk of this device too.
    var sourceKept = false
    var sourceVault: Core?
    private var quickLookScope: URL?
    @Published var records: [Version] = []
    /// The note that the versions in the list are from. Another one can come to the screen while they are read.
    private(set) var historyOf = ""
    @Published private(set) var olderThan: String?
    @Published var proposal: Proposal?
    @Published private(set) var commandList: CommandList?
    @Published var lastApproval: String?
    @Published var stack: [BackEntry] = []
    /// The way that the last steps back came from.
    @Published private(set) var ahead: [BackEntry] = []
    @Published var resultAnchor: String?
    @Published var indexing = false
    @Published var canReconnect = false
    @Published var invite = ""
    @Published var pairingPin = ""
    @Published var scanner = false
    var selection = NSRange(location: 0, length: 0)
    var scroll = 0.0
    /// Where the page stands, or is to stand once the text view shows the note.
    var spot: PageSpot?
    var source = ""
    var composing = false
    #if os(iOS)
    @Published var editorFocused = false
    /// The search bar of the system is open. It stands where the bar below the text is.
    @Published var finding = false
    #endif
    private(set) weak var sourceEditor: EditorLink?
    /// What a click on a web address does. The tests look at the address instead.
    var browse: @MainActor (URL) -> Void = Desk.openInSystem
    weak var reader: EditorLink?
    var editor: EditorLink? {
        get {
            if mode == .read, reading != nil, let reader { return reader }
            return sourceEditor
        }
        set { sourceEditor = newValue }
    }
    private var revision = 0
    private var capturedRevision = 0
    var needsSnapshot: Bool { revision != capturedRevision }
    /// How the open note became what it is, and the same for the other tabs.
    var journal = TextJournal("")
    var journals: [KeptJournal] = []
    private var parsedRevision = -1
    /// The looks belong to the text in the editor.
    var looksReady: Bool { revision == parsedRevision }
    /// The same, and the desk has that text too.
    var annotationsReady: Bool { looksReady && !needsSnapshot }
    private var parsing: Task<Reading, Error>?
    /// How long the last text took, and its length.
    private var pace = (time: Duration.zero, length: 0)
    /// The live text, while its looks are not up to date.
    private var liveText: (@MainActor () -> String?)?
    private var following = false
    private var saving: Task<Void, Error>?
    private var saveGeneration = 0
    private var idle: Task<Void, Never>?
    private var analysis: Task<Void, Never>?
    private var searchJob: Task<Void, Never>?
    private var refreshJob: Task<Void, Never>?
    private var linkJob: Task<Void, Never>?
    private var listing: Task<Void, Never>?
    private(set) var tree = VaultTree()
    @Published private(set) var treeRows: [VaultEntry] = []
    /// The list of the open vault was read once.
    @Published private(set) var listed = false
    /// Remembered for each vault.
    @Published private(set) var sort = VaultSort.name
    /// The list has the attachments among the notes. Remembered for each vault too.
    @Published private(set) var showsAttachments = false
    @Published private(set) var bookmarks: [String] = []
    /// The suggested changes that nobody has decided about.
    @Published private(set) var waiting = 0
    private var bookmarkRead = UUID()
    @Published private(set) var collapsed: Set<String> = []
    private var inventoryRevision = 0
    private var draftsSought = false
    /// Text that was not saved is told of once the notice that is there now is gone.
    private var draftsHeld = false
    private var startup: AsyncThrowingStream<VaultSnapshot, Error>.Continuation?
    /// The sync of the vault that runs, whichever window began it.
    @Published private(set) var syncRun: SyncRun?
    var syncing: Bool { syncRun != nil }
    /// What a sync does. The tests have no service.
    var transfer: @MainActor (Desk, SyncRun) async throws -> SyncResult = { desk, run in try await desk.send(run) }
    /// When the last sync ended, whether it worked or not.
    private var syncedAt = ContinuousClock.now
    /// Somebody asked for the next sync and waits for an answer.
    private var syncAsked = false
    /// The sync that runs is the one that somebody asked for here.
    private var syncAnswers = false
    let defaults: UserDefaults
    private let restore: @Sendable (Data, Bool) throws -> Core
    /// How long a start waits for its folder.
    var patience = Duration.milliseconds(1100)
    init(defaults: UserDefaults = .standard,
         restore: @escaping @Sendable (Data, Bool) throws -> Core = { try Core.restore($0, osSync: $1) }) {
        self.defaults = defaults
        self.restore = restore
        core.owner = ObjectIdentifier(self)
        Self.windows.add(self)
    }
    private var position: Position {
        if let now = editor?.spot { spot = now }
        return Position(path: note.path, index: selection.location, scroll: scroll, length: selection.length, spot: spot)
    }

    func start() async {
        guard !ready, startup == nil else { return }
        // Without a choice, a window comes back as it was.
        if defaults.object(forKey: "defaultView") != nil { begin(in: writing.view) }
        let folder = defaults.data(forKey: "folder")
        if let folder, defaults.data(forKey: "lastFolder") == nil {
            defaults.set(folder, forKey: "lastFolder")
            defaults.set(defaults.object(forKey: "osSync") as? Bool ?? true, forKey: "lastFolderOS")
        }
        canReconnect = defaults.data(forKey: "lastFolder") != nil
        do {
            if let data = folder {
                let osSync = defaults.object(forKey: "osSync") as? Bool ?? true
                try await open(automatic: true) { [restore] in try restore(data, osSync) }
            } else {
                let name = defaults.string(forKey: "vault") ?? tr("Notes")
                try await open(automatic: true, selected: false) {
                    Core(root: Core.local.appendingPathComponent(name), external: false)
                }
            }
        } catch {
            if !ready { offline() }
        }
    }
    private func offline(announce: Bool = true) {
        startup?.finish()
        startup = nil
        core = .scratch
        syncPhase = .unlinked
        if announce { tellFolder() }
        show(untitled(), keepPanel: panel != nil)
        refreshLibrary()
        loadVaults()
    }
    /// Says which folder did not open. It stays the vault of the next start until the person opens another one.
    private func tellFolder() {
        problem = tr("“{0}” couldn’t be opened. Its notes are not lost. Using the scratchpad.", awaitedFolder)
        folderWaits = canReconnect
    }
    func perform(_ body: @escaping @MainActor () async throws -> Void) {
        Task {
            do { try await body() }
            catch is CancellationError { }
            catch { problem = error.localizedDescription }
        }
    }
    /// An action does not wait for an input method. The word is taken as it stands.
    func takeWord() {
        sourceEditor?.takeWord()
        editor?.capture()
    }
    func present(_ item: Panel) {
        takeWord()
        guard !composing else { problem = tr("Finish text input first."); return }
        guard item != .templates || editable else { return }
        // A menu command can arrive over the source of an HTML app: unsaved text is settled first.
        leaveSource { self.panel = item }
    }
    func keepFocus() {
        #if os(iOS)
        if editorFocused { focused = document }
        #endif
    }
    /// The keyboard goes back to the text that had it. The windows of a Mac do that by themselves.
    func returnFocus() {
        guard panel == nil, fileAction == nil, let last = focused else { return }
        focused = nil
        if last == document, editable { editor?.focus() }
    }
    /// Closes the sheet over the note first, because nothing else can open while it is there.
    func overNote(_ next: @escaping @MainActor () -> Void) {
        guard panel != nil else { next(); return }
        leaveSource {
            self.afterPanel = next
            self.panel = nil
        }
    }
    /// One step back, as Escape does it: a panel over the text closes, and then the focus mode ends. False where
    /// there was neither. A sheet and the search bar have the key before.
    @discardableResult
    func stepBack() -> Bool {
        if cover != nil { cover = nil }
        else if focusMode { focusMode = false }
        else { return false }
        editor?.focus()
        return true
    }
    /// The same from a panel beside the text, which stays there.
    func backToText() {
        if !stepBack() { editor?.focus() }
    }
    /// The sheet over the note is gone from the screen.
    func panelClosed() {
        sheetStands = false
        if let next = afterPanel {
            afterPanel = nil
            next()
            // Who is asked for a name gets the keyboard back after that.
            if fileAction == nil { focused = nil }
            return
        }
        returnFocus()
        if assistant.waitingForSheet { configureAssistant() }
    }
    /// Asks for a new name or place of an entry, or for the name of a new one.
    func ask(_ action: FileAction) {
        guard ready, !busy, fileAction == nil else { return }
        overNote { self.fileAction = action }
    }
    /// The open note as an entry of the list, or nil while it has no file.
    var savedEntry: VaultEntry? { note.version.isEmpty ? nil : VaultEntry(path: note.path, kind: .note) }
    func showApprovals() {
        leaveSource {
            self.approvalsFirst = true
            self.panel = .changes
        }
    }
    func turnSidebar() { sidebarTurns += 1 }
    /// The view that the button in the header leads to.
    var otherMode: Editing { mode == .read ? written : .read }
    func toggleReading() { switchMode(otherMode) }
    // Menu and hardware-keyboard commands. A key equivalent can arrive during
    // composition, so each one checks the live state of the editor first.
    func switchMode(_ next: Editing) {
        takeWord()
        guard !composing else { problem = tr("Finish text input first."); return }
        mode = next
    }
    func togglePreview() {
        guard wide else { return }
        takeWord()
        splitPreview = focusMode || !splitPreview
        focusMode = false
    }
    func findMatch(_ step: Int) {
        guard ready, !busy, panel == nil else { return }
        editor?.findMatch(step)
    }
    func find(replace: Bool = false) {
        takeWord()
        guard ready, !busy, !composing, panel == nil else { return }
        editor?.find(replace: replace && mode != .read)
    }
    func searchVault() {
        takeWord()
        guard ready, !busy, !composing, panel == nil || panel == .commands else { return }
        if selection.length > 0, let range = Range(selection, in: source) {
            query = String(source[range]).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        panel = .library
    }
    func searchTag(_ tag: String) {
        takeWord()
        guard !tag.isEmpty, !busy, !composing else { return }
        query = "tag:#" + tag
        panel = .library
    }
    func syncNow() {
        if syncPhase == .active { sync(asked: true) }
        else if core.selectedFolder && syncPhase == .unlinked { sync(asked: true); refreshLibrary() }
        else if !busy { present(.sync) }
    }
    /// Runs an action after the open note is saved. One that leaves the note is not held back by a
    /// note that cannot be saved: its text is kept, and the person hears where.
    func transition(leaving: Bool = false, _ body: @escaping @MainActor () async throws -> Void) {
        takeWord()
        guard !busy else { return }
        guard !composing else { problem = tr("Finish text input first."); return }
        // The same for a command that opens another note or Vault under the panel.
        if panel == .app, sourceDirty {
            leaveSource { self.transition(leaving: leaving, body) }
            return
        }
        busy = true
        // An explicit action takes priority even if a previous load has already
        // enqueued its result and the main actor has yet to consume it.
        let early = !ready && defaults.data(forKey: "folder") != nil
        if !ready { offline(announce: false) }
        perform {
            defer {
                self.busy = false
                // Nobody should write into the scratchpad without knowing it.
                if early && self.core.isScratch && self.problem.isEmpty { self.tellFolder() }
            }
            guard leaving else {
                try await self.flush()
                guard !self.dirty else { throw Failure(tr("Save your changes before switching notes.")) }
                self.remember()
                try await body()
                return
            }
            let page = self.document, left = try await self.keepText()
            self.remember()
            do { try await body() }
            catch {
                if left != nil && self.document == page { self.dirty = true }
                throw error
            }
            guard let left else { return }
            if self.document == page { self.dirty = true } else { left.tell(self) }
        }
    }
    private func open(_ next: Core) async throws {
        try await open(selected: next.selectedFolder) { next }
    }
    private func open(automatic: Bool = false, selected: Bool = true,
                      resolve: @escaping @Sendable () throws -> Core) async throws {
        // Files can block inside URL resolution, bookmarking or coordination.
        // Only the stream can deliver a snapshot. Finishing it releases the
        // caller without waiting for an uncooperative OS operation to return.
        let (stream, completion) = AsyncThrowingStream<VaultSnapshot, Error>.makeStream()
        if automatic { startup = completion }
        let timer = Task {
            guard selected else { return }
            do { try await Task.sleep(for: automatic ? patience : .seconds(8)) }
            catch { return }
            completion.finish(throwing: Failure(tr("The storage location did not respond.")))
        }
        defer {
            timer.cancel()
            completion.finish()
            if automatic { startup = nil }
        }
        DispatchQueue.global(qos: .userInitiated).async { [defaults] in
            do {
                let snapshot = try VaultSnapshot(resolve(), defaults: defaults, automatic: automatic)
                completion.yield(snapshot)
                completion.finish()
            } catch { completion.finish(throwing: error) }
        }
        var iterator = stream.makeAsyncIterator()
        guard let snapshot = try await iterator.next(), !automatic || !ready else { throw CancellationError() }
        try Task.checkCancellation()
        // A sync holds nobody in its vault.
        let left = syncRun
        syncRun = nil
        left?.leave()
        let next = snapshot.core, bookmark = snapshot.bookmark
        let previous = snapshot.note, saved = snapshot.position
        listing?.cancel()
        listing = nil
        searchJob?.cancel()
        refreshJob?.cancel()
        tree = VaultTree()
        treeRows = []
        listed = false
        collapsed = []
        bookmarks = []
        waiting = 0
        bookmarkRead = UUID()
        resultAnchor = nil
        closeQuickLook()
        core = next
        sort = VaultSort(rawValue: defaults.string(forKey: "sort." + next.root.path) ?? "") ?? .name
        showsAttachments = defaults.bool(forKey: "showAttachments." + next.root.path)
        defaults.set(bookmark, forKey: "folder")
        if let bookmark {
            defaults.set(bookmark, forKey: "lastFolder")
            defaults.set(next.external, forKey: "lastFolderOS")
            canReconnect = true
        }
        defaults.set(next.external, forKey: "osSync")
        defaults.set(next.root.lastPathComponent, forKey: "vault")
        stack = []
        ahead = []
        restoreTabs()
        closed = []
        tabPositions = [:]
        journals = []
        journal = TextJournal("")
        named = ("", "")
        lostTabs = []
        toldUnread = []
        query = ""
        hits = []
        syncID = UUID()
        invite = ""
        pairingPin = ""
        records = []
        proposal = nil
        provider = next.external ? "" : defaults.string(forKey: "provider." + next.root.path) ?? ""
        destination = next.external ? "" : defaults.string(forKey: "destination." + next.root.path) ?? ""
        syncPhase = next.external || next.isScratch ? .unlinked : .checking
        lastApproval = nil
        connection = core.external ? "Synced Folder" : "On This Device"
        syncFailure = nil
        syncTrouble = SyncTrouble()
        syncAsked = false
        draftsHeld = false
        problem = ""
        news = nil
        draftsSought = false
        show(previous ?? untitled(), at: previous == nil ? nil : saved)
        if previous == nil && snapshot.unread == nil && !automatic && next.selectedFolder { panel = .library }
        refreshLibrary()
        loadVaults(opened: bookmark)
        if syncPhase == .checking { restoreSync() }
        if snapshot.lost, let saved { seekLast(saved) }
        if let reason = snapshot.unread, let saved { tellUnread(saved.path, reason) }
    }
    func choose(_ url: URL, osSync: Bool) {
        transition(leaving: true) { try await self.open(Core(root: url, external: osSync, selected: true)) }
    }
    func reconnect() {
        transition(leaving: true) {
            guard let data = self.defaults.data(forKey: "lastFolder") else { return }
            let osSync = self.defaults.object(forKey: "lastFolderOS") as? Bool ?? true, waits = self.folderWaits
            // The same words come again where the folder is still not there.
            if waits { self.problem = "" }
            do { try await self.open { [restore = self.restore] in try restore(data, osSync) } }
            catch {
                guard waits, !(error is CancellationError) else { throw error }
                self.tellFolder()
            }
        }
    }
    func openFolder(_ folder: KnownFolder) {
        transition(leaving: true) { try await self.open { [restore = self.restore] in try restore(folder.bookmark, folder.osSync) } }
    }
    func openScratch() {
        transition(leaving: true) { try await self.open(.scratch) }
    }
    func saveLocally() {
        takeWord()
        guard !busy, !composing, core.selectedFolder else { return }
        let target = Core.scratch, path = untitled().path, text = source
        busy = true
        idle?.cancel()
        // A blocked Files provider must not hold the local copy hostage. Its
        // coordinated write can still finish, but cannot update a different editor.
        saveGeneration += 1
        saving?.cancel()
        saving = nil
        perform {
            defer { self.busy = false }
            let copy = try await target.get(Note.self, "saveNew", ["path": path, "text": text, "finished": true])
            self.defaults.set(try JSONEncoder().encode(Position(path: copy.path, index: 0, scroll: 0)),
                              forKey: "position." + target.root.path)
            try await self.open(target)
            self.inform(tr("Saved a copy in the scratchpad."))
        }
    }
    func local(_ name: String) {
        transition(leaving: true) {
            guard !name.isEmpty, !name.hasPrefix("."), !name.contains("/"), !name.contains(":"),
                  !name.contains("\\") else { throw Failure(tr("Invalid vault name.")) }
            try await self.open(Core(root: Core.local.appendingPathComponent(name), external: false))
        }
    }
    @Published private(set) var pdf: PdfFile?
    /// A note as PDF. The open note is taken with its unsaved text.
    func exportPdf(_ path: String? = nil) {
        takeWord()
        guard ready else { return }
        guard !composing else { problem = tr("Finish text input first."); return }
        let path = path ?? note.path
        let text = path == note.path ? source : nil
        leaveSource {
            self.dropProblem()
            self.pdf = nil
            self.panel = .pdf
            let session = self.panelSession, core = self.core, typography = EditorPreferences().typography
            Task {
                let made = await Task.detached(priority: .userInitiated) {
                    Result { try PdfFile.make(core, path: path, text: text, typography: typography) }
                }.value
                guard self.panel == .pdf, self.panelSession == session else { return }
                switch made {
                case .success(let pdf): self.pdf = pdf
                case .failure(let error):
                    self.panel = nil
                    self.problem = error.localizedDescription
                }
            }
        }
    }
    func export(_ url: URL) {
        transition {
            try await self.core.export(to: url)
            self.inform(tr("Folder exported."))
        }
    }
    /// The provisional path of the last note that got its name, and that name.
    private var named = (from: "", to: "")
    /// A menu or a sheet may still hold the provisional path of a note that was saved meanwhile. A path that is in the
    /// list stands for the note that it names.
    private func settled(_ path: String) -> String { path == named.from && !tree.contains(path) ? named.to : path }
    func untitled() -> Note {
        let date = DateFormatter()
        date.locale = Locale(identifier: "en_US_POSIX")
        date.dateFormat = "yyyy-MM-dd HHmmss-SSS"
        return Note(path: date.string(from: Date()) + ".md", text: "", version: "")
    }
    /// A blank note where the settings of the vault want the new ones.
    private func newNote() -> Note {
        let blank = untitled(), folder = newNotesBeside ? (note.path as NSString).deletingLastPathComponent : ""
        return folder.isEmpty ? blank : Note(path: folder + "/" + blank.path, text: "", version: "")
    }
    private static func localTime(_ now: Date) -> (date: String, time: String) {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.calendar = Calendar(identifier: .gregorian)
        format.timeZone = .current
        format.dateFormat = "yyyy-MM-dd"
        let date = format.string(from: now)
        format.dateFormat = "HH:mm"
        return (date, format.string(from: now))
    }
    func openDailyNote(now: Date = Date()) {
        guard ready else { return }
        transition(leaving: true) {
            let clock = Self.localTime(now)
            let daily = try await self.core.get(Note.self, "dailyNote", ["date": clock.date, "time": clock.time])
            self.openInTab(daily, looks: await self.looks(of: daily))
            self.refreshLibrary(index: false)
            if self.linked { self.sync() }
            if daily.text.isEmpty { await self.beginWriting() }
        }
    }
    private func openInTab(_ next: Note, looks: Markdown? = nil) {
        if note.path == next.path && note.version == next.version {
            panel = nil
            return
        }
        if !note.version.isEmpty && note.path != next.path { leave(BackEntry(position: position, blank: false, search: found, anchor: nil, reopen: false)) }
        show(next, at: tabPositions[next.path], looks: looks)
        query = ""
    }
    /// The search in the list, for the way back to it.
    private var found: SearchPosition? { searchPosition.term.isEmpty ? nil : searchPosition }
    func insertTemplate(_ path: String, now: Date = Date()) {
        guard panel == .templates, editable else { return }
        let session = panelSession, generation = document
        transition {
            guard self.panelSession == session, self.document == generation else { return }
            // A note without a name has none for the template either.
            let title = self.note.version.isEmpty ? "" : VaultEntry(path: self.note.path, kind: .note).title
            let clock = Self.localTime(now)
            let result = try await self.core.get(TextResult.self, "templateText",
                ["path": path, "title": title, "date": clock.date, "time": clock.time])
            guard self.panelSession == session, self.document == generation, let editor = self.editor,
                  !self.composing, self.mode != .read else { return }
            self.busy = false
            if !result.text.isEmpty { editor.insert(result.text, completion: false) }
            self.panel = nil
        }
    }
    /// What a note looks like, so that its page does not begin as plain text. The page before it stays that long. A
    /// very long note would take longer than somebody waits, and gets its looks later.
    func looks(of value: Note) async -> Markdown? {
        guard !value.text.isEmpty, value.text.utf16.count <= 150_000, mode != .source || isSplit else { return nil }
        let (stream, done) = AsyncStream<Markdown?>.makeStream(), current = core
        Task.detached(priority: .userInitiated) {
            done.yield(try? current.parse(value.text, path: value.path))
            done.finish()
        }
        let timer = Task {
            do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
            done.finish()
        }
        defer { timer.cancel() }
        for await found in stream { return found }
        return nil
    }
    func looks(ofAny value: Note?) async -> Markdown? {
        guard let value else { return nil }
        return await self.looks(of: value)
    }
    func show(_ value: Note, at pos: Position? = nil, keepPanel: Bool = false, heading: String? = nil, byHand: Bool = true,
              looks: Markdown? = nil) {
        takesKeyboard = byHand
        leavesKeyboard = false
        if value.path != note.path && value.version != note.version { folding = [:] }
        // A blank note takes text at once, whatever the last note was shown in.
        if value.version.isEmpty && value.text.isEmpty && mode == .read { mode = writing.view == .source ? .source : .live }
        revision += 1
        capturedRevision = revision
        textGeneration += 1
        turnJournal(to: value)
        note = value
        toldUnread.remove(value.path)
        source = value.text
        dirty = false
        let count = value.text.utf16.count
        let start = min(max(pos?.index ?? Markdown.afterProperties(in: value.text), 0), count)
        sought = pos?.length ?? 0 > 0 ? start : nil
        selection = NSRange(location: start, length: min(max(pos?.length ?? 0, 0), count - start))
        scroll = pos?.scroll ?? 0
        spot = pos?.spot
        ready = true
        if !keepPanel || panel == .commandList { panel = nil }
        composing = false
        dismissMatching()
        refused = nil
        choices = []
        missingLink = nil
        deletion = nil
        reading = nil
        structure = Markdown()
        parsedText = ""
        liveText = nil
        part.clear()
        if !keepPanel && cover != nil { cover = nil }
        pictures.forget()
        embeds.forget()
        saveWorked()
        leftDraft = nil
        counts = nil
        if let looks {
            take(looks, of: value.text, at: revision)
            if let place = sought { unfold(around: place) }
        }
        document += 1
        #if os(iOS)
        // With real keys, the text takes them as soon as the sheet over it is gone.
        if byHand, RealKeys.ready, sheetStands || fileAction != nil { focused = document }
        #endif
        status = value.version.isEmpty ? "New Note" : "Saved"
        reveal(value.path)
        remember()
        analyze(heading: heading, painted: looks != nil)
        refresh()
    }
    /// Another text of a note came into its file.
    func reload(_ saved: Note) {
        if note.path == saved.path { renew(saved, keepPanel: false) } else { openInTab(saved) }
        refreshLibrary(index: false)
        if linked { sync() }
    }
    /// Another text of the open note came from somewhere else. The page takes it as one change that can be taken back,
    /// so that the caret stays at its words and the page at its lines.
    private func renew(_ latest: Note, keepPanel: Bool) {
        guard let change = TextMove(from: source, to: latest.text) else {
            // Only the version is another one.
            idle?.cancel()
            note = latest
            dirty = false
            status = "Saved"
            saveWorked()
            if !keepPanel || panel == .commandList { panel = nil }
            return
        }
        let place = change.place(position)
        if !dirty, !needsSnapshot, let sourceEditor {
            spot = place.spot
            if sourceEditor.take(change), source.utf8.elementsEqual(latest.text.utf8) {
                idle?.cancel()
                note = latest
                dirty = false
                status = "Saved"
                saveWorked()
                if !keepPanel || panel == .commandList { panel = nil }
                remember()
                refresh()
                return
            }
        }
        show(latest, at: place, keepPanel: keepPanel, byHand: false)
    }
    /// The text is in its file, or in another place that a person chose.
    private func saveWorked() {
        saveFailed = false
        if saveTroubles.contains(problem) { problem = "" }
        saveTroubles = []
        missTrouble = nil
        missTold = nil
    }
    /// A new way from here. The one that was ahead is given up.
    private func leave(_ entry: BackEntry) {
        stack.append(entry)
        ahead = []
    }
    func remember() {
        if !note.version.isEmpty {
            if !tabs.contains(note.path) {
                tabs.append(note.path)
                saveTabs()
            }
            if closed.contains(where: { $0.path == note.path }) { closed.removeAll { $0.path == note.path } }
            tabPositions[note.path] = position
            defaults.set(try? JSONEncoder().encode(position), forKey: "position." + core.root.path)
        }
    }
    var visibleTabs: [String] {
        note.version.isEmpty && !note.path.isEmpty && !tabs.contains(note.path) ? tabs + [note.path] : tabs
    }
    func forget(_ path: String) {
        tabs.removeAll { $0 == path }
        pinned.remove(path)
        tabPositions.removeValue(forKey: path)
        journals.removeAll { $0.path == path }
        // Another note can get that name.
        if named.to == path { named = ("", "") }
        saveTabs()
    }
    /// The same for a tab that a person closes, and may want back.
    func close(_ path: String) {
        guard let tab = tabs.firstIndex(of: path) else { return }
        var place = tabPositions[path] ?? Position(path: path, index: 0, scroll: 0)
        place.tab = tab
        place.pinned = pinned.contains(path)
        closed.append(place)
        if closed.count > 20 { closed.removeFirst() }
        forget(path)
    }
    func cycleTab(_ delta: Int) {
        let paths = visibleTabs
        guard paths.count > 1, panel == nil, let index = paths.firstIndex(of: note.path) else { return }
        let others = (1..<paths.count).map { paths[(index + paths.count + delta * $0) % paths.count] }
        go(others[0], orOneOf: others)
    }
    func closeTab(_ path: String) {
        guard panel == nil, !busy else { return }
        guard path == note.path else { close(path); return }
        transition(leaving: true) {
            let path = self.settled(path)
            if let next = await self.nextTab(beside: path) {
                let looks = await self.looks(of: next)
                self.close(path)
                self.show(next, at: self.tabPositions[next.path], looks: looks)
                return
            }
            self.close(path)
            self.defaults.removeObject(forKey: "position." + self.core.root.path)
            self.show(self.untitled())
        }
    }
    /// The note of the tab that takes the place of this one.
    func nextTab(beside path: String) async -> Note? {
        let index = tabs.firstIndex(of: path) ?? tabs.count
        return await firstTab(of: Array(tabs.dropFirst(index + 1)) + Array(tabs.prefix(index).reversed()))
    }
    /// The first of these tabs whose note can be read. A tab whose note is gone leaves. One whose note cannot be read
    /// stays, is named once, and says why whenever somebody chooses it.
    func firstTab(of paths: [String]) async -> Note? {
        let current = core
        var unread: [UnreadNote] = []
        defer { if current.root == core.root { tellPassed(unread) } }
        for path in paths {
            guard let place = await whereabouts(of: path, in: current) else { close(path); continue }
            if place != path { goOn(path, at: place) }
            do { return try await current.get(Note.self, "read", ["path": place]) }
            catch { unread.append(UnreadNote(path: place, reason: error.localizedDescription)) }
        }
        return nil
    }
    /// Reads a note that a person chose, also where another program moved it. One that is gone by now leaves the tabs
    /// and the list.
    private func readChosen(_ path: String) async throws -> Note {
        let current = core
        do { return try await current.get(Note.self, "read", ["path": path]) }
        catch {
            let missing = await Task.detached { current.lacks(path) }.value
            guard missing else { throw error }
            defer { refreshLibrary(index: false) }
            if path != note.path, let place = await whereabouts(of: path, in: current) {
                let found = try await current.get(Note.self, "read", ["path": place])
                if place != path {
                    goOn(path, at: place)
                    bringOthers()
                    tellMove(from: path, to: place)
                }
                return found
            }
            if tabs.contains(path), path != note.path { missTabs([path]) }
            throw Failure(tr("“{0}” was deleted.", VaultEntry(path: path, kind: .note).title))
        }
    }
    /// Gives the tab of a note to another one that has none. The way back keeps the place and the steps of the first.
    private func handTab(of path: String, to next: String) {
        guard let place = tabs.firstIndex(of: path), !tabs.contains(next), !pinned.contains(path) else { return }
        tabs[place] = next
        saveTabs()
    }
    /// Opens a note from a list or a link: in the tab of the open one, wherever it was found, or in a new tab.
    func visit(_ path: String, fromSearch: Bool = false, heading: String? = nil, matching: Hit? = nil, inNewTab: Bool? = nil) {
        go(path, fromSearch: fromSearch, heading: heading, replaceTab: !(inNewTab ?? Self.wantsTab), matching: matching)
    }
    /// Command is held, which asks for a new tab as in other programs.
    static var wantsTab: Bool {
        #if os(macOS)
        return NSEvent.modifierFlags.contains(.command)
        #else
        return false
        #endif
    }
    /// With `others`, the first of these tabs that can be read comes to the screen.
    func go(_ path: String? = nil, orOneOf others: [String] = [], fromSearch: Bool = false, heading: String? = nil,
            replaceTab: Bool = false, matching: Hit? = nil, atTab tab: Int? = nil, pinned fixed: Bool = false) {
        let search = found
        let hit = fromSearch ? hits.first(where: { $0.path == path }) : matching
        let reopen = panel == .library
        transition(leaving: true) {
            let from = BackEntry(position: self.position, blank: self.note.version.isEmpty,
                                 search: search, anchor: fromSearch ? path : nil, reopen: reopen)
            let destination: Note
            if !others.isEmpty {
                guard let next = await self.firstTab(of: others) else { throw CancellationError() }
                destination = next
            } else if let path { destination = try await self.readChosen(path) }
            else { destination = self.newNote() }
            var selected: Position?
            if let hit, hit.path == destination.path {
                let range = await Task.detached { hit.selection(in: destination.text) }.value
                if let range {
                    selected = Position(path: destination.path, index: range.location, scroll: 0, length: range.length)
                }
            }
            let looks = await self.looks(of: destination)
            if !from.blank || fromSearch { self.leave(from) } else { self.ahead = [] }
            if replaceTab { self.handTab(of: from.position.path, to: destination.path) }
            else if let tab, !self.tabs.contains(destination.path) {
                let first = self.tabs.filter { self.pinned.contains($0) }.count
                self.tabs.insert(destination.path, at: fixed ? min(tab, first) : min(max(tab, first), self.tabs.count))
                if fixed { self.pinned.insert(destination.path) }
                self.saveTabs()
            }
            self.show(destination, at: selected ?? self.tabPositions[destination.path], heading: heading, looks: looks)
            // Back brings the search again.
            self.query = ""
            if path == nil { await self.beginWriting() }
        }
    }
    /// Somebody asked for a note to write in, so its text gets the keyboard.
    private func beginWriting() async {
        if mode == .read { mode = writing.view == .source ? .source : .live }
        #if os(iOS)
        busy = false
        // A sheet that is on its way out takes the keyboard once more.
        if sheetStands || fileAction != nil { focused = document }
        await Task.yield()
        editor?.focus()
        #endif
    }
    func back() {
        if !stack.isEmpty { travel(ahead: false) }
    }
    /// Takes the last step back again.
    func forward() {
        if !ahead.isEmpty { travel(ahead: true) }
    }
    private func travel(ahead forward: Bool) {
        transition(leaving: true) {
            let here = BackEntry(position: self.position, blank: self.note.version.isEmpty,
                                 search: nil, anchor: nil, reopen: false)
            @MainActor func drop() { if forward { self.ahead.removeLast() } else { self.stack.removeLast() } }
            var target: Note?, unread: [BackEntry] = [], passed: [UnreadNote] = []
            while let entry = forward ? self.ahead.last : self.stack.last {
                let path = entry.position.path
                if entry.blank {
                    target = Note(path: path, text: "", version: "")
                    break
                }
                // Another app or device may have moved or deleted a note since.
                if let place = await self.whereabouts(of: path, in: self.core) {
                    if place != path { self.goOn(path, at: place) }
                    do {
                        target = try await self.core.get(Note.self, "read", ["path": place])
                        break
                    } catch {
                        // One note that cannot be read does not end the way to the others.
                        passed.append(UnreadNote(path: place, reason: error.localizedDescription))
                        unread.append(entry.moved { $0 == path ? place : $0 })
                    }
                } else { self.close(path) }
                drop()
            }
            guard let destination = target, let last = forward ? self.ahead.last : self.stack.last else {
                // With none that can be read, the whole folder may be away for a while.
                if forward { self.ahead = unread.reversed() } else { self.stack = unread.reversed() }
                throw Failure(passed.first?.words ?? tr("The previous note was deleted."))
            }
            let looks = await self.looks(of: destination)
            drop()
            if !here.blank { if forward { self.stack.append(here) } else { self.ahead.append(here) } }
            if !last.blank { self.handTab(of: here.position.path, to: destination.path) }
            self.show(destination, at: last.position, looks: looks)
            self.tellPassed(passed)
            if let search = last.search {
                self.selectSearch(search, anchor: last.anchor)
                if last.reopen { self.panel = .library }
            } else { self.query = "" }
        }
    }
    func jump(_ offset: Int, remember: Bool = true) {
        guard annotationsReady, !composing else { return }
        if remember && offset != selection.location && (!note.version.isEmpty || dirty) {
            leave(BackEntry(position: position, blank: false, search: nil, anchor: nil, reopen: false))
        }
        selection = NSRange(location: min(offset, source.utf16.count), length: 0)
        if unfold(around: offset) { paint += 1 }
        takesKeyboard = true
        leavesKeyboard = false
        // The page goes to the caret from here, unless it can be seen already.
        scroll = 0
        spot = nil
        document += 1
        panel = nil
        if cover != nil { cover = nil }
        part.choose(offset, of: structure.headings)
    }
    func changed() {
        idle?.cancel()
        analysis?.cancel()
        if reading != nil && !showsBeside { reading = nil }
        part.forget()
        revision += 1
        if !dirty { dirty = true }
        if status != "Editing" { status = "Editing" }
    }
    /// A page with the text as it is now: a new one, or the same one with another tick, which keeps its place.
    func keepReading(_ page: EmbeddedReading?) {
        guard let page else { return }
        reading = page
        readRevision = revision
    }
    /// The reading view has the text as it is now.
    var pageIsCurrent: Bool { readRevision == revision }
    /// The reading view stands beside text that somebody writes in.
    private var showsBeside: Bool { isSplit && mode != .read }
    /// The reading view waits for the looks of the text.
    var keepsReading: Bool {
        showsBeside ? composing || !annotationsReady : mode == .read && pageIsCurrent && !looksReady
    }
    func snapshot(_ text: String, marked: Bool) {
        composing = marked
        source = text
        capturedRevision = revision
        guard dirty else { return }
        if !marked { analyze() }
        idle?.cancel()
        let rev = revision, delay = writing.delay
        idle = Task {
            do {
                try await Task.sleep(for: .milliseconds(delay))
                // The note may be on its way to another place.
                while missed?.path == note.path { try await Task.sleep(for: .milliseconds(100)) }
                guard revision == rev else { return }
                checkpoint(finished: false)
                // A new note whose first line rests gets its name without another key.
                guard !marked, note.version.isEmpty else { return }
                try await Task.sleep(for: .seconds(30))
                guard revision == rev else { return }
                checkpoint()
            } catch { }
        }
    }
    /// Leaving a new note finishes it. Until then it stays a draft while its first line is written.
    func checkpoint(finished: Bool = true) {
        remember()
        guard dirty else { return }
        if needsSnapshot { editor?.capture() }
        guard !needsSnapshot else { return }
        let current = core
        if composing {
            let fields = ["path": note.path, "text": source, "version": note.version]
            leftDraft?.text = source
            perform { try await current.run("draft", fields) }
        } else {
            perform {
                do { try await self.flush(finished: finished) }
                catch is CancellationError { throw CancellationError() }
                catch {
                    let trouble = tr("Could not save: {0}", error.localizedDescription), lost = self.note
                    guard self.missed?.path == lost.path else { throw Failure(trouble) }
                    // The note is looked for, and this is told when nobody finds it.
                    if finished || self.missTold != lost.path + "\n" + lost.version { self.missTrouble = trouble }
                }
            }
        }
    }
    /// Saves the note that is left. When that fails, its text becomes a draft, or a note of the
    /// scratchpad where the folder does not even answer. Throws only where no place took it.
    private func keepText() async throws -> KeptText? {
        do {
            try await flushInTime()
            guard dirty else { return nil }
            throw Failure(tr("Save your changes before switching notes."))
        } catch is CancellationError { throw CancellationError() }
        catch {
            // A save that is still blocked can finish, but no longer changes what is on the screen.
            saveGeneration += 1
            saving?.cancel()
            saving = nil
            idle?.cancel()
            let title = VaultEntry(path: note.path, kind: .note).title, blank = note.version.isEmpty
            let fields = ["path": note.path, "text": source, "version": note.version]
            var inDrafts = false
            if !(error is Unresponsive) { inDrafts = (try? await core.run("draft", fields)) != nil }
            if !inDrafts {
                do { try await Core.scratch.run("saveNew", ["path": untitled().path, "text": source, "finished": true]) }
                catch let second { throw core.isScratch ? second : error }
            }
            dirty = false
            return KeptText(title: blank ? tr("New Note") : title, reason: error.localizedDescription,
                            inDrafts: inDrafts, root: core.root)
        }
    }
    private func flushInTime() async throws {
        guard core.selectedFolder else { try await flush(); return }
        let (stream, done) = AsyncThrowingStream<Void, Error>.makeStream()
        Task {
            do { try await self.flush(); done.finish() }
            catch { done.finish(throwing: error) }
        }
        let timer = Task {
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            done.finish(throwing: Unresponsive())
        }
        defer { timer.cancel() }
        for try await _ in stream {}
    }
    /// The window or the app closes. The text is kept without a question, so nothing holds them open.
    func keepBeforeClosing() async {
        takeWord()
        if composing { try? await core.run("draft", ["path": note.path, "text": source, "version": note.version]) }
        else { _ = try? await keepText() }
    }
    /// Text of an earlier run that never reached its file. The core names new notes by itself.
    private func findDrafts() async {
        let current = core
        func waiting() async -> Bool {
            guard let drafts = try? await current.get([Version].self, "drafts"), current.root == core.root else { return false }
            return drafts.contains { $0.version?.isEmpty == false && !(dirty && $0.path == note.path) }
        }
        guard await waiting() else { return }
        // A save that is under way keeps its text as a draft until it knows the place of the note.
        if let saving { try? await saving.value }
        guard await waiting(), !draftsWait else { return }
        guard problem.isEmpty else { draftsHeld = true; return }
        problem = tr("There is text that was not saved.")
        draftsWait = true
    }
    /// Something begins anew, so what went wrong before is over. Text that was not saved is not.
    private func dropProblem() {
        if !draftsWait && !saveTroubles.contains(problem) { problem = "" }
    }
    /// Looks once more when the notice is gone that stood before.
    private func seekDrafts() {
        draftsHeld = false
        Task {
            // What took the notice away can still open another vault or fail.
            while busy { try? await Task.sleep(for: .milliseconds(50)) }
            await findDrafts()
        }
    }
    func flush(finished: Bool = true) async throws {
        while let saving { try await saving.value }
        guard dirty && !composing else { return }
        saveGeneration += 1
        let generation = saveGeneration
        let job = Task {
            defer { if generation == saveGeneration { saving = nil } }
            try Task.checkCancellation()
            try await saveRevision(finished: finished)
        }
        saving = job
        try await job.value
    }
    private func saveRevision(finished: Bool) async throws {
        // A previous write can finish between a keystroke and the delayed capture.
        // Never label the earlier buffer with the newer TextKit revision.
        if needsSnapshot { editor?.capture() }
        guard !needsSnapshot, !composing else { throw CancellationError() }
        let rev = revision
        let current = core
        let created = note.version.isEmpty, path = note.path, text = source
        let fields: [String: Any] = created ? ["path": path, "text": text, "finished": finished]
            : ["path": path, "text": text, "version": note.version]
        status = "Saving"
        do {
            let base = note.text
            let answer = try await created ? (note: current.get(Note.self, "saveNew", fields), joined: false)
                : Self.write(fields, over: base, in: current)
            let result = answer.note
            try Task.checkCancellation()
            guard current.root == core.root && path == note.path else { throw CancellationError() }
            let left = leftDraft
            leftDraft = nil
            if answer.joined {
                takeJoined(result, saved: text, at: rev)
                return
            }
            if result.version.isEmpty {
                saveWorked()
                if revision == rev {
                    dirty = text.contains { !$0.isWhitespace }
                    status = dirty ? "Draft saved" : "New Note"
                }
                return
            }
            if created { named = (path, result.path) }
            note = result
            saveWorked()
            if revision == rev {
                dirty = false
                status = "Saved"
            }
            remember()
            if created {
                inventoryRevision += 1
                tree.addNote(result.path, sort: sort)
                drawRows()
                search()
            }
            refresh()
            if let left, left.path != result.path {
                await Self.discard(left, savedAs: text, in: current)
                guard current.root == core.root else { return }
            }
            if linked { sync() }
        } catch {
            // Another window can have given the note a new path meanwhile.
            guard !Task.isCancelled, current.root == core.root, path == note.path else { throw CancellationError() }
            let lost = note, gone = await Task.detached { !created && current.lacks(path) }.value
            if gone {
                leftDraft = (path, lost.version, text)
                // Perhaps the note only has another name or place.
                let place = await Task.detached { current.moved(path, version: lost.version, text: lost.text) }.value
                guard !Task.isCancelled, current.root == core.root, path == note.path else { throw CancellationError() }
                if let place, place == path || !tabs.contains(place) {
                    if place != path { follow(to: place, saving: false) }
                    try await saveRevision(finished: finished)
                    return
                }
                missNote(after: .seconds(2))
            }
            status = "Cannot Save"
            saveFailed = true
            saveTroubles = [error.localizedDescription, tr("Could not save: {0}", error.localizedDescription)]
            throw error
        }
    }
    /// The text of a save that failed is in a file now, so it is no longer among those that were not saved.
    private static func discard(_ left: (path: String, version: String, text: String), savedAs text: String, in core: Core) async {
        guard let drafts = try? await core.get([Version].self, "drafts") else { return }
        for draft in drafts where draft.path == left.path && draft.version == left.version
            && (draft.text == left.text || draft.text == text) {
            try? await core.run("discard", ["id": draft.id])
        }
    }
    /// Writes a text over the one that it came from. Where another program, device or window wrote other lines
    /// meanwhile, the file and the answer have both changes. Otherwise the person is asked.
    private static func write(_ fields: [String: Any], over base: String, in core: Core) async throws -> (note: Note, joined: Bool) {
        do { return (try await core.get(Note.self, "save", fields), false) }
        catch {
            var both = fields
            both["base"] = base
            guard !(error is CancellationError), let note = try? await core.get(Note.self, "saveMerged", both) else { throw error }
            return (note, true)
        }
    }
    /// The file has the saved text and what others wrote. The page gets their part as a change from outside.
    private func takeJoined(_ latest: Note, saved text: String, at rev: Int) {
        saveWorked()
        if revision == rev, !composing {
            dirty = false
            renew(latest, keepPanel: true)
        } else {
            // What was typed since belongs to the text that was saved. With its old version, the next save joins it
            // with the file in the same way.
            note = Note(path: note.path, text: text, version: note.version)
        }
        refresh()
        if linked { sync() }
    }
    private struct Reading {
        let parsed: Markdown
        let change: LookChange?
        let time: Duration
    }
    /// Reads a text off the main thread. The one before ends first, so there is never more than one under way.
    private func read(looksOf text: String, following old: (text: String, looks: Markdown)? = nil) async throws -> Reading {
        let before = parsing, current = core, path = note.path
        let job = Task.detached(priority: .userInitiated) { () async throws -> Reading in
            _ = await before?.result
            try Task.checkCancellation()
            let start = ContinuousClock.now
            let parsed = try current.parse(text, path: path)
            try Task.checkCancellation()
            let change = old.flatMap { LookChange(from: $0.looks, $0.text, to: parsed, text) }
            return Reading(parsed: parsed, change: change, time: start.duration(to: .now))
        }
        parsing = job
        let result = try await withTaskCancellationHandler { try await job.value } onCancel: { job.cancel() }
        pace = (result.time, text.utf16.count)
        return result
    }
    private func take(_ parsed: Markdown, of text: String, at rev: Int) {
        var parsed = parsed
        parsed.missing = structure.missing
        structure = parsed
        parsedText = text
        parsedRevision = rev
    }
    /// How long the looks of a very long note wait, so that reading it does not fill all of the time.
    static func rest(after time: Duration, length: Int) -> Duration {
        length > 100_000 ? min(time * 3, .seconds(1)) : .zero
    }
    /// Lets the looks follow the typing, without a pause in it. An answer for a text that is no longer there is dropped.
    func followTyping(_ text: @escaping @MainActor () -> String?) {
        guard mode == .live, !looksReady else { return }
        liveText = text
        guard !following else { return }
        following = true
        Task {
            defer { following = false }
            while liveText != nil {
                let rest = Self.rest(after: pace.time, length: pace.length)
                if rest > .zero { try? await Task.sleep(for: rest) }
                let live = liveText?()
                liveText = nil
                guard let live, !composing else { return }
                let rev = revision
                guard let result = try? await read(looksOf: live, following: (parsedText, structure)),
                      revision == rev, !composing else { continue }
                take(result.parsed, of: live, at: rev)
                sourceEditor?.restyle(result.change)
            }
        }
    }
    private struct Matches {
        var found: [LinkCandidate] = []
        var typed = ""
        /// Nil where no name is typed.
        var mark: Int?
    }
    private func refuses(_ name: Matches) -> Bool {
        guard let refused, refused.mark == name.mark else { return false }
        return refused.typed == nil || refused.typed == name.typed
    }
    /// The notes and headings for the text after "[[", or the tags for the one after "#". The core ranks them
    /// identically on every OS.
    private func candidates(in text: String, caret: Int, looks: Markdown, typing: Bool) async -> Matches {
        guard mode != .read, selection.length == 0 else { return Matches() }
        let source = text as NSString
        guard let query = Markdown.completionQuery(in: source, caret: caret),
              let begin = Markdown.completionRange(in: source, caret: caret)?.location, !looks.isCode(begin) else {
            // A tag that is only read keeps Enter for the line.
            guard typing, let tag = Markdown.tagLine(in: source, caret: caret), !looks.isCode(tag.mark) else { return Matches() }
            let letters = NSRange(location: tag.mark + 1, length: caret - tag.mark - 1)
            let name = Matches(typed: source.substring(with: letters), mark: tag.mark)
            var request: [String: Any] = ["line": tag.line, "path": note.path, "limit": 8]
            // Only the unsaved text tells which tags the note itself has.
            if text.utf16.count <= 200_000 { request["text"] = text }
            guard !refuses(name), let answer = try? await core.get(TagCandidates.self, "tagCandidates", request),
                  !answer.tags.isEmpty else { return name }
            return Matches(found: answer.items, typed: answer.typed, mark: tag.mark)
        }
        let name = Matches(typed: query, mark: begin)
        if refuses(name) { return name }
        var request: [String: Any] = ["query": query, "path": note.path, "limit": 8]
        // Headings of the edited note come from unsaved text. A very long note uses its saved copy.
        if text.utf16.count <= 200_000 { request["text"] = text }
        if Markdown.isRow(caret, in: source, of: looks.tables) { request["table"] = true }
        guard let found = try? await core.get([LinkCandidate].self, "linkCandidates", request) else { return name }
        if found.isEmpty, let new = LinkCandidate(newNote: query) { return Matches(found: [new], typed: query, mark: begin) }
        return Matches(found: found, typed: query, mark: begin)
    }
    /// `painted` stands for a page that began with its looks.
    private func analyze(heading: String? = nil, painted: Bool = false) {
        analysis?.cancel()
        let text = source, rev = revision, caret = selection.location, typing = dirty
        analysis = Task {
            do {
                try await Task.sleep(for: .milliseconds(70))
                // The looks that followed the typing are here already.
                var result: Reading?
                if parsedRevision != rev { result = try await read(looksOf: text) }
                let name = await candidates(in: text, caret: caret, looks: result?.parsed ?? structure, typing: typing)
                guard !Task.isCancelled, revision == rev, !needsSnapshot, !composing else { return }
                if let result { take(result.parsed, of: text, at: rev) }
                if let place = sought { unfold(around: place) }
                sought = nil
                if !painted { paint += 1 }
                // Without a link there is no other note that the page would wait for.
                if reading != nil, !pageIsCurrent, embedRequest == nil { reading = nil }
                checkLinks()
                recount()
                if let heading { followHeading(heading, remember: false); return }
                if selection == NSRange(location: caret, length: 0) {
                    // Escape can have come while the core looked for them.
                    let options = refuses(name) ? [] : name.found
                    if refused?.mark != name.mark { refused = nil }
                    matchingCaret = caret
                    matchingMark = name.mark
                    if name.typed != matchingQuery { matchingIndex = 0 }
                    matchingQuery = name.typed
                    if matching != options { matching = options }
                    if !matching.indices.contains(matchingIndex) { matchingIndex = 0 }
                    locateMatching()
                } else { dismissMatching() }
            } catch { }
        }
    }
    /// Finds out which links lead nowhere yet. They look different until their note is there.
    private func checkLinks() {
        linkJob?.cancel()
        guard annotationsReady else { return }
        let targets = Set(structure.links.map(\.target)).sorted(), current = core, rev = revision
        guard !targets.isEmpty else { return }
        linkJob = Task {
            guard let found = try? await current.get([String].self, "missingLinks", ["targets": targets]),
                  !Task.isCancelled, revision == rev, current.root == core.root else { return }
            let missing = Set(found)
            guard structure.missing != missing else { return }
            structure.missing = missing
            paint += 1
        }
    }
    var canComplete: Bool { !matching.isEmpty && mode != .read && panel == nil && !busy }
    func complete(_ candidate: LinkCandidate) {
        guard canComplete else { return }
        if candidate.kind == "tag" { takeTag(candidate.insert) }
        else { editor?.insert("[[" + candidate.insert + "]]", completion: true) }
        dismissMatching()
    }
    /// A late click finds other letters there, and changes nothing.
    private func takeTag(_ tag: String) {
        editor?.capture()
        let length = matchingQuery.utf16.count, typed = NSRange(location: matchingCaret - length, length: length)
        let text = source as NSString
        guard editable, !composing, selection == NSRange(location: matchingCaret, length: 0), typed.location > 0,
              NSMaxRange(typed) <= text.length, text.substring(with: typed) == matchingQuery else { return }
        // The tag is complete now, also where no other note has it.
        refused = (mark: typed.location - 1, typed: tag)
        editor?.replace(NoteEdit(range: typed, replacement: tag,
                                 selection: NSRange(location: typed.location + tag.utf16.count, length: 0)))
    }
    // A key accepts the chosen candidate only at the caret it was computed for.
    func completeChosen(at caret: NSRange) -> Bool {
        guard canChoose(at: caret) else { return false }
        complete(matching[matchingIndex])
        return true
    }
    func stepMatching(_ step: Int, at caret: NSRange) -> Bool {
        guard canChoose(at: caret) else { return false }
        matchingIndex = (matchingIndex + step + matching.count) % matching.count
        return true
    }
    func canChoose(at caret: NSRange) -> Bool {
        canComplete && !composing && caret.length == 0 && caret.location == matchingCaret
            && matching.indices.contains(matchingIndex)
    }
    /// Escape closes the candidates of the name that is typed now. The next name gets its own.
    func closeMatching() -> Bool {
        guard canComplete, !composing else { return false }
        if let mark = matchingMark { refused = (mark: mark, typed: nil) }
        dismissMatching()
        return true
    }
    func dismissMatching() {
        if !matching.isEmpty { matching = [] }
        if matchingIndex != 0 { matchingIndex = 0 }
        if suggestionLine != nil { suggestionLine = nil }
    }
    /// The candidates follow the line of the link while the note scrolls.
    func locateMatching() {
        guard canComplete else { return }
        let line = editor?.line(at: max(0, matchingCaret - matchingQuery.utf16.count))
        let caret = editor?.line(at: matchingCaret)
        // A name that wrapped continues on the next line.
        let place = line.flatMap { start in caret.map { start.midY < $0.minY ? $0 : start } }
        if suggestionLine != place { suggestionLine = place }
    }
    /// A caret that moves without an edit leaves the link that the candidates are for.
    func caretMoved() {
        countAgain()
        guard !matching.isEmpty else { return }
        Task {
            // An edit moves the caret first and reports its change right after.
            guard annotationsReady, !composing, selection.length > 0 || selection.location != matchingCaret else { return }
            dismissMatching()
        }
    }
    func toggleFolder(_ path: String) {
        if !collapsed.insert(path).inserted { collapsed.remove(path) }
        drawRows()
    }
    func setFoldersCollapsed(_ value: Bool) {
        collapsed = value ? Set(tree.folders) : []
        drawRows()
    }
    func refreshBookmarks() async throws {
        let id = UUID()
        bookmarkRead = id
        let paths = try await core.get([String].self, "bookmarks")
        if !Task.isCancelled && bookmarkRead == id { bookmarks = paths }
    }
    func countWaiting() {
        struct Waiting: Decodable { let id: String }
        guard ready else { return }
        let current = core
        Task {
            guard let items = try? await current.get([Waiting].self, "proposals"), current.root == core.root,
                  waiting != items.count else { return }
            waiting = items.count
        }
    }
    func setBookmark(_ path: String, enabled: Bool) {
        guard ready else { return }
        transition {
            let paths = try await self.core.get([String].self, "setBookmark", ["path": path, "enabled": enabled])
            self.bookmarkRead = UUID()
            self.bookmarks = paths
        }
    }
    private func reveal(_ path: String) {
        guard !collapsed.isEmpty else { return }
        let before = collapsed.count
        collapsed = collapsed.filter { !path.hasPrefix($0 + "/") }
        if collapsed.count != before { drawRows() }
    }
    private func drawRows() { treeRows = tree.rows(collapsed: collapsed, attachments: showsAttachments) }
    func showAttachments(_ shown: Bool) {
        guard shown != showsAttachments else { return }
        showsAttachments = shown
        defaults.set(shown, forKey: "showAttachments." + core.root.path)
        drawRows()
    }
    func sortList(by order: VaultSort) {
        guard order != sort else { return }
        sort = order
        defaults.set(order.rawValue, forKey: "sort." + core.root.path)
        refreshLibrary(index: false)
    }
    func refreshLibrary(index: Bool = true) {
        inventoryRevision += 1
        guard listing == nil else { return }
        indexing = true
        let current = core
        listing = Task {
            defer {
                if !Task.isCancelled { listing = nil; indexing = false }
            }
            do {
                try await Task.sleep(for: .milliseconds(120))
                var build = index
                while true {
                    let generation = inventoryRevision, order = sort, before = treeRows, closed = collapsed, all = showsAttachments
                    let (inventory, rows) = try await Task.detached(priority: .utility) { () throws -> (VaultTree, [VaultEntry]?) in
                        let folders = try current.decoded([String].self, "folders", ["sort": order.folders.rawValue])
                        try Task.checkCancellation()
                        let files = try current.decoded([String].self, "list", ["includeAttachments": true, "sort": order.rawValue])
                        try Task.checkCancellation()
                        let sources = try current.decoded([String].self, "sourceList", [:])
                        let tree = VaultTree(folders: folders, files: files, sources: sources)
                        let rows = tree.rows(collapsed: closed.intersection(folders), attachments: all)
                        // Nothing is drawn again for a list that stays the same.
                        return (tree, rows == before ? nil : rows)
                    }.value
                    try Task.checkCancellation()
                    if generation == inventoryRevision {
                        tree = inventory
                        // Another program can have moved the note of a tab, or taken it away.
                        missTabs(tabs.filter { $0 != note.path && !inventory.contains($0) })
                        let folded = collapsed.intersection(inventory.folders)
                        if folded != collapsed { collapsed = folded }
                        if collapsed != closed.intersection(inventory.folders) || showsAttachments != all || treeRows != before { drawRows() }
                        else if let rows { treeRows = rows }
                        if !listed { listed = true }
                        search()
                        if !note.version.isEmpty, !inventory.contains(note.path) { try? await reloadCurrent() }
                    }
                    if build { try await current.run("index") }
                    if generation == inventoryRevision {
                        try await refreshBookmarks()
                        countWaiting()
                    }
                    try Task.checkCancellation()
                    build = false
                    if generation == inventoryRevision { break }
                }
                pictures.retry()
                embeds.renew(path: note.path, core: core)
                checkLinks()
                refresh()
                if !draftsSought {
                    draftsSought = true
                    await findDrafts()
                }
            } catch is CancellationError { } catch {
                if !Task.isCancelled { problem = error.localizedDescription }
            }
        }
    }
    private func refresh() {
        refreshJob?.cancel()
        let current = core, path = note.path
        if incomingPath != path { incoming = LinkedMentions() }
        incomingPath = path
        // Pages that were already opened stay open when the index changes.
        let shown = max(30, incoming.items.count)
        refreshJob = Task {
            do {
                try await Task.sleep(for: .milliseconds(100))
                if !query.isEmpty { search() }
                // Before the first note there is nothing that others could link to.
                guard !path.isEmpty else { return }
                let entries = try await current.get(LinkedMentions.self, "linkedMentions", ["path": path, "limit": shown])
                try Task.checkCancellation()
                incoming = entries
            } catch is CancellationError { } catch { problem = error.localizedDescription }
        }
    }
    func moreIncoming() {
        guard let cursor = incoming.next else { return }
        let current = core, path = note.path, before = incoming
        Task {
            do {
                let page = try await current.get(LinkedMentions.self, "linkedMentions",
                                                 ["path": path, "limit": 30, "cursor": cursor])
                guard note.path == path, incoming == before else { return }
                incoming = LinkedMentions(items: before.items + page.items, next: page.next, notes: page.notes)
            } catch { problem = error.localizedDescription }
        }
    }
    func previousPage() {
        guard !searching, !busy, !searchPosition.pages.isEmpty else { return }
        var destination = searchPosition
        destination.pages.removeLast()
        selectSearch(destination)
    }
    func nextPage() {
        guard !searching, !busy, let nextCursor, !nextCursor.isEmpty else { return }
        var destination = searchPosition
        destination.pages.append(.init(cursor: nextCursor, offset: searchPosition.offset + hits.count))
        selectSearch(destination)
    }
    private func selectSearch(_ position: SearchPosition, anchor: String? = nil) {
        resultAnchor = anchor
        guard searchPosition != position else { return }
        // The rows for other words stay until the new ones are there. Another page begins empty.
        if position.query == searchPosition.query || !position.pages.isEmpty || anchor != nil {
            hits = []
            answered = false
        }
        searchPosition = position
        nextCursor = nil
        search()
    }
    private func search() {
        searchJob?.cancel()
        let current = core, position = searchPosition, term = searchPosition.term
        searching = !term.isEmpty
        if term.isEmpty {
            if !hits.isEmpty { hits = [] }
            if offered != nil { offered = nil }
            if answered { answered = false }
            return
        }
        searchJob = Task {
            defer { if !Task.isCancelled { searching = false } }
            do {
                try await Task.sleep(for: .milliseconds(45))
                var request: [String: Any] = ["query": term, "limit": 50]
                if let cursor = position.pages.last?.cursor { request["cursor"] = cursor }
                let page = try await current.searchPage("searchPage", request)
                try Task.checkCancellation()
                let named = try await notes(named: term)
                guard current.root == core.root, position == searchPosition else { return }
                // Rust ranks and deduplicates names, aliases and body matches across pages.
                hits = Hit.joined(named: named, page: page.items, first: position.pages.isEmpty)
                nextCursor = page.next
                offered = hasNextPage ? nil : creatable(term)
                answered = true
            } catch { if !Task.isCancelled { problem = error.localizedDescription } }
        }
    }
    /// The notes whose names have all of several words. The core finds the words anywhere in a note, in no order.
    private func notes(named term: String) async throws -> [String] {
        let filter = CommandFilter(term)
        guard filter.isSeveralWords else { return [] }
        let current = core, tree = self.tree
        let found = await Task.detached(priority: .userInitiated) { () -> [String] in
            let paths = tree.notes, names = (try? current.decoded([NoteAlias].self, "aliases", [:])) ?? []
            return filter.notes(paths, others: Dictionary(grouping: names, by: \.path).mapValues { $0.map(\.title) })
        }.value
        try Task.checkCancellation()
        return found
    }
    private func followHeading(_ title: String, remember: Bool = true) {
        if annotationsReady, let heading = structure.headings.first(where: {
            $0.title.caseInsensitiveCompare(title) == .orderedSame
        }) { jump(heading.start, remember: remember) }
        else { problem = tr("Heading not found.") }
    }
    func chooseLink(_ path: String) { visit(path, heading: choiceHeading, inNewTab: choiceTab) }
    func createLinkedNote(_ path: String) {
        missingLink = nil
        apply(.newNote((path as NSString).deletingLastPathComponent), to: path)
    }
    func resolve(_ link: String, inNewTab: Bool = false) {
        let heading = link.firstIndex(of: "#").map { String(link[link.index(after: $0)...]) }
        if link.hasPrefix("#") {
            followHeading(heading ?? "")
            return
        }
        let generation = document, current = core, session = panelSession
        perform {
            let found = try await current.get([String].self, "resolve", ["target": link])
            guard self.document == generation, self.panelSession == session else { return }
            if found.isEmpty, Source.types.contains(Markdown.attachmentType(link) ?? "") {
                // HTML pages and their sources are neither notes nor attachments.
                let from = self.note.path
                let all = try await current.get([String].self, "sourceList")
                guard self.document == generation, self.panelSession == session else { return }
                let files = Source.targets(link, note: from, all: all)
                if files.count == 1 { try await self.showSource(files[0], in: current) }
                else if files.isEmpty { throw Failure(tr("File not found.")) }
                else { self.sources = files; self.panel = .sources }
                return
            }
            if found.isEmpty {
                if let kind = Markdown.attachmentType(link) {
                    let kinds = try await current.get([String].self, "attachmentTypes")
                    guard self.document == generation, self.panelSession == session else { return }
                    if kinds.contains(kind) {
                        let attachment: AttachmentFile
                        do { attachment = try await current.get(AttachmentFile.self, "attachmentFile", ["path": link]) }
                        catch { throw Failure(tr("Cannot open “{0}”. {1}", link, error.localizedDescription)) }
                        guard self.document == generation, self.panelSession == session else { return }
                        self.showQuickLook(URL(fileURLWithPath: attachment.file), in: current)
                        return
                    }
                }
                let new = try await current.get(NewLinkPath.self, "newLinkPath", ["target": link])
                guard self.document == generation, self.panelSession == session else { return }
                guard let path = new.path else { throw Failure(tr("Note not found.")) }
                self.missingLink = path
                return
            }
            self.choiceHeading = heading
            self.choiceTab = inNewTab
            if found.count == 1 { self.chooseLink(found[0]) }
            else { self.choices = found; self.panel = .outline }
        }
    }
    // The core has checked that the file is a supported attachment inside this Vault.
    // Markdown never becomes a path or a URL on this side.
    private func showQuickLook(_ file: URL, in vault: Core) {
        closeQuickLook()
        if vault.selectedFolder && vault.root.startAccessingSecurityScopedResource() { quickLookScope = vault.root }
        quickLook = file
    }
    func closeQuickLook() {
        if quickLook != nil { quickLook = nil }
        quickLookScope?.stopAccessingSecurityScopedResource()
        quickLookScope = nil
    }
    func openEntry(_ entry: VaultEntry, inNewTab: Bool? = nil, fromSearch: Bool = false) {
        switch entry.kind {
        case .folder: toggleFolder(entry.path)
        case .note: visit(entry.path, fromSearch: fromSearch, inNewTab: inNewTab)
        case .source: openSource(entry.path)
        case .hidden: showAttachments(true)
        case .attachment:
            let current = core
            perform {
                let file = try await current.get(AttachmentFile.self, "attachmentFile", ["path": "./" + entry.path])
                guard current.root == self.core.root else { return }
                self.showQuickLook(URL(fileURLWithPath: file.file), in: current)
            }
        }
    }
    private func read(_ path: String) async throws -> Note {
        let path = settled(path)
        if path == note.path { return note }
        return try await core.get(Note.self, "read", ["path": path])
    }
    /// The links in other notes went along with a move, or back with it. The open note can be one of them.
    private func takeLinks(_ moved: MovedEntry) async {
        if !moved.skipped.isEmpty { problem = tr("Notes whose links could not be updated: {0}", moved.skipped.count) }
        if !moved.updated.isEmpty { await lookAgain(resolving: true) }
    }
    /// Makes a copy beside the note and opens it. It gets a number where the name is taken.
    func duplicate(_ entry: VaultEntry) {
        let entry = VaultEntry(path: settled(entry.path), kind: .note), action = FileAction.duplicate(entry)
        let stem = (entry.parent.isEmpty ? "" : entry.parent + "/") + action.suggestedName
        var name = stem + ".md", number = 1
        while tree.takes(name) {
            name = "\(stem) \(number).md"
            number += 1
        }
        apply(action, to: name)
    }
    func apply(_ action: FileAction, to name: String) {
        var leaving = false
        switch action {
        case .newNote: leaving = true
        // A copy of another note takes the place of the open one too.
        case .duplicate(let entry): leaving = entry.path != note.path
        default: break
        }
        transition(leaving: leaving) {
            switch action {
            case .newFolder:
                try await self.core.run("createFolder", ["path": name])
            case .newNote, .duplicate:
                let next: Note
                if let entry = action.entry {
                    let old = try await self.read(entry.path)
                    next = try await self.core.get(Note.self, "duplicate",
                        ["path": old.path, "version": old.version, "to": name])
                } else {
                    next = try await self.core.get(Note.self, "save", ["path": name, "version": "", "text": ""])
                }
                self.openInTab(next, looks: await self.looks(of: next))
            case .move(let entry), .rename(let entry):
                let old = self.settled(entry.path)
                if let moved = try await self.move(entry, to: name) { self.tellMoved(moved, entry, to: name, from: old) }
            }
            self.relist(name)
            if case .newNote = action { await self.beginWriting() }
        }
    }
    /// Says what became of the links as well. One step takes all of it back.
    private func tellMoved(_ moved: MovedEntry, _ entry: VaultEntry, to name: String, from old: String) {
        let place = VaultEntry(path: name, kind: entry.kind)
        var review: (@MainActor () -> Void)?
        if !moved.proposals.isEmpty { review = { [weak self] in self?.present(.changes) } }
        offerUndo(moved.words(from: entry, to: place), review: review) {
            try await self.takeBack(moved, of: place, to: old)
            self.relist(old)
        }
    }
    /// The list shows an entry that got its place.
    private func relist(_ path: String) {
        reveal(path)
        refreshLibrary(index: false)
        if linked { sync() }
    }
    /// What became of the links in other notes, or nil for a note that had no file yet.
    private func move(_ entry: VaultEntry, to name: String) async throws -> MovedEntry? {
        let moved: MovedEntry
        if entry.kind == .folder {
            moved = try await core.get(MovedEntry.self, "moveFolder", ["path": entry.path, "to": name, "links": "update"])
            relocate(entry.path, to: name)
        } else if entry.kind == .attachment {
            let version = try await self.version(ofFile: entry.path)
            moved = try await core.get(MovedEntry.self, "rename",
                ["path": entry.path, "version": version, "to": name, "links": "update"])
            lookForPictures()
        } else {
            let old = try await read(entry.path)
            guard !old.version.isEmpty else {
                let created = try await core.get(Note.self, "save", ["path": name, "text": old.text, "version": ""])
                show(created, at: position)
                return nil
            }
            moved = try await core.get(MovedEntry.self, "rename",
                ["path": old.path, "version": old.version, "to": name, "links": "update"])
            relocate(old.path, to: name)
        }
        await takeLinks(moved)
        return moved
    }
    /// The entry gets its former path again, and the links in other notes lead there as before.
    private func takeBack(_ moved: MovedEntry, of entry: VaultEntry, to old: String) async throws {
        var fields: [String: Any] = ["path": entry.path, "to": old, "links": moved.changes]
        switch entry.kind {
        case .folder: fields["folder"] = true
        // Somebody can have written in it since.
        case .attachment: fields["version"] = try await version(ofFile: entry.path)
        default: fields["version"] = try await read(entry.path).version
        }
        let back = try await core.get(MovedEntry.self, "undoMove", fields)
        if entry.kind == .attachment { lookForPictures() } else { relocate(entry.path, to: old) }
        await takeLinks(back)
        // The answer does not name the notes whose links simply went back.
        await lookAgain(resolving: true)
    }
    /// The version of an attachment, which its deletion and its new name ask for.
    private func version(ofFile path: String) async throws -> String {
        let file = try await core.get(AttachmentFile.self, "attachmentFile", ["path": "./" + path, "version": true])
        guard file.path == path, let version = file.version else { throw Failure(tr("File not found.")) }
        return version
    }
    /// A file came, went or has another name, so the page asks for its pictures once more.
    private func lookForPictures() {
        pictures.forget()
        if structure.hasPictures { paint += 1 }
    }
    func requestDeletion(_ target: VaultEntry? = nil) {
        let entry = target ?? VaultEntry(path: note.path, kind: .note)
        guard ready, deletion == nil, entry.kind != .source, entry.kind != .hidden else { return }
        let vault = syncID, session = panelSession, generation = document
        transition {
            let entry = entry.kind == .note ? VaultEntry(path: self.settled(entry.path), kind: .note) : entry
            let version: String
            var contents: FolderContents?
            switch entry.kind {
            case .source, .hidden: version = ""
            case .folder:
                version = ""
                contents = try await self.core.get(FolderContents.self, "folderContents", ["path": entry.path])
            case .attachment: version = try await self.version(ofFile: entry.path)
            case .note: version = try await self.read(entry.path).version
            }
            var links = 0
            if !version.isEmpty {
                // Without the count, the question is asked all the same.
                links = (try? await self.core.get([String].self, "backlinks", ["path": entry.path]))?.count ?? 0
            }
            guard self.syncID == vault, self.panelSession == session, self.document == generation else { return }
            self.deletion = PendingDeletion(entry: entry, version: version, links: links, contents: contents, vault: vault,
                                            session: session, document: generation)
        }
    }
    func remove(_ request: PendingDeletion) {
        guard syncID == request.vault, panelSession == request.session, document == request.document else { return }
        deletion = nil
        let entry = request.entry
        transition {
            guard self.syncID == request.vault, self.panelSession == request.session,
                  self.document == request.document else { return }
            if entry.kind == .folder {
                try await self.removeFolder(entry, empty: request.contents?.isEmpty != false)
            } else if entry.kind == .attachment {
                try await self.core.run("delete", ["path": entry.path, "version": request.version])
                self.lookForPictures()
                self.offerUndo(tr("Deleted {0}.", entry.name)) {
                    // What is too large for a copy is kept under another version.
                    let kept = try await self.core.get(MissingFile.self, "missingNote", ["path": entry.path])
                    try await self.core.run("restoreMissing", ["path": entry.path, "version": kept.version])
                    self.lookForPictures()
                    self.relist(entry.path)
                }
            } else {
                if !request.version.isEmpty {
                    try await self.core.run("delete", ["path": entry.path, "version": request.version])
                } else {
                    guard self.note.path == entry.path, self.note.version.isEmpty else { return }
                }
                if entry.path == self.note.path {
                    let next = await self.nextTab(beside: entry.path)
                    self.closeDeleted(opening: next, looks: await self.looks(ofAny: next))
                } else {
                    self.forget(entry.path)
                    self.stack.removeAll { $0.position.path == entry.path }
                    self.ahead.removeAll { $0.position.path == entry.path }
                }
                if !request.version.isEmpty {
                    self.offerUndo(tr("Deleted {0}.", entry.title), leaving: true) {
                        let back = try await self.core.get(Note.self, "restoreMissing",
                            ["path": entry.path, "version": request.version])
                        self.openInTab(back, looks: await self.looks(of: back))
                        self.relist(entry.path)
                    }
                }
            }
            self.refreshLibrary(index: false)
            if self.linked { self.sync() }
        }
    }
    /// Deletes a folder with all that is in it. The tabs of its notes close, and come back with it.
    private func removeFolder(_ entry: VaultEntry, empty: Bool) async throws {
        // What the list does not show, as the files of the Finder, can still be in there.
        if empty, (try? await core.run("deleteFolder", ["path": entry.path])) != nil {
            collapsed.remove(entry.path)
            offerUndo(tr("Deleted “{0}”.", entry.name)) {
                try await self.core.run("createFolder", ["path": entry.path])
                self.relist(entry.path)
            }
            return
        }
        let gone = try await core.get(DeletedFolder.self, "deleteFolder", ["path": entry.path, "contents": true])
        func within(_ path: String) -> Bool { path.hasPrefix(entry.path + "/") }
        let open = within(note.path) ? note.path : nil
        let left = tabs.enumerated().filter { within($0.element) }.map { index, path -> Position in
            var place = tabPositions[path] ?? Position(path: path, index: 0, scroll: 0)
            place.tab = index
            place.pinned = pinned.contains(path)
            return place
        }
        for place in left where place.path != open { forget(place.path) }
        stack.removeAll { within($0.position.path) }
        ahead.removeAll { within($0.position.path) }
        if let open {
            let next = await nextTab(beside: open)
            closeDeleted(opening: next, looks: await looks(ofAny: next))
        }
        collapsed = collapsed.filter { $0 != entry.path && !within($0) }
        lookForPictures()
        offerUndo(tr("Deleted “{0}”.", entry.name), leaving: open != nil) {
            try await self.bringBack(gone.id, tabs: left, open: open)
        }
    }
    /// Brings a deleted folder back, with the tabs that its notes had. What has a newer file in its place stays as it is.
    private func bringBack(_ folder: String, tabs left: [Position] = [], open: String? = nil) async throws {
        let back = try await core.get(RestoredFolder.self, "restoreFolder", ["id": folder])
        for place in left where !tabs.contains(place.path) {
            tabs.insert(place.path, at: min(place.tab ?? tabs.count, tabs.count))
            if place.pinned == true { pinned.insert(place.path) }
            tabPositions[place.path] = place
        }
        saveTabs()
        lookForPictures()
        if let open, let latest = try? await core.get(Note.self, "read", ["path": open]) {
            openInTab(latest, looks: await looks(of: latest))
        }
        relist(back.path)
        if let words = back.warning { inform(words) }
    }
    func restoreFolder(_ folder: DeletedFolder) {
        transition {
            // The word that it was deleted is no longer true.
            self.news = nil
            try await self.bringBack(folder.id)
            self.panel = nil
        }
    }
    /// Opens the note of the tab beside a note that is gone, or a blank one.
    private func closeDeleted(opening next: Note?, keepPanel: Bool = false, byHand: Bool = true, looks: Markdown? = nil) {
        let path = note.path
        forget(path)
        defaults.removeObject(forKey: "position." + core.root.path)
        stack.removeAll { $0.position.path == path }
        ahead.removeAll { $0.position.path == path }
        show(next ?? untitled(), at: next.flatMap { tabPositions[$0.path] }, keepPanel: keepPanel, byHand: byHand, looks: looks)
    }
    /// Something in the vault has another path. The open note, its tab and the ways back follow it.
    func relocate(_ old: String, to next: String) {
        func move(_ path: String) -> String {
            if path == old { return next }
            return path.hasPrefix(old + "/") ? next + String(path.dropFirst(old.count)) : path
        }
        stack = stack.map { $0.moved(using: move) }
        ahead = ahead.map { $0.moved(using: move) }
        pinned = Set(pinned.map(move))
        for index in closed.indices { closed[index].path = move(closed[index].path) }
        for index in journals.indices { journals[index].path = move(journals[index].path) }
        collapsed = Set(collapsed.map(move))
        tabs = tabs.map(move)
        var positions: [String: Position] = [:]
        for var place in tabPositions.values {
            place.path = move(place.path)
            positions[place.path] = place
        }
        tabPositions = positions
        saveTabs()
        historyOf = move(historyOf)
        named.to = move(named.to)
        let place = move(note.path)
        guard place != note.path else { return }
        // The same text goes on, with its caret and the way back of its changes.
        note = Note(path: place, text: note.text, version: note.version)
        remember()
        reveal(place)
        refresh()
    }
    #if os(iOS)
    /// A blank note that is ready to type in, whatever the last note was shown in.
    func startNote() {
        transition(leaving: true) {
            self.show(self.newNote())
            await self.beginWriting()
        }
    }
    /// Makes one note of everything that a share handed over. A share stays in the inbox until its
    /// note is saved, and one that cannot be saved does not keep the others waiting.
    func addShared() {
        transition(leaving: true) {
            var problem: Error?, refused: [String] = []
            for item in SharedInbox.waiting() where Self.takenShares.insert(item.folder).inserted {
                do {
                    let made = try await self.noteOf(item)
                    SharedInbox.remove(item)
                    refused += made.refused
                    if let note = made.note { self.openInTab(note) }
                } catch { problem = error }
            }
            self.refreshLibrary(index: false)
            if self.linked { self.sync() }
            self.tellRefused(refused, untilSeen: true)
            if let problem { throw problem }
        }
    }
    /// The saved note of a share, and what was said about each picture that cannot be attached. Such a picture does
    /// not keep the words back, and alone it makes no note.
    func noteOf(_ item: SharedInbox.Item) async throws -> (note: Note?, refused: [String]) {
        var parts = item.text.isEmpty ? [] : [item.text]
        var refused = item.refused.map { tr("“{0}” could not be attached. {1}", $0.name, $0.reason) }
        var trouble: Error?
        for file in item.files {
            do {
                let picture = try await Task.detached(priority: .userInitiated) { try AttachmentSource.shared(file) }.value
                do {
                    let result = try await core.get(Attachment.self, "attach",
                        ["path": attachmentPath(picture.name), "base64": picture.base64, "number": true])
                    parts.append("![[" + result.path + "]]")
                } catch {
                    trouble = error
                    throw error
                }
            } catch {
                refused.append(tr("“{0}” could not be attached. {1}", file.lastPathComponent, error.localizedDescription))
            }
        }
        guard !parts.isEmpty else {
            // The vault may take a good picture the next time.
            if let trouble { throw trouble }
            return (nil, refused)
        }
        let text = parts.joined(separator: "\n\n") + "\n"
        return (try await core.get(Note.self, "saveNew", ["path": untitled().path, "text": text, "finished": true]), refused)
    }
    var hasShared: Bool { SharedInbox.waiting().contains { !Self.takenShares.contains($0.folder) } }
    // Shared by the windows of an iPad, so that one share never becomes two notes.
    private static var takenShares = Set<URL>()
    #endif
    var canRunCommand: Bool { ready && !busy && !composing && selection.length > 0 }
    func command(plugin: String? = nil, action: String = "markdownList") {
        guard panel == .commands || panel == .plugins, canRunCommand else { return }
        let session = panelSession, current = core, generation = revision, region = selection
        transition {
            @MainActor func selected() -> Bool {
                self.panelSession == session && self.core.root == current.root &&
                    self.revision == generation && self.selection == region && !self.composing
            }
            guard selected() else { return }
            let note = self.note, text = note.text
            guard let range = Range(region, in: text) else { throw Failure(tr("Select the text again.")) }
            var fields: [String: Any] = [
                "path": note.path, "version": note.version, "command": action,
                "start": text[..<range.lowerBound].utf8.count, "end": text[..<range.upperBound].utf8.count
            ]
            if let plugin { fields["plugin"] = plugin }
            let result: CommandResult
            do { result = try await current.get(CommandResult.self, "command", fields) }
            catch { if selected() { throw error }; return }
            guard selected(), self.note.version == note.version else { return }
            switch result {
            case .proposal(let proposal):
                self.proposal = proposal
                self.panel = .preview
            case .list(let list):
                self.proposal = nil
                self.commandList = list
                self.panel = .commandList
            }
        }
    }
    var hasUnfinishedEdits: Bool { dirty || composing || saving != nil }
    func reviewBatch(_ items: [Proposal], action: ReviewAction,
                     progress: @escaping @MainActor (String, String, Bool) -> Void) {
        guard !busy, !items.isEmpty, let initial = panel,
              initial == .changes || initial == .preview || initial == .app else { return }
        editor?.capture()
        let protected = hasUnfinishedEdits ? note.path : nil
        let current = core
        busy = true
        perform {
            var refresh = false
            defer {
                self.busy = false
                if refresh {
                    self.refreshLibrary(index: false)
                    if self.linked { self.sync() }
                }
            }
            for item in items {
                guard self.core.root == current.root, self.panel == initial else { return }
                do {
                    var message: String
                    switch action {
                    case .reject:
                        try await current.run("reject", ["id": item.id])
                        message = tr("Rejected")
                    case .copy:
                        let copy = try await current.get(Note.self, "saveNew",
                            ["path": self.untitled().path, "text": item.before, "finished": true])
                        message = tr("Saved as {0}", VaultEntry(path: copy.path, kind: .note).title)
                        refresh = true
                    case .approve, .undo:
                        guard protected != item.path, self.note.path != item.path || !self.hasUnfinishedEdits else {
                            throw Failure(tr("Save your changes before reviewing."))
                        }
                        // Rust checks the on-disk version, drafts and sync conflicts under its file lock.
                        let saved = try await current.get(Note.self, action.rawValue, ["id": item.id])
                        // The menu item that takes back the last approval opens a note, so it keeps to notes.
                        let code = Source.types.contains(Markdown.attachmentType(item.path) ?? "")
                        if action == .approve && !code { self.lastApproval = item.id }
                        else if self.lastApproval == item.id { self.lastApproval = nil }
                        if self.note.path == saved.path && !self.hasUnfinishedEdits { self.renew(saved, keepPanel: true) }
                        message = action == .approve ? tr("Approved") : tr("Undone")
                        refresh = true
                    }
                    progress(item.id, message, true)
                } catch {
                    var words = error.localizedDescription
                    if action == .approve || action == .undo, let loss = await self.loss(of: item) { words = loss }
                    progress(item.id, words, false)
                }
            }
        }
    }
    func undoApproval() {
        guard let id = lastApproval else { return }
        transition {
            let changed = try await self.core.get(Note.self, "undo", ["id": id])
            if changed.path == self.note.path { self.renew(changed, keepPanel: false) }
            else { self.show(changed, looks: await self.looks(of: changed)) }
            self.lastApproval = nil
        }
    }
    func history() {
        let current = core, vault = syncID, session = panelSession, generation = document
        perform {
            // The list then has the text as it is. One that cannot be saved is among the drafts.
            try? await self.flush()
            // A new note got its name just now.
            guard self.syncID == vault, self.document == generation else { return }
            let file = self.note.path
            let drafts = try await current.get([Version].self, "drafts")
            let history = try await current.get([Version].self, "history", ["path": file])
            guard self.syncID == vault, self.panelSession == session, self.document == generation else { return }
            self.records = drafts + history
            self.historyOf = file
            self.olderThan = history.count == 100 ? history.last?.id : nil
            self.panel = .history
        }
    }
    /// The core hands over 100 versions at a time, the latest first.
    func olderHistory() {
        guard let before = olderThan else { return }
        olderThan = nil
        let current = core, vault = syncID, session = panelSession, file = historyOf
        perform {
            let page = try await current.get([Version].self, "history", ["path": file, "before": before])
            guard self.syncID == vault, self.panelSession == session, self.historyOf == file else { return }
            self.records += page
            self.olderThan = page.count == 100 ? page.last?.id : nil
        }
    }
    func restoreMissing(_ preview: MissingFile) {
        guard preview.text != nil else {
            transition {
                try await self.core.run("restoreMissing", ["path": preview.path, "version": preview.version])
                // The word that it was deleted is no longer true.
                self.news = nil
                self.panel = nil
                self.lookForPictures()
                self.relist(preview.path)
            }
            return
        }
        transition(leaving: true) {
            let saved = try await self.core.get(Note.self, "restoreMissing",
                ["path": preview.path, "version": preview.version])
            self.show(saved, looks: await self.looks(of: saved))
            self.refreshLibrary(index: false)
            if self.linked { self.sync() }
        }
    }
    var hasSyncHistory: Bool {
        syncPhase == .active && provider == "official" && note.path.lowercased().hasSuffix(".md")
    }
    private func historyRead<T: Decodable>(_ type: T.Type, _ operation: String,
                                          _ fields: [String: Any]) async throws -> T {
        let current = core, path = note.path, generation = revision
        func checkSelection() throws {
            try Task.checkCancellation()
            guard hasSyncHistory, panel == .syncHistory, current.root == core.root,
                  path == note.path, generation == revision else { throw CancellationError() }
        }
        try checkSelection()
        var input = fields
        input["path"] = path
        let result = try await authenticated(type, operation, current, fields: input)
        try checkSelection()
        return result
    }
    func syncHistory(before: Int64) async throws -> [SyncVersion] {
        try await historyRead([SyncVersion].self, "officialHistory", ["before": before])
    }
    func syncRevision(seq: Int64) async throws -> String? {
        struct Revision: Decodable { let text: String? }
        let value = try await historyRead(Revision.self, "officialRevision", ["seq": seq])
        return value.text
    }
    func recover(_ text: String, draft: String? = nil) {
        guard !busy else { return }
        takeWord()
        guard !composing, !needsSnapshot else { problem = tr("Finish text input first."); return }
        busy = true
        idle?.cancel()
        perform {
            defer { self.busy = false }
            if let saving = self.saving { try? await saving.value }
            let old = self.note, unsaved = self.dirty, body = self.source
            if unsaved {
                try await self.core.run("draft", ["path": old.path, "text": body, "version": old.version])
            }
            let copy = try await self.core.get(Note.self, "saveNew",
                ["path": self.untitled().path, "finished": true, "text": text])
            // The text is a note now. A draft of it would hold back the sync of the note it was made for.
            if let draft { try await self.core.run("discard", ["id": draft]) }
            if unsaved && body.utf8.elementsEqual(text.utf8) {
                let drafts = try await self.core.get([Version].self, "drafts")
                for same in drafts where same.path == old.path && same.version == old.version &&
                    same.text?.utf8.elementsEqual(text.utf8) == true {
                    try await self.core.run("discard", ["id": same.id])
                }
            }
            self.show(copy, looks: await self.looks(of: copy))
            self.refreshLibrary(index: false)
        }
    }
    func resumeSync() {
        guard ready, !busy, !syncing, syncPhase != .checking else { return }
        #if os(iOS)
        if BackgroundSync.shared.isEnabled(core) {
            refreshLibrary(index: false)
            perform { await self.lookAgain() }
        }
        #endif
        if syncPhase == .unlinked { sync() }
        else { restoreSync() }
    }
    private func restoreSync() {
        guard !core.external, !core.isScratch else { return }
        let current = core, id = syncID, name = core.root.path
        // What works goes on while it is looked at again, and the Sync panel stays as it is.
        if syncPhase != .active {
            syncPhase = .checking
            connection = "Checking…"
        }
        Task {
            do {
                let known = try await Task.detached { try Secret.get(name) != nil }.value
                guard syncID == id else { return }
                if known || defaults.object(forKey: "provider." + name) != nil {
                    let status = try await current.get(SyncStatus.self, "status")
                    guard syncID == id else { return }
                    if status.linked {
                        if !known {
                            syncPhase = .missingKey
                            connection = "Sign In Again"
                        } else if status.review {
                            requireReview()
                        } else {
                            syncPhase = .active
                            sync(joining: true)
                        }
                        return
                    }
                }
                syncPhase = .unlinked
                connection = "On This Device"
            } catch {
                guard syncID == id else { return }
                syncPhase = .unavailable
                connection = "Needs Attention"
            }
        }
    }
    private func requireReview() {
        syncPhase = .review
        connection = "Needs Attention"
    }
    // Scanning only fills in an invitation. Pairing still requires the Connect button.
    func readInvitation(_ code: String?, session: UUID) async {
        let valid: Bool
        if let code { valid = await core.invitationOrigin(code) != nil }
        else { valid = false }
        guard !Task.isCancelled, scanner, panel == .sync, panelSession == session else { return }
        scanner = false
        guard let code else {
            problem = tr("Camera unavailable. Enter the invitation link instead.")
            return
        }
        guard valid else { problem = tr("Invalid invitation link."); return }
        pairingPin = ""
        invite = code
        dropProblem()
    }
    func pair() {
        let code = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        let pin = pairingPin
        // The invitation stays for another try. A few wrong PINs end it, so this one is typed anew.
        pairingPin = ""
        configureSync { current in
            let account = try await current.get(Connected.self, "pair",
                                                ["invite": code, "pin": pin, "device": "Apple", "review": true])
            self.invite = ""
            return account
        }
    }
    func configureSync(provider: String = "", destination: String? = nil,
                       setup: @escaping @MainActor (Core) async throws -> Connected) {
        guard ready, !core.external, !core.isScratch, syncPhase == .unlinked, panel == .sync else { return }
        let id = syncID, current = core, name = core.root.path
        transition {
            guard self.syncID == id, self.panel == .sync else { return }
            let account = try await setup(current)
            guard self.syncID == id else { return }
            #if os(iOS)
            BackgroundSync.shared.setEnabled(false, for: current)
            #endif
            self.provider = provider
            self.destination = destination ?? account.serverDestination
            self.defaults.set(provider, forKey: "provider." + name)
            self.defaults.set(self.destination, forKey: "destination." + name)
            self.syncID = UUID()
            self.syncPhase = .checking
            do {
                try await Task.detached { try Secret.put(name, account.credentials) }.value
                self.requireReview()
            } catch {
                self.syncPhase = .missingKey
                self.connection = "Sign In Again"
                throw error
            }
        }
    }
    func syncDetails(id: UUID) async throws -> SyncStatus {
        guard syncID == id, panel == .sync, linked else { throw CancellationError() }
        let status = try await core.get(SyncStatus.self, "syncDetails")
        try Task.checkCancellation()
        guard syncID == id, panel == .sync, linked else { throw CancellationError() }
        guard status.linked, status.items != nil else { throw Failure(tr("Check the connection.")) }
        if status.review && syncPhase == .active { requireReview() }
        return status
    }
    func deleteMissing(_ count: Int, id: UUID) {
        transition {
            guard self.syncID == id, self.panel == .sync, self.linked else { return }
            try await self.core.run("deleteMissing", ["count": count])
            self.sync()
        }
    }
    func syncPreview(id: UUID) async throws -> SyncPreview {
        guard syncID == id, panel == .sync, syncPhase == .review else { throw CancellationError() }
        let preview = try await authenticated(SyncPreview.self, "syncPreview", core)
        try Task.checkCancellation()
        guard syncID == id, panel == .sync, syncPhase == .review else { throw CancellationError() }
        return preview
    }
    func syncHistoryCleanup(id: UUID, confirmed: HistoryCleanup?) async throws -> HistoryCleanup {
        // The core lets a sync that runs end first.
        guard panel == .sync, syncID == id, provider == "official", syncPhase == .active,
              !busy else { throw CancellationError() }
        if let confirmed, confirmed.count <= 0 || confirmed.through <= 0 { throw CancellationError() }
        let session = panelSession, current = core
        busy = true
        defer { busy = false }
        let operation = confirmed == nil ? "officialHistoryPreview" : "officialHistoryCleanup"
        let result = try await authenticated(HistoryCleanup.self, operation, current,
                                             fields: confirmed?.fields ?? [:], retry: confirmed == nil)
        guard panelSession == session, syncID == id else { throw CancellationError() }
        if confirmed != nil { await cloud.refreshStorage(core: current) }
        return result
    }
    func approveSync(_ preview: SyncPreview, id: UUID) {
        transition {
            guard self.syncID == id, self.syncPhase == .review, self.panel == .sync else { return }
            do {
                try await self.core.run("approveSync", ["token": preview.token])
            } catch {
                // A changed inventory needs a fresh token and a new user decision.
                self.syncID = UUID()
                throw error
            }
            guard self.syncID == id else { return }
            self.syncID = UUID()
            self.syncPhase = .active
            self.sync()
        }
    }
    func refreshCredential() {
        let id = syncID
        transition {
            guard self.syncID == id, self.linked, self.panel == .sync else { return }
            // That one can renew them too.
            try await self.awaitSync(stopping: false, else: tr("Try again after sync finishes."))
            let name = self.core.root.path
            let secret = try await Task.detached { try Secret.get(name) }.value
            guard let secret else { throw Failure(tr("Reconnect to continue.")) }
            let next = try await self.core.get(Connected.self, "refresh", ["credentials": secret])
            try await Task.detached { try Secret.put(name, next.credentials) }.value
            self.syncID = UUID()
            self.sync()
        }
    }
    func unlink(pending: Int? = nil) {
        let id = syncID
        transition {
            guard self.syncID == id, self.linked else { return }
            let late = tr("Wait for sync to finish before disconnecting.")
            try await self.awaitSync(stopping: true, else: late)
            if let pending {
                let status = try await self.syncDetails(id: id)
                // A sync can have sent some of them while the question was open.
                guard status.pending <= pending else {
                    self.syncID = UUID()
                    throw Failure(tr("Pending changes have been updated. Review them again."))
                }
            }
            try await self.awaitSync(stopping: true, else: late)
            let phase = self.syncPhase
            self.syncPhase = .checking
            do { try await self.core.run("disconnect") }
            catch { self.syncPhase = phase; throw error }
            #if os(iOS)
            BackgroundSync.shared.setEnabled(false, for: self.core)
            #endif
            let name = self.core.root.path
            let official = self.provider == "official"
            self.defaults.removeObject(forKey: "provider." + name)
            self.defaults.removeObject(forKey: "destination." + name)
            for desk in self.sharing { desk.disconnected() }
            try await Task.detached {
                try Secret.put(name, nil)
                if official { try Secret.put("official-vault-" + name, nil) }
            }.value
        }
    }
    private func disconnected() {
        syncID = UUID()
        syncPhase = .unlinked
        provider = ""
        destination = ""
        connection = "On This Device"
        syncWorked()
    }
    /// Lets the sync of the vault end before something that cannot be done beside it. It takes a moment at most, unless
    /// a service is slow to answer.
    private func awaitSync(stopping: Bool, else late: String) async throws {
        let end = ContinuousClock.now + .seconds(10)
        while let run = SyncRun.of(core) {
            if stopping { run.stop() }
            guard ContinuousClock.now < end else { throw Failure(late) }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
    func watch() async {
        guard canWatch else { return }
        let current = core, id = syncID
        var backoff = 2
        while !Task.isCancelled && canWatch && syncID == id {
            do {
                try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                    DispatchQueue.global(qos: .utility).async {
                        do {
                            guard let token = try Secret.get(current.root.path) else { throw Unauthorized() }
                            _ = try current.process("watch", ["credentials": token])
                            continuation.resume()
                        } catch { continuation.resume(throwing: error) }
                    }
                }
                try Task.checkCancellation()
                guard canWatch && syncID == id else { return }
                // A sync that runs brings it too, or came too early for it. Then the next question is answered at once.
                if !syncing { sync() }
                repeat { try await Task.sleep(for: .milliseconds(300)) } while syncing
                if syncFailure == nil { backoff = 2 }
                else {
                    try await Task.sleep(for: .seconds(backoff))
                    backoff = min(60, backoff * 2)
                }
            } catch is Unauthorized {
                guard !Task.isCancelled, canWatch, syncID == id else { return }
                connection = "Sign In Again"
                return
            }
            catch {
                try? await Task.sleep(for: .seconds(backoff))
                backoff = min(60, backoff * 2)
            }
        }
    }
    private func authenticated<T: Decodable>(_ type: T.Type, _ operation: String, _ current: Core,
                                              fields: [String: Any] = [:], retry: Bool = true) async throws -> T {
        let id = syncID
        func check() throws {
            try Task.checkCancellation()
            guard syncID == id, current.root == core.root,
                  syncPhase == (operation == "syncPreview" ? .review : .active) else { throw CancellationError() }
        }
        try check()
        let saved = try await Task.detached { try Secret.get(current.root.path) }.value
        try check()
        guard let saved else { throw Failure(tr("Reconnect to continue.")) }
        var input = fields
        input["credentials"] = saved
        do {
            let result = try await current.get(type, operation, input)
            try check()
            return result
        }
        catch is Unauthorized {
            try check()
            guard retry && !provider.isEmpty else { throw Unauthorized() }
            if provider == "official" { try await cloud.renew(core: current) }
            else {
                let updated = try await current.get(Connected.self, "refresh", ["credentials": saved])
                try check()
                try await Task.detached { try Secret.put(current.root.path, updated.credentials) }.value
            }
            try check()
            return try await authenticated(type, operation, current, fields: fields, retry: false)
        }
    }
    /// The sync itself. It belongs to the vault and not to this window, which can go to another one meanwhile.
    private func send(_ run: SyncRun) async throws -> SyncResult {
        let current = run.core
        var renewed = false
        while true {
            let saved = try await Task.detached { try Secret.get(current.root.path) }.value
            guard !run.stopped else { throw CancellationError() }
            guard let saved else { throw Failure(tr("Reconnect to continue.")) }
            do { return try await current.get(SyncResult.self, "sync", ["credentials": saved, "syncId": run.id]) }
            catch is Unauthorized {
                guard !run.stopped else { throw CancellationError() }
                guard !renewed && !run.provider.isEmpty else { throw Unauthorized() }
                renewed = true
                if run.provider == "official" { try await cloud.renew(core: current) }
                else {
                    // The service may take the old ones no more from here on, so the new ones are kept in any case.
                    let updated = try await current.get(Connected.self, "refresh", ["credentials": saved])
                    try await Task.detached { try Secret.put(current.root.path, updated.credentials) }.value
                }
            }
        }
    }
    /// Takes what came to the open note. One that cannot be read is told of once, and to who asked.
    private func lookAgain(asked: Bool = false, resolving: Bool = false) async {
        let path = note.path
        do { try await reloadCurrent(resolving: resolving) }
        catch is CancellationError { }
        catch { if asked || !toldUnread.contains(path) { tellUnread(path, error.localizedDescription) } }
    }
    private func reloadCurrent(resolving: Bool = false) async throws {
        let rev = revision, current = core, path = note.path, version = note.version
        guard !composing, !version.isEmpty else { return }
        // Text that waits to be saved meets the other version then. A folder without a connection says so at once.
        if dirty, !core.selectedFolder || linked {
            let gone = await Task.detached { current.lacks(path) }.value
            if gone, current.root == core.root, note.path == path, note.version == version { missNote(after: .seconds(2)) }
            return
        }
        let latest: Note?
        do {
            latest = try await current.get(Note?.self, "readCurrent", ["path": path])
            toldUnread.remove(path)
        }
        catch {
            // The core may never have kept a version of it. The folder still tells that it is gone.
            let missing = await Task.detached { current.lacks(path) }.value
            guard missing else { throw error }
            latest = nil
        }
        guard current.root == core.root, note.path == path, note.version == version, latest?.version != version else { return }
        guard let found = latest else {
            missNote(after: resolving ? .zero : .seconds(2))
            return
        }
        if dirty {
            status = "Modified elsewhere"
            return
        }
        guard rev == revision, !busy || resolving, !composing else { return }
        renew(found, keepPanel: true)
    }
    /// The file of the open note is gone. That can be for a moment only, as while another program writes it anew, so
    /// the page stays as it is until a second look.
    private func missNote(after pause: Duration) {
        let lost = note, current = core, look = UUID()
        guard missed?.path != lost.path || missed?.version != lost.version else { return }
        missed = (lost.path, lost.version, look)
        Task {
            defer { if missed?.look == look { missed = nil } }
            @MainActor func isOpen() -> Bool {
                current.root == core.root && note.path == lost.path && note.version == lost.version
            }
            try? await Task.sleep(for: pause)
            do {
                while isOpen() {
                    while isOpen(), busy || composing || saving != nil { try await Task.sleep(for: .milliseconds(200)) }
                    guard isOpen() else { return }
                    // What was typed since belongs to the text that the file had.
                    var found = try await current.get(String?.self, "moved",
                                                      ["path": lost.path, "version": lost.version, "text": lost.text])
                    // Another program can have written in the note before it moved it.
                    if found == nil { found = try await current.get(String?.self, "moved", ["path": lost.path, "version": ""]) }
                    guard isOpen() else { return }
                    if busy || composing || saving != nil { continue }
                    missed = nil
                    if found == lost.path {
                        missTrouble = nil
                        if dirty { checkpoint(finished: false) } else { try await reloadCurrent() }
                    }
                    // A note that has a tab was there before, so the lost one did not become it.
                    else if let found, !tabs.contains(found) {
                        follow(to: found)
                        if !dirty { try await reloadCurrent() }
                    }
                    else if await !closeMissed(lost) {
                        // Something else went on in this window just then.
                        if missed == nil { missed = (lost.path, lost.version, look) }
                        try await Task.sleep(for: .milliseconds(200))
                        continue
                    }
                    return
                }
            } catch is CancellationError { } catch {
                if isOpen() { problem = error.localizedDescription }
            }
        }
    }
    /// Another program gave the open note another name or place. The same text goes on there.
    private func follow(to path: String, saving: Bool = true) {
        let old = note.path
        missTrouble = nil
        relocate(old, to: path)
        bringOthers()
        tellMove(from: old, to: path)
        refreshLibrary(index: false)
        if dirty && saving { checkpoint(finished: false) }
    }
    /// Nobody knows where the open note is, so the one beside it takes its place. The keyboard does not go along.
    /// False where the window did something else meanwhile.
    private func closeMissed(_ lost: Note) async -> Bool {
        guard !dirty else {
            if !saveFailed { status = "Modified elsewhere" }
            if let trouble = missTrouble {
                missTrouble = nil
                missTold = lost.path + "\n" + lost.version
                problem = trouble
            }
            return true
        }
        let rev = revision, vault = core.root, next = await nextTab(beside: lost.path), looks = await self.looks(ofAny: next)
        guard vault == core.root, note.path == lost.path, rev == revision, !dirty, !composing, !busy else { return false }
        if mode != .read { sourceEditor?.letGo() }
        // The keyboard can leave a last word behind.
        guard rev == revision else { return false }
        let place = position, tab = tabs.firstIndex(of: lost.path), fixed = pinned.contains(lost.path)
        // Its tab can be opened again when another program brings the file back.
        tabPositions[lost.path] = place
        close(lost.path)
        closeDeleted(opening: next, keepPanel: true, byHand: false, looks: looks)
        leavesKeyboard = true
        offerUndo(tr("“{0}” was deleted.", VaultEntry(path: lost.path, kind: .note).title), leaving: true, untilSeen: true) {
            try await self.bringBack(lost, at: place, tab: tab, pinned: fixed)
        }
        return true
    }
    /// The note of another tab comes in place of one that is gone. The keyboard does not go along.
    func showNeighbour(_ next: Note, looks: Markdown?) {
        if mode != .read { sourceEditor?.letGo() }
        show(next, at: tabPositions[next.path], keepPanel: true, byHand: false, looks: looks)
        leavesKeyboard = true
    }
    /// Writes a note again that another program took away, and opens it where it was.
    func bringBack(_ lost: Note, at place: Position, tab: Int?, pinned fixed: Bool) async throws {
        let kept = try? await core.get(Note.self, "missingNote", ["path": lost.path])
        let back: Note
        if kept?.version == lost.version {
            back = try await core.get(Note.self, "restoreMissing", ["path": lost.path, "version": lost.version])
        } else {
            // The core has no copy of a text that only other programs wrote.
            back = try await core.get(Note.self, "save", ["path": lost.path, "version": "", "text": lost.text])
        }
        if let tab, !tabs.contains(back.path) {
            tabs.insert(back.path, at: min(tab, tabs.count))
            if fixed { pinned.insert(back.path) }
            saveTabs()
        }
        tabPositions[back.path] = place
        openInTab(back, looks: await self.looks(of: back))
        relist(back.path)
    }
    /// Another program did something in the folder: these files, or more than the system could name.
    func folderChanged(_ files: [String]?) {
        guard ready else { return }
        if let files { heard.formUnion(files) }
        if files == nil || heard.count > 500 {
            heard = []
            heardMore = true
        }
        guard hearing == nil else { return }
        hearing = Task {
            defer { hearing = nil }
            while !heard.isEmpty || heardMore {
                // One program often does several things at a time, and what this one saves is in the list by then.
                try? await Task.sleep(for: .milliseconds(400))
                while busy || composing || saving != nil { try? await Task.sleep(for: .milliseconds(200)) }
                let files = heard, more = heardMore
                heard = []
                heardMore = false
                if more || files.contains(note.path) { await lookAgain() }
                let old = await listIsOld(files)
                guard more || old else { continue }
                refreshLibrary()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
    /// Whether one of these files came or went since the list was read. Only they are looked at, not the vault.
    private func listIsOld(_ files: Set<String>) async -> Bool {
        guard !files.isEmpty else { return false }
        let current = core, tree = self.tree, open = note.path
        return await Task.detached(priority: .utility) { () -> Bool in
            let access = current.root.startAccessingSecurityScopedResource()
            defer { if access { current.root.stopAccessingSecurityScopedResource() } }
            let known = Set((try? current.decoded([String].self, "attachmentTypes", [:])) ?? [])
            return files.contains { (path: String) -> Bool in
                var folder: ObjCBool = false
                let there = FileManager.default.fileExists(atPath: current.root.appendingPathComponent(path).path, isDirectory: &folder)
                guard there != tree.contains(path), path != open else { return false }
                // The list has no line for a file that the app cannot open.
                let kind = (path as NSString).pathExtension.lowercased()
                return !there || folder.boolValue || kind == "md" || known.contains(kind) || Source.types.contains(kind)
            }
        }.value
    }
    /// A sync worked, or there is none any more. What was said about the ones before is over.
    func syncWorked() {
        syncFailure = nil
        let told = syncTrouble.told
        syncTrouble = SyncTrouble()
        if told.contains(problem) { problem = "" }
    }
    /// Keeps why a sync did not work for the state above the text and the panel. True where a notice tells it too.
    func syncFailed(_ error: Error, asked: Bool = false) -> Bool {
        connection = error is TemporaryFailure ? "Waiting to Send" : "Needs Attention"
        syncFailure = error.localizedDescription
        return syncTrouble.tells(error, asked: asked)
    }
    /// The windows that show this vault, and this one among them.
    private var sharing: [Desk] {
        let vault = SyncRun.key(core)
        return [self] + Self.windows.allObjects.filter {
            $0 !== self && $0.ready && !$0.core.external && SyncRun.key($0.core) == vault
        }
    }
    /// Syncs the vault, once for all of its windows. One that only joins is content with a sync that runs already.
    func sync(asked: Bool = false, joining: Bool = false) {
        #if os(iOS)
        // A wake for app refresh must use only the explicitly enabled vaults.
        guard UIApplication.shared.applicationState != .background else { return }
        #endif
        if core.selectedFolder && syncPhase == .unlinked && ready {
            perform { await self.lookAgain(asked: asked) }
            return
        }
        guard syncPhase == .active else { return }
        if asked { syncAsked = true }
        if let running = syncRun ?? SyncRun.of(core) {
            if !joining || running.stopped { running.again = true }
            if syncRun == nil { join(running, answering: false) }
            return
        }
        let run = SyncRun(core, provider: provider)
        for desk in sharing where desk.syncPhase == .active { desk.join(run, answering: true) }
        Task {
            let outcome: Result<SyncResult, Error>
            do { outcome = .success(try await transfer(self, run)) }
            catch { outcome = .failure(error) }
            run.end()
            let desks = Self.windows.allObjects.filter { $0.syncRun === run }
            for desk in desks { desk.take(outcome, of: run, first: desk === self) }
            if run.again { (desks.first { $0 === self } ?? desks.first)?.sync() }
        }
    }
    private func join(_ run: SyncRun, answering: Bool) {
        syncAnswers = answering && syncAsked
        if answering { syncAsked = false }
        syncRun = run
        connection = "Syncing"
    }
    private func take(_ outcome: Result<SyncResult, Error>, of run: SyncRun, first: Bool) {
        syncRun = nil
        syncedAt = .now
        guard syncPhase == .active else { return }
        switch outcome {
        case .success(let result):
            syncWorked()
            if result.review { requireReview(); return }
            if result.conflicts > 0 || result.drafts > 0 { connection = "Needs Attention" }
            else if result.pending > 0 { connection = "Waiting to Send" }
            else { connection = (result.held ?? 0) > 0 ? "Needs Attention" : "Synced" }
            // The other windows hear of new files as of everything that one window does.
            if result.received > 0 && first { refreshLibrary(index: false) }
            let asked = syncAnswers
            perform { await self.lookAgain(asked: asked) }
        case .failure(let error):
            if run.stopped { connection = "Waiting to Send" }
            else if syncFailed(error, asked: syncAnswers) { problem = error.localizedDescription }
        }
    }
    /// Whether a sync that nobody asked for disturbs nothing. What is being written begins one itself once it is saved.
    var canSyncAlone: Bool {
        !syncing && !busy && !composing && !needsSnapshot && saving == nil && (!dirty || saveFailed)
    }
    /// Most services do not tell when another device wrote something, and what could not be sent waits for the next
    /// attempt. So the vault syncs again from time to time while its window is in front.
    func keepSyncing() async {
        let id = syncID, system = SystemWishes.shared
        while !Task.isCancelled, syncPhase == .active, syncID == id {
            let left = syncTrouble.pause - syncedAt.duration(to: .now)
            if left <= .zero, canSyncAlone, !system.spare { sync() }
            try? await Task.sleep(for: SyncTrouble.rest(left, spare: system.spare))
        }
    }
    func conflicts() {
        let id = syncID, current = core
        perform {
            let records = try await current.get([Version].self, "conflicts")
            guard self.syncID == id, self.panel == .sync else { return }
            self.records = records
            self.panel = .conflicts
        }
    }
    func keepAllConflicts() {
        transition {
            let listed = self.records.contains { $0.path == self.note.path }
            let paths = self.records.map { self.mergeKey($0) }
            let result = try await self.core.get(KeptAll.self, "keepAllConflicts")
            for path in paths { self.merges[path] = nil }
            self.panel = nil
            if listed { try await self.reloadCurrent(resolving: true) }
            self.refreshLibrary(index: false)
            self.sync()
            if let note = result.note { throw Failure(note) }
        }
    }
    func settle(_ id: String, choice: String, merged: String) {
        transition {
            let record = self.records.first { $0.id == id }, path = record?.path
            do { try await self.core.run("resolveConflict", ["id": id, "choice": choice, "text": merged]) }
            catch {
                // Another version can have taken its place. What was merged by hand comes back with that one.
                let now = try? await self.core.get([Version].self, "conflicts")
                if let now, self.panel == .conflicts {
                    self.records = now
                    if now.isEmpty { self.panel = nil }
                }
                throw error
            }
            if let record { self.merges[self.mergeKey(record)] = nil }
            self.panel = nil
            if path == self.note.path { try await self.reloadCurrent(resolving: true) }
            self.refreshLibrary(index: false)
            self.sync()
        }
    }
}
