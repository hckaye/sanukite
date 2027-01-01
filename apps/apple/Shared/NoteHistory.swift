import SwiftUI

/// The rows that differ. The marks say which side a line is from, and the colours repeat it.
struct Differences: View {
    let compare: ConflictComparison
    /// Nil fills the place it has.
    var height: CGFloat? = 320
    var body: some View {
        Text(compare.summary).font(.headline)
        if !compare.rows.isEmpty {
            if let legend = compare.legend { Text(legend).font(.footnote) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(compare.rows.indices, id: \.self) { index in
                        let row = compare.rows[index]
                        Text(verbatim: mark(row.kind) + row.text)
                            .font(row.kind == "gap" ? .footnote : .body)
                            .foregroundStyle(row.kind == "gap" ? Color.muted : Color.primary)
                            .textSelection(.enabled)
                            .padding(.horizontal, 6).padding(.vertical, 1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(colour(row.kind))
                            .accessibilityLabel(spoken(row))
                    }
                }
            }
            .frame(maxHeight: height ?? .infinity)
        }
    }
    private func mark(_ kind: String) -> String {
        switch kind {
        case "local": return "− "
        case "remote": return "+ "
        case "gap": return "⋯ "
        default: return "   "
        }
    }
    // A conflict has two sides. Everywhere else a line goes or comes.
    private func spoken(_ row: ConflictComparison.Row) -> String {
        guard compare.legend == nil else { return mark(row.kind) + row.text }
        switch row.kind {
        case "local": return tr("Removed: {0}", row.text)
        case "remote": return tr("Added: {0}", row.text)
        default: return row.text
        }
    }
    private func colour(_ kind: String) -> Color {
        switch kind {
        case "local": return .orange.opacity(0.22)
        case "remote": return .blue.opacity(0.2)
        default: return .clear
        }
    }
}

extension Version {
    /// Only a draft carries its path. The history of a note is kept.
    var isDraft: Bool { path != nil }
    var title: String {
        if let path { return tr("Not saved · {0}", VaultEntry(path: path, kind: .note).title) }
        guard let until else { return tr("Earlier version") }
        return tr("Until {0}", Date(timeIntervalSince1970: until).formatted(date: .abbreviated, time: .shortened))
    }
    /// The first words of the text. The properties above them are the same in most versions.
    var beginning: String {
        var body = (text ?? "")[...]
        if body.hasPrefix("---\n"), let end = body.dropFirst(4).range(of: "\n---") { body = body[end.upperBound...].drop { $0 != "\n" } }
        let line = body.split(separator: "\n", omittingEmptySubsequences: true).first { !$0.allSatisfy(\.isWhitespace) }
        return String((line ?? "").prefix(120))
    }
}

extension Desk {
    /// The note that a version goes back into: the one that it is from, whatever is on the screen by now.
    func home(of record: Version) -> String { record.path ?? historyOf }
    /// Writes an earlier text into its note. What the note says now becomes a version itself.
    func returnTo(_ record: Version, instead now: Note) {
        guard !busy, panel == .history, let text = record.text, now.path == home(of: record) else { return }
        takeWord()
        guard !composing else { problem = tr("Finish text input first."); return }
        busy = true
        perform {
            defer { self.busy = false }
            let saved = try await self.write(text, into: now)
            if record.isDraft { try await self.core.run("discard", ["id": record.id]) }
            self.offerUndo(tr("Returned to the earlier version.")) { _ = try await self.write(now.text, into: saved) }
        }
    }
    /// Only while the note still says what the person saw.
    private func write(_ text: String, into now: Note) async throws -> Note {
        // Text of the open note that has no file yet stays a draft.
        if dirty { try? await flush() }
        if dirty { try await core.run("draft", ["path": note.path, "text": source, "version": note.version]) }
        let latest = try await core.get(Note.self, "read", ["path": now.path])
        guard latest.version == now.version else { throw Failure(tr("The note changed since then.")) }
        let saved = try await core.get(Note.self, "save", ["path": now.path, "version": latest.version, "text": text])
        reload(saved)
        return saved
    }
}

/// Earlier versions of the note and text that was not saved, each compared with the note as it is.
struct NoteHistory: View {
    @ObservedObject var desk: Desk
    @State private var chosen: Version?
    @State private var now: Note?
    @State private var compare: ConflictComparison?
    @State private var whole = false
    @State private var loading = false

    var body: some View {
        if let chosen { detail(chosen) } else { list }
    }

    private var list: some View {
        List {
            if desk.hasSyncHistory {
                Button(tr("History on Sanukite Sync…")) { desk.panel = .syncHistory }
            }
            ForEach(desk.records) { record in
                Button { chosen = record } label: {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: record.title)
                        Text(verbatim: record.beginning).font(.callout).foregroundStyle(.muted).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            if desk.olderThan != nil {
                Button(tr("Show Older Versions")) { desk.olderHistory() }
            }
        }
        .overlay { if desk.records.isEmpty { EmptyLine(tr("No earlier versions yet. They are kept as you write.")).allowsHitTesting(false) } }
    }

    private func detail(_ record: Version) -> some View {
        let text = record.text ?? "", path = desk.home(of: record)
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button { chosen = nil } label: { Label(tr("Back to List"), systemImage: "chevron.left") }
                Spacer()
            }
            Text(verbatim: record.title).font(.headline)
            if let compare {
                Picker(tr("Compare"), selection: $whole) {
                    Text(tr("What Restoring Would Change")).tag(false)
                    Text(tr("Full Text")).tag(true)
                }.pickerStyle(.segmented).labelsHidden()
                if !whole { Differences(compare: compare, height: nil) }
            }
            if loading { ProgressView() }
            else if whole || compare == nil {
                ScrollView {
                    Text(verbatim: text.isEmpty ? tr("(Empty note)") : text).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            Spacer(minLength: 0)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 14) { actions(record, text) }
                VStack(spacing: 10) { actions(record, text) }
            }
            .frame(maxWidth: .infinity)
            .disabled(desk.busy || loading)
        }
        .padding()
        .frame(maxHeight: .infinity, alignment: .top)
        .task(id: record.id) {
            loading = true
            whole = false
            now = nil
            compare = nil
            // Without the note itself, only its text is shown.
            if let note = try? await desk.core.get(Note.self, "read", ["path": path]) {
                let found = try? await desk.core.get(ConflictComparison.self, "compare", ["before": note.text, "after": text])
                guard !Task.isCancelled else { return }
                now = note
                compare = found
            }
            if !Task.isCancelled { loading = false }
        }
    }

    @ViewBuilder private func actions(_ record: Version, _ text: String) -> some View {
        Button(tr("Save as Another Note")) { desk.recover(text, draft: record.isDraft ? record.id : nil) }
        MainButton(tr("Return to This Version")) {
            if let now { desk.returnTo(record, instead: now) }
        }
        .disabled(now == nil || now?.text == text)
    }
}
