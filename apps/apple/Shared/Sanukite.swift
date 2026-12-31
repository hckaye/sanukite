import SwiftUI
import QuickLook
import UniformTypeIdentifiers
#if os(iOS)
import UIKit
import VisionKit
#endif

@main
struct SanukiteApp: App {
    #if os(iOS)
    @UIApplicationDelegateAdaptor(SyncAppDelegate.self) private var delegate
    #else
    @NSApplicationDelegateAdaptor(QuitDelegate.self) private var delegate
    #endif
    @StateObject private var preferences = EditorPreferences()
    var body: some Scene {
        WindowGroup(id: "notes") {
            Workspace()
                .environmentObject(preferences)
                .environment(\.locale, preferences.locale)
                .preferredColorScheme(preferences.theme.scheme)
                #if os(macOS)
                .frame(minWidth: 760, minHeight: 480)
                #endif
        }
        .commands { WorkspaceCommands(preferences: preferences) }
        #if os(macOS)
        Settings {
            EditorSettings()
                .environmentObject(preferences)
                .environment(\.locale, preferences.locale)
                .preferredColorScheme(preferences.theme.scheme)
                .frame(width: 490, height: 570)
        }
        #endif
    }
}

private struct DeskKey: FocusedValueKey { typealias Value = Desk }
private struct SidebarKey: FocusedValueKey { typealias Value = Binding<NavigationSplitViewVisibility> }
extension FocusedValues {
    var desk: Desk? {
        get { self[DeskKey.self] }
        set { self[DeskKey.self] = newValue }
    }
    var sidebarVisibility: Binding<NavigationSplitViewVisibility>? {
        get { self[SidebarKey.self] }
        set { self[SidebarKey.self] = newValue }
    }
}

