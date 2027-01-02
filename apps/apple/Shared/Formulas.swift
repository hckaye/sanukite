import CoreText
import SwiftUI
#if os(iOS)
import UIKit
typealias NoteImage = UIImage
#else
import AppKit
typealias NoteImage = NSImage
#endif

/// A formula of the note. `alone`: nothing else stands on its lines. `heading`: the level around it, or 0.
struct NoteFormula: Decodable {
    var start, end: Int
    let display, alone: Bool
    let heading: Int
    let tex: String
    func moved(_ place: (Int) -> Int?) -> NoteFormula? {
        guard let first = place(start), let last = place(end), first < last else { return nil }
        var result = self
        result.start = first
        result.end = last
        return result
    }
}

extension NoteTable.Cell {
    var hasFormula: Bool { pieces?.contains { $0.look.contains("math") } ?? false }
    /// The places of the formulas, which the core tells by their text. The same text can stand in some code before them.
    func formulas(in source: NSString, codes: [NSRange]) -> [NoteFormula] {
        var found: [NoteFormula] = [], from = start
        for piece in pieces ?? [] where piece.look.contains("math") {
            // In a table, a bar stands behind a backslash.
            let tex = NSRegularExpression.escapedPattern(for: piece.text.replacingOccurrences(of: "|", with: "\\|"))
            let pattern = #"(?<![\\\$])(\$\$?)\s*"# + tex + #"\s*\1(?!\$)"#
            while from < end {
                let place = source.range(of: pattern, options: .regularExpression, range: NSRange(location: from, length: end - from))
                guard place.location != NSNotFound else { break }
                from = NSMaxRange(place)
                if codes.contains(where: { NSLocationInRange(place.location, $0) }) { continue }
                let display = source.character(at: place.location + 1) == 36
                found.append(NoteFormula(start: place.location, end: from, display: display, alone: false, heading: 0, tex: piece.text))
                break
            }
        }
        return found
    }
}

/// How a formula is drawn. The same values give the same picture.
struct FormulaLook: Hashable {
    let tex: String
    let display: Bool
    let size: CGFloat
    let dark: Bool
}

final class FormulaPicture: NSObject {
    let image: NoteImage
    let size: CGSize
    let depth: CGFloat
    private let whole, room: CGFloat
    init(image: NoteImage, size: CGSize, depth: CGFloat, whole: CGFloat, room: CGFloat) {
        self.image = image
        self.size = size
        self.depth = depth
        self.whole = whole
        self.room = room
    }
    /// Whether it needed more than one line.
    var breaks: Bool { whole > room }
    /// Where a formula breaks depends on the room, unless it needs only one line.
    func fits(_ room: CGFloat) -> Bool { self.room == room || whole <= min(room, self.room) }
    /// Stands on the baseline. A formula that is still wider than the page becomes smaller as a whole.
    func attachment(in room: CGFloat) -> NSTextAttachment {
        let scale = min(1, room / max(size.width, 1))
        let result = NSTextAttachment()
        result.image = image
        result.bounds = CGRect(x: 0, y: -depth * scale, width: size.width * scale, height: size.height * scale)
        return result
    }
}

/// Pictures by their look. The reading view asks for the formulas on the screen, and is drawn
/// again when the missing ones are ready.
@MainActor final class FormulaBook {
    private enum Entry { case drawn(FormulaPicture), unreadable }
    private struct Wish: Hashable { let look: FormulaLook, room: CGFloat }
    /// One that breaks has a picture for each room, since a note and another one in it can have the same formula.
    private struct Place: Hashable {
        let look: FormulaLook
        var room: CGFloat?
    }
    private struct Drawn: Decodable { let png: Data, width, height, depth, whole: CGFloat }
    var dark = false
    var changed: () -> Void = {}
    private var known: [Place: Entry] = [:]
    /// Those that the page has asked for since it was told of new ones.
    private var used: Set<Place> = []
    private var wishes: Set<Wish> = []
    private var task: Task<Void, Never>?
    #if os(iOS)
    nonisolated private static let zoom: CGFloat = 3
    #else
    nonisolated private static let zoom: CGFloat = 2
    #endif

