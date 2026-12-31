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
    private struct Drawn: Decodable { let png: Data, width, height, depth, whole: CGFloat }
    var dark = false
    var changed: () -> Void = {}
    private var known: [FormulaLook: Entry] = [:]
    private var wishes: Set<Wish> = []
    private var task: Task<Void, Never>?
    #if os(iOS)
    nonisolated private static let zoom: CGFloat = 3
    #else
    nonisolated private static let zoom: CGFloat = 2
    #endif

    func picture(_ formula: NoteFormula, size: CGFloat, room: CGFloat, core: Core) -> FormulaPicture? {
        let look = FormulaLook(tex: formula.tex, display: formula.display, size: size, dark: dark)
        switch known[look] {
        case .unreadable: return nil
        case .drawn(let picture) where picture.fits(room): return picture
        default: break
        }
        wishes.insert(Wish(look: look, room: room))
        if task == nil { task = Task { [weak self] in await self?.draw(core) } }
        return nil
    }

    private func draw(_ core: Core) async {
        // The rest of the page adds its formulas first.
        await Task.yield()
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
                    "color": look.dark ? "#ffffff" : "#000000", "fonts": FormulaBook.fonts(for: part.map(\.look.tex))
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
            if known.count > 500 { known.removeAll() }
            // Without an answer the source stays, or the page would ask again and again.
            for (wish, picture) in zip(part, drawn ?? part.map { _ in nil }) { known[wish.look] = picture.map { .drawn($0) } ?? .unreadable }
        }
        wishes = []
        task = nil
        changed()
    }

    /// The core looks for fonts itself on a Mac. On iOS it has to be told where the fonts of the
    /// words in a formula are.
    nonisolated private static func fonts(for formulas: [String]) -> [String] {
        #if os(iOS)
        let words = formulas.joined().filter { !$0.isASCII }
        guard !words.isEmpty else { return [] }
        let base = CTFontCreateUIFontForLanguage(.system, 16, nil) ?? CTFontCreateWithName("Helvetica" as CFString, 16, nil)
        var paths: Set<String> = []
        for letter in Set(words).prefix(200) {
            let text = String(letter) as CFString
            let font = CTFontCreateForString(base, text, CFRange(location: 0, length: CFStringGetLength(text)))
            if let address = CTFontCopyAttribute(font, kCTFontURLAttribute) as? URL { paths.insert(address.path) }
        }
        return paths.sorted()
        #else
        return []
        #endif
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
    init(_ picture: FormulaPicture, room: CGFloat) { self.picture = picture; self.room = room }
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
}

/// A paragraph of a callout, with the areas and the bars of the callouts around it.
final class CalloutFragment: NSTextLayoutFragment {
    var marks = CalloutMarks([])
    private var breadth: CGFloat { textLayoutManager?.textContainer?.size.width ?? layoutFragmentFrame.width }
    override var renderingSurfaceBounds: CGRect {
        super.renderingSurfaceBounds.union(CGRect(x: -layoutFragmentFrame.minX, y: 0,
                                                  width: breadth, height: layoutFragmentFrame.height))
    }
    override func draw(at point: CGPoint, in context: CGContext) {
        let padding = textLayoutManager?.textContainer?.lineFragmentPadding ?? 0
        context.saveGState()
        for (depth, kind) in marks.kinds.enumerated() {
            guard let color = CalloutMarks.color(kind) else { continue }
            let left = padding + CGFloat(depth) * CalloutMarks.inset
            let area = CGRect(x: point.x - layoutFragmentFrame.minX + left, y: point.y,
                              width: max(0, breadth - padding - left), height: layoutFragmentFrame.height)
            context.setFillColor(color.withAlphaComponent(0.1).cgColor)
            context.fill(area)
            context.setFillColor(color.cgColor)
            context.fill(CGRect(x: area.minX, y: area.minY, width: 3, height: area.height))
        }
        context.restoreGState()
        super.draw(at: point, in: context)
    }
}

extension GlyphParagraphs: NSTextLayoutManagerDelegate {
    func textLayoutManager(_ textLayoutManager: NSTextLayoutManager, textLayoutFragmentFor location: NSTextLocation,
                           in textElement: NSTextElement) -> NSTextLayoutFragment {
        guard let paragraph = textElement as? NSTextParagraph, paragraph.attributedString.length > 0,
              let marks = paragraph.attributedString.attribute(.callout, at: 0, effectiveRange: nil) as? CalloutMarks
        else { return NSTextLayoutFragment(textElement: textElement, range: textElement.elementRange) }
        let fragment = CalloutFragment(textElement: textElement, range: textElement.elementRange)
        fragment.marks = marks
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

    /// The picture takes the place of the first character. The others are not shown.
    static func draw(_ formula: NoteFormula, _ picture: FormulaPicture, to storage: NSTextStorage,
                     room: CGFloat, clear: [NSAttributedString.Key: Any]) {
        let text = storage.mutableString
        let whole = NSRange(location: formula.start, length: formula.end - formula.start)
        storage.addAttributes(clear, range: whole)
        storage.addAttribute(.formula, value: PlacedFormula(picture, room: room), range: NSRange(location: whole.location, length: 1))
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
