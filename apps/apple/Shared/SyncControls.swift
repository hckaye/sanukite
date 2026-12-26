import SwiftUI

private func sizeLabel(_ bytes: Int64) -> String {
    bytes < 1000 ? "\(bytes) B" : ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
}

private extension SyncStatus.Item {
    var summary: String {
        let action = ["create": tr("New"), "update": tr("Update"), "delete": tr("Delete"), "download": tr("Download")]
        let state = ["pending": tr("Pending"), "conflict": tr("Conflict"), "draft": tr("Draft")]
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
    private var location: String {
        guard desk.provider == "official", desk.destination.hasPrefix("Vault ") else { return desk.destination }
        return tr("Vault {0}", String(desk.destination.dropFirst("Vault ".count)))
    }
    private var blocked: Bool { desk.busy || desk.syncing }
    var body: some View {
        Section(tr("Location")) {
            Text(service).font(.headline)
            if !desk.destination.isEmpty {
                Text(verbatim: location).font(.subheadline).textSelection(.enabled)
            }
        }
        if desk.syncPhase == .review {
            FirstSync(desk: desk, id: id)
        } else if desk.syncPhase == .missingKey {
            Text(tr("Credentials missing. Disconnect and reconnect this device."))
        }
        Section(tr("Sync Status")) {
            if desk.syncPhase == .active {
                Button(tr("Sync Now")) { desk.sync() }.disabled(blocked)
            }
            if loading { ProgressView(tr("Checking status…")) }
            else if let details {
                LabeledContent(tr("Pending"), value: tr("{0}", details.pending))
                if details.conflicts > 0 {
                    Button(tr("Review Conflicts ({0})", details.conflicts)) { desk.conflicts() }.disabled(blocked)
                }
                if let items = details.items, !items.isEmpty {
                    let total = details.total ?? items.count
                    DisclosureGroup(tr("Pending Files ({0})", total)) {
                        ForEach(items.indices, id: \.self) { index in
                            let item = items[index]
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: item.path).textSelection(.enabled)
                                Text(item.summary).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        if total > items.count { Text(tr("Showing first {0}", items.count)).font(.footnote) }
                    }
                }
            } else {
                Text(tr("Cannot get sync status."))
            }
            Button(tr("Refresh Status")) { refresh += 1 }.disabled(loading || blocked)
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
        Section(tr("Connection")) {
            if !desk.provider.isEmpty && desk.provider != "official" && desk.syncPhase != .missingKey {
                Button(tr("Update Credentials")) { desk.refreshCredential() }.disabled(blocked)
            }
            Button(tr("Disconnect"), role: .destructive) { confirm = true }
                .disabled(blocked || loading || details == nil)
                .alert(tr("Disconnect this device?"), isPresented: $confirm, presenting: details) { status in
                    Button(tr("Disconnect Device"), role: .destructive) {
                        if desk.syncID == id { desk.unlink(pending: status.pending) }
                    }
                    Button(tr("Cancel"), role: .cancel) {}
                } message: { status in
                    let notice = desk.provider == "official"
                        ? tr("\nCancel automatic renewal separately. Server data is deleted 30 days after expiration.")
                        : desk.provider.isEmpty ? tr("\nRevoke device access on the server separately.") : ""
                    Text(tr("Pending changes ({0}) will not be sent. Local notes and attachments will remain.", status.pending) + notice)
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
        Section(tr("Review Sync")) {
            if loading {
                ProgressView(tr("Calculating size…"))
            } else if let preview {
                switch preview.action {
                case .create: Text(tr("Upload local files."))
                case .open: Text(tr("Download remote files."))
                case .merge: Text(tr("Merge both folders, keeping files found only on one side."))
                }
                LabeledContent(tr("This Device"), value: tr("{0} · {1}", preview.localCount, sizeLabel(preview.localBytes)))
                LabeledContent(tr("Location"), value: tr("{0} · {1}", preview.remoteCount, sizeLabel(preview.remoteBytes)))
                if desk.provider == "official" {
                    Text(tr("Remote size includes encryption and deletion records."))
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if preview.overlap > 0 {
                    Text(tr("Matching names: {0}. Conflicting versions will be held for review.", preview.overlap))
                    ForEach(preview.samples, id: \.self) { path in
                        Text(verbatim: path).font(.caption).textSelection(.enabled)
                    }
                }
                Button(tr("Start Sync")) { desk.approveSync(preview, id: id) }
                    .buttonStyle(.borderedProminent).disabled(desk.busy || preview.token.isEmpty)
            } else {
                Text(tr("Cannot load the file list. Check your connection."))
            }
            if !loading { Button(tr("Refresh Preview")) { request += 1 }.disabled(desk.busy) }
            Button(tr("Later"), role: .cancel) { desk.panel = nil }.disabled(desk.busy)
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