    func picture(_ formula: NoteFormula, size: CGFloat, room: CGFloat, core: Core) -> FormulaPicture? {
        let look = FormulaLook(tex: formula.tex, display: formula.display, size: size, dark: dark)
        for place in [Place(look: look), Place(look: look, room: room)] {
            used.insert(place)
            switch known[place] {
            case .unreadable: return nil
            case .drawn(let picture) where picture.fits(room): return picture
            default: break
            }
        }
        wishes.insert(Wish(look: look, room: room))
        if task == nil { task = Task { [weak self] in await self?.draw(core) } }
        return nil
    }

    private func draw(_ core: Core) async {
        // The rest of the page adds its formulas first.
        await Task.yield()
        // Never those of this page, or it would ask for them again and again.
        if known.count > 500 { known = known.filter { used.contains($0.key) } }
        while !wishes.isEmpty {
            guard let first = wishes.first else { break }
            let part = Array(wishes.filter {
                $0.room == first.room && $0.look.size == first.look.size && $0.look.dark == first.look.dark
            }.prefix(40))
            wishes.subtract(part)
            let drawn = await Task.detached(priority: .userInitiated) { () -> [FormulaPicture?]? in
                let look = first.look, zoom = FormulaBook.zoom
                let request: [String: Any] = [
                    "items": part.map { ["tex": $0.look.tex, "display": $0.look.display] as [String: Any] },
                    "size": Double(look.size * zoom), "width": Double(first.room * zoom),
                    "color": look.dark ? "#e6ebe9" : "#1f2322", "fonts": SystemFonts.paths(for: part.map(\.look.tex).joined().filter { !$0.isASCII })
                ]
                guard let answer = try? core.decoded([Drawn?].self, "math", request), answer.count == part.count else { return nil }
                return answer.map { item in
                    guard let item else { return nil }
                    let size = CGSize(width: item.width / zoom, height: item.height / zoom)
                    #if os(iOS)
                    guard let image = UIImage(data: item.png, scale: zoom) else { return nil }
                    #else
                    guard let image = NSImage(data: item.png) else { return nil }
                    image.size = size
                    #endif
                    return FormulaPicture(image: image, size: size, depth: item.depth / zoom,
                                          whole: item.whole / zoom, room: first.room)
                }
            }.value
            // Without an answer the source stays, or the page would ask again and again.
            for (wish, picture) in zip(part, drawn ?? part.map { _ in nil }) {
                let place = Place(look: wish.look, room: picture?.breaks == true ? wish.room : nil)
                known[place] = picture.map { .drawn($0) } ?? .unreadable
            }
        }
        wishes = []
        task = nil
        used = []
        changed()
    }
}

extension NSAttributedString.Key {
    /// The picture to draw in place of one character of the source.
    static let formula = NSAttributedString.Key("app.sanukite.formula")
    /// The callouts around a paragraph, the outermost first.
    static let callout = NSAttributedString.Key("app.sanukite.callout")
    /// The bars of the quotes around a paragraph.
    static let quoted = NSAttributedString.Key("app.sanukite.quoted")
    /// The lines of a block of code, and how far their words stand from the edge of its ground.
    static let listing = NSAttributedString.Key("app.sanukite.listing")
    /// Code between other words.
    static let inlineCode = NSAttributedString.Key("app.sanukite.inlineCode")
    /// The box of a task, and whether it is done.
    static let box = NSAttributedString.Key("app.sanukite.box")
}

/// The quotes around a paragraph that are no callouts. Each has a bar at its left.
final class QuoteBars: NSObject {
    let count: Int
    /// How far the first one stands from the edge of the text.
    let left: CGFloat
    init(_ count: Int, left: CGFloat = 0) {
        self.count = count
        self.left = left
    }
    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? QuoteBars else { return false }
        return count == other.count && left == other.left
    }
    override var hash: Int { count }
    /// `callouts` around the same paragraph have bars of their own.
    func draw(in area: CGRect, besides callouts: Int, _ context: CGContext) {
        guard count > callouts else { return }
        context.setFillColor(Look.quote.cgColor)
        for depth in callouts..<count {
            context.fill(CGRect(x: area.minX + left + CGFloat(depth) * CalloutMarks.inset, y: area.minY, width: 3, height: area.height))
        }
    }
}

/// A formula with the room it has on its line.
final class PlacedFormula: NSObject {
    let picture: FormulaPicture
    let room: CGFloat
    let tex: String
    init(_ picture: FormulaPicture, room: CGFloat, tex: String) {
        self.picture = picture
        self.room = room
        self.tex = tex
    }
    /// The same beside smaller words.
    func scaled(_ scale: CGFloat) -> PlacedFormula {
        PlacedFormula(picture, room: min(room, picture.size.width) * scale, tex: tex)
    }
}

