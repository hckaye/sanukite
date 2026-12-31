import SwiftUI
#if os(iOS)
import UIKit
typealias NoteFont = UIFont
typealias NoteColor = UIColor
#else
import AppKit
typealias NoteFont = NSFont
typealias NoteColor = NSColor
#endif

struct NoteTypography: Equatable, Codable {
    var family = ""
    var size = 17
    var spacing = 4
    var codeFamily: String?

    @MainActor static var families: [String] {
        #if os(iOS)
        let names = UIFont.familyNames
        #else
        let names = NSFontManager.shared.availableFontFamilies
        #endif
        return names.filter { !$0.hasPrefix(".") }.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    @MainActor var font: NoteFont {
        let points = CGFloat(size)
        #if os(iOS)
        let base = family.isEmpty ? UIFont.systemFont(ofSize: points)
            : UIFont(descriptor: UIFontDescriptor(fontAttributes: [.family: family]), size: points)
        return UIFontMetrics(forTextStyle: .body).scaledFont(for: base)
        #else
        if !family.isEmpty, let result = NSFontManager.shared.font(withFamily: family, traits: [], weight: 5, size: points) {
            return result
        }
        return NSFont.systemFont(ofSize: points)
        #endif
    }

    @MainActor var codeFont: NoteFont {
        guard let codeFamily, !codeFamily.isEmpty else {
            return .monospacedSystemFont(ofSize: font.pointSize, weight: .regular)
        }
        var code = self
        code.family = codeFamily
        return code.font
    }

    @MainActor private func emphasis(_ base: NoteFont, bold: Bool, scale: CGFloat = 1) -> NoteFont {
        let points = base.pointSize * scale
        #if os(iOS)
        if let descriptor = base.fontDescriptor.withSymbolicTraits(bold ? .traitBold : .traitItalic) {
            return UIFont(descriptor: descriptor, size: points)
        }
        return bold ? UIFont.boldSystemFont(ofSize: points) : UIFont.italicSystemFont(ofSize: points)
        #else
        let manager = NSFontManager.shared
        return manager.convert(manager.convert(base, toSize: points), toHaveTrait: bold ? .boldFontMask : .italicFontMask)
        #endif
    }

    // Both native editors and the reading pane share the same TextKit attributes.
    @MainActor func apply(to storage: NSTextStorage, in window: NSRange, markdown: Markdown?,
                          reading: Bool, embeds: [EmbeddedReading.Block] = [], width: CGFloat = 0,
                          formula: (NoteFormula, CGFloat, CGFloat) -> FormulaPicture? = { _, _, _ in nil },
                          picture: (NoteLink, CGFloat) -> NotePicture.State? = { _, _ in nil }) -> [NSAttributedString.Key: Any] {
        let body = font
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = CGFloat(spacing)
        #if os(iOS)
        let foreground = UIColor.label, accent = Look.jade
        #else
        let foreground = NSColor.textColor, accent = Look.jade
        #endif
        let defaults: [NSAttributedString.Key: Any] = [
            .font: body, .paragraphStyle: paragraph, .foregroundColor: foreground
        ]
        storage.beginEditing()
        defer { storage.endEditing() }
        storage.setAttributes(defaults, range: window)
        var fonts: [String: NoteFont] = [:]
        var markers: [NSRange] = []
        var rules: [NSRange] = []
        markdown?.styles(in: window, reading: reading) { kind, range in
            if reading {
                Self.markers(kind: kind, range: range, text: storage.mutableString) { markers.append($0) }
            }
            switch kind {
            case "heading1", "heading2", "heading3", "heading4", "heading5", "heading6", "strong", "italic", "code":
                if fonts[kind] == nil {
                    switch kind {
                    case "italic": fonts[kind] = emphasis(body, bold: false)
                    case "code": fonts[kind] = codeFont
                    default:
                        let scale: CGFloat = kind == "heading1" ? 1.65 : kind == "strong" ? 1 : 1.24
                        fonts[kind] = emphasis(body, bold: true, scale: scale)
                    }
                }
                if let face = fonts[kind] { storage.addAttribute(.font, value: face, range: range) }
            case "rule" where reading: rules.append(range)
            case "hidden" where reading: markers.append(range)
            case _ where reading && ReadingLayout.kinds.contains(kind):
                ReadingLayout.apply(kind, at: range, to: storage, base: paragraph, accent: accent)
            case "callout-title" where reading:
                ReadingLayout.title(at: range, to: storage, face: emphasis(body, bold: true))
            case _ where reading && CalloutMarks.color(kind) != nil:
                ReadingLayout.callout(kind, at: range, to: storage, foreground: foreground)
            case _ where reading && CodeColors.all[kind] != nil:
                if let color = CodeColors.all[kind] { storage.addAttribute(.foregroundColor, value: color, range: range) }
            case "strike": storage.addAttribute(.strikethroughStyle, value: 1, range: range)
            case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
            case "link", "tag", "quote", "task": storage.addAttribute(.foregroundColor, value: accent, range: range)
            default: break
            }
        }
        // Keep the exact source offsets for selection, search, and link hit tests.
        // A switch back to editing restores the normal attributes in one pass.
        if !markers.isEmpty {
            let attributes = hidden(foreground)
            for range in markers { storage.addAttributes(attributes, range: range) }
        }
        if reading {
            for table in markdown?.tables ?? [] where NSIntersectionRange(window, NSRange(location: table.start, length: table.end - table.start)).length > 0 {
                ReadingLayout.draw(table, in: window, storage: storage, base: paragraph, accent: accent, width: width)
            }
            for item in markdown?.math ?? [] where item.end <= storage.length {
                let place = NSRange(location: item.start, length: item.end - item.start)
                // A long note paints a part at a time. A formula is drawn only as a whole.
                guard NSIntersectionRange(window, place).length == place.length else { continue }
                let scale: CGFloat = item.heading == 0 ? 1 : item.heading == 1 ? 1.65 : 1.24
                let indent = (storage.attribute(.paragraphStyle, at: item.start, effectiveRange: nil) as? NSParagraphStyle)?.headIndent ?? 0
                let room = max(80, (width > 0 ? width : 600) - indent)
                if let picture = formula(item, body.pointSize * 1.12 * scale, room) {
                    ReadingLayout.draw(item, picture, to: storage, room: room, clear: hidden(foreground))
                }
            }
            for link in markdown?.pictures(in: storage.mutableString) ?? [] {
                let place = NSRange(location: link.start, length: link.end - link.start)
                guard NSIntersectionRange(window, place).length == place.length else { continue }
                let indent = (storage.attribute(.paragraphStyle, at: link.start, effectiveRange: nil) as? NSParagraphStyle)?.headIndent ?? 0
                let wanted = Markdown.pictureWidth(storage.mutableString.substring(with: place) as NSString)
                let room = min(NotePicture.widest, max(80, (width > 0 ? width : 600) - indent), wanted ?? .infinity)
                if let state = picture(link, room) {
                    ReadingLayout.draw(link, state, to: storage, room: room, exact: wanted != nil, clear: hidden(foreground),
                                       name: [.font: body, .foregroundColor: accent, .underlineStyle: 1])
                }
            }
            let breadth = max(width, 120)
            for rule in rules {
                // A thin line of the background, as wide as the text.
                let flat = NSMutableParagraphStyle()
                flat.paragraphSpacingBefore = 9
                flat.paragraphSpacing = 9
                var line = hidden(foreground)
                line[.font] = NoteFont.systemFont(ofSize: 1)
                line[.paragraphStyle] = flat
                storage.addAttributes(line, range: storage.mutableString.paragraphRange(for: rule))
                storage.addAttribute(.backgroundColor, value: foreground.withAlphaComponent(0.28), range: rule)
                storage.addAttribute(.kern, value: breadth - 4, range: NSRange(location: rule.location, length: 1))
            }
        }
        if !embeds.isEmpty {
            let inset = NSMutableParagraphStyle()
            inset.lineSpacing = paragraph.lineSpacing
            inset.firstLineHeadIndent = 14
            inset.headIndent = 14
            inset.tailIndent = -8
            var attributes = defaults
            attributes[.paragraphStyle] = inset
            attributes[.backgroundColor] = accent.withAlphaComponent(0.09)
            for block in embeds {
                let body = NSRange(location: block.range.location + 1, length: block.range.length - 1)
                let visible = NSIntersectionRange(window, body)
                if visible.length > 0 { storage.setAttributes(attributes, range: visible) }
            }
        }
        return defaults
    }

    private func hidden(_ foreground: NoteColor) -> [NSAttributedString.Key: Any] {
        [.font: NoteFont.systemFont(ofSize: 0.1), .foregroundColor: foreground.withAlphaComponent(0),
         .underlineStyle: 0, .strikethroughStyle: 0]
    }

    private static func markers(kind: String, range: NSRange, text: NSString, hide: (NSRange) -> Void) {
        guard range.length > 1 else { return }
        let start = range.location, end = NSMaxRange(range)
        func prefix(_ count: Int) { hide(NSRange(location: start, length: count)) }
        func suffix(_ count: Int) { hide(NSRange(location: end - count, length: count)) }
        if kind.hasPrefix("heading") {
            var offset = start
            while offset < end && text.character(at: offset) == 35 { offset += 1 }
            if offset > start && offset < end && text.character(at: offset) == 32 {
                prefix(offset - start + 1)
            }
        } else if kind == "link" {
            let raw = text.substring(with: range) as NSString
            let image = raw.hasPrefix("!") ? 1 : 0
            if (raw.hasPrefix("[[") || raw.hasPrefix("![[")) && raw.hasSuffix("]]") {
                let pipe = raw.range(of: "|").location
                prefix(pipe == NSNotFound ? 2 + image : pipe + 1)
                suffix(2)
            } else if raw.hasSuffix(")") && !raw.contains(":") {
                let split = raw.range(of: "](", options: .backwards)
                if split.location != NSNotFound && split.location > 1 + image {
                    prefix(1 + image)
                    suffix(range.length - split.location)
                }
            }
        } else if ["strong", "italic", "strike", "code"].contains(kind) {
            var count = kind == "strong" || kind == "strike" ? 2 : 1
            if kind == "code" {
                while count < range.length && text.character(at: start + count) == 96 { count += 1 }
            }
            guard 2 * count < range.length,
                  text.substring(with: NSRange(location: start, length: count)) ==
                    text.substring(with: NSRange(location: end - count, length: count)) else { return }
            prefix(count)
            suffix(count)
        }
    }
}

@MainActor final class EditorPreferences: ObservableObject {
    #if os(macOS)
    let assistantPanels = NSHashTable<AssistantPanel>.weakObjects()
    var configureOnLaunch = false
    #endif
    enum Theme: String, CaseIterable {
        case system, light, dark
        var scheme: ColorScheme? {
            switch self { case .system: return nil; case .light: return .light; case .dark: return .dark }
        }
        var title: String {
            switch self { case .system: return tr("System"); case .light: return tr("Light"); case .dark: return tr("Dark") }
        }
    }
    private let defaults: UserDefaults
    @Published var language: AppLanguage {
        didSet { defaults.set(language.rawValue, forKey: AppLanguage.key) }
    }
    @Published var theme: Theme {
        didSet { defaults.set(theme.rawValue, forKey: "theme") }
    }
    @Published var typography: NoteTypography {
        didSet { defaults.set(try? JSONEncoder().encode(typography), forKey: "typography") }
    }
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        language = AppLanguage(rawValue: defaults.string(forKey: AppLanguage.key) ?? "") ?? .system
        theme = Theme(rawValue: defaults.string(forKey: "theme") ?? "") ?? .system
        typography = defaults.data(forKey: "typography").flatMap {
            try? JSONDecoder().decode(NoteTypography.self, from: $0)
        } ?? NoteTypography()
    }
    static let textSizes = 10...40
    /// Makes the text of the notes larger or smaller, or gives it the default size for 0.
    func resizeText(_ steps: Int, telling desk: Desk?) {
        let wanted = steps == 0 ? NoteTypography().size : typography.size + steps
        let size = min(max(wanted, Self.textSizes.lowerBound), Self.textSizes.upperBound)
        if size != typography.size { typography.size = size }
        desk?.inform(tr("Text Size: {0}", size))
    }
    var locale: Locale {
        language == .system ? .autoupdatingCurrent : Locale(identifier: language.rawValue)
    }
}

