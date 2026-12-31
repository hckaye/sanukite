import Foundation
import Security

struct Note: Decodable {
    let path: String
    var text: String
    let version: String
}
struct Hit: Decodable, Identifiable {
    let path: String
    let snippet: String
    /// The snippet around the words that were found.
    let lead, name, tail: String
    let matchStart, matchEnd: Int?
    let matchText: String?
    var id: String { path }

    func selection(in text: String) -> NSRange? {
        // The index can predate an edit or a sync. Never select unrelated text.
        let bytes = text.utf8
        guard let start = matchStart, let end = matchEnd, let matchText,
              start >= 0, end > start, matchText.utf8.count == end - start,
              let a = bytes.index(bytes.startIndex, offsetBy: start, limitedBy: bytes.endIndex),
              let b = bytes.index(a, offsetBy: end - start, limitedBy: bytes.endIndex),
              bytes[a..<b].elementsEqual(matchText.utf8),
              let lower = String.Index(a, within: text), let upper = String.Index(b, within: text) else { return nil }
        return NSRange(lower..<upper, in: text)
    }
}
extension Hit {
    /// Notes that were found by the words of their names stand before the others, and only once.
    static func joined(named: [String], page: [Hit], first: Bool) -> [Hit] {
        guard !named.isEmpty else { return page }
        let known = Set(named), rest = page.filter { !known.contains($0.path) }
        guard first else { return rest }
        let found = Dictionary(page.map { ($0.path, $0) }, uniquingKeysWith: { one, _ in one })
        return named.map { path in
            found[path] ?? Hit(path: path, snippet: "", lead: "", name: "", tail: "", matchStart: nil, matchEnd: nil, matchText: nil)
        } + rest
    }
}
/// Another name of a note, from its properties.
struct NoteAlias: Decodable { let path, title: String }
struct SearchPage: Decodable {
    let items: [Hit]
    let next: String?
}
// A sentence of another note, split around the words of its link to the open note.
struct LinkingSentence: Decodable, Equatable {
    let path, snippet, lead, name, tail, matchText: String
    let matchStart, matchEnd: Int
    var hit: Hit {
        Hit(path: path, snippet: snippet, lead: lead, name: name, tail: tail, matchStart: matchStart, matchEnd: matchEnd, matchText: matchText)
    }
}
struct LinkedMentions: Decodable, Equatable {
    var items: [LinkingSentence] = []
    var next: String?
    var notes = 0

    // The sentences by note, in the order of the pages.
    var byNote: [Source] {
        var groups: [Source] = []
        for item in items {
            if groups.last?.path == item.path { groups[groups.count - 1].sentences.append(item) }
            else { groups.append(Source(path: item.path, sentences: [item])) }
        }
        return groups
    }
    struct Source: Identifiable {
        let path: String
        var sentences: [LinkingSentence]
        var id: String { path }
    }
}
// A completion for the text typed after "[[" or "#". Kind is "note", "alias", "heading", "new" or "tag".
struct LinkCandidate: Decodable, Hashable { let insert, label, detail, kind: String }
struct Version: Decodable, Identifiable {
    let id: String
    let path, version: String?
    let text, local, remote: String?
    let choices: [String]?
    /// When a version of the history was replaced. Versions of earlier releases have no time.
    let until: Double?
    let compare: ConflictComparison?
}
/// What differs between two versions. The core words all of it.
struct ConflictComparison: Decodable {
    struct Row: Decodable { let kind, text: String }
    let summary: String
    /// Which side has which mark. Only a conflict has one.
    let legend: String?
    let rows: [Row]
}
struct KeptAll: Decodable {
    let kept, left: Int
    let note: String?
}
struct EraseNotice: Decodable { let warning: String }
struct Erased: Decodable {
    let complete: Bool
    let note: String?
}
struct Proposal: Decodable, Identifiable {
    let id: String
    let before, after, path, source, version: String
}
/// A note under its new name, with the changes to links in other notes that wait for approval.
struct Renamed: Decodable {
    let path, version: String
    let proposals: [Proposal]
    let skipped: [String]
}
struct CommandList: Decodable {
    struct Item: Decodable {
        let title: String
        let description: String?
    }
    let source: String
    let items: [Item]
}
enum CommandResult: Decodable {
    case proposal(Proposal)
    case list(CommandList)

