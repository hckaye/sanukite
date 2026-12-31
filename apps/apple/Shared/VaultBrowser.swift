import SwiftUI

struct Library: View {
    @ObservedObject var desk: Desk
    @State private var result: String?
    @State private var selected: String?
    @State private var requested: FileAction?

    var body: some View {
        VStack {
            HStack {
                ResultSearch(title: tr("Search Notes"), query: $desk.query, paths: desk.hits.map(\.path),
                             selected: $result, autofocus: desk.panel == .library) { path in
                    desk.go(path, fromSearch: true)
                }
                if desk.indexing || desk.searching { ProgressView().controlSize(.small) }
                Menu {
                    rootActions
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .accessibilityLabel(tr("File Actions"))
                #if os(macOS)
                .menuStyle(.borderlessButton)
                .fixedSize()
                #endif
            }
            .padding(.horizontal)
            if desk.searchPosition.term.isEmpty {
                if desk.treeRows.isEmpty && !desk.indexing && desk.ready { EmptyVault(desk: desk) } else { browser }
            } else {
                results
                pagination
            }
        }
        .sheet(item: $requested) { request in
            FileActionEditor(desk: desk, action: request)
        }
    }

    private var browser: some View {
        ScrollViewReader { proxy in
            List(desk.treeRows, selection: $selected) { entry in
                row(entry)
                    .vaultDrag(entry, in: desk)
                    .tag(entry.path)
            }
            .listStyle(.sidebar)
            .contextMenu(forSelectionType: String.self) { selection in
                if let path = selection.first, let entry = desk.treeRows.first(where: { $0.path == path }) {
                    actions(entry)
                } else {
                    rootActions
                }
            }
            .onChange(of: desk.note.path, initial: true) { _, path in
                selected = path
                proxy.scrollTo(path)
            }
            .onChange(of: desk.indexing) { _, indexing in
                if !indexing { proxy.scrollTo(desk.note.path) }
            }
            .onKeyPress(.return) {
                guard let selected, let entry = desk.treeRows.first(where: { $0.path == selected }) else {
                    return .ignored
                }
                desk.openEntry(entry)
                return .handled
            }
        }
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
                    .foregroundStyle(active ? Color.accentColor : Color.secondary)
                Text(verbatim: entry.title).lineLimit(1).truncationMode(.middle)
            }
            .padding(.leading, CGFloat(entry.depth) * 14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(entry.path)
        .accessibilityLabel(Text(verbatim: entry.name))
        .accessibilityValue(entry.kind == .folder ? (closed ? tr("Collapsed") : tr("Expanded")) : "")
        .accessibilityAddTraits(active ? .isSelected : [])
        .listRowBackground(active ? Color.accentColor.opacity(0.12) : Color.clear)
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
        Button(tr("Collapse All")) { desk.setFoldersCollapsed(true) }.disabled(desk.tree.folders.isEmpty)
        Button(tr("Expand All")) { desk.setFoldersCollapsed(false) }.disabled(desk.collapsed.isEmpty)
        Button(tr("Refresh")) { desk.refreshLibrary() }
        #if os(macOS)
        Button(tr("Show in Finder")) { reveal("") }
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
        if entry.kind == .note || entry.kind == .folder {
            Divider()
            Button(tr("Rename")) { requested = .rename(entry) }
            Button(tr("Move…")) { requested = .move(entry) }
                .disabled(entry.parent.isEmpty && desk.tree.destinations(for: entry).isEmpty)
            if entry.kind == .note {
                Button(tr("Duplicate")) { requested = .duplicate(entry) }
                Button(tr("Export as PDF…")) { desk.exportPdf(entry.path) }
            }
        }
        Divider()
        if let link = entry.link {
            Button(tr("Copy Link")) { copy(link) }
        }
        Button(tr("Copy Path")) { copy(entry.path) }
        #if os(macOS)
        Button(tr("Show in Finder")) { reveal(entry.path) }
        #endif
        if entry.kind == .note || entry.kind == .folder {
            Divider()
            Button(role: .destructive) { desk.requestDeletion(entry) } label: { Label(tr("Delete"), systemImage: "trash") }
        }
    }
    private func copy(_ value: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(value, forType: .string)
        #else
        UIPasteboard.general.string = value
        #endif
    }
    #if os(macOS)
    private func reveal(_ path: String) {
        let root = desk.core.root
        let access = desk.core.selectedFolder && root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        NSWorkspace.shared.activateFileViewerSelecting([path.isEmpty ? root : root.appendingPathComponent(path)])
    }
    #endif
    private var anchor: String? {
        guard let path = desk.resultAnchor, desk.hits.contains(where: { $0.path == path }) else { return nil }
        return path
    }
    private var results: some View {
        ScrollViewReader { proxy in
            List(desk.hits) { hit in
                let entry = VaultEntry(path: hit.path, kind: .note)
                Button { desk.openEntry(entry, fromSearch: true) } label: {
                    SearchHitLabel(hit: hit)
                }
                .buttonStyle(.plain)
                .listRowBackground(result == hit.path ? Color.accentColor.opacity(0.2) :
                                    desk.note.path == hit.path ? Color.teal.opacity(0.1) : Color.clear)
                .contextMenu { actions(entry, fromSearch: true) }
                .vaultDrag(entry, in: desk)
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
    private var rangeLabel: String {
        if desk.hits.isEmpty { return desk.searching ? tr("Searching…") : tr("No results") }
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
    @State private var query = ""
    private var matches: [String] {
        let paths = panel == .templates ? templates : desk.bookmarks
        return query.isEmpty ? paths : paths.filter { $0.localizedCaseInsensitiveContains(query) }
    }
    var body: some View {
        let files = matches
        List(loading ? [] : files, id: \.self) { path in
            Button {
                if panel == .templates { desk.insertTemplate(path) }
                else { desk.go(path) }
            } label: {
                Text(verbatim: path).lineLimit(2).truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(desk.busy || (panel == .templates && !desk.editable))
            .contextMenu {
                if panel == .bookmarks { BookmarkButton(desk: desk, path: path) }
            }
        }
        .overlay {
            if loading { ProgressView() }
            else if files.isEmpty {
                Text(query.isEmpty ? (panel == .templates ? tr("No templates yet. Notes in a folder named Templates appear here.") : tr("No bookmarks yet. Add one in the menu of a note.")) : tr("No results"))
                    .foregroundStyle(.secondary).multilineTextAlignment(.center).padding()
            }
        }
        .searchable(text: $query, prompt: Text(tr("Search Notes")))
        .task(id: desk.panelSession) {
            guard desk.panel == panel else { return }
            loading = true
            query = ""
            do {
                if panel == .templates {
                    let paths = try await desk.core.get([String].self, "templateList")
                    try Task.checkCancellation()
                    templates = paths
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
        case .attachment: return "paperclip"
        case .source: return "chevron.left.forwardslash.chevron.right"
        }
    }
}

private struct FileActionEditor: View {
    @ObservedObject var desk: Desk
    let action: FileAction
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var folder: String
    @FocusState private var focused: Bool

    init(desk: Desk, action: FileAction) {
        self.desk = desk
        self.action = action
        _name = State(initialValue: action.suggestedName)
        _folder = State(initialValue: action.folder)
    }
    private var destination: String? { action.destination(folder: folder, name: name) }
    private func submit() {
        guard let destination, !desk.busy else { return }
        dismiss()
        desk.apply(action, to: destination)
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
                let folders = desk.tree.destinations(for: action.entry)
                if case .rename = action {
                    if !folder.isEmpty { LabeledContent(tr("Folder"), value: folder) }
                } else if !folders.isEmpty {
                    Picker(tr("Folder"), selection: $folder) {
                        Text(desk.core.name).tag("")
                        ForEach(folders, id: \.self) { path in Text(verbatim: path).tag(path) }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(action.title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("Cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(action.entry == nil ? tr("Create") : action.title, action: submit)
                        .disabled(destination == nil || desk.busy)
                }
            }
            .onAppear {
                if case .move = action { return }
                focused = true
            }
        }
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 180)
        #else
        .presentationDetents([.medium, .large])
        #endif
    }
}
