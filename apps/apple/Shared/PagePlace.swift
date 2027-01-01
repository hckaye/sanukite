import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// A line of the note and how far below the edge of the page it stands.
struct PageSpot: Codable, Equatable {
    var line: Int
    var below: Double
}

/// Where a line belongs on the page.
enum PageAim: Equatable {
    /// Where it is when it can be seen well, or else a fifth from the top.
    case show
    /// This far below the edge.
    case below(CGFloat)
    /// Wherever the caret is, with a little room around it.
    case caret

    /// Two lines, and less where the page is low.
    static func room(line height: CGFloat, page: CGFloat) -> CGFloat { min(height * 2, 48, page / 4) }

    /// How far below the edge a line is to stand that stands `below` it now.
    func wanted(below: CGFloat, height: CGFloat, page: CGFloat) -> CGFloat {
        let room = Self.room(line: height, page: page), lowest = max(0, page - height - room)
        switch self {
        case .below(let place): return place
        case .caret: return min(max(below, min(room, lowest)), lowest)
        case .show: return below >= room && below <= lowest ? below : page * 0.2
        }
    }
}

/// The part of a text view that is on the screen. Heights are in the coordinates of the text view.
@MainActor protocol NotePage: AnyObject {
    var pageTop: CGFloat { get }
    var pageHeight: CGFloat { get }
    /// How far the page can go down.
    var lastTop: CGFloat { get }
    /// Where the first line of the text begins.
    var textTop: CGFloat { get }
    var textLeft: CGFloat { get }
    var caretPlace: Int { get }
    /// The person scrolls, so the page is theirs.
    var handMoves: Bool { get }
    var textLayoutManager: NSTextLayoutManager? { get }
    func turn(to top: CGFloat)
}

extension NotePage {
    var textLeft: CGFloat { 0 }
    /// Lays out what is on the screen. Heights above it were only guessed until now, and the lines
    /// move when those become known, so this comes before any line is looked up.
    func settle() {
        guard let layout = textLayoutManager else { return }
        let top = max(0, pageTop - textTop)
        _ = layout.textLayoutFragment(for: CGPoint(x: 0, y: top))
        layout.ensureLayout(for: CGRect(x: 0, y: top, width: 1, height: pageHeight))
    }
    /// The line of an offset.
    func place(of offset: Int) -> (top: CGFloat, height: CGFloat)? {
        guard let line = textLayoutManager?.line(at: offset) else { return nil }
        return (line.top + textTop, line.height)
    }
    /// Whether a place of the text view is below the last line.
    func isBelowText(_ point: CGPoint) -> Bool {
        guard let length = (textLayoutManager?.textContentManager as? NSTextContentStorage)?.textStorage?.length,
              let last = place(of: length) else { return false }
        return point.y >= last.top + last.height
    }
    /// The line to come back to: the one with the caret when it can be seen, or else the top one.
    func spot(withCaret: Bool) -> PageSpot? {
        guard pageHeight > 1 else { return nil }
        settle()
        if withCaret, let line = place(of: caretPlace) {
            let below = line.top - pageTop
            if below >= 0, below + line.height <= pageHeight { return PageSpot(line: caretPlace, below: Double(below)) }
        }
        guard let first = textLayoutManager?.firstLine(from: pageTop - textTop), let line = place(of: first) else { return nil }
        return PageSpot(line: first, below: Double(line.top - pageTop))
    }
}

