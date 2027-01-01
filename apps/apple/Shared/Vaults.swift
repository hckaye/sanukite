import SwiftUI
import UniformTypeIdentifiers

/// A folder outside the app that was open as a vault before.
struct KnownFolder: Codable, Equatable {
    let path: String
    let bookmark: Data
    let osSync: Bool
}

/// One line of the list of vaults.
struct VaultChoice: Identifiable, Equatable {
    let path: String
    /// Nil for a vault inside the app.
    let folder: KnownFolder?
    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    /// Where it is, below the name. The path of a folder says nothing on iPhone and iPad.
    var place: String {
        #if os(macOS)
        return ((path as NSString).deletingLastPathComponent as NSString).abbreviatingWithTildeInPath
        #else
        return folder == nil ? tr("In Sanukite on this device") : tr("In the Files app")
        #endif
    }
}

extension Desk {
    static let foldersKey = "knownFolders", hiddenKey = "hiddenVaults"
    var vaultChoices: [VaultChoice] {
        localVaults.map { VaultChoice(path: Core.local.appendingPathComponent($0).path, folder: nil) }
            + knownFolders.map { VaultChoice(path: $0.path, folder: $0) }
    }
    func isOpen(_ choice: VaultChoice) -> Bool { core.root.path == choice.path }
    /// The folder that was open last, in words. Its bookmark tells nothing while the folder is missing.
    var awaitedFolder: String {
        let bookmark = defaults.data(forKey: "lastFolder")
        let known = defaults.data(forKey: Self.foldersKey).flatMap { try? JSONDecoder().decode([KnownFolder].self, from: $0) } ?? []
        guard let path = known.last(where: { $0.bookmark == bookmark })?.path else {
            return defaults.string(forKey: "vault") ?? tr("Folder")
        }
        #if os(macOS)
        return (path as NSString).abbreviatingWithTildeInPath
        #else
        return (path as NSString).lastPathComponent
        #endif
    }

    /// Reads the list once the note is on the screen, and adds the vault that was just opened.
    func loadVaults(opened bookmark: Data? = nil) {
        let opened = core
        var folders = defaults.data(forKey: Self.foldersKey).flatMap { try? JSONDecoder().decode([KnownFolder].self, from: $0) } ?? []
        var hidden = Set(defaults.stringArray(forKey: Self.hiddenKey) ?? [])
        if let bookmark {
            folders.removeAll { $0.path == opened.root.path }
            folders.append(KnownFolder(path: opened.root.path, bookmark: bookmark, osSync: opened.external))
            defaults.set(try? JSONEncoder().encode(folders), forKey: Self.foldersKey)
        } else if !opened.selectedFolder, hidden.remove(opened.root.lastPathComponent) != nil {
            defaults.set(hidden.sorted(), forKey: Self.hiddenKey)
        }
        knownFolders = folders.sorted { $0.path.localizedStandardCompare($1.path) == .orderedAscending }
        Task {
            localVaults = await Task.detached { [hidden] in
                let known = (try? FileManager.default.contentsOfDirectory(atPath: Core.local.path)) ?? []
                return known.filter { !$0.hasPrefix(".") && !hidden.contains($0) }
                    .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
            }.value
        }
    }
    func openVault(_ choice: VaultChoice) {
        guard !isOpen(choice) else { panel = nil; return }
        if let folder = choice.folder { openFolder(folder) } else { local(choice.name) }
    }
    /// Takes a vault out of the list. Its files stay where they are.
    func removeFromList(_ choice: VaultChoice) {
        guard !isOpen(choice) else { return }
        let folders = defaults.data(forKey: Self.foldersKey), hidden = defaults.stringArray(forKey: Self.hiddenKey) ?? []
        if let folder = choice.folder {
            defaults.set(try? JSONEncoder().encode(knownFolders.filter { $0 != folder }), forKey: Self.foldersKey)
        } else {
            defaults.set(hidden + [choice.name], forKey: Self.hiddenKey)
        }
        loadVaults()
        inform(tr("{0} is no longer in the list. The files stay.", choice.name)) { [weak self] in
            guard let self else { return }
            self.defaults.set(folders, forKey: Self.foldersKey)
            self.defaults.set(hidden, forKey: Self.hiddenKey)
            self.loadVaults()
        }
    }
}

