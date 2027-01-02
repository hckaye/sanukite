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
                .tint(Color.jade)
                #if os(macOS)
                .frame(minWidth: 560, minHeight: 400)
                #endif
        }
        #if os(macOS)
        .defaultSize(width: 1100, height: 720)
        .windowToolbarStyle(.unifiedCompact(showsTitle: false))
        #endif
        .commands { WorkspaceCommands(preferences: preferences) }
        #if os(macOS)
        Settings {
            // The lines of a vault are those of the window that was in front.
            NavigationStack { EditorSettings(desk: preferences.front).navigationTitle(tr("Settings")) }
                .environmentObject(preferences)
                .environment(\.locale, preferences.locale)
                .preferredColorScheme(preferences.theme.scheme)
                .tint(Color.jade)
                .frame(width: 540, height: 620)
        }
        #endif
    }
}

private struct DeskKey: FocusedValueKey { typealias Value = Desk }
/// What the page shows, for the marks in the View menu. It changes seldom, unlike the desk.
struct ShownView: Equatable {
    let mode: Editing
    let split: Bool
    var back = false, forward = false
}
private struct ShownViewKey: FocusedValueKey { typealias Value = ShownView }
private struct SidebarKey: FocusedValueKey { typealias Value = Binding<NavigationSplitViewVisibility> }
extension FocusedValues {
    var desk: Desk? {
        get { self[DeskKey.self] }
        set { self[DeskKey.self] = newValue }
    }
    var shownView: ShownView? {
        get { self[ShownViewKey.self] }
        set { self[ShownViewKey.self] = newValue }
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
    @FocusedValue(\.shownView) private var shown: ShownView?
    @FocusedBinding(\.sidebarVisibility) private var sidebar: NavigationSplitViewVisibility?
    @Environment(\.supportsMultipleWindows) private var supportsMultipleWindows
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        // ⌘N creates a note, as on the other desktop clients, in place of a new window.
        CommandGroup(replacing: .newItem) {
            Group {
                item(.newNote).disabled(noWindow)
                if supportsMultipleWindows { item(.newWindow) }
                item(.newFolder).disabled(desk == nil)
                item(.openNote).disabled(noWindow)
                Divider()
            }
            Group {
                item(.save)
                item(.rename)
                item(.move)
                item(.duplicate)
                item(.pdf)
                item(.delete)
            }.disabled(desk == nil)
        }
        CommandGroup(before: .sidebar) {
            Group {
                view(.live, on: shown?.mode == .live)
                view(.source, on: shown?.mode == .source)
                view(.split, on: shown?.split == true)
                view(.read, on: shown?.mode == .read)
                item(.toggleReading)
            }.disabled(desk == nil)
            // iPadOS has this command and its shortcut in the menu of every split view, and
            // ends an app that adds the shortcut a second time.
            #if os(macOS)
            item(.sidebar).disabled(sidebar == nil)
            #endif
            item(.focus).disabled(sidebar == nil)
            Divider()
            // The editor of the iPad has the keys of these itself: its system may use them in a menu.
            #if os(macOS)
            Group {
                item(.larger)
                item(.smaller)
                item(.usualSize)
                Divider()
            }
            #endif
        }
        CommandGroup(after: .pasteboard) {
            Group {
                Divider()
                item(.find)
                #if os(macOS)
                item(.findNext)
                item(.findPrevious)
                #endif
                item(.replace)
                item(.search)
            }.disabled(desk == nil)
        }
        #if os(macOS)
        CommandGroup(replacing: .textFormatting) {
            FormatItems(desk: desk, keys: preferences.styleKeys)
        }
        CommandGroup(replacing: .help) {
            item(.shortcuts).disabled(desk == nil)
            if let manual = Shortcuts.manual { Link(tr("Manual"), destination: manual) }
        }
        #endif
        CommandMenu(tr("Note")) {
            Group {
                item(.newTab)
                item(.closeTab)
                item(.reopenTab)
                item(.nextTab)
                item(.previousTab)
                item(.moveTabLeft)
                item(.moveTabRight)
                item(.openTabs)
                Divider()
            }.disabled(desk == nil)
            Group {
                item(.daily)
                item(.bookmarks)
                item(.templates).disabled(desk?.mode == .read)
                item(.tags)
                item(.graph)
                item(.properties)
                item(.outline)
                Divider()
            }.disabled(desk == nil)
            Group {
                item(.back).disabled(shown?.back != true)
                item(.forward).disabled(shown?.forward != true)
                item(.link)
                item(.toggle)
                item(.task)
                item(.lineUp).disabled(desk?.mode == .read)
                item(.lineDown).disabled(desk?.mode == .read)
                item(.attach)
                Divider()
            }.disabled(desk == nil)
            Group {
                item(.commands)
                item(.changes)
                item(.assistant)
                item(.sync)
                Divider()
            }.disabled(desk == nil)
            Group {
                Button(tr("Indent")) { desk?.format("indent") }
                Button(tr("Outdent")) { desk?.format("outdent") }
            }.disabled(desk == nil)
        }
    }
    @MainActor private func item(_ command: AppCommand) -> some View {
        Button(tr(command.menuName)) { run(command) }.keyboardShortcut(preferences.menuKey(command))
    }
    /// A view with a mark while it is the one on the page.
    @MainActor private func view(_ command: AppCommand, on: Bool) -> some View {
        Toggle(tr(command.menuName), isOn: Binding(get: { on }, set: { _ in run(command) }))
            .keyboardShortcut(preferences.menuKey(command))
    }
    /// Without a window, a Mac opens one for a command that begins something.
    private var noWindow: Bool {
        #if os(macOS)
        return false
        #else
        return desk == nil
        #endif
    }
    @MainActor private func run(_ command: AppCommand) {
        if command == .newWindow {
            openWindow(id: "notes")
            return
        }
        if let desk {
            desk.run(command, preferences)
            return
        }
        #if os(macOS)
        // The settings can be in front of the window of the notes.
        if let last = preferences.front, let window = (last.sourceEditor as? Editor.Coordinator)?.view?.window,
           window.isVisible || window.isMiniaturized {
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
            last.run(command, preferences)
            return
        }
        preferences.waiting = command
        openWindow(id: "notes")
        #endif
    }
}

