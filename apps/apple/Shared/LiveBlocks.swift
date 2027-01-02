import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// A part of the source that live preview draws while the caret is not in it.
struct LiveBlock: Equatable {
    /// The place in the list of the parser.
    enum Kind: Equatable { case table(Int), formula(Int), picture(Int), note(Int), name(Int), properties }
    let kind: Kind
    let start, end: Int
    /// Nothing else stands on its lines, so the caret opens it from everywhere on them.
    let alone: Bool
    var range: NSRange { NSRange(location: start, length: end - start) }
}

/// A picture, a file or a note that stands in the text, and the part of its source that is its name.
struct EmbedName: Equatable {
    var start, end: Int
    var name: NSRange
    /// Nil for something of the web.
    let target: String?
    var range: NSRange { NSRange(location: start, length: end - start) }
    func moved(_ place: (Int) -> Int) -> EmbedName {
        EmbedName(start: place(start), end: place(end),
                  name: NSRange(location: place(name.location), length: place(NSMaxRange(name)) - place(name.location)), target: target)
    }
}

extension Array {
    /// The first place from which on the condition holds. It does not hold before that place.
    func firstPlace(where holds: (Element) -> Bool) -> Int {
        var low = 0, high = count
        while low < high {
            let middle = (low + high) / 2
            if holds(self[middle]) { high = middle } else { low = middle + 1 }
        }
        return low
    }
}

extension Markdown {
    static let largestTable = 3000
    /// The most pictures of one page, and the most notes in it.
    static let mostPictures = 60

    /// Finds what live preview draws, once for each reading of the note. A page then looks up its own part.
    mutating func findBlocks(in text: NSString) {
        var found: [LiveBlock] = []
        for (index, table) in tables.enumerated()
        where !table.align.isEmpty && table.rows.count * table.align.count <= Self.largestTable && table.end <= text.length {
            found.append(LiveBlock(kind: .table(index), start: table.start, end: table.end, alone: true))
        }
        if let properties, NSMaxRange(properties) <= text.length {
            found.append(LiveBlock(kind: .properties, start: properties.location, end: NSMaxRange(properties), alone: true))
        }
        let grids = tables
        func inTable(_ place: Int) -> Bool {
            let after = grids.firstPlace { $0.start > place }
            return after > 0 && place < grids[after - 1].end
        }
        for (index, item) in math.enumerated()
        where item.end - item.start > 2 && item.end <= text.length && !inTable(item.start) {
            found.append(LiveBlock(kind: .formula(index), start: item.start, end: item.end, alone: item.alone))
        }
        var pictures = 0, notes = 0
        for (index, link) in links.enumerated() {
            guard link.start >= 0, link.end <= text.length, link.end - link.start > 4,
                  text.character(at: link.start) == 33, !inTable(link.start) else { continue }
            let range = NSRange(location: link.start, length: link.end - link.start)
            if isLong(range) { continue }
            if Self.isPicture(link.target) {
                guard pictures < Self.mostPictures else { continue }
                pictures += 1
                found.append(LiveBlock(kind: .picture(index), start: link.start, end: link.end, alone: Self.alone(range, in: text)))
            } else if notes < Self.mostPictures, Self.alone(range, in: text), Self.isEmbed(range, in: text) {
                // Between other words there is no room for a note, and it stays a link.
                notes += 1
                found.append(LiveBlock(kind: .note(index), start: link.start, end: link.end, alone: true))
            }
        }
        // The others show their name.
        let known = Set(found.map(\.start))
        for (index, name) in names.enumerated()
        where !known.contains(name.start) && name.end <= text.length && !inTable(name.start) {
            let range = NSRange(location: name.start, length: name.end - name.start)
            found.append(LiveBlock(kind: .name(index), start: name.start, end: name.end, alone: Self.alone(range, in: text)))
        }
        blocks = found.sorted { $0.start < $1.start }
    }
    /// What stands for the pictures, files and notes in a part of the text.
    func names(in window: NSRange) -> [EmbedName] {
        let first = names.firstPlace { $0.end > window.location }
        return Array(names[first...].prefix { $0.start < NSMaxRange(window) })
    }
    /// What stands for a picture, a file or a note that begins here.
    func name(at start: Int) -> EmbedName? {
        let place = names.firstPlace { $0.start >= start }
        return place < names.count && names[place].start == start ? names[place] : nil
    }
    private static func isEmbed(_ range: NSRange, in text: NSString) -> Bool {
        text.substring(with: NSRange(location: range.location, length: 3)) == "![["
            && text.substring(with: NSRange(location: NSMaxRange(range) - 2, length: 2)) == "]]"
    }
    /// Whether nothing but spaces and the marks of a quote stands beside it.
    private static func alone(_ range: NSRange, in text: NSString) -> Bool {
        func blank(_ at: Int) -> Bool { [32, 9, 62].contains(text.character(at: at)) }
        func ends(_ at: Int) -> Bool { [10, 13].contains(text.character(at: at)) }
        var at = range.location - 1
        while at >= 0, !ends(at) {
            guard blank(at) else { return false }
            at -= 1
        }
        at = NSMaxRange(range)
        while at < text.length, !ends(at) {
            guard blank(at) else { return false }
            at += 1
        }
        return true
    }

