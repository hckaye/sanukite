import SwiftUI

/// The keys of the commands, by the English name that the command has in the palette and the menus.
enum Shortcuts {
    static let manual = URL(string: "https://github.com/hckaye/sanukite/blob/main/docs/apple.md")
    struct Row: Identifiable {
        let name, keys: String
        var id: String { name }
    }
    static let rows = list()
    private static func list() -> [Row] {
        var rows = [
            row("New Note", "⌘N"), row("New Window", "⇧⌘N"), row("New Tab", "⌘T"),
            row("Open Note", "⌘O"), row("Search Vault", "⇧⌘F"), row("Commands", "⌘P"), row("Save", "⌘S"),
            row("Close Tab", "⌥⌘W"), row("Reopen Closed Tab", "⇧⌘T"), row("Next Tab", "⌃⇥"), row("Previous Tab", "⌃⇧⇥"),
            row("Back", "⌘["), row("Forward", "⌘]"),
            row("Live Preview", "⌘1"), row("Source Mode", "⌘2"), row("Reading View", "⌘3")
        ]
        #if os(macOS)
        rows += [
            row("Split Preview", "⇧⌘E"), row("Toggle Sidebar", "⌃⌘S"), row("Properties", "⌘;"),
            row("Find Next", "⌘G"), row("Settings", "⌘,"), row("Keyboard Shortcuts", "⌘/")
        ]
        #endif
        rows += [
            row("Focus Mode", "⌃⇧⌘F"), row("Outline and Links", "⇧⌘O"),
            row("Find in Note", "⌘F"), row("Replace", "⌥⌘F"), row("Suggested Changes", "⇧⌘P"), row("Sync", "⌘R"),
            row("Insert Link", "⌘K"), row("Insert Task", "⇧⌘L"), row("Toggle Task or Follow Link", "⌘↩")
        ]
        for style in NoteStyle.allCases {
            if let keys = style.keyLabel { rows.append(row(style.name, keys)) }
        }
        rows += [
            row("Indent", "⇥"), row("Outdent", "⇧⇥"),
            row("Larger Text", "⌘+"), row("Smaller Text", "⌘−"), row("Default Text Size", "⌘0")
        ]
        return rows
    }
    private static func row(_ name: String, _ keys: String) -> Row { Row(name: name, keys: keys) }
    static func keys(for name: String) -> String? { rows.first { $0.name == name }?.keys }
}

extension NoteStyle {
    var keyLabel: String? {
        guard let key else { return nil }
        let option = key.more.contains(.option) ? "⌥" : "", shift = key.more.contains(.shift) ? "⇧" : ""
        return option + shift + "⌘" + String(key.input).uppercased()
    }
}

struct ShortcutList: View {
    @State private var query = ""
    var body: some View {
        let words = query.lowercased().split(separator: " ")
        let rows = Shortcuts.rows.filter { row in
            let text = (tr(row.name) + " " + row.name + " " + row.keys).lowercased()
            return words.allSatisfy { text.contains($0) }
        }
        VStack(spacing: 0) {
            TextField(tr("Search Shortcuts"), text: $query)
                .textFieldStyle(.roundedBorder).autocorrectionDisabled()
                .padding(.horizontal).padding(.vertical, 8)
            List(rows) { row in
                HStack {
                    Text(tr(row.name))
                    Spacer()
                    Text(verbatim: row.keys).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
            }
            .overlay { if rows.isEmpty { Text(tr("No results")).foregroundStyle(.secondary) } }
        }
    }
}

/// The help of the settings: the keys, the manual, and what the app is made of.
struct HelpSection: View {
    private enum Page: String, Identifiable {
        case shortcuts = "Keyboard Shortcuts", licences = "Licences of the Parts"
        var id: String { rawValue }
    }
    @State private var page: Page?
    private var version: String {
        let info = Bundle.main.infoDictionary
        return [info?["CFBundleShortVersionString"] as? String, (info?["CFBundleVersion"] as? String).map { "(" + $0 + ")" }]
            .compactMap { $0 }.joined(separator: " ")
    }
    var body: some View {
        Section(tr("Help")) {
            Button(tr("Keyboard Shortcuts")) { page = .shortcuts }
                .sheet(item: $page) { page in
                    NavigationStack {
                        Group {
                            if page == .shortcuts { ShortcutList() } else { Licences() }
                        }
                        .navigationTitle(tr(page.rawValue))
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("Close")) { self.page = nil } } }
                    }
                    #if os(macOS)
                    .frame(minWidth: 460, minHeight: 500)
                    #endif
                }
            if let manual = Shortcuts.manual { Link(tr("Manual"), destination: manual) }
            Button(tr("Licences of the Parts")) { page = .licences }
            LabeledContent(tr("Version"), value: version)
            Text(tr("Notes stay on your devices as Markdown files. Sync and AI are used only when you set them up."))
                .font(.footnote).foregroundStyle(.secondary)
        }
    }
}

private struct Licences: View {
    @State private var lines: [Substring]?
    var body: some View {
        Group {
            if let lines {
                // The list is long, so only the lines on the screen are laid out.
                List(lines.indices, id: \.self) { index in
                    Text(verbatim: String(lines[index])).font(.caption.monospaced()).textSelection(.enabled)
                        .listRowSeparator(.hidden)
                }
                .overlay {
                    if lines.isEmpty { Text(tr("This build has no list. Packages of Sanukite contain it.")).padding() }
                }
            } else { ProgressView() }
        }
        .task {
            lines = await Task.detached { () -> [Substring] in
                guard let file = Bundle.main.url(forResource: "THIRD-PARTY-NOTICES", withExtension: "txt"),
                      let text = try? String(contentsOf: file, encoding: .utf8) else { return [] }
                return text.split(separator: "\n", omittingEmptySubsequences: false)
            }.value
        }
    }
}
