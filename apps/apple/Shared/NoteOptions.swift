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

struct NoteOptionsView: View {
    @ObservedObject var desk: Desk
    @State private var original: NoteOptions?
    @State private var options = NoteOptions()
    @State private var loading = true

    var body: some View {
        Form {
            if loading {
                ProgressView()
            } else if original != nil {
                LabeledContent(tr("Vault"), value: desk.core.name)
                Section(tr("Daily Notes")) {
                    choose(tr("Folder"), value: $options.dailyFolder, empty: tr("Vault Root"))
                    Picker(tr("Date Format"), selection: $options.dateFormat) {
                        ForEach(NoteOptions.formats, id: \.self) { Text(verbatim: $0).tag($0) }
                    }
                    choose(tr("Template"), value: $options.dailyTemplate, empty: tr("None"), notes: true)
                }
                Section(tr("Templates")) {
                    choose(tr("Template Folder"), value: $options.templateFolder, empty: tr("Automatic"))
                }
            } else {
                Button(tr("Retry")) { desk.problem = ""; loading = true }
            }
        }
        .formStyle(.grouped)
        .disabled(desk.busy)
        // Every choice applies at once.
        .onChange(of: options) { _, next in if let original, original != next { save(next, instead: original) } }
        .task(id: loading) {
            guard loading else { return }
            do {
                let saved = try await desk.core.get(NoteOptions.self, "noteOptions")
                try Task.checkCancellation()
                original = saved
                options = saved
            } catch {
                guard !Task.isCancelled else { return }
                desk.problem = error.localizedDescription
            }
            loading = false
        }
    }

    private func choose(_ title: String, value: Binding<String>, empty: String, notes: Bool = false) -> some View {
        NavigationLink {
            NotePathPicker(desk: desk, selection: value, empty: empty, notes: notes)
                .navigationTitle(title)
        } label: {
            LabeledContent(title) {
                Text(verbatim: value.wrappedValue.isEmpty ? empty : value.wrappedValue)
                    .lineLimit(1).truncationMode(.middle)
            }
        }
    }

    private func save(_ next: NoteOptions, instead before: NoteOptions) {
        let target = desk.core
        original = next
        desk.perform {
            do { try await next.save(to: target) }
            catch {
                original = before
                options = before
                throw error
            }
        }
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
        let matches = query.isEmpty ? paths : paths.filter { $0.localizedCaseInsensitiveContains(query) }
        List {
            if query.isEmpty { row("") }
            ForEach(matches, id: \.self) { row($0) }
        }
        .overlay {
            if matches.isEmpty && desk.indexing { ProgressView() }
            else if matches.isEmpty && !query.isEmpty { Text(tr("No results")).foregroundStyle(.secondary) }
        }
        .searchable(text: $query, prompt: Text(tr("Search")))
    }

    private func row(_ path: String) -> some View {
        Button {
            selection = path
            dismiss()
        } label: {
            HStack {
                Text(verbatim: path.isEmpty ? empty : path).lineLimit(2).truncationMode(.middle)
                Spacer()
                if selection == path { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selection == path ? .isSelected : [])
    }
}
