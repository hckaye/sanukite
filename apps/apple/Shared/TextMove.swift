import Foundation

/// What another program or device made of a text: the lines that it replaced, and where the others are now.
struct TextMove {
    private struct Piece { let old, new, length: Int }
    let range: NSRange
    let replacement: String
    /// The parts that are the same in both texts, in their order.
    private let pieces: [Piece]
    /// More lines than this are not compared one by one.
    private static let most = 1500

    /// Nil where the two texts are the same.
    init?(from before: String, to after: String) {
        guard !before.utf8.elementsEqual(after.utf8) else { return nil }
        let a = Array(before.utf16), b = Array(after.utf16), shared = min(a.count, b.count)
        var start = 0, tail = 0
        while start < shared, a[start] == b[start] { start += 1 }
        while tail < shared - start, a[a.count - 1 - tail] == b[b.count - 1 - tail] { tail += 1 }
        // Whole lines, so that no letter is cut.
        while start > 0, a[start - 1] != 10 { start -= 1 }
        while tail > 0, a[a.count - tail] != 10 { tail -= 1 }
        let x = Self.lines(a[start..<(a.count - tail)]), y = Self.lines(b[start..<(b.count - tail)])
        var gone = Set(x.indices), come = Set(y.indices)
        if x.count + y.count <= Self.most {
            gone = []
            come = []
            for change in y.difference(from: x) {
                switch change {
                case .remove(let offset, _, _): gone.insert(offset)
                case .insert(let offset, _, _): come.insert(offset)
                }
            }
        }
        var found = start > 0 ? [Piece(old: 0, new: 0, length: start)] : []
        var i = 0, j = 0, p = start, q = start
        while i < x.count || j < y.count {
            let from = p, to = q
            while i < x.count, gone.contains(i) { p += x[i].count; i += 1 }
            while j < y.count, come.contains(j) { q += y[j].count; j += 1 }
            found += Self.ends(a[from..<p], b[to..<q])
            if i < x.count, j < y.count {
                found.append(Piece(old: p, new: q, length: x[i].count))
                p += x[i].count
                q += y[j].count
                i += 1
                j += 1
            }
        }
        if tail > 0 { found.append(Piece(old: a.count - tail, new: b.count - tail, length: tail)) }
        pieces = found
        range = NSRange(location: start, length: a.count - tail - start)
        replacement = String(decoding: b[start..<(b.count - tail)], as: UTF16.self)
    }
    /// The lines with their breaks.
    private static func lines(_ text: ArraySlice<UInt16>) -> [ArraySlice<UInt16>] {
        var result: [ArraySlice<UInt16>] = [], begin = text.startIndex
        for place in text.indices where text[place] == 10 {
            result.append(text[begin...place])
            begin = place + 1
        }
        if begin < text.endIndex { result.append(text[begin...]) }
        return result
    }
    /// What a changed part still has at its beginning and at its end.
    private static func ends(_ old: ArraySlice<UInt16>, _ new: ArraySlice<UInt16>) -> [Piece] {
        let most = min(old.count, new.count)
        var head = 0, tail = 0
        while head < most, old[old.startIndex + head] == new[new.startIndex + head] { head += 1 }
        while tail < most - head, old[old.endIndex - 1 - tail] == new[new.endIndex - 1 - tail] { tail += 1 }
        if head > 0, UTF16.isLeadSurrogate(old[old.startIndex + head - 1]) { head -= 1 }
        var result: [Piece] = []
        if head > 0 { result.append(Piece(old: old.startIndex, new: new.startIndex, length: head)) }
        if tail > 0 { result.append(Piece(old: old.endIndex - tail, new: new.endIndex - tail, length: tail)) }
        return result
    }

    /// Where a place of the text before is now. Between two parts it goes with the one behind it, or with `closing`,
    /// as the end of a selection, with the one before it.
    func place(_ old: Int, closing: Bool = false) -> Int {
        let fitting = pieces.filter { $0.old <= old && old <= $0.old + $0.length }
        if let piece = closing ? fitting.first : fitting.last { return piece.new + old - piece.old }
        return pieces.last { $0.old <= old }.map { $0.new + $0.length } ?? 0
    }
    func place(_ old: NSRange) -> NSRange {
        let from = place(old.location)
        guard old.length > 0 else { return NSRange(location: from, length: 0) }
        return NSRange(location: from, length: max(0, place(NSMaxRange(old), closing: true) - from))
    }
    func place(_ old: PageSpot) -> PageSpot { PageSpot(line: place(old.line), below: old.below) }
    func place(_ old: Position) -> Position {
        let selected = place(NSRange(location: old.index, length: old.length ?? 0))
        var result = old
        result.index = selected.location
        result.length = selected.length
        result.spot = old.spot.map { place($0) }
        return result
    }
}
