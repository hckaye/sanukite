import SwiftUI

/// What a window remembers of its views, and what it does when the settings change them.
struct WindowState: ViewModifier {
    @ObservedObject var desk: Desk
    let wide: Bool
    /// Nil in a window that has no room for one.
    let sidebar: Binding<NavigationSplitViewVisibility>?
    @EnvironmentObject private var preferences: EditorPreferences
    @SceneStorage("workspace.splitPreview") private var splitPreview = false
    #if os(macOS)
    @Environment(\.controlActiveState) private var activity
    #endif
    private var sidebarHidden: Bool {
        guard !desk.focusMode, let sidebar else { return true }
        #if os(iOS)
        // Without a choice of the person, an iPad has it beside the text in a wide window only.
        if sidebar.wrappedValue == .automatic, let window = (desk.editor as? Editor.Coordinator)?.view?.window {
            return window.bounds.height > window.bounds.width
        }
        #endif
        return sidebar.wrappedValue == .detailOnly
    }
    private func turnSidebar() {
        guard let sidebar else { return }
        if desk.cover == .sidebar {
            desk.cover = nil
            return
        }
        let hidden = sidebarHidden
        desk.focusMode = false
        sidebar.wrappedValue = hidden ? .all : .detailOnly
    }
    func body(content: Content) -> some View {
        content
            .onChange(of: desk.sidebarTurns) { _, _ in turnSidebar() }
            .onAppear {
                desk.splitPreview = splitPreview
                #if os(macOS)
                QuitDelegate.desks.add(desk)
                #endif
            }
            .onChange(of: desk.splitPreview) { _, value in splitPreview = value }
            .onChange(of: preferences.writing.view) { _, view in desk.begin(in: view) }
            .onChange(of: wide, initial: true) { _, wide in
                if desk.wide != wide { desk.wide = wide }
                if !wide && desk.focusMode { desk.focusMode = false }
            }
            .onChange(of: desk.core.root) { _, _ in desk.assistant.leave() }
            #if os(macOS)
            .onDisappear {
                if preferences.front === desk { preferences.front = nil }
                desk.assistant.leave()
                Task { await desk.keepBeforeClosing() }
            }
            .onChange(of: activity, initial: true) { _, state in
                if state == .key && preferences.front !== desk { preferences.front = desk }
            }
            .onChange(of: desk.ready, initial: true) { _, ready in
                if ready, let command = preferences.waiting {
                    preferences.waiting = nil
                    // The window has a note of its own by now, and the command goes on from it.
                    Task { desk.run(command, preferences) }
                }
                guard ready, preferences.configureOnLaunch else { return }
                preferences.configureOnLaunch = false
                // The panel of the vault before closes first.
                Task { desk.configureAssistant() }
            }
            #endif
    }
}

/// A button of a bar. The letters of a bar stop growing at some size, and a long press then shows
/// the name in large letters, as in the bars of the system.
struct BarButton: View {
    let image: String
    let label: String
    let action: () -> Void
    init(_ image: String, _ label: String, action: @escaping () -> Void) {
        self.image = image
        self.label = label
        self.action = action
    }
    var body: some View {
        Button(action: action) { BarIcon(image: image) }
            .accessibilityLabel(label).help(label)
            .accessibilityShowsLargeContentViewer { Label(label, systemImage: image) }
    }
}

struct BarIcon: View {
    let image: String
    @Environment(\.barHeight) private var height
    var body: some View {
        Image(systemName: image).frame(minWidth: Look.bar, minHeight: height).contentShape(Rectangle())
    }
}

/// The line above the text: where the note is, what became of it, and what can be done with it.
struct PaperHeader: View {
    @ObservedObject var desk: Desk
    let compact: Bool
    /// The button for the sidebar is here, in a window that has one.
    var offersSidebar = false
    /// The window is low and the keyboard is open, so the header has one line.
    var low = false
    @State private var width: CGFloat = 0
    @EnvironmentObject private var preferences: EditorPreferences
    @Environment(\.dynamicTypeSize) private var textSize
    @Environment(\.barHeight) private var height

