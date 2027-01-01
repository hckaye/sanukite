import SwiftUI

private func sizeLabel(_ bytes: Int64) -> String {
    bytes < 1000 ? "\(bytes) B" : ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
}

private extension SyncStatus.Item {
    var summary: String {
        // A file that sync leaves out comes with an explanation from the core.
        if let note { return note }
        let action = ["create": tr("New"), "update": tr("Update"), "delete": tr("Delete"), "download": tr("Download")]
        let state = ["pending": tr("Waiting to Send"), "conflict": tr("Conflict"), "draft": tr("Draft")]
        return [state[reason] ?? reason, action[operation] ?? operation, sizeLabel(bytes)].joined(separator: " · ")
    }
}

struct SyncControls: View {
    @ObservedObject var desk: Desk
    #if os(iOS)
    @ObservedObject var background = BackgroundSync.shared
    #endif
    let id: UUID
    @State private var details: SyncStatus?
    @State private var deletion = false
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
    var body: some View {
        Section(tr("Sync Destination")) {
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
            #if os(iOS)
            if BackgroundSync.localName(desk.core) != nil &&
                (desk.syncPhase == .active || background.isEnabled(desk.core)) {
                Toggle(tr("Background Sync"), isOn: Binding(
                    get: { background.isEnabled(desk.core) },
                    set: { value in
                        guard desk.syncID == id, !value || desk.syncPhase == .active else { return }
                        background.setEnabled(value, for: desk.core)
                    }))
                if background.isEnabled(desk.core) && background.unavailable {
                    Text(tr("Background App Refresh is unavailable.")).font(.footnote)
                }
            }
            #endif
            if desk.syncPhase == .active {
                Button(tr("Sync Now")) { desk.sync(asked: true) }.disabled(desk.busy)
                if desk.provider == "official" { HistoryCleanupButton(desk: desk, id: id) }
            }
            // The last state stays while a sync has it read again, with the lists and questions that are open.
            if let details {
                LabeledContent(tr("Waiting to Send"), value: tr("{0}", details.pending))
                if details.conflicts > 0 {
                    Button(tr("Review Conflicts ({0})", details.conflicts)) { desk.conflicts() }.disabled(desk.busy)
                }
                if let missing = details.missing, missing > 0 {
                    Button(tr("Delete missing files ({0})…", missing), role: .destructive) { deletion = true }
                        .disabled(desk.busy)
                        .alert(tr("Delete missing files ({0})…", missing), isPresented: $deletion) {
                            Button(tr("Delete"), role: .destructive) { desk.deleteMissing(missing, id: id) }
                            Button(tr("Cancel"), role: .cancel) {}
                        } message: {
                            Text(tr("These files are no longer in this folder. Delete them from the sync destination and your other devices as well? This device keeps the last versions in its history."))
                        }
                }
                if let items = details.items, !items.isEmpty {
                    let total = details.total ?? items.count
                    DisclosureGroup(tr("Pending Files ({0})", total)) {
                        ForEach(items.indices, id: \.self) { index in
                            let item = items[index]
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: VaultEntry(file: item.path).shown).textSelection(.enabled)
                                Text(item.summary).font(.caption).foregroundStyle(.muted)
                            }
                        }
                        if total > items.count { Text(tr("Showing first {0}", items.count)).font(.footnote) }
                    }
                }
                if let outside = details.outside, outside.total > 0 {
                    DisclosureGroup(outside.title) {
                        Text(outside.about).font(.footnote)
                        Text(verbatim: outside.summary)
                        ForEach(outside.items.indices, id: \.self) { index in
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: outside.items[index].path).textSelection(.enabled)
                                Text(outside.items[index].note).font(.caption).foregroundStyle(.muted)
                            }
                        }
                        if outside.total > outside.items.count {
                            Text(tr("Showing first {0}", outside.items.count)).font(.footnote)
                        }
                    }
                }
            } else if loading {
                ProgressView(tr("Checking status…"))
            } else {
                Text(tr("Cannot get sync status."))
            }
            Button(tr("Refresh Status")) { refresh += 1 }.disabled(loading || desk.busy)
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
                Button(tr("Update Credentials")) { desk.refreshCredential() }.disabled(desk.busy)
            }
            Button(tr("Disconnect"), role: .destructive) { confirm = true }
                .disabled(desk.busy || details == nil)
                .alert(tr("Disconnect this device?"), isPresented: $confirm, presenting: details) { status in
                    Button(tr("Disconnect Device"), role: .destructive) {
                        if desk.syncID == id { desk.unlink(pending: status.pending) }
                    }
                    Button(tr("Cancel"), role: .cancel) {}
                } message: { status in
                    let notice = desk.provider == "official"
                        ? tr("Cancel automatic renewal separately. Server data is deleted 30 days after expiration.")
                        : desk.provider.isEmpty ? tr("Revoke device access on the server separately.") : ""
                    Text(tr("Pending changes ({0}) will not be sent. Local notes and attachments will remain.", status.pending) + (notice.isEmpty ? "" : "\n" + notice))
                }
        }
    }
}

private struct HistoryCleanupButton: View {
    @ObservedObject var desk: Desk
    let id: UUID
    @State private var preview: HistoryCleanup?
    @State private var result = ""

    var body: some View {
        Button(tr("Delete Old Versions…"), role: .destructive) { run() }
            .disabled(desk.busy)
            .alert(tr("Delete old versions from “{0}”?", desk.core.name),
                   isPresented: Binding(get: { preview != nil }, set: { if !$0 { preview = nil } }),
                   presenting: preview) { approved in
                Button(tr("Cancel"), role: .cancel) {}
                Button(tr("Delete"), role: .destructive) { run(approved) }
            } message: { approved in
                Text(tr("Older versions ({0}) · {1}", approved.count, sizeLabel(approved.bytes)) + "\n" +
                     tr("Only previous versions in this vault on Sanukite Sync will be deleted. Current files and local history will remain. This cannot be undone."))
            }
        if !result.isEmpty { Text(result).font(.footnote) }
    }

    private func run(_ approved: HistoryCleanup? = nil) {
        let session = desk.panelSession
        result = ""
        desk.perform {
            guard session == desk.panelSession else { return }
            let response = try await desk.syncHistoryCleanup(id: id, confirmed: approved)
            guard session == desk.panelSession, desk.syncID == id else { return }
            if approved != nil { result = tr("Deleted versions ({0}) · {1}", response.count, sizeLabel(response.bytes)) }
            else if response.count == 0 { result = tr("No old versions to delete.") }
            else { preview = response }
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
                case .open: Text(tr("Download files from the sync destination."))
                case .merge: Text(tr("Merge both folders, keeping files found only on one side."))
                }
                LabeledContent(tr("This Device"), value: tr("{0} · {1}", preview.localCount, sizeLabel(preview.localBytes)))
                LabeledContent(tr("Sync Destination"), value: tr("{0} · {1}", preview.remoteCount, sizeLabel(preview.remoteBytes)))
                if desk.provider == "official" {
                    Text(tr("The size at the sync destination includes encryption and deletion records."))
                        .font(.footnote).foregroundStyle(.muted)
                }
                if preview.overlap > 0 {
                    Text(tr("Matching names: {0}. Conflicting versions will be held for review.", preview.overlap))
                    ForEach(preview.samples, id: \.self) { path in
                        Text(verbatim: VaultEntry(file: path).shown).font(.caption).textSelection(.enabled)
                    }
                }
                MainButton(tr("Start Sync")) { desk.approveSync(preview, id: id) }
                    .disabled(desk.busy || preview.token.isEmpty)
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
