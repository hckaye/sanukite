import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

extension NSAttributedString.Key {
    /// The character to draw in place of one character of the source.
    static let glyph = NSAttributedString.Key("app.sanukite.glyph")
    /// Words that are marked as with a pen.
    static let marked = NSAttributedString.Key("app.sanukite.marked")
}

/// Shows a bullet, a check box, a formula or a picture in place of its Markdown. The text storage keeps the source,
/// and both have the same length, so every offset stays valid.
final class GlyphParagraphs: NSObject, NSTextContentStorageDelegate {
    func textContentStorage(_ textContentStorage: NSTextContentStorage, textParagraphWith range: NSRange) -> NSTextParagraph? {
        guard let source = textContentStorage.textStorage, NSMaxRange(range) <= source.length else { return nil }
        return Self.shown(source, in: range).map { NSTextParagraph(attributedString: $0) }
    }
    /// A part of the text as it is drawn, or nil where that is the source itself.
    static func shown(_ source: NSAttributedString, in range: NSRange) -> NSMutableAttributedString? {
        var changes: [(NSRange, String)] = []
        source.enumerateAttribute(.glyph, in: range) { value, place, _ in
            if let value = value as? String, place.length == value.utf16.count { changes.append((place, value)) }
        }
        var formulas: [(Int, PlacedFormula)] = []
        source.enumerateAttribute(.formula, in: range) { value, place, _ in
            if let value = value as? PlacedFormula { formulas.append((place.location - range.location, value)) }
        }
        var pictures: [(Int, PlacedPicture)] = []
        source.enumerateAttribute(.picture, in: range) { value, place, _ in
            if let value = value as? PlacedPicture { pictures.append((place.location - range.location, value)) }
        }
        var drawings: [(Int, LineDrawing)] = []
        source.enumerateAttribute(.drawing, in: range) { value, place, _ in
            if let value = value as? LineDrawing { drawings.append((place.location - range.location, value)) }
        }
        guard !changes.isEmpty || !formulas.isEmpty || !pictures.isEmpty || !drawings.isEmpty else { return nil }
        let shown = NSMutableAttributedString(attributedString: source.attributedSubstring(from: range))
        for (place, value) in changes {
            shown.replaceCharacters(in: NSRange(location: place.location - range.location, length: place.length), with: value)
        }
        for (at, formula) in formulas {
            let place = NSRange(location: at, length: 1)
            shown.replaceCharacters(in: place, with: "\u{FFFC}")
            shown.addAttribute(.attachment, value: formula.picture.attachment(in: formula.room), range: place)
        }
        for (at, placed) in pictures {
            let place = NSRange(location: at, length: 1)
            shown.replaceCharacters(in: place, with: "\u{FFFC}")
            shown.addAttribute(.attachment, value: placed.attachment, range: place)
        }
        for (at, drawing) in drawings {
            let place = NSRange(location: at, length: 1)
            shown.replaceCharacters(in: place, with: "\u{FFFC}")
            shown.addAttribute(.attachment, value: drawing.attachment, range: place)
        }
        return shown
    }
}

