import Foundation

/// The name of a character in the source, like `&amp;`, and what stands there for a reader.
struct CharacterName: Decodable, Equatable {
    var start, end: Int
    let text: String
    var range: NSRange { NSRange(location: start, length: end - start) }
    /// A character that would break the line, or that nobody sees, leaves the source as it is.
    var isShown: Bool {
        !text.isEmpty && text.utf16.count <= end - start && text.unicodeScalars.allSatisfy { sign in
            ![.control, .lineSeparator, .paragraphSeparator].contains(sign.properties.generalCategory)
        }
    }
    func moved(_ place: (Int) -> Int) -> CharacterName { CharacterName(start: place(start), end: place(end), text: text) }
}

extension Markdown {
    private static let pattern = try? NSRegularExpression(pattern: "&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});")

    /// The names in a part of the text that are in it as a whole.
    func entities(in window: NSRange) -> [CharacterName] {
        let first = entities.firstPlace { $0.start >= window.location }
        return entities[first...].prefix { $0.start < NSMaxRange(window) }.filter { $0.end <= NSMaxRange(window) }
    }
    /// The places that may be names of characters in the cells of tables. The core lists only the others, and gives
    /// each cell as it is read. Where a cell still has the name then, it stands in code or behind a backslash.
    func namesInTables(of text: NSString) -> [NSRange] {
        guard let pattern = Self.pattern else { return [] }
        var found: [NSRange] = []
        for table in tables where table.end <= text.length {
            let places = pattern.matches(in: text as String, range: NSRange(location: table.start, length: table.end - table.start)).map(\.range)
            guard !places.isEmpty else { continue }
            let cells = table.rows.flatMap { $0 }
            var next = 0
            for place in places {
                while next < cells.count, cells[next].end <= place.location { next += 1 }
                guard next < cells.count else { break }
                let cell = cells[next]
                if cell.start <= place.location, NSMaxRange(place) <= cell.end,
                   !cell.text.contains(text.substring(with: place)) { found.append(place) }
            }
        }
        return found
    }
    /// Adds the names in tables, by what the core makes of the same names outside of one.
    mutating func addEntities(at places: [NSRange], of text: NSString, like known: Markdown, in list: NSString) {
        var texts: [String: String] = [:]
        for item in known.entities { texts[list.substring(with: item.range)] = item.text }
        entities += places.compactMap { place in
            texts[text.substring(with: place)].map { CharacterName(start: place.location, end: NSMaxRange(place), text: $0) }
        }
        entities.sort { $0.start < $1.start }
    }
}
