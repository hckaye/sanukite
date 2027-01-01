import SwiftUI

enum ReviewAction: String { case approve, reject, undo, copy }

extension Desk {
    /// Says that the file of a suggestion is gone, or nil where it is there or the folder does not show its files.
    func loss(of item: Proposal) async -> String? {
        // A suggestion without a version makes a new file.
        guard !item.version.isEmpty else { return nil }
        let current = core, path = item.path
        let gone = await Task.detached { current.lacks(path) }.value
        return gone ? tr("“{0}” was deleted.", VaultEntry(file: path).title) : nil
    }
}

/// The suggestions of a list and what was decided about them.
struct ReviewList {
    var items: [Proposal] = []
    /// The one whose change is shown.
    var focus: String?
    var selected = Set<String>()
    var completed = Set<String>()

    var sources: [String] { Set(items.map(\.source)).sorted() }
    /// Those of one source that wait for a decision.
    func waiting(of source: String) -> Set<String> {
        Set(items.filter { $0.source == source }.map(\.id)).subtracting(completed)
    }
    func hasAll(of source: String) -> Bool {
        let ids = waiting(of: source)
        return !ids.isEmpty && ids.isSubset(of: selected)
    }
    mutating func turnAll(of source: String) {
        let ids = waiting(of: source)
        if hasAll(of: source) { selected.subtract(ids) } else { selected.formUnion(ids) }
    }
    /// One is decided. The next that nobody has chosen yet comes to the side with the change.
    mutating func complete(_ id: String) {
        selected.remove(id)
        completed.insert(id)
        guard let shown = focus, completed.contains(shown) else { return }
        let order: [String] = sources.flatMap { source in items.filter { $0.source == source }.map(\.id) }
        guard let place = order.firstIndex(of: shown) else { return }
        let others = Array(order[(place + 1)...]) + Array(order[..<place])
        if let next = others.first(where: { !completed.contains($0) && !selected.contains($0) }) { focus = next }
    }
}

struct ProposalReview: View {
    @ObservedObject var desk: Desk
    let single: Proposal?
    @State private var history: Bool
    @State private var reload = 0
    @State private var loading = true
    @State private var list = ReviewList()
    @State private var outcomes: [String: String] = [:]
    @State private var confirming = false
    private var locked: Bool { desk.busy || loading }

    init(desk: Desk, single: Proposal?, history: Bool = false) {
        self.desk = desk
        self.single = single
        _history = State(initialValue: history)
    }
    var body: some View {
        VStack {
            if single == nil {
                HStack {
                    Picker(tr("Changes"), selection: $history) {
                        Text(tr("Pending Review")).tag(false)
                        Text(tr("Approval History")).tag(true)
                    }.pickerStyle(.segmented).labelsHidden()
                    Button(tr("Reload")) { reload += 1 }
                }.disabled(locked).padding(.horizontal)
            }
            if loading { ProgressView().frame(maxHeight: .infinity) }
            else if list.items.isEmpty {
                ContentUnavailableView(history ? tr("Nothing to undo. Changes that you approve appear here.") : tr("No suggested changes. They wait here for your approval."),
                                       systemImage: "checkmark.circle")
            } else {
                #if os(macOS)
                HSplitView {
                    grouped.frame(minWidth: 210, idealWidth: 255)
                    if let item = shown {
                        Comparison(desk: desk, item: item, history: history, done: list.completed.contains(item.id))
                            .id(item.id).frame(minWidth: 300)
                    }
                }
                #else
                // A sheet is narrow on iPhone and iPad alike. The list stays above the comparison.
                grouped
                if let item = shown {
                    Divider()
                    Comparison(desk: desk, item: item, history: history, done: list.completed.contains(item.id)).id(item.id)
                }
                #endif
                // One dialog for the bar: the buttons exist in two layouts on a narrow screen.
                actionBar.disabled(locked || list.selected.isEmpty).padding()
                    .confirmationDialog(tr("Reject selected changes ({0})?", list.selected.count),
                                        isPresented: $confirming, titleVisibility: .visible) {
                        Button(tr("Reject"), role: .destructive) { apply(.reject) }
                    }
            }
        }
        #if os(macOS)
        .frame(minWidth: 650, idealWidth: 810, minHeight: 460, idealHeight: 600)
        #endif
        .task(id: "\(history)-\(reload)") { await load() }
        .interactiveDismissDisabled(desk.busy)
    }
    private var shown: Proposal? { list.items.first { $0.id == list.focus } }
    @ViewBuilder private var actionBar: some View {
        #if os(macOS)
        HStack {
            Text(tr("{0} selected", list.selected.count))
            Spacer()
            actions
        }
        #else
        VStack(spacing: 8) {
            Text(tr("{0} selected", list.selected.count)).font(.footnote)
            // Two labelled buttons do not fit side by side on a narrow iPhone.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 16) { actions }
                VStack(spacing: 8) { actions }
            }
        }
        #endif
    }
    @ViewBuilder private var actions: some View {
        if history {
            Button(tr("Save Original As…")) { apply(.copy) }
            Button(tr("Undo Selected Changes")) { apply(.undo) }
        } else {
            Button(tr("Reject")) { confirming = true }
            MainButton(tr("Approve Selected")) { apply(.approve) }
        }
    }
    private var grouped: some View {
        List {
            ForEach(list.sources, id: \.self) { source in
                Section {
                    ForEach(list.items.filter { $0.source == source }) { item in
                        let name = VaultEntry(file: item.path).shown
                        VStack(alignment: .leading) {
                            HStack {
                                Toggle(name, isOn: Binding(
                                    get: { list.selected.contains(item.id) },
                                    set: { check in
                                        list.focus = item.id
                                        if check { list.selected.insert(item.id) }
                                        else { list.selected.remove(item.id) }
                                    }
                                )).labelsHidden().disabled(locked || list.completed.contains(item.id))
                                Button(name) { list.focus = item.id }
                                    .buttonStyle(.plain).fontWeight(list.focus == item.id ? .bold : .regular)
                            }
                            if let result = outcomes[item.id] {
                                Text(verbatim: result).font(.caption).textSelection(.enabled)
                                    .foregroundStyle(list.selected.contains(item.id) ? Color.warning : Color.muted)
                            }
                        }
                    }
                } header: {
                    HStack {
                        Text(verbatim: source).lineLimit(2).truncationMode(.middle)
                        Spacer()
                        Button(list.hasAll(of: source) ? tr("Deselect All") : tr("Select All")) { list.turnAll(of: source) }
                            .disabled(locked || list.waiting(of: source).isEmpty)
                    }
                    // A grouped iOS header would otherwise show the source name in capitals.
                    .textCase(nil)
                }
            }
        }
    }
    @MainActor private func load() async {
        loading = true
        list = ReviewList()
        outcomes.removeAll()
        do {
            let rows: [Proposal]
            if let single { rows = [single] }
            else { rows = try await desk.core.get([Proposal].self, history ? "appliedProposals" : "proposals") }
            guard !Task.isCancelled else { return }
            list = ReviewList(items: rows)
            list.focus = list.sources.first.flatMap { source in rows.first { $0.source == source }?.id }
        } catch { if !Task.isCancelled { desk.problem = error.localizedDescription } }
        if !Task.isCancelled { loading = false }
    }
    private func apply(_ action: ReviewAction) {
        // Rust returns newest first, which also unwinds successive edits to the same file.
        desk.reviewBatch(list.items.filter { list.selected.contains($0.id) }, action: action) { id, message, done in
            outcomes[id] = message
            if !done { list.focus = id }
            else if action == .copy { list.selected.remove(id) }
            else { list.complete(id) }
        }
    }
}

