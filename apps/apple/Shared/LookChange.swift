import Foundation

/// What an edit did to the looks of a note. The page paints only these parts while the typing goes on.
struct LookChange {
    /// Where the text before was replaced, and by how much the text became longer.
    let edit: NSRange
    let delta: Int
    /// What looks different in the text after it, in order and without overlaps.
    let parts: [NSRange]

    static func joined(_ ranges: [NSRange]) -> [NSRange] {
        var result: [NSRange] = []
        for range in ranges.sorted(by: { $0.location < $1.location }) {
            if let last = result.last, range.location <= NSMaxRange(last) {
                result[result.count - 1].length = max(last.length, NSMaxRange(range) - last.location)
            } else { result.append(range) }
        }
        return result
    }
}

extension LookChange {
    /// Nil where so much changed that all of the page is painted again.
    init?(from old: Markdown, _ before: String, to new: Markdown, _ after: String) {
        let a = Array(before.utf16), b = Array(after.utf16), shared = min(a.count, b.count)
        var start = 0, tail = 0
        while start < shared, a[start] == b[start] { start += 1 }
        while tail < shared - start, a[a.count - 1 - tail] == b[b.count - 1 - tail] { tail += 1 }
        let edit = NSRange(location: start, length: a.count - tail - start), delta = b.count - a.count
        let written = NSRange(location: start, length: b.count - tail - start), begin = start, stop = NSMaxRange(edit)
        var parts = [written]
        // Where a place of the text before is now. What was replaced has no place, and stands for all that was written.
        func moved(_ place: Int) -> Int { place <= begin ? place : place >= stop ? place + delta : NSMaxRange(written) }
        func same(_ place: Int, _ next: Int) -> Bool { (place <= begin && next == place) || (place >= stop && next == place + delta) }
        func compare(_ x: [Span], _ y: [Span]) -> Bool {
            func alike(_ one: Span, _ other: Span) -> Bool {
                same(one.start, other.start) && same(one.end, other.end) && one.kind == other.kind
            }
            let most = min(x.count, y.count)
            var head = 0, end = 0
            while head < most, alike(x[head], y[head]) { head += 1 }
            while end < most - head, alike(x[x.count - 1 - end], y[y.count - 1 - end]) { end += 1 }
            let gone = x[head..<(x.count - end)], come = y[head..<(y.count - end)]
            guard gone.count + come.count <= 400 else { return false }
            for span in gone {
                let from = moved(span.start)
                parts.append(NSRange(location: from, length: max(0, moved(span.end) - from)))
            }
            for span in come { parts.append(NSRange(location: span.start, length: span.end - span.start)) }
            return true
        }
        guard compare(old.shapes, new.shapes), compare(old.signs, new.signs), compare(old.letters, new.letters),
              compare(old.drawings, new.drawings),
              compare(old.foldings, new.foldings) else { return nil }
        self.edit = edit
        self.delta = delta
        self.parts = Self.joined(parts)
    }
}

private extension Markdown {
    // The signs that a page leaves out stand behind all the others.
    var firstSign: Int { spans.firstIndex { $0.kind == "hidden" || $0.kind == "unread" } ?? spans.count }
    var shapes: [Span] { Array(spans[..<firstSign]) }
    var signs: [Span] { Array(spans[firstSign...]) }
    var letters: [Span] { entities.map { Span(kind: $0.text, start: $0.start, end: $0.end) } }
    var drawings: [Span] {
        blocks.map { block in
            let kind: String
            switch block.kind {
            case .table: kind = "table"
            case .formula: kind = "formula"
            case .picture: kind = "picture"
            case .note: kind = "note"
            case .name: kind = "name"
            case .properties: kind = "properties"
            }
            return Span(kind: kind, start: block.start, end: block.end)
        }
    }
    var foldings: [Span] {
        callouts.map { Span(kind: $0.closed ? "closed" : "open", start: $0.title, end: NSMaxRange($0.body)) }
    }
}
