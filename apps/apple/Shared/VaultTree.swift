import Foundation

struct VaultEntry: Identifiable, Equatable {
    /// The hidden ones are the attachments of a folder with nothing else in it, as one line, while the list leaves
    /// them out.
    enum Kind { case folder, note, attachment, source, hidden }
    let path: String
    let kind: Kind
    /// How many the hidden ones are.
    private(set) var count = 0
    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var parent: String { (path as NSString).deletingLastPathComponent }
    var title: String {
        switch kind {
        case .note: return String(name.dropLast(3))
        case .hidden: return count == 1 ? tr("1 attachment") : tr("{0} attachments", count)
        default: return name
        }
    }
    /// The path without the ending of a note.
    var shown: String { kind == .note && path.lowercased().hasSuffix(".md") ? String(path.dropLast(3)) : path }
    /// Where it is, for the pointer that rests on its name. At the top of the vault the name says it all.
    var hint: String { kind == .hidden ? tr("Show Attachments") : parent.isEmpty && title.count < 30 ? "" : shown }
    /// An entry of a path, whatever it is.
    init(file path: String) { self.init(path: path, kind: path.lowercased().hasSuffix(".md") ? .note : .attachment) }
    init(path: String, kind: Kind) {
        self.path = path
        self.kind = kind
    }
    /// No file has this sign in its name.
    static func hidden(in folder: String, count: Int) -> VaultEntry {
        var line = VaultEntry(path: folder + "/\u{2}", kind: .hidden)
        line.count = count
        return line
    }
    var depth: Int { path.lazy.filter { $0 == "/" }.count }
    var link: String? {
        guard path.rangeOfCharacter(from: CharacterSet(charactersIn: "#|[]\r\n")) == nil else { return nil }
        switch kind {
        case .note: return "[[./" + String(path.dropLast(3)) + "]]"
        case .attachment: return "![[" + path + "]]"
        case .source: return "[[" + path + "]]"
        case .folder, .hidden: return nil
        }
    }
}

/// The order of the notes in the list. The core sorts them, by the same names on every client.
enum VaultSort: String, CaseIterable {
    case name, nameDescending, changed
    var title: String {
        switch self {
        case .name: return tr("Name (A to Z)")
        case .nameDescending: return tr("Name (Z to A)")
        case .changed: return tr("Latest Change First")
        }
    }
    /// Folders have no change of their own.
    var folders: VaultSort { self == .changed ? .name : self }
}

struct VaultTree {
    private(set) var folders: [String] = []
    private var children: [String: [VaultEntry]] = [:]
    // Looked up at every step of a list, so that nothing goes through all of the vault for it.
    private var paths: Set<String> = [], taken: Set<String> = [], names: Set<String> = []

    init(folders: [String] = [], files: [String] = [], sources: [String] = []) {
        self.folders = folders
        for folder in folders { add(VaultEntry(path: folder, kind: .folder)) }
        for path in files {
            let note = path.lowercased().hasSuffix(".md")
            add(VaultEntry(path: path, kind: note ? .note : .attachment))
        }
        for path in sources { add(VaultEntry(path: path, kind: .source)) }
    }

    private mutating func add(_ item: VaultEntry) {
        children[item.parent, default: []].append(item)
        remember(item)
    }
    private mutating func remember(_ item: VaultEntry) {
        paths.insert(item.path)
        taken.insert(item.path.lowercased())
        guard item.kind == .note else { return }
        names.insert(item.title.lowercased())
        names.insert(item.path.dropLast(3).lowercased())
    }

    /// Puts a new note where the next reading of the vault will have it.
    mutating func addNote(_ path: String, sort: VaultSort = .name) {
        let entry = VaultEntry(path: path, kind: .note), around = children[entry.parent] ?? []
        guard !around.contains(entry) else { return }
        let place = around.firstIndex { other in
            switch other.kind {
            case .folder, .hidden: return false
            case .source: return true
            case .note, .attachment:
                let order = entry.name.localizedStandardCompare(other.name)
                return sort == .changed || order == (sort == .name ? .orderedAscending : .orderedDescending)
            }
        }
        children[entry.parent, default: []].insert(entry, at: place ?? around.count)
        remember(entry)
    }

