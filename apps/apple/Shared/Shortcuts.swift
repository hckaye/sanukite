import SwiftUI

/// A key with the modifiers that are held with it. An empty one means that a command has no key.
struct KeyChord: Codable, Hashable {
    /// The letter or sign that the key writes without modifiers, or the character of Tab, Return or an arrow.
    let key: String
    private let held: Int
    init(_ key: String, _ held: EventModifiers) {
        self.key = key
        self.held = held.rawValue
    }
    static let none = KeyChord("", [])
    /// A second key for the task at the caret, as long as nobody gives it to another command.
    static let tick = KeyChord("l", .command)
    /// The system has it in the Edit menu, for a paste that leaves the form behind.
    static let pastePlain = KeyChord("v", [.command, .option, .shift])
    var modifiers: EventModifiers { EventModifiers(rawValue: held) }
    var isEmpty: Bool { key.isEmpty }
    var shortcut: KeyboardShortcut? { key.first.map { KeyboardShortcut(KeyEquivalent($0), modifiers: modifiers) } }

    private static let names = ["\t": "⇥", "\r": "↩", "-": "−", "\u{F700}": "↑", "\u{F701}": "↓", "\u{F702}": "←", "\u{F703}": "→"]
    var label: String {
        guard !isEmpty else { return "" }
        let marks: [(EventModifiers, String)] = [(.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
        return marks.filter { modifiers.contains($0.0) }.map { $0.1 }.joined() + (Self.names[key] ?? key.uppercased())
    }

    /// The keys that the system or the text itself needs.
    private static let taken: Set<KeyChord> = {
        var keys = Set("acvxzqhmw,` ".map { KeyChord(String($0), .command) })
        keys.insert(AppCommand.task.usual)
        keys.formUnion([KeyChord("z", [.command, .shift]), KeyChord("h", [.command, .option]), KeyChord("\t", .command),
                        KeyChord("\t", [.command, .shift]), KeyChord("f", [.command, .control]), KeyChord("q", [.command, .control]), pastePlain])
        #if os(iOS)
        keys.formUnion([KeyChord("s", [.command, .control]), KeyChord("g", .command), KeyChord("g", [.command, .shift])])
        #endif
        return keys
    }()
    /// Whether a person may give this key to a command. A letter alone, or with Option, writes text.
    var assignable: Bool {
        guard key.count == 1, let sign = key.unicodeScalars.first, sign.value > 32 || key == "\t" || key == "\r",
              !Self.taken.contains(self) else { return false }
        // The arrows with Command alone move through the text.
        if (0xF700...0xF703).contains(sign.value) { return modifiers.contains(.command) && !modifiers.isDisjoint(with: [.option, .control]) }
        return modifiers.contains(.command) || (modifiers.contains(.control) && (key == "\t" || !modifiers.isDisjoint(with: [.option, .shift])))
    }
}

/// The commands of the app that a key can call. The raw value is the English name in the list of commands.
enum AppCommand: String, CaseIterable {
    case newNote = "New Note", newWindow = "New Window", newTab = "New Tab", newFolder = "New Folder"
    case openNote = "Open Note", search = "Search Notes", daily = "Open Today’s Note", bookmarks = "Bookmarks"
    case templates = "Insert Template…", properties = "Properties", tags = "Tags", graph = "Graph"
    case find = "Find in Note", replace = "Replace", findNext = "Next Match", findPrevious = "Previous Match"
    case link = "Insert Link", attach = "Attach File…", task = "Insert Task", toggle = "Toggle Task"
    case lineUp = "Move Line Up", lineDown = "Move Line Down"
    case save = "Save", rename = "Rename…", move = "Move to…", duplicate = "Duplicate"
    case pdf = "Export as PDF…", delete = "Delete…"
    case nextTab = "Next Tab", previousTab = "Previous Tab", moveTabLeft = "Move Tab Left", moveTabRight = "Move Tab Right"
    case openTabs = "All Open Tabs", closeTab = "Close Tab", reopenTab = "Reopen Closed Tab"
    case back = "Back", forward = "Forward"
    case live = "Live Preview", source = "Source", split = "Split View", read = "Reading View"
    case toggleReading = "Toggle Reading View", focus = "Focus Mode", sidebar = "Sidebar", outline = "Outline and Links"
    case larger = "Larger Text", smaller = "Smaller Text", usualSize = "Default Text Size"
    case sync = "Sync", changes = "Suggested Changes", assistant = "AI Panel"
    case settings = "Settings", shortcuts = "Keyboard Shortcuts", commands = "Commands"

    /// The name in the menu bar, where every app of a Mac has the same words for a search.
    var menuName: String {
        switch self {
        case .findNext: return "Find Next"
        case .findPrevious: return "Find Previous"
        default: return rawValue
        }
    }

    /// Who listens for the key. The editor of an iPad has some itself, because the system may have
    /// them in a menu, and an app that adds a key to the menus a second time ends.
    enum Place { case menu, system, editor }
    var place: Place {
        #if os(iOS)
        switch self {
        case .find, .replace: return .system
        case .toggle, .lineUp, .lineDown, .larger, .smaller, .usualSize: return .editor
        default: return .menu
        }
        #else
        return .menu
        #endif
    }
    /// The commands that this device has.
    static let offered: [AppCommand] = {
        // A task has a key among the formats. The one of its menu item is a second one that stays.
        #if os(iOS)
        // The system has the sidebar and the matches of a search in a menu of its own.
        return allCases.filter { ![AppCommand.task, .sidebar, .findNext, .findPrevious].contains($0) }
        #else
        // So it is with the settings on a Mac.
        return allCases.filter { ![AppCommand.task, .settings].contains($0) }
        #endif
    }()

    var usual: KeyChord {
        switch self {
        case .newNote: return KeyChord("n", .command)
        case .newWindow: return KeyChord("n", [.command, .shift])
        case .newTab: return KeyChord("t", .command)
        case .openNote: return KeyChord("o", .command)
        case .search: return KeyChord("f", [.command, .shift])
        case .commands: return KeyChord("p", .command)
        case .save: return KeyChord("s", .command)
        case .closeTab: return KeyChord("w", [.command, .option])
        case .reopenTab: return KeyChord("t", [.command, .shift])
        case .nextTab: return KeyChord("\t", .control)
        case .previousTab: return KeyChord("\t", [.control, .shift])
        case .back: return KeyChord("[", .command)
        case .forward: return KeyChord("]", .command)
        case .live: return KeyChord("1", .command)
        case .source: return KeyChord("2", .command)
        case .read: return KeyChord("3", .command)
        case .split: return KeyChord("e", [.command, .shift])
        case .focus: return KeyChord("f", [.command, .control, .shift])
        case .outline: return KeyChord("o", [.command, .shift])
        // With Command, the key belongs to the next match in every app.
        case .graph: return KeyChord("g", .control)
        case .find: return KeyChord("f", .command)
        case .replace: return KeyChord("f", [.command, .option])
        case .changes: return KeyChord("p", [.command, .shift])
        case .sync: return KeyChord("r", .command)
        case .link: return KeyChord("k", .command)
        case .task: return KeyChord("l", [.command, .shift])
        case .toggle: return KeyChord("\r", .command)
        case .lineUp: return KeyChord("\u{F700}", [.command, .option])
        case .lineDown: return KeyChord("\u{F701}", [.command, .option])
        case .larger: return KeyChord("+", .command)
        case .smaller: return KeyChord("-", .command)
        case .usualSize: return KeyChord("0", .command)
        #if os(macOS)
        case .sidebar: return KeyChord("s", [.command, .control])
        case .properties: return KeyChord(";", .command)
        case .findNext: return KeyChord("g", .command)
        case .findPrevious: return KeyChord("g", [.command, .shift])
        case .shortcuts: return KeyChord("/", .command)
        #endif
        default: return .none
        }
    }
}

/// Every key of the app in one table, by the English name of its command.
enum Shortcuts {
    static let manual = URL(string: "https://github.com/hckaye/sanukite/blob/main/docs/apple.md")
    struct Row: Identifiable {
        let name: String
        let usual: KeyChord
        /// A key that stays, because it belongs to the system or to the text.
        var fixed = false
        var id: String { name }
    }
    static let rows: [Row] = {
        var rows = AppCommand.offered.map { Row(name: $0.rawValue, usual: $0.usual) }
        rows += NoteStyle.allCases.map { Row(name: $0.name, usual: $0.usual) }
        rows += [Row(name: "Indent", usual: KeyChord("\t", []), fixed: true),
                 Row(name: "Outdent", usual: KeyChord("\t", .shift), fixed: true),
                 Row(name: "Paste as plain text", usual: .pastePlain, fixed: true)]
        #if os(macOS)
        rows.append(Row(name: "Settings", usual: KeyChord(",", .command), fixed: true))
        #endif
        return rows
    }()
    private static let table = Dictionary(uniqueKeysWithValues: rows.map { ($0.name, $0.usual) })
    static func usual(_ name: String) -> KeyChord { table[name] ?? KeyChord.none }

    /// The names that some commands had before.
    private static let renamed = ["Task List": "Insert Task", "Toggle a Task or Follow a Link": "Toggle Task",
                                  "Find Next": "Next Match", "Toggle Sidebar": "Sidebar"]
    static func read(_ defaults: UserDefaults) -> [String: KeyChord] {
        var saved = defaults.data(forKey: "shortcuts").flatMap { try? JSONDecoder().decode([String: KeyChord].self, from: $0) } ?? [:]
        for (old, new) in renamed {
            if let key = saved.removeValue(forKey: old), saved[new] == nil { saved[new] = key }
        }
        return saved.filter { table[$0.key] != nil && ($0.value.isEmpty || $0.value.assignable) }
    }
}

extension EditorPreferences {
    func chord(for name: String) -> KeyChord { keys[name] ?? Shortcuts.usual(name) }
    func isFree(_ chord: KeyChord) -> Bool { !Shortcuts.rows.contains { self.chord(for: $0.name) == chord } }
    /// Gives a key to a command, or none. Returns why that is not possible.
    func assign(_ chord: KeyChord, to name: String) -> String? {
        if !chord.isEmpty {
            if let other = Shortcuts.rows.first(where: { $0.name != name && self.chord(for: $0.name) == chord }) {
                return tr("Already assigned to “{0}”", tr(other.name))
            }
            guard chord.assignable || chord == Shortcuts.usual(name) else { return tr("Choose a different shortcut.") }
        }
        var next = keys
        next[name] = chord == Shortcuts.usual(name) ? nil : chord
        keys = next
        return nil
    }
    /// The key of a command in the menus. On iPad only the keys that the app begins with are there,
    /// since they are known to be free. `ChangedKeys` listens for the others.
    func menuKey(_ command: AppCommand) -> KeyboardShortcut? {
        #if os(iOS)
        guard !recordingKey, command.place == .menu, command == .task || keys[command.rawValue] == nil else { return nil }
        #endif
        if command == .task { return command.usual.shortcut }
        return chord(for: command.rawValue).shortcut
    }
    var styleKeys: [String: KeyChord] {
        Dictionary(uniqueKeysWithValues: NoteStyle.allCases.map { ($0.name, chord(for: $0.name)) })
    }
}

extension Desk {
    /// What a menu or a key asks for. A key equivalent can arrive at any time, so each command
    /// looks at the live state first. A window belongs to the scene, and so does its sidebar.
    func run(_ command: AppCommand, _ preferences: EditorPreferences) {
        // A busy sheet disables its own buttons. A key equivalent must not replace it either.
        func show(_ item: Panel) { if !busy { present(item) } }
        switch command {
        case .newNote, .newTab: go()
        case .newFolder: ask(.newFolder(""))
        case .openNote: show(.library)
        case .search: searchVault()
        case .commands: show(.commands)
        case .save: if panel == .app { saveSource() } else { checkpoint() }
        case .pdf: exportPdf()
        case .rename: if let entry = savedEntry { ask(.rename(entry)) }
        case .move: if let entry = savedEntry { ask(.move(entry)) }
        case .duplicate: if let entry = savedEntry { duplicate(entry) }
        case .delete: requestDeletion()
        case .closeTab: closeTab(note.path)
        case .reopenTab: reopenTab()
        case .nextTab: cycleTab(1)
        case .previousTab: cycleTab(-1)
        case .moveTabLeft: shiftTab(-1)
        case .moveTabRight: shiftTab(1)
        case .openTabs: show(.openTabs)
        case .back: back()
        case .forward: forward()
        case .live: switchMode(.live)
        case .source: switchMode(.source)
        case .read: switchMode(.read)
        case .toggleReading: toggleReading()
        case .split: togglePreview()
        case .focus: focusMode.toggle()
        case .outline: show(.outline)
        case .properties: show(.properties)
        case .find: find()
        case .replace: find(replace: true)
        case .daily: openDailyNote()
        case .bookmarks: show(.bookmarks)
        case .templates: show(.templates)
        case .tags: show(.tags)
        case .graph: show(.graph)
        case .changes: show(.changes)
        case .assistant: toggleAssistant()
        case .sync: syncNow()
        case .link: insertLink()
        case .task: format("tasks")
        case .toggle: toggleOrFollow()
        case .lineUp: format("lineUp")
        case .lineDown: format("lineDown")
        case .attach: chooseAttachment(.file)
        case .larger: preferences.resizeText(1, telling: self)
        case .smaller: preferences.resizeText(-1, telling: self)
        case .usualSize: preferences.resizeText(0, telling: self)
        case .settings: show(.settings)
        case .shortcuts: show(.shortcuts)
        case .findNext: findMatch(1)
        case .findPrevious: findMatch(-1)
        case .sidebar: turnSidebar()
        case .newWindow: break
        }
    }
}

#if os(iOS)
@MainActor extension KeyChord {
    /// The same for a key command of UIKit.
    var input: String? {
        switch key {
        case "": return nil
        case "\u{F700}": return UIKeyCommand.inputUpArrow
        case "\u{F701}": return UIKeyCommand.inputDownArrow
        case "\u{F702}": return UIKeyCommand.inputLeftArrow
        case "\u{F703}": return UIKeyCommand.inputRightArrow
        default: return key
        }
    }
    var flags: UIKeyModifierFlags {
        var flags: UIKeyModifierFlags = []
        if modifiers.contains(.command) { flags.insert(.command) }
        if modifiers.contains(.shift) { flags.insert(.shift) }
        if modifiers.contains(.option) { flags.insert(.alternate) }
        if modifiers.contains(.control) { flags.insert(.control) }
        return flags
    }
}

/// Listens for the keys that a person gave to the commands. They stay out of the menus.
struct ChangedKeys: View {
    let desk: Desk
    @EnvironmentObject private var preferences: EditorPreferences
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        let changed = AppCommand.offered.filter { $0.place != .editor && preferences.keys[$0.rawValue]?.isEmpty == false }
        ZStack {
            ForEach(changed, id: \.self) { command in
                Button(tr(command.rawValue)) {
                    if command == .newWindow { openWindow(id: "notes") } else { desk.run(command, preferences) }
                }
                .keyboardShortcut(preferences.keys[command.rawValue]?.shortcut)
            }
        }
        .frame(width: 0, height: 0).opacity(0)
        .allowsHitTesting(false).accessibilityHidden(true)
    }
}
#endif

/// The list of the keys. Each one can be changed by pressing another.
struct ShortcutList: View {
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var query = ""
    @State private var listening: String?
    @State private var problem: (name: String, text: String)?

