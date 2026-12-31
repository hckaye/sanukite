import SwiftUI

/// Finds a callout again after a change of the text: the line of its title, and how many before it have the same one.
struct FoldKey: Hashable {
    let line: String
    let turn: Int
}

/// A callout whose lines below the title can be hidden. That is kept while the note is open, and never written.
struct FoldingCallout: Equatable {
    /// Where the line of the title begins.
    var title: Int
    /// The lines below it, with the break of the last one.
    var body: NSRange
    /// Whether the last line has a break.
    let ends: Bool
    /// What the note says.
    let closed: Bool
    let key: FoldKey
    /// The title without Markdown, for a screen reader.
    let name: String
    var whole: NSRange { NSRange(location: title, length: NSMaxRange(body) - title) }
    /// The last place of the caret that is still inside.
    var last: Int { NSMaxRange(body) - (ends ? 1 : 0) }
    func touches(_ from: Int, _ to: Int) -> Bool { title <= to && last >= from }
    /// Where the caret goes on that is not to stay inside.
    var wayOut: Int? { last < NSMaxRange(body) ? NSMaxRange(body) : title > 0 ? title - 1 : nil }
    func moved(_ place: (Int) -> Int) -> FoldingCallout {
        var result = self
        result.title = place(title)
        result.body = NSRange(location: place(body.location), length: place(NSMaxRange(body)) - place(body.location))
        return result
    }
}

extension Markdown {
    mutating func findCallouts(_ bodies: [(body: NSRange, closed: Bool)], in text: NSString) {
        var turns: [String: Int] = [:]
        callouts = bodies.compactMap { found in
            guard found.body.location > 0, NSMaxRange(found.body) <= text.length else { return nil }
            let line = text.lineRange(for: NSRange(location: found.body.location - 1, length: 0)), words = text.substring(with: line)
            let turn = turns[words, default: 0]
            turns[words] = turn + 1
            return FoldingCallout(title: line.location, body: found.body, ends: [10, 13].contains(text.character(at: NSMaxRange(found.body) - 1)),
                                  closed: found.closed, key: FoldKey(line: words, turn: turn), name: spokenTitle(of: line, in: text))
        }
    }
    private func spokenTitle(of line: NSRange, in text: NSString) -> String {
        let near = spans.filter { $0.start < NSMaxRange(line) && $0.end > line.location }
        guard let title = near.first(where: { $0.kind == "callout-title" }) else { return text.substring(with: line) }
        let words = NSMutableString(string: text.substring(with: NSRange(location: title.start, length: title.end - title.start)))
        // From the end, so that the places before stay right.
        let signs = near.filter { ["hidden", "unread"].contains($0.kind) && $0.start >= title.start && $0.end <= title.end }
        for sign in signs.sorted(by: { $0.start > $1.start }) {
            words.deleteCharacters(in: NSRange(location: sign.start - title.start, length: sign.end - sign.start))
        }
        let plain = (words as String).trimmingCharacters(in: .whitespacesAndNewlines)
        return near.contains { $0.kind == "titlecase" } ? plain.prefix(1).uppercased() + plain.dropFirst() : plain
    }
    /// The callouts of which a part stands in a part of the text.
    func callouts(in window: NSRange) -> [FoldingCallout] {
        callouts.filter { $0.title < NSMaxRange(window) && NSMaxRange($0.body) > window.location }
    }
}

extension NSAttributedString.Key {
    /// Whether the lines below a title are hidden. The title gets an arrow for it.
    static let foldArrow = NSAttributedString.Key("app.sanukite.foldArrow")
}

/// The arrow at the end of the title of a callout that folds.
enum FoldArrow {
    /// The room that a title leaves free for it.
    static let room: CGFloat = 26
    static func draw(at middle: CGPoint, closed: Bool, in context: CGContext) {
        let long: CGFloat = 4.5, short: CGFloat = 2.25
        let steps = [(-long, -short), (0, short), (long, -short)]
        let points = steps.map { CGPoint(x: middle.x + (closed ? $0.1 : $0.0), y: middle.y + (closed ? $0.0 : $0.1)) }
        context.saveGState()
        context.setStrokeColor(Look.muted.cgColor)
        context.setLineWidth(1.8)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.addLines(between: points)
        context.strokePath()
        context.restoreGState()
    }
}

extension ReadingLayout {
    static func arrow(onLineOf title: Int, closed: Bool, storage: NSTextStorage) {
        let line = storage.mutableString.paragraphRange(for: NSRange(location: title, length: 0))
        guard line.length > 0 else { return }
        let style = NSMutableParagraphStyle()
        if let now = storage.attribute(.paragraphStyle, at: line.location, effectiveRange: nil) as? NSParagraphStyle { style.setParagraphStyle(now) }
        style.tailIndent = -FoldArrow.room
        storage.addAttributes([.paragraphStyle: style, .foldArrow: closed], range: line)
    }