struct EditorSettings: View {
    var desk: Desk? = nil
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var fontRole: FontRole?
    @State private var search = ""
    private let defaults = NoteTypography()

    private enum FontRole: String, Identifiable {
        case text = "Text Font", code = "Code Font"
        var id: String { rawValue }
        var fallback: String { self == .text ? tr("System Font") : tr("System Monospaced Font") }
    }

    private func family(_ role: FontRole) -> Binding<String> {
        if role == .text { return $preferences.typography.family }
        return Binding(get: { preferences.typography.codeFamily ?? "" },
                       set: { preferences.typography.codeFamily = $0.isEmpty ? nil : $0 })
    }

    private func matches(_ keys: String...) -> Bool {
        let term = search.trimmingCharacters(in: .whitespacesAndNewlines)
        return term.isEmpty || keys.contains { $0.localizedCaseInsensitiveContains(term) || tr($0).localizedCaseInsensitiveContains(term) }
    }

    var body: some View {
        let general = matches("General", "Appearance", "Language")
        let editor = matches("Editor", "Text Font", "Code Font", "Font Size · {0} pt", "Line Spacing · {0} pt", "Reset Typography")
        #if os(macOS)
        let other = matches("AI Panel", "OpenAI-compatible API", "API Settings")
        #else
        let other = matches("Vaults", "Manage Vaults", "Daily Notes and Templates", "Sync Settings", "Remove Ads or Restore Purchase")
        #endif
        let help = matches("Help", "Keyboard Shortcuts", "Manual", "Licences of the Parts", "Version")
        VStack(spacing: 0) {
            TextField(tr("Search Settings"), text: $search)
                .textFieldStyle(.roundedBorder).autocorrectionDisabled()
                .padding(.horizontal).padding(.vertical, 8)
            Form {
                if general { generalSection }
                if editor { editorSection }
                #if os(macOS)
                if other { Section(tr("AI Panel")) { APISettingsButton() } }
                #else
                if let desk, other {
                    Section(tr("Vaults")) {
                        if matches("Vaults", "Manage Vaults") { Button(tr("Manage Vaults")) { desk.present(.vault) } }
                        if matches("Vaults", "Daily Notes and Templates") {
                            Button(tr("Daily Notes and Templates")) { desk.present(.noteOptions) }
                        }
                        if matches("Vaults", "Sync Settings") { Button(tr("Sync Settings")) { desk.present(.sync) } }
                        if matches("Remove Ads or Restore Purchase") {
                            Button(tr("Remove Ads or Restore Purchase")) { desk.present(.ads) }
                        }
                    }
                }
                #endif
                if help { HelpSection() }
                if !general && !editor && !other && !help { Text(tr("No results")).foregroundStyle(.muted) }
            }.formStyle(.grouped)
        }
        .sheet(item: $fontRole) { role in
            FontPicker(title: tr(role.rawValue), defaultName: role.fallback, family: family(role))
        }
    }