/// The colours of code on a light and on a dark page. Every client uses the same ones.
enum CodeColors {
    static let all: [String: NoteColor] = [
        "code-keyword": pair(0x8A2FA8, 0xD6A5EF),
        "code-string": pair(0x2B6A2B, 0xA3D39C),
        "code-comment": pair(0x5C6763, 0x9AA7A1),
        "code-number": pair(0x8F4300, 0xF0B37E),
        "code-name": pair(0x1D5A9E, 0x92C1F5),
        "code-added": pair(0x2B6A2B, 0xA3D39C),
        "code-removed": pair(0xB3261E, 0xFF9D94),
    ]
    static let teal = pair(0x0B6B5E, 0x7ED9C8)
    /// `strong` are the colours for somebody who asked the system for more contrast.
    static func pair(_ light: Int, _ dark: Int, opacity: (light: CGFloat, dark: CGFloat) = (1, 1),
                     strong: (light: Int, dark: Int)? = nil) -> NoteColor {
        func color(dark isDark: Bool, clear: Bool) -> NoteColor {
            let found: (light: Int, dark: Int) = clear ? (strong ?? (light: light, dark: dark)) : (light: light, dark: dark)
            let value = isDark ? found.dark : found.light
            return NoteColor(red: CGFloat(value >> 16) / 255, green: CGFloat(value >> 8 & 255) / 255,
                             blue: CGFloat(value & 255) / 255, alpha: isDark ? opacity.dark : opacity.light)
        }
        #if os(iOS)
        return UIColor { color(dark: $0.userInterfaceStyle == .dark, clear: $0.accessibilityContrast == .high) }
        #else
        return NSColor(name: nil) { look in
            color(dark: look.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua,
                  clear: NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
        }
        #endif
    }
}

/// Lists, quotes, code blocks and tables of the reading view, by attributes alone.
@MainActor enum ReadingLayout {
    static let kinds: Set<String> = ["item1", "item2", "item3", "item4", "item5", "item6", "continued",
                                     "bullet", "task", "footnote", "quote", "block"]
    private static let level: CGFloat = 20, hang: CGFloat = 14, padding: CGFloat = 10
    /// How strong the ground of code is, and on the ground that another note has already.
    static let ground: CGFloat = 0.09, deepGround: CGFloat = 0.18

    static func apply(_ kind: String, at range: NSRange, to storage: NSTextStorage,
                      base: NSParagraphStyle, accent: NoteColor, embedded: Bool = false) {
        func indent(_ lines: NSRange? = nil, _ change: (NSMutableParagraphStyle) -> Void) {
            let current = storage.attribute(.paragraphStyle, at: range.location, effectiveRange: nil) as? NSParagraphStyle ?? base
            guard let style = current.mutableCopy() as? NSMutableParagraphStyle else { return }
            change(style)
            // The first character sets the style of a line. Only a quote inside another one starts after it.
            storage.addAttribute(.paragraphStyle, value: style, range: lines ?? range)
        }
        switch kind {
        case "bullet":
            storage.addAttribute(.glyph, value: "•", range: NSRange(location: range.location, length: 1))
        case "task":
            storage.addAttribute(.foregroundColor, value: accent, range: range)
            // The span can include the list marker, the box is always its last three characters.
            guard range.length >= 3 else { return }
            let box = NSRange(location: NSMaxRange(range) - 3, length: 3)
            let done = storage.mutableString.character(at: box.location + 1) != 32
            // The letter keeps the room and tells a screen reader. Fonts have the two boxes in two sizes, so they are drawn.
            storage.addAttributes([.glyph: done ? "☑" : "☐", .box: done, .foregroundColor: accent.withAlphaComponent(0)],
                                  range: NSRange(location: box.location, length: 1))
            storage.addAttributes([.font: NoteFont.systemFont(ofSize: 0.1), .foregroundColor: accent.withAlphaComponent(0)],
                                  range: NSRange(location: box.location + 1, length: 2))
        case "footnote":
            storage.addAttribute(.foregroundColor, value: accent, range: range)
            if let font = storage.attribute(.font, at: range.location, effectiveRange: nil) as? NoteFont {
                storage.addAttribute(.font, value: NoteFont.systemFont(ofSize: font.pointSize * 0.75), range: range)
                storage.addAttribute(.baselineOffset, value: font.pointSize * 0.3, range: range)
            }
        case "quote":
            let lines = storage.mutableString.paragraphRange(for: range)
            let around = (storage.attribute(.quoted, at: range.location, effectiveRange: nil) as? QuoteBars)?.count ?? 0
            storage.addAttribute(.quoted, value: QuoteBars(around + 1), range: lines)
            indent(lines) { $0.firstLineHeadIndent += CalloutMarks.inset; $0.headIndent += CalloutMarks.inset }
        case "block":
            if embedded { storage.addAttribute(.backgroundColor, value: accent.withAlphaComponent(deepGround), range: range) }
            else { storage.addAttribute(.listing, value: padding, range: storage.mutableString.paragraphRange(for: range)) }
            indent { $0.firstLineHeadIndent += padding; $0.headIndent += padding }
        case "continued":
            indent { $0.firstLineHeadIndent = $0.headIndent }
        default:
            // Six levels. A nested item starts from the style of the item around it.
            indent { $0.firstLineHeadIndent += level; $0.headIndent = $0.firstLineHeadIndent + hang }
        }
    }