// Menus on macOS and the hardware-keyboard shortcuts on iPad. Each window publishes
// its own Desk, so a command reaches the focused window only. The Desk is passed as
// a plain value: its frequent updates while typing must not rebuild the menus.
struct WorkspaceCommands: Commands {
    @ObservedObject var preferences: EditorPreferences
    @FocusedValue(\.desk) private var desk: Desk?
    @FocusedBinding(\.sidebarVisibility) private var sidebar: NavigationSplitViewVisibility?
    @Environment(\.supportsMultipleWindows) private var supportsMultipleWindows
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        // ⌘N creates a note, as on the other desktop clients, in place of a new window.
        CommandGroup(replacing: .newItem) {
            Group {
                Button(tr("New Note")) { desk?.go() }.keyboardShortcut("n")
                if supportsMultipleWindows {
                    Button(tr("New Window")) { openWindow(id: "notes") }
                        .keyboardShortcut("n", modifiers: [.command, .shift])
                }
                Button(tr("Open Note")) { show(.library) }.keyboardShortcut("o")
                Button(tr("Save")) {
                    if desk?.panel == .app { desk?.saveSource() } else { desk?.checkpoint() }
                }.keyboardShortcut("s")
                Button(tr("Export as PDF…")) { desk?.exportPdf() }
            }.disabled(desk == nil)
        }
        CommandGroup(before: .sidebar) {
            Group {
                Button(tr("Live Preview")) { desk?.switchMode(.live) }.keyboardShortcut("1")
                Button(tr("Source Mode")) { desk?.switchMode(.source) }.keyboardShortcut("2")
                Button(tr("Reading View")) { desk?.switchMode(.read) }.keyboardShortcut("3")
            }.disabled(desk == nil)
            // iPadOS has this command and its shortcut in the menu of every split view, and
            // ends an app that adds the shortcut a second time.
            #if os(macOS)
            Button(tr("Toggle Sidebar")) { toggleSidebar() }
                .keyboardShortcut("s", modifiers: [.control, .command]).disabled(sidebar == nil)
            Button(tr("Split Preview")) { desk?.togglePreview() }
                .keyboardShortcut("e", modifiers: [.command, .shift]).disabled(desk == nil)
            #endif
            Button(tr("Focus Mode")) { desk?.focusMode.toggle() }
                .keyboardShortcut("f", modifiers: [.command, .control, .shift]).disabled(sidebar == nil)
            Divider()
            // The editor of the iPad has the keys of these itself: its system may use them in a menu.
            #if os(macOS)
            Group {
                Button(tr("Larger Text")) { preferences.resizeText(1, telling: desk) }.keyboardShortcut("+")
                Button(tr("Smaller Text")) { preferences.resizeText(-1, telling: desk) }.keyboardShortcut("-")
                Button(tr("Default Text Size")) { preferences.resizeText(0, telling: desk) }.keyboardShortcut("0")
                Divider()
            }
            #endif
        }
        CommandGroup(after: .pasteboard) {
            Group {
                Divider()
                Button(tr("Find in Note")) { desk?.find() }
                    #if os(macOS)
                    .keyboardShortcut("f")
                    #endif
                Button(tr("Replace")) { desk?.find(replace: true) }
                    #if os(macOS)
                    .keyboardShortcut("f", modifiers: [.command, .option])
                    #endif
                Button(tr("Search Vault")) { desk?.searchVault() }
                    .keyboardShortcut("f", modifiers: [.command, .shift])
            }.disabled(desk == nil)
        }
        #if os(macOS)
        CommandGroup(replacing: .textFormatting) {
            FormatItems(desk: desk, keys: true)
        }
        #endif
        CommandMenu(tr("Note")) {
            Group {
                Button(tr("New Tab")) { desk?.go() }.keyboardShortcut("t")
                Button(tr("Close Tab")) {
                    if let desk { desk.closeTab(desk.note.path) }
                }.keyboardShortcut("w", modifiers: [.command, .option])
                Button(tr("Next Tab")) { desk?.cycleTab(1) }
                    .keyboardShortcut(.tab, modifiers: .control)
                Button(tr("Previous Tab")) { desk?.cycleTab(-1) }
                    .keyboardShortcut(.tab, modifiers: [.control, .shift])
                Divider()
            }.disabled(desk == nil)
            Group {
                Button(tr("Open Today’s Note")) { desk?.openDailyNote() }
                Button(Panel.bookmarks.title) { show(.bookmarks) }
                Button(Panel.templates.title) { show(.templates) }.disabled(desk?.mode == .read)
                Button(Panel.tags.title) { show(.tags) }
                Button(Panel.graph.title) { show(.graph) }
                Button(Panel.properties.title) { show(.properties) }
                Divider()
            }.disabled(desk == nil)
            Group {
                Button(tr("Back")) { desk?.back() }.keyboardShortcut("[")
                Button(tr("Insert Link")) { desk?.insertLink() }.keyboardShortcut("k")
                Button(tr("Toggle Task or Follow Link")) { desk?.toggleOrFollow() }
                    #if os(macOS)
                    .keyboardShortcut(.return)
                    #endif
                Button(tr("Insert Task")) { desk?.format("tasks") }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                Divider()
                Button(tr("Commands")) { show(.commands) }.keyboardShortcut("p")
                Button(Panel.changes.title) { show(.changes) }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                Button(tr("Sync")) { desk?.syncNow() }.keyboardShortcut("r")
            }.disabled(desk == nil)
            Group {
                Button(tr("Indent")) { desk?.format("indent") }
                Button(tr("Outdent")) { desk?.format("outdent") }
            }.disabled(desk == nil)
        }
    }
    // A busy sheet disables its own buttons. A key equivalent must not replace it either.
    @MainActor private func show(_ panel: Panel) {
        guard let desk, !desk.busy else { return }
        desk.present(panel)
    }
    #if os(macOS)
    @MainActor private func toggleSidebar() {
        let hidden = desk?.focusMode == true || sidebar == NavigationSplitViewVisibility.detailOnly
        desk?.focusMode = false
        sidebar = hidden ? NavigationSplitViewVisibility.all : NavigationSplitViewVisibility.detailOnly
    }
    #endif
}

struct Workspace: View {
    @StateObject private var desk = Desk()
    @Environment(\.scenePhase) private var phase
    @EnvironmentObject private var preferences: EditorPreferences
    @SceneStorage("workspace.sidebarHidden") private var sidebarHidden: Bool?
    @SceneStorage("workspace.inspector") private var inspector = false
    #if os(macOS)
    @SceneStorage("workspace.splitPreview") private var splitPreview = false
    @StateObject private var assistant = AssistantPanel()
    #else
    @StateObject private var store = Store()
    @Environment(\.horizontalSizeClass) private var size
    #endif

    private var compact: Bool {
        #if os(iOS)
        size == .compact
        #else
        false
        #endif
    }
    // A compact window has no sidebar column to toggle.
    private var sidebar: Binding<NavigationSplitViewVisibility>? { compact ? nil : visibleSidebar }
    private var visibleSidebar: Binding<NavigationSplitViewVisibility> {
        Binding(get: {
            if desk.focusMode { return .detailOnly }
            guard let sidebarHidden else { return .automatic }
            return sidebarHidden ? .detailOnly : .all
        }, set: { value in
            if !desk.focusMode && !compact { sidebarHidden = value == .automatic ? nil : value == .detailOnly }
        })
    }
    private var visibleInspector: Binding<Bool> {
        Binding(get: { inspector && !desk.focusMode }, set: { value in
            if !desk.focusMode && !compact { inspector = value }
        })
    }