extension NSTextLayoutManager {
    /// The top and the height of the line at an offset. A line that was not on the screen yet is laid out for it.
    func line(at offset: Int) -> (top: CGFloat, height: CGFloat)? {
        guard let place = location(documentRange.location, offsetBy: offset) else { return nil }
        var found: NSTextLayoutFragment?
        enumerateTextLayoutFragments(from: place, options: [.ensuresLayout]) { fragment in
            found = fragment
            return false
        }
        if found == nil {
            // The empty line at the end belongs to the paragraph before it.
            enumerateTextLayoutFragments(from: documentRange.endLocation,
                                         options: [.reverse, .ensuresLayout, .ensuresExtraLineFragment]) { fragment in
                found = fragment
                return false
            }
        }
        guard let fragment = found else { return nil }
        let inside = self.offset(from: fragment.rangeInElement.location, to: place), frame = fragment.layoutFragmentFrame
        guard let line = fragment.textLineFragments.first(where: { NSLocationInRange(inside, $0.characterRange) })
                ?? fragment.textLineFragments.last else { return (frame.minY, frame.height) }
        return (frame.minY + line.typographicBounds.minY, line.typographicBounds.height)
    }
    /// The offset of the first line that is not cut at this height.
    func firstLine(from top: CGFloat) -> Int? {
        guard let first = textLayoutFragment(for: CGPoint(x: 0, y: max(0, top))) else { return nil }
        var result: Int?
        enumerateTextLayoutFragments(from: first.rangeInElement.location, options: [.ensuresLayout]) { fragment in
            for line in fragment.textLineFragments
            where fragment.layoutFragmentFrame.minY + line.typographicBounds.minY >= top - 1 {
                result = self.offset(from: self.documentRange.location, to: fragment.rangeInElement.location)
                    + line.characterRange.location
                return false
            }
            return true
        }
        return result
    }
}

/// Keeps a line where it belongs. A text view knows how high lines are only once it has laid them out, and
/// styles, pictures and tables come after that. So the line is looked up again until it stays.
@MainActor final class PageHold {
    private struct Held {
        let line: Int
        var aim: PageAim
        let enough: Int
        var frames = 0
        var still = 0
    }
    private var held: Held?
    private var running = false
    weak var page: (any NotePage)?

    /// Where the page is on its way to.
    var target: PageSpot? {
        guard let held, case .below(let place) = held.aim else { return nil }
        return PageSpot(line: held.line, below: Double(place))
    }
    func release() { held = nil }

    /// Holds a line until it did not move for some frames, for four seconds at most.
    func hold(_ line: Int, _ aim: PageAim, enough: Int = 30) {
        held = Held(line: line, aim: aim, enough: enough)
        guard step(), !running else { return }
        running = true
        Task { [weak self] in
            repeat { try? await Task.sleep(for: .milliseconds(16)) } while self?.step() == true
            self?.running = false
        }
    }
    func followCaret() { hold(0, .caret, enough: 12) }

    /// Whether the line may still move.
    private func step() -> Bool {
        guard var next = held, let page else {
            held = nil
            return false
        }
        next.frames += 1
        guard next.frames <= 240, next.still <= next.enough, !page.handMoves else {
            held = nil
            return false
        }
        held = next
        let height = page.pageHeight
        guard height > 1 else { return true }
        page.settle()
        guard let line = page.place(of: next.aim == .caret ? page.caretPlace : next.line) else { return true }
        let below = line.top - page.pageTop
        let wanted = next.aim.wanted(below: below, height: line.height, page: height)
        if next.aim == .show { next.aim = .below(wanted) }
        let goal = min(max(page.pageTop + below - wanted, 0), max(0, page.lastTop))
        if abs(goal - page.pageTop) >= 1 {
            page.turn(to: goal)
            next.still = 0
        } else { next.still += 1 }
        held = next
        return true
    }

    /// Runs what changes the height of lines. The page stays where it is, unless it is on its way already.
    func keep(withCaret: Bool, while change: () -> Void) {
        let place = held == nil && page?.handMoves == false ? page?.spot(withCaret: withCaret) : nil
        change()
        if let place { hold(place.line, .below(CGFloat(place.below)), enough: 8) }
        else if held != nil { _ = step() }
    }

    /// Goes back to a line of the source in a text that shows it, perhaps with other notes between its lines.
    func stay(_ spot: PageSpot, reading: EmbeddedReading?, enough: Int = 30) {
        let line = reading?.displayRange(NSRange(location: spot.line, length: 0)).location ?? spot.line
        hold(line, .below(CGFloat(spot.below)), enough: enough)
    }

    /// Brings a note to the screen: where it was left, or where something was found in it.
    func land(_ desk: Desk, reading: EmbeddedReading?, newText: Bool) {
        release()
        if let spot = desk.spot { stay(spot, reading: reading) }
        else if desk.scroll > 0 { page?.turn(to: CGFloat(desk.scroll)) }
        else {
            // What can be seen already does not move the page, but only in the text that was there before.
            if newText { page?.turn(to: 0) }
            hold(reading?.displayRange(desk.selection).location ?? desk.selection.location, .show)
        }
    }
}
