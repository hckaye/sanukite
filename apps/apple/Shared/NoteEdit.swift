import Foundation

// One replacement keeps TextKit's Undo stack and the original line endings.
struct NoteEdit {
    let range: NSRange
    let replacement: String
    let selection: NSRange

    func applied(to text: NSString, originalLength: Int) -> Bool {
        let inserted = NSRange(location: range.location, length: replacement.utf16.count)
        return text.length == originalLength - range.length + inserted.length &&
            NSMaxRange(selection) <= text.length && NSMaxRange(inserted) <= text.length &&
            text.substring(with: inserted).utf8.elementsEqual(replacement.utf8)
    }

    static func propertyChange(from before: String, to after: String, selection: NSRange) -> Self? {
        guard Range(selection, in: before) != nil, !before.utf8.elementsEqual(after.utf8) else { return nil }
        // Leave the unchanged body untouched, including composed characters and CRLF pairs.
        var oldEnd = before.endIndex, newEnd = after.endIndex
        while oldEnd > before.startIndex && newEnd > after.startIndex {
            let a = before.index(before: oldEnd), b = after.index(before: newEnd)
            guard before[a..<oldEnd].utf8.elementsEqual(after[b..<newEnd].utf8) else { break }
            oldEnd = a
            newEnd = b
        }
        let oldLength = before[..<oldEnd].utf16.count
        let replacement = String(after[..<newEnd])
        let newLength = replacement.utf16.count
        let start = newLength + max(0, selection.location - oldLength)
        let end = newLength + max(0, NSMaxRange(selection) - oldLength)
        return Self(range: NSRange(location: 0, length: oldLength), replacement: replacement,
                    selection: NSRange(location: start, length: end - start))
    }
}

extension Desk {
    /// Puts links to files or notes, one to a line, at a place, or over what is selected. The core keeps a table, a
    /// fence, the properties and an embedded note whole, so they can land a little beside it.
    @discardableResult
    func insertLinks(_ links: String, at place: NSRange? = nil) -> Bool {
        takeWord()
        let place = place ?? selection, text = source as NSString
        guard editable, !composing, let editor, place.location != NSNotFound, NSMaxRange(place) <= text.length else { return false }
        let lines = NoteLines(before: text.substring(to: place.location), selected: text.substring(with: place),
                              after: text.substring(from: NSMaxRange(place)))
        let request: [String: Any] = ["action": "insert", "text": links, "lines": lines.fields]
        guard let answer = try? core.decoded(NoteLines.self, "edit", request),
              let edit = NoteEdit.change(lines, to: answer, at: 0) else { return false }
        return editor.replace(edit)
    }
    func insertLink() {
        takeWord()
        guard editable, !composing, panel == nil, let editor, let range = Range(selection, in: source) else { return }
        guard !range.isEmpty else { editor.insert("[[", completion: false); return }
        let title = String(source[range])
        guard !title.contains("\n"), !title.contains("\r") else { return }
        let name = Markdown.isRow(selection.location, in: source as NSString, of: tables) ? Markdown.rowSafe(title) : title
        let link = "[[" + name + "]]"
        editor.replace(NoteEdit(range: selection, replacement: link,
                                selection: NSRange(location: selection.location + link.utf16.count, length: 0)))
    }
}