    var body: some View {
        Group {
            if compact {
                NavigationStack { paper }
            } else {
                NavigationSplitView(columnVisibility: visibleSidebar) {
                    VStack(alignment: .leading) {
                        Button { desk.present(.vault) } label: {
                            HStack {
                                Image(systemName: "square.stack.3d.up.fill").foregroundStyle(.teal)
                                Text(desk.core.name).font(.headline).lineLimit(1)
                                Image(systemName: "chevron.down").font(.caption)
                            }
                        }
                        .buttonStyle(.plain)
                        .padding()
                        .modifier(FolderDrop(desk: desk, folder: ""))
                        Library(desk: desk)
                    }
                    .navigationSplitViewColumnWidth(min: 210, ideal: 265, max: 420)
                } detail: {
                    paper.inspector(isPresented: visibleInspector) {
                        Outline(desk: desk).inspectorColumnWidth(min: 190, ideal: 250, max: 360)
                    }
                }
            }
        }
        .tint(.teal)
        #if os(macOS)
        .onAppear {
            desk.splitPreview = splitPreview
            QuitDelegate.desks.add(desk)
        }
        .onDisappear { Task { await desk.keepBeforeClosing() } }
        .onChange(of: desk.splitPreview) { _, value in splitPreview = value }
        #else
        .onChange(of: compact) { _, narrow in if narrow { desk.focusMode = false } }
        .modifier(QuickEntryGate(desk: desk))
        #endif
        .focusedSceneValue(\.desk, desk)
        .focusedSceneValue(\.sidebarVisibility, sidebar)
        .modifier(NewLinkPrompt(desk: desk, inPanel: false))
        .modifier(DeletionPrompt(desk: desk, inPanel: false))
        // An open panel presents the preview itself. Only the frontmost surface may present.
        .quickLookPreview(Binding(get: { desk.panel == nil ? desk.quickLook : nil },
                                  set: { if $0 == nil { desk.closeQuickLook() } }))
        .sheet(isPresented: Binding(get: { desk.panel != nil }, set: { if !$0 { desk.panel = nil } }),
               onDismiss: {
                   #if os(macOS)
                   if assistant.waitingForSheet { assistant.configure() }
                   #endif
                   if let replace = desk.pendingFind {
                       desk.pendingFind = nil
                       desk.find(replace: replace)
                   }
               }) {
            Panels(desk: desk)
                #if os(iOS)
                .environmentObject(store)
                #else
                .frame(minWidth: desk.panel == .app ? 760 : 500, minHeight: desk.panel == .app ? 560 : 440)
                #endif
        }
        .onChange(of: phase) { _, mode in
            #if os(iOS)
            if mode == .background { BackgroundSync.shared.schedule() }
            if mode == .active {
                BackgroundSync.shared.stop()
                if !desk.ready { Task { await desk.start() } }
            }
            #endif
            guard desk.ready else { return }
            if mode == .active {
                desk.checkSource()
                desk.resumeSync()
                if desk.core.selectedFolder { desk.refreshLibrary() }
            } else {
                desk.editor?.capture()
                // Another app in front does not end the first line of a new note.
                desk.checkpoint(finished: mode == .background)
            }
        }
        .onChange(of: preferences.language) { _, _ in desk.objectWillChange.send() }
        .task(id: desk.embedRequest) { await desk.loadEmbeds() }
        .task {
            #if os(iOS)
            BackgroundSync.shared.track(desk)
            guard UIApplication.shared.applicationState != .background else { return }
            #endif
            await desk.start()
        }
        .task(id: phase == .active && desk.ready) {
            guard phase == .active, desk.ready else { return }
            #if os(iOS)
            await Task.yield()
            guard !Task.isCancelled else { return }
            store.start()
            #endif
            await desk.cloud.start(core: desk.core)
        }
        .task(id: phase == .active && desk.canWatch ? desk.syncID : nil) {
            if phase == .active && desk.canWatch { await desk.watch() }
        }
    }

