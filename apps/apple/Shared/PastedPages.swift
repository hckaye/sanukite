import Foundation
import UniformTypeIdentifiers
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// What another program copied as a page, and the same words as plain text.
struct CopiedPage {
    /// A longer one comes as plain text.
    static let largest = 8 * 1024 * 1024
    let html, plain: String

    init(html: String, plain: String) {
        self.html = html
        // A note has one kind of line break, as in what the core writes.
        self.plain = plain.replacingOccurrences(of: "\r\n", with: "\n")
    }
    /// Nil where there is no text that could be read. Some programs write UTF-16.
    init?(data: Data, plain: String?) {
        guard !data.isEmpty, data.count <= Self.largest else { return nil }
        let head = [UInt8](data.prefix(2)), code: String.Encoding
        if head == [0xFF, 0xFE] || head == [0xFE, 0xFF] { code = .utf16 }
        else if head.count == 2, head[0] != 0, head[1] == 0 { code = .utf16LittleEndian }
        else { code = .utf8 }
        guard let html = String(data: data, encoding: code) else { return nil }
        self.init(html: html, plain: plain ?? "")
    }
    /// The plain text is one address, which has no form that could be lost.
    var isAddress: Bool {
        let words = plain.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !words.contains(where: \.isWhitespace), let kind = URL(string: words)?.scheme?.lowercased() else { return false }
        return ["http", "https", "mailto"].contains(kind)
    }

    /// The page on the clipboard. Its types are looked at first, since that asks nobody for a permission.
    @MainActor static func onClipboard() -> CopiedPage? {
        #if os(iOS)
        let board = UIPasteboard.general, type = UTType.html.identifier
        guard board.contains(pasteboardTypes: [type]), let data = board.data(forPasteboardType: type) else { return nil }
        return CopiedPage(data: data, plain: board.string)
        #else
        let board = NSPasteboard.general
        guard board.availableType(from: [.html]) != nil, let data = board.data(forType: .html) else { return nil }
        return CopiedPage(data: data, plain: board.string(forType: .string))
        #endif
    }
}

private struct PastedText: Decodable { let text: String? }

extension Markdown {
    /// Whether Markdown would do harm at a place: in some code, in the properties and in a cell of a table.
    func takesOnlyPlain(at place: Int, in text: NSString) -> Bool {
        guard place <= text.length else { return true }
        let line = text.lineRange(for: NSRange(location: place, length: 0))
        if let properties, line.location < NSMaxRange(properties) { return true }
        if Self.isRow(place, in: text, of: tables) { return true }
        for span in spans {
            // The same words can be a span of some code and one of a block of it.
            if span.kind == "code", span.start < place, place < span.end { return true }
            guard span.kind == "block", span.start <= NSMaxRange(line), span.end <= text.length else { continue }
            let end = Self.isOpen(NSRange(location: span.start, length: span.end - span.start), in: text) ? text.length : span.end
            if text.lineRange(for: NSRange(location: span.start, length: 0)).location <= place, place <= end { return true }
        }
        return false
    }
    func takesOnlyPlain(over place: NSRange, in text: NSString) -> Bool {
        takesOnlyPlain(at: place.location, in: text) || (place.length > 0 && takesOnlyPlain(at: NSMaxRange(place), in: text))
    }
    /// Whether the last fence of a block is not there yet. Such a block goes on up to the end of the note.
    private static func isOpen(_ block: NSRange, in text: NSString) -> Bool {
        let lines = text.substring(with: block).split(whereSeparator: \.isNewline).map { line in
            line.drop { " \t>".contains($0) }
        }
        guard let first = lines.first, let sign = first.first, sign == "`" || sign == "~" else { return false }
        let fence = first.prefix { $0 == sign }.count
        guard fence >= 3, lines.count > 1, let last = lines.last else { return fence >= 3 }
        return last.prefix { $0 == sign }.count < fence || last.contains { $0 != sign && !$0.isWhitespace }
    }
}

extension Desk {
    /// Puts a copied page into the note as Markdown, away from the main thread. False where the plain text is wanted,
    /// which the view pastes by itself.
    func paste(_ page: CopiedPage, over place: NSRange, in text: NSString) -> Bool {
        guard writing.pastesPages, editable, !composing, sourceEditor != nil, NSMaxRange(place) <= text.length else { return false }
        if place.length > 0, page.isAddress, !text.substring(with: place).contains(where: \.isNewline) { return false }
        // What was typed just now can have made a table or some code around the caret. Then the note is read first.
        let known = looksReady
        if known, structure.takesOnlyPlain(over: place, in: text) { return false }
        let before = text as String, current = core, path = note.path, shown = textGeneration
        Task {
            let made = await Task.detached(priority: .userInitiated) { () -> String? in
                if !known {
                    guard let looks = try? current.parse(before, path: path),
                          !looks.takesOnlyPlain(over: place, in: before as NSString) else { return nil }
                }
                return (try? current.decoded(PastedText.self, "pasteMarkdown", ["html": page.html]))?.text
            }.value
            // A save or an input method can be at work for a moment.
            let end = ContinuousClock.now + .seconds(10)
            while busy || composing, textGeneration == shown, ContinuousClock.now < end { try? await Task.sleep(for: .milliseconds(30)) }
            guard textGeneration == shown, current.root == core.root, let sourceEditor else { return }
            sourceEditor.capture()
            // Another place can be one that takes no Markdown.
            let stays = selection == place && source.utf8.elementsEqual(before.utf8)
            let words = (stays ? made : nil) ?? page.plain
            guard !words.isEmpty, NSMaxRange(selection) <= source.utf16.count else { return }
            sourceEditor.replace(NoteEdit(range: selection, replacement: words,
                                          selection: NSRange(location: selection.location + words.utf16.count, length: 0)))
        }
        return true
    }
    /// The words of the clipboard without their form.
    func pastePlain() {
        takeWord()
        guard editable, !composing else { return }
        sourceEditor?.pastePlain()
    }
}

extension Editor.Coordinator {
    /// A paste of the system. Whether the page on the clipboard was taken.
    func pastePage() -> Bool {
        guard reading == nil, !preview, !applying, document == desk.document, desk.editor === self, desk.writing.pastesPages,
              let view, let page = CopiedPage.onClipboard() else { return false }
        let storage: NSTextStorage? = view.textStorage
        guard let text = storage?.mutableString else { return false }
        return desk.paste(page, over: chosen, in: text)
    }
}
