import SwiftUI

/// The lines that a selection touches, in three parts. The core takes them and returns what comes
/// in their place, with the selection in the middle.
struct NoteLines: Decodable, Equatable {
    let before, selected, after: String

    init(before: String, selected: String, after: String) {
        self.before = before
        self.selected = selected
        self.after = after
    }
    /// How much around the lines comes along: one line on each side, or all up to an empty one. Enter and Tab depend
    /// on the list or the table that a line belongs to, and ask about a near part of it only, since they are keys.
    enum Reach {
        case none, beside, block, table
        init(_ action: String) {
            switch action {
            case "enter", "indent", "outdent": self = .block
            case "lineUp", "lineDown": self = .beside
            default: self = TableStep(rawValue: action) == nil ? .none : .table
            }
        }
    }
    /// The lines without the line break at their end, and where they are.
    static func at(_ selection: NSRange, in text: NSString, reach: Reach = .none) -> (lines: NoteLines, place: NSRange)? {
        guard selection.location != NSNotFound, NSMaxRange(selection) <= text.length else { return nil }
        var start = 0, stop = 0
        text.getLineStart(&start, end: nil, contentsEnd: &stop, for: selection)
        // Whole lines that are selected end before the line below them.
        let end = min(NSMaxRange(selection), stop)
        guard start <= selection.location, selection.location <= end else { return nil }
        switch reach {
        case .none: break
        case .beside:
            if start > 0 {
                let above = NSRange(location: start - 1, length: 0)
                text.getLineStart(&start, end: nil, contentsEnd: nil, for: above)
            }
            var next = 0
            text.getLineStart(nil, end: &next, contentsEnd: nil, for: NSRange(location: stop, length: 0))
            // The line break at the end of a note has no line behind it.
            if next > stop, next < text.length { text.getLineStart(nil, end: nil, contentsEnd: &stop, for: NSRange(location: next, length: 0)) }
        case .block, .table:
            let limit = reach == .table ? Int.max : 20_000
            var line = NSRange(location: 0, length: 0)
            func filled(at place: Int) -> Bool {
                var first = 0, contents = 0
                text.getLineStart(&first, end: nil, contentsEnd: &contents, for: NSRange(location: place, length: 0))
                line = NSRange(location: first, length: contents - first)
                return line.length < limit && !text.substring(with: line).allSatisfy(\.isWhitespace)
            }
            while start > 0, selection.location - start < limit, filled(at: start - 1) { start = line.location }
            while stop < text.length, stop - end < limit {
                var next = 0
                text.getLineStart(nil, end: &next, contentsEnd: nil, for: NSRange(location: stop, length: 0))
                guard next > stop, next < text.length, filled(at: next) else { break }
                stop = NSMaxRange(line)
            }
        }
        func part(_ from: Int, _ to: Int) -> String { text.substring(with: NSRange(location: from, length: to - from)) }
        return (NoteLines(before: part(start, selection.location), selected: part(selection.location, end),
                          after: part(end, stop)),
                NSRange(location: start, length: stop - start))
    }
    var fields: [String: String] { ["before": before, "selected": selected, "after": after] }
    /// Enter has a meaning of its own only behind one of these marks. The core is not asked about other lines.
    var mayContinue: Bool {
        let above = before.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        guard selected.isEmpty, let first = above.last?.first(where: { $0 != " " && $0 != "\t" }) else { return false }
        return "-*+>|0123456789".contains(first)
    }
}

extension NoteEdit {
    /// Replaces only what differs between the lines of the note and what the core made of them.
    /// Where nothing differs, only the selection goes to another place.
    static func change(_ old: NoteLines, to new: NoteLines, at place: Int) -> Self? {
        let before = old.before + old.selected + old.after, after = new.before + new.selected + new.after
        let selection = NSRange(location: place + new.before.utf16.count, length: new.selected.utf16.count)
        guard !before.utf8.elementsEqual(after.utf8) else {
            guard old != new else { return nil }
            return Self(range: NSRange(location: selection.location, length: 0), replacement: "", selection: selection)
        }
        var a = before.startIndex, b = after.startIndex
        while a < before.endIndex, b < after.endIndex {
            let x = before.index(after: a), y = after.index(after: b)
            guard before[a..<x].utf8.elementsEqual(after[b..<y].utf8) else { break }
            a = x
            b = y
        }
        var c = before.endIndex, d = after.endIndex
        while c > a, d > b {
            let x = before.index(before: c), y = after.index(before: d)
            guard before[x..<c].utf8.elementsEqual(after[y..<d].utf8) else { break }
            c = x
            d = y
        }
        let start = place + before[..<a].utf16.count
        return Self(range: NSRange(location: start, length: before[a..<c].utf16.count),
                    replacement: String(after[b..<d]), selection: selection)
    }
}

/// The formats of the menus. The core decides what each one does to the text.
enum NoteStyle: String, CaseIterable, Identifiable {
    // In the order of the list of commands, which is the same on every client.
    case bold, italic, strike, code
    case text, heading1, heading2, heading3
    case numbers, bullets, tasks, quote
    case codeblock, table, rule, weblink