    private var paper: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Button { desk.present(.vault) } label: {
                    Image(systemName: "square.stack.3d.up").frame(minWidth: 30, minHeight: 38)
                }.accessibilityLabel(tr("Vaults"))
                VStack(alignment: .leading, spacing: 3) {
                    Text(desk.note.path.isEmpty ? "Sanukite" :
                        desk.note.version.isEmpty ? tr("New Note") : desk.note.path)
                        .font(.headline).lineLimit(1).truncationMode(.middle)
                    if desk.status != "New Note" {
                        Text(tr(desk.status)).font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if !compact {
                    Menu { FormatItems(desk: desk) } label: {
                        Image(systemName: "textformat").frame(minWidth: 40, minHeight: 40)
                    }
                    .fixedSize()
                    #if os(macOS)
                    .menuStyle(.borderlessButton)
                    #endif
                    .disabled(!desk.editable)
                    .accessibilityLabel(tr("Format")).help(tr("Format"))
                    #if os(macOS)
                    icon("rectangle.split.2x1", tr("Split Preview")) { desk.togglePreview() }
                    #endif
                    icon(desk.focusMode ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                         tr("Focus Mode")) { desk.focusMode.toggle() }
                }
                Button(tr(desk.connection)) { desk.present(.sync) }.font(.footnote)
                Button { desk.present(.commands) } label: {
                    Image(systemName: "ellipsis.circle").frame(minWidth: 36, minHeight: 40)
                }.accessibilityLabel(tr("Open Commands"))
            }
            .buttonStyle(.plain)
            .padding(.horizontal, 16)
            .padding(.vertical, 7)
            Divider()
            if !desk.focusMode && desk.visibleTabs.count > 1 {
                NoteTabs(desk: desk)
                Divider()
            }
            #if os(macOS)
            VSplitView {
                HSplitView {
                    noteBody.frame(minWidth: 190)
                    if desk.splitPreview && !desk.focusMode {
                        Editor(desk: desk, preview: true, reading: desk.reading).frame(minWidth: 190)
                            .modifier(FitTables(desk: desk))
                    }
                }.frame(minHeight: 180)
                if assistant.root == desk.core.root {
                    Assistant(core: desk.core, desk: desk, panel: assistant)
                        .frame(height: desk.focusMode ? 0 : nil)
                        .clipped().accessibilityHidden(desk.focusMode)
                        .allowsHitTesting(!desk.focusMode)
                }
            }
            .onChange(of: desk.core.root) { _, root in
                if assistant.root != root { assistant.close() }
            }
            .onChange(of: desk.ready, initial: true) { _, ready in
                if ready { assistant.attach(desk, to: preferences) }
            }
            #else
            noteBody
            #endif
            if desk.panel == nil { Notices(desk: desk) }
            Divider()
            HStack {
                icon("chevron.left", tr("Back")) { desk.back() }
                Spacer()
                icon("magnifyingglass", tr("Search")) { desk.present(.library) }
                Spacer()
                Button { desk.go() } label: {
                    Image(systemName: "plus").font(.headline).foregroundStyle(.white)
                        .frame(width: 42, height: 36).background(Color.teal, in: Capsule())
                }.accessibilityLabel(tr("New Note"))
                Spacer()
                icon("list.bullet.indent", tr("Outline and Links")) {
                    if compact { desk.present(.outline) } else { inspector = desk.focusMode || !inspector }
                    desk.focusMode = false
                }
                Spacer()
                #if os(macOS)
                icon("bubble.left.and.bubble.right", tr("AI Panel")) {
                    if assistant.root == nil { assistant.root = desk.core.root }
                    else if !desk.focusMode { assistant.close() }
                    desk.focusMode = false
                }
                Spacer()
                #endif
                #if os(macOS)
                SettingsLink {
                    Image(systemName: "gearshape").frame(minWidth: 40, minHeight: 40)
                }
                .accessibilityLabel(tr("Settings")).help(tr("Settings"))
                #else
                icon("gearshape", tr("Settings")) { desk.present(.settings) }
                #endif
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .buttonStyle(.plain)
            .background(.bar)
        }
        #if os(iOS)
        .toolbar {
            ToolbarItemGroup(placement: .keyboard) {
                if desk.panel == nil && desk.editable && desk.editorFocused {
                    Button("[[") { desk.insertLink() }.accessibilityLabel(tr("Insert Link"))
                    Spacer()
                    Menu {
                        FormatItems(desk: desk)
                        Divider()
                        Button(tr("Search Vault")) { desk.searchVault() }
                    } label: {
                        Image(systemName: "textformat")
                    }.accessibilityLabel(tr("Format"))
                    Spacer()
                    Group {
                        Button { desk.format("tasks") } label: { Image(systemName: "checklist") }
                            .accessibilityLabel(tr("Task"))
                        Spacer()
                        Button { desk.format("outdent") } label: { Image(systemName: "decrease.indent") }
                            .accessibilityLabel(tr("Outdent"))
                        Spacer()
                        Button { desk.format("indent") } label: { Image(systemName: "increase.indent") }
                            .accessibilityLabel(tr("Indent"))
                    }
                    Spacer()
                    Button { desk.editor?.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                        .accessibilityLabel(tr("Undo"))
                    Spacer()
                    Button { desk.editor?.redo() } label: { Image(systemName: "arrow.uturn.forward") }
                        .accessibilityLabel(tr("Redo"))
                }
            }
        }
        #endif
    }
    private var noteBody: some View {
        let reading = desk.mode == .read ? desk.reading : nil
        return Editor(desk: desk)
            .modifier(LinkDrop(desk: desk))
            .modifier(FitTables(desk: desk))
            .opacity(reading == nil ? 1 : 0)
            .accessibilityHidden(reading != nil)
            .allowsHitTesting(reading == nil)
            .overlay {
                if let reading { Editor(desk: desk, reading: reading) }
                else { LinkSuggestions(desk: desk) }
            }
    }

    private func icon(_ image: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: image).frame(minWidth: 40, minHeight: 40) }
            .accessibilityLabel(label).help(label)
    }
}