    var body: some View {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        let rows = Shortcuts.rows.filter { row in
            let text = (tr(row.name) + " " + row.name + " " + preferences.chord(for: row.name).label).lowercased()
            return words.allSatisfy { text.contains($0) }
        }
        VStack(spacing: 0) {
            TextField(tr("Search Shortcuts"), text: $query)
                .modifier(SearchLook()).autocorrectionDisabled()
                .padding(.horizontal).padding(.vertical, 8)
            List(rows) { line($0) }
                .overlay { if rows.isEmpty { EmptyLine(tr("No results")) } }
        }
        .onChange(of: query) { _, _ in listen(for: nil) }
        .onDisappear { listen(for: nil) }
    }

    @ViewBuilder private func line(_ row: Shortcuts.Row) -> some View {
        let label = preferences.chord(for: row.name).label
        if row.fixed {
            HStack {
                Text(tr(row.name))
                Spacer()
                Text(verbatim: label).foregroundStyle(.muted)
            }
            .accessibilityElement(children: .combine)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                SettingRow(name: row.name, changed: preferences.keys[row.name] != nil,
                           reset: { assign(Shortcuts.usual(row.name), to: row.name) }) {
                    chooser(row.name, label)
                }
                if listening == row.name {
                    Text(tr("Press a shortcut, or Backspace to clear")).font(.footnote).foregroundStyle(.muted)
                    KeyCatcher { take($0, for: row.name) }.frame(width: 1, height: 1).accessibilityHidden(true)
                }
                if let problem, problem.name == row.name {
                    Text(verbatim: problem.text).font(.footnote).foregroundStyle(.danger)
                }
            }
        }
    }
    private func chooser(_ name: String, _ label: String) -> some View {
        let active = listening == name
        let shown = active ? tr("Press a shortcut") : label.isEmpty ? tr("Not assigned") : label
        return Button { listen(for: active ? nil : name) } label: {
            Text(verbatim: shown).foregroundStyle(label.isEmpty && !active ? Color.muted : Color.jade)
                .frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(tr(name)).accessibilityValue(shown)
    }

    private func listen(for name: String?) {
        listening = name
        problem = nil
        if preferences.recordingKey != (name != nil) { preferences.recordingKey = name != nil }
    }
    /// Nothing means that the person gave up.
    private func take(_ chord: KeyChord?, for name: String) {
        guard listening == name else { return }
        listen(for: nil)
        if let chord { assign(chord, to: name) }
    }
    private func assign(_ chord: KeyChord, to name: String) {
        problem = preferences.assign(chord, to: name).map { (name: name, text: $0) }
        if let problem { announce(problem.text) }
    }
}

#if os(iOS)
/// Takes the next key of a hardware keyboard.
private struct KeyCatcher: UIViewRepresentable {
    let take: (KeyChord?) -> Void
    func makeUIView(context: Context) -> Catcher {
        let view = Catcher()
        view.take = take
        return view
    }
    func updateUIView(_ view: Catcher, context: Context) { view.take = take }