    /// The blocks that stand in a part of the text as a whole.
    func drawable(in window: NSRange) -> [LiveBlock] {
        let first = blocks.firstPlace { $0.start >= window.location }
        return blocks[first...].prefix { $0.start < NSMaxRange(window) }.filter { $0.end <= NSMaxRange(window) }
    }
    /// The same part, but with the whole of a block that it would cut.
    func whole(_ window: NSRange, in text: NSString) -> NSRange {
        var start = window.location, end = NSMaxRange(window)
        let first = blocks.firstPlace { $0.end > window.location }
        if first < blocks.count, blocks[first].start < start { start = blocks[first].start }
        let after = blocks.firstPlace { $0.start >= NSMaxRange(window) }
        if after > 0 { end = max(end, blocks[after - 1].end) }
        guard start < window.location || end > NSMaxRange(window), end <= text.length else { return window }
        return text.paragraphRange(for: NSRange(location: start, length: end - start))
    }
    /// Tells apart which formulas and pictures between other words a selection touches.
    func touched(from: Int, to: Int) -> Int {
        var result = 0
        for block in blocks[blocks.firstPlace(where: { $0.end >= from })...] {
            guard block.start <= to else { break }
            if !block.alone { result = result &* 31 &+ block.start &+ 1 }
        }
        return result
    }
}

extension LiveReveal {
    /// Whether a block shows its source.
    func opens(_ block: LiveBlock) -> Bool {
        block.alone ? shows(block.range) : block.start <= to && block.end >= from
    }
    /// Whether the caret is in a callout. Its lines show then.
    func touches(_ callout: FoldingCallout) -> Bool { callout.touches(from, to) }
}

extension NSAttributedString.Key {
    /// The source of a block that is drawn.
    static let folded = NSAttributedString.Key("app.sanukite.folded")
    /// What is drawn in the place of a line.
    static let drawing = NSAttributedString.Key("app.sanukite.drawing")
}

