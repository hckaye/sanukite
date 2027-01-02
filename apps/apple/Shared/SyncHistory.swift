import SwiftUI

struct MissingNotes: View {
    @ObservedObject var desk: Desk
    @State private var names: [String] = []
    @State private var folders: [DeletedFolder] = []
    @State private var path: String?
    @State private var preview: MissingFile?
    @State private var loading = true
    @State private var warning: String?
    var body: some View {
        List {
            if loading {
                ProgressView(tr("Loading…"))
            } else if let path {
                Section(VaultEntry(file: path).shown) {
                    if let preview, preview.path == path {
                        Button(tr("Restore to Original Location")) { desk.restoreMissing(preview) }
                        if let text = preview.text { Button(tr("Restore as New Note")) { desk.recover(text) } }
                        Button(tr("Erase for Good…"), role: .destructive) { ask(path) }
                            .alert(tr("Erase for good?"), isPresented: Binding(
                                get: { warning != nil }, set: { if !$0 { warning = nil } }), presenting: warning) { _ in
                                Button(tr("Erase"), role: .destructive) { erase(preview) }
                                // Return does not erase anything for good.
                                Button(tr("Cancel"), role: .cancel) {}.keyboardShortcut(.defaultAction)
                            } message: { text in Text(text) }
                    }
                    Button(tr("Back to List")) { self.path = nil }
                }
                if let preview, preview.path == path {
                    if let text = preview.text {
                        let excerpt = text.prefix(4096)
                        Text(verbatim: excerpt.isEmpty ? tr("(Empty note)") : String(excerpt)).textSelection(.enabled)
                        if excerpt.endIndex != text.endIndex { Text(tr("Partial preview")).font(.footnote) }
                    } else if let size = preview.size {
                        Text(verbatim: ByteCountFormatter.string(fromByteCount: size, countStyle: .file)).foregroundStyle(.muted)
                    }
                }
            } else {
                // A folder comes back as a whole, so its notes do not stand below it once more.
                ForEach(folders) { folder in line(folder) }
                ForEach(names, id: \.self) { name in Button { path = name } label: { EntryName(name) } }
            }
        }
        .overlay {
            if !loading, path == nil, names.isEmpty, folders.isEmpty, desk.problem.isEmpty {
                EmptyLine(tr("No deleted notes. The notes that you delete can be restored here."))
            }
        }
        .disabled(desk.busy)
        .task(id: path) {
            let session = desk.panelSession
            preview = nil
            loading = true
            do {
                if let path {
                    let note = try await desk.core.get(MissingFile.self, "missingNote", ["path": path])
                    guard !Task.isCancelled, session == desk.panelSession else { return }
                    preview = note
                } else {
                    let paths = try await desk.core.get([String].self, "missingNotes", ["includeAttachments": true])
                    let gone = try await desk.core.get([DeletedFolder].self, "deletedFolders")
                    guard !Task.isCancelled, session == desk.panelSession else { return }
                    names = DeletedFolder.others(paths, besides: gone)
                    folders = gone
                }
            } catch {
                guard !Task.isCancelled, session == desk.panelSession else { return }
                desk.problem = error.localizedDescription
            }
            loading = false
        }
    }
    private func line(_ folder: DeletedFolder) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "folder").foregroundStyle(.muted).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: folder.path).oneLine()
                Text(verbatim: [folder.size, folder.date].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.muted)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            Button(tr("Restore")) { desk.restoreFolder(folder) }
                .buttonStyle(.borderless).accessibilityLabel(tr("Restore “{0}”", folder.path))
        }
    }
    private func ask(_ path: String) {
        let session = desk.panelSession
        desk.perform {
            let notice = try await desk.core.get(EraseNotice.self, "eraseWarning", ["path": path])
            guard session == desk.panelSession, self.path == path else { return }
            warning = notice.warning
        }
    }
    private func erase(_ note: MissingFile) {
        let session = desk.panelSession
        desk.perform {
            let result = try await desk.core.get(Erased.self, "eraseMissing", ["path": note.path, "version": note.version])
            guard session == desk.panelSession else { return }
            path = nil
            if let note = result.note { throw Failure(note) }
        }
    }
}

struct SyncVersion: Decodable, Equatable {
    let seq, created, size: Int64
    var date: String {
        Date(timeIntervalSince1970: Double(created) / 1000).formatted(date: .abbreviated, time: .standard)
    }
}

struct SyncHistory: View {
    private enum Request: Equatable {
        case page(Int64)
        case revision(SyncVersion)
    }
    @ObservedObject var desk: Desk
    let root: URL
    let path: String
    let generation: Int
    @State private var request: Request? = .page(0)
    @State private var failed: Request?
    @State private var entries: [SyncVersion] = []
    @State private var more = true
    @State private var preview: SyncVersion?
    @State private var text: String?

    private var selected: Bool {
        desk.panel == .syncHistory && desk.hasSyncHistory && desk.core.root == root &&
            desk.note.path == path && desk.document == generation
    }
    var body: some View {
        List {
            Section { Text(verbatim: VaultEntry(file: path).shown).font(.headline) }
            if request != nil {
                ProgressView(tr("Loading history…"))
                Button(tr("Cancel"), role: .cancel) { desk.panel = nil }
            } else if let failed {
                Text(tr("Cannot load history."))
                Button(tr("Retry")) { request = failed }
                Button(tr("Back to List")) { self.failed = nil }
            } else if let preview {
                Section(preview.date) {
                    if let text {
                        Button(tr("Restore as New Note")) {
                            if selected { desk.recover(text) }
                        }.disabled(desk.busy)
                    } else {
                        Text(tr("This revision deleted the note."))
                    }
                    Button(tr("Back to List")) { self.preview = nil; text = nil }
                }
                if let text {
                    let excerpt = text.prefix(4096)
                    Section(tr("Preview")) {
                        Text(verbatim: text.isEmpty ? tr("(Empty note)") : String(excerpt)).textSelection(.enabled)
                        if excerpt.endIndex != text.endIndex { Text(tr("Partial preview")).font(.footnote) }
                    }
                }
            } else {
                ForEach(entries, id: \.seq) { row in
                    Button {
                        request = .revision(row)
                    } label: {
                        VStack(alignment: .leading) {
                            Text(row.date)
                            let size = ByteCountFormatter.string(fromByteCount: row.size, countStyle: .file)
                            Text(tr("Version {0} · {1} encrypted", row.seq, size)).font(.caption).foregroundStyle(.muted)
                        }
                    }
                }
                if more { Button(tr("Show Older Versions")) { request = .page(entries.last?.seq ?? 0) } }
            }
        }
        .overlay {
            if request == nil, failed == nil, preview == nil, entries.isEmpty, !more { EmptyLine(tr("No synced versions.")) }
        }
        .task(id: request) { await load() }
    }

    // The task follows the panel lifetime. Never apply a delayed bridge result
    // after dismissal or after the editor has switched to another document.
    @MainActor private func load() async {
        guard let job = request, selected else { return }
        failed = nil
        do {
            switch job {
            case .page(let before):
                let page = try await desk.syncHistory(before: before)
                guard selected, !Task.isCancelled else { return }
                entries.append(contentsOf: page)
                more = page.count == 64
            case .revision(let version):
                let body = try await desk.syncRevision(seq: version.seq)
                guard selected, !Task.isCancelled else { return }
                preview = version
                text = body
            }
        } catch {
            guard selected, !Task.isCancelled else { return }
            failed = job
        }
        request = nil
    }
}
