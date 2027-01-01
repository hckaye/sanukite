import SwiftUI

/// Finds names by the words that a person typed, in any order.
struct CommandFilter {
    private let term: String
    private let words: [String]

    init(_ search: String) {
        words = Self.fold(search).split(whereSeparator: \.isWhitespace).map(String.init)
        term = words.joined(separator: " ")
    }

    var isEmpty: Bool { term.isEmpty }
    /// Whether these are several words, and no question in the language of the search.
    var isSeveralWords: Bool {
        words.count > 1 && !words.contains { word in
            word == "or" || word.hasPrefix("-") || word.hasPrefix("/") || word.contains { ":\"()".contains($0) }
        }
    }

    private static func fold(_ value: String) -> String {
        // The wide space of Japanese is a space too.
        value.folding(options: [.caseInsensitive, .widthInsensitive], locale: .current).replacingOccurrences(of: "\u{3000}", with: " ")
    }

    private func found(in label: String) -> Bool { words.allSatisfy { label.contains($0) } }

    /// What was typed comes first as a whole, and then as words, in either language of the app.
    func rank(_ names: String...) -> Int? { rank(names) }
    func rank(_ names: [String]) -> Int? {
        let labels = names.map(Self.fold)
        let whole = labels.compactMap { label -> Int? in
            if label == term { return 0 }
            if label.hasPrefix(term) { return 1 }
            return label.contains(term) ? 2 : nil
        }.min()
        return whole ?? (found(in: labels.joined(separator: " ")) ? 3 : nil)
    }
    /// The same for a note with its other names. After its name count these, and at last its folder.
    func rank(note path: String, others: [String] = []) -> Int? {
        let entry = VaultEntry(file: path), title = Self.fold(entry.title), whole = Self.fold(entry.shown), names = others.map(Self.fold)
        if title == term { return 0 }
        if title.hasPrefix(term) { return 1 }
        if names.contains(where: { $0.hasPrefix(term) }) { return 2 }
        if title.contains(term) { return 3 }
        if whole.contains(term) || names.contains(where: { $0.contains(term) }) { return 4 }
        if found(in: title) { return 5 }
        return found(in: ([whole] + names).joined(separator: " ")) ? 6 : nil
    }
    /// The notes that fit, the best ones first and otherwise in their order.
    func notes(_ paths: [String], others: [String: [String]] = [:], most: Int = 100) -> [String] {
        sorted(paths) { rank(note: $0, others: others[$0] ?? []) }.prefix(most).map { $0 }
    }
    func sorted<Item>(_ items: [Item], by rank: (Item) -> Int?) -> [Item] {
        guard !isEmpty else { return items }
        let ranked = items.enumerated().compactMap { index, item in rank(item).map { (score: $0, index: index, item: item) } }
        return ranked.sorted { ($0.score, $0.index) < ($1.score, $1.index) }.map(\.item)
    }
    /// The commands that fit, by their names first and then by other words for them. Those of a table come last, so that
    /// "delete" finds the note first. "move" finds it before its lines.
    func commands(_ items: [CommandItem]) -> [CommandItem] {
        guard !isEmpty else { return [] }
        let found = sorted(items.filter { !$0.ofLine } + items.filter(\.ofLine)) { item in
            let names = [item.title, item.id]
            return rank(names) ?? (item.words.isEmpty ? nil : rank(names + item.words).map { $0 + 4 })
        }
        return found.filter { !$0.ofTable } + found.filter(\.ofTable)
    }
}

struct CommandPalette: View {
    @ObservedObject var desk: Desk
    let choose: (FileChoice) -> Void
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var query = ""
    @State private var selection: String?
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    @State private var plugins: [Plugin] = []
    #endif

    private var items: [CommandItem] {
        #if os(macOS)
        var list = PaletteCommands(desk: desk, preferences: preferences, choose: choose) {
            desk.closePanel()
            openSettings()
        }
        list.addPlugins(plugins)
        return list.items
        #else
        return PaletteCommands(desk: desk, preferences: preferences, choose: choose) { desk.present(.settings) }.items
        #endif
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
        let results = filter.commands(all)
        VStack(spacing: 0) {
            ResultSearch(title: tr("Search Commands"), query: $query,
                         paths: results.filter(\.enabled).map(\.id), selected: $selection,
                         autofocus: autofocus, spoken: { id in results.first { $0.id == id }?.title ?? id }) { id in
                guard !desk.busy, desk.ready else { return }
                results.first { $0.id == id && $0.enabled }?.perform()
            }
            .accessibilityIdentifier("commands.search")
            .padding(.horizontal).padding(.vertical, 6)
            ScrollViewReader { proxy in
                Form {
                    if filter.isEmpty {
                        sections(all.filter { !$0.ofTable || desk.inTable })
                    } else {
                        ForEach(results) { row($0, chosen: $0.id == selection) }
                    }
                }
                .formStyle(.grouped)
                .overlay { if !filter.isEmpty && results.isEmpty { EmptyLine(tr("No results")) } }
                .disabled(!desk.ready || desk.busy)
                .onChange(of: selection) { _, id in if let id { proxy.scrollTo(id) } }
            }
        }
        #if os(macOS)
        .onAppear { plugins = Plugin.installed(for: desk.core) }
        #endif
    }

    @ViewBuilder private func sections(_ all: [CommandItem]) -> some View {
        Picker(tr("View"), selection: Binding(get: { desk.mode }, set: desk.switchMode)) {
            ForEach(Editing.allCases, id: \.self) { Text($0.title).tag($0) }
        }.pickerStyle(.segmented)
        ForEach(CommandItem.Part.allCases, id: \.self) { part in
            let rows = all.filter { $0.part == part }
            if !rows.isEmpty {
                Section(part.title) {
                    ForEach(rows) { row($0, chosen: false) }
                }
            }
        }
    }

    private func row(_ item: CommandItem, chosen: Bool) -> some View {
        Button(action: item.perform) {
            HStack {
                Text(verbatim: item.title).foregroundStyle(item.id == "Delete…" ? Color.danger : Color.primary)
                Spacer()
                #if os(macOS)
                Text(verbatim: preferences.chord(for: item.id).label).foregroundStyle(.muted)
                #endif
                if chosen {
                    Image(systemName: "return").foregroundStyle(.tint).accessibilityHidden(true)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!item.enabled)
        .accessibilityLabel(item.title)
        #if os(macOS)
        .accessibilityValue(preferences.chord(for: item.id).label)
        #endif
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .listRowBackground(chosen ? Color.jade.opacity(0.18) : Color.clear)
    }
}
