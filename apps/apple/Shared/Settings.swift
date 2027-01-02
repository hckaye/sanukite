import SwiftUI

/// The groups of the settings, the same on every client, with the lines that a search finds.
enum SettingGroup: String, CaseIterable {
    case appearance = "Appearance", editor = "Editor", files = "Files and Links"
    case daily = "Daily Notes and Templates", sync = "Sync", ai = "AI", keys = "Keyboard Shortcuts", help = "Help"
    var lines: [String] {
        switch self {
        case .appearance:
            return ["Language", "Theme", "Text Font", "Code Font", "Font Size", "Line Spacing", "Limit Line Width",
                    "Show Character Count", "Show Editing Toolbar"]
        case .editor:
            return ["Default View", "Continue Lists on Enter", "Paste web pages as Markdown", "Indent Size", "Spell Check", "Auto-Save Delay"] + Self.wrapped
        case .files: return ["Manage Vaults", "New Note Location", "Attachment Folder", "Sort By", "Show Attachments"]
        case .daily: return ["Daily Notes Folder", "Date Format", "Daily Note Template", "Templates Folder"]
        case .sync: return ["Sync Settings"]
        case .ai: return ["AI Panel", "OpenAI-compatible API", "API Settings"]
        case .keys: return []
        case .help: return ["Manual", "Licences of the Parts", "Version"] + Self.bought
        }
    }
    #if os(macOS)
    private static let wrapped = ["Wrap Long Lines"], bought: [String] = []
    #else
    private static let wrapped: [String] = [], bought = ["Remove Ads or Restore Purchase"]
    #endif
}

struct SettingFilter {
    private let term: String
    init(_ text: String) { term = text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private func finds(_ key: String) -> Bool {
        term.isEmpty || key.localizedCaseInsensitiveContains(term) || tr(key).localizedCaseInsensitiveContains(term)
    }
    /// The name of a group finds all of its lines.
    func shows(_ group: SettingGroup, _ line: String) -> Bool { finds(group.rawValue) || finds(line) }
    func shows(_ group: SettingGroup) -> Bool { finds(group.rawValue) || group.lines.contains { finds($0) } }
}

/// Brings back what the app begins with.
struct ResetArrow: View {
    let name: String
    let reset: () -> Void
    var body: some View {
        Button(action: reset) {
            Image(systemName: "arrow.counterclockwise").frame(minWidth: Look.target, minHeight: Look.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(tr("Reset {0}", tr(name))).help(tr("Reset {0}", tr(name)))
    }
}

/// One line of the settings. The controls of all lines end at the same edge, and a changed one has a
/// button before it that brings back what the app begins with.
struct SettingRow<Content: View>: View {
    let name: String
    let changed: Bool
    let reset: () -> Void
    @ViewBuilder let content: () -> Content
    @Environment(\.dynamicTypeSize) private var size
    var body: some View {
        // Large letters need the whole width.
        if size.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 4) {
                label
                HStack(spacing: 6) { Spacer(minLength: 0); control }
            }
        } else {
            HStack(spacing: 6) {
                label
                Spacer(minLength: 8)
                control
            }
        }
    }
    // The control says its name itself.
    private var label: some View { Text(verbatim: tr(name)).accessibilityHidden(true) }
    @ViewBuilder private var control: some View {
        if changed { ResetArrow(name: name, reset: reset) }
        content().labelsHidden()
    }
}

struct EditorSettings: View {
    var desk: Desk?
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var search = ""
    @State private var fontRole: FontRole?