    private enum Keys: String, CodingKey { case id, items }
    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: Keys.self)
        if fields.contains(.items) {
            let list = try CommandList(from: decoder)
            guard !fields.contains(.id), list.items.count <= 100 else {
                throw Failure(tr("The command returned more than 100 items."))
            }
            self = .list(list)
        } else {
            self = .proposal(try Proposal(from: decoder))
        }
    }
}
struct Connected: Decodable {
    let credentials: String
    let origin, vault: String?
    var serverDestination: String {
        [origin, vault].compactMap { $0 }.joined(separator: " · ")
    }
}
struct SyncResult: Decodable {
    let pending, conflicts, drafts, received: Int
    let held: Int?
    let review: Bool
}
struct HistoryCleanup: Decodable {
    let count: Int
    let bytes, through: Int64
    var fields: [String: Any] { ["count": count, "bytes": bytes, "through": through] }
}
struct SyncStatus: Decodable {
    struct Item: Decodable {
        let path, operation, reason: String
        let note: String?
        let bytes: Int64
    }
    let linked, review: Bool
    let pending, conflicts: Int
    let pendingDeletes, drafts, missing: Int?
    // Only syncDetails includes the file list. Startup uses the small status response.
    let items: [Item]?
    let total: Int?
    let outside: Outside?
    /// Files that never sync. The core words all of it.
    struct Outside: Decodable {
        struct Item: Decodable { let path, note: String }
        let total: Int
        let title, summary, about: String
        let items: [Item]
    }
}
struct SyncPreview: Decodable {
    enum Action: String, Decodable { case create, open, merge }
    let token: String
    let localCount, remoteCount, overlap: Int
    let localBytes, remoteBytes: Int64
    let samples: [String]
    let action: Action
}
struct Attachment: Decodable { let path: String }
// `file` is the only local path the client may hand to a viewer.
struct AttachmentFile: Decodable {
    let path, type, file: String
    let size: Int64
    /// Nil where nobody asked for it, and for a file that is too large to keep a copy of.
    let version: String?
}
/// A note or an attachment that was deleted, as it was last.
struct MissingFile: Decodable {
    let path, version: String
    /// Nil for an attachment, which has a size instead.
    let text: String?
    let size: Int64?
}
struct Span: Decodable {
    let kind: String
    let start, end: Int
}
struct Heading: Decodable {
    /// As it is written, for a link to it.
    let title: String
    /// Without Markdown.
    var plain = ""
    var level = 1
    let start: Int
    var shown: String { plain.isEmpty ? title : plain }
    /// How far it stands to the right in a list.
    var indent: CGFloat { CGFloat(min(max(level, 1), 6) - 1) * 12 }
    /// The same for a list. A line without an end, or a picture that is written into it, would take long to measure.
    static func label(_ words: String) -> String {
        let start = words.prefix(200)
        if let data = start.range(of: "](data:", options: .caseInsensitive),
           let end = start[data.upperBound...].firstIndex(where: { $0 == ";" || $0 == "," }) { return String(start[..<end]) + "…" }
        return start.endIndex == words.endIndex ? words : String(start) + "…"
    }
}
struct NoteLink: Decodable {
    let target: String
    let start, end: Int
}
/// A table of the note. A cell keeps the place of its content between the bars.
struct NoteTable: Decodable {
    struct Piece: Decodable {
        let text: String
        let look: [String]
    }
    struct Cell: Decodable {
        let text: String
        var start, end: Int
        /// Only where a part of the text has a look of its own.
        var pieces: [Piece]?
    }
    var start, end: Int
    let align: [String]
    var rows: [[Cell]]
    func moved(_ place: (Int) -> Int?) -> NoteTable? {
        guard let first = place(start), let last = place(end), first < last else { return nil }
        var result = self
        result.start = first
        result.end = last
        for row in rows.indices {
            for column in rows[row].indices {
                guard let a = place(rows[row][column].start), let b = place(rows[row][column].end), a <= b else { return nil }
                result.rows[row][column].start = a
                result.rows[row][column].end = b
            }
        }
        return result
    }
}
struct NewLinkPath: Decodable {
    let path: String?
}
struct TextResult: Decodable {
    let text: String
}
struct Markdown: Decodable {
    var spans: [Span] = []
    var headings: [Heading] = []
    var links: [NoteLink] = []
    var web: [WebLink] = []
    var tables: [NoteTable] = []
    var math: [NoteFormula] = []
    /// What live preview draws, in the order of the note.
    var blocks: [LiveBlock] = []
    /// The targets of links that lead nowhere yet. The index of the vault knows them, not the parser.
    var missing: Set<String> = []
    /// The lines at the top with the properties of the note.
    private(set) var properties: NSRange?
    /// The callouts that fold, in the order of the note.
    var callouts: [FoldingCallout] = []
    /// What stands for each picture, file and note that cannot be shown, in the order of the note.
    var names: [EmbedName] = []
    /// The names of characters, like `&amp;`, in the order of the note.
    var entities: [CharacterName] = []
    /// Lines that are too long for looks, like a picture that is written into the note. They would hold up the page.
    var long: [NSRange] = []
    private static let longest = 20_000
    /// What hides so much is for the good of a long line.
    static let shortens = 1000
    func isLong(_ range: NSRange) -> Bool {
        long.contains { $0.location <= range.location && NSMaxRange(range) <= NSMaxRange($0) }
    }
    // Delimiters and comments that the reading view leaves out. They join the spans when offsets are converted.
    private var hidden: [Piece] = []
    private var comments: [Piece] = []
    private var folds: [Fold] = []
    private var embeds: [Embed] = []
    private struct Piece: Decodable { let start, end: Int }
    private struct Fold: Decodable {
        let start, end: Int
        let closed: Bool
    }
    private struct Embed: Decodable {
        let start, end: Int
        let name: Piece
    }
    private enum CodingKeys: String, CodingKey {
        case spans, headings, links, web, tables, math, hidden, comments, folds, embeds, entities
    }
    private var paintIndex: [Int: [Span]] = [:]
    private static let block = 2048
    // Keep TextKit edits close to the viewport on long notes, with a buffer
    // for scrolling. The parser still retains the complete outline and links.
    static let windowThreshold = 24_576
    struct PaintWindow {
        private var previous: NSRange?
        /// The part of a range that has its look. Only a long note has other parts.
        func clip(_ range: NSRange) -> NSRange { previous.map { NSIntersectionRange($0, range) } ?? range }
        mutating func update(text: NSString, force: Bool, visible: () -> (Int, Int)) -> NSRange? {
            let length = text.length
            guard length > Markdown.windowThreshold else {
                previous = nil
                return force ? NSRange(location: 0, length: length) : nil
            }
            let (first, last) = visible()
            if !force, let previous, first >= previous.location,
               last <= NSMaxRange(previous), NSMaxRange(previous) <= length { return nil }
            let start = max(0, min(length, first) - Markdown.block)
            let end = min(length, max(start, min(last, length)) + Markdown.block, start + Markdown.windowThreshold)
            previous = text.rangeOfComposedCharacterSequences(for: NSRange(location: start, length: end - start))
            return previous
        }
        /// The lines that an edit gave another look, together with some others, or nil where all of the part needs it.
        mutating func parts(of change: LookChange, besides lines: [NSRange], in text: NSString) -> [NSRange]? {
            if text.length > Markdown.windowThreshold {
                guard let old = previous, old.location <= change.edit.location, NSMaxRange(change.edit) <= NSMaxRange(old) else { return nil }
                previous = NSRange(location: old.location, length: old.length + change.delta)
            } else if previous != nil { return nil }
            let all = NSRange(location: 0, length: text.length), shown = NSIntersectionRange(previous ?? all, all)
            let wanted = (change.parts + lines).compactMap { part -> NSRange? in
                guard part.location <= text.length else { return nil }
                let inside = NSRange(location: part.location, length: min(part.length, text.length - part.location))
                let seen = NSIntersectionRange(text.lineRange(for: inside), shown)
                return seen.length > 0 ? seen : nil
            }
            return LookChange.joined(wanted)
        }
    }
    // Decode byte offsets in one pass, even with nested spans and decomposed text.
    mutating func toUTF16(in source: String) {
        guard !spans.isEmpty || !headings.isEmpty || !links.isEmpty || !web.isEmpty || !hidden.isEmpty || !tables.isEmpty || !math.isEmpty
                || !entities.isEmpty else { return }
        spans += hidden.map { Span(kind: "hidden", start: $0.start, end: $0.end) }
        spans += comments.map { Span(kind: "unread", start: $0.start, end: $0.end) }
        hidden = []
        comments = []
        var mapping = [Int: Int]()
        for table in tables {
            mapping[table.start] = -1
            mapping[table.end] = -1
            for cell in table.rows.joined() { mapping[cell.start] = -1; mapping[cell.end] = -1 }
        }
        for formula in math { mapping[formula.start] = -1; mapping[formula.end] = -1 }
        for name in entities { mapping[name.start] = -1; mapping[name.end] = -1 }
        for span in spans { mapping[span.start] = -1; mapping[span.end] = -1 }
        for heading in headings { mapping[heading.start] = -1 }
        for link in links { mapping[link.start] = -1; mapping[link.end] = -1 }
        for link in web { mapping[link.start] = -1; mapping[link.end] = -1 }
        for fold in folds { mapping[fold.start] = -1; mapping[fold.end] = -1 }
        for embed in embeds {
            for place in [embed.start, embed.end, embed.name.start, embed.name.end] { mapping[place] = -1 }
        }
        let places = mapping.keys.sorted()
        var bytes = 0, units = 0, next = 0, line = 0
        func endLine() {
            if units - line > Self.longest { long.append(NSRange(location: line, length: units - line)) }
            line = units + 1
        }
        for scalar in source.unicodeScalars {
            if units & 4095 == 0 && Task.isCancelled { return }
            while next < places.count, places[next] <= bytes {
                if places[next] == bytes { mapping[bytes] = units }
                next += 1
            }
            if scalar == "\n" || scalar == "\r" { endLine() }
            bytes += scalar.utf8.count
            units += scalar.utf16.count
        }
        mapping[bytes] = units
        endLine()
        spans = spans.compactMap {
            guard let a = mapping[$0.start], let b = mapping[$0.end], a >= 0, a < b else { return nil }
            return Span(kind: $0.kind, start: a, end: b)
        }
        headings = headings.compactMap {
            guard let a = mapping[$0.start], a >= 0 else { return nil }
            return Heading(title: $0.title, plain: Heading.label($0.shown), level: $0.level, start: a)
        }
        links = links.compactMap {
            guard let a = mapping[$0.start], let b = mapping[$0.end], a >= 0, a < b else { return nil }
            return NoteLink(target: $0.target, start: a, end: b)
        }
        web = web.compactMap {
            guard let a = mapping[$0.start], let b = mapping[$0.end], a >= 0, a < b else { return nil }
            return WebLink(address: $0.address, start: a, end: b)
        }
        tables = tables.compactMap { table in table.moved { byte in mapping[byte].flatMap { $0 >= 0 ? $0 : nil } } }
        math = math.compactMap { formula in formula.moved { byte in mapping[byte].flatMap { $0 >= 0 ? $0 : nil } } }
        entities = entities.compactMap {
            guard let a = mapping[$0.start], let b = mapping[$0.end], a >= 0, a < b else { return nil }
            let name = CharacterName(start: a, end: b, text: $0.text)
            return name.isShown ? name : nil
        }
        let lines = long, text = source as NSString
        if !lines.isEmpty {
            // A table with such a line, and a formula in one, stay as they are written.
            tables.removeAll { table in lines.contains { $0.location < table.end && table.start < NSMaxRange($0) } }
            math.removeAll { item in lines.contains { $0.location <= item.start && item.start < NSMaxRange($0) } }
            entities.removeAll { name in lines.contains { $0.location <= name.start && name.start < NSMaxRange($0) } }
        }
        findCellFormulas(in: text)
        let targets = Dictionary(links.map { ($0.start, $0.target) }, uniquingKeysWith: { first, _ in first })
        names = embeds.compactMap { embed in
            guard let start = mapping[embed.start], let end = mapping[embed.end], let a = mapping[embed.name.start],
                  let b = mapping[embed.name.end], start >= 0, start <= a, a < b, b <= end else { return nil }
            let found = NSRange(location: a, length: b - a), name = Self.kind(of: found, from: start, in: text) ?? found
            // In a long line only an address gives way to its name, which makes the line short.
            guard end - start > Self.shortens || !lines.contains(where: { NSLocationInRange(start, $0) }) else { return nil }
            return EmbedName(start: start, end: end, name: name, target: targets[start])
        }
        embeds = []
        let bodies = folds.compactMap { fold -> (body: NSRange, closed: Bool)? in
            guard let a = mapping[fold.start], let b = mapping[fold.end], a >= 0, a < b else { return nil }
            return (NSRange(location: a, length: b - a), fold.closed)
        }
        folds = []
        buildPaintIndex(length: units)
        findCallouts(bodies, in: source as NSString)
        findBlocks(in: source as NSString)
    }
    /// The formulas in tables join the others. The core tells them in the cells alone.
    private mutating func findCellFormulas(in text: NSString) {
        let cells = tables.flatMap { $0.rows.joined() }.filter(\.hasFormula)
        guard !cells.isEmpty else { return }
        let codes = spans.filter { $0.kind == "code" }.map { NSRange(location: $0.start, length: $0.end - $0.start) }
        for cell in cells { math += cell.formulas(in: text, codes: codes) }
    }
    /// The kind of a picture that is written into the note and has no other name, like `image/png`.
    private static func kind(of name: NSRange, from start: Int, in text: NSString) -> NSRange? {
        let sign = text.range(of: "](data:", options: .caseInsensitive, range: NSRange(location: start, length: name.location - start))
        guard sign.location != NSNotFound else { return nil }
        let rest = NSRange(location: NSMaxRange(sign), length: NSMaxRange(name) - NSMaxRange(sign))
        let end = text.rangeOfCharacter(from: CharacterSet(charactersIn: ";,"), options: [], range: rest).location
        return end == NSNotFound || end == rest.location ? nil : NSRange(location: rest.location, length: end - rest.location)
    }
    mutating func buildPaintIndex(length: Int) {
        paintIndex.removeAll()
        properties = spans.first { $0.kind == "properties" }.map { NSRange(location: $0.start, length: $0.end - $0.start) }
        guard length > Self.windowThreshold else { return }
        func index(_ span: Span, into blocks: inout [Int: [Span]]) {
            for n in (span.start / Self.block)...((span.end - 1) / Self.block) {
                blocks[n, default: []].append(span)
            }
        }
        for span in spans { index(span, into: &paintIndex) }
        for link in links {
            index(Span(kind: "linked", start: link.start, end: link.end), into: &paintIndex)
        }
        for link in web {
            index(Span(kind: "linked", start: link.start, end: link.end), into: &paintIndex)
        }
    }
    /// The spans that a place can touch, without those of the rest of a long note.
    func spans(around place: Int) -> [Span] {
        guard !paintIndex.isEmpty else { return spans }
        return (max(0, place - 3) / Self.block...max(0, place) / Self.block).flatMap { paintIndex[$0] ?? [] }
    }
    /// Whether brackets at a place are code and begin no link. The properties look like code, and have links.
    func isCode(_ place: Int) -> Bool {
        spans(around: place).contains { span in
            span.kind == "code" && span.start <= place && place < span.end && span.start != properties?.location
        }
    }
    /// `linked`: links have a line below them, as on every page that hides their signs.
    func styles(in window: NSRange, linked underlines: Bool, apply: (String, NSRange) -> Void) {
        guard window.length > 0 else { return }
        func draw(_ span: Span) {
            guard span.end > window.location, span.start < NSMaxRange(window) else { return }
            let start = max(span.start, window.location)
            apply(span.kind, NSRange(location: start, length: min(span.end, NSMaxRange(window)) - start))
        }
        if paintIndex.isEmpty {
            for span in spans { draw(span) }
            if underlines {
                for link in links { draw(Span(kind: "underline", start: link.start, end: link.end)) }
                for link in web { draw(Span(kind: "underline", start: link.start, end: link.end)) }
            }
            return
        }
        // A long, nested block must be found even if its opening marker is
        // offscreen. Emit it once, in the first bucket that this window visits.
        let first = window.location / Self.block
        // Keep link decoration above syntax styles even when a link starts
        // in an earlier bucket, just as in the short-note path.
        var linked: [Span] = []
        for n in first...((NSMaxRange(window) - 1) / Self.block) {
            guard let entries = paintIndex[n] else { continue }
            for span in entries where n == first || span.start >= n * Self.block {
                if span.kind == "linked" {
                    if underlines { linked.append(Span(kind: "underline", start: span.start, end: span.end)) }
                } else { draw(span) }
            }
        }
        for span in linked { draw(span) }
    }
    /// Where the first line after the properties at the top begins. There the caret does not open them.
    static func afterProperties(in text: String) -> Int {
        let whole = text as NSString
        func line(from place: Int) -> (range: NSRange, words: String) {
            let range = whole.lineRange(for: NSRange(location: place, length: 0)), words = whole.substring(with: range)
            // A line that begins with a space is none of the two that enclose them.
            return (range, words.first?.isWhitespace == true ? "" : words.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        guard text.hasPrefix("---"), line(from: 0).words == "---" else { return 0 }
        var at = NSMaxRange(line(from: 0).range)
        while at < whole.length {
            let next = line(from: at)
            at = NSMaxRange(next.range)
            if next.words == "---" || next.words == "..." { return at }
        }
        return 0
    }
    static func completionRange(in text: NSString, caret: Int) -> NSRange? {
        guard caret >= 2, caret <= text.length else { return nil }
        let preceding = NSRange(location: max(0, caret - 96), length: min(caret, 96))
        let marker = text.range(of: "[[", options: .backwards, range: preceding)
        guard marker.location != NSNotFound else { return nil }
        return NSRange(location: marker.location, length: caret - marker.location)
    }
    /// What a chosen link takes the place of, and the link itself. Where the caret is in a link that was there before,
    /// that goes up to its end, and the words that stand for it stay.
    static func completion(_ link: String, in text: NSString, caret: Int, tables: [NoteTable] = []) -> (range: NSRange, link: String)? {
        guard let typed = completionRange(in: text, caret: caret) else { return nil }
        var end = caret
        while end < text.length, end - caret < 1000, ![10, 13, 91, 93].contains(text.character(at: end)) { end += 1 }
        guard end + 1 < text.length, text.character(at: end) == 93, text.character(at: end + 1) == 93 else { return (typed, link) }
        let rest = text.substring(with: NSRange(location: caret, length: end - caret))
        var target = String(link.dropFirst(2).dropLast(2))
        // The name of a heading stays only where nothing of the link before it is left.
        if let from = rest.hasPrefix("#") && !target.contains("#") ? rest.startIndex : rest.firstIndex(of: "|") {
            target = String(target.prefix { $0 != "|" })
            if target.hasSuffix("\\") { target.removeLast() }
            let words = String(rest[from...])
            target += isRow(caret, in: text, of: tables) ? rowSafe(words) : words
        }
        return (NSRange(location: typed.location, length: end + 2 - typed.location), "[[" + target + "]]")
    }
    /// Whether the line of a place is a row of a table: it begins with a bar, perhaps behind the marks of a quote, or
    /// the core found a table there.
    static func isRow(_ place: Int, in text: NSString, of tables: [NoteTable] = []) -> Bool {
        guard place <= text.length else { return false }
        var start = 0, end = 0
        text.getLineStart(&start, end: nil, contentsEnd: &end, for: NSRange(location: place, length: 0))
        var at = start
        while at < end, [9, 32, 62].contains(text.character(at: at)) { at += 1 }
        return at < end && (text.character(at: at) == 124 || tables.contains { $0.start < end && $0.end > start })
    }
    /// In a row, a bar without a backslash is the edge of a cell.
    static func rowSafe(_ words: String) -> String {
        words.replacingOccurrences(of: "(?<!\\\\)\\|", with: "\\\\|", options: .regularExpression)
    }
    // The text typed after "[[", or nil when the core would refuse it as a query.
    static func completionQuery(in text: NSString, caret: Int) -> String? {
        guard let marker = completionRange(in: text, caret: caret) else { return nil }
        let typed = text.substring(with: NSRange(location: marker.location + 2, length: marker.length - 2))
        guard typed.utf8.count <= 1024,
              typed.rangeOfCharacter(from: CharacterSet(charactersIn: "[]|\n\r\0")) == nil else { return nil }
        return typed
    }
    /// What stands before the caret in its line, where a tag may be typed there, and the place of its "#". Most
    /// lines have none near the caret, and the core is not asked about them.
    static func tagLine(in text: NSString, caret: Int) -> (line: String, mark: Int)? {
        guard caret >= 2, caret <= text.length else { return nil }
        let near = NSRange(location: max(0, caret - 96), length: min(caret, 96))
        let mark = text.range(of: "#", options: [.backwards, .literal], range: near).location
        guard mark != NSNotFound, mark + 1 < caret,
              text.rangeOfCharacter(from: .whitespacesAndNewlines, options: [],
                                    range: NSRange(location: mark, length: caret - mark)).location == NSNotFound else { return nil }
        let start = text.lineRange(for: NSRange(location: mark, length: 0)).location
        return (text.substring(with: NSRange(location: start, length: caret - start)), mark)
    }
    // Lowercase extension of a link target that names a file other than a note.
    static func attachmentType(_ target: String) -> String? {
        let file = target.prefix(while: { $0 != "#" && $0 != "|" })
        guard let name = file.split(separator: "/").last, let dot = name.lastIndex(of: ".") else { return nil }
        let kind = name[name.index(after: dot)...].trimmingCharacters(in: .whitespaces).lowercased()
        return kind.isEmpty || kind == "md" ? nil : kind
    }
    func taskAt(_ offset: Int, in text: NSString) -> (NSRange, String)? {
        guard let span = spans.first(where: { $0.kind == "task" && ($0.start..<$0.end).contains(offset) }),
              span.end >= span.start + 3, offset >= span.end - 3, span.end <= text.length else { return nil }
        let range = NSRange(location: span.end - 2, length: 1)
        switch text.substring(with: NSRange(location: span.end - 3, length: 3)) {
        case "[ ]": return (range, "x")
        case "[x]", "[X]": return (range, " ")
        default: return nil
        }
    }
    func tag(at offset: Int, in text: NSString) -> String? {
        guard let span = spans.first(where: { $0.kind == "tag" && ($0.start..<$0.end).contains(offset) }),
              span.start >= 0, span.end <= text.length, span.end > span.start + 1,
              text.character(at: span.start) == 35 else { return nil }
        return text.substring(with: NSRange(location: span.start + 1, length: span.end - span.start - 1))
    }
}

struct Failure: LocalizedError {
    let reason: String
    init(_ text: String) { reason = text }
    var errorDescription: String? { reason }
}
struct Unauthorized: LocalizedError {
    var errorDescription: String? { tr("Check your credentials.") }
}

/// A lost connection or a busy server. The next attempt can succeed without the user.
struct TemporaryFailure: LocalizedError {
    let reason: String?
    init(_ text: String?) { reason = text }
    var errorDescription: String? { reason ?? tr("Operation failed.") }
}

struct Core {
    let root: URL
    let state: URL
    let external: Bool
    let selectedFolder: Bool
    /// The window that this works for. The others with the same vault hear what it changes.
    var owner: ObjectIdentifier?
    static var scratch: Core { Core(root: local.appendingPathComponent(".一時メモ"), external: false) }
    var isScratch: Bool { !selectedFolder && root.lastPathComponent == ".一時メモ" }
    var name: String { isScratch ? tr("Scratchpad") : root.lastPathComponent }
    static var base: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Sanukite", isDirectory: true)
    }
    static var local: URL { base.appendingPathComponent("Vaults", isDirectory: true) }
    init(root: URL, external: Bool, selected: Bool = false) {
        self.root = root
        self.external = external
        selectedFolder = selected || external
        state = Core.base.appendingPathComponent("State", isDirectory: true)
    }
    private func prepare() throws {
        let fs = FileManager.default
        #if os(iOS)
        try fs.createDirectory(at: state, withIntermediateDirectories: true)
        #endif
        if !selectedFolder { try fs.createDirectory(at: root, withIntermediateDirectories: true) }
    }
    /// Settings and credentials are stored under the path of the vault. Bring them along when
    /// the folder was renamed or moved, or when iOS gave the app another container.
    func followMove(_ defaults: UserDefaults) {
        guard !external, !isScratch, let earlier = try? decoded([String].self, "movedFrom", [:]) else { return }
        for old in earlier where old != root.path {
            // The list of plugins only shows them. What is allowed is in the state that the core keeps for the vault,
            // and there it holds for the exact content of a plugin.
            for key in ["provider.", "destination.", "position.", "sort.", "tabs.", "pinned.", "newNotes.", "attachments.", "showAttachments.",
                        "permissions."]
            where defaults.object(forKey: key + root.path) == nil {
                guard let value = defaults.object(forKey: key + old) else { continue }
                defaults.set(value, forKey: key + root.path)
                defaults.removeObject(forKey: key + old)
            }
            for prefix in ["", "official-vault-"] {
                do {
                    guard try Secret.get(prefix + root.path) == nil,
                          let secret = try Secret.get(prefix + old) else { continue }
                    try Secret.put(prefix + root.path, secret)
                    try Secret.put(prefix + old, nil)
                } catch { continue }
            }
        }
    }
    func checkFolderSync() throws {
        if try decoded(SyncStatus.self, "status", [:]).linked {
            throw Failure(tr("Open this folder as a local folder and disconnect sync first."))
        }
    }
    func process(_ operation: String, _ fields: [String: Any] = [:]) throws -> Any {
        let result = try perform(operation, fields)
        if let news = VaultNews(operation, fields, result, in: self) { Task { @MainActor in Desk.hear(news) } }
        return result
    }
    private func perform(_ operation: String, _ fields: [String: Any]) throws -> Any {
        let stateless = ["parse", "math", "properties", "setProperty", "cancelSearch", "cancelSync", "inspectInvite", "edit", "compare",
                         "attachmentTypes", "agentOptions"].contains(operation)
        if !stateless { try prepare() }
        var request = fields
        request["op"] = operation
        request["language"] = AppLanguage.current.rawValue
        // The desktop client shares the Rust default with the local MCP process.
        #if os(iOS)
        request["stateDir"] = state.path
        #endif
        func invoke(_ folder: URL) throws -> Any {
            request["root"] = folder.path
            let input = try JSONSerialization.data(withJSONObject: request)
            let output = call(request: String(decoding: input, as: UTF8.self))
            guard let response = try JSONSerialization.jsonObject(with: Data(output.utf8)) as? [String: Any]
            else { throw Failure(tr("Invalid response.")) }
            if response["code"] as? String == "unauthorized" { throw Unauthorized() }
            if response["code"] as? String == "temporary" { throw TemporaryFailure(response["error"] as? String) }
            guard response["ok"] as? Bool == true, let data = response["data"]
            else { throw Failure(response["error"] as? String ?? tr("Operation failed.")) }
            return data
        }
        guard selectedFolder, !stateless, !operation.hasPrefix("official"), !operation.hasPrefix("oidc")
        else { return try invoke(root) }
        let access = root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        #if os(iOS)
        guard access else { throw Failure(tr("Choose the folder again.")) }
        #endif
        // A question to an AI takes long and writes no note, so other programs do not wait for it.
        guard external, !operation.hasPrefix("agent") else { return try invoke(root) }
        var error: NSError?
        var result: Result<Any, Error>?
        let coordinator = NSFileCoordinator()
        if ["read", "readCurrent", "moved", "list", "folders", "search", "searchPage", "mentions", "linkedMentions", "noteEmbeds",
            "tags", "graph", "status",
            "index", "history", "backlinks", "aliases", "noteOptions",
            "resolve", "newLinkPath", "missingLinks", "checkName", "linkCandidates", "tagCandidates",
            "bookmarks", "setBookmark", "templateList", "templateText",
            "image", "exportPdf", "attachmentFile", "sourceList", "sourceRead", "proposalTarget", "appOpen", "appStatus", "appAsset",
            "appClose", "appGrant", "appRevoke", "appPick", "appMessage", "missingNotes", "missingNote", "eraseWarning", "proposals", "appliedProposals"]
            .contains(operation) {
            // On iOS the reads do not first ask the presenters of the folder in other processes
            // to save.
            #if os(iOS)
            let options = NSFileCoordinator.ReadingOptions.withoutChanges
            #else
            let options = NSFileCoordinator.ReadingOptions()
            #endif
            coordinator.coordinate(readingItemAt: root, options: options, error: &error) { url in
                result = Result { try invoke(url) }
            }
        } else {
            coordinator.coordinate(writingItemAt: root, options: .forMerging, error: &error) { url in
                result = Result { try invoke(url) }
            }
        }
        if let error { throw error }
        guard let result else { throw Failure(tr("Unable to access this folder.")) }
        return try result.get()
    }

    func decoded<T: Decodable>(_ type: T.Type, _ op: String, _ fields: [String: Any]) throws -> T {
        let result = try process(op, fields)
        let json = try JSONSerialization.data(withJSONObject: result, options: [.fragmentsAllowed])
        return try JSONDecoder().decode(type, from: json)
    }
    /// The looks of a text. The typing waits for them, so the answer is read in one step.
    func parse(_ text: String, path: String) throws -> Markdown {
        struct Answer: Decodable {
            let ok: Bool
            let data: Markdown?
            let error: String?
        }
        let request = ["op": "parse", "language": AppLanguage.current.rawValue, "root": root.path, "text": text, "path": path]
        let output = call(request: String(decoding: try JSONSerialization.data(withJSONObject: request), as: UTF8.self))
        let answer = try JSONDecoder().decode(Answer.self, from: Data(output.utf8))
        guard answer.ok, var parsed = answer.data else { throw Failure(answer.error ?? tr("Operation failed.")) }
        parsed.toUTF16(in: text)
        let source = text as NSString, names = parsed.namesInTables(of: source)
        if !names.isEmpty {
            let list = Set(names.map { source.substring(with: $0) }).sorted().joined(separator: "\n")
            if let known = try? parse(list, path: path) { parsed.addEntities(at: names, of: source, like: known, in: list as NSString) }
        }
        return parsed
    }
    func get<T: Decodable>(_ type: T.Type, _ op: String, _ fields: [String: Any] = [:]) async throws -> T {
        try await Task.detached(priority: .userInitiated) { try decoded(type, op, fields) }.value
    }
    func searchPage(_ op: String, _ fields: [String: Any]) async throws -> SearchPage {
        let id = UUID().uuidString
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            var request = fields
            request["searchId"] = id
            return try await get(SearchPage.self, op, request)
        } onCancel: {
            Task.detached { _ = try? self.process("cancelSearch", ["searchId": id]) }
        }
    }
    func run(_ op: String, _ fields: [String: Any] = [:]) async throws {
        try await Task.detached(priority: .utility) { _ = try process(op, fields) }.value
    }
    func invitationOrigin(_ value: String) async -> String? {
        let result = try? await get([String: String].self, "inspectInvite", ["invite": value])
        return result?["origin"]
    }
    /// Whether the folder shows its files and this one is not among them.
    func lacks(_ path: String) -> Bool {
        let access = root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        let files = FileManager.default
        guard let names = try? files.contentsOfDirectory(atPath: root.path), !names.isEmpty else { return false }
        return !files.fileExists(atPath: root.appendingPathComponent(path).path)
    }
    func bookmark() throws -> Data {
        let access = root.startAccessingSecurityScopedResource()
        defer { if access { root.stopAccessingSecurityScopedResource() } }
        #if os(iOS)
        guard access else { throw Failure(tr("Choose the folder again.")) }
        #endif
        guard FileManager.default.isReadableFile(atPath: root.path) else {
            throw Failure(tr("Cannot open this location. Check your connection and permissions."))
        }
        return try root.bookmarkData(options: .minimalBookmark, includingResourceValuesForKeys: nil, relativeTo: nil)
    }
    static func restore(_ data: Data, osSync: Bool) throws -> Core {
        var stale = false
        let options: URL.BookmarkResolutionOptions = [.withoutUI]
        let url = try URL(resolvingBookmarkData: data, options: options, relativeTo: nil, bookmarkDataIsStale: &stale)
        // A stale bookmark may still resolve to a moved directory. open() verifies
        // access and replaces the bookmark before using the selected folder again.
        return Core(root: url, external: osSync, selected: true)
    }
    func export(to directory: URL) async throws {
        try await Task.detached(priority: .utility) {
            let source = root.startAccessingSecurityScopedResource()
            let destination = directory.startAccessingSecurityScopedResource()
            defer {
                if source { root.stopAccessingSecurityScopedResource() }
                if destination { directory.stopAccessingSecurityScopedResource() }
            }
            let target = directory.appendingPathComponent(name + "-" + String(UUID().uuidString.prefix(8)))
            guard !(target.standardizedFileURL.path + "/").hasPrefix(root.standardizedFileURL.path + "/") else {
                throw Failure(tr("Choose another folder."))
            }
            var error: NSError?
            var copyError: Error?
            NSFileCoordinator().coordinate(readingItemAt: root, options: [], writingItemAt: target, options: [],
                                           error: &error) { source, destination in
                do { try FileManager.default.copyItem(at: source, to: destination) }
                catch { copyError = error }
            }
            if let error { throw error }
            if let copyError { throw copyError }
        }.value
    }
}

enum Secret {
    private static func key(_ name: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "app.sanukite.server",
         kSecAttrAccount as String: name]
    }
    static func get(_ name: String) throws -> String? {
        var query = key(name)
        query[kSecReturnData as String] = true
        var value: CFTypeRef?
        let result = SecItemCopyMatching(query as CFDictionary, &value)
        if result == errSecItemNotFound { return nil }
        guard result == errSecSuccess, let bytes = value as? Data else { throw Failure(tr("Cannot access Keychain.")) }
        return String(data: bytes, encoding: .utf8)
    }
    static func put(_ name: String, _ value: String?) throws {
        let query = key(name)
        guard let value else {
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure(tr("Cannot remove saved credentials.")) }
            return
        }
        let fields: [String: Any] = [
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: Data(value.utf8)
        ]
        let result = SecItemUpdate(query as CFDictionary, fields as CFDictionary)
        if result == errSecSuccess { return }
        guard result == errSecItemNotFound,
              SecItemAdd(query.merging(fields) { _, b in b } as CFDictionary, nil) == errSecSuccess
        else { throw Failure(tr("Cannot save credentials.")) }
    }
}
