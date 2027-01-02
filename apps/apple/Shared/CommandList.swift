import SwiftUI

/// One line of the list of commands. The identifier is its English name, by which its key and a search find it.
struct CommandItem: Identifiable {
    enum Part: CaseIterable {
        case notes, find, writing, note, tabs, view, vault, app, plugins
        var title: String {
            switch self {
            case .notes: return tr("Notes")
            case .find: return tr("Find")
            case .writing: return tr("Formatting")
            case .note: return tr("Current Note")
            case .tabs: return tr("Tabs")
            case .view: return tr("View")
            case .vault: return tr("Vault")
            case .app: return "Sanukite"
            case .plugins: return tr("Plugins")
            }
        }
    }
    let id, title: String
    /// Other words that somebody may look for.
    var words: [String] = []
    let part: Part
    let enabled: Bool
    /// It is about the table with the caret. Such commands come behind the others, and elsewhere only when somebody
    /// looks for them.
    var ofTable = false
    /// It is about the line with the caret. Among commands that fit a search equally well it comes last.
    var ofLine = false
    let perform: () -> Void
}

/// The commands with the names and in the order that every client has. One that cannot act now is
/// grey, or missing where the window or the vault has nothing that it could be about.
@MainActor struct PaletteCommands {
    private let desk: Desk
    private let preferences: EditorPreferences
    private(set) var items: [CommandItem] = []

    init(desk: Desk, preferences: EditorPreferences, choose: @escaping (FileChoice) -> Void,
         openSettings: @escaping () -> Void) {
        self.desk = desk
        self.preferences = preferences
        addNotes()
        addFind()
        addWriting(choose)
        addNote()
        addTabs()
        addMoves()
        addViews()
        addVault(choose)
        addChanges()
        addApp(openSettings)
    }
    private mutating func add(_ part: CommandItem.Part, _ key: String, title: String? = nil, words: [String] = [],
                              enabled: Bool = true, ofTable: Bool = false, ofLine: Bool = false,
                              _ action: @escaping () -> Void) {
        items.append(CommandItem(id: key, title: title ?? tr(key), words: words, part: part, enabled: enabled,
                                 ofTable: ofTable, ofLine: ofLine, perform: action))
    }

