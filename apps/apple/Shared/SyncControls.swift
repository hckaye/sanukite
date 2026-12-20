import SwiftUI

private func sizeLabel(_ bytes: Int64) -> String {
    bytes < 1000 ? "\(bytes) B" : ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
}

private extension SyncStatus.Item {
    var summary: String {
        let action = ["create": "新規", "update": "更新", "delete": "削除", "download": "受信"]
        let state = ["pending": "送信待ち", "conflict": "競合", "draft": "下書きがあるため保留"]
        return [state[reason] ?? reason, action[operation] ?? operation, sizeLabel(bytes)].joined(separator: " · ")
    }
}

struct SyncControls: View {
    @ObservedObject var desk: Desk
    let id: UUID
    @State private var details: SyncStatus?
    @State private var loading = true
    @State private var refresh = 0
    @State private var confirm = false

    private var service: String {
        if desk.provider.isEmpty { return "Sanukite Server" }
        if desk.provider == "official" { return "Sanukite Sync" }
        return Providers.services[desk.provider] ?? desk.provider
    }
    private var blocked: Bool { desk.busy || desk.syncing }
    var body: some View {
        Section("保存先") {
            Text(service).font(.headline)
            if !desk.destination.isEmpty {
                Text(verbatim: desk.destination).font(.subheadline).textSelection(.enabled)
            }
        }
        if desk.syncPhase == .review {
            FirstSync(desk: desk, id: id)
        } else if desk.syncPhase == .missingKey {
            Text("この端末の認証情報が見つかりません。接続を解除して設定し直してください。")
        }
        Section("同期の状況") {
            if desk.syncPhase == .active {
                Button("今すぐ同期") { desk.sync() }.disabled(blocked)
            }
            if loading { ProgressView("状況を確認中") }
            else if let details {
                LabeledContent("送信待ち", value: "\(details.pending) 件")
                if details.conflicts > 0 {
                    Button("競合 \(details.conflicts) 件を確認") { desk.conflicts() }.disabled(blocked)
                }
                if let items = details.items, !items.isEmpty {
                    let total = details.total ?? items.count
                    DisclosureGroup("保留中のファイル \(total) 件") {
                        ForEach(items.indices, id: \.self) { index in
                            let item = items[index]
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: item.path).textSelection(.enabled)
                                Text(item.summary).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        if total > items.count { Text("先頭の \(items.count) 件を表示しています。").font(.footnote) }
                    }
                }
            } else {
                Text("同期の状況を取得できませんでした。")
            }
            Button("状況を更新") { refresh += 1 }.disabled(loading || blocked)
        }
        .task(id: refresh) {
            loading = true
            let result = try? await desk.syncDetails(id: id)
            guard !Task.isCancelled, desk.syncID == id else { return }
            details = result
            loading = false
        }
        .onChange(of: desk.syncing) { _, running in
            if !running { refresh += 1 }
        }
        Section("接続の管理") {
            if !desk.provider.isEmpty && desk.provider != "official" && desk.syncPhase != .missingKey {
                Button("認証情報を更新") { desk.refreshCredential() }.disabled(blocked)
            }
            if desk.provider.isEmpty { Text("端末の失効はサーバーで行ってください。").font(.footnote) }
            Button("接続を解除", role: .destructive) { confirm = true }
                .disabled(blocked || loading || details == nil)
                .alert("この端末の接続を解除しますか？", isPresented: $confirm, presenting: details) { status in
                    Button("解除する", role: .destructive) {
                        if desk.syncID == id { desk.unlink(pending: status.pending) }
                    }
                    Button("キャンセル", role: .cancel) {}
                } message: { status in
                    let notice = desk.provider == "official"
                        ? "\n自動更新は契約管理から別途停止してください。満了後 30 日でサーバー上の本番データが削除されます。" : ""
                    Text("送信待ち \(status.pending) 件は送信されません。端末のノートと添付は残ります。" + notice)
                }
        }
    }
}

private struct FirstSync: View {
    @ObservedObject var desk: Desk
    let id: UUID
    @State private var request = 0
    @State private var preview: SyncPreview?
    @State private var loading = true

    var body: some View {
        Section("同期する内容を確認") {
            if loading {
                ProgressView("件数と容量を確認中")
            } else if let preview {
                switch preview.action {
                case .create: Text("この端末の内容を空の保存先に送信します。")
                case .open: Text("保存先の内容をこの端末に受信します。")
                case .merge: Text("両方の内容を統合します。初回は片方にだけあるファイルも残します。")
                }
                LabeledContent("この端末", value: "\(preview.localCount) 件 · \(sizeLabel(preview.localBytes))")
                LabeledContent("保存先", value: "\(preview.remoteCount) 件 · \(sizeLabel(preview.remoteBytes))")
                if desk.provider == "official" {
                    Text("保存先の容量は暗号化後の値です。件数と容量には削除記録を含みます。")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if preview.overlap > 0 {
                    Text("同名 \(preview.overlap) 件のうち、内容が異なるものは上書きせず保留します。")
                    ForEach(preview.samples, id: \.self) { path in
                        Text(verbatim: path).font(.caption).textSelection(.enabled)
                    }
                }
                Button("同期を開始") { desk.approveSync(preview, id: id) }
                    .buttonStyle(.borderedProminent).disabled(desk.busy || preview.token.isEmpty)
            } else {
                Text("内容を確認できないため、同期を保留しています。接続と認証情報を確認してください。")
            }
            if !loading { Button("内容を再確認") { request += 1 }.disabled(desk.busy) }
            Button("あとで確認", role: .cancel) { desk.panel = nil }.disabled(desk.busy)
            Text("開始するまでファイルは同期されません。同期画面からいつでも再開できます。")
                .font(.footnote).foregroundStyle(.secondary)
        }
        .task(id: request) {
            loading = true
            let result = try? await desk.syncPreview(id: id)
            guard !Task.isCancelled, desk.syncID == id else { return }
            preview = result
            loading = false
        }
    }
}