final class CalloutMarks: NSObject {
    let kinds: [String]
    init(_ kinds: [String]) { self.kinds = kinds }
    static let inset: CGFloat = 16
    static func color(_ kind: String) -> NoteColor? {
        switch kind {
        case "callout-blue": return CodeColors.all["code-name"]
        case "callout-green": return CodeColors.all["code-string"]
        case "callout-orange": return CodeColors.all["code-number"]
        case "callout-red": return CodeColors.all["code-removed"]
        case "callout-purple": return CodeColors.all["code-keyword"]
        case "callout-gray": return CodeColors.all["code-comment"]
        case "callout-teal": return CodeColors.teal
        default: return nil
        }
    }
    /// The grounds and the bars, one callout inside the other.
    func draw(in area: CGRect, _ context: CGContext) {
        for (depth, kind) in kinds.enumerated() {
            guard let color = Self.color(kind) else { continue }
            let left = CGFloat(depth) * Self.inset
            let place = CGRect(x: area.minX + left, y: area.minY, width: max(0, area.width - left), height: area.height)
            context.setFillColor(color.withAlphaComponent(0.1).cgColor)
            context.fill(place)
            context.setFillColor(color.cgColor)
            context.fill(CGRect(x: place.minX, y: place.minY, width: 3, height: place.height))
        }
    }
}