    private mutating func addNotes() {
        let desk = self.desk, saved = desk.savedEntry
        add(.notes, "New Note") { desk.go() }
        add(.notes, "New Tab") { desk.go() }
        add(.notes, "New Folder") { desk.ask(.newFolder("")) }
        add(.notes, "Open Note") { desk.present(.library) }
        add(.notes, "Search Notes") { desk.searchVault() }
        add(.notes, "Open Today’s Note") { desk.openDailyNote() }
        add(.notes, "Bookmarks") { desk.present(.bookmarks) }
        if let saved {
            let marked = desk.bookmarks.contains(saved.path)
            add(.notes, marked ? "Remove Bookmark" : "Add Bookmark") { desk.setBookmark(saved.path, enabled: !marked) }
        }
        add(.notes, "Insert Template…", enabled: desk.editable) { desk.present(.templates) }
        add(.notes, "Properties") { desk.present(.properties) }
        add(.notes, "Tags") { desk.present(.tags) }
        add(.notes, "Graph") { desk.present(.graph) }
        add(.notes, "Unlinked Mentions", enabled: saved != nil) { desk.present(.mentions) }
    }
    private mutating func addFind() {
        let desk = self.desk
        add(.find, "Find in Note") { desk.overNote { desk.find() } }
        add(.find, "Replace", enabled: desk.editable) { desk.overNote { desk.find(replace: true) } }
        add(.find, "Next Match") { desk.overNote { desk.findMatch(1) } }
        add(.find, "Previous Match") { desk.overNote { desk.findMatch(-1) } }
    }
    private mutating func addWriting(_ choose: @escaping (FileChoice) -> Void) {
        let desk = self.desk, editable = desk.editable
        for style in NoteStyle.allCases {
            add(.writing, style.name, words: style.otherName.map { [tr($0), $0] } ?? [], enabled: editable) {
                desk.closePanel()
                desk.format(style.rawValue)
                desk.editor?.focus()
            }
            if style == .table { addTable() }
        }
        add(.writing, "Insert Link", enabled: editable) {
            desk.closePanel()
            desk.insertLink()
            desk.editor?.focus()
        }
        add(.writing, "Attach File…", enabled: editable) { choose(.attachment) }
        #if os(iOS)
        add(.writing, "Add Photo…", enabled: editable) { desk.overNote { desk.chooseAttachment(.photos) } }
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            add(.writing, "Take a Photo…", enabled: editable) { desk.overNote { desk.chooseAttachment(.camera) } }
        }
        #endif
        add(.writing, "Paste as plain text", enabled: editable) {
            desk.closePanel()
            desk.pastePlain()
            desk.editor?.focus()
        }
        add(.writing, "Toggle Task", enabled: !desk.source.isEmpty) {
            desk.closePanel()
            desk.toggleOrFollow()
        }
        for (name, action) in [("Move Line Up", "lineUp"), ("Move Line Down", "lineDown")] {
            add(.writing, name, enabled: editable, ofLine: true) {
                desk.closePanel()
                desk.format(action)
                desk.editor?.focus()
            }
        }
    }
    private mutating func addTable() {
        let desk = self.desk
        for step in TableStep.allCases {
            add(.writing, step.name, enabled: desk.offers(step), ofTable: true) {
                desk.closePanel()
                desk.format(step.rawValue)
                desk.editor?.focus()
            }
        }
    }
    private mutating func addNote() {
        let desk = self.desk, saved = desk.savedEntry, link = saved?.link
        let movable = saved.map { !$0.parent.isEmpty || !desk.tree.folders.isEmpty } ?? false
        add(.note, "Save") {
            desk.closePanel()
            desk.checkpoint()
        }
        add(.note, "Rename…", enabled: saved != nil) { if let saved { desk.ask(.rename(saved)) } }
        add(.note, "Move to…", enabled: movable) { if let saved { desk.ask(.move(saved)) } }
        add(.note, "Duplicate", enabled: saved != nil) { if let saved { desk.duplicate(saved) } }
        add(.note, "Copy Link", enabled: link != nil) {
            if let link { copyText(link) }
            desk.closePanel()
        }
        add(.note, "Copy Path", enabled: saved != nil) {
            if let saved { copyText(saved.path) }
            desk.closePanel()
        }
        #if os(macOS)
        add(.note, "Show in Finder", enabled: saved != nil) { if let saved { desk.showInFinder(saved.path) } }
        #else
        let path = desk.note.path
        add(.note, "Share Text…", enabled: !desk.source.isEmpty) { desk.overNote { desk.shareText(path) } }
        add(.note, "Share File…", enabled: saved != nil) { desk.overNote { desk.shareFile(path) } }
        #endif
        add(.note, "Export as PDF…", enabled: !desk.source.isEmpty) { desk.exportPdf() }
        add(.note, "Delete…") { desk.requestDeletion() }
    }
    private mutating func addTabs() {
        let desk = self.desk, path = desk.note.path, several = desk.visibleTabs.count > 1
        let others = desk.tabs.contains { $0 != path && !desk.pinned.contains($0) }
        add(.tabs, "Next Tab", enabled: several) {
            desk.closePanel()
            desk.cycleTab(1)
        }
        add(.tabs, "Previous Tab", enabled: several) {
            desk.closePanel()
            desk.cycleTab(-1)
        }
        add(.tabs, "Move Tab Left", enabled: desk.neighbour(of: path, -1) != nil) {
            desk.closePanel()
            desk.shiftTab(-1)
        }
        add(.tabs, "Move Tab Right", enabled: desk.neighbour(of: path, 1) != nil) {
            desk.closePanel()
            desk.shiftTab(1)
        }
        add(.tabs, desk.pinned.contains(path) ? "Unpin Tab" : "Pin Tab", enabled: desk.tabs.contains(path)) {
            desk.closePanel()
            desk.pinTab(path)
        }
        add(.tabs, "Close Other Tabs", enabled: others) {
            desk.closePanel()
            desk.closeOtherTabs(path)
        }
        add(.tabs, "All Open Tabs") { desk.present(.openTabs) }
        add(.tabs, "Close Tab") {
            desk.closePanel()
            desk.closeTab(path)
        }
        add(.tabs, "Reopen Closed Tab", enabled: !desk.closed.isEmpty) {
            desk.closePanel()
            desk.reopenTab()
        }
    }
    private mutating func addMoves() {
        let desk = self.desk
        add(.view, "Back", enabled: !desk.stack.isEmpty) {
            desk.closePanel()
            desk.back()
        }
        add(.view, "Forward", enabled: !desk.ahead.isEmpty) {
            desk.closePanel()
            desk.forward()
        }
        add(.view, "Live Preview") {
            desk.switchMode(.live)
            desk.closePanel()
        }
        add(.view, "Source") {
            desk.switchMode(.source)
            desk.closePanel()
        }
        if desk.wide {
            add(.view, "Split View") {
                desk.closePanel()
                desk.togglePreview()
            }
        }
        add(.view, "Reading View") {
            desk.switchMode(.read)
            desk.closePanel()
        }
        add(.view, "Toggle Reading View") {
            desk.toggleReading()
            desk.closePanel()
        }
    }
    private mutating func addViews() {
        let desk = self.desk, preferences = self.preferences
        if desk.wide {
            add(.view, "Focus Mode") {
                desk.closePanel()
                desk.focusMode.toggle()
            }
            add(.view, "Sidebar") {
                desk.closePanel()
                desk.turnSidebar()
            }
        }
        add(.view, "Outline and Links") { desk.present(.outline) }
        // An iPhone has the folders on a sheet only.
        @MainActor func fold(_ closed: Bool) {
            desk.setFoldersCollapsed(closed)
            if desk.wide { desk.closePanel() } else { desk.present(.library) }
        }
        add(.view, "Collapse All", enabled: !desk.tree.folders.isEmpty) { fold(true) }
        add(.view, "Expand All", enabled: !desk.collapsed.isEmpty) { fold(false) }
        @MainActor func resize(_ steps: Int) {
            desk.closePanel()
            preferences.resizeText(steps, telling: desk)
        }
        add(.view, "Larger Text") { resize(1) }
        add(.view, "Smaller Text") { resize(-1) }
        add(.view, "Default Text Size") { resize(0) }
    }
    private mutating func addVault(_ choose: @escaping (FileChoice) -> Void) {
        let desk = self.desk
        add(.vault, "Switch Vault…") { desk.present(.vault) }
        add(.vault, "Open Folder…") { choose(.folder) }
        add(.vault, "New Vault…") { desk.present(.newVault) }
        add(.vault, "Export Vault…") { choose(.export) }
        add(.vault, "HTML Apps and Source") { desk.listSources() }
        add(.vault, "Sync and Conflicts") { desk.present(.sync) }
        if desk.hasSyncHistory { add(.vault, "Sync History") { desk.panel = .syncHistory } }
        add(.vault, "Drafts and History") { desk.history() }
        add(.vault, "Restore Deleted Notes") { desk.panel = .missing }
    }
    private mutating func addChanges() {
        let desk = self.desk, waiting = desk.waiting
        add(.vault, "Suggested Changes", title: waiting > 0 ? tr("Suggested changes: {0}", waiting) : nil) {
            desk.panel = .changes
        }
        add(.vault, "Approval History") { desk.showApprovals() }
        if desk.lastApproval != nil { add(.vault, "Undo Last Change") { desk.undoApproval() } }
        add(.vault, "Open Tasks in Selection", enabled: desk.canRunCommand) { desk.command(action: "taskList") }
        add(.vault, "Convert Bullets to a Markdown List", enabled: desk.canRunCommand) { desk.command() }
        #if os(macOS)
        add(.vault, "Plugins") { desk.present(.plugins) }
        #endif
    }
    private mutating func addApp(_ openSettings: @escaping () -> Void) {
        let desk = self.desk
        add(.app, "AI Panel") { desk.toggleAssistant() }
        add(.app, "AI Settings") { desk.configureAssistant() }
        add(.app, "Settings", openSettings)
        add(.app, "Keyboard Shortcuts") { desk.present(.shortcuts) }
        add(.app, "Manual") { if let manual = Shortcuts.manual { desk.browse(manual) } }
        add(.app, "About Sanukite") { desk.present(.about) }
    }
    #if os(macOS)
    /// The commands of the plugins that the person allowed for this vault.
    mutating func addPlugins(_ plugins: [Plugin]) {
        let desk = self.desk
        for plugin in plugins {
            for action in plugin.commands {
                add(.plugins, plugin.id + "/" + action.id, title: plugin.id + "   /   " + action.title,
                    enabled: desk.canRunCommand) { desk.command(plugin: plugin.id, action: action.id) }
            }
        }
    }
    #endif
}