    /// Lines that are not there for a reader. They stay in the text, and take no room.
    static func vanish(_ lines: NSRange, storage: NSTextStorage, clear: [NSAttributedString.Key: Any]) {
        guard lines.length > 0 else { return }
        let thin = NSMutableParagraphStyle()
        thin.maximumLineHeight = 0.01
        var look = clear
        look[.paragraphStyle] = thin
        storage.setAttributes(look, range: lines)
    }
}

extension NotePage {
    /// Where the line of a title that folds begins, at a place of the text view, or at its arrow only.
    func foldTitle(at point: CGPoint, arrowOnly: Bool) -> Int? {
        guard let layout = textLayoutManager else { return nil }
        let y = point.y - textTop
        guard y >= 0, let fragment = layout.textLayoutFragment(for: CGPoint(x: 0, y: y)) as? BlockFragment,
              let arrow = fragment.arrowPlace else { return nil }
        let frame = fragment.layoutFragmentFrame
        guard frame.minY <= y, y < frame.maxY else { return nil }
        if arrowOnly, abs(point.x - textLeft - frame.minX - arrow.x) > Look.target / 2 { return nil }
        return layout.offset(from: layout.documentRange.location, to: fragment.rangeInElement.location)
    }
}

extension Desk {
    func isClosed(_ callout: FoldingCallout) -> Bool { folding[callout.key] ?? callout.closed }
    func fold(_ callout: FoldingCallout, closed: Bool) {
        folding[callout.key] = closed
        paint += 1
    }
    /// Opens what hides a place that somebody went to. Whether anything was closed there.
    @discardableResult
    func unfold(around place: Int) -> Bool {
        let hiding = structure.callouts.filter { $0.body.location <= place && place <= $0.last && isClosed($0) }
        for callout in hiding { folding[callout.key] = false }
        return !hiding.isEmpty
    }
}

extension Editor.Coordinator {
    private var callouts: [FoldingCallout] { (reading?.markdown ?? desk.structure).callouts }
    /// The callout whose title is at a place of the text view. Where somebody writes, only the arrow counts.
    func callout(at point: CGPoint) -> FoldingCallout? {
        guard mode == .live || mode == .read, !applying, document == desk.document, desk.annotationsReady,
              let start = hold.page?.foldTitle(at: point, arrowOnly: mode == .live) else { return nil }
        return callouts.first { $0.title == start }
    }
    /// Hides the lines below a title, or shows them.
    @discardableResult
    func turn(_ callout: FoldingCallout) -> Bool {
        guard !applying, !desk.composing, desk.annotationsReady else { return false }
        let inside = reveal()?.touches(callout) == true, closing = inside || !desk.isClosed(callout)
        if inside {
            // Who hides the lines with the caret goes on below them.
            guard let place = callout.wayOut else { return false }
            chosen = NSRange(location: place, length: 0)
        }
        if let page = hold.page, let line = page.place(of: callout.title) {
            hold.hold(callout.title, .below(line.top - page.pageTop), enough: 8)
        }
        desk.fold(callout, closed: closing)
        announce(Self.spoken(callout, closed: closing))
        return true
    }
    private static func spoken(_ callout: FoldingCallout, closed: Bool) -> String {
        closed ? tr("{0}, collapsed", callout.name) : tr("{0}, expanded", callout.name)
    }
    /// The titles that can be seen. One inside of closed lines cannot.
    private var titles: [FoldingCallout] {
        let closed = callouts.filter { desk.isClosed($0) }
        return callouts.filter { item in !closed.contains { $0.body.location <= item.title && item.title < NSMaxRange($0.body) } }
    }
    /// A key goes from title to title in the reading view. False where there is no other one.
    func stepFold(_ step: Int) -> Bool {
        guard mode == .read, !titles.isEmpty else { return false }
        let now = chosen, first = now.length == 0 ? now.location : now.location + 1
        guard let next = step > 0 ? titles.first(where: { $0.title >= first }) : titles.last(where: { $0.title < now.location }) else { return false }
        chosen = NSRange(location: next.title, length: next.body.location - 1 - next.title)
        hold.hold(next.title, .show)
        announce(Self.spoken(next, closed: desk.isClosed(next)))
        return true
    }
    /// The same for the key that folds the title it went to.
    func turnChosenFold() -> Bool {
        guard mode == .read, chosen.length > 0, let title = titles.first(where: { $0.title == chosen.location }) else { return false }
        return turn(title)
    }
    /// A screen reader finds every title with its state among the actions of the text.
    func offerFolds() {
        let shown = mode == .source ? [] : titles
        nameActions(shown.map { callout in
            (name: Self.spoken(callout, closed: desk.isClosed(callout)), act: { [weak self] in self?.turn(callout) ?? false })
        })
    }
}
