import SwiftUI

/// The name of a note or a file, with its folder below it in small letters.
struct EntryName: View {
    let entry: VaultEntry
    init(_ path: String) { entry = VaultEntry(file: path) }
    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(verbatim: entry.title).oneLine()
            if !entry.parent.isEmpty { Text(verbatim: entry.parent).font(.caption).foregroundStyle(.muted).oneLine() }
        }
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
    }
}

/// What an empty list says, in the middle of its room.
struct EmptyLine: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(verbatim: text).foregroundStyle(.muted).multilineTextAlignment(.center)
            .padding().frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A piece of a note with the words that were found in it.
struct FoundWords: View {
    let lead, name, tail: String
    var body: some View {
        Text(verbatim: lead) + Text(verbatim: name).bold() + Text(verbatim: tail)
    }
}

struct SearchHitLabel: View {
    let hit: Hit

    var body: some View {
        let entry = VaultEntry(path: hit.path, kind: .note)
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(verbatim: entry.title).font(.body.weight(.medium)).lineLimit(2).layoutPriority(1)
                if !entry.parent.isEmpty {
                    Text(verbatim: entry.parent).font(.caption).foregroundStyle(.muted).lineLimit(1).truncationMode(.middle)
                }
            }
            if !hit.snippet.isEmpty {
                FoundWords(lead: hit.lead, name: hit.name, tail: hit.tail)
                    .font(.caption).foregroundStyle(.muted).lineLimit(3)
            }
        }
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
    }
}

struct UnlinkedMentions: View {
    @ObservedObject var desk: Desk
    @State private var expanded: Bool
    @State private var cursors: [String] = []
    @State private var page: SearchPage?
    @State private var problem = ""
    @State private var retry = 0

    init(desk: Desk, expanded: Bool = false) {
        self.desk = desk
        _expanded = State(initialValue: expanded)
    }
    private var request: [String] {
        guard expanded else { return [] }
        return [desk.syncID.uuidString, desk.note.path, desk.note.version, cursors.last ?? "",
                String(desk.indexing), String(retry)]
    }

    var body: some View {
        DisclosureGroup(tr("Unlinked Mentions"), isExpanded: $expanded) {
            if !problem.isEmpty {
                Text(problem).font(.footnote)
                Button(tr("Retry")) { retry += 1 }
            } else if let page {
                if page.items.isEmpty { Text(tr("No results")).foregroundStyle(.muted) }
                ForEach(page.items) { hit in
                    Button { desk.visit(hit.path, matching: hit) } label: { SearchHitLabel(hit: hit) }
                        .buttonStyle(.plain).disabled(desk.busy)
                }
                if !cursors.isEmpty || page.next?.isEmpty == false {
                    HStack {
                        Button(tr("Previous")) { _ = cursors.popLast() }.disabled(cursors.isEmpty)
                        Spacer()
                        Button(tr("Next")) {
                            if let next = page.next, !next.isEmpty { cursors.append(next) }
                        }.disabled(page.next?.isEmpty != false)
                    }
                    .buttonStyle(.borderless)
                }
            } else {
                ProgressView(tr("Searching…"))
            }
        }
        .onChange(of: expanded) { _, open in if !open { cursors = [] } }
        .onChange(of: desk.note.version) { _, _ in cursors = [] }
        .task(id: request) {
            page = nil
            problem = ""
            guard expanded, !desk.indexing, !desk.note.version.isEmpty else { return }
            let key = request
            var fields: [String: Any] = ["path": desk.note.path, "limit": 20]
            if let cursor = cursors.last { fields["cursor"] = cursor }
            do {
                let result = try await desk.core.searchPage("mentions", fields)
                guard !Task.isCancelled, request == key else { return }
                page = result
            } catch {
                if !Task.isCancelled && request == key { problem = error.localizedDescription }
            }
        }
    }
}

/// A field that looks through the list below it.
struct SearchLook: ViewModifier {
    /// What a tap beside the words does, in the room around them.
    var begin: () -> Void = {}
    func body(content: Content) -> some View {
        #if os(macOS)
        content.textFieldStyle(.roundedBorder)
        #else
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.muted).accessibilityHidden(true)
            content.textFieldStyle(.plain)
        }
        .padding(.horizontal, 12).frame(minHeight: 44)
        .background(Color(uiColor: .tertiarySystemFill), in: RoundedRectangle(cornerRadius: 12))
        .contentShape(Rectangle())
        .onTapGesture { begin() }
        #endif
    }
}
extension View {
    /// The search of the system, above the list also where an iPhone would put it at the bottom.
    func searchOnTop(_ text: Binding<String>, _ prompt: String) -> some View {
        #if os(iOS)
        searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: Text(prompt))
        #else
        searchable(text: text, prompt: Text(prompt))
        #endif
    }
}