struct Workspace: View {
    @StateObject private var desk = Desk()
    @Environment(\.scenePhase) private var phase
    @EnvironmentObject private var preferences: EditorPreferences
    @SceneStorage("workspace.sidebarHidden") private var sidebarHidden: Bool?
    @SceneStorage("workspace.inspector") private var inspector = false
    @State private var room = SideRoom()
    #if os(macOS)
    @SceneStorage("workspace.outlineWidth") private var outlineWidth = 250.0
    #else
    @StateObject private var store = Store()
    /// The keyboard of the screen is there, and not only the bar that a real one leaves.
    @State private var keyboard = false
    @Environment(\.horizontalSizeClass) private var size
    @Environment(\.verticalSizeClass) private var height
    #endif
    /// The keyboard on the screen leaves only a few lines of a low window for the text.
    private var low: Bool {
        #if os(iOS)
        desk.editorFocused && !RealKeys.ready && (height == .compact || (room.window.height > 0 && room.window.height < 480))
        #else
        false
        #endif
    }

    private var compact: Bool {
        #if os(iOS)
        size == .compact
        #else
        false
        #endif
    }
    // A compact window has no sidebar column to toggle.
    private var sidebar: Binding<NavigationSplitViewVisibility>? { compact ? nil : visibleSidebar }
    // An iPad puts the sidebar over the text by itself where the window is upright, and here a narrow window of a Mac
    // does the same. It closes again there, so the choice for a wide window stays.
    private var sidebarCovers: Bool {
        #if os(iOS)
        room.isUpright || room.isSlim
        #else
        room.isSlim
        #endif
    }
    private var showsSidebar: Bool {
        !compact && !desk.focusMode && (sidebarCovers ? desk.cover == .sidebar : sidebarHidden != true)
    }
    private var outlineCovers: Bool {
        room.outlineCovers(besideSidebar: !sidebarCovers && sidebarHidden != true)
    }
    private var visibleSidebar: Binding<NavigationSplitViewVisibility> {
        Binding(get: {
            if desk.focusMode { return .detailOnly }
            #if os(macOS)
            // There it is no column of the window, but lies over the text.
            if sidebarCovers { return .detailOnly }
            #else
            if sidebarCovers { return desk.cover == .sidebar ? .all : .detailOnly }
            #endif
            guard let sidebarHidden else { return .automatic }
            return sidebarHidden ? .detailOnly : .all
        }, set: { value in
            guard !desk.focusMode && !compact else { return }
            if sidebarCovers {
                let cover = value == .detailOnly ? nil : SidePart.sidebar
                if desk.cover != cover { desk.cover = cover }
            } else { sidebarHidden = value == .automatic ? nil : value == .detailOnly }
        })
    }
    private var visibleInspector: Binding<Bool> {
        Binding(get: { inspector && !desk.focusMode && !outlineCovers }, set: { value in
            if !desk.focusMode && !compact && !outlineCovers { inspector = value }
        })
    }
    private func turnOutline() {
        if compact { desk.present(.outline) }
        else if outlineCovers { desk.cover = desk.cover == .outline ? nil : .outline }
        else { inspector = desk.focusMode || !inspector }
        if desk.focusMode { desk.focusMode = false }
    }

