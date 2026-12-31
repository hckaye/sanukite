import Foundation

struct NoteEmbed: Decodable, Equatable {
    let target, path, text: String
    let truncated: Bool
    /// The text as a page shows it.
    var shown: String {
        var body = text.trimmingCharacters(in: .newlines)
        if body.isEmpty { body = tr("(Empty note)") }
        if truncated { body += "\n" + tr("Partial preview") }
        return body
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
            // The core answers for eight at a time.
            let part = Array(wishes.prefix(8))
            wishes.removeFirst(part.count)
            let answer = await Task.detached(priority: .userInitiated) { () -> [NoteEmbed] in
                (try? core.decoded([NoteEmbed].self, "noteEmbeds", ["path": path, "targets": part])) ?? []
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
    func embedLinks(in source: NSString) -> [NoteLink] {
        var result: [NoteLink] = []
        for link in links {
            guard link.start >= 0, link.end <= source.length, link.end - link.start > 5,
                  source.substring(with: NSRange(location: link.start, length: 3)) == "![[",
                  source.substring(with: NSRange(location: link.end - 2, length: 2)) == "]]" else { continue }
            result.append(link)
            if result.count == 8 { break }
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
        var blocks: [Block] = []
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
            result += insertion
            previous = end
            extra += range.length
        }
        guard !blocks.isEmpty else { return nil }
        result += source.substring(from: previous)
        self.blocks = blocks
        text = result
        func shifted(_ index: Int) -> Int { Self.displayOffset(index, blocks: blocks) }
        // Never parse inserted text. A nested embed or link stays literal.
        var display = Markdown()
        display.spans = parsed.spans.map { Span(kind: $0.kind, start: shifted($0.start), end: shifted($0.end)) }
        display.links = parsed.links.map { NoteLink(target: $0.target, start: shifted($0.start), end: shifted($0.end)) }
        display.web = parsed.web.map { WebLink(address: $0.address, start: shifted($0.start), end: shifted($0.end)) }
        display.headings = parsed.headings.map { Heading(title: $0.title, start: shifted($0.start)) }
        display.tables = parsed.tables.compactMap { $0.moved(shifted) }
        display.math = parsed.math.compactMap { $0.moved(shifted) }
        display.missing = parsed.missing
        display.buildPaintIndex(length: source.length + extra)
        markdown = display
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

    func loadEmbeds() async {
        guard !Task.isCancelled else { return }
        guard let request = embedRequest else {
            if reading != nil { reading = nil }
            return
        }
        if request.indexing && reading != nil { return }
        let current = core, path = note.path, parsed = structure, body = source
        let result = await Task.detached(priority: .userInitiated) { () -> EmbeddedReading? in
            let text = body as NSString
            let links = parsed.embedLinks(in: text)
            guard !links.isEmpty,
                  let previews = try? current.decoded([NoteEmbed].self, "noteEmbeds",
                      ["path": path, "targets": links.map(\.target)]), !previews.isEmpty else { return nil }
            return EmbeddedReading(source: text, parsed: parsed, links: links, previews: previews)
        }.value
        guard !Task.isCancelled, request == embedRequest else { return }
        reading = result
    }
}