// Keep the text field focused while navigating a filtered list with the keyboard.
struct ResultSearch: View {
    let title: String
    @Binding var query: String
    let paths: [String]
    @Binding var selected: String?
    var autofocus = false
    /// The rows for the present words are still on their way. Those that are there belong to other words.
    var searching = false
    /// Something is looked up, and a sign at the end of the field tells it.
    var busy = false
    /// How a screen reader names a row.
    var spoken: (String) -> String = { $0 }
    let open: (String) -> Void
    @FocusState private var focused: Bool
    /// Return was pressed before the rows came.
    @State private var hurried = false
    /// Counts up with every Return. A text field of a Mac keeps the action for it from the moment when its words
    /// changed, which knows only the rows from before. So the action counts, and the present view does the rest.
    @State private var returns = 0
    /// The words changed since the rows came, and this row was the chosen one then.
    @State private var outdated = false
    @State private var former: String?

    var body: some View {
        HStack(spacing: 4) {
            field.overlay(alignment: .trailing) { if busy && query.isEmpty { spinner.padding(.trailing, 8) } }
            if !query.isEmpty {
                Button {
                    query = ""
                    focused = true
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.muted).opacity(busy ? 0 : 1)
                        .overlay { if busy { spinner } }
                        .frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("Clear Search")).help(tr("Clear Search"))
            }
        }
    }
    private var spinner: some View { ProgressView().controlSize(.small).allowsHitTesting(false) }
    private var field: some View {
        TextField(title, text: $query)
            .focused($focused)
            .modifier(SearchLook { focused = true })
            .autocorrectionDisabled()
            .submitLabel(.search)
            .onAppear { if autofocus { focused = true } }
            .onChange(of: paths, initial: true) { _, _ in
                arrive()
                if !searching { outdated = false }
            }
            .onChange(of: query) { _, _ in
                hurried = false
                outdated = searching
                former = selected
                if !searching { selected = paths.first }
            }
            .onChange(of: searching) { _, searching in
                guard !searching else { return }
                arrive()
                outdated = false
                guard hurried else { return }
                hurried = false
                if let first = paths.first { open(first) }
            }
            .onKeyPress(.upArrow) { move(-1) }
            .onKeyPress(.downArrow) { move(1) }
            .onSubmit { returns += 1 }
            .onChange(of: returns) { _, _ in submit() }
    }
    private func submit() {
        if searching, paths.isEmpty || (outdated && selected == former) { hurried = true }
        else if let selected, paths.contains(selected) { open(selected) }
        else if let first = paths.first { open(first) }
    }
    /// The rows for new words begin at the first one, unless somebody has chosen another since.
    private func arrive() {
        if let selected, paths.contains(selected), !outdated || selected != former { return }
        selected = paths.first
    }

    private func move(_ direction: Int) -> KeyPress.Result {
        guard focused, !paths.isEmpty else { return .ignored }
        #if os(macOS)
        if (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() == true { return .ignored }
        #endif
        let current = selected.flatMap { paths.firstIndex(of: $0) } ?? 0
        let next = paths[(current + direction + paths.count) % paths.count]
        selected = next
        announce(spoken(next))
        return .handled
    }
}

struct VaultTag: Decodable, Identifiable {
    let tag: String
    let count: Int
    var id: String { tag }
}

struct TagBrowser: View {
    @ObservedObject var desk: Desk
    @State private var query = ""
    @State private var selected: String?
    @State private var tags: [VaultTag] = []
    @State private var loading = true
    /// The words that the rows belong to.
    @State private var answered = ""

    var body: some View {
        VStack {
            ResultSearch(title: tr("Search Tags"), query: $query, paths: tags.map(\.tag),
                         selected: $selected, searching: loading || answered != query) { desk.searchTag($0) }
                .padding(.horizontal)
            ScrollViewReader { proxy in
                List(tags) { item in
                    Button { desk.searchTag(item.tag) } label: {
                        HStack {
                            Text(verbatim: "#" + item.tag).lineLimit(2)
                            Spacer()
                            Text(verbatim: String(item.count)).monospacedDigit().foregroundStyle(.muted)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(item.tag == selected ? .isSelected : [])
                    .listRowBackground(item.tag == selected ? Color.jade.opacity(0.15) : Color.clear)
                }
                .onChange(of: selected) { _, tag in if let tag { proxy.scrollTo(tag) } }
                .disabled(desk.busy)
                .overlay {
                    if loading && tags.isEmpty { ProgressView() }
                    else if tags.isEmpty { EmptyLine(query.isEmpty ? tr("No tags yet. Write # and a word in a note.") : tr("No results")) }
                }
            }
        }
        .task(id: [query, desk.syncID.uuidString, desk.note.version, String(desk.indexing)]) {
            loading = true
            let asked = query
            defer {
                if !Task.isCancelled {
                    loading = false
                    answered = asked
                }
            }
            do {
                if !query.isEmpty { try await Task.sleep(for: .milliseconds(120)) }
                let filter = query.trimmingCharacters(in: .whitespacesAndNewlines)
                let term = filter.hasPrefix("#") ? String(filter.dropFirst()) : filter
                let list = try await desk.core.get([VaultTag].self, "tags", ["query": term, "limit": 500])
                try Task.checkCancellation()
                tags = list
            } catch {
                if !Task.isCancelled { tags = []; desk.problem = error.localizedDescription }
            }
        }
    }
}