    final class Catcher: UIView {
        var take: ((KeyChord?) -> Void)?
        override var canBecomeFirstResponder: Bool { true }
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { becomeFirstResponder() }
        }
        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            guard let key = presses.compactMap({ $0.key }).first else { super.pressesBegan(presses, with: event); return }
            var held: EventModifiers = []
            if key.modifierFlags.contains(.command) { held.insert(.command) }
            if key.modifierFlags.contains(.shift) { held.insert(.shift) }
            if key.modifierFlags.contains(.alternate) { held.insert(.option) }
            if key.modifierFlags.contains(.control) { held.insert(.control) }
            switch key.keyCode {
            case .keyboardEscape: take?(nil)
            case .keyboardDeleteOrBackspace, .keyboardDeleteForward: take?(KeyChord.none)
            case .keyboardTab: take?(KeyChord("\t", held))
            case .keyboardReturnOrEnter: take?(KeyChord("\r", held))
            case .keyboardUpArrow: take?(KeyChord("\u{F700}", held))
            case .keyboardDownArrow: take?(KeyChord("\u{F701}", held))
            case .keyboardLeftArrow: take?(KeyChord("\u{F702}", held))
            case .keyboardRightArrow: take?(KeyChord("\u{F703}", held))
            default:
                let sign = key.charactersIgnoringModifiers.lowercased()
                // A modifier alone waits for the key that it goes with.
                guard sign.count == 1 else { return }
                take?(.pressed(sign, held, shifted: key.characters))
            }
        }
    }
}
#else
/// Takes the next key before the menus see it.
private struct KeyCatcher: NSViewRepresentable {
    let take: (KeyChord?) -> Void
    func makeNSView(context: Context) -> Catcher {
        let view = Catcher()
        view.take = take
        return view
    }
    func updateNSView(_ view: Catcher, context: Context) { view.take = take }
    static func dismantleNSView(_ view: Catcher, coordinator: ()) { view.listen(false) }

