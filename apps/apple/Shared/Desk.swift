import Foundation
import SwiftUI

enum Panel: String, Identifiable {
    case library, vault, commands, commandList, outline, sync, conflicts, preview, changes, history, syncHistory, ads
    case sources, app, missing
    var id: String { rawValue }
    var title: String {
        switch self {
        case .library: return "ノートを開く"
        case .vault: return "Vault 管理"
        case .commands: return "ノートの操作"
        case .commandList: return "コマンドの結果"
        case .outline: return "見出しとリンク"
        case .sync: return "同期"
        case .conflicts: return "同期の競合"
        case .preview: return "提案を確認"
        case .changes: return "提案と承認履歴"
        case .history: return "下書きと履歴"
        case .missing: return "削除・移動前のノート"
        case .syncHistory: return "Sanukite Sync の履歴"
        case .ads: return "広告"
        case .sources: return "HTML アプリとソース"
        case .app: return "HTML アプリ"
        }
    }
}
enum Editing: String, CaseIterable { case live = "ライブ", source = "原文", read = "閲覧" }
struct Position: Codable {
    var path: String
    var index: Int
    var scroll: Double
    var length: Int? = nil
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

    func renamed(_ before: String, to after: String) -> BackEntry {
        var place = position
        if place.path == before { place.path = after }
        return BackEntry(position: place, blank: blank, search: search,
                         anchor: anchor == before ? after : anchor, reopen: reopen)
    }
}

private struct VaultSnapshot {
    let core: Core
    let bookmark: Data?
    let position: Position?
    let note: Note?

    init(_ core: Core, defaults: UserDefaults, automatic: Bool) throws {
        self.core = core
        bookmark = core.selectedFolder ? try core.bookmark() : nil
        let saved = defaults.data(forKey: "position." + core.root.path).flatMap {
            try? JSONDecoder().decode(Position.self, from: $0)
        }
        position = saved
        if let position = saved {
            let read = { try core.decoded(Note.self, "read", ["path": position.path]) }
            // The folder opens without a note that another app or device has deleted.
            if core.lacks(position.path) { note = nil }
            else if automatic && core.selectedFolder { note = try read() }
            else { note = try? read() }
        } else {
            note = nil
        }
    }
}

@MainActor protocol EditorLink: AnyObject {
    func capture()
    func insert(_ value: String, completion: Bool)
    func undo()
}

