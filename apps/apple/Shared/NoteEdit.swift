import Foundation

// One replacement keeps TextKit's Undo stack and the original line endings.
struct NoteEdit {
    enum Lines { case indent, outdent, task }
    let range: NSRange
    let replacement: String
    let selection: NSRange

    func applied(to text: NSString, originalLength: Int) -> Bool {
        let inserted = NSRange(location: range.location, length: replacement.utf16.count)
        return text.length == originalLength - range.length + inserted.length &&
            NSMaxRange(selection) <= text.length && NSMaxRange(inserted) <= text.length &&
            text.substring(with: inserted).utf8.elementsEqual(replacement.utf8)
    }

    static func lines(_ operation: Lines, in source: String, selection: NSRange) -> Self? {
        let text = source as NSString
        guard Range(selection, in: source) != nil else { return nil }
        let area = text.lineRange(for: selection)
        var output = ""
        var start = selection.location, end = NSMaxRange(selection)
        var offset = area.location
        repeat {
            let row = text.lineRange(for: NSRange(location: offset, length: 0))
            let raw = text.substring(with: row)
            let indent = raw.prefix { $0 == " " || $0 == "\t" }
            let inserted: String
            let removed: Int
            switch operation {
            case .indent:
                inserted = "    "
                removed = 0
            case .outdent:
                inserted = ""
                removed = indent.first == "\t" ? 1 : indent.prefix(4).prefix(while: { $0 == " " }).count
            case .task:
                let body = raw.dropFirst(indent.count)
                let marker = ["- ", "* ", "+ "].first { body.hasPrefix($0) }
                let checkbox = ["- [ ] ", "- [x] ", "- [X] "].first { body.hasPrefix($0) }
                inserted = String(indent) + (checkbox == nil ? "- [ ] " : "")
                removed = indent.count + (checkbox?.count ?? marker?.count ?? 0)
            }
            output += inserted + String(raw.dropFirst(removed))
            func shift(_ position: Int) -> Int {
                guard position >= offset else { return 0 }
                return inserted.utf16.count - min(removed, position - offset)
            }
            start += shift(selection.location)
            end += shift(NSMaxRange(selection))
            offset = NSMaxRange(row)
        } while offset < NSMaxRange(area)
        guard !output.utf8.elementsEqual(text.substring(with: area).utf8) else { return nil }
        return Self(range: area, replacement: output, selection: NSRange(location: start, length: end - start))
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
    func editLines(_ action: NoteEdit.Lines) {
        editor?.capture()
        guard editable, !composing, panel == nil, let editor else { return }
        if action == .task && selection.length == 0 {
            editor.insert("- [ ] ", completion: false)
        } else if let edit = NoteEdit.lines(action, in: source, selection: selection) {
            editor.replace(edit)
        }
    }

    func insertLink() {
        editor?.capture()
        guard editable, !composing, panel == nil, let editor, let range = Range(selection, in: source) else { return }
        guard !range.isEmpty else { editor.insert("[[", completion: false); return }
        let title = String(source[range])
        guard !title.contains("\n"), !title.contains("\r") else { return }
        editor.replace(NoteEdit(range: selection, replacement: "[[" + title + "]]",
                                selection: NSRange(location: NSMaxRange(selection) + 4, length: 0)))
    }
}