    final class Catcher: NSView {
        var take: ((KeyChord?) -> Void)?
        private var monitor: Any?
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            listen(window != nil)
        }
        func listen(_ on: Bool) {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard on else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, event.window === self.window else { return event }
                self.pressed(event)
                return nil
            }
        }
        private func pressed(_ event: NSEvent) {
            var held: EventModifiers = []
            if event.modifierFlags.contains(.command) { held.insert(.command) }
            if event.modifierFlags.contains(.shift) { held.insert(.shift) }
            if event.modifierFlags.contains(.option) { held.insert(.option) }
            if event.modifierFlags.contains(.control) { held.insert(.control) }
            switch event.keyCode {
            case 53: take?(nil)
            case 51, 117: take?(KeyChord.none)
            default:
                guard let sign = event.characters(byApplyingModifiers: [])?.lowercased(), sign.count == 1 else { return }
                take?(.pressed(sign, held, shifted: event.characters(byApplyingModifiers: .shift)))
            }
        }
    }
}
#endif

private extension KeyChord {
    /// The plus needs Shift on many keyboards, and stands for itself in the menus.
    static func pressed(_ sign: String, _ held: EventModifiers, shifted: String?) -> KeyChord {
        held.contains(.shift) && shifted == "+" ? KeyChord("+", held.subtracting(.shift)) : KeyChord(sign, held)
    }
}
