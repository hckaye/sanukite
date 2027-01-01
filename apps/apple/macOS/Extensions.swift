import SwiftUI
import UniformTypeIdentifiers

struct Plugin: Identifiable, Codable {
    struct Action: Identifiable, Codable { let id, title: String }
    let id, version, hash: String
    let permissions: [String]
    let commands: [Action]
    static func preference(for core: Core) -> String { "permissions." + core.root.path }
    static func installed(for core: Core) -> [Plugin] {
        guard let data = UserDefaults.standard.data(forKey: preference(for: core)) else { return [] }
        return (try? JSONDecoder().decode([Plugin].self, from: data)) ?? []
    }
    var access: String {
        permissions.contains("selection.propose")
            ? tr("Read selected text and propose changes. Each edit requires approval.")
            : tr("Read selected text and list results only.")
    }
}

/// The plugins that a person allowed for this vault, and the way to allow another one.
struct PluginPanel: View {
    @ObservedObject var desk: Desk
    let chooseFolder: (@escaping (Result<URL, Error>) -> Void) -> Void
    @State private var plugins: [Plugin] = []
    var body: some View {
        Form { Extensions(desk: desk, session: desk.panelSession, plugins: $plugins, chooseFolder: chooseFolder) }
            .formStyle(.grouped)
            .onAppear { plugins = Plugin.installed(for: desk.core) }
    }
}

struct Extensions: View {
    @ObservedObject var desk: Desk
    let session: UUID
    @Binding var plugins: [Plugin]
    /// Opens the file panel of the sheet for a folder, and hands over what was chosen.
    let chooseFolder: (@escaping (Result<URL, Error>) -> Void) -> Void
    @State private var working = false
    @State private var review: (plugin: Plugin, directory: URL)?
    private var current: Bool { desk.panel == .plugins && desk.panelSession == session }
    var body: some View {
        Section {
            ForEach(plugins) { plugin in
                Text(verbatim: plugin.id + "  " + plugin.version).font(.headline)
                Text(plugin.access).font(.footnote).foregroundStyle(.muted)
                ForEach(plugin.commands) { action in
                    Button {
                        if current { desk.command(plugin: plugin.id, action: action.id) }
                    } label: { Text(verbatim: action.title) }
                    .disabled(!desk.canRunCommand)
                }
                Button(tr("Revoke Permission")) { authorize(plugin, directory: nil) }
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
                Text(verbatim: tr("Permissions: {0}", plugin.permissions.joined(separator: ", ")))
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
        let key = Plugin.preference(for: desk.core)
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
}
