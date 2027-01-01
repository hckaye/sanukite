import CoreText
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
    /// The selection itself. It opens the formulas and pictures between other words, and `touched` tells them apart.
    private(set) var from = -1, to = -1
    private var touched = 0
    /// The callouts that the selection opens.
    private(set) var callouts: [NSRange] = []

    static let nothing = LiveReveal()
    init() {}
    init(_ selection: NSRange, in text: NSString, of markdown: Markdown) {
        from = min(selection.location, text.length)
        to = min(NSMaxRange(selection), text.length)
        lines = text.lineRange(for: NSRange(location: from, length: to - from))
        marker = markdown.marker(touchedBy: to)
        touched = markdown.touched(from: from, to: to)
        callouts = markdown.callouts.filter { $0.touches(from, to) }.map(\.whole)
    }
    /// Whether the page looks the same. The caret can move inside a word without a change.
    static func == (one: LiveReveal, other: LiveReveal) -> Bool {
        one.lines == other.lines && one.marker == other.marker && one.touched == other.touched && one.callouts == other.callouts
    }
    /// What looks different when the selection goes from one place to another.
    static func parts(from old: LiveReveal, to new: LiveReveal) -> [NSRange] {
        [old.lines, new.lines] + (old.callouts == new.callouts ? [] : old.callouts + new.callouts)
    }
    func shows(_ range: NSRange) -> Bool { range.location < NSMaxRange(lines) && NSMaxRange(range) > lines.location }
}

extension Markdown {
    /// The start of the bullet or the box at the caret, or -1. The box takes the place of its bullet too.
    func marker(touchedBy caret: Int) -> Int {
        spans(around: caret).first { span in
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
    private var blocks: [NSRange] = []
    private var marks: [NSRange] = []

    init(_ reveal: LiveReveal) { self.reveal = reveal }

    mutating func add(_ kind: String, _ range: NSRange) {
        switch kind {
        case "bullet": if range.location != reveal.marker { bullets.append(range) }
        case "task": boxes.append(range)
        case "rule": if !reveal.shows(range) { rules.append(range) }
        case "block": blocks.append(range)
        case "hidden": marks.append(range)
        default: break
        }
    }
    mutating func finish(in text: NSString) {
        for mark in marks { split(mark, text) }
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
        if let box = boxes.first(where: { $0.location == end }) {
            // The hyphen before a box goes and comes with the box.
            if box.location != reveal.marker { hidden.append(rest) }
        } else if !reveal.shows(rest) {
            if blocks.contains(where: { NSIntersectionRange($0, rest).length > 0 }) { clear.append(rest) } else { hidden.append(rest) }
        }
    }
}

/// Letters of a writing that has no italic, as Japanese, lean by their font.
enum Slant {
    /// The fonts for those parts of some words, whose own font is the italic one.
    static func faces(for face: NoteFont, in text: NSString, _ range: NSRange) -> [(NSRange, NoteFont)] {
        let base = face as CTFont, upright = !isItalic(base)
        var runs: [NSRange] = []
        text.enumerateSubstrings(in: range, options: .byComposedCharacterSequences) { letter, place, _, _ in
            guard let first = letter?.unicodeScalars.first, upright || first.value >= 0x1100,
                  !first.properties.isEmojiPresentation else { return }
            if let last = runs.last, NSMaxRange(last) == place.location {
                runs[runs.count - 1] = NSRange(location: last.location, length: last.length + place.length)
            } else { runs.append(place) }
        }
        return runs.compactMap { run -> (NSRange, NoteFont)? in
            let words = text.substring(with: run) as CFString
            // The system takes this font for them, and it can have an italic.
            let taken = CTFontCreateForString(base, words, CFRange(location: 0, length: CFStringGetLength(words)))
            guard !isItalic(taken) else { return nil }
            var lean = CGAffineTransform(a: 1, b: 0, c: 0.2, d: 1, tx: 0, ty: 0)
            return (run, CTFontCreateCopyWithAttributes(taken, 0, &lean, nil) as NoteFont)
        }
    }
    /// The first sign of a font tells it.
    private static func isItalic(_ font: CTFont) -> Bool { CTFontGetSymbolicTraits(font).rawValue & 1 != 0 }
}
