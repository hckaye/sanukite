import SwiftUI

struct Library: View {
    @ObservedObject var desk: Desk
    /// On the sheet that opens a note, and not beside the text.
    var onSheet = false
    @State private var result: String?
    @State private var selected: String?
    @State private var requested: FileAction?
    /// The open note, until its line is there to go to. After that the list stays where the person leaves it.
    @State private var awaited: String?

    var body: some View {
        VStack {
            HStack {
                ResultSearch(title: tr("Search Notes"), query: $desk.query, paths: choices,
                             selected: $result, autofocus: desk.panel == .library, searching: desk.searching,
                             spoken: { $0 == Self.creation ? offer : VaultEntry(path: $0, kind: .note).title }) { choice in
                    if choice == Self.creation { create() }
                    else { desk.visit(choice, fromSearch: !desk.searchPosition.term.isEmpty) }
                }
                // It has its room also while it is not there, so that the field keeps its width.
                ZStack { if desk.indexing || desk.searching { ProgressView().controlSize(.small) } }.frame(width: 20)
                Menu {
                    rootActions
                } label: {
                    BarIcon(image: "ellipsis.circle")
                }
                .accessibilityLabel(tr("File Actions"))
                #if os(macOS)
                .menuStyle(.borderlessButton)
                .fixedSize()
                #endif
            }
            .padding(.horizontal)
            if desk.searchPosition.term.isEmpty {
                if desk.hasNoNotes {
                    EmptyVault(desk: desk, onSheet: onSheet).frame(maxWidth: 320).padding().frame(maxWidth: .infinity, maxHeight: .infinity)
                } else { browser }
            } else {
                Text(resultCount).font(.headline).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal).accessibilityAddTraits(.isHeader)
                if desk.hits.isEmpty && newName == nil && desk.answered { EmptyLine(tr("No results")) }
                else { results }
                if desk.hasNextPage || !desk.searchPosition.pages.isEmpty { pagination }
            }
        }
        .onChange(of: requested?.id) { old, _ in if old == nil { desk.keepFocus() } }
        .sheet(item: $requested, onDismiss: { desk.returnFocus() }) { request in
            FileActionEditor(desk: desk, action: request)
        }
    }

    /// Stands among the paths for the line that makes a note. No path has this sign.
    private static let creation = "\u{0}"
    /// The sheet begins with the notes that were on the screen last. The sidebar has the tabs for them.
    private var recent: [String] { onSheet ? desk.recent : [] }
    private var newName: String? { desk.offered }
    private var offer: String { tr("Create “{0}”", newName.map { VaultEntry(path: $0, kind: .note).shown } ?? "") }
    /// What the arrows and Return in the search field go through.
    private var choices: [String] {
        guard !desk.searchPosition.term.isEmpty else { return recent }
        return desk.hits.map(\.path) + (newName == nil ? [] : [Self.creation])
    }
    private func create() {
        guard let name = newName else { return }
        desk.apply(.newNote((name as NSString).deletingLastPathComponent), to: name)
    }

    private var entries: some View {
        ForEach(desk.treeRows) { entry in
            row(entry)
                .vaultDrag(entry, in: desk)
                .tag(entry.path)
        }
    }
    private var browser: some View {
        ScrollViewReader { proxy in
            List(selection: $selected) {
                if recent.isEmpty { entries } else {
                    // The same note stands in both parts, so its line here has a name of its own.
                    Section(tr("Recent")) {
                        ForEach(recent.map { "recent/" + $0 }, id: \.self) { recentRow(String($0.dropFirst(7))) }
                    }
                    Section(tr("All Notes")) { entries }
                }
            }
            .listStyle(.sidebar)
            .contextMenu(forSelectionType: String.self) { selection in
                if let path = selection.first, let entry = desk.treeRows.first(where: { $0.path == path }) {
                    // The line for the attachments of a folder has the menu of that folder.
                    actions(entry.kind == .hidden ? VaultEntry(path: entry.parent, kind: .folder) : entry)
                } else {
                    rootActions
                }
            }
            .onChange(of: desk.note.path, initial: true) { _, path in
                selected = path
                awaited = path
                arrive(proxy)
            }
            .onChange(of: desk.treeRows) { _, _ in arrive(proxy) }
            .onKeyPress(.return) {
                guard let selected, let entry = desk.treeRows.first(where: { $0.path == selected }) else {
                    return .ignored
                }
                desk.openEntry(entry)
                return .handled
            }
        }
    }

    private func arrive(_ proxy: ScrollViewProxy) {
        guard let path = awaited, recent.isEmpty, desk.treeRows.contains(where: { $0.path == path }) else { return }
        awaited = nil
        proxy.scrollTo(path)
    }
    private func recentRow(_ path: String) -> some View {
        let entry = VaultEntry(path: path, kind: .note)
        return Button { desk.visit(path) } label: {
            HStack(spacing: 8) {
                Image(systemName: "clock").foregroundStyle(.muted).accessibilityHidden(true)
                EntryName(path)
            }
            .frame(maxWidth: .infinity, minHeight: Look.target, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(entry.hint)
        .contextMenu { actions(entry) }
        .accessibilityAddTraits(result == path ? .isSelected : [])
        .listRowBackground(result == path ? Color.jade.opacity(0.2) : Color.clear)
    }
    private func row(_ entry: VaultEntry) -> some View {
        let closed = desk.collapsed.contains(entry.path)
        let active = desk.note.path == entry.path
        return Button {
            selected = entry.path
            desk.openEntry(entry)
        } label: {
            HStack(spacing: 5) {
                if entry.kind == .folder {
                    Image(systemName: closed ? "chevron.right" : "chevron.down")
                        .font(.caption2).frame(width: 10)
                } else {
                    Color.clear.frame(width: 10, height: 1)
                }
                Image(systemName: entry.symbol)
                    .frame(width: 18)
                    .foregroundStyle(active ? Color.jade : Color.muted)
                Text(verbatim: entry.title).oneLine().foregroundStyle(entry.kind == .hidden ? Color.muted : Color.primary)
            }
            .padding(.leading, CGFloat(entry.depth) * 14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(entry.hint)
        .accessibilityLabel(Text(verbatim: entry.title))
        .accessibilityValue(entry.kind == .folder ? (closed ? tr("Collapsed") : tr("Expanded")) : "")
        .accessibilityHint(entry.kind == .hidden ? tr("Show Attachments") : "")
        .accessibilityAddTraits(active ? .isSelected : [])
        .listRowBackground(active ? Color.jade.opacity(0.12) : Color.clear)
    }

    @ViewBuilder private var rootActions: some View {
        createActions(in: "")
        Divider()
        Button(Panel.tags.title) { desk.present(.tags) }
        Button(Panel.graph.title) { desk.present(.graph) }
        Divider()
        Picker(tr("Sort By"), selection: Binding(get: { desk.sort }, set: { desk.sortList(by: $0) })) {
            ForEach(VaultSort.allCases, id: \.self) { Text($0.title).tag($0) }
        }.pickerStyle(.menu)
        Toggle(tr("Show Attachments"), isOn: Binding(get: { desk.showsAttachments }, set: { desk.showAttachments($0) }))
        Button(tr("Collapse All")) { desk.setFoldersCollapsed(true) }.disabled(desk.tree.folders.isEmpty)
        Button(tr("Expand All")) { desk.setFoldersCollapsed(false) }.disabled(desk.collapsed.isEmpty)
        Button(tr("Refresh")) { desk.refreshLibrary() }
        #if os(macOS)
        Button(tr("Show in Finder")) { desk.showInFinder("") }
        #endif
    }
    @ViewBuilder private func createActions(in folder: String) -> some View {
        Button { requested = .newNote(folder) } label: { Label(tr("New Note"), systemImage: "square.and.pencil") }
        Button { requested = .newFolder(folder) } label: { Label(tr("New Folder"), systemImage: "folder.badge.plus") }
    }
    @ViewBuilder private func actions(_ entry: VaultEntry, fromSearch: Bool = false) -> some View {
        if entry.kind == .folder {
            createActions(in: entry.path)
        } else {
            Button(tr("Open")) { desk.openEntry(entry, fromSearch: fromSearch) }
            if entry.kind == .note {
                Button(tr("Open in New Tab")) { desk.openEntry(entry, inNewTab: true, fromSearch: fromSearch) }
                BookmarkButton(desk: desk, path: entry.path)
            }
        }
        if entry.kind != .source {
            Divider()
            Button(tr("Rename…")) { requested = .rename(entry) }
            Button(tr("Move to…")) { requested = .move(entry) }
                .disabled(entry.parent.isEmpty && desk.tree.destinations(for: entry).isEmpty)
            if entry.kind == .note { Button(tr("Duplicate")) { desk.duplicate(entry) } }
        }
        Divider()
        if let link = entry.link {
            Button(tr("Copy Link")) { copyText(link) }
        }
        Button(tr("Copy Path")) { copyText(entry.path) }
        #if os(macOS)
        Button(tr("Show in Finder")) { desk.showInFinder(entry.path) }
        #endif
        if entry.kind == .note { sending(entry) }
        if entry.kind != .source {
            Divider()
            Button(role: .destructive) { desk.requestDeletion(entry) } label: { Label(tr("Delete…"), systemImage: "trash") }
        }
    }
    @ViewBuilder private func sending(_ entry: VaultEntry) -> some View {
        #if os(iOS)
        Button(tr("Share Text…")) { desk.shareText(entry.path) }
        Button(tr("Share File…")) { desk.shareFile(entry.path) }
        #endif
        Button(tr("Export as PDF…")) { desk.exportPdf(entry.path) }
    }
    private var anchor: String? {
        guard let path = desk.resultAnchor, desk.hits.contains(where: { $0.path == path }) else { return nil }
        return path
    }
    private var results: some View {
        ScrollViewReader { proxy in
            List {
                ForEach(desk.hits) { hit in found(hit) }
                if newName != nil { creator.id(Self.creation) }
            }
            .id(desk.searchPosition.offset)
            .onChange(of: result) { _, path in if let path { proxy.scrollTo(path) } }
            .onChange(of: anchor, initial: true) { _, path in
                if let path {
                    result = path
                    proxy.scrollTo(path, anchor: .center)
                    desk.resultAnchor = nil
                }
            }
        }
    }
    private func found(_ hit: Hit) -> some View {
        let entry = VaultEntry(path: hit.path, kind: .note)
        return Button { desk.openEntry(entry, fromSearch: true) } label: {
            SearchHitLabel(hit: hit)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(result == hit.path ? .isSelected : [])
        .listRowBackground(result == hit.path ? Color.jade.opacity(0.2) :
                            desk.note.path == hit.path ? Color.jade.opacity(0.1) : Color.clear)
        .contextMenu { actions(entry, fromSearch: true) }
        .vaultDrag(entry, in: desk)
    }
    private var creator: some View {
        Button(action: create) {
            Label(offer, systemImage: "square.and.pencil").foregroundStyle(.jade)
                .frame(maxWidth: .infinity, minHeight: Look.target, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(desk.busy)
        .accessibilityAddTraits(result == Self.creation ? .isSelected : [])
        .listRowBackground(result == Self.creation ? Color.jade.opacity(0.2) : Color.clear)
    }
    /// How many notes were found up to here. More pages can wait.
    private var resultCount: String {
        guard desk.answered || !desk.hits.isEmpty else { return tr("Searching…") }
        let found = desk.searchPosition.offset + desk.hits.count
        return tr("Results ({0})", String(found) + (desk.hasNextPage ? "+" : ""))
    }
    private var rangeLabel: String {
        guard !desk.hits.isEmpty else { return "" }
        let offset = desk.searchPosition.offset
        return tr("{0}–{1}", offset + 1, offset + desk.hits.count)
    }
    private var pagination: some View {
        HStack(spacing: 6) {
            Button(tr("Previous")) { desk.previousPage() }.disabled(desk.searchPosition.pages.isEmpty)
            Text(rangeLabel).font(.caption.monospacedDigit()).lineLimit(1).minimumScaleFactor(0.75)
                .frame(maxWidth: .infinity)
            Button(tr("Next")) { desk.nextPage() }.disabled(!desk.hasNextPage)
        }
        .font(.callout)
        .disabled(desk.searching || desk.busy)
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
    }
}

@MainActor func copyText(_ value: String) {
    #if os(macOS)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(value, forType: .string)
    #else
    UIPasteboard.general.string = value
    #endif
}

#if os(macOS)
extension Desk {
    /// Selects an entry in a window of the Finder, or the folder of the vault for an empty path.
    func showInFinder(_ path: String) {
        let root = core.root
        let access = core.selectedFolder && root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        NSWorkspace.shared.activateFileViewerSelecting([path.isEmpty ? root : root.appendingPathComponent(path)])
    }
}
#endif

struct BookmarkButton: View {
    @ObservedObject var desk: Desk
    let path: String
    var body: some View {
        let saved = desk.bookmarks.contains(path)
        Button(saved ? tr("Remove Bookmark") : tr("Add Bookmark")) {
            desk.setBookmark(path, enabled: !saved)
        }.disabled(desk.busy)
    }
}

struct NotePicker: View {
    @ObservedObject var desk: Desk
    let panel: Panel
    @State private var templates: [String] = []
    @State private var loading = true
    /// No folder is set for the templates, and the vault has none with their name.
    @State private var homeless = false
    @State private var query = ""
    @State private var selected: String?
    @State private var files: [String] = []
    /// What the files belong to.
    @State private var answered: Question?
    struct Question: Equatable {
        let words: String
        let paths: [String]
    }
    private var question: Question { Question(words: query, paths: panel == .templates ? templates : desk.bookmarks) }
    private var list: some View {
        List(loading ? [] : files, id: \.self) { path in
            Button { open(path) } label: {
                EntryName(path).frame(minHeight: Look.target)
            }
            .buttonStyle(.plain)
            .disabled(desk.busy || (panel == .templates && !desk.editable))
            .contextMenu {
                if panel == .bookmarks { BookmarkButton(desk: desk, path: path) }
            }
            .accessibilityAddTraits(selected == path && !query.isEmpty ? .isSelected : [])
            .listRowBackground(selected == path && !query.isEmpty ? Color.jade.opacity(0.2) : Color.clear)
        }
        .overlay {
            if loading || (files.isEmpty && answered != question) { ProgressView() }
            else if homeless {
                VStack(spacing: 12) {
                    Text(tr("No template folder is set.")).foregroundStyle(.muted).multilineTextAlignment(.center)
                    Button(tr("Choose a folder…")) { desk.present(.noteOptions) }
                }
                .padding().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            else if files.isEmpty {
                EmptyLine(query.isEmpty ? (panel == .templates ? tr("No templates yet. Notes in a folder named Templates appear here.") : tr("No bookmarks yet. Add one from the menu of a note.")) : tr("No results"))
            }
        }
    }
    private func open(_ path: String) {
        if panel == .templates { desk.insertTemplate(path) } else { desk.visit(path) }
    }
    var body: some View {
        VStack {
            ResultSearch(title: tr("Search Notes"), query: $query, paths: files, selected: $selected, searching: answered != question,
                         spoken: { VaultEntry(file: $0).title }) { path in
                if !desk.busy { open(path) }
            }
            .padding(.horizontal)
            list
        }
        .task(id: question) {
            let asked = question, filter = CommandFilter(asked.words)
            let found = await Task.detached(priority: .userInitiated) { filter.notes(asked.paths, most: .max) }.value
            guard !Task.isCancelled else { return }
            files = found
            answered = asked
        }
        .task(id: desk.panelSession) {
            guard desk.panel == panel else { return }
            loading = true
            homeless = false
            query = ""
            do {
                if panel == .templates {
                    let paths = try await desk.core.get([String].self, "templateList")
                    let options = try await desk.core.get(NoteOptions.self, "noteOptions")
                    try Task.checkCancellation()
                    homeless = !options.hasTemplates(paths)
                    templates = homeless ? [] : paths
                } else {
                    try await desk.refreshBookmarks()
                }
            } catch {
                if !Task.isCancelled { desk.problem = error.localizedDescription }
            }
            if !Task.isCancelled { loading = false }
        }
    }
}

private extension VaultEntry {
    var symbol: String {
        switch kind {
        case .folder: return "folder"
        case .note: return "doc.text"
        case .attachment: return NotePicture.types.contains(Markdown.attachmentType(name) ?? "") ? "photo" : "paperclip"
        case .hidden: return "paperclip"
        case .source: return "chevron.left.forwardslash.chevron.right"
        }
    }
}

struct FileActionEditor: View {
    @ObservedObject var desk: Desk
    let action: FileAction
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var folder: String
    /// Why the vault cannot take the name.
    @State private var problem = ""
    /// The path that the vault said yes to.
    @State private var checked: String?
    @FocusState private var focused: Bool

    init(desk: Desk, action: FileAction) {
        self.desk = desk
        self.action = action
        _name = State(initialValue: action.suggestedName)
        _folder = State(initialValue: action.folder)
    }
    private var destination: String? { action.destination(folder: folder, name: name) }
    private var wanted: String { folder + "/" + name }
    private func submit() {
        guard let destination, !desk.busy, problem.isEmpty else { return }
        Task {
            // The answer for the last letters can still be on its way.
            if checked != destination { await check() }
            guard checked == destination, self.destination == destination, !desk.busy else { return }
            dismiss()
            desk.apply(action, to: destination)
        }
    }
    /// Says what is wrong with the name while it is written. An answer for other letters is dropped.
    private func check() async {
        let question = wanted
        guard let path = destination else {
            problem = action.objection(to: name)
            checked = nil
            return
        }
        let answer = try? await desk.core.get(String?.self, "checkName", ["path": path, "from": action.origin])
        guard !Task.isCancelled, question == wanted else { return }
        // Without an answer, the change itself tells what is wrong.
        problem = answer ?? ""
        checked = problem.isEmpty ? path : nil
    }
    var body: some View {
        NavigationStack {
            Form {
                if case .move = action {
                    LabeledContent(tr("Name"), value: name)
                } else {
                    TextField(tr("Name"), text: $name)
                        .focused($focused).autocorrectionDisabled().onSubmit(submit)
                }
                if !problem.isEmpty { Text(verbatim: problem).font(.callout).foregroundStyle(.warning) }
                let folders = desk.tree.destinations(for: action.entry)
                if case .rename = action {
                    if !folder.isEmpty { LabeledContent(tr("Folder"), value: folder) }
                } else if !folders.isEmpty {
                    NavigationLink {
                        NotePathPicker(desk: desk, selection: $folder, empty: tr("Vault Root"), folders: folders)
                            .navigationTitle(tr("Folder"))
                    } label: {
                        LabeledContent(tr("Folder")) { Text(verbatim: folder.isEmpty ? tr("Vault Root") : folder).oneLine() }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(action.title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(action.entry == nil ? tr("Create") : action.title, action: submit)
                        .disabled(destination == nil || !problem.isEmpty || desk.busy)
                }
            }
            .task(id: wanted) { await check() }
            .onAppear {
                if case .move = action { return }
                focused = true
            }
        }
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 300)
        #else
        .presentationDetents([.medium, .large])
        #endif
    }
}