struct VaultList: View {
    @ObservedObject var desk: Desk
    var body: some View {
        ForEach(desk.vaultChoices) { choice in
            let open = desk.isOpen(choice)
            HStack(spacing: 10) {
                Button { desk.openVault(choice) } label: {
                    HStack(spacing: 10) {
                        Image(systemName: "checkmark").opacity(open ? 1 : 0)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: choice.name).oneLine()
                            Text(verbatim: choice.place).font(.caption).foregroundStyle(.muted).oneLine()
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(choice.path)
                .accessibilityLabel(open ? tr("{0}, open now", choice.name) : choice.name)
                .accessibilityValue(choice.place)
                if !open {
                    Button { desk.removeFromList(choice) } label: {
                        Image(systemName: "xmark").font(.caption).frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(tr("Remove from this list. The files stay."))
                    .accessibilityLabel(tr("Remove {0} from the list", choice.name))
                }
            }
            .disabled(desk.busy)
        }
    }
}

/// What an empty vault says and offers first.
struct EmptyVault: View {
    @ObservedObject var desk: Desk
    /// The buttons stand side by side, where they fit.
    var inLine = false
    /// A sheet has a file panel for its own purposes, and a second one would not open there.
    var onSheet = false
    @State private var choosing = false
    var body: some View {
        VStack(spacing: 12) {
            Text(tr("No notes yet. Start writing: the first line becomes the name of the note."))
                .foregroundStyle(.muted).multilineTextAlignment(.center)
            if inLine {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 20) { actions }
                    VStack(spacing: 4) { actions }
                }
            } else { actions }
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
            switch result {
            case .success(let folder):
                if case .vault(let osSync) = FileChoice.folder { desk.choose(folder, osSync: osSync) }
            case .failure(let error): desk.problem = error.localizedDescription
            }
        }
    }
    @ViewBuilder private var actions: some View {
        action(tr("New Note")) { desk.go() }
        action(tr("Open Folder…")) { if onSheet { desk.present(.vault) } else { choosing = true } }
        if !desk.core.external && !desk.core.isScratch && !desk.linked {
            action(tr("Set Up Sync")) { desk.present(.sync) }
        }
    }
    private func action(_ title: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) {
            Text(verbatim: title).lineLimit(1).frame(minHeight: Look.target).contentShape(Rectangle())
        }
        .buttonStyle(.borderless).tint(Color.jade)
    }
}

/// The same on the page, where no sidebar says it. It leaves with the first letter and with the first note.
struct Greeting: View {
    @ObservedObject var desk: Desk
    var body: some View {
        if desk.hasNoNotes && desk.isUntouched && desk.panel == nil && desk.mode != .read {
            EmptyVault(desk: desk, inLine: true)
                .frame(maxWidth: 460)
                .padding(.horizontal, 20).padding(.bottom, 20)
                .disabled(desk.busy)
        }
    }
}

extension Desk {
    /// The list of the vault was read, and there is nothing in it.
    var hasNoNotes: Bool { ready && listed && treeRows.isEmpty }
    /// The open note has no file and no text yet.
    var isUntouched: Bool { note.version.isEmpty && source.isEmpty && !dirty }
}

/// The vaults, the ways to another one, and what belongs to the open one.
struct VaultPanel: View {
    @ObservedObject var desk: Desk
    let choose: (FileChoice) -> Void
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var supportsMultipleWindows
    #if os(iOS)
    @EnvironmentObject private var store: Store
    #endif
    var body: some View {
        Form {
            Section(tr("Vaults")) {
                VaultList(desk: desk)
                Button(tr("Open Scratchpad")) { desk.openScratch() }
            }
            Section(tr("New Vault")) { NewVaultFields(desk: desk) }
            Section(tr("Folder")) {
                if desk.canReconnect {
                    Button(tr("Reconnect Folder")) { desk.reconnect() }
                }
                if desk.core.selectedFolder && desk.dirty {
                    Button(tr("Save Changes to Scratchpad")) { desk.saveLocally() }
                }
                Button(tr("Open Folder…")) { choose(.folder) }
                #if os(macOS)
                Button(tr("Open a System-Synced Folder…")) { choose(.vault(osSync: true)) }
                #endif
                Button(tr("Export Vault…")) { choose(.export) }
                Button(tr("HTML Apps and Source")) { desk.listSources() }
            }
            Section(desk.core.name) {
                Button(tr("Daily Notes and Templates")) { desk.present(.noteOptions) }
                Button(tr("Sync and Conflicts")) { desk.panel = .sync }
                if supportsMultipleWindows {
                    Button(tr("New Window")) { desk.panel = nil; openWindow(id: "notes") }
                }
            }
            #if os(iOS)
            Sponsor(store: store, cloud: desk.cloud)
            #endif
        }.formStyle(.grouped)
    }
}

struct NewVaultFields: View {
    @ObservedObject var desk: Desk
    var autofocus = false
    @State private var name = ""
    @FocusState private var focused: Bool
    private var allowed: Bool { !name.isEmpty && problem == nil && !desk.busy }
    private var problem: String? {
        guard !name.isEmpty else { return nil }
        if desk.localVaults.contains(name) { return tr("That name is already in use.") }
        return name.hasPrefix(".") || name.contains { "/:\\".contains($0) } ? tr("Invalid vault name.") : nil
    }
    var body: some View {
        TextField(tr("Vault Name"), text: $name)
            .focused($focused).autocorrectionDisabled()
            .onSubmit { if allowed { desk.local(name) } }
            .onAppear { if autofocus { focused = true } }
        if let problem { Text(verbatim: problem).font(.callout).foregroundStyle(.warning) }
        Button(tr("Create")) { desk.local(name) }.disabled(!allowed)
    }
}