    private var generalSection: some View {
        Section(tr("General")) {
            if matches("General", "Language") {
                HStack {
                    Picker(tr("Language"), selection: $preferences.language) {
                        ForEach(AppLanguage.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    reset(tr("Language"), preferences.language != .system) { preferences.language = .system }
                }
            }
            if matches("General", "Appearance") {
                HStack {
                    Picker(tr("Appearance"), selection: $preferences.theme) {
                        ForEach(EditorPreferences.Theme.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    reset(tr("Appearance"), preferences.theme != .system) { preferences.theme = .system }
                }
            }
        }
    }

    private var editorSection: some View {
        Section(tr("Editor")) {
            if matches("Editor", "Text Font") { fontRow(.text) }
            if matches("Editor", "Code Font") { fontRow(.code) }
            if matches("Editor", "Font Size · {0} pt") {
                HStack {
                    Stepper(tr("Font Size · {0} pt", preferences.typography.size),
                            value: $preferences.typography.size, in: EditorPreferences.textSizes)
                    reset(tr("Font Size"), preferences.typography.size != defaults.size) {
                        preferences.typography.size = defaults.size
                    }
                }
            }
            if matches("Editor", "Line Spacing · {0} pt") {
                HStack {
                    Stepper(tr("Line Spacing · {0} pt", preferences.typography.spacing),
                            value: $preferences.typography.spacing, in: 0...18)
                    reset(tr("Line Spacing"), preferences.typography.spacing != defaults.spacing) {
                        preferences.typography.spacing = defaults.spacing
                    }
                }
            }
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
            if preferences.typography != defaults {
                Button(tr("Reset Typography")) { preferences.typography = defaults }
            }
        }
    }

    private func fontRow(_ role: FontRole) -> some View {
        let name = family(role)
        let title = tr(role.rawValue)
        let current = name.wrappedValue.isEmpty ? role.fallback : name.wrappedValue
        let identifier = role == .text ? "editor.font" : "editor.codeFont"
        let restore = reset(title, !name.wrappedValue.isEmpty) { name.wrappedValue = "" }
        #if os(iOS)
        return HStack {
            Button { fontRole = role } label: {
                HStack {
                    Text(title)
                    Spacer()
                    Text(verbatim: current).foregroundStyle(.tint).lineLimit(1)
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier(identifier)
            restore
        }
        #else
        return LabeledContent(title) {
            Button(current) { fontRole = role }
                .buttonStyle(.borderless).lineLimit(1)
                .accessibilityIdentifier(identifier)
            restore
        }
        #endif
    }

    @ViewBuilder private func reset(_ name: String, _ changed: Bool, _ action: @escaping () -> Void) -> some View {
        if changed {
            Button(action: action) { Image(systemName: "arrow.counterclockwise") }
                .buttonStyle(.borderless)
                .accessibilityLabel(tr("Reset {0}", name)).help(tr("Reset {0}", name))
        }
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
            .searchable(text: $search, prompt: Text(tr("Search Fonts")))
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