    var body: some View {
        Group {
            if compact && !low && textSize.isAccessibilitySize {
                // Large letters need the whole width.
                VStack(alignment: .leading, spacing: 2) {
                    title
                    HStack(spacing: 8) { vaults; Spacer(minLength: 0); connection; changes; views; commands }
                }
            } else {
                HStack(spacing: 8) {
                    if offersSidebar { BarButton("sidebar.left", tr("Sidebar")) { desk.turnSidebar() } }
                    vaults
                    title
                    Spacer(minLength: 0)
                    if !compact { tools }
                    connection
                    changes
                    views
                    commands
                }
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, compact ? 8 : 16)
        .padding(.vertical, low ? 0 : 4)
        .modifier(Measured { if width != $0.width { width = $0.width } })
    }

    /// Goes to the reading view, and back to the view that the note was written in.
    private var views: some View {
        BarButton(desk.mode == .read ? "pencil" : "book", desk.otherMode.title) { desk.toggleReading() }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
    private var vaults: some View {
        BarButton("square.stack.3d.up", tr("Vaults")) { desk.present(.vault) }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
    private var commands: some View {
        BarButton("ellipsis.circle", tr("Open Commands")) { desk.present(.commands) }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
    /// Nothing for a vault of this device. The others have a symbol, and its words beside it where there is room.
    @ViewBuilder private var connection: some View {
        if let sign = SyncSign(desk.connection) {
            let words = tr(desk.connection)
            Button { desk.present(.sync) } label: {
                HStack(spacing: 5) {
                    Image(systemName: sign.image)
                    if !compact && width > 760 { Text(words).font(.footnote).fixedSize() }
                }
                .foregroundStyle(sign.asks ? Color.warning : Color.primary)
                .frame(minWidth: Look.bar, minHeight: height).contentShape(Rectangle())
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            .accessibilityLabel(words).help(words)
            .accessibilityShowsLargeContentViewer { Label(words, systemImage: sign.image) }
        }
    }
    @ViewBuilder private var changes: some View {
        if desk.waiting > 0 {
            Button { desk.present(.changes) } label: {
                Label(desk.waiting.formatted(), systemImage: "checklist").labelStyle(.titleAndIcon)
                    .font(.footnote.weight(.semibold)).foregroundStyle(.jade)
                    .frame(minWidth: Look.bar, minHeight: height).contentShape(Rectangle())
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility1)
            .accessibilityLabel(tr("Suggested changes: {0}", desk.waiting)).help(tr("Suggested changes: {0}", desk.waiting))
        }
    }

    private var title: some View {
        let large = textSize.isAccessibilitySize
        return VStack(alignment: .leading, spacing: 3) {
            let named = !desk.note.version.isEmpty
            let entry = VaultEntry(path: desk.note.path, kind: .note)
            let name = Text(verbatim: desk.note.path.isEmpty ? "Sanukite" : named ? entry.title : tr("New Note"))
                .font(.headline).lineLimit(large && !low ? 3 : 1).truncationMode(.middle)
            if named {
                let button = Button { desk.fileAction = .rename(entry) } label: { name.contentShape(Rectangle().inset(by: -8)) }
                    .help(tr("Rename…")).accessibilityHint(tr("Rename…"))
                if large || entry.parent.isEmpty { button } else {
                    // The folder only where both are whole.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            button
                            Text(verbatim: entry.parent).font(.caption).foregroundStyle(.muted).lineLimit(1)
                        }
                        button
                    }
                }
            } else { name }
            if !low { state(large) }
        }
        .sheet(item: $desk.fileAction, onDismiss: { desk.returnFocus() }) { FileActionEditor(desk: desk, action: $0) }
    }
    /// What became of the text comes first, and the count only where it fits too.
    private func state(_ large: Bool) -> some View {
        let saved = desk.status == "New Note" ? nil : tr(desk.status)
        let counts = preferences.writing.showsCounts ? desk.counts.flatMap { $0.characters > 0 ? $0.label : nil } : nil
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                if let saved { Text(verbatim: saved) }
                if let counts { Text(verbatim: counts) }
            }
            if let saved { Text(verbatim: saved) }
        }
        .font(.caption).foregroundStyle(.muted).lineLimit(large ? 3 : 1)
    }

    @ViewBuilder private var tools: some View {
        let room = SideRoom.tools(in: width)
        if preferences.writing.showsTools && desk.mode != .read && room > 0 {
            Menu { FormatItems(desk: desk) } label: { BarIcon(image: "textformat") }
                .fixedSize()
                #if os(macOS)
                .menuStyle(.borderlessButton)
                #endif
                .disabled(!desk.editable)
                .accessibilityLabel(tr("Formatting")).help(tr("Formatting"))
            if room > 1 {
                #if os(macOS)
                BarButton("paperclip", tr("Attach File…")) { desk.chooseAttachment(.file) }.disabled(!desk.editable)
                #else
                Menu { AttachItems(desk: desk) } label: { BarIcon(image: "paperclip") }
                    .disabled(!desk.editable)
                    .accessibilityLabel(tr("Attach"))
                #endif
            }
        }
        if room > 2 {
            BarButton("rectangle.split.2x1", tr("Split View")) { desk.togglePreview() }
                .accessibilityAddTraits(desk.splitPreview && !desk.focusMode ? .isSelected : [])
        }
        // The way out of it stays.
        if room > 3 || desk.focusMode { BarButton(desk.focusMode ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                  tr("Focus Mode")) { desk.focusMode.toggle() } }
    }
}

/// How the sync of a vault stands, as a symbol. Nil for a vault that does not sync, or that is only looked at.
struct SyncSign: Equatable {
    let image: String
    /// Somebody has to do something.
    var asks = false
    init?(_ connection: String) {
        switch connection {
        case "Synced Folder": image = "folder"
        case "Synced": image = "checkmark.circle"
        case "Syncing": image = "arrow.triangle.2.circlepath"
        case "Waiting to Send": image = "arrow.up.circle"
        case "Needs Attention":
            image = "exclamationmark.triangle"
            asks = true
        case "Sign In Again":
            image = "person.crop.circle.badge.exclamationmark"
            asks = true
        default: return nil
        }
    }
}

/// The text, the reading view beside it, and the AI panel below.
struct PaperStage: View {
    @ObservedObject var desk: Desk
    @ObservedObject var assistant: AssistantPanel
    let compact: Bool
    let showsSidebar: Bool
    #if os(macOS)
    /// The reading view beside the text, as a part of the width.
    @SceneStorage("workspace.previewShare") private var share = 0.5
    @SceneStorage("workspace.assistantHeight") private var assistantHeight = 300.0
    #endif
    private var split: Bool { !compact && desk.splitPreview && !desk.focusMode }