/// Goes along with the source of a drawn block, also while text is written before it. It knows where a click belongs.
final class FoldedBlock: NSObject {
    /// Everything that the look depends on. While it stays the same, the block is not drawn again.
    struct Stamp: Equatable {
        let typography: NoteTypography
        let points, room: CGFloat
        let missing: Set<String>
        let note: NoteEmbed?
        let source: String
        /// Its last line is the last one of the text.
        let last: Bool
    }
    let alone: Bool
    /// How wide a block between other words is, and how high a line of the text.
    let breadth, line: CGFloat
    /// The left edges of the columns, and the text of each cell from the start of the table.
    let columns: [CGFloat]
    let cells: [[NSRange]]
    let stamp: Stamp?
    init(alone: Bool, breadth: CGFloat = 0, line: CGFloat, columns: [CGFloat] = [], cells: [[NSRange]] = [], stamp: Stamp? = nil) {
        self.alone = alone
        self.breadth = breadth
        self.line = line
        self.columns = columns
        self.cells = cells
        self.stamp = stamp
    }
    /// The cell at a place, or the nearest one. `line` is where the line of the source begins in the table.
    func cell(line: Int, across: CGFloat) -> (row: Int, column: Int)? {
        guard let row = cells.firstIndex(where: { $0.last.map { NSMaxRange($0) >= line } ?? false }) ?? cells.indices.last,
              !cells[row].isEmpty else { return nil }
        let column = columns.firstPlace { $0 > across } - 1
        return (row, min(max(column, 0), cells[row].count - 1))
    }
}

/// What a fragment draws in the place of its line: a row of a table whose columns wrap, or the text of another note.
/// The line keeps the room with an empty attachment, which only the paragraph on the screen has.
final class LineDrawing: NSObject {
    struct Piece {
        let text: NSAttributedString
        let area: CGRect
        /// The callouts around it, and the place of their grounds and bars.
        var marks: (kinds: CalloutMarks, area: CGRect)?
        /// The same for the quotes.
        var bars: QuoteBars?
        /// The lines of a table around it.
        var row: (lines: RowLines, area: CGRect)?
    }
    let pieces: [Piece]
    /// The lines around the cells. They do not become thinner with a smaller drawing.
    let row: RowLines?
    /// The size on the page. What is wider is cut.
    let size: CGSize
    let zoom: CGFloat
    let attachment = NSTextAttachment()

    @MainActor init(_ pieces: [Piece], row: RowLines? = nil, size: CGSize, zoom: CGFloat = 1) {
        self.pieces = pieces
        self.row = row
        self.size = size
        self.zoom = zoom
        super.init()
        let label = pieces.map { Self.spoken($0.text) }.joined(separator: " ")
        #if os(iOS)
        attachment.image = UIGraphicsImageRenderer(size: CGSize(width: 1, height: 1)).image { _ in }
        attachment.isAccessibilityElement = true
        attachment.accessibilityLabel = label
        #else
        let empty = NSImage(size: NSSize(width: 1, height: 1), flipped: false) { _ in true }
        empty.accessibilityDescription = label
        attachment.image = empty
        #endif
        attachment.bounds = CGRect(origin: .zero, size: size)
    }

