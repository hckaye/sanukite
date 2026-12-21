import SwiftUI

enum ReviewAction: String { case approve, reject, undo, copy }

struct ProposalReview: View {
    @ObservedObject var desk: Desk
    let single: Proposal?
    @State private var history = false
    @State private var reload = 0
    @State private var loading = true
    @State private var items: [Proposal] = []
    @State private var focus: String?
    @State private var selected = Set<String>()
    @State private var completed = Set<String>()
    @State private var outcomes: [String: String] = [:]
    @State private var confirming = false
    private var locked: Bool { desk.busy || loading }

    var body: some View {
        VStack {
            if single == nil {
                HStack {
                    Picker("変更", selection: $history) {
                        Text("未承認").tag(false)
                        Text("承認履歴（直近50件）").tag(true)
                    }.pickerStyle(.segmented).labelsHidden()
                    Button("再読み込み") { reload += 1 }
                }.disabled(locked).padding(.horizontal)
            }
            if loading { ProgressView().frame(maxHeight: .infinity) }
            else if items.isEmpty {
                ContentUnavailableView(history ? "承認履歴はありません" : "未承認の提案はありません",
                                       systemImage: "checkmark.circle")
            } else {
                #if os(macOS)
                HSplitView {
                    grouped.frame(minWidth: 210, idealWidth: 255)
                    if let item = items.first(where: { $0.id == focus }) {
                        Comparison(desk: desk, item: item, history: history)
                            .id(item.id).frame(minWidth: 300)
                    }
                }
                #else
                // A sheet is narrow on iPhone and iPad alike. The list stays above the comparison.
                grouped
                if let item = items.first(where: { $0.id == focus }) {
                    Divider()
                    Comparison(desk: desk, item: item, history: history).id(item.id)
                }
                #endif
                // One dialog for the bar: the buttons exist in two layouts on a narrow screen.
                actionBar.disabled(locked || selected.isEmpty).padding()
                    .confirmationDialog("選択した \(selected.count) 件の提案を却下しますか？",
                                        isPresented: $confirming, titleVisibility: .visible) {
                        Button("却下", role: .destructive) { apply(.reject) }
                    }
            }
        }
        #if os(macOS)
        .frame(minWidth: 650, idealWidth: 810, minHeight: 460, idealHeight: 600)
        #endif
        .task(id: "\(history)-\(reload)") { await load() }
        .interactiveDismissDisabled(desk.busy)
    }
    @ViewBuilder private var actionBar: some View {
        #if os(macOS)
        HStack {
            Text("\(selected.count) 件を選択")
            Spacer()
            actions
        }
        #else
        VStack(spacing: 8) {
            Text("\(selected.count) 件を選択").font(.footnote)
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
            Button("変更前を別名で保存") { apply(.copy) }
            Button("選択した変更を取り消す") { apply(.undo) }
        } else {
            Button("却下") { confirming = true }
            Button("選択を承認") { apply(.approve) }.buttonStyle(.borderedProminent)
        }
    }
    private var grouped: some View {
        let groups = Dictionary(grouping: items, by: \.source)
        return List {
            ForEach(groups.keys.sorted(), id: \.self) { source in
                let rows = groups[source] ?? []
                let ids = Set(rows.map(\.id)).subtracting(completed)
                Section {
                    ForEach(rows) { item in
                        VStack(alignment: .leading) {
                            HStack {
                                Toggle(item.path, isOn: Binding(
                                    get: { selected.contains(item.id) },
                                    set: { check in
                                        focus = item.id
                                        if check { selected.insert(item.id) }
                                        else { selected.remove(item.id) }
                                    }
                                )).labelsHidden().disabled(locked || completed.contains(item.id))
                                Button(item.path) { focus = item.id }
                                    .buttonStyle(.plain).fontWeight(focus == item.id ? .bold : .regular)
                            }
                            if let result = outcomes[item.id] {
                                Text(verbatim: result).font(.caption).textSelection(.enabled)
                                    .foregroundStyle(selected.contains(item.id) ? Color.orange : Color.secondary)
                            }
                        }
                    }
                } header: {
                    HStack {
                        Text(verbatim: source).lineLimit(2).truncationMode(.middle)
                        Spacer()
                        Button(ids.isSubset(of: selected) ? "解除" : "全選択") {
                            if ids.isSubset(of: selected) { selected.subtract(ids) }
                            else { selected.formUnion(ids) }
                        }.disabled(locked || ids.isEmpty)
                    }
                    // A grouped iOS header would otherwise show the source name in capitals.
                    .textCase(nil)
                }
            }
        }
    }
    @MainActor private func load() async {
        loading = true
        items = []
        selected.removeAll()
        completed.removeAll()
        outcomes.removeAll()
        do {
            let rows: [Proposal]
            if let single { rows = [single] }
            else { rows = try await desk.core.get([Proposal].self, history ? "appliedProposals" : "proposals") }
            guard !Task.isCancelled else { return }
            items = rows
            focus = rows.first?.id
        } catch { if !Task.isCancelled { desk.problem = error.localizedDescription } }
        if !Task.isCancelled { loading = false }
    }
    private func apply(_ action: ReviewAction) {
        // Rust returns newest first, which also unwinds successive edits to the same file.
        desk.reviewBatch(items.filter { selected.contains($0.id) }, action: action) { id, message, done in
            outcomes[id] = message
            if done {
                selected.remove(id)
                if action != .copy { completed.insert(id) }
            } else { focus = id }
        }
    }
}

