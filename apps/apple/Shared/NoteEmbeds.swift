import Foundation

struct NoteEmbed: Decodable, Equatable {
    let target, path, text: String
    let truncated: Bool
    /// The looks of the text, by their places in `shown`.
    var looks = Markdown()
    private enum CodingKeys: String, CodingKey { case target, path, text, truncated }

    init(target: String, path: String, text: String, truncated: Bool) {
        self.target = target
        self.path = path
        self.text = text
        self.truncated = truncated
    }
    static func == (one: NoteEmbed, other: NoteEmbed) -> Bool {
        one.target == other.target && one.path == other.path && one.text == other.text && one.truncated == other.truncated
    }
    private var body: String { text.trimmingCharacters(in: .newlines) }
    /// The text as a page shows it.
    var shown: String {
        (body.isEmpty ? tr("(Empty note)") : body) + (truncated ? "\n" + tr("Partial preview") : "")
    }
    /// What else the page draws in it comes later than the text.
    var waits: Bool { !looks.math.isEmpty || looks.hasPictures }
    /// The core answers for so many at a time.
    static let most = 8
    /// The notes for some targets, with their looks. Without them a text stays as it is written.
    static func read(_ targets: [String], path: String, core: Core) throws -> [NoteEmbed] {
        try core.decoded([NoteEmbed].self, "noteEmbeds", ["path": path, "targets": targets]).map { found in
            var found = found
            if !found.body.isEmpty, let looks = try? core.parse(found.body, path: found.path) { found.looks = looks }
            return found
        }
    }
    /// The words for a note in the source of its link: the other name, or the target.
    static func name(_ raw: String) -> String {
        let inside = raw.dropFirst(3).dropLast(2)
        guard let bar = inside.firstIndex(of: "|") else { return String(inside) }
        return String(inside[inside.index(after: bar)...])
    }
}

/// The notes that live preview shows in the open one. The page asks for those on the screen, and is drawn again
/// when they are ready. Without an entry the link stays as it is written.
@MainActor final class EmbedBook {
    var changed: () -> Void = {}
    private var known: [String: NoteEmbed] = [:]
    private var asked: Set<String> = []
    private var wishes: [String] = []
    private var task: Task<Void, Never>?

    var shows: Bool { !known.isEmpty }
    func preview(_ target: String, path: String, core: Core) -> NoteEmbed? {
        if asked.insert(target).inserted {
            wishes.append(target)
            begin(path, core)
        }
        return known[target]
    }
    /// Another note is on the page.
    func forget() {
        task?.cancel()
        task = nil
        known = [:]
        asked = []
        wishes = []
    }
    /// Other notes may have changed. What is shown stays until the new text is there.
    func renew(path: String, core: Core) {
        guard !asked.isEmpty else { return }
        wishes = Array(asked)
        begin(path, core)
    }

    private func begin(_ path: String, _ core: Core) {
        if task == nil { task = Task { [weak self] in await self?.load(path, core) } }
    }
    private func load(_ path: String, _ core: Core) async {
        // The rest of the page adds its notes first.
        await Task.yield()
        var news = false
        while !Task.isCancelled, !wishes.isEmpty {
            let part = Array(wishes.prefix(NoteEmbed.most))
            wishes.removeFirst(part.count)
            let answer = await Task.detached(priority: .userInitiated) { () -> [NoteEmbed] in
                (try? NoteEmbed.read(part, path: path, core: core)) ?? []
            }.value
            guard !Task.isCancelled else { return }
            for target in part {
                let found = answer.first { $0.target == target }
                if known[target] != found {
                    known[target] = found
                    news = true
                }
            }
        }
        guard !Task.isCancelled else { return }
        task = nil
        if news { changed() }
    }
}

extension Markdown {
    /// The first notes of the page. Pictures look the same in the source, and have a count of their own.
    func embedLinks(in source: NSString) -> [NoteLink] {
        var result: [NoteLink] = []
        for link in links {
            guard link.start >= 0, link.end <= source.length, link.end - link.start > 5,
                  source.substring(with: NSRange(location: link.start, length: 3)) == "![[",
                  source.substring(with: NSRange(location: link.end - 2, length: 2)) == "]]",
                  !Self.isPicture(link.target) else { continue }
            result.append(link)
            if result.count == Self.mostPictures { break }
        }
        return result
    }
}

// Only the read-only TextKit view receives this text. Offsets kept by the editor,
// the outline and the undo manager always refer to the unmodified source.
struct EmbeddedReading {
    struct Block {
        let offset: Int
        let range: NSRange
    }
    let id = UUID()
    let text: String
    let markdown: Markdown
    let blocks: [Block]