    var body: some View {
        let filter = SettingFilter(search)
        VStack(spacing: 0) {
            TextField(tr("Search Settings"), text: $search)
                .modifier(SearchLook()).autocorrectionDisabled()
                .padding(.horizontal).padding(.vertical, 8)
            Form {
                if filter.shows(.appearance) { AppearanceSettings(filter: filter, fontRole: $fontRole) }
                if filter.shows(.editor) { WritingSettings(filter: filter) }
                if let desk {
                    if filter.shows(.files) { FileSettings(desk: desk, filter: filter) }
                    if filter.shows(.daily) { DailySettings(desk: desk) }
                    if filter.shows(.sync) { SyncSettings(desk: desk) }
                }
                if filter.shows(.ai) { AssistantSettings(desk: desk) }
                if filter.shows(.keys) {
                    Section(tr("Keyboard Shortcuts")) {
                        NavigationLink(tr("Keyboard Shortcuts")) { ShortcutList().navigationTitle(tr("Keyboard Shortcuts")) }
                    }
                }
                if filter.shows(.help) { HelpSection(desk: desk) }
            }
            .formStyle(.grouped)
            .overlay { if !SettingGroup.allCases.contains(where: { filter.shows($0) }) { EmptyLine(tr("No results")) } }
        }
        .sheet(item: $fontRole) { role in
            FontPicker(title: tr(role.rawValue), defaultName: role.fallback, family: preferences.family(role))
        }
    }
}

enum FontRole: String, Identifiable {
    case text = "Text Font", code = "Code Font"
    var id: String { rawValue }
    var fallback: String { self == .text ? tr("System Font") : tr("System Monospaced Font") }
}

private struct AppearanceSettings: View {
    let filter: SettingFilter
    @Binding var fontRole: FontRole?
    @EnvironmentObject private var preferences: EditorPreferences
    private let usual = NoteTypography()
    private func shows(_ line: String) -> Bool { filter.shows(.appearance, line) }

