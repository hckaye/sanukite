import Foundation

/// Tells the paths of files that changed, from the folder on. Nil stands for more than the system could name.
typealias FolderNews = @MainActor (_ paths: [String]?) -> Void

private extension String {
    /// The system names the same place with this step before it and without it.
    var withoutPrivate: String { hasPrefix("/private/") ? String(dropFirst(8)) : self }
}

/// The path of a file from a folder on, or nil for one outside of it and for one that no list shows.
func pathInFolder(_ file: String, _ folder: String) -> String? {
    let root = folder.withoutPrivate + "/", path = file.withoutPrivate
    guard path.hasPrefix(root), path.count > root.count else { return nil }
    let inside = String(path.dropFirst(root.count))
    return inside.split(separator: "/").contains { $0.hasPrefix(".") } ? nil : inside
}

#if os(macOS)
import CoreServices

/// Hears what other programs do in a folder and in all that are in it. The system collects it for a moment, and leaves
/// out what this program does itself.
final class FolderWatch {
    private let root: String
    private let tell: FolderNews
    private var stream: FSEventStreamRef?

    init(_ folder: URL, tell: @escaping FolderNews) {
        root = folder.resolvingSymlinksInPath().path
        self.tell = tell
        var context = FSEventStreamContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
                                           retain: nil, release: nil, copyDescription: nil)
        let wishes = kFSEventStreamCreateFlagUseCFTypes | kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagIgnoreSelf
        let made = FSEventStreamCreate(nil, { _, info, count, paths, flags, _ in
            guard let info else { return }
            let watch = Unmanaged<FolderWatch>.fromOpaque(info).takeUnretainedValue()
            let files = unsafeBitCast(paths, to: NSArray.self) as? [String]
            let lost = (0..<count).contains { flags[$0] & FSEventStreamEventFlags(kFSEventStreamEventFlagMustScanSubDirs) != 0 }
            watch.hear(lost ? nil : files)
        }, &context, [root] as CFArray, FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 0.3, FSEventStreamCreateFlags(wishes))
        guard let made else { return }
        FSEventStreamSetDispatchQueue(made, DispatchQueue.main)
        FSEventStreamStart(made)
        stream = made
    }
    private func hear(_ files: [String]?) {
        let folder = root, tell = tell, names = files?.compactMap { pathInFolder($0, folder) }
        if names?.isEmpty == true { return }
        Task { @MainActor in tell(names) }
    }
    func stop() {
        guard let stream else { return }
        FSEventStreamStop(stream)
        FSEventStreamInvalidate(stream)
        FSEventStreamRelease(stream)
        self.stream = nil
    }
    deinit { stop() }
}
#else
/// Hears what other apps do in a folder of the Files app. It has to be stopped, and before the app leaves the screen.
final class FolderWatch: NSObject, NSFilePresenter {
    let presentedItemURL: URL?
    let presentedItemOperationQueue = OperationQueue()
    private let root: String
    private let tell: FolderNews
    private let access: Bool
    private var listens = true

    init(_ folder: URL, tell: @escaping FolderNews) {
        presentedItemURL = folder
        root = folder.path
        self.tell = tell
        access = folder.startAccessingSecurityScopedResource()
        super.init()
        presentedItemOperationQueue.maxConcurrentOperationCount = 1
        NSFileCoordinator.addFilePresenter(self)
    }
    private func hear(_ files: [URL]?) {
        let folder = root, tell = tell, names = files?.compactMap { pathInFolder($0.path, folder) }
        if names?.isEmpty == true { return }
        Task { @MainActor in tell(names) }
    }
    // Without the message for the folder itself, which comes with every save of this app too.
    func presentedSubitemDidChange(at url: URL) { hear([url]) }
    func presentedSubitemDidAppear(at url: URL) { hear([url]) }
    func presentedSubitem(at oldURL: URL, didMoveTo newURL: URL) { hear([oldURL, newURL]) }
    func accommodatePresentedSubitemDeletion(at url: URL, completionHandler: @escaping (Error?) -> Void) {
        completionHandler(nil)
        hear([url])
    }
    func stop() {
        guard listens else { return }
        listens = false
        NSFileCoordinator.removeFilePresenter(self)
        if access { presentedItemURL?.stopAccessingSecurityScopedResource() }
    }
}
#endif

/// What one window did to the files of a vault, for the others that show it. The system tells nobody about it where
/// this app alone has the folder, and leaves it out of what it tells on a Mac.
struct VaultNews: Sendable {
    let root: String
    let owner: ObjectIdentifier?
    /// Nil for more than a few.
    var files: [String]?
    /// A note, a file or a folder that has another path now.
    var moved: (from: String, to: String)?

    /// Nil for what changes nothing that a window shows.
    init?(_ operation: String, _ fields: [String: Any], _ answer: Any, in core: Core) {
        let path = fields["path"] as? String, found = answer as? [String: Any]
        switch operation {
        case "save", "saveMerged", "saveNew", "sourceSave", "duplicate", "attach", "restoreMissing", "restoreFolder", "dailyNote", "approve", "undo":
            // A new note without a version is a draft, and has no file yet.
            guard (found?["version"] as? String) != "", let name = (found?["path"] as? String) ?? path else { return nil }
            files = [name]
        case "delete", "createFolder", "deleteFolder":
            guard let path else { return nil }
            files = [path]
        case "rename", "moveFolder", "undoMove":
            guard let path, let next = fields["to"] as? String else { return nil }
            // The links in these notes went along.
            let changed = found?["updated"] as? [[String: Any]] ?? []
            files = [path, next] + changed.compactMap { $0["path"] as? String }
            // Which notes got their links back is not said.
            if operation == "undoMove" { files = nil }
            moved = (path, next)
        case "sync":
            guard let received = found?["received"] as? Int, received > 0 else { return nil }
        case "resolveConflict", "keepAllConflicts", "setBookmark": break
        default: return nil
        }
        root = core.root.standardizedFileURL.path
        owner = core.owner
    }
}

extension Desk {
    /// Hands the news to the other windows of the vault.
    static func hear(_ news: VaultNews) {
        for desk in windows.allObjects
        where desk.ready && ObjectIdentifier(desk) != news.owner && desk.core.root.standardizedFileURL.path == news.root {
            if let move = news.moved { desk.relocate(move.from, to: move.to) }
            desk.folderChanged(news.files)
        }
    }
    /// Notices what other programs do in the folder of the vault, as long as the task lives.
    func listen() async {
        #if os(iOS)
        // The other vaults lie inside the app, where nobody else comes.
        guard core.selectedFolder else { return }
        #endif
        let watch = FolderWatch(core.root) { [weak self] paths in self?.folderChanged(paths) }
        while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
        watch.stop()
    }
}
