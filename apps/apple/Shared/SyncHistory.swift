import SwiftUI

struct MissingNotes: View {
    @ObservedObject var desk: Desk
    @State private var names: [String] = []
    @State private var path: String?
    @State private var preview: Note?
    @State private var loading = true
    var body: some View {
        List {
            Text("この端末に残る版から復元できます。移動先のファイルは残ります。")
            if loading {
                ProgressView("読み込み中")
            } else if let path {
                Section(path) {
                    if let preview, preview.path == path {
                        Button("元の場所に復元") { desk.restoreMissing(preview) }
                        Button("新規メモとして復元") { desk.recover(preview.text) }
                    }
                    Button("一覧に戻る") { self.path = nil }
                }
                if let preview, preview.path == path {
                    let excerpt = preview.text.prefix(4096)
                    Text(verbatim: excerpt.isEmpty ? "（空のノート）" : String(excerpt)).textSelection(.enabled)
                    if excerpt.endIndex != preview.text.endIndex { Text("プレビューは冒頭のみです。").font(.footnote) }
                }
            } else {
                if names.isEmpty && desk.problem.isEmpty { Text("復元できるノートはありません。") }
                ForEach(names, id: \.self) { name in Button(name) { path = name } }
            }
        }
        .disabled(desk.busy)
        .task(id: path) {
            let session = desk.panelSession
            preview = nil
            loading = true
            do {
                if let path {
                    let note = try await desk.core.get(Note.self, "missingNote", ["path": path])
                    guard !Task.isCancelled, session == desk.panelSession else { return }
                    preview = note
                } else {
                    let paths = try await desk.core.get([String].self, "missingNotes")
                    guard !Task.isCancelled, session == desk.panelSession else { return }
                    names = paths
                }
            } catch {
                guard !Task.isCancelled, session == desk.panelSession else { return }
                desk.problem = error.localizedDescription
            }
            loading = false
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
            Section { Text(path).font(.headline) }
            if request != nil {
                ProgressView("履歴を取得中")
                Button("キャンセル", role: .cancel) { desk.panel = nil }
            } else if let failed {
                Text("履歴を取得できません。接続とログイン状態を確認してください。")
                Button("再試行") { request = failed }
                Button("一覧に戻る") { self.failed = nil }
            } else if let preview {
                Section(preview.date) {
                    if let text {
                        Text("元のノートを残して、この版の全文を保存します。")
                        Button("新規メモとして復元") {
                            if selected { desk.recover(text) }
                        }.disabled(desk.busy)
                    } else {
                        Text("この版でノートが削除されました。以前の版を選んでください。")
                    }
                    Button("一覧に戻る") { self.preview = nil; text = nil }
                }
                if let text {
                    let excerpt = text.prefix(4096)
                    Section("プレビュー") {
                        Text(verbatim: text.isEmpty ? "（空のノート）" : String(excerpt)).textSelection(.enabled)
                        if excerpt.endIndex != text.endIndex { Text("プレビューは冒頭のみです。").font(.footnote) }
                    }
                }
            } else {
                if entries.isEmpty && !more { Text("同期された版はありません。") }
                ForEach(entries, id: \.seq) { row in
                    Button {
                        request = .revision(row)
                    } label: {
                        VStack(alignment: .leading) {
                            Text(row.date)
                            let size = ByteCountFormatter.string(fromByteCount: row.size, countStyle: .file)
                            Text("版 \(row.seq)　暗号化後 \(size)").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                if more { Button("以前の版を読み込む") { request = .page(entries.last?.seq ?? 0) } }
            }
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