private struct Comparison: View {
    @ObservedObject var desk: Desk
    let item: Proposal
    let history: Bool
    /// Its own change is in the file now, so that is no other version that the person should hear of.
    let done: Bool
    @State private var diff: ConflictComparison?
    @State private var current: Note?
    @State private var tab = 0
    @State private var message = tr("Checking version…")
    private var unfinished: Bool { desk.note.path == item.path && desk.hasUnfinishedEdits }
    var body: some View {
        VStack(alignment: .leading) {
            Text(verbatim: VaultEntry(file: item.path).shown).font(.headline).textSelection(.enabled)
            if unfinished || (!done && !message.isEmpty) {
                Text(unfinished ? tr("Unsaved changes") : message).font(.callout)
            }
            Picker(tr("Compare"), selection: $tab) {
                Text(tr("Diff")).tag(0)
                Text(tr("Before")).tag(1)
                Text(history ? tr("Approved Version") : tr("Proposed")).tag(2)
                Text(tr("Current")).tag(3)
                if unfinished { Text(tr("Editing")).tag(4) }
            }.labelsHidden().pickerStyle(.segmented)
            if tab == 0 {
                if let diff { Differences(compare: diff, height: nil) }
            } else {
                ScrollView([.horizontal, .vertical]) {
                    Text(verbatim: bodyText).font(.system(.body, design: .monospaced)).textSelection(.enabled)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            Spacer(minLength: 0)
        }.padding()
        .task(id: desk.busy) {
            guard !desk.busy else { return }
            if diff == nil {
                diff = try? await desk.core.get(ConflictComparison.self, "compare", ["before": item.before, "after": item.after])
            }
            // A note, or a source file of an HTML app that may not exist yet.
            let note = try? await desk.core.get(Note.self, "proposalTarget", ["path": item.path])
            guard !Task.isCancelled else { return }
            current = note
            guard let note, !note.version.isEmpty || item.version.isEmpty else {
                let loss = await desk.loss(of: item)
                if !Task.isCancelled { message = loss ?? tr("Cannot read the original file.") }
                return
            }
            if history {
                message = note.text == item.after ? "" : tr("Changed since approval. Save the earlier version as a copy.")
            } else {
                message = note.version == item.version ? "" : tr("The file has changed. Ask for a new suggestion.")
            }
        }
    }
    private var bodyText: String {
        switch tab {
        case 1: return item.before
        case 2: return item.after
        case 3: return current?.text ?? ""
        default: return unfinished ? desk.source : ""
        }
    }
}