private struct Comparison: View {
    @ObservedObject var desk: Desk
    let item: Proposal
    let history: Bool
    @State private var diff = ""
    @State private var current: Note?
    @State private var tab = 0
    @State private var message = "現在の版を確認中"
    private var unfinished: Bool { desk.note.path == item.path && desk.hasUnfinishedEdits }
    var body: some View {
        VStack(alignment: .leading) {
            Text(verbatim: item.path).font(.headline).textSelection(.enabled)
            Text(unfinished ? "編集中です。保存後に再確認してください。" : message).font(.callout)
            Picker("比較", selection: $tab) {
                Text("差分").tag(0)
                Text("変更前").tag(1)
                Text(history ? "承認後" : "提案").tag(2)
                Text("現在").tag(3)
                if unfinished { Text("編集中").tag(4) }
            }.labelsHidden().pickerStyle(.segmented)
            ScrollView([.horizontal, .vertical]) {
                Text(verbatim: bodyText).font(.system(.body, design: .monospaced)).textSelection(.enabled)
            }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }.padding()
        .task(id: desk.busy) {
            guard !desk.busy else { return }
            let proposed = item
            if diff.isEmpty { diff = await Task.detached { Self.replacement(proposed) }.value }
            // A note, or a source file of an HTML app that may not exist yet.
            let note = try? await desk.core.get(Note.self, "proposalTarget", ["path": item.path])
            guard !Task.isCancelled else { return }
            current = note
            guard let note else { message = "元のファイルを読み込めません。"; return }
            if history {
                message = note.text == item.after ? "取り消すと変更前の内容に戻ります。" : "承認後に変更があります。元の版は別名で保存できます。"
            } else {
                message = note.version == item.version ? "提案時と同じ版です。" : "更新があります。現在の版と比較してください。"
            }
        }
    }
    private var bodyText: String {
        switch tab {
        case 1: return item.before
        case 2: return item.after
        case 3: return current?.text ?? ""
        case 4: return unfinished ? desk.source : ""
        default: return diff
        }
    }
    nonisolated private static func replacement(_ item: Proposal) -> String {
        let old = item.before.components(separatedBy: "\n")
        let new = item.after.components(separatedBy: "\n")
        let limit = min(old.count, new.count)
        var start = 0, tail = 0
        while start < limit && old[start] == new[start] { start += 1 }
        while tail < limit - start && old[old.count - tail - 1] == new[new.count - tail - 1] { tail += 1 }
        var lines = ["\(start + 1) 行目からの置換", ""]
        for line in old[start..<(old.count - tail)] { lines.append("− " + line) }
        for line in new[start..<(new.count - tail)] { lines.append("+ " + line) }
        return lines.joined(separator: "\n")
    }
}