    /// The text of another note. The lines of a callout are a piece of their own, so that its bar goes through all of them.
    @MainActor static func card(_ words: NSAttributedString, width: CGFloat) -> LineDrawing {
        let text = words.string as NSString
        var pieces: [Piece] = [], top: CGFloat = 0
        var runs: [(callouts: CalloutMarks?, bars: QuoteBars?, row: RowLines?, place: NSRange)] = []
        words.enumerateAttribute(.callout, in: NSRange(location: 0, length: words.length)) { value, place, _ in
            words.enumerateAttribute(.quoted, in: place) { bars, part, _ in
                words.enumerateAttribute(.tableRow, in: part) { row, line, _ in
                    runs.append((callouts: value as? CalloutMarks, bars: bars as? QuoteBars, row: row as? RowLines, place: line))
                }
            }
        }
        for run in runs {
            var place = run.place
            // The break before the next piece would be another line.
            if NSMaxRange(place) < text.length, text.character(at: NSMaxRange(place) - 1) == 10 { place.length -= 1 }
            let part = NSMutableAttributedString(attributedString: words.attributedSubstring(from: place))
            if place.length == 0 {
                part.append(NSAttributedString(string: " ", attributes: words.attributes(at: place.location, effectiveRange: nil)))
            }
            if let row = run.row {
                // One line, whose room is given here.
                let style = NSMutableParagraphStyle()
                if let now = part.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle { style.setParagraphStyle(now) }
                style.lineSpacing = 0
                part.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: part.length))
                let high = height(of: part, width: width) + 2 * RowLines.margin
                let lines = CGRect(x: style.firstLineHeadIndent, y: top, width: row.width, height: high)
                pieces.append(Piece(text: part, area: CGRect(x: 0, y: top + RowLines.margin, width: width, height: high - 2 * RowLines.margin),
                                    marks: run.callouts.map { (kinds: $0, area: CGRect(x: ReadingLayout.inset, y: top, width: width - ReadingLayout.inset, height: high)) },
                                    row: (lines: row, area: lines)))
                top += high + (row.last ? 1 : 0)
                continue
            }
            let area = CGRect(x: 0, y: top, width: width, height: height(of: part, width: width))
            let inner = area.divided(atDistance: ReadingLayout.inset, from: .minXEdge).remainder
            pieces.append(Piece(text: part, area: area, marks: run.callouts.map { (kinds: $0, area: inner) }, bars: run.bars))
            top = area.maxY
        }
        return LineDrawing(pieces, size: CGSize(width: width, height: top))
    }
    /// The words that can be seen. The signs of the source are smaller than any letter.
    private static func spoken(_ text: NSAttributedString) -> String {
        var words = ""
        text.enumerateAttributes(in: NSRange(location: 0, length: text.length)) { looks, place, _ in
            if let formula = looks[.formula] as? PlacedFormula { words += formula.tex }
            else if (looks[.font] as? NoteFont)?.pointSize ?? 17 >= 1 { words += (text.string as NSString).substring(with: place) }
        }
        return words
    }
    static func height(of text: NSAttributedString, width: CGFloat) -> CGFloat {
        text.boundingRect(with: CGSize(width: width, height: CGFloat.greatestFiniteMagnitude),
                          options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil).height.rounded(.up)
    }

    func draw(at point: CGPoint, in context: CGContext) {
        context.saveGState()
        context.translateBy(x: point.x, y: point.y)
        context.clip(to: CGRect(x: 0, y: 0, width: size.width, height: size.height + (row == nil ? 0 : 1)))
        row?.draw(in: CGRect(x: 0, y: 0, width: size.width, height: size.height - (row?.last == true ? 1 : 0)), context)
        context.scaleBy(x: zoom, y: zoom)
        #if os(iOS)
        UIGraphicsPushContext(context)
        #else
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        #endif
        for piece in pieces {
            if let marks = piece.marks { marks.kinds.draw(in: marks.area, context) }
            piece.bars?.draw(in: piece.area, besides: piece.marks?.kinds.kinds.count ?? 0, context)
            if let row = piece.row { row.lines.draw(in: row.area, context) }
            piece.text.draw(with: piece.area, options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
        }
        #if os(iOS)
        UIGraphicsPopContext()
        #else
        NSGraphicsContext.restoreGraphicsState()
        #endif
        context.restoreGState()
    }

    /// The character under a place, or nil beside the text.
    @MainActor func character(at place: CGPoint, of piece: Int) -> Int? {
        guard pieces.indices.contains(piece), pieces[piece].text.length > 0 else { return nil }
        let area = pieces[piece].area
        let inside = CGPoint(x: place.x / zoom - area.minX, y: place.y / zoom - area.minY)
        let text = NSTextStorage(attributedString: pieces[piece].text), layout = NSLayoutManager()
        let room = NSTextContainer(size: CGSize(width: area.width, height: CGFloat.greatestFiniteMagnitude))
        room.lineFragmentPadding = 0
        layout.addTextContainer(room)
        text.addLayoutManager(layout)
        let glyph = layout.glyphIndex(for: inside, in: room)
        guard layout.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: room).contains(inside) else { return nil }
        return layout.characterIndexForGlyph(at: glyph)
    }
}

extension ReadingLayout {
    private static let narrowest: CGFloat = 64, smallest: CGFloat = 0.6