    init?(source: NSString, parsed: Markdown, links: [NoteLink], previews: [NoteEmbed]) {
        var blocks: [Block] = [], notes: [(NoteEmbed, Int)] = []
        var previous = 0, extra = 0, result = ""
        for link in links {
            guard let preview = previews.first(where: { $0.target == link.target }) else { continue }
            var end = 0
            source.getLineStart(nil, end: nil, contentsEnd: &end,
                                for: NSRange(location: link.end - 1, length: 1))
            guard end >= previous else { continue }
            result += source.substring(with: NSRange(location: previous, length: end - previous))
            let insertion = "\n" + preview.shown
            let range = NSRange(location: end + extra, length: insertion.utf16.count)
            blocks.append(Block(offset: end, range: range))
            notes.append((preview, range.location + 1))
            result += insertion
            previous = end
            extra += range.length
        }
        guard !blocks.isEmpty else { return nil }
        result += source.substring(from: previous)
        self.blocks = blocks
        text = result
        func shifted(_ index: Int) -> Int { Self.displayOffset(index, blocks: blocks) }
        var display = Markdown()
        display.spans = parsed.spans.map { Span(kind: $0.kind, start: shifted($0.start), end: shifted($0.end)) }
        display.links = parsed.links.map { NoteLink(target: $0.target, start: shifted($0.start), end: shifted($0.end)) }
        display.web = parsed.web.map { WebLink(address: $0.address, start: shifted($0.start), end: shifted($0.end)) }
        display.headings = parsed.headings.map { Heading(title: $0.title, plain: $0.plain, level: $0.level, start: shifted($0.start)) }
        display.tables = parsed.tables.compactMap { $0.moved(shifted) }
        display.math = parsed.math.compactMap { $0.moved(shifted) }
        display.names = parsed.names.map { $0.moved(shifted) }
        display.entities = parsed.entities.map { $0.moved(shifted) }
        display.callouts = parsed.callouts.map { $0.moved(shifted) }
        display.long = parsed.long.map { NSRange(location: shifted($0.location), length: $0.length) }
        // The looks of the other notes. A note inside one of them stays a link, and the outline is that of the open one.
        for (note, place) in notes {
            func moved(_ index: Int) -> Int { index + place }
            display.spans += note.looks.spans.map { Span(kind: $0.kind, start: moved($0.start), end: moved($0.end)) }
            display.links += note.looks.links.map { NoteLink(target: $0.target, start: moved($0.start), end: moved($0.end)) }
            display.web += note.looks.web.map { WebLink(address: $0.address, start: moved($0.start), end: moved($0.end)) }
            display.tables += note.looks.tables.compactMap { $0.moved(moved) }
            display.math += note.looks.math.compactMap { $0.moved(moved) }
            display.names += note.looks.names.map { $0.moved(moved) }
            display.entities += note.looks.entities.map { $0.moved(moved) }
            display.long += note.looks.long.map { NSRange(location: moved($0.location), length: $0.length) }
        }
        display.links.sort { $0.start < $1.start }
        display.names.sort { $0.start < $1.start }
        display.entities.sort { $0.start < $1.start }
        display.missing = parsed.missing
        display.buildPaintIndex(length: source.length + extra)
        markdown = display
    }

    private init(text: String, markdown: Markdown, blocks: [Block]) {
        self.text = text
        self.markdown = markdown
        self.blocks = blocks
    }
    /// The same page where a part of the source got another text of the same length, or nil where the length differs.
    func replacing(_ range: NSRange, with value: String) -> EmbeddedReading? {
        let place = displayRange(range), whole = text as NSString
        guard place.length == value.utf16.count, NSMaxRange(place) <= whole.length else { return nil }
        return EmbeddedReading(text: whole.replacingCharacters(in: place, with: value), markdown: markdown, blocks: blocks)
    }

    private static func displayOffset(_ index: Int, blocks: [Block]) -> Int {
        var value = index
        for block in blocks where block.offset < index { value += block.range.length }
        return value
    }

    func displayRange(_ range: NSRange) -> NSRange {
        guard range.location != NSNotFound else { return NSRange(location: 0, length: 0) }
        let start = Self.displayOffset(range.location, blocks: blocks)
        let end = Self.displayOffset(NSMaxRange(range), blocks: blocks)
        return NSRange(location: start, length: end - start)
    }

    func sourceRange(_ range: NSRange) -> NSRange {
        guard range.location != NSNotFound else { return NSRange(location: 0, length: 0) }
        func offset(_ index: Int) -> Int {
            var value = index
            for block in blocks where block.range.location < index {
                value -= min(index - block.range.location, block.range.length)
            }
            return value
        }
        let start = offset(range.location)
        return NSRange(location: start, length: offset(NSMaxRange(range)) - start)
    }
}

extension Desk {
    struct EmbedRequest: Equatable {
        let vault: UUID
        let generation, paint: Int
        let indexing: Bool
        let language: AppLanguage
    }
    var embedRequest: EmbedRequest? {
        guard ready, mode == .read || (splitPreview && wide && !focusMode),
              !composing, annotationsReady, !structure.links.isEmpty else { return nil }
        return EmbedRequest(vault: syncID, generation: textGeneration, paint: paint,
                            indexing: indexing, language: AppLanguage.current)
    }

    /// The first notes come to an empty page at once, and the others in one step after them, so that a page with many
    /// opens as fast as one with few. A page that has notes waits for all of them, so none of them comes and goes.
    func loadEmbeds() async {
        guard !Task.isCancelled else { return }
        guard let request = embedRequest else {
            if reading != nil && !keepsReading { reading = nil }
            return
        }
        if request.indexing && reading != nil && pageIsCurrent { return }
        let current = core, path = note.path, parsed = structure, body = source
        let links = await Task.detached(priority: .userInitiated) { parsed.embedLinks(in: body as NSString) }.value
        var seen: Set<String> = [], previews: [NoteEmbed] = []
        var targets = links.map(\.target).filter { seen.insert($0).inserted }
        repeat {
            let part = Array(targets.prefix(NoteEmbed.most)), before = previews
            targets.removeFirst(part.count)
            let last = targets.isEmpty, draws = last || reading == nil
            let (found, page) = await Task.detached(priority: .userInitiated) { () -> ([NoteEmbed], EmbeddedReading?) in
                var all = before
                if !part.isEmpty, let more = try? NoteEmbed.read(part, path: path, core: current) { all += more }
                guard draws, !all.isEmpty else { return (all, nil) }
                return (all, EmbeddedReading(source: body as NSString, parsed: parsed, links: links, previews: all))
            }.value
            guard !Task.isCancelled, request == embedRequest else { return }
            previews = found
            if let page { keepReading(page) } else if last { reading = nil }
        } while !targets.isEmpty
    }
}