    var body: some View {
        Section(tr("Appearance")) {
            if shows("Language") { language }
            if shows("Theme") { theme }
            if shows("Text Font") { fontRow(.text) }
            if shows("Code Font") { fontRow(.code) }
            if shows("Font Size") { size }
            if shows("Line Spacing") { spacing }
            if shows("Text Font") || shows("Code Font") || shows("Font Size") || shows("Line Spacing") { sample }
            if shows("Limit Line Width") {
                SettingSwitch(name: "Limit Line Width", value: $preferences.writing.limitsWidth, usual: false)
            }
            if shows("Show Character Count") {
                SettingSwitch(name: "Show Character Count", value: $preferences.writing.showsCounts, usual: true)
            }
            if shows("Show Editing Toolbar") {
                SettingSwitch(name: "Show Editing Toolbar", value: $preferences.writing.showsTools, usual: true)
            }
        }
    }
    private var language: some View {
        SettingRow(name: "Language", changed: preferences.language != .system, reset: { preferences.language = .system }) {
            Picker(tr("Language"), selection: $preferences.language) {
                ForEach(AppLanguage.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .fixedSize()
        }
    }
    private var theme: some View {
        SettingRow(name: "Theme", changed: preferences.theme != .system, reset: { preferences.theme = .system }) {
            Picker(tr("Theme"), selection: $preferences.theme) {
                ForEach(EditorPreferences.Theme.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .fixedSize()
        }
    }
    private var size: some View {
        SettingRow(name: "Font Size", changed: preferences.typography.size != usual.size,
                   reset: { preferences.typography.size = usual.size }) {
            points(preferences.typography.size)
            Stepper(tr("Font Size · {0} pt", preferences.typography.size),
                    value: $preferences.typography.size, in: EditorPreferences.textSizes)
        }
    }
    private var spacing: some View {
        SettingRow(name: "Line Spacing", changed: preferences.typography.spacing != usual.spacing,
                   reset: { preferences.typography.spacing = usual.spacing }) {
            points(preferences.typography.spacing)
            Stepper(tr("Line Spacing · {0} pt", preferences.typography.spacing),
                    value: $preferences.typography.spacing, in: 0...18)
        }
    }
    /// The value stands where the other lines have theirs. The stepper says it too.
    private func points(_ value: Int) -> some View {
        Text(verbatim: "\(value) pt").monospacedDigit().foregroundStyle(.muted).accessibilityHidden(true)
    }
    private var sample: some View {
        VStack(alignment: .leading) {
            Text(verbatim: tr("Aa Bb Cc · 0123\nThe quick brown fox"))
                .font(Font(preferences.typography.font))
                .lineSpacing(CGFloat(preferences.typography.spacing))
            Text(verbatim: "let n = 123").font(Font(preferences.typography.codeFont))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(tr("Font Preview"))
    }
    private func fontRow(_ role: FontRole) -> some View {
        let name = preferences.family(role)
        let current = name.wrappedValue.isEmpty ? role.fallback : name.wrappedValue
        return SettingRow(name: role.rawValue, changed: !name.wrappedValue.isEmpty, reset: { name.wrappedValue = "" }) {
            Button { fontRole = role } label: {
                Text(verbatim: current).lineLimit(2).multilineTextAlignment(.trailing)
                    .frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(tr(role.rawValue)).accessibilityValue(current)
            .accessibilityIdentifier(role == .text ? "editor.font" : "editor.codeFont")
        }
    }
}

private struct SettingSwitch: View {
    let name: String
    @Binding var value: Bool
    let usual: Bool
    var body: some View {
        SettingRow(name: name, changed: value != usual, reset: { value = usual }) {
            Toggle(tr(name), isOn: $value).toggleStyle(.switch)
                #if os(macOS)
                .controlSize(.mini)
                #endif
        }
    }
}

private struct WritingSettings: View {
    let filter: SettingFilter
    @EnvironmentObject private var preferences: EditorPreferences
    private let usual = WritingChoices()
    private func shows(_ line: String) -> Bool { filter.shows(.editor, line) }

    var body: some View {
        Section(tr("Editor")) {
            if shows("Default View") { view }
            if shows("Continue Lists on Enter") {
                SettingSwitch(name: "Continue Lists on Enter", value: $preferences.writing.continuesLists, usual: usual.continuesLists)
            }
            if shows("Paste web pages as Markdown") {
                VStack(alignment: .leading, spacing: 2) {
                    SettingSwitch(name: "Paste web pages as Markdown", value: $preferences.writing.pastesPages, usual: usual.pastesPages)
                    Text(tr("Headings, lists, links and tables keep their form.")).font(.footnote).foregroundStyle(.muted)
                }
            }
            #if os(macOS)
            if shows("Wrap Long Lines") {
                SettingSwitch(name: "Wrap Long Lines", value: $preferences.writing.wraps, usual: usual.wraps)
            }
            #endif
            if shows("Indent Size") { indent }
            if shows("Spell Check") {
                SettingSwitch(name: "Spell Check", value: $preferences.writing.spelling, usual: usual.spelling)
            }
            if shows("Auto-Save Delay") { delay }
        }
    }
    private var view: some View {
        SettingRow(name: "Default View", changed: preferences.writing.view != usual.view,
                   reset: { preferences.writing.view = usual.view }) {
            Picker(tr("Default View"), selection: $preferences.writing.view) {
                ForEach(StartView.offered, id: \.self) { Text($0.title).tag($0) }
            }
        }
    }
    private var indent: some View {
        SettingRow(name: "Indent Size", changed: preferences.writing.indent != usual.indent,
                   reset: { preferences.writing.indent = usual.indent }) {
            Picker(tr("Indent Size"), selection: $preferences.writing.indent) {
                ForEach(WritingChoices.indents, id: \.self) { Text(verbatim: String($0)).tag($0) }
            }
        }
    }
    private var delay: some View {
        SettingRow(name: "Auto-Save Delay", changed: preferences.writing.delay != usual.delay,
                   reset: { preferences.writing.delay = usual.delay }) {
            Picker(tr("Auto-Save Delay"), selection: $preferences.writing.delay) {
                ForEach(WritingChoices.delays, id: \.self) { delay in
                    Text(verbatim: delay < 1000 ? "\(delay) ms" : "\(delay / 1000) s").tag(delay)
                }
            }
        }
    }
}

/// These lines belong to the open vault.
private struct FileSettings: View {
    @ObservedObject var desk: Desk
    let filter: SettingFilter
    @State private var folder: String
    init(desk: Desk, filter: SettingFilter) {
        self.desk = desk
        self.filter = filter
        _folder = State(initialValue: desk.attachmentFolder)
    }
    private func shows(_ line: String) -> Bool { filter.shows(.files, line) }

    var body: some View {
        Section(tr("Files and Links")) {
            LabeledContent(tr("Vault"), value: desk.core.name)
                .onChange(of: desk.syncID) { _, _ in folder = desk.attachmentFolder }
            if shows("Manage Vaults") { Button(tr("Manage Vaults")) { desk.presentInFront(.vault) } }
            if shows("New Note Location") { place }
            if shows("Attachment Folder") { attachments }
            if shows("Sort By") { order }
            if shows("Show Attachments") {
                SettingSwitch(name: "Show Attachments", value: Binding(get: { desk.showsAttachments }, set: { desk.showAttachments($0) }), usual: false)
            }
        }
    }
    private var place: some View {
        SettingRow(name: "New Note Location", changed: desk.newNotesBeside, reset: { desk.newNotesBeside = false }) {
            Picker(tr("New Note Location"), selection: Binding(get: { desk.newNotesBeside }, set: { desk.newNotesBeside = $0 })) {
                Text(tr("Vault Root")).tag(false)
                Text(tr("Current Folder")).tag(true)
            }
        }
    }
    private var attachments: some View {
        VStack(alignment: .leading) {
            SettingRow(name: "Attachment Folder", changed: folder != Desk.usualAttachments, reset: { folder = Desk.usualAttachments }) {
                TextField(tr("Attachment Folder"), text: $folder, prompt: Text(tr("Vault Root")))
                    .multilineTextAlignment(.trailing).autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
            }
            if Desk.folderPath(folder) == nil {
                Text(tr("Invalid folder name")).font(.footnote).foregroundStyle(.danger)
            }
        }
        // A name that no folder can have is not kept.
        .onChange(of: folder) { _, typed in
            if let path = Desk.folderPath(typed), path != desk.attachmentFolder { desk.attachmentFolder = path }
        }
    }
    private var order: some View {
        SettingRow(name: "Sort By", changed: desk.sort != .name, reset: { desk.sortList(by: .name) }) {
            Picker(tr("Sort By"), selection: Binding(get: { desk.sort }, set: { desk.sortList(by: $0) })) {
                ForEach(VaultSort.allCases, id: \.self) { Text($0.title).tag($0) }
            }
        }
    }
}

private struct DailySettings: View {
    @ObservedObject var desk: Desk
    @StateObject private var book = NoteOptionsBook()
    var body: some View {
        Section(tr("Daily Notes and Templates")) { NoteOptionRows(desk: desk, book: book) }
            .onAppear { book.load(desk) }
            .onChange(of: desk.syncID) { _, _ in book.load(desk) }
    }
}

private struct SyncSettings: View {
    @ObservedObject var desk: Desk
    var body: some View {
        Section(tr("Sync")) {
            LabeledContent(tr("Sync Status"), value: tr(desk.connection))
            Button(tr("Sync Settings")) { desk.presentInFront(.sync) }
        }
    }
}

private struct AssistantSettings: View {
    let desk: Desk?
    @EnvironmentObject private var preferences: EditorPreferences
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    var body: some View {
        Section(tr("AI")) {
            Button(AIService.openai.title + "…") {
                #if os(macOS)
                // Without a window, the next one asks for the address.
                guard let desk else {
                    preferences.configureOnLaunch = true
                    openWindow(id: "notes")
                    return
                }
                (desk.editor as? Editor.Coordinator)?.view?.window?.makeKeyAndOrderFront(nil)
                desk.configureAssistant()
                #else
                desk?.configureAssistant()
                #endif
            }
        }
    }
}

extension Desk {
    /// Shows a panel from the settings, which have a window of their own on a Mac.
    func presentInFront(_ item: Panel) {
        #if os(macOS)
        (editor as? Editor.Coordinator)?.view?.window?.makeKeyAndOrderFront(nil)
        #endif
        present(item)
    }
}

private struct FontPicker: View {
    let title: String
    let defaultName: String
    @Binding var family: String
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""
    @State private var families: [String] = []
    var body: some View {
        NavigationStack {
            List {
                if search.isEmpty { row("") }
                ForEach(families.filter { search.isEmpty || $0.localizedCaseInsensitiveContains(search) },
                        id: \.self) { row($0) }
            }
            .navigationTitle(title)
            .searchOnTop($search, tr("Search Fonts"))
            .onAppear { families = NoteTypography.families }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("Cancel")) { dismiss() }.accessibilityIdentifier("fontList.cancel")
                }
            }
        }
        #if os(macOS)
        .frame(width: 400, height: 460)
        #endif
    }
    private func row(_ name: String) -> some View {
        Button {
            family = name
            dismiss()
        } label: {
            HStack {
                Text(name.isEmpty ? defaultName : name)
                Spacer()
                if !name.isEmpty { Text(verbatim: "Aa").font(.custom(name, size: 18)) }
                if name == family { Image(systemName: "checkmark").foregroundStyle(.tint) }
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(name == family ? .isSelected : [])
    }
}