    /// Lines the columns up. The space in front of a cell is added to the hidden bar before it. With `wrapping`, the
    /// columns of a table that is too wide wrap. With `breaking`, a cell can have lines of its own. Returns the left
    /// edges of the columns and the text of the cells, from the start of the table.
    @discardableResult
    static func draw(_ table: NoteTable, in window: NSRange, storage: NSTextStorage, base: NSParagraphStyle,
                     accent: NoteColor, width: CGFloat, wrapping: Bool = false, breaking: Bool = false) -> (columns: [CGFloat], cells: [[NSRange]])? {
        let text = storage.mutableString
        guard table.end <= text.length, !table.align.isEmpty else { return nil }
        // A bar and the spaces beside it belong to no cell.
        func content(_ cell: NoteTable.Cell) -> NSRange {
            var start = cell.start, end = cell.end
            while start < end, let one = Unicode.Scalar(text.character(at: start)), one == " " || one == "\t" || one == "|" { start += 1 }
            while end > start, let one = Unicode.Scalar(text.character(at: end - 1)), one == " " || one == "\t" { end -= 1 }
            return NSRange(location: start, length: end - start)
        }
        let whole = NSRange(location: table.start, length: table.end - table.start)
        let rows = table.rows.map { $0.map(content) }
        let clear: [NSAttributedString.Key: Any] = [
            .font: NoteFont.systemFont(ofSize: 0.1), .foregroundColor: accent.withAlphaComponent(0)
        ]
        // Only a table that is on the screen as a whole is measured. A long note paints a part at a time.
        guard NSIntersectionRange(window, whole).length == whole.length, let first = rows.first else { return nil }
        for cell in first where cell.length > 0 { embolden(storage, cell) }
        let cells = rows.map { $0.map { NSRange(location: $0.location - table.start, length: $0.length) } }

        // The line of dashes under the heading.
        func hideDashes() {
            guard let begin = first.first?.location else { return }
            let line = NSMaxRange(text.paragraphRange(for: NSRange(location: begin, length: 0)))
            guard line < table.end else { return }
            let dashes = text.paragraphRange(for: NSRange(location: line, length: 0))
            storage.addAttributes(clear, range: dashes)
            let thin = NSMutableParagraphStyle()
            thin.maximumLineHeight = 1
            storage.addAttribute(.paragraphStyle, value: thin, range: dashes)
        }
        var widths = [CGFloat](repeating: 0, count: table.align.count)
        var sizes = rows.map { row in row.map { words(of: $0, in: storage).size().width } }
        func measure() {
            for column in widths.indices {
                widths[column] = (sizes.compactMap { column < $0.count ? $0[column] : nil }.max() ?? 0) + padding * 2
            }
        }
        measure()
        let available = width - 8
        var total = widths.reduce(0, +)
        let breaks = breaking && table.rows.contains { $0.contains { $0.text.contains("\n") } }
        if available > 0, breaks || (wrapping && total > available) {
            hideDashes()
            return (wrap(table, rows: rows, wanted: widths, room: available, storage: storage, base: base, accent: accent, clear: clear), cells)
        }
        if available > 0 && total > available {
            // Smaller text first. A table that is still too wide keeps its order, and its rows wrap.
            let scale = max(0.72, available / total)
            storage.enumerateAttribute(.font, in: whole) { value, place, _ in
                guard let font = value as? NoteFont, font.pointSize > 1 else { return }
                storage.addAttribute(.font, value: font.withSize(font.pointSize * scale), range: place)
            }
            storage.enumerateAttribute(.formula, in: whole) { value, place, _ in
                guard let formula = value as? PlacedFormula else { return }
                storage.addAttribute(.formula, value: formula.scaled(scale), range: place)
            }
            sizes = rows.map { row in row.map { letters(of: $0, in: storage).size().width } }
            measure()
            total = widths.reduce(0, +)
        }
        let aligned = available <= 0 || total <= available

        for (index, row) in rows.enumerated() {
            guard let begin = row.first?.location else { continue }
            let line = text.paragraphRange(for: NSRange(location: begin, length: 0))
            var cursor = max(line.location, table.start), pen: CGFloat = 0, edge: CGFloat = 0
            let stop = min(NSMaxRange(line), table.end)
            let style = NSMutableParagraphStyle()
            style.setParagraphStyle(base)
            if aligned { style.lineSpacing = 2 * RowLines.margin } else { style.paragraphSpacing = 5; style.headIndent += hang }
            storage.addAttribute(.paragraphStyle, value: style, range: line)
            for (column, cell) in row.enumerated() where column < widths.count {
                defer { edge += widths[column] }
                guard cell.length > 0 else { continue }
                if cell.location > cursor {
                    let bar = NSRange(location: cursor, length: cell.location - cursor)
                    storage.addAttributes(clear, range: bar)
                    let spare = widths[column] - padding * 2 - sizes[index][column]
                    let shift: CGFloat = table.align[column] == "right" ? spare : table.align[column] == "center" ? spare / 2 : 0
                    let place = aligned ? edge + padding + shift : pen + (column == 0 ? 0 : 18)
                    storage.addAttribute(.kern, value: max(0, place - pen), range: NSRange(location: cell.location - 1, length: 1))
                    pen = max(pen, place)
                }
                pen += sizes[index][column]
                cursor = NSMaxRange(cell)
            }
            if cursor < stop {
                let rest = NSRange(location: cursor, length: stop - cursor)
                storage.addAttributes(clear, range: rest)
            }
            // Columns that do not stand in line have no lines between them.
            if aligned {
                storage.addAttribute(.tableRow, value: RowLines(widths, heading: index == 0, last: index == rows.count - 1), range: line)
            } else if index == 0 {
                storage.addAttribute(.backgroundColor, value: Look.codeBlock,
                                     range: NSRange(location: max(line.location, table.start), length: stop - max(line.location, table.start)))
            }
        }
        hideDashes()
        var edges: [CGFloat] = [], next: CGFloat = 0
        for width in widths {
            edges.append(next)
            next += width
        }
        return (edges, cells)
    }