    var body: some View {
        Group {
            if compact {
                NavigationStack { paper }
            } else {
                #if os(macOS)
                Exactly { columns }
                #else
                columns
                #endif
            }
        }
        .background {
            // The keyboard does not make the window lower.
            Color.clear.modifier(Measured { if room.window != $0 { room.window = $0 } }).ignoresSafeArea()
        }
        .onChange(of: outlineCovers) { _, covers in if !covers, desk.cover == .outline { desk.cover = nil } }
        .onChange(of: sidebarCovers) { _, covers in if !covers, desk.cover == .sidebar { desk.cover = nil } }
        .modifier(WindowState(desk: desk, wide: !compact, sidebar: sidebar))
        #if os(iOS)
        .modifier(QuickEntryGate(desk: desk))
        .background { ChangedKeys(desk: desk) }
        #endif
        .focusedSceneValue(\.desk, desk)
        .focusedSceneValue(\.shownView, ShownView(mode: desk.mode, split: desk.splitPreview && desk.wide && !desk.focusMode,
                                                      back: !desk.stack.isEmpty, forward: !desk.ahead.isEmpty))
        .focusedSceneValue(\.sidebarVisibility, sidebar)
        .modifier(NewLinkPrompt(desk: desk, inPanel: false))
        .modifier(DeletionPrompt(desk: desk, inPanel: false))
        // An open panel presents the preview itself. Only the frontmost surface may present.
        .quickLookPreview(Binding(get: { desk.panel == nil ? desk.quickLook : nil },
                                  set: { if $0 == nil { desk.closeQuickLook() } }))
        .sheet(isPresented: Binding(get: { desk.panel != nil }, set: { if !$0 { desk.panel = nil } }),
               onDismiss: { desk.panelClosed() }) {
            Panels(desk: desk)
                #if os(iOS)
                .environmentObject(store)
                #else
                .frame(minWidth: desk.panel == .app ? 760 : desk.panel == .graph ? 640 : 500,
                       minHeight: desk.panel == .app || desk.panel == .graph ? 560 : 440)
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
                desk.pageReturned()
                desk.checkSource()
                desk.resumeSync()
                if desk.core.selectedFolder { desk.refreshLibrary() }
            } else {
                desk.editor?.capture()
                desk.keepSource()
                if mode == .background { desk.pageLeft() }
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
        .task(id: listens ? desk.syncID : nil) { if listens { await desk.listen() } }
        .task(id: phase == .active && desk.canWatch ? desk.syncID : nil) {
            if phase == .active && desk.canWatch { await desk.watch() }
        }
        .task(id: syncs ? desk.syncID : nil) { if syncs { await desk.keepSyncing() } }
    }

    private var columns: some View {
        NavigationSplitView(columnVisibility: visibleSidebar) {
            sidebarContent
                .modifier(EscapeToText(desk: desk))
                .modifier(Measured { if $0.width > 100, room.sidebar != $0.width { room.sidebar = $0.width } })
                .navigationSplitViewColumnWidth(min: SideRoom.narrowestSidebar, ideal: SideRoom.usualSidebar, max: room.widestSidebar)
                #if os(macOS)
                .background { SidebarHold(widest: room.widestSidebar) }
                // The header has the button for it, also while the sidebar is away.
                .toolbar(removing: .sidebarToggle)
                #endif
        } detail: {
            #if os(macOS)
            Exactly {
                HStack(spacing: 0) {
                    paper
                    if visibleInspector.wrappedValue {
                        DragEdge(upright: true, size: CGFloat(outlineWidth), range: 190...room.widestOutline(besideSidebar: !sidebarCovers && sidebarHidden != true)) {
                            outlineWidth = Double($0)
                        }
                        Outline(desk: desk)
                            .modifier(EscapeToText(desk: desk))
                            .modifier(Measured { if $0.width > 100, room.outline != $0.width { room.outline = $0.width } })
                            .frame(width: CGFloat(outlineWidth))
                    }
                }
            }
            .overlay { covers }
            .navigationTitle(desk.note.path.isEmpty ? "Sanukite" : desk.tabTitle(desk.note.path))
            #else
            paper
                .overlay { covers }
                .inspector(isPresented: visibleInspector) {
                    Outline(desk: desk)
                        .modifier(EscapeToText(desk: desk))
                        .modifier(Measured { if $0.width > 100, room.outline != $0.width { room.outline = $0.width } })
                        .inspectorColumnWidth(min: 190, ideal: 250, max: 360)
                }
            #endif
        }
    }
    private var sidebarContent: some View {
        VStack(alignment: .leading) {
            Button { desk.present(.vault) } label: {
                HStack {
                    Image(systemName: "square.stack.3d.up.fill").foregroundStyle(.jade)
                    Text(desk.core.name).font(.headline).lineLimit(1)
                    Image(systemName: "chevron.down").font(.caption)
                }
            }
            .buttonStyle(.plain)
            .padding()
            .modifier(FolderDrop(desk: desk, folder: ""))
            Library(desk: desk)
        }
    }
    @ViewBuilder private var covers: some View {
        if desk.cover == .outline { CoverPanel(desk: desk, width: 280) { Outline(desk: desk) } }
        #if os(macOS)
        if desk.cover == .sidebar && sidebarCovers { CoverPanel(desk: desk, width: 280, edge: .leading) { sidebarContent } }
        #endif
    }

    private var syncs: Bool { phase == .active && desk.syncPhase == .active }

    /// Whether other programs are listened to. A Mac shows windows that are not in front.
    private var listens: Bool {
        #if os(iOS)
        phase == .active && desk.ready
        #else
        desk.ready
        #endif
    }

    /// The header has the button for the sidebar. That of an iPad has one itself, which leaves with it.
    private var offersSidebar: Bool {
        #if os(iOS)
        !compact && !desk.focusMode && !showsSidebar
        #else
        true
        #endif
    }
    #if os(iOS)
    /// The bar of the system above the header is empty. A window of an iPad that does not fill the screen has its
    /// own buttons there.
    private var hidesBar: Bool {
        if compact { return true }
        guard let screen = (desk.sourceEditor as? Editor.Coordinator)?.view?.window?.screen.bounds else { return false }
        return room.window.width >= screen.width && room.window.height >= screen.height
    }
    #endif

    private var paper: some View {
        VStack(spacing: 0) {
            PaperHeader(desk: desk, compact: compact, offersSidebar: offersSidebar, low: low).environment(\.barHeight, low ? 34 : Look.bar)
            Divider()
            if !low && !desk.focusMode && desk.visibleTabs.count > 1 {
                NoteTabs(desk: desk)
                Divider()
            }
            PaperStage(desk: desk, assistant: desk.assistant, compact: compact, showsSidebar: showsSidebar)
            if desk.panel == nil && !desk.problem.isEmpty { Notice(desk: desk) }
            foot
        }
        // Also behind the keyboard and the search bar of the system above it.
        .background { Color.page.ignoresSafeArea() }
        #if os(iOS)
        .modifier(KeyboardWatch(open: $keyboard))
        .toolbar(hidesBar ? .hidden : .automatic, for: .navigationBar)
        #endif
    }
    /// The bar below the text. While somebody writes on the screen, an iPhone or iPad has the formats there, also in
    /// a low window, which has no room for the other buttons. The search of the system takes the same place.
    @ViewBuilder private var foot: some View {
        #if os(iOS)
        if keyboard && desk.editorFocused && desk.editable && desk.panel == nil && preferences.writing.showsTools && !desk.finding {
            Divider()
            WritingRow(desk: desk)
        } else if !desk.finding && !low {
            Divider()
            PaperBar(desk: desk, compact: compact, outline: turnOutline)
        }
        #else
        Divider()
        PaperBar(desk: desk, compact: compact, outline: turnOutline)
        #endif
    }
}

/// The headings of the note above, and the links below. Each of the two scrolls by itself, so that a long outline
/// leaves the links in reach.
struct Outline: View {
    @ObservedObject var desk: Desk
    var body: some View {
        GeometryReader { area in
            VStack(alignment: .leading, spacing: 0) {
                HeadingList(desk: desk, part: desk.part, most: area.size.height / 2)
                #if os(macOS)
                Divider()
                #endif
                links
            }
        }
        #if os(macOS)
        .scrollContentBackground(.hidden)
        .background(Color.panelGround)
        #endif
    }
    private var links: some View {
        List {
            if !desk.choices.isEmpty {
                Section(tr("Choose Link Destination")) {
                    ForEach(desk.choices, id: \.self) { path in
                        Button { desk.chooseLink(path) } label: { EntryName(path) }.buttonStyle(.plain)
                    }
                }
            }
            Section(tr("Links")) {
                if desk.structure.links.isEmpty && desk.structure.web.isEmpty {
                    hint(tr("Links that you write in this note appear here."))
                }
                ForEach(Array(Set(desk.structure.links.map(\.target))).sorted(), id: \.self) { link in
                    line(Markdown.shownTarget(link)) { desk.resolve(link) }
                }
                ForEach(Array(Set(desk.structure.web.map(\.address))).sorted(), id: \.self) { address in
                    line(address) { desk.open(WebLink(address: address, start: 0, end: 0)) }
                }
            }
            Section(tr("Backlinks ({0})", desk.incoming.notes)) {
                if desk.incoming.notes == 0 { hint(tr("Notes that link to this one appear here.")) }
                ForEach(desk.incoming.byNote) { note in
                    let entry = VaultEntry(path: note.path, kind: .note)
                    line(entry.title) { desk.visit(note.path) }.help(entry.hint)
                    ForEach(note.sentences, id: \.matchStart) { sentence in
                        Button { desk.visit(sentence.path, matching: sentence.hit) } label: {
                            FoundWords(lead: sentence.lead, name: sentence.name, tail: sentence.tail)
                                .font(.callout).foregroundStyle(.muted).lineLimit(4).padding(.leading, 12)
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
    private func line(_ words: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) {
            Text(verbatim: words).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
    private func hint(_ text: String) -> some View { Text(text).font(.callout).foregroundStyle(.muted) }
}

/// The heading of the part that is on the screen has the colour of what is active, and stays in sight here. The list
/// looks like that of the links below it, and has a height of its own.
private struct HeadingList: View {
    @ObservedObject var desk: Desk
    @ObservedObject var part: PagePart
    /// The largest height. A short list takes only what it needs.
    let most: CGFloat
    #if os(macOS)
    private let row: CGFloat = 28, title: CGFloat = 34
    #else
    @ScaledMetric private var row: CGFloat = 44
    @ScaledMetric private var title: CGFloat = 74
    #endif

    var body: some View {
        let headings = desk.structure.headings
        ScrollViewReader { proxy in
            List {
                Section(tr("Outline")) {
                    if headings.isEmpty {
                        Text(tr("The headings of this note appear here.")).font(.callout).foregroundStyle(.muted)
                    }
                    ForEach(headings.indices, id: \.self) { index in line(headings[index], active: index == part.heading) }
                }
            }
            .environment(\.defaultMinListRowHeight, row)
            .contentMargins(.top, 0, for: .scrollContent)
            .onChange(of: part.heading, initial: true) { _, index in
                if let index { proxy.scrollTo(index) }
            }
        }
        .frame(height: min(most, title + row * max(1.5, CGFloat(headings.count))))
    }
    private func line(_ heading: Heading, active: Bool) -> some View {
        Button { desk.jump(heading.start) } label: {
            Text(verbatim: heading.shown).fontWeight(active ? .semibold : .regular)
                .foregroundStyle(active ? Color.jade : Color.primary)
                .lineLimit(2).padding(.leading, heading.indent)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .listRowBackground(active ? Color.jade.opacity(0.12) : nil)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

private struct NewLinkPrompt: ViewModifier {
    @ObservedObject var desk: Desk
    let inPanel: Bool
    func body(content: Content) -> some View {
        let path = (desk.panel != nil) == inPanel ? desk.missingLink : nil
        let presented = Binding(get: { path != nil }, set: { shown in
            if !shown, path == desk.missingLink { desk.missingLink = nil }
        })
        content.alert(tr("Create note “{0}”?", path.map { VaultEntry(path: $0, kind: .note).shown } ?? ""), isPresented: presented, presenting: path) { name in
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
        let title = untitled ? tr("Delete this note?") : request?.entry.kind == .attachment ? tr("Delete attachment?")
            : tr("Delete “{0}”?", request?.entry.title ?? "")
        content.alert(title, isPresented: presented, presenting: request) { item in
            Button(tr("Cancel"), role: .cancel) {}
            Button(tr("Delete"), role: .destructive) { desk.remove(item) }.keyboardShortcut(.defaultAction)
        } message: { item in
            if let contents = item.contents {
                if !contents.isEmpty { Text(verbatim: contents.consequences) }
            } else if !item.version.isEmpty {
                // The name of a note is in the title already.
                let name = item.entry.kind == .attachment ? item.entry.path + "\n" : ""
                Text(verbatim: name + item.consequences(synced: desk.linked || desk.core.external))
            }
        }
    }
}

/// What the file panel of the system is asked for.
enum FileChoice: Equatable {
    case vault(osSync: Bool), export, attachment, plugin
    /// A folder that becomes the vault. An iPhone has only the folders of its Files app, which sync by themselves.
    static var folder: FileChoice {
        #if os(macOS)
        return .vault(osSync: false)
        #else
        return .vault(osSync: true)
        #endif
    }
}

struct Panels: View {
    @ObservedObject var desk: Desk
    @EnvironmentObject private var preferences: EditorPreferences
    #if os(iOS)
    @EnvironmentObject private var store: Store
    #endif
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
                if !desk.problem.isEmpty { Notice(desk: desk) }
            }
            .overlay(alignment: .bottom) { PassingNews(desk: desk) }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    // Escape closes the panel, unless the list of the keys waits for one.
                    Button(tr("Close")) { desk.closePanel() }.disabled(desk.busy)
                        .keyboardShortcut(preferences.recordingKey ? nil : KeyboardShortcut.cancelAction)
                }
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
                case .attachment: desk.attach([.file(url)])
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
        case .library: Library(desk: desk, onSheet: true)
        case .tags: TagBrowser(desk: desk)
        case .graph: GraphView(desk: desk)
        case .properties: PropertyListView(desk: desk)
        case .pdf:
            if let pdf = desk.pdf { PdfReady(desk: desk, pdf: pdf) } else { ProgressView(tr("Exporting…")).padding(40) }
        case .shortcuts: ShortcutList()
        case .assistant: Assistant(desk: desk, panel: desk.assistant, onSheet: true)
        case .noteOptions: NoteOptionsView(desk: desk).id(desk.panelSession)
        case .bookmarks, .templates: NotePicker(desk: desk, panel: panel)
        case .outline: Outline(desk: desk)
        case .sync: Connection(desk: desk).id(desk.syncID)
        case .vault: VaultPanel(desk: desk, choose: choose)
        case .newVault: Form { NewVaultFields(desk: desk, autofocus: true) }.formStyle(.grouped)
        case .openTabs: OpenTabs(desk: desk)
        case .mentions: List { UnlinkedMentions(desk: desk, expanded: true) }
        case .about: Form { HelpSection(desk: desk) }.formStyle(.grouped)
        case .plugins:
            #if os(macOS)
            PluginPanel(desk: desk) { chosen in
                pluginChosen = chosen
                choose(.plugin)
            }.id(desk.panelSession)
            #else
            EmptyView()
            #endif
        case .commands:
            CommandPalette(desk: desk, choose: choose).id(desk.panelSession)
        case .commandList:
            if let list = desk.commandList {
                List {
                    Section(tr("Source Plugin")) {
                        Text(verbatim: list.source).font(.caption).textSelection(.enabled)
                    }
                    Section(tr("Results ({0})", list.items.count)) {
                        if list.items.isEmpty { Text(tr("No results in the selection")).foregroundStyle(.muted) }
                        ForEach(list.items.indices, id: \.self) { index in
                            let item = list.items[index]
                            VStack(alignment: .leading, spacing: 4) {
                                Text(verbatim: item.title).font(.body.weight(.medium))
                                if let description = item.description, !description.isEmpty {
                                    Text(verbatim: description).font(.subheadline).foregroundStyle(.muted)
                                }
                            }
                            .textSelection(.enabled)
                        }
                    }
                }
            }
        case .changes:
            ProposalReview(desk: desk, single: nil, history: desk.approvalsFirst)
        case .sources: SourceList(desk: desk)
        case .app: HtmlApp(desk: desk)
        case .preview:
            if let proposal = desk.proposal { ProposalReview(desk: desk, single: proposal).id(proposal.id) }
        case .missing:
            MissingNotes(desk: desk).id(desk.panelSession)
        case .syncHistory:
            SyncHistory(desk: desk, root: desk.core.root, path: desk.note.path, generation: desk.document)
                .id(desk.document)
        case .history: NoteHistory(desk: desk).id(desk.panelSession)
        case .conflicts:
            List {
                if desk.records.count > 1 { KeepAllButton(desk: desk) }
                ForEach(desk.records) { record in
                    Section(VaultEntry(file: record.path ?? desk.note.path).shown) { Conflict(desk: desk, record: record) }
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
    /// What the text for a merge by hand begins with.
    private var beginning: String { record.local ?? record.remote ?? "" }
    private var decision: String {
        switch pending {
        case "local": return tr("Use this device’s version?")
        case "remote": return tr("Use the synced version?")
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
            Button(tr("Use This Device’s")) { pending = "local" }
        }
        Button(tr("Use the Synced One")) { pending = "remote" }
        if record.choices?.contains("manual") == true {
            Text(tr("Merge by Hand")).font(.headline)
            TextEditor(text: $merged).frame(minHeight: 120)
                .onAppear { merged = desk.merges[desk.mergeKey(record)] ?? beginning }
                // It comes back with the conflict, however the panel was closed.
                .onChange(of: merged) { _, text in desk.merges[desk.mergeKey(record)] = text == beginning ? nil : text }
                .accessibilityLabel(tr("Merged Text"))
            Button(tr("Save Merge")) { pending = "manual" }
        }
    }
    @ViewBuilder private var bodies: some View {
        Text(tr("This Device")).font(.headline)
        Text(record.local ?? tr("(Deleted)")).textSelection(.enabled)
        Text(tr("Sync Destination")).font(.headline)
        Text(record.remote ?? tr("(Deleted)")).textSelection(.enabled)
    }
    private func choose(_ choice: String) { desk.settle(record.id, choice: choice, merged: merged) }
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
                if desk.linked, let failure = desk.syncFailure { Text(failure).foregroundStyle(.muted) }
            }
            if desk.core.isScratch {
                if desk.canReconnect { Button(tr("Reconnect Folder")) { desk.reconnect() } }
            } else if desk.core.external {
                Button(tr("Reload from Folder")) { desk.sync(asked: true); desk.refreshLibrary() }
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
                        Text(tr("Invalid invitation link.")).foregroundStyle(.danger)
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
