import SwiftUI

struct CommandFilter {
    private let term: String

    init(_ search: String) {
        term = Self.fold(search.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    var isEmpty: Bool { term.isEmpty }

    private static func fold(_ value: String) -> String {
        value.folding(options: [.caseInsensitive, .widthInsensitive], locale: .current)
    }

    // Exact and contiguous matches come before abbreviations, in either UI language.
    func rank(_ names: String...) -> Int? {
        names.compactMap { name -> Int? in
            let label = Self.fold(name)
            if label == term { return 0 }
            if label.hasPrefix(term) { return 1 }
            if label.contains(term) { return 2 }
            var rest = label[...]
            for character in term where !character.isWhitespace {
                guard let index = rest.firstIndex(of: character) else { return nil }
                rest = rest[rest.index(after: index)...]
            }
            return 3
        }.min()
    }
}

struct CommandPalette: View {
    @ObservedObject var desk: Desk
    let attach: () -> Void
    let chooseFolder: (@escaping (Result<URL, Error>) -> Void) -> Void
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var query = ""
    @State private var selection: String?
    @State private var rename = ""
    @FocusState private var editingName: Bool
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    @State private var plugins: [Plugin] = []
    #endif

    private struct Item: Identifiable {
        enum Section { case daily, note, tools, vault, search }
        let id: String
        let title: String
        let section: Section
        let enabled: Bool
        let perform: () -> Void
    }

    private var items: [Item] {
        var result: [Item] = []
        func add(_ key: String, _ section: Item.Section = .search, title: String? = nil,
                 enabled: Bool = true, _ action: @escaping () -> Void) {
            result.append(Item(id: key, title: title ?? tr(key), section: section, enabled: enabled, perform: action))
        }
        add("Open Today’s Note", .daily) { desk.openDailyNote() }
        add("Bookmarks", .daily) { desk.present(.bookmarks) }
        let path = desk.note.path
        if !desk.note.version.isEmpty {
            let marked = desk.bookmarks.contains(path)
            add(marked ? "Remove Bookmark" : "Add Bookmark", .daily) { desk.setBookmark(path, enabled: !marked) }
        }
        add("Insert Template…", .daily, enabled: desk.editable) { desk.present(.templates) }
        add("Rename", .note, enabled: !query.isEmpty || !rename.isEmpty) {
            if query.isEmpty { desk.rename(rename) }
            else {
                query = ""
                Task { @MainActor in await Task.yield(); editingName = true }
            }
        }
        add("Attach File…", .note, enabled: desk.editable, attach)
        #if os(iOS)
        add("Choose Photos…", .note, enabled: desk.editable) { desk.pendingAttach = .photos; desk.closePanel() }
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            add("Take a Photo…", .note, enabled: desk.editable) { desk.pendingAttach = .camera; desk.closePanel() }
        }
        #endif
        add("Find in Note", .note) { desk.pendingFind = false; desk.closePanel() }
        add("Replace", .note, enabled: desk.editable) { desk.pendingFind = true; desk.closePanel() }
        add("Export as PDF…", .note, enabled: !desk.source.isEmpty) { desk.exportPdf() }
        add("Properties", .note) { desk.present(.properties) }
        add("Drafts and History", .note) { desk.history() }
        add("Restore Deleted Notes", .note) { desk.panel = .missing }
        if desk.hasSyncHistory { add("Sanukite Sync History", .note) { desk.panel = .syncHistory } }
        if desk.dirty {
            add("Save a Copy", .note) { desk.recover(desk.source) }
            if desk.core.selectedFolder { add("Save Changes to Scratchpad", .note) { desk.saveLocally() } }
        }
        add("List Open Tasks in Selection", .tools, enabled: desk.canRunCommand) { desk.command(action: "taskList") }
        add("Convert Bullets to Markdown", .tools, enabled: desk.canRunCommand) { desk.command() }
        if desk.lastApproval != nil { add("Undo Last Approval", .tools) { desk.undoApproval() } }
        add("Search Notes", .vault) { desk.searchVault() }
        add("Tags", .vault) { desk.present(.tags) }
        add("Graph", .vault) { desk.present(.graph) }
        add("Suggested Changes", .vault, title: desk.waiting > 0 ? tr("Suggested changes: {0}", desk.waiting) : nil) {
            desk.panel = .changes
        }
        add("AI Panel", .vault) { desk.toggleAssistant() }
        add("New Note") { desk.go() }
        add("Open Note") { desk.present(.library) }
        add("Save") { desk.closePanel(); desk.checkpoint() }
        add("Back", enabled: !desk.stack.isEmpty) { desk.closePanel(); desk.back() }
        add("Forward", enabled: !desk.ahead.isEmpty) { desk.closePanel(); desk.forward() }
        add("Reopen Closed Tab", enabled: !desk.closed.isEmpty) { desk.closePanel(); desk.reopenTab() }
        add("Close Tab") { desk.closePanel(); desk.closeTab(desk.note.path) }
        add("Outline and Links") { desk.present(.outline) }
        add("Manage Vaults") { desk.present(.vault) }
        add("Daily Notes and Templates") { desk.present(.noteOptions) }
        add("Sync Settings") { desk.present(.sync) }
        add("HTML Apps and Sources") { desk.listSources() }
        add("Keyboard Shortcuts") { desk.present(.shortcuts) }
        add("Manual") { if let manual = Shortcuts.manual { desk.browse(manual) } }
        add("Live Preview") { desk.switchMode(.live); desk.closePanel() }
        add("Source") { desk.switchMode(.source); desk.closePanel() }
        if desk.wide {
            add("Split View") { desk.closePanel(); desk.togglePreview() }
            add("Focus Mode") { desk.closePanel(); desk.focusMode.toggle() }
        }
        add("Reading View") { desk.switchMode(.read); desk.closePanel() }
        for style in NoteStyle.allCases {
            add(style.name, enabled: desk.editable) { desk.closePanel(); desk.format(style.rawValue); desk.editor?.focus() }
        }
        add("Delete Note") { desk.requestDeletion() }
        #if os(macOS)
        add("Settings") { desk.closePanel(); openSettings() }
        for plugin in plugins {
            for action in plugin.commands {
                result.append(Item(id: plugin.id + "/" + action.id, title: action.title, section: .search,
                                   enabled: desk.canRunCommand) {
                    desk.command(plugin: plugin.id, action: action.id)
                })
            }
        }
        #else
        add("Settings") { desk.present(.settings) }
        #endif
        return result
    }

    private func matches(_ items: [Item], filter: CommandFilter) -> [Item] {
        guard !filter.isEmpty else { return [] }
        return items.compactMap { item -> (score: Int, entry: Item)? in
            guard let score = filter.rank(item.title, item.id) else { return nil }
            return (score, item)
        }.sorted { $0.score < $1.score }.map(\.entry)
    }

    private var autofocus: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }

    var body: some View {
        let all = items
        let filter = CommandFilter(query)
        let results = matches(all, filter: filter)
        VStack(spacing: 0) {
            ResultSearch(title: tr("Search Commands"), query: $query,
                         paths: results.filter(\.enabled).map(\.id), selected: $selection,
                         autofocus: autofocus) { id in
                guard !desk.busy, desk.ready else { return }
                results.first { $0.id == id && $0.enabled }?.perform()
            }
            .accessibilityIdentifier("commands.search")
            .padding(.horizontal).padding(.vertical, 6)
            ScrollViewReader { proxy in
                Form {
                    if filter.isEmpty {
                        sections(all)
                    } else if results.isEmpty {
                        Text(tr("No results")).foregroundStyle(.muted)
                    } else {
                        ForEach(results) { item in
                            Button(action: item.perform) {
                                HStack {
                                    Text(verbatim: item.title)
                                    Spacer()
                                    #if os(macOS)
                                    Text(verbatim: preferences.chord(for: item.id).label).foregroundStyle(.muted)
                                    #endif
                                    if item.id == selection {
                                        Image(systemName: "return").foregroundStyle(.tint).accessibilityHidden(true)
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(!item.enabled)
                            .accessibilityAddTraits(item.id == selection ? .isSelected : [])
                            .listRowBackground(item.id == selection ? Color.jade.opacity(0.18) : Color.clear)
                        }
                    }
                }
                .formStyle(.grouped)
                .disabled(!desk.ready || desk.busy)
                .onChange(of: selection) { _, id in if let id { proxy.scrollTo(id) } }
            }
        }
        .onAppear {
            rename = desk.note.version.isEmpty ? "" : desk.note.path
            #if os(macOS)
            plugins = Plugin.installed(for: desk.core)
            #endif
        }
    }

    @ViewBuilder private func sections(_ all: [Item]) -> some View {
        Picker(tr("View"), selection: Binding(get: { desk.mode }, set: desk.switchMode)) {
            ForEach(Editing.allCases, id: \.self) { Text($0.title).tag($0) }
        }.pickerStyle(.segmented)
        Section { buttons(all, .daily) }
        Section(tr("Note")) {
            TextField(tr("File Name"), text: $rename).focused($editingName)
            buttons(all, .note)
        }
        Section(tr("Vault")) { buttons(all, .vault) }
        Section(tr("Built-in Plugins")) { buttons(all, .tools) }
        #if os(macOS)
        Extensions(desk: desk, session: desk.panelSession, plugins: $plugins, chooseFolder: chooseFolder)
        #endif
        Button(tr("Delete Note"), role: .destructive) { desk.requestDeletion() }
    }

    private func buttons(_ items: [Item], _ section: Item.Section) -> some View {
        ForEach(items.filter { $0.section == section }) { item in
            Button(item.title, action: item.perform).disabled(!item.enabled)
        }
    }
}