/// A paragraph with the areas and the bars of the callouts around it, the grounds of its marked words, or with
/// what is drawn in its place.
final class BlockFragment: NSTextLayoutFragment {
    var marks = CalloutMarks([])
    var bars = QuoteBars(0)
    var marked: [NSRange] = []
    /// Some code, and how far its letters go above and below their line.
    var codes: [(range: NSRange, above: CGFloat, below: CGFloat)] = []
    /// Where the ground of a block of code begins, from the left edge of the text.
    var listing: CGFloat?
    var drawings: [(place: Int, picture: LineDrawing)] = []
    var boxes: [(place: Int, done: Bool, font: NoteFont)] = []
    /// The lines of a table around the words, and how far the highest of these go above their line.
    var row: RowLines?
    var rowAscent: CGFloat = 0
    /// Whether the lines below this title are hidden, or nil where it does not fold.
    var closed: Bool?
    private var breadth: CGFloat {
        let page = textLayoutManager?.textContainer?.size.width ?? layoutFragmentFrame.width
        guard page > 100_000 else { return page }
        // Long lines that do not wrap have a page without an end.
        return textLineFragments.reduce(2_000) { max($0, $1.typographicBounds.maxX) }
    }
    /// The middle of the arrow of a title, from the corner of the fragment. A page without an end has it behind the words.
    var arrowPlace: CGPoint? {
        guard closed != nil, let line = textLineFragments.first?.typographicBounds else { return nil }
        let padding = textLayoutManager?.textContainer?.lineFragmentPadding ?? 0, page = textLayoutManager?.textContainer?.size.width ?? 0
        let right = page > 100_000 ? line.maxX + FoldArrow.room : breadth - padding - layoutFragmentFrame.minX
        return CGPoint(x: right - FoldArrow.room / 2, y: line.midY)
    }
    override var renderingSurfaceBounds: CGRect {
        var words = codes.isEmpty ? super.renderingSurfaceBounds : super.renderingSurfaceBounds.insetBy(dx: -3, dy: -2)
        if !drawings.isEmpty { words = words.insetBy(dx: 0, dy: -1) }
        if let area = rowArea { words = words.union(area.insetBy(dx: -1, dy: -2)) }
        guard !marks.kinds.isEmpty || bars.count > 0 || listing != nil else { return words }
        let room = listing == nil ? 0 : Self.listingRoom
        return words.union(CGRect(x: -layoutFragmentFrame.minX, y: -room, width: breadth, height: layoutFragmentFrame.height + 2 * room))
    }
    override func draw(at point: CGPoint, in context: CGContext) {
        let padding = textLayoutManager?.textContainer?.lineFragmentPadding ?? 0
        context.saveGState()
        let area = CGRect(x: point.x - layoutFragmentFrame.minX + padding, y: point.y,
                          width: max(0, breadth - 2 * padding), height: layoutFragmentFrame.height)
        marks.draw(in: area, context)
        bars.draw(in: area, besides: marks.kinds.count, context)
        if let listing { ground(in: area.divided(atDistance: listing, from: .minXEdge).remainder, context) }
        if let row, let place = rowArea { row.draw(in: place.offsetBy(dx: point.x, dy: point.y), context) }
        for range in marked { ground(range, at: point, in: context) }
        for code in codes { ground(code.range, at: point, in: context, letters: (above: code.above, below: code.below)) }
        for box in boxes { draw(box.done, place: box.place, font: box.font, at: point, in: context) }
        context.restoreGState()
        if let closed, let arrow = arrowPlace {
            FoldArrow.draw(at: CGPoint(x: point.x + arrow.x, y: point.y + arrow.y), closed: closed, in: context)
        }
        for drawing in drawings {
            guard let line = textLineFragments.first(where: { NSLocationInRange(drawing.place, $0.characterRange) }) else { continue }
            let bounds = line.typographicBounds
            drawing.picture.draw(at: CGPoint(x: point.x + bounds.minX + line.locationForCharacter(at: drawing.place).x,
                                             y: point.y + bounds.minY), in: context)
        }
        super.draw(at: point, in: context)
    }
    private static let listingRoom: CGFloat = 8
    /// The ground of this line of a block of code, which is as wide as the text. The first and the last line have its corners.
    private func ground(in area: CGRect, _ context: CGContext) {
        var above = false, below = false
        if let content = textLayoutManager?.textContentManager as? NSTextContentStorage, let text = content.textStorage {
            let start = content.offset(from: content.documentRange.location, to: rangeInElement.location)
            let end = content.offset(from: content.documentRange.location, to: rangeInElement.endLocation)
            above = start > 0 && start <= text.length && text.attribute(.listing, at: start - 1, effectiveRange: nil) != nil
            below = end >= 0 && end < text.length && text.attribute(.listing, at: end, effectiveRange: nil) != nil
        }
        // A fence without a height leaves no room above and below the code.
        let room = area.height < Self.listingRoom ? Self.listingRoom : 0, top = above ? 0 : room, bottom = below ? 0 : room
        let seen = CGRect(x: area.minX, y: area.minY - top, width: area.width, height: area.height + top + bottom)
        let corner = min(6, seen.width / 2, above || below ? 6 : seen.height / 2)
        guard corner > 0 else { return }
        // Corners that belong to another line are outside of this one.
        let whole = CGRect(x: seen.minX, y: seen.minY - (above ? corner : 0), width: seen.width,
                           height: seen.height + (above ? corner : 0) + (below ? corner : 0))
        // Two lines share an edge between pixels. Each of these belongs to one of them, so that no seam shows.
        let clip = CGRect(x: seen.minX - 1, y: seen.minY - (above ? 0 : 1), width: seen.width + 2,
                          height: seen.height + (above ? 0 : 1) + (below ? 0 : 1))
        context.saveGState()
        context.setShouldAntialias(false)
        context.clip(to: clip)
        context.setShouldAntialias(true)
        context.addPath(CGPath(roundedRect: whole, cornerWidth: corner, cornerHeight: corner, transform: nil))
        context.setFillColor((marks.kinds.isEmpty ? Look.listing : Look.codeBlock).cgColor)
        context.fillPath()
        context.restoreGState()
    }
    /// The box of a task, as high as the letters beside it.
    private func draw(_ done: Bool, place: Int, font: NoteFont, at point: CGPoint, in context: CGContext) {
        guard let line = textLineFragments.first(where: { NSLocationInRange(place, $0.characterRange) }) else { return }
        let bounds = line.typographicBounds, side = (font.pointSize * 0.9).rounded()
        let from = line.locationForCharacter(at: place).x, to = line.locationForCharacter(at: place + 1).x
        let left = point.x + bounds.minX + from + max(0, (to - from - side) / 2)
        let top = point.y + bounds.minY + line.glyphOrigin.y - (font.capHeight + side) / 2
        let area = CGRect(x: left, y: top, width: side, height: side), corner = side * 0.24
        guard done else {
            let edge = area.insetBy(dx: 0.75, dy: 0.75)
            context.addPath(CGPath(roundedRect: edge, cornerWidth: corner, cornerHeight: corner, transform: nil))
            context.setStrokeColor(Look.field.cgColor)
            context.setLineWidth(1.5)
            context.strokePath()
            return
        }
        context.addPath(CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil))
        context.setFillColor(Look.jade.cgColor)
        context.fillPath()
        context.setStrokeColor(Look.page.cgColor)
        context.setLineWidth(side * 0.13)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        let points = [(0.26, 0.52), (0.43, 0.69), (0.75, 0.33)]
        context.addLines(between: points.map { CGPoint(x: left + side * CGFloat($0.0), y: top + side * CGFloat($0.1)) })
        context.strokePath()
    }
    /// The words can go on in the next line, and each line has a ground of its own.
    private func ground(_ range: NSRange, at point: CGPoint, in context: CGContext, letters: (above: CGFloat, below: CGFloat)? = nil) {
        context.setFillColor(letters == nil ? Look.marker.cgColor : Look.code.cgColor)
        for line in textLineFragments {
            let part = NSIntersectionRange(range, line.characterRange), bounds = line.typographicBounds
            guard part.length > 0 else { continue }
            let from = line.locationForCharacter(at: part.location).x
            let to = NSMaxRange(part) < NSMaxRange(line.characterRange) ? line.locationForCharacter(at: NSMaxRange(part)).x : bounds.width
            var area = CGRect(x: point.x + bounds.minX + min(from, to), y: point.y + bounds.minY, width: abs(to - from), height: bounds.height)
            if let letters {
                // What is drawn in another way left nothing of it on the line.
                guard area.width > 1 else { continue }
                let base = point.y + bounds.minY + line.glyphOrigin.y
                area = CGRect(x: area.minX - 2, y: base - letters.above - 1, width: area.width + 4, height: letters.above + letters.below + 2)
            }
            let corner = min(letters == nil ? 3 : 4, area.width / 2, area.height / 2)
            guard corner > 0 else { continue }
            context.addPath(CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil))
            context.fillPath()
        }
    }
}

