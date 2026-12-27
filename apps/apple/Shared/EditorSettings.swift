import SwiftUI
#if os(iOS)
import UIKit
typealias NoteFont = UIFont
#else
import AppKit
typealias NoteFont = NSFont
#endif

struct NoteTypography: Equatable, Codable {
    var family = ""
    var size = 17
    var spacing = 4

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
                          reading: Bool) -> [NSAttributedString.Key: Any] {
        let body = font
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = CGFloat(spacing)
        #if os(iOS)
        let foreground = UIColor.label, accent = UIColor.systemTeal
        #else
        let foreground = NSColor.textColor, accent = NSColor.systemTeal
        #endif
        let defaults: [NSAttributedString.Key: Any] = [
            .font: body, .paragraphStyle: paragraph, .foregroundColor: foreground
        ]
        storage.beginEditing()
        defer { storage.endEditing() }
        storage.setAttributes(defaults, range: window)
        var fonts: [String: NoteFont] = [:]
        var markers: [NSRange] = []
        markdown?.styles(in: window, reading: reading) { kind, range in
            if reading {
                Self.markers(kind: kind, range: range, text: storage.mutableString) { markers.append($0) }
            }
            switch kind {
            case "heading1", "heading2", "heading3", "heading4", "heading5", "heading6", "strong", "italic", "code":
                if fonts[kind] == nil {
                    switch kind {
                    case "italic": fonts[kind] = emphasis(body, bold: false)
                    case "code": fonts[kind] = .monospacedSystemFont(ofSize: body.pointSize, weight: .regular)
                    default:
                        let scale: CGFloat = kind == "heading1" ? 1.65 : kind == "strong" ? 1 : 1.24
                        fonts[kind] = emphasis(body, bold: true, scale: scale)
                    }
                }
                if let face = fonts[kind] { storage.addAttribute(.font, value: face, range: range) }
            case "strike": storage.addAttribute(.strikethroughStyle, value: 1, range: range)
            case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
            case "link", "tag", "quote", "task": storage.addAttribute(.foregroundColor, value: accent, range: range)
            default: break
            }
        }
        // Keep the exact source offsets for selection, search, and link hit tests.
        // A switch back to editing restores the normal attributes in one pass.
        if !markers.isEmpty {
            let hidden: [NSAttributedString.Key: Any] = [
                .font: NoteFont.systemFont(ofSize: 0.1), .foregroundColor: foreground.withAlphaComponent(0),
                .underlineStyle: 0, .strikethroughStyle: 0
            ]
            for range in markers { storage.addAttributes(hidden, range: range) }
        }
        return defaults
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
    var locale: Locale {
        language == .system ? .autoupdatingCurrent : Locale(identifier: language.rawValue)
    }
}

struct EditorSettings: View {
    var desk: Desk? = nil
    @EnvironmentObject private var preferences: EditorPreferences
    @State private var showFonts = false
    var body: some View {
        Form {
            Section(tr("General")) {
                Picker(tr("Language"), selection: $preferences.language) {
                    ForEach(AppLanguage.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                Picker(tr("Appearance"), selection: $preferences.theme) {
                    ForEach(EditorPreferences.Theme.allCases, id: \.self) { Text($0.title).tag($0) }
                }
            }
            Section(tr("Editor")) {
                LabeledContent(tr("Text Font")) {
                    Button(preferences.typography.family.isEmpty ? tr("System Font") : preferences.typography.family) {
                        showFonts = true
                    }
                    .lineLimit(1)
                    .accessibilityIdentifier("editor.font")
                }
                Stepper(tr("Font Size · {0} pt", preferences.typography.size),
                        value: $preferences.typography.size, in: 10...40)
                Stepper(tr("Line Spacing · {0} pt", preferences.typography.spacing),
                        value: $preferences.typography.spacing, in: 0...18)
                Text(verbatim: tr("Aa Bb Cc · 0123\nThe quick brown fox"))
                    .font(Font(preferences.typography.font))
                    .lineSpacing(CGFloat(preferences.typography.spacing))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 6)
                    .accessibilityLabel(tr("Font Preview"))
                Button(tr("Reset Typography")) { preferences.typography = NoteTypography() }
                    .disabled(preferences.typography == NoteTypography())
            }
            #if os(macOS)
            Section(tr("AI Panel")) { APISettingsButton() }
            #endif
            if let desk {
                Section(tr("Vaults")) {
                    Button(tr("Manage Vaults")) { desk.present(.vault) }
                    Button(tr("Sync Settings")) { desk.present(.sync) }
                }
                #if os(iOS)
                Section {
                    Button(tr("Remove Ads or Restore Purchase")) { desk.present(.ads) }
                }
                #endif
            }
        }
        .formStyle(.grouped)
        .sheet(isPresented: $showFonts) { FontPicker(family: $preferences.typography.family) }
    }
}

private struct FontPicker: View {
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
            .navigationTitle(tr("Text Font"))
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
                Text(name.isEmpty ? tr("System Font") : name)
                Spacer()
                if !name.isEmpty { Text(verbatim: "Aa").font(.custom(name, size: 18)) }
                if name == family { Image(systemName: "checkmark").foregroundStyle(.tint) }
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(name == family ? .isSelected : [])
    }
}