    /// The properties of a note are no code: their names stand back, and a thin line below ends them. Returns the
    /// place of that line.
    static func properties(_ whole: NSRange, names: [NSRange], in window: NSRange, storage: NSTextStorage,
                           clear: [NSAttributedString.Key: Any]) -> NSRange? {
        for name in names { storage.addAttribute(.foregroundColor, value: Look.muted, range: name) }
        let text = storage.mutableString
        let first = text.paragraphRange(for: NSRange(location: whole.location, length: 0))
        let last = text.paragraphRange(for: NSRange(location: NSMaxRange(whole) - 1, length: 0))
        guard first.location < last.location else { return nil }
        if NSIntersectionRange(window, first).length == first.length {
            storage.addAttributes(clear, range: first)
            let thin = NSMutableParagraphStyle()
            thin.maximumLineHeight = 1
            storage.addAttribute(.paragraphStyle, value: thin, range: first)
        }
        let line = NSIntersectionRange(last, whole)
        return line.length > 1 && NSIntersectionRange(window, line).length == line.length ? line : nil
    }

    /// The text of another note stands a little to the right, on a ground of its own.
    static let inset: CGFloat = 14, outset: CGFloat = 8
    static func embed(_ range: NSRange, in storage: NSTextStorage, accent: NoteColor) {
        var styles: [(NSParagraphStyle, NSRange)] = [], bare: [NSRange] = []
        storage.enumerateAttribute(.paragraphStyle, in: range) { value, place, _ in
            let style = NSMutableParagraphStyle()
            if let value = value as? NSParagraphStyle { style.setParagraphStyle(value) }
            style.firstLineHeadIndent += inset
            style.headIndent += inset
            if style.tailIndent == 0 { style.tailIndent = -outset }
            styles.append((style, place))
        }
        storage.enumerateAttribute(.backgroundColor, in: range) { value, place, _ in
            guard value == nil else { return }
            // The rows of a table have lines and no ground.
            storage.enumerateAttribute(.tableRow, in: place) { row, part, _ in if row == nil { bare.append(part) } }
        }
        var bars: [(QuoteBars, NSRange)] = []
        storage.enumerateAttribute(.quoted, in: range) { value, place, _ in
            if let value = value as? QuoteBars { bars.append((QuoteBars(value.count, left: value.left + inset), place)) }
        }
        for (value, place) in bars { storage.addAttribute(.quoted, value: value, range: place) }
        for (style, place) in styles { storage.addAttribute(.paragraphStyle, value: style, range: place) }
        for place in bare { storage.addAttribute(.backgroundColor, value: accent.withAlphaComponent(ground), range: place) }
    }