extension GlyphParagraphs: NSTextLayoutManagerDelegate {
    func textLayoutManager(_ textLayoutManager: NSTextLayoutManager, textLayoutFragmentFor location: NSTextLocation,
                           in textElement: NSTextElement) -> NSTextLayoutFragment {
        let plain = { NSTextLayoutFragment(textElement: textElement, range: textElement.elementRange) }
        guard let text = (textElement as? NSTextParagraph)?.attributedString, text.length > 0 else { return plain() }
        let marks = text.attribute(.callout, at: 0, effectiveRange: nil) as? CalloutMarks
        let closed = text.attribute(.foldArrow, at: 0, effectiveRange: nil) as? Bool
        var drawings: [(place: Int, picture: LineDrawing)] = []
        text.enumerateAttribute(.drawing, in: NSRange(location: 0, length: text.length)) { value, place, _ in
            if let value = value as? LineDrawing { drawings.append((place.location, value)) }
        }
        var marked: [NSRange] = []
        text.enumerateAttribute(.marked, in: NSRange(location: 0, length: text.length)) { value, place, _ in
            if value != nil { marked.append(place) }
        }
        let bars = text.attribute(.quoted, at: 0, effectiveRange: nil) as? QuoteBars
        var codes: [(range: NSRange, above: CGFloat, below: CGFloat)] = []
        text.enumerateAttribute(.inlineCode, in: NSRange(location: 0, length: text.length)) { value, place, _ in
            guard value != nil else { return }
            // The signs around it can be hidden, and are no letters then.
            var above: CGFloat = 0, below: CGFloat = 0
            text.enumerateAttribute(.font, in: place) { font, _, _ in
                guard let font = font as? NoteFont else { return }
                above = max(above, font.ascender)
                below = max(below, -font.descender)
            }
            codes.append((range: place, above: above, below: below))
        }
        var boxes: [(place: Int, done: Bool, font: NoteFont)] = []
        text.enumerateAttribute(.box, in: NSRange(location: 0, length: text.length)) { value, place, _ in
            guard let done = value as? Bool, let font = text.attribute(.font, at: place.location, effectiveRange: nil) as? NoteFont else { return }
            boxes.append((place: place.location, done: done, font: font))
        }
        let row = text.attribute(.tableRow, at: 0, effectiveRange: nil) as? RowLines
        let listing = text.attribute(.listing, at: 0, effectiveRange: nil) as? CGFloat
        guard marks != nil || bars != nil || row != nil || listing != nil || closed != nil || !drawings.isEmpty || !marked.isEmpty || !codes.isEmpty || !boxes.isEmpty
        else { return plain() }
        let fragment = BlockFragment(textElement: textElement, range: textElement.elementRange)
        if let bars { fragment.bars = bars }
        if let row {
            fragment.row = row
            var ascent: CGFloat = 0
            text.enumerateAttributes(in: NSRange(location: 0, length: text.length)) { looks, _, _ in
                if let font = looks[.font] as? NoteFont { ascent = max(ascent, font.ascender) }
                if let picture = looks[.attachment] as? NSTextAttachment { ascent = max(ascent, picture.bounds.maxY) }
            }
            fragment.rowAscent = ascent
        }
        if let listing {
            // The mark of a list can stand before the first fence.
            var indent: CGFloat = 0
            text.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: text.length)) { style, _, _ in
                indent = max(indent, (style as? NSParagraphStyle)?.firstLineHeadIndent ?? 0)
            }
            fragment.listing = max(0, indent - listing)
        }
        fragment.codes = codes
        fragment.boxes = boxes
        if let marks { fragment.marks = marks }
        fragment.drawings = drawings
        fragment.closed = closed
        fragment.marked = marked
        return fragment
    }
}