struct Outline: View {
    @ObservedObject var desk: Desk
    var body: some View {
        List {
            Section(tr("Outline")) {
                if desk.structure.headings.isEmpty { hint(tr("The headings of this note appear here.")) }
                ForEach(desk.structure.headings, id: \.start) { heading in
                    Button(heading.title) { desk.jump(heading.start) }
                }
            }
            if !desk.choices.isEmpty {
                Section(tr("Select Destination")) {
                    ForEach(desk.choices, id: \.self) { path in Button(path) { desk.chooseLink(path) } }
                }
            }
            Section(tr("Links")) {
                if desk.structure.links.isEmpty && desk.structure.web.isEmpty {
                    hint(tr("Links that you write in this note appear here."))
                }
                ForEach(Array(Set(desk.structure.links.map(\.target))).sorted(), id: \.self) { link in
                    Button(link) { desk.resolve(link) }
                }
                ForEach(Array(Set(desk.structure.web.map(\.address))).sorted(), id: \.self) { address in
                    Button(address) { desk.open(WebLink(address: address, start: 0, end: 0)) }
                }
            }
            Section(tr("Backlinks ({0})", desk.incoming.notes)) {
                if desk.incoming.notes == 0 { hint(tr("Notes that link to this one appear here.")) }
                ForEach(desk.incoming.byNote) { note in
                    Button(note.path) { desk.go(note.path) }
                    ForEach(note.sentences, id: \.matchStart) { sentence in
                        Button { desk.go(sentence.path, matching: sentence.hit) } label: {
                            (Text(verbatim: sentence.lead) + Text(verbatim: sentence.name).bold()
                                + Text(verbatim: sentence.tail))
                                .font(.callout).lineLimit(4).padding(.leading, 12)
                                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                if desk.incoming.next != nil { Button(tr("Show more")) { desk.moreIncoming() } }
                if !desk.note.version.isEmpty {
                    UnlinkedMentions(desk: desk).id(desk.textGeneration)
                }
            }
        }
    }
    private func hint(_ text: String) -> some View { Text(text).font(.callout).foregroundStyle(.secondary) }
}

private struct NewLinkPrompt: ViewModifier {
    @ObservedObject var desk: Desk
    let inPanel: Bool
    func body(content: Content) -> some View {
        let path = (desk.panel != nil) == inPanel ? desk.missingLink : nil
        let presented = Binding(get: { path != nil }, set: { shown in
            if !shown, path == desk.missingLink { desk.missingLink = nil }
        })
        content.alert(tr("Create note “{0}”?", path ?? ""), isPresented: presented, presenting: path) { name in
            Button(tr("Create")) { desk.createLinkedNote(name) }
            Button(tr("Cancel"), role: .cancel) {}
        }
    }
}

private struct DeletionPrompt: ViewModifier {
    @ObservedObject var desk: Desk
    let inPanel: Bool
    func body(content: Content) -> some View {
        let request = (desk.panel != nil) == inPanel ? desk.deletion : nil
        let presented = Binding(get: { request != nil }, set: { shown in
            if !shown, request?.id == desk.deletion?.id { desk.deletion = nil }
        })
        let untitled = request?.entry.kind == .note && request?.version.isEmpty == true
        let title = untitled ? tr("Delete this note?") : tr("Delete “{0}”?", request?.entry.path ?? "")
        content.alert(title, isPresented: presented, presenting: request) { item in
            Button(tr("Cancel"), role: .cancel) {}
            Button(tr("Delete"), role: .destructive) { desk.remove(item) }
        } message: { item in
            if item.entry.kind == .folder {
                Text(tr("Only empty folders can be deleted."))
            } else if !item.version.isEmpty && (desk.linked || desk.core.external) {
                Text(tr("This note will also be deleted on synced devices."))
            }
        }
    }
}

/// What the file panel of the system is asked for.
enum FileChoice: Equatable { case vault(osSync: Bool), export, attachment, plugin }

struct Panels: View {
    @ObservedObject var desk: Desk
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var supportsMultipleWindows
    #if os(iOS)
    @EnvironmentObject private var store: Store
    #endif
    @State private var name = ""
    @State private var choosing = false
    @State private var choice = FileChoice.vault(osSync: true)
    @State private var pluginChosen: ((Result<URL, Error>) -> Void)?

    var body: some View {
        NavigationStack {
            VStack {
                if let panel = desk.panel {
                    content(panel).navigationTitle(panel.title)
                }
                if desk.busy { ProgressView() }
                Notices(desk: desk)
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button(tr("Close")) { desk.closePanel() }.disabled(desk.busy) }
            }
        }
        .quickLookPreview(Binding(get: { desk.panel != nil ? desk.quickLook : nil },
                                  set: { if $0 == nil { desk.closeQuickLook() } }))
        .modifier(NewLinkPrompt(desk: desk, inPanel: true))
        .modifier(DeletionPrompt(desk: desk, inPanel: true))
        // One file panel serves every request of this sheet. When the sheet attached one for
        // the folder of a Vault, one for an attachment and one for the folder of an
        // extension, only the one for the attachment opened.
        .fileImporter(isPresented: $choosing, allowedContentTypes: choice == .attachment ? [.data] : [.folder]) { result in
            if choice == .plugin {
                pluginChosen?(result)
                pluginChosen = nil
                return
            }
            switch result {
            case .success(let url):
                switch choice {
                case .vault(let osSync): desk.choose(url, osSync: osSync)
                case .export: desk.export(url)
                case .attachment: desk.attach(url)
                case .plugin: break
                }
            case .failure(let error): desk.problem = error.localizedDescription
            }
        }
    }
    private func choose(_ wanted: FileChoice) {
        choice = wanted
        choosing = true
    }
    @ViewBuilder private func content(_ panel: Panel) -> some View {
        switch panel {
        case .settings: EditorSettings(desk: desk)
        case .library: Library(desk: desk)
        case .tags: TagBrowser(desk: desk)
        case .graph: GraphView(desk: desk)
        case .properties: PropertyListView(desk: desk)
        case .pdf:
            if let pdf = desk.pdf { PdfReady(desk: desk, pdf: pdf) } else { ProgressView(tr("Exporting…")).padding(40) }
        case .noteOptions: NoteOptionsView(desk: desk).id(desk.panelSession)
        case .bookmarks, .templates: NotePicker(desk: desk, panel: panel)
        case .outline: Outline(desk: desk)
        case .sync: Connection(desk: desk).id(desk.syncID)
        case .vault:
            Form {
                Section(tr("Vaults")) {
                    VaultList(desk: desk)
                    Button(tr("Open Scratchpad")) { desk.openScratch() }
                }
                Section(tr("New Vault")) {
                    TextField(tr("Vault Name"), text: $name)
                    Button(tr("Create")) { desk.local(name) }.disabled(name.isEmpty || desk.localVaults.contains(name))
                }
                Section(tr("Folder")) {
                    if desk.canReconnect {
                        Button(tr("Reconnect Folder")) { desk.reconnect() }
                    }
                    if desk.core.selectedFolder && desk.dirty {
                        Button(tr("Save Changes to Scratchpad")) { desk.saveLocally() }
                    }
                    #if os(macOS)
                    Button(tr("Open Folder…")) { choose(.vault(osSync: false)) }
                    Button(tr("Open a System-Synced Folder…")) { choose(.vault(osSync: true)) }
                    #else
                    Button(tr("Open Folder…")) { choose(.vault(osSync: true)) }
                    #endif
                    Button(tr("Export Vault…")) { choose(.export) }
                    Button(tr("HTML Apps and Sources")) { desk.listSources() }
                }
                Section(desk.core.name) {
                    Button(tr("Daily Notes and Templates")) { desk.present(.noteOptions) }
                    Button(tr("Sync Settings")) { desk.panel = .sync }
                    if supportsMultipleWindows {
                        Button(tr("New Window")) { desk.panel = nil; openWindow(id: "notes") }
                    }
                }
                #if os(iOS)
                Sponsor(store: store, cloud: desk.cloud)
                #endif
            }.formStyle(.grouped)
        case .commands:
            CommandPalette(desk: desk, attach: { choose(.attachment) }) { chosen in
                pluginChosen = chosen
                choose(.plugin)
            }.id(desk.panelSession)
        case .commandList:
            if let list = desk.commandList {
                List {
                    Section(tr("Source Plugin")) {
                        Text(verbatim: list.source).font(.caption).textSelection(.enabled)
                    }
                    Section(tr("Results ({0})", list.items.count)) {
                        if list.items.isEmpty { Text(tr("No matches in selection.")) }
                        ForEach(list.items.indices, id: \.self) { index in
                            let item = list.items[index]
                            VStack(alignment: .leading, spacing: 4) {
                                Text(verbatim: item.title).font(.body.weight(.medium))
                                if let description = item.description, !description.isEmpty {
                                    Text(verbatim: description).font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            .textSelection(.enabled)
                        }
                    }
                }
            }
        case .changes:
            ProposalReview(desk: desk, single: nil)
        case .sources: SourceList(desk: desk)
        case .app: HtmlApp(desk: desk)
        #if os(macOS)
        case .preview:
            if let proposal = desk.proposal { ProposalReview(desk: desk, single: proposal).id(proposal.id) }
        #else
        case .preview:
            if let proposal = desk.proposal {
                List {
                    Section(tr("Proposed By")) {
                        Text(proposal.source)
                        Text(proposal.path)
                    }
                    Section(tr("Before")) { Text(proposal.before).textSelection(.enabled) }
                    Section(tr("After")) { Text(proposal.after).textSelection(.enabled) }
                    Button(tr("Accept")) { desk.review(true) }
                    Button(tr("Reject")) { desk.review(false) }
                }
            }
        #endif
        case .missing:
            MissingNotes(desk: desk).id(desk.panelSession)
        case .syncHistory:
            SyncHistory(desk: desk, root: desk.core.root, path: desk.note.path, generation: desk.document)
                .id(desk.document)
        case .conflicts, .history:
            List {
                if panel == .history && desk.hasSyncHistory {
                    Button(Panel.syncHistory.title) { desk.panel = .syncHistory }
                }
                if panel == .conflicts && desk.records.count > 1 { KeepAllButton(desk: desk) }
                ForEach(desk.records) { record in
                    Section(record.path ?? desk.note.path) {
                        if panel == .conflicts { Conflict(desk: desk, record: record) }
                        else if let text = record.text {
                            if let until = record.until {
                                Text(tr("Until {0}", Date(timeIntervalSince1970: until).formatted(date: .abbreviated, time: .shortened)))
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                            Text(text).textSelection(.enabled)
                            // Only a draft carries its path. The history of a note is kept.
                            Button(tr("Restore as New Note")) {
                                desk.recover(text, draft: record.path == nil ? nil : record.id)
                            }
                        }
                    }
                }
                if panel == .history && desk.olderThan != nil {
                    Button(tr("Load Older Versions")) { desk.olderHistory() }
                }
            }
        case .ads:
            #if os(iOS)
            Advertising(store: store)
            #else
            EmptyView()
            #endif
        }
    }
}

struct Conflict: View {
    @ObservedObject var desk: Desk
    let record: Version
    @State private var merged = ""
    @State private var pending: String?
    private var decision: String {
        switch pending {
        case "local": return tr("Keep the local version?")
        case "remote": return tr("Keep the remote version?")
        default: return tr("Save the merged version?")
        }
    }
    var body: some View {
        if let compare = record.compare {
            Differences(compare: compare)
            DisclosureGroup(tr("Full Text")) { bodies }
        } else { bodies }
        Button(tr("Keep Both")) { choose("both") }
            .confirmationDialog(decision, isPresented: Binding(
                get: { pending != nil }, set: { if !$0 { pending = nil } }
            ), titleVisibility: .visible, presenting: pending) { choice in
                Button(tr("Apply"), role: .destructive) { choose(choice) }
                Button(tr("Cancel"), role: .cancel) {}
            } message: { choice in
                if (choice == "local" && record.local == nil) || (choice == "remote" && record.remote == nil) {
                    Text(tr("This file will be deleted."))
                } else { Text(tr("The selected version will replace both copies.")) }
            }
        if record.choices?.contains("local") == true {
            Button(tr("Keep Local")) { pending = "local" }
        }
        Button(tr("Keep Remote")) { pending = "remote" }
        if record.choices?.contains("manual") == true {
            TextEditor(text: $merged).frame(minHeight: 120).onAppear { merged = record.local ?? record.remote ?? "" }
                .accessibilityLabel(tr("Merged Text"))
            Button(tr("Save Merge")) { pending = "manual" }
        }
    }
    @ViewBuilder private var bodies: some View {
        Text(tr("This Device")).font(.headline)
        Text(record.local ?? tr("(Deleted)")).textSelection(.enabled)
        Text(tr("Sync Location")).font(.headline)
        Text(record.remote ?? tr("(Deleted)")).textSelection(.enabled)
    }
    private func choose(_ choice: String) { desk.settle(record.id, choice: choice, merged: merged) }
}

/// The marks say which side a line is from, and the colours repeat it.
private struct Differences: View {
    let compare: ConflictComparison
    var body: some View {
        Text(compare.summary).font(.headline)
        if !compare.rows.isEmpty {
            Text(compare.legend).font(.footnote)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(compare.rows.indices, id: \.self) { index in
                        let row = compare.rows[index]
                        Text(verbatim: mark(row.kind) + row.text)
                            .font(row.kind == "gap" ? .footnote : .body)
                            .foregroundStyle(row.kind == "gap" ? .secondary : .primary)
                            .textSelection(.enabled)
                            .padding(.horizontal, 6).padding(.vertical, 1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(colour(row.kind))
                    }
                }
            }
            .frame(maxHeight: 320)
        }
    }
    private func mark(_ kind: String) -> String {
        switch kind {
        case "local": return "− "
        case "remote": return "+ "
        case "gap": return "⋯ "
        default: return "   "
        }
    }
    private func colour(_ kind: String) -> Color {
        switch kind {
        case "local": return .orange.opacity(0.22)
        case "remote": return .blue.opacity(0.2)
        default: return .clear
        }
    }
}

private struct KeepAllButton: View {
    @ObservedObject var desk: Desk
    @State private var asking = false
    var body: some View {
        Button(tr("Keep Both for All ({0})", desk.records.count)) { asking = true }
            .confirmationDialog(tr("Keep Both for All ({0})", desk.records.count), isPresented: $asking, titleVisibility: .visible) {
                Button(tr("Keep Both")) { desk.keepAllConflicts() }
                Button(tr("Cancel"), role: .cancel) {}
            } message: {
                Text(tr("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one."))
            }
    }
}

struct Connection: View {
    @ObservedObject var desk: Desk
    @State private var inspected: (code: String, origin: String)?
    @State private var invalidInvite = false
    private var origin: String? {
        guard let inspected, inspected.code == desk.invite else { return nil }
        return inspected.origin
    }
    private var supportsScanner: Bool {
        #if os(iOS)
        DataScannerViewController.isSupported && DataScannerViewController.isAvailable
        #else
        true
        #endif
    }
    var body: some View {
        Form {
            Section(desk.core.name) {
                Text(tr(desk.connection))
                if desk.linked, let failure = desk.syncFailure { Text(failure).foregroundStyle(.secondary) }
            }
            if desk.core.isScratch {
                if desk.canReconnect { Button(tr("Reconnect Folder")) { desk.reconnect() } }
            } else if desk.core.external {
                Button(tr("Reload from Folder")) { desk.sync(); desk.refreshLibrary() }
                if desk.dirty {
                    Button(tr("Save Changes to Scratchpad")) { desk.saveLocally() }
                }
            } else if desk.syncPhase == .checking {
                ProgressView(tr("Checking connection…"))
            } else if desk.syncPhase == .unavailable {
                Text(tr("Cannot verify connection. Sync paused."))
                Button(tr("Check Again")) { desk.resumeSync() }
            } else if desk.linked {
                SyncControls(desk: desk, id: desk.syncID)
                if desk.provider == "official" { OfficialView(desk: desk, cloud: desk.cloud) }
            } else {
                OfficialView(desk: desk, cloud: desk.cloud)
                if !Providers.enabled.isEmpty { Providers(desk: desk) }
                Section("Sanukite Server") {
                    Text(tr("The server administrator may be able to read synced notes and attachments.")).font(.footnote)
                    SecureField(tr("Invitation Link"), text: $desk.invite)
                        .onChange(of: desk.invite) { _, _ in
                            inspected = nil
                            invalidInvite = false
                            desk.pairingPin = ""
                        }
                        .task(id: desk.invite) {
                            let code = desk.invite
                            guard !code.isEmpty else { return }
                            let server = await desk.core.invitationOrigin(code)
                            guard !Task.isCancelled, desk.invite == code else { return }
                            inspected = server.map { (code: code, origin: $0) }
                            invalidInvite = server == nil
                        }
                    if let origin {
                        Text(tr("Server: {0}", origin)).textSelection(.enabled)
                    } else if invalidInvite {
                        Text(tr("Invalid invitation link.")).foregroundStyle(.red)
                    }
                    SecureField(tr("PIN (if required)"), text: $desk.pairingPin)
                        #if os(iOS)
                        .keyboardType(.numberPad)
                        #endif
                        .disabled(origin == nil)
                        .onDisappear { desk.pairingPin = "" }
                    if supportsScanner {
                        Button(tr("Scan Invitation Code")) { desk.scanner = true }
                            .disabled(desk.busy)
                            .sheet(isPresented: $desk.scanner) {
                                VStack {
                                    InviteScanner(desk: desk)
                                    Button(tr("Cancel"), role: .cancel) { desk.scanner = false }
                                        .keyboardShortcut(.cancelAction)
                                        .padding()
                                }
                            }
                    }
                    Button(tr("Connect")) { desk.pair() }.disabled(origin == nil || desk.busy)
                }
            }
        }.formStyle(.grouped)
    }
}
