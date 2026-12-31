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

    private func matches(_ items: [CommandItem], filter: CommandFilter) -> [CommandItem] {
        guard !filter.isEmpty else { return [] }
        return items.compactMap { item -> (score: Int, entry: CommandItem)? in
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
                        ForEach(results) { row($0, chosen: $0.id == selection) }
                    }
                }
                .formStyle(.grouped)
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
