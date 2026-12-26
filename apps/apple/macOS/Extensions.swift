import SwiftUI
import UniformTypeIdentifiers

private struct Plugin: Identifiable, Codable {
    struct Action: Identifiable, Codable { let id, title: String }
    let id, version, hash: String
    let permissions: [String]
    let commands: [Action]
    var access: String {
        permissions.contains("selection.propose")
            ? tr("Read selected text and propose changes. Each edit requires approval.")
            : tr("Read selected text and list results only.")
    }
}

struct Extensions: View {
    @ObservedObject var desk: Desk
    let session: UUID
    /// Opens the file panel of the sheet for a folder, and hands over what was chosen.
    let chooseFolder: (@escaping (Result<URL, Error>) -> Void) -> Void
    @State private var plugins: [Plugin] = []
    @State private var working = false
    @State private var review: (plugin: Plugin, directory: URL)?
    private var preference: String { "permissions." + desk.core.root.path }
    private var current: Bool { desk.panel == .commands && desk.panelSession == session }
    var body: some View {
        Section(tr("Proposed Changes")) {
            Button(Panel.changes.title) { desk.panel = .changes }
        }
        .onAppear { load() }
        Section(tr("Community Plugins")) {
            ForEach(plugins) { plugin in
                Text(verbatim: plugin.id + "  " + plugin.version).font(.headline)
                Text(plugin.access).font(.footnote).foregroundStyle(.secondary)
                ForEach(plugin.commands) { action in
                    Button {
                        if current { desk.command(plugin: plugin.id, action: action.id) }
                    } label: { Text(verbatim: action.title) }
                    .disabled(!desk.canRunCommand)
                }
                Button(tr("Revoke Access")) { authorize(plugin, directory: nil) }
            }
            Button(tr("Choose Plugin Folder")) {
                chooseFolder { result in
                    update { core in
                        review = nil
                        let directory = try result.get()
                        let plugin = try await core.get(Plugin.self, "install", ["directory": directory.path])
                        if current { review = (plugin, directory) }
                    }
                }
            }
            if let review {
                let plugin = review.plugin
                Text(verbatim: plugin.id + "  " + plugin.version)
                Text(verbatim: tr("Permissions: ") + plugin.permissions.joined(separator: ", "))
                Text(plugin.access)
                Button(tr("Allow This Version")) { authorize(plugin, directory: review.directory) }
            }
        }
        .disabled(working || desk.busy)
    }
    private func update(_ operation: @escaping @MainActor (Core) async throws -> Void) {
        guard current, !working, !desk.busy else { return }
        let core = desk.core
        working = true
        desk.perform {
            defer { working = false }
            guard current else { return }
            do { try await operation(core) }
            catch { if current { throw error } }
        }
    }
    private func authorize(_ plugin: Plugin, directory: URL?) {
        let key = preference
        update { core in
            var saved = plugins.filter { $0.id != plugin.id }
            if let directory {
                try await core.run("grant", ["directory": directory.path, "hash": plugin.hash])
                saved.append(plugin)
            } else {
                try await core.run("revoke", ["id": plugin.id])
            }
            // A completed grant belongs to its original Vault even if its panel was dismissed.
            UserDefaults.standard.set(try JSONEncoder().encode(saved), forKey: key)
            guard current else { return }
            plugins = saved
            review = nil
        }
    }
    private func load() {
        if let data = UserDefaults.standard.data(forKey: preference) {
            plugins = (try? JSONDecoder().decode([Plugin].self, from: data)) ?? []
        }
    }
}
