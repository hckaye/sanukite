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

    // Both native editors and the reading pane share the same TextKit attributes. A `card` is the text of another note
    // that is drawn as a whole.
    @MainActor func apply(to storage: NSTextStorage, in window: NSRange, markdown: Markdown?,
                          reading: Bool, live: LiveReveal? = nil,
                          embeds: [EmbeddedReading.Block] = [], width: CGFloat = 0, card: Bool = false,
                          formula: (NoteFormula, CGFloat, CGFloat) -> FormulaPicture? = { _, _, _ in nil },
                          picture: (NoteLink, CGFloat) -> NotePicture.State? = { _, _ in nil },
                          note: (NoteLink) -> NoteEmbed? = { _ in nil },
                          folded: (FoldingCallout) -> Bool = { $0.closed }) -> [NSAttributedString.Key: Any] {
        let body = font
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = CGFloat(spacing)
        let foreground = Look.text, accent = Look.jade
        let defaults: [NSAttributedString.Key: Any] = [
            .font: body, .paragraphStyle: paragraph, .foregroundColor: foreground
        ]
        let text = storage.mutableString
        var marks = reading ? nil : live.map { LiveMarks($0) }
        // The lines of a callout that is closed are not there, and nothing in them is drawn.
        var callouts: [FoldingCallout] = []
        if let markdown, reading || live != nil {
            callouts = markdown.callouts(in: window).filter { NSMaxRange($0.body) <= storage.length }
        }
        let shut = callouts.filter { folded($0) && live?.touches($0) != true }
        let closed = LookChange.joined(shut.map(\.body))
        // The blocks that the caret does not touch are drawn. One that looks as it did is left alone, so that a word
        // somewhere else does not measure a table again.
        var drawn: [LiveBlock] = [], kept: [NSRange] = [], tables: [NSRange] = [], notes: [Int: NoteEmbed] = [:]
        func inside(_ ranges: [NSRange], _ range: NSRange) -> Bool {
            let after = ranges.firstPlace { $0.location > range.location }
            return after > 0 && NSMaxRange(range) <= NSMaxRange(ranges[after - 1])
        }
        func stamp(_ block: LiveBlock) -> FoldedBlock.Stamp {
            FoldedBlock.Stamp(typography: self, points: body.pointSize, room: width, missing: markdown?.missing ?? [],
                              note: notes[block.start], source: text.substring(with: block.range), last: block.end + 1 >= text.length)
        }
        if let live, marks != nil {
            for block in markdown?.drawable(in: window) ?? [] where block.end <= storage.length && !live.opens(block) && !inside(closed, block.range) {
                if case .properties = block.kind { continue }
                if case .note(let index) = block.kind, let link = markdown?.links[index] { notes[block.start] = note(link) }
                if ReadingLayout.stays(block, in: storage, stamp: { stamp(block) }) { kept.append(text.paragraphRange(for: block.range)) }
                else {
                    drawn.append(block)
                    if case .table = block.kind { tables.append(block.range) }
                }
            }
        }
        // The properties are drawn while nobody writes in them, and stay plain text otherwise.
        let head = markdown?.properties.flatMap { NSIntersectionRange($0, window).length > 0 && NSMaxRange($0) <= storage.length ? $0 : nil }
        let headDrawn = head.map { reading || live?.shows($0) == false } ?? false
        var properties: [NSRange] = []
        let quoted = embeds.map(\.range)
        storage.beginEditing()
        defer { storage.endEditing() }
        var clean = window.location
        for range in kept {
            if range.location > clean { storage.setAttributes(defaults, range: NSRange(location: clean, length: range.location - clean)) }
            clean = max(clean, NSMaxRange(range))
        }
        if clean < NSMaxRange(window) { storage.setAttributes(defaults, range: NSRange(location: clean, length: NSMaxRange(window) - clean)) }
        var fonts: [String: NoteFont] = [:]
        var markers: [NSRange] = []
        var names: [NSRange] = []
        var rules: [NSRange] = []
        var unread: [NSRange] = []
        // The quotes and brackets of the properties.
        var signs: [NSRange] = []
        // Code between words has a ground of its own, and a block of code has one already.
        var codes: [NSRange] = [], listings: [NSRange] = []
        markdown?.styles(in: window, linked: reading || live != nil) { kind, range in
            if inside(kept, range) { return }
            if kind != "hidden" || range.length < Markdown.shortens, markdown?.isLong(range) == true { return }
            if let head, NSLocationInRange(range.location, head) {
                switch kind {
                case "property": properties.append(range)
                case "link": storage.addAttribute(.foregroundColor, value: accent, range: range)
                case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
                case "hidden" where headDrawn: signs.append(range)
                case "bullet" where headDrawn: ReadingLayout.apply(kind, at: range, to: storage, base: paragraph, accent: accent)
                default: break
                }
                return
            }
            // A cell shows a link by its name, as the reading view does.
            if inside(tables, range) { Self.markers(kind: kind, range: range, text: text) { names.append($0) } }
            if reading {
                Self.markers(kind: kind, range: range, text: text) { markers.append($0) }
            }
            marks?.add(kind, range)
            if kind == "code" { codes.append(range) } else if kind == "block" { listings.append(range) }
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
                if kind == "italic", let face = fonts[kind] {
                    for (place, slanted) in Slant.faces(for: face, in: text, range) { storage.addAttribute(.font, value: slanted, range: place) }
                }
            case "rule" where reading: rules.append(range)
            case "hidden" where reading: markers.append(range)
            case "unread" where reading: unread.append(range)
            case "comment" where !reading: storage.addAttribute(.foregroundColor, value: Look.muted, range: range)
            // The name of a kind that stands for a title begins with a capital letter.
            case "titlecase" where reading || marks?.reveal.shows(range) == false:
                let first = text.rangeOfComposedCharacterSequence(at: range.location), letter = text.substring(with: first).uppercased()
                if letter.utf16.count == first.length { storage.addAttribute(.glyph, value: letter, range: first) }
            case _ where reading && ReadingLayout.kinds.contains(kind):
                ReadingLayout.apply(kind, at: range, to: storage, base: paragraph, accent: accent, embedded: card || inside(quoted, range))
            case "callout-title" where reading || marks != nil:
                ReadingLayout.title(at: range, to: storage, face: emphasis(body, bold: true))
            case _ where (reading || marks != nil) && CalloutMarks.color(kind) != nil:
                ReadingLayout.callout(kind, at: range, to: storage, foreground: foreground)
            case _ where (reading || marks != nil) && CodeColors.all[kind] != nil:
                if let color = CodeColors.all[kind] { storage.addAttribute(.foregroundColor, value: color, range: range) }
            case "footnote" where marks?.reveal.shows(range) == false:
                ReadingLayout.apply(kind, at: range, to: storage, base: paragraph, accent: accent)
            // A quote and a block of code look the same on every line, also on the one with the caret.
            case "quote" where marks != nil, "block" where marks != nil:
                ReadingLayout.apply(kind, at: range, to: storage, base: paragraph, accent: accent)
            case "strike": storage.addAttribute(.strikethroughStyle, value: 1, range: range)
            case "mark": storage.addAttribute(.marked, value: true, range: range)
            case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
            case "link", "tag", "task": storage.addAttribute(.foregroundColor, value: accent, range: range)
            default: break
            }
        }
        if let markdown, !markdown.missing.isEmpty {
            let first = markdown.links.firstPlace { $0.end > window.location }
            for link in markdown.links[first...] {
                guard link.start < NSMaxRange(window) else { break }
                guard markdown.missing.contains(link.target), link.end <= storage.length else { continue }
                let place = NSIntersectionRange(window, NSRange(location: link.start, length: link.end - link.start))
                guard place.length > 0, !inside(kept, place), !markdown.isLong(place) else { continue }
                storage.addAttributes([.foregroundColor: Look.muted, .underlineStyle: 1], range: place)
            }
        }
        if reading || live != nil {
            for range in codes where !listings.contains(where: { NSIntersectionRange($0, range).length > 0 }) {
                storage.addAttribute(.inlineCode, value: true, range: range)
            }
        }
        marks?.finish(in: text)
        if let marks {
            markers = marks.hidden + names
            rules = marks.rules
            for range in marks.clear {
                storage.addAttribute(.foregroundColor, value: foreground.withAlphaComponent(0), range: range)
            }
            for range in marks.bullets { ReadingLayout.apply("bullet", at: range, to: storage, base: paragraph, accent: accent) }
            for range in marks.boxes { ReadingLayout.apply("task", at: range, to: storage, base: paragraph, accent: accent) }
        }
        if let head, headDrawn,
           let line = ReadingLayout.properties(head, names: properties, in: window, storage: storage, clear: hidden(foreground)) { rules.append(line) }
        markers += signs
        // Keep the exact source offsets for selection, search, and link hit tests.
        // A switch back to editing restores the normal attributes in one pass.
        if !markers.isEmpty {
            let attributes = hidden(foreground)
            for range in markers { storage.addAttributes(attributes, range: range) }
        }
        // The name of what cannot be shown stands for its source. What can be shown is drawn over it.
        func nameOnly(_ item: EmbedName) {
            let whole = item.range
            guard NSMaxRange(whole) <= storage.length else { return }
            let before = NSRange(location: item.start, length: item.name.location - item.start)
            let after = NSRange(location: NSMaxRange(item.name), length: item.end - NSMaxRange(item.name))
            // An address can go on beyond the part of a long note that is painted.
            for sign in [before, after] {
                let part = NSIntersectionRange(window, sign)
                if part.length > 0 { storage.addAttributes(hidden(foreground), range: part) }
            }
            guard NSIntersectionRange(window, item.name).length == item.name.length else { return }
            let missing = item.target.map { markdown?.missing.contains($0) == true } ?? false
            storage.addAttributes([.foregroundColor: missing ? Look.muted : accent, .underlineStyle: 1], range: item.name)
            if let font = storage.attribute(.font, at: item.name.location, effectiveRange: nil) as? NoteFont, font.pointSize < 1 {
                storage.addAttribute(.font, value: body, range: item.name)
            }
        }
        for item in markdown?.names(in: window) ?? [] where reading || inside(tables, item.range) { nameOnly(item) }
        for block in drawn { if let item = markdown?.name(at: block.start) { nameOnly(item) } }
        // The character that a name like `&amp;` stands for, and the rest of the name takes no room.
        if let markdown, reading || marks != nil {
            for item in markdown.entities(in: window)
            where item.end <= storage.length && !inside(kept, item.range) && marks?.reveal.shows(item.range) != true {
                let length = item.text.utf16.count
                storage.addAttribute(.glyph, value: item.text, range: NSRange(location: item.start, length: length))
                storage.addAttributes(hidden(foreground), range: NSRange(location: item.start + length, length: item.end - item.start - length))
            }
        }
        // Muted words after the name of a picture that is not there.
        func tellMissing(_ item: EmbedName) {
            guard !card, NSMaxRange(item.name) < item.end else { return }
            let words = NSAttributedString(string: " " + tr("Image not found."), attributes: [.font: body, .foregroundColor: Look.muted])
            let size = CGSize(width: words.size().width.rounded(.up), height: words.size().height.rounded(.up))
            let drawing = LineDrawing([LineDrawing.Piece(text: words, area: CGRect(origin: .zero, size: size))], size: size)
            // On the same line as the name, which it does not make higher.
            drawing.attachment.bounds = CGRect(x: 0, y: body.descender, width: size.width, height: size.height)
            storage.addAttribute(.drawing, value: drawing, range: NSRange(location: NSMaxRange(item.name), length: 1))
        }
        func style(at place: Int) -> NSParagraphStyle {
            storage.attribute(.paragraphStyle, at: place, effectiveRange: nil) as? NSParagraphStyle ?? paragraph
        }
        // The text of another note is narrower.
        func margin(at place: Int) -> CGFloat {
            inside(quoted, NSRange(location: place, length: 0)) ? ReadingLayout.inset + ReadingLayout.outset : 0
        }
        func space(at place: Int) -> CGFloat { max(80, (width > 0 ? width : 600) - style(at: place).headIndent - margin(at: place)) }
        // How wide the picture is on the page, or nil while it is not there.
        func drawFormula(_ item: NoteFormula, inCell: Bool = false) -> CGFloat? {
            let scale: CGFloat = item.heading == 0 ? 1 : item.heading == 1 ? 1.65 : 1.24, room = space(at: item.start)
            guard let picture = formula(item, body.pointSize * 1.12 * scale, room) else {
                if inCell || card || inside(quoted, NSRange(location: item.start, length: item.end - item.start)) {
                    ReadingLayout.plain(item, in: storage, face: codeFont, clear: hidden(foreground))
                }
                return nil
            }
            ReadingLayout.draw(item, picture, to: storage, room: room, clear: hidden(foreground))
            return min(room, picture.size.width)
        }
        // The formulas of a table come before its columns, which make room for them.
        func drawCells(of table: NSRange) -> [Int] {
            let found = (markdown?.math ?? []).filter { $0.start >= table.location && $0.end <= NSMaxRange(table) }
            for item in found { _ = drawFormula(item, inCell: true) }
            return found.map(\.start)
        }
        func drawPicture(_ link: NoteLink) -> CGFloat? {
            let place = NSRange(location: link.start, length: link.end - link.start)
            let wanted = Markdown.pictureWidth(text.substring(with: place) as NSString)
            let room = min(NotePicture.widest, space(at: link.start), wanted ?? .infinity)
            guard let state = picture(link, room) else { return nil }
            guard case .drawn(let found) = state else {
                if let item = markdown?.name(at: link.start) { tellMissing(item) }
                return nil
            }
            ReadingLayout.draw(link, found, to: storage, room: room, exact: wanted != nil, clear: hidden(foreground))
            return (storage.attribute(.picture, at: link.start, effectiveRange: nil) as? PlacedPicture)?.attachment.bounds.width
        }
        if reading {
            var cells: Set<Int> = []
            for table in markdown?.tables ?? [] where NSIntersectionRange(window, NSRange(location: table.start, length: table.end - table.start)).length > 0 {
                let place = NSRange(location: table.start, length: table.end - table.start)
                if inside(closed, place) { continue }
                if NSIntersectionRange(window, place).length == place.length { cells.formUnion(drawCells(of: place)) }
                let base = style(at: table.start)
                let shown = ReadingLayout.draw(table, in: window, storage: storage, base: base, accent: accent,
                                               width: max(0, width - base.headIndent - margin(at: table.start)), wrapping: !card, breaking: !card)
                // A row that is drawn knows its links.
                if let shown, storage.attribute(.drawing, at: table.start, effectiveRange: nil) != nil {
                    let line = (body.ascender - body.descender).rounded(.up)
                    storage.addAttribute(.folded, value: FoldedBlock(alone: true, line: line, columns: shown.columns, cells: shown.cells), range: place)
                }
            }
            for item in markdown?.math ?? [] where item.end <= storage.length && !cells.contains(item.start) && !inside(closed, NSRange(location: item.start, length: item.end - item.start)) {
                let place = NSRange(location: item.start, length: item.end - item.start)
                // A long note paints a part at a time. A formula is drawn only as a whole.
                if NSIntersectionRange(window, place).length == place.length { _ = drawFormula(item) }
            }
            for link in markdown?.pictures(in: text) ?? [] {
                let place = NSRange(location: link.start, length: link.end - link.start)
                if inside(closed, place) { continue }
                if NSIntersectionRange(window, place).length == place.length { _ = drawPicture(link) }
            }
        }
        if let markdown {
            let line = (body.ascender - body.descender).rounded(.up)
            for block in drawn {
                var folded: FoldedBlock?
                switch block.kind {
                case .table(let index):
                    // The pictures of formulas come later, so a table with some is drawn again each time.
                    let base = style(at: block.start), settled = drawCells(of: block.range).isEmpty
                    if let table = ReadingLayout.draw(markdown.tables[index], in: window, storage: storage, base: base, accent: accent,
                                                      width: width > 0 ? width - base.headIndent : 0, wrapping: true, breaking: true) {
                        folded = FoldedBlock(alone: true, line: line, columns: table.columns, cells: table.cells, stamp: settled ? stamp(block) : nil)
                    }
                case .formula(let index):
                    folded = drawFormula(markdown.math[index]).map { FoldedBlock(alone: block.alone, breadth: $0, line: line) }
                case .picture(let index):
                    folded = drawPicture(markdown.links[index]).map { FoldedBlock(alone: block.alone, breadth: $0, line: line) }
                case .note:
                    guard let found = notes[block.start] else { continue }
                    // The name as a link, and below it the text as the reading view shows it.
                    let title: [NSAttributedString.Key: Any] = [.font: body, .foregroundColor: accent, .underlineStyle: 1, .paragraphStyle: paragraph]
                    let base = style(at: block.start), room = space(at: block.start)
                    let words = NSMutableAttributedString(string: NoteEmbed.name(text.substring(with: block.range)) + "\n", attributes: title)
                    let page = NSTextStorage(string: found.shown), all = NSRange(location: 0, length: page.length)
                    _ = apply(to: page, in: all, markdown: found.looks, reading: true,
                              width: room - ReadingLayout.inset - ReadingLayout.outset, card: true,
                              formula: formula, picture: picture, folded: { _ in false })
                    ReadingLayout.embed(all, in: page, accent: accent)
                    words.append(GlyphParagraphs.shown(page, in: all) ?? page)
                    ReadingLayout.groundMarked(words)
                    ReadingLayout.place(LineDrawing.card(words, width: room), at: block.range, base: base, storage: storage, clear: hidden(foreground))
                    // Formulas and pictures come later than the text, so a note with some is drawn again each time.
                    folded = FoldedBlock(alone: true, line: line, stamp: found.waits ? nil : stamp(block))
                case .name, .properties: continue
                }
                guard let folded else { continue }
                storage.addAttribute(.folded, value: folded, range: block.range)
                if block.alone { ReadingLayout.keepLastLine(after: block.range, plain: defaults, storage: storage) }
            }
        }
        if !rules.isEmpty {
            for rule in rules {
                let breadth = max(width - margin(at: rule.location), 120)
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
        for block in embeds {
            let visible = NSIntersectionRange(window, NSRange(location: block.range.location + 1, length: block.range.length - 1))
            if visible.length > 0 { ReadingLayout.embed(visible, in: storage, accent: accent) }
        }
        // Comments, alone or with their lines.
        for range in unread {
            let lines = range.location == text.paragraphRange(for: NSRange(location: range.location, length: 0)).location
                && NSMaxRange(range) == NSMaxRange(text.paragraphRange(for: range))
            if lines { ReadingLayout.vanish(range, storage: storage, clear: hidden(foreground)) }
            else { storage.addAttributes(hidden(foreground), range: range) }
        }
        if !card {
            for callout in callouts where NSLocationInRange(callout.title, window) {
                ReadingLayout.arrow(onLineOf: callout.title, closed: shut.contains(callout), storage: storage)
            }
        }
        for body in closed {
            ReadingLayout.vanish(NSIntersectionRange(body, window), storage: storage, clear: hidden(foreground))
            if !reading { ReadingLayout.keepLastLine(after: body, plain: defaults, storage: storage) }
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
    var configureOnLaunch = false
    /// What a window is to do that was opened for it.
    var waiting: AppCommand?
    #endif
    enum Theme: String, CaseIterable {
        case system, light, dark
        var scheme: ColorScheme? {
            switch self { case .system: return nil; case .light: return .light; case .dark: return .dark }
        }
        var title: String {
            switch self { case .system: return tr("System Default"); case .light: return tr("Light"); case .dark: return tr("Dark") }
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
    @Published var writing: WritingChoices {
        didSet { if writing != oldValue { writing.save(to: defaults) } }
    }
    /// The keys that a person changed, by the English name of their commands. They stay on this device.
    @Published var keys: [String: KeyChord] {
        didSet { if keys != oldValue { defaults.set(try? JSONEncoder().encode(keys), forKey: "shortcuts") } }
    }
    /// The list of the keys waits for one, which must not call its command.
    @Published var recordingKey = false
    #if os(macOS)
    /// The desk of the window that had the keyboard last, for the settings of its vault.
    @Published var front: Desk?
    #endif
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        writing = WritingChoices(defaults)
        keys = Shortcuts.read(defaults)
        language = AppLanguage(rawValue: defaults.string(forKey: AppLanguage.key) ?? "") ?? .system
        theme = Theme(rawValue: defaults.string(forKey: "theme") ?? "") ?? .system
        typography = defaults.data(forKey: "typography").flatMap {
            try? JSONDecoder().decode(NoteTypography.self, from: $0)
        } ?? NoteTypography()
    }
    static let textSizes = 10...40
    /// The widest line where the width of lines is limited: about 38 letters of Japanese.
    var column: CGFloat? { writing.limitsWidth ? typography.font.pointSize * 38 : nil }
    /// Makes the text of the notes larger or smaller, or gives it the default size for 0.
    func resizeText(_ steps: Int, telling desk: Desk?) {
        let wanted = steps == 0 ? NoteTypography().size : typography.size + steps
        let size = min(max(wanted, Self.textSizes.lowerBound), Self.textSizes.upperBound)
        if size != typography.size { typography.size = size }
        desk?.inform(tr("Text Size: {0}", size))
    }
    /// The name of a font, or nothing for the one of the system.
    func family(_ role: FontRole) -> Binding<String> {
        Binding(get: { (role == .text ? self.typography.family : self.typography.codeFamily) ?? "" }, set: { name in
            if role == .text { self.typography.family = name } else { self.typography.codeFamily = name.isEmpty ? nil : name }
        })
    }
    var locale: Locale {
        language == .system ? .autoupdatingCurrent : Locale(identifier: language.rawValue)
    }
}