extension ReadingLayout {
    /// The words of a callout are no quotation, so they have the colour of the page.
    /// Its quote sets it off already.
    static func callout(_ kind: String, at range: NSRange, to storage: NSTextStorage,
                        foreground: NoteColor) {
        let lines = storage.mutableString.paragraphRange(for: range)
        let around = (storage.attribute(.callout, at: range.location, effectiveRange: nil) as? CalloutMarks)?.kinds ?? []
        storage.addAttribute(.callout, value: CalloutMarks(around + [kind]), range: lines)
        storage.addAttribute(.foregroundColor, value: foreground, range: range)
    }

    static func title(at range: NSRange, to storage: NSTextStorage, face: NoteFont) {
        storage.addAttribute(.font, value: face, range: range)
        guard let marks = storage.attribute(.callout, at: range.location, effectiveRange: nil) as? CalloutMarks,
              let color = marks.kinds.last.flatMap(CalloutMarks.color) else { return }
        storage.addAttribute(.foregroundColor, value: color, range: range)
    }

    /// Without its picture, a formula in a table or of another note looks like code, and its signs are not shown.
    static func plain(_ formula: NoteFormula, in storage: NSTextStorage, face: NoteFont, clear: [NSAttributedString.Key: Any]) {
        let text = storage.mutableString, whole = NSRange(location: formula.start, length: formula.end - formula.start)
        var sign = 0
        while sign < 2, sign * 2 + 2 < whole.length, text.character(at: whole.location + sign) == 36,
              text.character(at: NSMaxRange(whole) - 1 - sign) == 36 { sign += 1 }
        guard sign > 0 else { return }
        storage.addAttribute(.font, value: face, range: whole)
        for place in [whole.location, NSMaxRange(whole) - sign] { storage.addAttributes(clear, range: NSRange(location: place, length: sign)) }
    }

    /// The picture takes the place of the first character. The others are not shown.
    static func draw(_ formula: NoteFormula, _ picture: FormulaPicture, to storage: NSTextStorage,
                     room: CGFloat, clear: [NSAttributedString.Key: Any]) {
        let text = storage.mutableString
        let whole = NSRange(location: formula.start, length: formula.end - formula.start)
        storage.addAttributes(clear, range: whole)
        storage.addAttribute(.formula, value: PlacedFormula(picture, room: room, tex: formula.tex), range: NSRange(location: whole.location, length: 1))
        guard formula.alone else { return }
        let first = text.paragraphRange(for: NSRange(location: whole.location, length: 0))
        let current = storage.attribute(.paragraphStyle, at: whole.location, effectiveRange: nil) as? NSParagraphStyle
        guard let style = current?.mutableCopy() as? NSMutableParagraphStyle else { return }
        style.alignment = .center
        style.paragraphSpacingBefore = 6
        style.paragraphSpacing = 6
        storage.addAttribute(.paragraphStyle, value: style, range: first)
        guard NSMaxRange(first) < NSMaxRange(whole) else { return }
        // The other lines of the source take no room.
        let rest = text.paragraphRange(for: NSRange(location: NSMaxRange(first), length: NSMaxRange(whole) - NSMaxRange(first)))
        let thin = NSMutableParagraphStyle()
        thin.maximumLineHeight = 1
        storage.addAttributes(clear, range: rest)
        storage.addAttribute(.paragraphStyle, value: thin, range: rest)
    }
}
