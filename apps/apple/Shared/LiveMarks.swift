import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Where live preview shows the source as it is written.
struct LiveReveal: Equatable {
    /// The lines of the selection. Their marks show.
    var lines = NSRange(location: 0, length: 0)
    /// The start of the bullet or the box that the caret touches, or -1. The others stay drawn, also on these lines.
    var marker = -1

    static let nothing = LiveReveal()
    init() {}
    init(_ selection: NSRange, in text: NSString, of markdown: Markdown) {
        let start = min(selection.location, text.length), end = min(NSMaxRange(selection), text.length)
        lines = text.lineRange(for: NSRange(location: start, length: end - start))
        marker = markdown.marker(touchedBy: end)
    }
    func shows(_ range: NSRange) -> Bool { range.location < NSMaxRange(lines) && NSMaxRange(range) > lines.location }
}

extension Markdown {
    /// The start of the bullet or the box at the caret, or -1. The box takes the place of its bullet too.
    func marker(touchedBy caret: Int) -> Int {
        spans.first { span in
            guard span.kind == "bullet" || span.kind == "task" else { return false }
            return caret >= span.start - (span.kind == "task" ? 2 : 0) && caret <= span.end
        }?.start ?? -1
    }
}

/// What live preview leaves out of the source. It is collected while the styles of a part are written.
struct LiveMarks {
    let reveal: LiveReveal
    /// These take no room.
    private(set) var hidden: [NSRange] = []
    /// The fences of a block of code keep their line, so that nothing moves when the caret comes to them.
    private(set) var clear: [NSRange] = []
    private(set) var bullets: [NSRange] = []
    private(set) var boxes: [NSRange] = []
    private(set) var rules: [NSRange] = []
    private var blocks: [NSRange] = [], kept: [NSRange] = [], titles: Set<Int> = []
    private var marks: [NSRange] = []

    init(_ reveal: LiveReveal) { self.reveal = reveal }

    mutating func add(_ kind: String, _ range: NSRange) {
        switch kind {
        case "bullet": if range.location != reveal.marker { bullets.append(range) }
        case "task": boxes.append(range)
        case "rule": if !reveal.shows(range) { rules.append(range) }
        case "block": blocks.append(range)
        // These show as they are written.
        case "footnote": kept.append(range)
        case "callout-title": titles.insert(NSMaxRange(range))
        case "hidden": marks.append(range)
        default: break
        }
    }
    mutating func finish(in text: NSString) {
        for mark in marks {
            guard !titles.contains(mark.location),
                  !kept.contains(where: { NSIntersectionRange($0, mark).length > 0 }) else { continue }
            split(mark, text)
        }
        boxes.removeAll { $0.location == reveal.marker }
    }
    // One piece can hold the marks of a quote, the indentation of a list and what stands before the text.
    // The indentation stays, because a list has no other here.
    private mutating func split(_ mark: NSRange, _ text: NSString) {
        let end = NSMaxRange(mark)
        func blank(_ at: Int) -> Bool { [9, 10, 13, 32].contains(text.character(at: at)) }
        var at = mark.location, last = -1
        while at < end, blank(at) || text.character(at: at) == 62 {
            if text.character(at: at) == 62 { last = at }
            at += 1
        }
        if last >= 0 {
            let stop = last + 1 < end && text.character(at: last + 1) == 32 ? last + 2 : last + 1
            let quote = NSRange(location: mark.location, length: stop - mark.location)
            if !reveal.shows(quote) { hidden.append(quote) }
        }
        guard at < end else { return }
        let rest = NSRange(location: at, length: end - at)
        // The kind of a callout is part of what a person writes here.
        if rest.length >= 2, text.substring(with: NSRange(location: at, length: 2)) == "[!" { return }
        if let box = boxes.first(where: { $0.location == end }) {
            // The hyphen before a box goes and comes with the box.
            if box.location != reveal.marker { hidden.append(rest) }
        } else if !reveal.shows(rest) {
            if blocks.contains(where: { NSIntersectionRange($0, rest).length > 0 }) { clear.append(rest) } else { hidden.append(rest) }
        }
    }
}