    func contains(_ path: String) -> Bool { paths.contains(path) }

    /// Whether something has this path already. Many systems see no difference between A and a.
    func takes(_ path: String) -> Bool { taken.contains(path.lowercased()) }

    var notes: [String] { rows(collapsed: []).compactMap { $0.kind == .note ? $0.path : nil } }

    /// Whether a note has this name, or this path without its ending.
    func hasNote(named name: String) -> Bool { names.contains(name.lowercased()) }

    func destinations(for entry: VaultEntry?) -> [String] {
        guard let entry, entry.kind == .folder else { return folders }
        return folders.filter { $0 != entry.path && !$0.hasPrefix(entry.path + "/") }
    }

    /// The lines of the list. Without the attachments, a folder that would look empty tells that it is not.
    func rows(collapsed: Set<String>, attachments: Bool = true) -> [VaultEntry] {
        func shown(_ items: [VaultEntry]) -> [VaultEntry] { attachments ? items : items.filter { $0.kind != .attachment } }
        var result: [VaultEntry] = []
        var queue = Array(shown(children[""] ?? []).reversed())
        while let item = queue.popLast() {
            result.append(item)
            if item.kind == .folder, !collapsed.contains(item.path), let contents = children[item.path] {
                let items = shown(contents)
                if items.isEmpty { result.append(.hidden(in: item.path, count: contents.count)) }
                queue.append(contentsOf: items.reversed())
            }
        }
        return result
    }
}

/// What the core did with a note, a file or a folder that got another path, and with the links that lead there.
struct MovedEntry: Decodable {
    struct Change: Decodable { let id, path: String }
    /// A folder has none.
    let version: String?
    /// The notes whose links lead to the new path already.
    let updated: [Change]
    /// The changes that wait, as for a note with a text that is not saved.
    let proposals: [Proposal]
    let skipped: [String]
    /// All of the changes, for the way back.
    var changes: [String] { updated.map(\.id) + proposals.map(\.id) }

    func words(from old: VaultEntry, to new: VaultEntry) -> String {
        let renamed = new.parent == old.parent
        switch updated.count {
        case 0:
            if renamed { return tr("Renamed to {0}.", new.title) }
            return new.parent.isEmpty ? tr("Moved to the top of the vault.") : tr("Moved to {0}.", new.parent)
        case 1:
            return renamed ? tr("Renamed “{0}” and updated links in 1 note.", new.title)
                : tr("Moved “{0}” and updated links in 1 note.", new.title)
        default:
            return renamed ? tr("Renamed “{0}” and updated links in {1} notes.", new.title, updated.count)
                : tr("Moved “{0}” and updated links in {1} notes.", new.title, updated.count)
        }
    }
}

/// What goes with a folder. The files are all of them, with the notes.
struct FolderContents: Decodable {
    let notes, files, folders: Int
    var isEmpty: Bool { files == 0 && folders == 0 }
    var consequences: String {
        let others = max(0, files - notes)
        var parts: [String] = []
        if notes > 0 { parts.append(notes == 1 ? tr("1 note") : tr("{0} notes", notes)) }
        if others > 0 { parts.append(others == 1 ? tr("1 other file") : tr("{0} other files", others)) }
        if folders > 0 { parts.append(folders == 1 ? tr("1 folder") : tr("{0} folders", folders)) }
        guard let last = parts.popLast() else { return "" }
        let first = parts.count > 1 ? tr("{0}, {1}", parts[0], parts[1]) : parts.first
        let all = first.map { tr("{0} and {1}", $0, last) } ?? last
        return notes + others + folders == 1
            ? tr("{0} inside goes with it. You can bring it back with “Restore Deleted Notes”.", all)
            : tr("{0} inside go with it. You can bring it back with “Restore Deleted Notes”.", all)
    }
}

