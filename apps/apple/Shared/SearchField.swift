import SwiftUI

struct SearchHitLabel: View {
    let hit: Hit

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(verbatim: hit.path).font(.body.weight(.medium)).lineLimit(2)
            if !hit.snippet.isEmpty {
                Text(verbatim: hit.snippet).font(.caption).foregroundStyle(.muted).lineLimit(3)
            }
        }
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
                    Button { desk.go(hit.path, matching: hit) } label: { SearchHitLabel(hit: hit) }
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

// Keep the text field focused while navigating a filtered list with the keyboard.
struct ResultSearch: View {
    let title: String
    @Binding var query: String
    let paths: [String]
    @Binding var selected: String?
    var autofocus = false
    let open: (String) -> Void
    @FocusState private var focused: Bool

    var body: some View {
        TextField(title, text: $query)
            .focused($focused)
            .textFieldStyle(.roundedBorder)
            .autocorrectionDisabled()
            .submitLabel(.search)
            .onAppear { if autofocus { focused = true } }
            .onChange(of: paths, initial: true) { _, paths in
                if let selected, paths.contains(selected) { return }
                selected = paths.first
            }
            .onChange(of: query) { _, _ in selected = paths.first }
            .onKeyPress(.upArrow) { move(-1) }
            .onKeyPress(.downArrow) { move(1) }
            .onSubmit {
                if let selected, paths.contains(selected) { open(selected) }
                else if let first = paths.first { open(first) }
            }
    }

    private func move(_ direction: Int) -> KeyPress.Result {
        guard focused, !paths.isEmpty else { return .ignored }
        #if os(macOS)
        if (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() == true { return .ignored }
        #endif
        let current = selected.flatMap { paths.firstIndex(of: $0) } ?? 0
        selected = paths[(current + direction + paths.count) % paths.count]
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

    var body: some View {
        VStack {
            ResultSearch(title: tr("Search Tags"), query: $query, paths: loading ? [] : tags.map(\.tag),
                         selected: $selected, open: desk.searchTag)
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
                    .listRowBackground(item.tag == selected ? Color.jade.opacity(0.15) : Color.clear)
                }
                .onChange(of: selected) { _, tag in if let tag { proxy.scrollTo(tag) } }
                .disabled(loading || desk.busy)
                .overlay {
                    if loading { ProgressView() }
                    else if tags.isEmpty { Text(query.isEmpty ? tr("No tags yet. Write # and a word in a note.") : tr("No results")).foregroundStyle(.muted) }
                }
            }
        }
        .task(id: [query, desk.syncID.uuidString, desk.note.version, String(desk.indexing)]) {
            loading = true
            defer { if !Task.isCancelled { loading = false } }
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