    var body: some View {
        #if os(macOS)
        GeometryReader { area in
            let whole = max(1, area.size.width)
            let beside = min(max(190, whole * CGFloat(share)), max(190, whole - 190))
            let most = max(160, area.size.height - 120)
            let below = min(CGFloat(assistantHeight), most)
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    text
                    if split {
                        DragEdge(upright: true, size: beside, range: 190...max(190, whole - 190)) { share = Double($0 / whole) }
                        preview.frame(width: beside)
                    }
                }
                .frame(maxHeight: .infinity)
                .overlay(alignment: .bottom) { news }
                if assistant.isOpen {
                    if !desk.focusMode { DragEdge(upright: false, size: below, range: 160...most) { assistantHeight = Double($0) } }
                    Assistant(desk: desk, panel: assistant)
                        .modifier(EscapeToText(desk: desk))
                        .frame(height: desk.focusMode ? 0 : below)
                        .clipped().accessibilityHidden(desk.focusMode)
                        .allowsHitTesting(!desk.focusMode)
                }
            }
            .frame(width: area.size.width, height: area.size.height)
        }
        .onChange(of: assistant.isOpen) { _, open in if !open && desk.panel == nil { desk.editor?.focus() } }
        #else
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                text
                if split {
                    Divider()
                    preview
                }
            }
            .overlay(alignment: .bottom) { news }
            if assistant.isOpen && !compact && !desk.focusMode {
                Divider()
                Assistant(desk: desk, panel: assistant).modifier(EscapeToText(desk: desk)).frame(maxHeight: 340)
            }
        }
        #endif
    }
    // An open panel shows it itself.
    @ViewBuilder private var news: some View { if desk.panel == nil { PassingNews(desk: desk) } }
    private var preview: some View {
        Editor(desk: desk, preview: true, reading: desk.reading).modifier(FitTables(desk: desk))
    }
    private var text: some View {
        let reading = desk.mode == .read ? desk.reading : nil
        return Editor(desk: desk)
            .modifier(LinkDrop(desk: desk))
            .modifier(FitTables(desk: desk))
            .opacity(reading == nil ? 1 : 0)
            .accessibilityHidden(reading != nil)
            .allowsHitTesting(reading == nil)
            .modifier(AttachPanels(desk: desk))
            .overlay {
                if let reading { Editor(desk: desk, reading: reading) }
                else { LinkSuggestions(desk: desk) }
            }
            .overlay(alignment: .bottom) { if !showsSidebar { Greeting(desk: desk) } }
    }
}

/// The line below the text.
struct PaperBar: View {
    @ObservedObject var desk: Desk
    let compact: Bool
    let outline: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            BarButton("chevron.left", tr("Back")) { desk.back() }.disabled(desk.stack.isEmpty)
            if !compact || !desk.ahead.isEmpty {
                BarButton("chevron.right", tr("Forward")) { desk.forward() }.disabled(desk.ahead.isEmpty)
            }
            Spacer(minLength: 0)
            BarButton("magnifyingglass", tr("Search")) { desk.present(.library) }
            Spacer(minLength: 0)
            create
            Spacer(minLength: 0)
            BarButton("list.bullet.indent", tr("Outline and Links"), action: outline)
            Spacer(minLength: 0)
            // An iPhone has the panel among the commands, so that its bar stays short.
            if !compact {
                BarButton("bubble.left.and.bubble.right", tr("AI Panel")) { desk.toggleAssistant() }
                Spacer(minLength: 0)
            }
            settings
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 4)
        .buttonStyle(.plain)
        .background(Color.panelGround)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
    private var create: some View {
        Button { desk.go() } label: {
            Image(systemName: "plus").font(.headline).foregroundStyle(.jadeInk)
                .frame(minWidth: Look.bar, minHeight: 36).background(Color.jadeFill, in: Capsule())
                .frame(minHeight: Look.bar).contentShape(Rectangle())
        }
        .accessibilityLabel(tr("New Note")).help(tr("New Note"))
        .accessibilityShowsLargeContentViewer { Label(tr("New Note"), systemImage: "plus") }
    }
    @ViewBuilder private var settings: some View {
        #if os(macOS)
        SettingsLink { BarIcon(image: "gearshape") }
            .accessibilityLabel(tr("Settings")).help(tr("Settings"))
        #else
        BarButton("gearshape", tr("Settings")) { desk.present(.settings) }
        #endif
    }
}
