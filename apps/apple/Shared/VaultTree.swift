import Foundation

struct VaultEntry: Identifiable, Equatable {
    enum Kind { case folder, note, attachment, source }
    let path: String
    let kind: Kind
    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var parent: String { (path as NSString).deletingLastPathComponent }
    var title: String { kind == .note ? String(name.dropLast(3)) : name }
    var depth: Int { path.lazy.filter { $0 == "/" }.count }
    var link: String? {
        guard path.rangeOfCharacter(from: CharacterSet(charactersIn: "#|[]\r\n")) == nil else { return nil }
        switch kind {
        case .note: return "[[./" + String(path.dropLast(3)) + "]]"
        case .attachment: return "![[" + path + "]]"
        case .source: return "[[" + path + "]]"
        case .folder: return nil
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
    }

    /// Puts a new note where the next reading of the vault will have it.
    mutating func addNote(_ path: String, sort: VaultSort = .name) {
        let entry = VaultEntry(path: path, kind: .note), around = children[entry.parent] ?? []
        guard !around.contains(entry) else { return }
        let place = around.firstIndex { other in
            switch other.kind {
            case .folder: return false
            case .source: return true
            case .note, .attachment:
                let order = entry.name.localizedStandardCompare(other.name)
                return sort == .changed || order == (sort == .name ? .orderedAscending : .orderedDescending)
            }
        }
        children[entry.parent, default: []].insert(entry, at: place ?? around.count)
    }

    func contains(_ path: String) -> Bool {
        (children[(path as NSString).deletingLastPathComponent] ?? []).contains { $0.path == path }
    }

    /// Whether something has this path already. Many systems see no difference between A and a.
    func takes(_ path: String) -> Bool {
        (children[(path as NSString).deletingLastPathComponent] ?? []).contains {
            $0.path.compare(path, options: .caseInsensitive) == .orderedSame
        }
    }

    /// Whether a note has this name, or this path without its ending.
    func hasNote(named name: String) -> Bool {
        func same(_ text: String) -> Bool { text.compare(name, options: .caseInsensitive) == .orderedSame }
        return children.values.contains { entries in
            entries.contains { $0.kind == .note && (same($0.title) || same(String($0.path.dropLast(3)))) }
        }
    }

    func destinations(for entry: VaultEntry?) -> [String] {
        guard let entry, entry.kind == .folder else { return folders }
        return folders.filter { $0 != entry.path && !$0.hasPrefix(entry.path + "/") }
    }

    func rows(collapsed: Set<String>) -> [VaultEntry] {
        var result: [VaultEntry] = []
        var queue = Array((children[""] ?? []).reversed())
        while let item = queue.popLast() {
            result.append(item)
            if item.kind == .folder, !collapsed.contains(item.path), let contents = children[item.path] {
                queue.append(contentsOf: contents.reversed())
            }
        }
        return result
    }
}

struct FolderMove: Decodable {
    let proposals: [Proposal]
    let skipped: [String]
}

struct PendingDeletion: Identifiable {
    let id = UUID()
    let entry: VaultEntry
    let version: String
    let vault: UUID
    let session: UUID
    let document: Int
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
    func destination(folder: String, name: String) -> String? {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.hasPrefix("."), !trimmed.contains("/"), !trimmed.contains("\\") else { return nil }
        let filename = isFolder || trimmed.lowercased().hasSuffix(".md") ? trimmed : trimmed + ".md"
        let path = folder.isEmpty ? filename : folder + "/" + filename
        return path == entry?.path ? nil : path
    }
}
