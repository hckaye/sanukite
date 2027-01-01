import Foundation

/// Hands shared content from the share sheet to the app. The share extension runs without the
/// Vault, so it only stores what it received. The app turns that into a note when it is open.
enum SharedInbox {
    static let group = "group.app.sanukite"
    /// As much as a note can have attached. The raw picture of an iPhone is larger than 20 MiB.
    static let fileLimit = 50 * 1024 * 1024

    struct Item {
        let folder: URL
        let text: String
        let files: [URL]
        var refused: [Refused] = []
    }
    /// A picture, a link or a text that the other app did not hand over, or that is too large.
    struct Refused: Codable { let name, reason: String }

    /// Nil in a build that was signed without the app group.
    private static var home: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
            .appendingPathComponent("Shared", isDirectory: true)
    }
    static var available: Bool { home != nil }

    /// A folder that `waiting` does not list before `finish` gives it its name.
    static func begin() throws -> URL {
        guard let home else { throw CocoaError(.fileNoSuchFile) }
        let folder = home.appendingPathComponent(".new-" + UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }
    static func finish(_ folder: URL, text: String, refused: [Refused] = []) throws {
        try Data(text.utf8).write(to: folder.appendingPathComponent(".text"))
        if !refused.isEmpty { try JSONEncoder().encode(refused).write(to: folder.appendingPathComponent(".refused")) }
        let name = String(format: "%013.0f-", Date().timeIntervalSince1970 * 1000) + UUID().uuidString
        try FileManager.default.moveItem(at: folder, to: folder.deletingLastPathComponent().appendingPathComponent(name))
    }
    /// Oldest first.
    static func waiting() -> [Item] {
        guard let home, let folders = try? FileManager.default.contentsOfDirectory(
            at: home, includingPropertiesForKeys: nil, options: .skipsHiddenFiles) else { return [] }
        return folders.sorted { $0.lastPathComponent < $1.lastPathComponent }.map { folder in
            let text = (try? Data(contentsOf: folder.appendingPathComponent(".text"))).map { String(decoding: $0, as: UTF8.self) }
            let refused = (try? Data(contentsOf: folder.appendingPathComponent(".refused")))
                .flatMap { try? JSONDecoder().decode([Refused].self, from: $0) }
            let files = (try? FileManager.default.contentsOfDirectory(
                at: folder, includingPropertiesForKeys: nil, options: .skipsHiddenFiles)) ?? []
            return Item(folder: folder, text: text ?? "", files: files.sorted { $0.lastPathComponent < $1.lastPathComponent },
                        refused: refused ?? [])
        }
    }
    static func remove(_ item: Item) { try? FileManager.default.removeItem(at: item.folder) }

    /// The body of a note for a shared page or text.
    static func body(title: String?, address: URL?, text: String?) -> String {
        let words = (text ?? "").replacingOccurrences(of: "\r\n", with: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let heading = (title ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard let address, !address.isFileURL else {
            return heading.isEmpty || words.hasPrefix(heading) ? words : words.isEmpty ? heading : heading + "\n\n" + words
        }
        let label = (heading.isEmpty && !words.contains("\n") && words != address.absoluteString ? words : heading)
            .replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "[", with: "\\[")
            .replacingOccurrences(of: "]", with: "\\]")
        let link = label.isEmpty ? address.absoluteString : "[" + label + "](<" + address.absoluteString + ">)"
        let rest = words == address.absoluteString || words == heading || heading.isEmpty && !words.contains("\n") ? "" : words
        return rest.isEmpty ? link : link + "\n\n" + rest
    }
}