    static let groups: [[NoteStyle]] = [[.bold, .italic, .strike, .code], [.heading1, .heading2, .heading3, .text],
                                        [.bullets, .numbers, .tasks, .quote], [.codeblock, .table, .rule, .weblink]]
    var id: String { rawValue }
    var name: String {
        switch self {
        case .bold: return "Bold"
        case .italic: return "Italic"
        case .strike: return "Strikethrough"
        case .code: return "Inline Code"
        case .heading1: return "Heading 1"
        case .heading2: return "Heading 2"
        case .heading3: return "Heading 3"
        case .text: return "Plain Text"
        case .bullets: return "Bulleted List"
        case .numbers: return "Numbered List"
        case .tasks: return "Insert Task"
        case .quote: return "Quote"
        case .codeblock: return "Code Block"
        case .table: return "Table"
        case .rule: return "Horizontal Line"
        case .weblink: return "Web Link"
        }
    }
    /// What somebody may look for who wants to put one in.
    var otherName: String? {
        switch self {
        case .quote: return "Insert Quote"
        case .codeblock: return "Insert Code"
        case .table: return "Insert Table"
        case .rule: return "Insert Line"
        default: return nil
        }
    }
    /// The key that the app begins with.
    var usual: KeyChord {
        switch self {
        case .bold: return KeyChord("b", .command)
        case .italic: return KeyChord("i", .command)
        case .strike: return KeyChord("x", [.command, .shift])
        #if os(macOS)
        case .code: return KeyChord("e", .command)
        #else
        case .code: return KeyChord("c", [.command, .shift])
        #endif
        case .heading1: return KeyChord("1", [.command, .option])
        case .heading2: return KeyChord("2", [.command, .option])
        case .heading3: return KeyChord("3", [.command, .option])
        case .text: return KeyChord("0", [.command, .option])
        case .numbers: return KeyChord("7", [.command, .shift])
        case .bullets: return KeyChord("8", [.command, .shift])
        case .tasks: return KeyChord("9", [.command, .shift])
        case .weblink: return KeyChord("k", [.command, .shift])
        case .quote, .codeblock, .table, .rule: return KeyChord.none
        }
    }
}

/// What can be done to the rows and columns of a table. The core does it.
enum TableStep: String, CaseIterable {
    case rowAbove, rowBelow, rowDelete
    case columnBefore, columnAfter, columnDelete
    case alignLeft, alignCenter, alignRight

    static let groups: [[TableStep]] = [[.rowAbove, .rowBelow, .rowDelete], [.columnBefore, .columnAfter, .columnDelete],
                                        [.alignLeft, .alignCenter, .alignRight]]
    var name: String {
        switch self {
        case .rowAbove: return "Insert Row Above"
        case .rowBelow: return "Insert Row Below"
        case .rowDelete: return "Delete Row"
        case .columnBefore: return "Insert Column Before"
        case .columnAfter: return "Insert Column After"
        case .columnDelete: return "Delete Column"
        case .alignLeft: return "Align Left"
        case .alignCenter: return "Align Center"
        case .alignRight: return "Align Right"
        }
    }
}

/// The formats as items of a menu. The keys belong to the menu bar of a Mac. On iPad the editor has them itself.
struct FormatItems: View {
    let desk: Desk?
    var keys: [String: KeyChord] = [:]
    var body: some View {
        ForEach(NoteStyle.groups, id: \.self) { group in
            ForEach(group) { style in
                Button(tr(style.name)) { desk?.format(style.rawValue) }
                    .keyboardShortcut(keys[style.name]?.shortcut)
            }
            if group != NoteStyle.groups.last { Divider() }
        }
    }
}

extension Desk {
    /// The tables of the text in the editor, where they are known already.
    var tables: [NoteTable] { looksReady ? structure.tables : [] }
    /// Whether Enter may do something else than break the line. It writes over what is selected, except in a row of a
    /// table, where Tab selects the cells. That is no matter of lists.
    func takesEnter(_ lines: NoteLines, at place: NSRange, in text: NSString) -> Bool {
        let row = Markdown.isRow(place.location, in: text, of: tables)
        if !lines.selected.isEmpty { return row && !lines.selected.contains(where: \.isNewline) }
        return writing.continuesLists && (row || lines.mayContinue)
    }
    /// The caret, or all that is selected, is in one table.
    var inTable: Bool {
        editable && annotationsReady && structure.tables.contains { $0.start <= selection.location && NSMaxRange(selection) <= $0.end }
    }
    /// Whether there is something that a step could do. The heading row and the only column of a table stay.
    func offers(_ step: TableStep) -> Bool {
        guard inTable, let table = structure.tables.first(where: { $0.start <= selection.location && selection.location <= $0.end }) else { return false }
        switch step {
        case .rowDelete:
            let text = source as NSString
            let heading = text.lineRange(for: NSRange(location: table.start, length: 0))
            let dashes = text.lineRange(for: NSRange(location: NSMaxRange(heading), length: 0))
            return table.rows.count > 1 && selection.location >= NSMaxRange(dashes)
        case .columnDelete: return table.align.count > 1
        default: return true
        }
    }
    /// A command of a menu.
    @discardableResult
    func format(_ action: String) -> Bool {
        takeWord()
        guard panel == nil else { return false }
        return format(action, at: selection, in: source as NSString)
    }
    /// A key of the editor. Its text is ahead of the desk, so it comes from there. False where the
    /// key keeps its own meaning.
    func format(_ action: String, at place: NSRange, in text: NSString) -> Bool {
        guard editable, !composing, let editor, let found = NoteLines.at(place, in: text, reach: NoteLines.Reach(action)),
              action != "enter" || takesEnter(found.lines, at: place, in: text),
              let answer = try? core.decoded(NoteLines?.self, "edit",
                  ["action": action, "lines": found.lines.fields, "tab": writing.indent]),
              let edit = NoteEdit.change(found.lines, to: answer, at: found.place.location) else { return false }
        return editor.replace(edit)
    }
}
