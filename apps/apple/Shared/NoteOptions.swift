import SwiftUI

struct NoteOptions: Decodable, Equatable {
    static let formats = ["YYYY-MM-DD", "YYYYMMDD", "YYYY/MM/YYYY-MM-DD", "YYYY年MM月DD日"]
    var dailyFolder = ""
    var dailyTemplate = ""
    var templateFolder = ""
    var dateFormat = NoteOptions.formats[0]

    func save(to core: Core) async throws {
        try await core.run("setNoteOptions", ["dailyFolder": dailyFolder, "dailyTemplate": dailyTemplate,
                           "templateFolder": templateFolder, "dateFormat": dateFormat])
    }
}

/// The options of the open vault. Every choice is kept at once.
@MainActor final class NoteOptionsBook: ObservableObject {
    @Published private(set) var options: NoteOptions?
    @Published private(set) var loading = true
    private var vault: UUID?
    private var core: Core?

    /// Reads them once for each vault.
    func load(_ desk: Desk, again: Bool = false) {
        guard again || vault != desk.syncID else { return }
        let core = desk.core, id = desk.syncID
        vault = id
        self.core = core
        options = nil
        loading = true
        Task {
            do {
                let saved = try await core.get(NoteOptions.self, "noteOptions")
                guard vault == id else { return }
                options = saved
            } catch {
                guard vault == id else { return }
                desk.problem = error.localizedDescription
            }
            loading = false
        }
    }
    func value(_ field: WritableKeyPath<NoteOptions, String>, of desk: Desk) -> Binding<String> {
        Binding(get: { self.options?[keyPath: field] ?? "" }, set: { self.choose($0, for: field, telling: desk) })
    }
    private func choose(_ text: String, for field: WritableKeyPath<NoteOptions, String>, telling desk: Desk) {
        guard let before = options, let core, before[keyPath: field] != text else { return }
        var next = before
        next[keyPath: field] = text
        let chosen = next, id = vault
        options = chosen
        desk.perform {
            do { try await chosen.save(to: core) }
            catch {
                if self.vault == id { self.options = before }
                throw error
            }
        }
    }
}

struct NoteOptionsView: View {
    @ObservedObject var desk: Desk
    @StateObject private var book = NoteOptionsBook()
    var body: some View {
        Form {
            Section(desk.core.name) { NoteOptionRows(desk: desk, book: book) }
        }
        .formStyle(.grouped)
        .disabled(desk.busy)
        .onAppear { book.load(desk) }
    }
}

/// The lines for daily notes and templates, in their panel and in the settings.
struct NoteOptionRows: View {
    @ObservedObject var desk: Desk
    @ObservedObject var book: NoteOptionsBook
    var body: some View {
        if book.options != nil {
            choose("Daily Notes Folder", \.dailyFolder, empty: "Vault Root")
            SettingRow(name: "Date Format", changed: format.wrappedValue != NoteOptions.formats[0],
                       reset: { format.wrappedValue = NoteOptions.formats[0] }) {
                Picker(tr("Date Format"), selection: format) {
                    ForEach(NoteOptions.formats, id: \.self) { Text(verbatim: $0).tag($0) }
                }
            }
            choose("Daily Note Template", \.dailyTemplate, empty: "None", notes: true)
            choose("Templates Folder", \.templateFolder, empty: "Automatic")
        } else if book.loading {
            ProgressView()
        } else {
            Button(tr("Retry")) { desk.problem = ""; book.load(desk, again: true) }
        }
    }
    private var format: Binding<String> { book.value(\.dateFormat, of: desk) }

    private func choose(_ name: String, _ field: WritableKeyPath<NoteOptions, String>, empty: String, notes: Bool = false) -> some View {
        let value = book.value(field, of: desk), path = value.wrappedValue
        let reset = { value.wrappedValue = "" }
        return NavigationLink {
            NotePathPicker(desk: desk, selection: value, empty: tr(empty), notes: notes)
                .navigationTitle(tr(name))
        } label: {
            LabeledContent(tr(name)) {
                HStack(spacing: 6) {
                    if !path.isEmpty { ResetArrow(name: name, reset: reset) }
                    Text(verbatim: path.isEmpty ? tr(empty) : VaultEntry(path: path, kind: notes ? .note : .folder).shown).oneLine()
                }
            }
        }
        // The link is one thing to a screen reader, so the button inside it is an action there.
        .accessibilityAction(named: tr("Reset {0}", tr(name)), reset)
    }
}

private struct NotePathPicker: View {
    @ObservedObject var desk: Desk
    @Binding var selection: String
    let empty: String
    let notes: Bool
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let paths = notes ? desk.tree.rows(collapsed: []).compactMap { $0.kind == .note ? $0.path : nil }
                          : desk.tree.folders
        let matches = query.isEmpty ? paths : paths.filter { shown($0).localizedCaseInsensitiveContains(query) }
        List {
            if query.isEmpty { row("") }
            ForEach(matches, id: \.self) { row($0) }
        }
        .overlay {
            if matches.isEmpty && desk.indexing { ProgressView() }
            else if matches.isEmpty && !query.isEmpty { EmptyLine(tr("No results")) }
        }
        .searchable(text: $query, prompt: Text(tr("Search")))
    }

    private func shown(_ path: String) -> String { VaultEntry(path: path, kind: notes ? .note : .folder).shown }
    private func row(_ path: String) -> some View {
        Button {
            selection = path
            dismiss()
        } label: {
            HStack {
                Text(verbatim: path.isEmpty ? empty : shown(path)).lineLimit(2).truncationMode(.middle)
                Spacer()
                if selection == path { Image(systemName: "checkmark").foregroundStyle(Color.jade) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selection == path ? .isSelected : [])
    }
}