    /// The widths of the columns: what they ask for, and where that is too much, the widest ones wrap.
    static func share(_ wanted: [CGFloat], in room: CGFloat) -> [CGFloat] {
        var limit = wanted.max() ?? 0
        while limit > narrowest, wanted.reduce(0, { $0 + min($1, limit) }) > room { limit = max(narrowest, limit - 4) }
        return wanted.map { min($0, limit) }
    }

    /// Draws the rows of a table that is wider than the page. The columns wrap, then all of it becomes smaller,
    /// and what is still too wide is cut. Returns the left edges of the columns.
    static func wrap(_ table: NoteTable, rows: [[NSRange]], wanted: [CGFloat], room: CGFloat, storage: NSTextStorage,
                     base: NSParagraphStyle, accent: NoteColor, clear: [NSAttributedString.Key: Any]) -> [CGFloat] {
        let padding: CGFloat = 10, edge = RowLines.margin
        // The line at the right needs its room too.
        let widths = share(wanted.map { $0.rounded(.up) + 1 }, in: room - 1), total = widths.reduce(0, +)
        let zoom = min(1, max(smallest, (room - 1) / max(total, 1)))
        // One row stands on the next, so that their lines meet.
        let close = NSMutableParagraphStyle()
        close.setParagraphStyle(base)
        close.lineSpacing = 0
        close.paragraphSpacing = 0
        var edges: [CGFloat] = [], next: CGFloat = 0
        for width in widths {
            edges.append(next)
            next += width
        }
        let text = storage.mutableString
        for (index, row) in rows.enumerated() {
            guard let begin = row.first?.location else { continue }
            var cells: [(NSAttributedString, CGFloat)] = []
            for (column, cell) in row.enumerated() where column < widths.count {
                let words = self.words(of: cell, in: storage)
                let style = NSMutableParagraphStyle()
                style.lineSpacing = base.lineSpacing
                style.alignment = table.align[column] == "right" ? .right : table.align[column] == "center" ? .center : .left
                words.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: words.length))
                groundMarked(words)
                fit(words, in: widths[column] - 2 * padding)
                cells.append((words, words.length == 0 ? 0 : LineDrawing.height(of: words, width: widths[column] - 2 * padding)))
            }
            let height = (cells.map { $0.1 }.max() ?? 0) + 2 * edge
            let pieces = cells.enumerated().map { column, cell in
                LineDrawing.Piece(text: cell.0, area: CGRect(x: edges[column] + padding, y: ((height - cell.1) / 2).rounded(.down),
                                                             width: widths[column] - 2 * padding, height: cell.1))
            }
            let lines = RowLines(widths.map { $0 * zoom }, heading: index == 0, last: index == rows.count - 1)
            let size = CGSize(width: min(room, lines.width), height: (height * zoom).rounded(.up) + (lines.last ? 1 : 0))
            let drawing = LineDrawing(pieces, row: lines, size: size, zoom: zoom)
            let line = text.paragraphRange(for: NSRange(location: begin, length: 0)), start = max(line.location, table.start)
            place(drawing, at: NSRange(location: start, length: min(NSMaxRange(line), table.end) - start), base: close,
                  storage: storage, clear: clear)
        }
        return edges.map { $0 * zoom }
    }

    /// A formula that is wider than its column becomes smaller as a whole.
    private static func fit(_ words: NSAttributedString, in room: CGFloat) {
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, _, _ in
            guard let formula = value as? NSTextAttachment, formula.bounds.width > room else { return }
            let old = formula.bounds, scale = room / old.width
            formula.bounds = CGRect(x: 0, y: old.minY * scale, width: room, height: old.height * scale)
        }
    }

    /// A part of the text with what is drawn in place of its characters. It is as long as its source.
    static func letters(of range: NSRange, in storage: NSTextStorage) -> NSMutableAttributedString {
        GlyphParagraphs.shown(storage, in: range) ?? NSMutableAttributedString(attributedString: storage.attributedSubstring(from: range))
    }
    /// The text of a cell. Where the source has the sign for a line break, a new line begins. The length stays the
    /// same, so that a place in it still belongs to the source.
    static func words(of cell: NSRange, in storage: NSTextStorage) -> NSMutableAttributedString {
        let words = letters(of: cell, in: storage)
        var from = 0
        while words.length - from >= 4 {
            let tag = (words.string as NSString).range(of: "<br\\s*/?>", options: [.regularExpression, .caseInsensitive],
                                                       range: NSRange(location: from, length: words.length - from))
            guard tag.location != NSNotFound else { break }
            from = NSMaxRange(tag)
            // One that is a part of some code is shown.
            guard let font = words.attribute(.font, at: tag.location, effectiveRange: nil) as? NoteFont, font.pointSize < 1 else { continue }
            words.replaceCharacters(in: tag, with: "\u{2028}" + String(repeating: "\u{200B}", count: tag.length - 1))
        }
        return words
    }

    /// Outside of a page, the text draws the ground of its marked words and of its code itself, and a
    /// box is a letter.
    static func groundMarked(_ words: NSMutableAttributedString) {
        var places: [NSRange] = []
        words.enumerateAttribute(.marked, in: NSRange(location: 0, length: words.length)) { value, place, _ in
            if value != nil { places.append(place) }
        }
        for place in places { words.addAttribute(.backgroundColor, value: Look.marker, range: place) }
        places = []
        words.enumerateAttribute(.inlineCode, in: NSRange(location: 0, length: words.length)) { value, place, _ in
            if value != nil { places.append(place) }
        }
        for place in places { words.addAttribute(.backgroundColor, value: Look.code, range: place) }
        places = []
        words.enumerateAttribute(.box, in: NSRange(location: 0, length: words.length)) { value, place, _ in
            if value != nil { places.append(place) }
        }
        for place in places { words.addAttribute(.foregroundColor, value: Look.jade, range: place) }
    }

    /// Whether a table or a note is drawn as it would be drawn again. Only blocks that begin a line are left alone,
    /// since the others take their look from a quote around them too.
    static func stays(_ block: LiveBlock, in storage: NSTextStorage, stamp: () -> FoldedBlock.Stamp) -> Bool {
        var whole = NSRange(location: block.start, length: 0)
        guard let folded = storage.attribute(.folded, at: block.start, longestEffectiveRange: &whole,
                                             in: NSRange(location: 0, length: storage.length)) as? FoldedBlock,
              let old = folded.stamp, whole == block.range,
              storage.mutableString.paragraphRange(for: block.range).location == block.start else { return false }
        return old == stamp()
    }

    /// Takes the source out of sight, and gives its line the room of the drawing. The end of the line stays as it
    /// is, or the next line would begin with these attributes.
    static func place(_ drawing: LineDrawing, at range: NSRange, base: NSParagraphStyle, storage: NSTextStorage,
                      clear: [NSAttributedString.Key: Any]) {
        guard range.length > 0, let style = base.mutableCopy() as? NSMutableParagraphStyle else { return }
        // Even the smallest letters would need another line beside a drawing as wide as the page.
        style.lineBreakMode = .byClipping
        storage.addAttribute(.paragraphStyle, value: style, range: storage.mutableString.paragraphRange(for: range))
        storage.addAttributes(clear, range: range)
        // The drawing has the formulas of the line. Their pictures would stand in it once more.
        storage.removeAttribute(.formula, range: range)
        storage.addAttribute(.drawing, value: drawing, range: NSRange(location: range.location, length: 1))
    }

    /// The empty line at the end of a text looks like the line before it. That must not be one without a height.
    static func keepLastLine(after range: NSRange, plain: [NSAttributedString.Key: Any], storage: NSTextStorage) {
        let text = storage.mutableString, last = storage.length - 1
        guard last >= 0, [10, 13].contains(text.character(at: last)) else { return }
        let line = text.paragraphRange(for: NSRange(location: last, length: 0))
        guard NSMaxRange(range) > line.location,
              let style = storage.attribute(.paragraphStyle, at: line.location, effectiveRange: nil) as? NSParagraphStyle,
              style.maximumLineHeight > 0 else { return }
        if let style = plain[.paragraphStyle] { storage.addAttribute(.paragraphStyle, value: style, range: line) }
        if let font = plain[.font] { storage.addAttribute(.font, value: font, range: NSRange(location: last, length: 1)) }
    }

    /// Whether text that is written now would look like a part of a drawn block beside it.
    static func belongsToBlock(_ attributes: [NSAttributedString.Key: Any]) -> Bool {
        if attributes[.folded] != nil || attributes[.tableRow] != nil { return true }
        guard let style = attributes[.paragraphStyle] as? NSParagraphStyle else { return false }
        return style.maximumLineHeight > 0 || style.lineBreakMode == .byClipping || style.alignment == .center
    }
}