@MainActor final class Desk: ObservableObject {
    enum SyncPhase { case checking, unavailable, unlinked, missingKey, review, active }
    let cloud = Official()
    @Published var core = Core(root: Core.local.appendingPathComponent("メモ"), external: false)
    @Published var localVaults: [String] = []
    @Published var note = Note(path: "", text: "", version: "")
    @Published var dirty = false
    @Published var busy = false
    @Published var status = "準備中"
    @Published var connection = "端末のみ"
    @Published var problem = ""
    @Published private(set) var syncPhase = SyncPhase.checking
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
                panelSession = UUID()
                if oldValue == .commandList { commandList = nil }
                if oldValue == .app { endSource() }
                // A preview belongs to the surface that opened it.
                closeQuickLook()
            }
        }
    }
    @Published var mode = Editing.live
    @Published var document = 0
    private(set) var textGeneration = 0
    @Published var paint = 0
    @Published var structure = Markdown()
    @Published private(set) var searchPosition = SearchPosition(query: "")
    @Published private(set) var searching = false
    @Published private var nextCursor: String?
    var query: String {
        get { searchPosition.query }
        set { if newValue != searchPosition.query { selectSearch(SearchPosition(query: newValue)) } }
    }
    var hasNextPage: Bool { nextCursor?.isEmpty == false }
    @Published var hits: [Hit] = []
    @Published var incoming: [String] = []
    @Published var choices: [String] = []
    private var choiceHeading: String?
    @Published private(set) var matching: [LinkCandidate] = []
    private var matchingCaret = 0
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
    var pageHost = ""
    var sourceText = ""
    var sourceNext: (@MainActor () -> Void)?
    var sourceSaving = false
    var sourceVault: Core?
    private var quickLookScope: URL?
    @Published var records: [Version] = []
    @Published var proposal: Proposal?
    @Published private(set) var commandList: CommandList?
    @Published var lastApproval: String?
    @Published var stack: [BackEntry] = []
    @Published var resultAnchor: String?
    @Published var indexing = false
    @Published var canReconnect = false
    @Published var invite = ""
    @Published var pairingPin = ""
    @Published var scanner = false
    var selection = NSRange(location: 0, length: 0)
    var scroll = 0.0
    var source = ""
    var composing = false
    weak var editor: EditorLink?
    private var revision = 0
    private var capturedRevision = 0
    var needsSnapshot: Bool { revision != capturedRevision }
    private var parsedRevision = -1
    var annotationsReady: Bool { revision == parsedRevision }
    private var saving: Task<Void, Error>?
    private var saveGeneration = 0
    private var idle: Task<Void, Never>?
    private var analysis: Task<Void, Never>?
    private var searchJob: Task<Void, Never>?
    private var refreshJob: Task<Void, Never>?
    private var listing: Task<Void, Never>?
    private var files: [Hit] = []
    private var inventoryRevision = 0
    private var startup: AsyncThrowingStream<VaultSnapshot, Error>.Continuation?
    @Published private(set) var syncing = false
    private var syncAgain = false
    private let defaults: UserDefaults
    private let restore: @Sendable (Data, Bool) throws -> Core
    init(defaults: UserDefaults = .standard,
         restore: @escaping @Sendable (Data, Bool) throws -> Core = { try Core.restore($0, osSync: $1) }) {
        self.defaults = defaults
        self.restore = restore
    }
    private var position: Position {
        Position(path: note.path, index: selection.location, scroll: scroll, length: selection.length)
    }

    func start() async {
        guard !ready, startup == nil else { return }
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
                let name = defaults.string(forKey: "vault") ?? "メモ"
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
        if announce { problem = "保存先を開けないため端末の一時メモを開きました。Vault 管理から再接続できます。" }
        show(untitled(), keepPanel: panel != nil)
        refreshLibrary()
        loadLocalVaults()
    }
    private func loadLocalVaults() {
        Task {
            localVaults = await Task.detached {
                let known = (try? FileManager.default.contentsOfDirectory(atPath: Core.local.path)) ?? []
                return known.filter { !$0.hasPrefix(".") }.sorted()
            }.value
        }
    }
    func perform(_ body: @escaping @MainActor () async throws -> Void) {
        Task {
            do { try await body() }
            catch is CancellationError { }
            catch { problem = error.localizedDescription }
        }
    }
    func present(_ item: Panel) {
        editor?.capture()
        guard !composing else { problem = "日本語入力を確定してください"; return }
        // A menu command can arrive over the source of an HTML app: unsaved text is settled first.
        leaveSource { self.panel = item }
    }
    // Menu and hardware-keyboard commands. A key equivalent can arrive during
    // composition, so each one checks the live state of the editor first.
    func switchMode(_ next: Editing) {
        editor?.capture()
        guard !composing else { problem = "日本語入力を確定してください"; return }
        mode = next
    }
    func insertSnippet(_ text: String) {
        guard ready, !busy, panel == nil else { return }
        editor?.insert(text, completion: false)
    }
    func syncNow() {
        if syncPhase == .active { sync() }
        else if core.selectedFolder && syncPhase == .unlinked { sync(); refreshLibrary() }
        else if !busy { present(.sync) }
    }
    func transition(_ body: @escaping @MainActor () async throws -> Void) {
        editor?.capture()
        guard !busy else { return }
        guard !composing else { problem = "日本語入力を確定してください"; return }
        // The same for a command that opens another note or Vault under the panel.
        if panel == .app, sourceDirty {
            leaveSource { self.transition(body) }
            return
        }
        busy = true
        // An explicit action takes priority even if a previous load has already
        // enqueued its result and the main actor has yet to consume it.
        if !ready { offline(announce: false) }
        perform {
            defer { self.busy = false }
            try await self.flush()
            guard !self.dirty else { throw Failure("保存を確認してから移動してください") }
            try await body()
        }
    }
    private func open(_ next: Core) async throws {
        try await open(selected: next.selectedFolder) { next }
    }
    private func open(automatic: Bool = false, selected: Bool = true,
                      resolve: @escaping @Sendable () throws -> Core) async throws {
        guard !syncing else { throw Failure("同期の完了を待ってください") }
        // Files can block inside URL resolution, bookmarking or coordination.
        // Only the stream can deliver a snapshot. Finishing it releases the
        // caller without waiting for an uncooperative OS operation to return.
        let (stream, completion) = AsyncThrowingStream<VaultSnapshot, Error>.makeStream()
        if automatic { startup = completion }
        let timer = Task {
            guard selected else { return }
            do { try await Task.sleep(for: automatic ? .milliseconds(1100) : .seconds(8)) }
            catch { return }
            completion.finish(throwing: Failure("保存先が応答しません。接続を確認し、もう一度お試しください。"))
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
        guard !syncing else { throw Failure("同期の完了を待ってください") }
        let next = snapshot.core, bookmark = snapshot.bookmark
        let previous = snapshot.note, saved = snapshot.position
        listing?.cancel()
        listing = nil
        searchJob?.cancel()
        refreshJob?.cancel()
        files = []
        resultAnchor = nil
        closeQuickLook()
        core = next
        defaults.set(bookmark, forKey: "folder")
        if let bookmark {
            defaults.set(bookmark, forKey: "lastFolder")
            defaults.set(next.external, forKey: "lastFolderOS")
            canReconnect = true
        }
        defaults.set(next.external, forKey: "osSync")
        defaults.set(next.root.lastPathComponent, forKey: "vault")
        stack = []
        query = ""
        hits = []
        syncID = UUID()
        provider = defaults.string(forKey: "provider." + next.root.path) ?? ""
        destination = defaults.string(forKey: "destination." + next.root.path) ?? ""
        syncPhase = next.external || next.isScratch ? .unlinked : .checking
        lastApproval = nil
        connection = core.external ? "OS フォルダ" : "端末のみ"
        problem = ""
        show(previous ?? untitled(), at: previous == nil ? nil : saved)
        if previous == nil && !automatic && next.selectedFolder { panel = .library }
        refreshLibrary()
        loadLocalVaults()
        if syncPhase == .checking { restoreSync() }
    }
    func choose(_ url: URL, osSync: Bool) {
        transition { try await self.open(Core(root: url, external: osSync, selected: true)) }
    }
    func reconnect() {
        transition {
            guard let data = self.defaults.data(forKey: "lastFolder") else { return }
            let osSync = self.defaults.object(forKey: "lastFolderOS") as? Bool ?? true
            try await self.open { [restore = self.restore] in try restore(data, osSync) }
        }
    }
    func openScratch() {
        transition { try await self.open(.scratch) }
    }
    func saveLocally() {
        editor?.capture()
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
            let copy = try await target.get(Note.self, "save", ["path": path, "text": text, "version": ""])
            self.defaults.set(try JSONEncoder().encode(Position(path: copy.path, index: 0, scroll: 0)),
                              forKey: "position." + target.root.path)
            try await self.open(target)
            self.problem = "編集内容を端末の一時メモに保存しました。再接続後に原本と比較できます。"
        }
    }
    func local(_ name: String) {
        transition {
            guard !name.isEmpty, !name.hasPrefix("."), !name.contains("/"), !name.contains(":"),
                  !name.contains("\\") else { throw Failure("Vault 名を確認してください") }
            try await self.open(Core(root: Core.local.appendingPathComponent(name), external: false))
        }
    }
    func export(_ url: URL) {
        transition {
            try await self.core.export(to: url)
            self.problem = "フォルダを書き出しました"
        }
    }
    private func untitled() -> Note {
        let date = DateFormatter()
        date.locale = Locale(identifier: "en_US_POSIX")
        date.dateFormat = "yyyy-MM-dd HHmmss-SSS"
        return Note(path: date.string(from: Date()) + ".md", text: "", version: "")
    }
    private func show(_ value: Note, at pos: Position? = nil, keepPanel: Bool = false, heading: String? = nil) {
        revision += 1
        capturedRevision = revision
        textGeneration += 1
        note = value
        source = value.text
        dirty = false
        let count = value.text.utf16.count
        let start = min(max(pos?.index ?? 0, 0), count)
        selection = NSRange(location: start, length: min(max(pos?.length ?? 0, 0), count - start))
        scroll = pos?.scroll ?? 0
        ready = true
        if !keepPanel || panel == .commandList { panel = nil }
        composing = false
        matching = []
        choices = []
        structure = Markdown()
        document += 1
        status = value.version.isEmpty ? "新規メモ" : "端末に保存済み"
        remember()
        analyze(heading: heading)
        refresh()
    }
    private func remember() {
        if !note.version.isEmpty {
            defaults.set(try? JSONEncoder().encode(position), forKey: "position." + core.root.path)
        }
    }
    func go(_ path: String? = nil, fromSearch: Bool = false, heading: String? = nil) {
        let selectedSearch = fromSearch ? searchPosition : nil
        let reopen = panel == .library
        transition {
            let from = BackEntry(position: self.position, blank: self.note.version.isEmpty,
                                 search: selectedSearch, anchor: fromSearch ? path : nil, reopen: reopen)
            let destination: Note
            if let path { destination = try await self.core.get(Note.self, "read", ["path": path]) }
            else { destination = self.untitled() }
            var selected: Position?
            if let term = from.search?.term, !term.isEmpty {
                let range = await Task.detached {
                    (destination.text as NSString).range(of: term, options: .caseInsensitive)
                }.value
                if range.location != NSNotFound {
                    selected = Position(path: destination.path, index: range.location, scroll: 0, length: range.length)
                }
            }
            if !from.blank || fromSearch { self.stack.append(from) }
            self.show(destination, at: selected, heading: heading)
        }
    }
    func back() {
        guard !stack.isEmpty else { present(.library); return }
        transition {
            // Another app or device may have deleted a note since.
            while let entry = self.stack.last, !entry.blank {
                let core = self.core, path = entry.position.path
                let gone = await Task.detached { core.lacks(path) }.value
                if !gone { break }
                self.stack.removeLast()
            }
            guard let last = self.stack.last else { throw Failure("前に開いていたノートは削除されています。") }
            let destination: Note
            if last.blank { destination = Note(path: last.position.path, text: "", version: "") }
            else { destination = try await self.core.get(Note.self, "read", ["path": last.position.path]) }
            self.stack.removeLast()
            self.show(destination, at: last.position)
            if let search = last.search {
                self.selectSearch(search, anchor: last.anchor)
                if last.reopen { self.panel = .library }
            }
        }
    }
    func jump(_ offset: Int, remember: Bool = true) {
        guard annotationsReady, !composing else { return }
        if remember && offset != selection.location && (!note.version.isEmpty || dirty) {
            stack.append(BackEntry(position: position, blank: false, search: nil, anchor: nil, reopen: false))
        }
        selection = NSRange(location: min(offset, source.utf16.count), length: 0)
        scroll = 0
        document += 1
        panel = nil
    }
    func changed() {
        idle?.cancel()
        analysis?.cancel()
        revision += 1
        if !dirty { dirty = true }
        if !matching.isEmpty { matching = [] }
        if status != "編集中" { status = "編集中" }
    }
    func snapshot(_ text: String, marked: Bool) {
        composing = marked
        source = text
        capturedRevision = revision
        guard dirty else { return }
        if !marked { analyze() }
        idle?.cancel()
        let rev = revision
        idle = Task {
            do {
                try await Task.sleep(for: .milliseconds(300))
                guard revision == rev else { return }
                checkpoint()
            } catch { }
        }
    }
    func checkpoint() {
        remember()
        guard dirty else { return }
        if needsSnapshot { editor?.capture() }
        guard !needsSnapshot else { return }
        let current = core
        if composing {
            let fields = ["path": note.path, "text": source, "version": note.version]
            perform { try await current.run("draft", fields) }
        } else {
            perform { try await self.flush() }
        }
    }
    func flush() async throws {
        while let saving { try await saving.value }
        guard dirty && !composing else { return }
        saveGeneration += 1
        let generation = saveGeneration
        let job = Task {
            defer { if generation == saveGeneration { saving = nil } }
            try Task.checkCancellation()
            try await saveRevision()
        }
        saving = job
        try await job.value
    }
    private func saveRevision() async throws {
        // A previous write can finish between a keystroke and the delayed capture.
        // Never label the earlier buffer with the newer TextKit revision.
        if needsSnapshot { editor?.capture() }
        guard !needsSnapshot, !composing else { throw CancellationError() }
        let rev = revision
        let current = core
        let created = note.version.isEmpty
        let fields = ["path": note.path, "text": source, "version": note.version]
        status = "保存中"
        do {
            let result = try await current.get(Note.self, "save", fields)
            try Task.checkCancellation()
            guard current.root == core.root && result.path == note.path else { throw CancellationError() }
            note = result
            if revision == rev {
                dirty = false
                status = "端末に保存済み"
            }
            remember()
            if created {
                inventoryRevision += 1
                if !files.contains(where: { $0.path == result.path }) {
                    files.insert(Hit(path: result.path, snippet: ""), at: 0)
                }
                search()
            }
            refresh()
            if linked { sync() }
        } catch {
            guard !Task.isCancelled, current.root == core.root else { throw CancellationError() }
            status = current.selectedFolder ? "要確認・端末への退避が可能です" : "要確認・下書きを確認"
            throw error
        }
    }
    private func analyze(heading: String? = nil) {
        analysis?.cancel()
        let text = source, current = core, rev = revision, caret = selection.location, path = note.path
        let completing = mode != .read
        analysis = Task {
            do {
                try await Task.sleep(for: .milliseconds(70))
                let parse = Task.detached(priority: .utility) {
                    try Task.checkCancellation()
                    var parsed = try current.decoded(Markdown.self, "parse", ["text": text, "path": path])
                    try Task.checkCancellation()
                    parsed.toUTF16(in: text)
                    try Task.checkCancellation()
                    var options: [LinkCandidate] = []
                    // The core ranks notes, aliases and headings identically on every OS.
                    if completing, let query = Markdown.completionQuery(in: text as NSString, caret: caret) {
                        var request: [String: Any] = ["query": query, "path": path, "limit": 8]
                        // Headings of the edited note come from unsaved text. A very long note uses its saved copy.
                        if text.utf16.count <= 200_000 { request["text"] = text }
                        options = (try? current.decoded([LinkCandidate].self, "linkCandidates", request)) ?? []
                    }
                    return (parsed, options)
                }
                let (parsed, options) = try await withTaskCancellationHandler {
                    try await parse.value
                } onCancel: { parse.cancel() }
                guard !Task.isCancelled, revision == rev, !needsSnapshot, !composing else { return }
                parsedRevision = rev
                structure = parsed
                paint += 1
                if let heading { followHeading(heading, remember: false); return }
                if selection.location == caret {
                    matchingCaret = caret
                    if matching != options { matching = options }
                }
            } catch { }
        }
    }
    func complete(_ candidate: LinkCandidate) {
        editor?.insert("[[" + candidate.insert + "]]", completion: true)
    }
    // Tab accepts the first candidate only at the caret it was computed for.
    func completeFirst(at caret: NSRange) -> Bool {
        guard let first = matching.first, caret.length == 0, caret.location == matchingCaret,
              !composing, !busy, mode != .read, panel == nil else { return false }
        complete(first)
        return true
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
                    let generation = inventoryRevision
                    let names = try await Task.detached(priority: .utility) {
                        try await current.get([String].self, "list").map { Hit(path: $0, snippet: "") }
                    }.value
                    try Task.checkCancellation()
                    if generation == inventoryRevision {
                        files = names
                        search()
                    }
                    if build { try await current.run("index") }
                    try Task.checkCancellation()
                    build = false
                    if generation == inventoryRevision { break }
                }
                refresh()
            } catch is CancellationError { } catch {
                if !Task.isCancelled { problem = error.localizedDescription }
            }
        }
    }
    private func refresh() {
        refreshJob?.cancel()
        incoming = []
        let current = core, path = note.path
        refreshJob = Task {
            do {
                try await Task.sleep(for: .milliseconds(100))
                if !query.isEmpty { search() }
                let entries = try await current.get([String].self, "backlinks", ["path": path])
                try Task.checkCancellation()
                incoming = entries
            } catch is CancellationError { } catch { problem = error.localizedDescription }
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
        searchPosition = position
        nextCursor = nil
        hits = []
        search()
    }
    private func search() {
        searchJob?.cancel()
        let current = core, position = searchPosition, term = searchPosition.term
        searching = !term.isEmpty
        if term.isEmpty { hits = files; return }
        searchJob = Task {
            defer { if !Task.isCancelled { searching = false } }
            do {
                try await Task.sleep(for: .milliseconds(45))
                let id = UUID().uuidString
                let page = try await withTaskCancellationHandler {
                    try Task.checkCancellation()
                    var request: [String: Any] = ["query": term, "searchId": id, "limit": 50]
                    if let cursor = position.pages.last?.cursor { request["cursor"] = cursor }
                    return try await current.get(SearchPage.self, "searchPage", request)
                } onCancel: {
                    Task.detached { _ = try? current.process("cancelSearch", ["searchId": id]) }
                }
                try Task.checkCancellation()
                guard current.root == core.root, position == searchPosition else { return }
                // Rust ranks and deduplicates names, aliases and body matches across pages.
                hits = page.items
                nextCursor = page.next
            } catch { if !Task.isCancelled { problem = error.localizedDescription } }
        }
    }
    private func followHeading(_ title: String, remember: Bool = true) {
        if annotationsReady, let heading = structure.headings.first(where: {
            $0.title.caseInsensitiveCompare(title) == .orderedSame
        }) { jump(heading.start, remember: remember) }
        else { problem = "見出しが見つかりません" }
    }
    func chooseLink(_ path: String) { go(path, heading: choiceHeading) }
    func resolve(_ link: String) {
        let heading = link.firstIndex(of: "#").map { String(link[link.index(after: $0)...]) }
        if link.hasPrefix("#") {
            followHeading(heading ?? "")
            return
        }
        let generation = document, current = core
        perform {
            let found = try await current.get([String].self, "resolve", ["target": link])
            guard self.document == generation else { return }
            if found.isEmpty, Source.types.contains(Markdown.attachmentType(link) ?? "") {
                // HTML pages and their sources are neither notes nor attachments.
                let from = self.note.path
                let all = try await current.get([String].self, "sourceList")
                guard self.document == generation else { return }
                let files = Source.targets(link, note: from, all: all)
                if files.count == 1 { try await self.showSource(files[0], in: current) }
                else if files.isEmpty { throw Failure("該当するファイルはありません") }
                else { self.sources = files; self.panel = .sources }
                return
            }
            if found.isEmpty {
                // A link or an embed that names a PDF, audio, video or image file opens in Quick Look.
                // Any other unresolved target, such as a title with a dot, is a note that does not exist.
                guard let kind = Markdown.attachmentType(link) else { throw Failure("該当するノートはありません") }
                let kinds = try await current.get([String].self, "attachmentTypes")
                guard self.document == generation else { return }
                guard kinds.contains(kind) else { throw Failure("該当するノートはありません") }
                let attachment: AttachmentFile
                do { attachment = try await current.get(AttachmentFile.self, "attachmentFile", ["path": link]) }
                catch { throw Failure("「\(link)」を開けません。" + error.localizedDescription) }
                guard self.document == generation else { return }
                self.showQuickLook(URL(fileURLWithPath: attachment.file), in: current)
                return
            }
            self.choiceHeading = heading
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
    func rename(_ path: String) {
        transition {
            let name = path.lowercased().hasSuffix(".md") ? path : path + ".md"
            let before = self.note.path
            let changed = try await self.core.get(Renamed.self, "rename",
                ["path": before, "version": self.note.version, "to": name, "suggestLinks": true])
            self.stack = self.stack.map { $0.renamed(before, to: changed.path) }
            self.show(Note(path: changed.path, text: changed.text, version: changed.version), at: self.position)
            self.refreshLibrary(index: false)
            // Links in other notes change only after each proposal is approved.
            if !changed.proposals.isEmpty { self.panel = .changes }
            if !changed.skipped.isEmpty {
                self.problem = "更新できない参照元が \(changed.skipped.count) 件あります。リンクを確認してください。"
            }
        }
    }
    func remove() {
        transition {
            try await self.core.run("delete", ["path": self.note.path, "version": self.note.version])
            self.closeDeleted()
            self.refreshLibrary(index: false)
        }
    }
    private func closeDeleted(keepPanel: Bool = false) {
        let path = note.path
        defaults.removeObject(forKey: "position." + core.root.path)
        stack.removeAll { $0.position.path == path }
        show(untitled(), keepPanel: keepPanel)
    }
    func attach(_ file: URL) {
        transition {
            let data = try await Task.detached {
                let access = file.startAccessingSecurityScopedResource()
                defer { if access { file.stopAccessingSecurityScopedResource() } }
                let handle = try FileHandle(forReadingFrom: file)
                defer { try? handle.close() }
                guard let bytes = try handle.read(upToCount: 20 * 1024 * 1024 + 1),
                      bytes.count <= 20 * 1024 * 1024 else { throw Failure("添付の上限は 20 MiB です") }
                return bytes.base64EncodedString()
            }.value
            let result = try await self.core.get(Attachment.self, "attach",
                ["path": "添付/" + file.lastPathComponent, "base64": data])
            // The text takes no insertion while the desk is busy, and nothing is left to wait for.
            self.busy = false
            self.editor?.insert("![[" + result.path + "]]", completion: false)
            self.panel = nil
        }
    }
    var canRunCommand: Bool { ready && !busy && !composing && selection.length > 0 }
    func command(plugin: String? = nil, action: String = "markdownList") {
        guard panel == .commands, canRunCommand else { return }
        let session = panelSession, current = core, generation = revision, region = selection
        transition {
            @MainActor func selected() -> Bool {
                self.panelSession == session && self.core.root == current.root &&
                    self.revision == generation && self.selection == region && !self.composing
            }
            guard selected() else { return }
            let note = self.note, text = note.text
            guard let range = Range(region, in: text) else { throw Failure("本文を選択し直してください") }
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
    func review(_ accept: Bool) {
        guard let proposal else { return }
        transition {
            if accept {
                let changed = try await self.core.get(Note.self, "approve", ["id": proposal.id])
                self.lastApproval = proposal.id
                self.show(changed, at: self.position)
            } else {
                try await self.core.run("reject", ["id": proposal.id])
                self.panel = nil
            }
            self.proposal = nil
        }
    }
    var hasUnfinishedEdits: Bool { dirty || composing || saving != nil }
    func reviewBatch(_ items: [Proposal], action: ReviewAction,
                     progress: @escaping @MainActor (String, String, Bool) -> Void) {
        guard !busy, !items.isEmpty, let initial = panel, initial == .changes || initial == .preview else { return }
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
                        message = "却下済み"
                    case .copy:
                        let name = "復元-" + UUID().uuidString + ".md"
                        try await current.run("save", ["path": name, "version": "", "text": item.before])
                        message = "別名で保存済み　" + name
                        refresh = true
                    case .approve, .undo:
                        guard protected != item.path, self.note.path != item.path || !self.hasUnfinishedEdits else {
                            throw Failure("編集中です。保存後に差分を再確認してください。")
                        }
                        // Rust checks the on-disk version, drafts and sync conflicts under its file lock.
                        let saved = try await current.get(Note.self, action.rawValue, ["id": item.id])
                        // The menu item that takes back the last approval opens a note, so it keeps to notes.
                        let code = Source.types.contains(Markdown.attachmentType(item.path) ?? "")
                        if action == .approve && !code { self.lastApproval = item.id }
                        else if self.lastApproval == item.id { self.lastApproval = nil }
                        if self.note.path == saved.path && !self.hasUnfinishedEdits {
                            self.show(saved, at: self.position, keepPanel: true)
                        }
                        message = action == .approve ? "承認済み" : "取り消し済み"
                        refresh = true
                    }
                    progress(item.id, message, true)
                } catch { progress(item.id, error.localizedDescription, false) }
            }
        }
    }
    func undoApproval() {
        guard let id = lastApproval else { return }
        transition {
            let changed = try await self.core.get(Note.self, "undo", ["id": id])
            self.show(changed)
            self.lastApproval = nil
        }
    }
    func history() {
        perform {
            let drafts = try await self.core.get([Version].self, "drafts")
            let history = try await self.core.get([Version].self, "history", ["path": self.note.path])
            self.records = drafts + history
            self.panel = .history
        }
    }
    func restoreMissing(_ preview: Note) {
        transition {
            let saved = try await self.core.get(Note.self, "restoreMissing",
                ["path": preview.path, "version": preview.version])
            self.show(saved)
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
        busy = true
        idle?.cancel()
        perform {
            defer { self.busy = false }
            if let saving = self.saving { try? await saving.value }
            let old = self.note, unsaved = self.dirty, body = self.source
            if unsaved {
                try await self.core.run("draft", ["path": old.path, "text": body, "version": old.version])
            }
            let copy = try await self.core.get(Note.self, "save",
                ["path": self.untitled().path, "version": "", "text": text])
            // The text is a note now. A draft of it would hold back the sync of the note it was made for.
            if let draft { try await self.core.run("discard", ["id": draft]) }
            if unsaved && body == text {
                let drafts = try await self.core.get([Version].self, "drafts")
                for same in drafts where same.path == old.path && same.version == old.version && same.text == text {
                    try await self.core.run("discard", ["id": same.id])
                }
            }
            self.show(copy)
            self.refreshLibrary(index: false)
        }
    }
    func resumeSync() {
        guard ready, !busy, !syncing, syncPhase != .checking else { return }
        if syncPhase == .unlinked { sync() }
        else { restoreSync() }
    }
    private func restoreSync() {
        let current = core, id = syncID, name = core.root.path
        syncPhase = .checking
        connection = "確認中"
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
                            connection = "認証情報を確認"
                        } else if status.review {
                            requireReview()
                        } else {
                            syncPhase = .active
                            sync()
                        }
                        return
                    }
                }
                syncPhase = .unlinked
                connection = "端末のみ"
            } catch {
                guard syncID == id else { return }
                syncPhase = .unavailable
                connection = "接続を確認"
            }
        }
    }
    private func requireReview() {
        syncPhase = .review
        connection = "同期を確認"
        syncAgain = false
    }
    func pair() {
        let code = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        let pin = pairingPin
        invite = ""
        pairingPin = ""
        configureSync { current in
            try await current.get(Connected.self, "pair", ["invite": code, "pin": pin, "device": "Apple", "review": true])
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
                self.connection = "認証情報を確認"
                throw error
            }
        }
    }
    func syncDetails(id: UUID) async throws -> SyncStatus {
        guard syncID == id, panel == .sync, linked else { throw CancellationError() }
        let status = try await core.get(SyncStatus.self, "syncDetails")
        try Task.checkCancellation()
        guard syncID == id, panel == .sync, linked else { throw CancellationError() }
        guard status.linked, status.items != nil else { throw Failure("接続を再確認してください") }
        if status.review && syncPhase == .active { requireReview() }
        return status
    }
    func syncPreview(id: UUID) async throws -> SyncPreview {
        guard syncID == id, panel == .sync, syncPhase == .review else { throw CancellationError() }
        let preview = try await authenticated(SyncPreview.self, "syncPreview", core)
        try Task.checkCancellation()
        guard syncID == id, panel == .sync, syncPhase == .review else { throw CancellationError() }
        return preview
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
            guard !self.syncing else { throw Failure("同期完了後に再試行してください") }
            let name = self.core.root.path
            let secret = try await Task.detached { try Secret.get(name) }.value
            guard let secret else { throw Failure("再接続してください") }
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
            guard !self.syncing else { throw Failure("同期終了後に解除できます") }
            if let pending {
                let status = try await self.syncDetails(id: id)
                guard status.pending == pending else {
                    self.syncID = UUID()
                    throw Failure("送信待ちの件数が変わりました。再確認してください。")
                }
            }
            guard !self.syncing else { throw Failure("同期終了後に解除できます") }
            let phase = self.syncPhase
            self.syncPhase = .checking
            do { try await self.core.run("disconnect") }
            catch { self.syncPhase = phase; throw error }
            let name = self.core.root.path
            let official = self.provider == "official"
            self.syncID = UUID()
            self.syncPhase = .unlinked
            self.provider = ""
            self.destination = ""
            self.defaults.removeObject(forKey: "provider." + name)
            self.defaults.removeObject(forKey: "destination." + name)
            self.connection = "端末のみ"
            try await Task.detached {
                try Secret.put(name, nil)
                if official { try Secret.put("official-vault-" + name, nil) }
            }.value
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
                sync()
                repeat { try await Task.sleep(for: .milliseconds(300)) } while syncing
                backoff = 2
            } catch is Unauthorized {
                guard !Task.isCancelled, canWatch, syncID == id else { return }
                connection = "要確認・再接続"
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
        guard let saved else { throw Failure("再接続してください") }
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
    private func reloadCurrent(resolving: Bool = false) async throws {
        let rev = revision, current = core, path = note.path
        guard !dirty, !composing, !note.version.isEmpty else { return }
        let latest = try await current.get(Note?.self, "readCurrent", ["path": path])
        guard rev == revision, current.root == core.root, note.path == path,
              (!busy || resolving), !dirty, !composing else { return }
        if let latest {
            if latest.version != note.version { show(latest, at: position, keepPanel: true) }
        } else {
            closeDeleted(keepPanel: true)
            status = "削除されました。「削除・移動前のノートを復元」から確認できます。"
        }
    }
    func sync() {
        if core.selectedFolder && syncPhase == .unlinked && ready {
            let rev = revision
            let current = core, selected = note
            if composing || selected.version.isEmpty { return }
            perform {
                let updated = try await current.get(Note.self, "read", ["path": selected.path])
                guard self.core.root == current.root, self.note.path == selected.path,
                      updated.version != self.note.version, !self.composing else { return }
                if self.dirty {
                    self.status = "要確認・外部に別の版があります"
                } else if self.revision == rev && !self.busy && self.note.version == selected.version {
                    self.show(updated, at: self.position, keepPanel: self.panel != nil)
                }
            }
            return
        }
        guard syncPhase == .active else { return }
        if syncing { syncAgain = true; return }
        let current = core
        syncing = true
        connection = "同期中"
        perform {
            defer {
                self.syncing = false
                if self.syncAgain { self.syncAgain = false; self.sync() }
            }
            do {
                let result = try await self.authenticated(SyncResult.self, "sync", current)
                if result.review { self.requireReview(); return }
                if result.conflicts > 0 { self.connection = "要確認" }
                else if result.drafts > 0 { self.connection = "下書きを確認" }
                else { self.connection = result.pending > 0 ? "送信待ち" : "同期済み" }
                if result.received > 0 { self.refreshLibrary(index: false) }
            } catch is CancellationError {
                return
            } catch {
                self.connection = "送信待ち・再試行"
                throw error
            }
            try await self.reloadCurrent()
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
    func settle(_ id: String, choice: String, merged: String) {
        transition {
            let path = self.records.first { $0.id == id }?.path
            try await self.core.run("resolveConflict", ["id": id, "choice": choice, "text": merged])
            self.panel = nil
            if path == self.note.path { try await self.reloadCurrent(resolving: true) }
            self.refreshLibrary(index: false)
            self.sync()
        }
    }
}