    private static func embolden(_ storage: NSTextStorage, _ range: NSRange) {
        storage.enumerateAttribute(.font, in: range) { value, place, _ in
            guard let font = value as? NoteFont, font.pointSize > 1 else { return }
            #if os(iOS)
            guard let descriptor = font.fontDescriptor.withSymbolicTraits(font.fontDescriptor.symbolicTraits.union(.traitBold)) else { return }
            storage.addAttribute(.font, value: UIFont(descriptor: descriptor, size: font.pointSize), range: place)
            #else
            storage.addAttribute(.font, value: NSFontManager.shared.convert(font, toHaveTrait: .boldFontMask), range: place)
            #endif
        }
    }
}

/// Tables and rules follow the width of the text.
struct FitTables: ViewModifier {
    let desk: Desk
    @Environment(\.colorScheme) private var scheme
    func body(content: Content) -> some View {
        content.onChange(of: scheme, initial: true) { desk.pageColour(dark: scheme == .dark) }.background {
            GeometryReader { area in
                Color.clear.onChange(of: area.size.width) {
                    // The text view takes its new width after this update.
                    Task { @MainActor in desk.widthChanged() }
                }
            }
        }
    }
}

extension Desk {
    /// Whether a view shows drawn formulas, pictures and tables. The source is plain.
    private var draws: Bool { annotationsReady && (mode != .source || splitPreview) }
    /// A picture of a formula has the colour of the text around it.
    func pageColour(dark: Bool) {
        formulas.changed = { [weak self] in self?.redrawFormulas() }
        pictures.changed = { [weak self] in
            guard let self, self.draws, self.structure.hasPictures || self.showsNotes else { return }
            self.paint += 1
        }
        embeds.changed = { [weak self] in
            guard let self, self.draws, self.mode == .live else { return }
            self.paint += 1
        }
        guard formulas.dark != dark else { return }
        formulas.dark = dark
        redrawFormulas()
    }
    private func redrawFormulas() {
        if draws, !structure.math.isEmpty || showsNotes { paint += 1 }
    }
    /// Other notes on the page have formulas and pictures too.
    private var showsNotes: Bool { reading != nil || embeds.shows }
    func widthChanged() {
        guard draws, !structure.tables.isEmpty || !structure.blocks.isEmpty || !structure.math.isEmpty || structure.hasPictures
                || structure.properties != nil || showsNotes || structure.spans.contains(where: { $0.kind == "rule" }) else { return }
        paint += 1
    }
}