/// A folder that was deleted with all that was in it.
struct DeletedFolder: Decodable, Identifiable, Equatable {
    let id, path: String
    let files: Int
    /// The Unix time in seconds, in the list of them.
    let deleted: Double?
    var size: String { files == 1 ? tr("1 file") : tr("{0} files", files) }
    var date: String? { deleted.map { Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .shortened) } }

    /// The deleted files that do not come back with one of the folders. The core does not tell which ones of a folder
    /// were deleted before it, so all of them stay in the list where there are more than the folder had.
    static func others(_ paths: [String], besides folders: [DeletedFolder]) -> [String] {
        func within(_ path: String, _ folder: DeletedFolder) -> Bool { path.hasPrefix(folder.path + "/") }
        let whole = folders.filter { folder in
            let known = folders.filter { $0.path == folder.path || within($0.path, folder) }.reduce(0) { $0 + $1.files }
            return paths.filter { within($0, folder) }.count <= known
        }
        return paths.filter { path in !whole.contains { within(path, $0) } }
    }
}

struct RestoredFolder: Decodable {
    let path: String
    let skipped: [String]
    var warning: String? {
        switch skipped.count {
        case 0: return nil
        case 1: return tr("1 file has a newer file in its place and was not restored.")
        default: return tr("{0} files have a newer file in their place and were not restored.", skipped.count)
        }
    }
}

struct PendingDeletion: Identifiable {
    let id = UUID()
    let entry: VaultEntry
    let version: String
    /// How many other notes link to it.
    var links = 0
    /// Of a folder.
    var contents: FolderContents?
    let vault: UUID
    let session: UUID
    let document: Int

    /// What goes with the note, and how it comes back.
    func consequences(synced: Bool) -> String {
        var lines: [String] = []
        if links == 1 { lines.append(tr("1 note links to it.")) }
        if links > 1 { lines.append(tr("{0} notes link to it.", links)) }
        if synced {
            lines.append(entry.kind == .attachment ? tr("This file will also be deleted on synced devices.") : tr("This note will also be deleted on synced devices."))
        }
        lines.append(tr("“Restore Deleted Notes” brings it back."))
        return lines.joined(separator: "\n")
    }
}

enum FileAction: Identifiable {
    case newNote(String), newFolder(String)
    case rename(VaultEntry), move(VaultEntry), duplicate(VaultEntry)

    var id: String { title + "/" + (entry?.path ?? folder) }
    var entry: VaultEntry? {
        switch self {
        case .newNote, .newFolder: return nil
        case .rename(let item), .move(let item), .duplicate(let item): return item
        }
    }
    var folder: String {
        switch self {
        case .newNote(let folder), .newFolder(let folder): return folder
        default: return entry?.parent ?? ""
        }
    }
    var title: String {
        switch self {
        case .newNote: return tr("New Note")
        case .newFolder: return tr("New Folder")
        case .rename: return tr("Rename")
        case .move: return tr("Move")
        case .duplicate: return tr("Duplicate")
        }
    }
    var suggestedName: String {
        switch self {
        case .duplicate(let entry): return tr("{0} copy", entry.title)
        default: return entry?.title ?? ""
        }
    }
    var isFolder: Bool {
        if case .newFolder = self { return true }
        return entry?.kind == .folder
    }
    /// The present path of what gets a new one. A copy has none.
    var origin: String {
        switch self {
        case .rename(let item), .move(let item): return item.path
        default: return ""
        }
    }
    /// What keeps a name from being a path at all. An empty name needs no words: its field is empty.
    func objection(to name: String) -> String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let sign = trimmed.first(where: { $0 == "/" || $0 == "\\" }) { return tr("A name cannot contain “{0}”.", String(sign)) }
        return trimmed.hasPrefix(".") ? tr("A name cannot begin or end with a period.") : ""
    }
    func destination(folder: String, name: String) -> String? {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.hasPrefix("."), !trimmed.contains("/"), !trimmed.contains("\\") else { return nil }
        var filename = trimmed
        if !isFolder {
            // The ending of an attachment says what it is, and stays.
            let file = entry?.kind == .attachment ? entry?.name : nil, kind = file.map { ($0 as NSString).pathExtension } ?? "md"
            if !trimmed.lowercased().hasSuffix("." + kind.lowercased()) { filename += "." + kind }
        }
        let path = folder.isEmpty ? filename : folder + "/" + filename
        return path == entry?.path ? nil : path
    }
}