/// A click on a block that is drawn.
struct BlockHit: Equatable {
    /// Where the caret goes: the end of the cell, or the end of the source.
    let place: Int
    /// The character that was hit in a row whose columns wrap. In other rows the text view finds it.
    var index: Int?
    var wraps = false
    let table: Bool
    /// How far below the edge of the page the line of the source belongs, so that it stays under the pointer.
    let below: CGFloat
}

extension NotePage {
    /// The drawn block at a place of the text view.
    func block(at point: CGPoint) -> BlockHit? {
        guard let layout = textLayoutManager,
              let storage = (layout.textContentManager as? NSTextContentStorage)?.textStorage else { return nil }
        let x = point.x - textLeft, y = point.y - textTop
        guard y >= 0, let fragment = layout.fragment(at: y) else { return nil }
        let frame = fragment.layoutFragmentFrame, lines = (fragment as? BlockFragment)?.rowArea
        let start = layout.offset(from: layout.documentRange.location, to: fragment.rangeInElement.location)
        guard lines != nil || (frame.minY <= y && y < frame.maxY), start >= 0, start < storage.length,
              let run = fragment.textLineFragments.first(where: { y - frame.minY < $0.typographicBounds.maxY })
                ?? fragment.textLineFragments.last else { return nil }
        let line = storage.mutableString.paragraphRange(for: NSRange(location: start, length: 0))
        let left = frame.minX + run.typographicBounds.minX, top = frame.minY + run.typographicBounds.minY
        var first: (block: FoldedBlock, at: Int)?
        storage.enumerateAttribute(.folded, in: line) { value, range, stop in
            guard let block = value as? FoldedBlock else { return }
            if !block.alone {
                let inside = range.location - start
                guard NSLocationInRange(inside, run.characterRange) else { return }
                let begin = left + run.locationForCharacter(at: inside).x
                guard x >= begin, x <= begin + block.breadth else { return }
            }
            first = (block, range.location)
            stop.pointee = true
        }
        guard let found = first else { return nil }
        var whole = NSRange(location: found.at, length: 0)
        _ = storage.attribute(.folded, at: found.at, longestEffectiveRange: &whole, in: NSRange(location: 0, length: storage.length))
        // A line of the text comes in the place of something high, below the pointer. A row of a table stays where it is.
        let height = found.block.line, high = lines == nil && run.typographicBounds.height > height * 1.8
        let below = high ? point.y - pageTop - height / 2 : top + textTop - pageTop
        guard let (row, column) = found.block.cell(line: found.at - whole.location, across: x - left) else {
            return BlockHit(place: NSMaxRange(whole), table: false, below: below)
        }
        let cell = found.block.cells[row][column]
        var hit = BlockHit(place: min(whole.location + NSMaxRange(cell), NSMaxRange(whole)), table: true, below: below)
        if let drawing = storage.attribute(.drawing, at: found.at, effectiveRange: nil) as? LineDrawing {
            hit.wraps = true
            hit.index = drawing.character(at: CGPoint(x: x - left, y: y - top), of: column).map { whole.location + cell.location + $0 }
        }
        return hit
    }
}
