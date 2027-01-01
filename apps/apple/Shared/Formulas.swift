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
                    "color": look.dark ? "#ffffff" : "#000000", "fonts": SystemFonts.paths(for: part.map(\.look.tex).joined().filter { !$0.isASCII })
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
    var marked: [NSRange] = []
    var drawings: [(place: Int, picture: LineDrawing)] = []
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
        guard !marks.kinds.isEmpty else { return super.renderingSurfaceBounds }
        return super.renderingSurfaceBounds.union(CGRect(x: -layoutFragmentFrame.minX, y: 0,
                                                         width: breadth, height: layoutFragmentFrame.height))
    }
    override func draw(at point: CGPoint, in context: CGContext) {
        let padding = textLayoutManager?.textContainer?.lineFragmentPadding ?? 0
        context.saveGState()
        marks.draw(in: CGRect(x: point.x - layoutFragmentFrame.minX + padding, y: point.y,
                              width: max(0, breadth - 2 * padding), height: layoutFragmentFrame.height), context)
        for range in marked { ground(range, at: point, in: context) }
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
    /// The words can go on in the next line, and each line has a ground of its own.
    private func ground(_ range: NSRange, at point: CGPoint, in context: CGContext) {
        context.setFillColor(Look.marker.cgColor)
        for line in textLineFragments {
            let part = NSIntersectionRange(range, line.characterRange), bounds = line.typographicBounds
            guard part.length > 0 else { continue }
            let from = line.locationForCharacter(at: part.location).x
            let to = NSMaxRange(part) < NSMaxRange(line.characterRange) ? line.locationForCharacter(at: NSMaxRange(part)).x : bounds.width
            let area = CGRect(x: point.x + bounds.minX + min(from, to), y: point.y + bounds.minY, width: abs(to - from), height: bounds.height)
            let corner = min(3, area.width / 2, area.height / 2)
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
        guard marks != nil || closed != nil || !drawings.isEmpty || !marked.isEmpty else { return plain() }
        let fragment = BlockFragment(textElement: textElement, range: textElement.elementRange)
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
