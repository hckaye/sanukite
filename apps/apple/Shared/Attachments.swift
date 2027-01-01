import SwiftUI
import UniformTypeIdentifiers
#if os(iOS)
import PhotosUI
#endif

/// How a person gives a file to the note.
enum AttachWay: Equatable { case file, photos, camera }

/// A file or a picture that becomes an attachment.
enum AttachmentSource {
    /// A temporary file lies in a folder of its own, which goes away with it.
    case file(URL, temporary: Bool = false)
    /// A picture without a name, such as one of the clipboard or the camera.
    case picture(() async throws -> Data?)
    /// What another app offered and did not hand over.
    case refused(name: String, reason: String)

    static let largest = 50 * 1024 * 1024
    /// The core draws no larger picture in a note.
    static let shown = 24 * 1024 * 1024
    var title: String {
        switch self {
        case .file(let file, _): return file.lastPathComponent
        case .picture: return tr("a picture")
        case .refused(let name, _): return name
        }
    }
    /// The name and the content in the form that the core takes.
    func read(now: Date = Date()) async throws -> (name: String, base64: String) {
        switch self {
        case .file(let file, let temporary):
            let access = file.startAccessingSecurityScopedResource()
            defer {
                if access { file.stopAccessingSecurityScopedResource() }
                if temporary { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
            }
            let name = file.lastPathComponent
            guard !name.lowercased().hasSuffix(".md") else {
                throw Failure(tr("Copy a note into the folder of the vault to open it here."))
            }
            guard (try? file.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory != true else {
                throw Failure(tr("Folders cannot be attached."))
            }
            let handle = try FileHandle(forReadingFrom: file)
            defer { try? handle.close() }
            guard let bytes = try handle.read(upToCount: Self.largest + 1), bytes.count <= Self.largest else {
                throw Failure(tr("Files must be 50 MiB or smaller."))
            }
            return (name, bytes.base64EncodedString())
        case .picture(let load):
            guard let raw = try await load() else { throw Failure(tr("Could not read the picture.")) }
            let (data, kind) = try Self.readable(raw)
            guard data.count <= Self.largest else { throw Failure(tr("Files must be 50 MiB or smaller.")) }
            let clock = DateFormatter()
            clock.locale = Locale(identifier: "en_US_POSIX")
            clock.dateFormat = "yyyy-MM-dd HHmmss"
            return (tr("Picture {0}", clock.string(from: now)) + "." + kind, data.base64EncodedString())
        case .refused(_, let reason): throw Failure(reason)
        }
    }
    /// The content of a picture and its ending. A form that no other client reads, such as TIFF, becomes PNG of the
    /// same size. HEIC stays as it is.
    private static func readable(_ raw: Data) throws -> (data: Data, kind: String) {
        if let kind = Self.kind(of: raw) { return (raw, kind) }
        guard let png = PdfFile.png(raw, within: shown) else { throw Failure(tr("Could not read the picture.")) }
        return (png, "png")
    }
    /// The same for a picture that another app shared. It keeps its name, and gets the ending of its content.
    static func shared(_ file: URL) throws -> (name: String, base64: String) {
        let raw = try Data(contentsOf: file), ending = file.pathExtension.lowercased()
        // A drawing has no content that tells its form.
        if ending == "svg" { return (file.lastPathComponent, raw.base64EncodedString()) }
        let (data, kind) = try readable(raw)
        return (file.deletingPathExtension().lastPathComponent + "." + kind, data.base64EncodedString())
    }
    /// The ending for the content of a picture that every client can show.
    static func kind(of data: Data) -> String? {
        let head = [UInt8](data.prefix(12))
        func has(_ text: String, at start: Int = 0) -> Bool {
            head.count >= start + text.utf8.count && Array(head[start..<(start + text.utf8.count)]) == Array(text.utf8)
        }
        if head.starts(with: [0x89, 0x50, 0x4E, 0x47]) { return "png" }
        if head.starts(with: [0xFF, 0xD8, 0xFF]) { return "jpg" }
        if has("GIF8") { return "gif" }
        if has("RIFF") && has("WEBP", at: 8) { return "webp" }
        if has("ftyp", at: 4) { return has("avif", at: 8) ? "avif" : has("he", at: 8) || has("mif1", at: 8) ? "heic" : nil }
        return nil
    }

    #if os(macOS)
    /// Files or a picture without words, which would otherwise come into the note as text.
    static func from(_ board: NSPasteboard) -> [AttachmentSource] {
        let files = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        if !files.isEmpty { return files.map { .file($0) } }
        guard board.availableType(from: [.string]) == nil,
              let picture = board.data(forType: .png) ?? board.data(forType: .tiff) else { return [] }
        return [.picture { picture }]
    }
    static let pasteTypes: [NSPasteboard.PasteboardType] = [.fileURL, .png, .tiff]
    /// The same without reading any of it, since a drag asks at every step.
    static func offered(by board: NSPasteboard) -> Bool {
        board.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            || (board.availableType(from: [.string]) == nil && board.availableType(from: [.png, .tiff]) != nil)
    }
    #else
    static let pictureTypes: [UTType] = [.heic, .png, .jpeg, .gif, .webP]
    /// The pictures of the clipboard, or nothing where it has words.
    @MainActor static func fromClipboard() -> [AttachmentSource] {
        let board = UIPasteboard.general
        guard board.hasImages, !board.hasStrings else { return [] }
        for type in pictureTypes {
            if let found = board.data(forPasteboardType: type.identifier, inItemSet: nil), !found.isEmpty {
                return found.map { data in .picture { data } }
            }
        }
        return (board.images ?? []).map { image in .picture { image.pngData() } }
    }
    /// Copies what another app lets go over the note. The loading has to begin before the drop ends.
    @MainActor static func load(_ providers: [NSItemProvider], then: @escaping @MainActor ([AttachmentSource]) -> Void) {
        let group = DispatchGroup(), found = Loaded()
        for (index, provider) in providers.enumerated() {
            let types = provider.registeredTypeIdentifiers
            // The address of a folder would pass for a file.
            if types.contains(where: { UTType($0)?.conforms(to: .directory) == true }) {
                found.files[index] = .refused(name: provider.suggestedName ?? tr("Folder"), reason: tr("Folders cannot be attached."))
                continue
            }
            guard let type = types.first(where: { UTType($0)?.conforms(to: .image) == true })
                ?? types.first(where: { UTType($0)?.conforms(to: .data) == true }) else { continue }
            let name = provider.suggestedName ?? tr("File")
            group.enter()
            provider.loadFileRepresentation(forTypeIdentifier: type) { file, error in
                let copy = file.flatMap(keep), reason = error?.localizedDescription ?? tr("Operation failed.")
                DispatchQueue.main.async {
                    found.files[index] = copy.map { AttachmentSource.file($0, temporary: true) }
                        ?? AttachmentSource.refused(name: name, reason: reason)
                    group.leave()
                }
            }
        }
        group.notify(queue: .main) {
            Task { @MainActor in then(found.files.sorted { $0.key < $1.key }.map { $0.value }) }
        }
    }
    private final class Loaded { var files: [Int: AttachmentSource] = [:] }
    /// The system takes its file away as soon as it was handed over.
    private static func keep(_ file: URL) -> URL? {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let target = folder.appendingPathComponent(file.lastPathComponent)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: file, to: target)
            return target
        } catch { return nil }
    }
    #endif
}

extension Desk {
    /// Copies each into the folder for attachments and shows it at the caret, or where it was dropped. One that is
    /// refused does not keep the others back.
    func attach(_ sources: [AttachmentSource], at place: Int? = nil) {
        guard !sources.isEmpty, mode != .read else { return }
        takeWord()
        let before = source
        transition {
            defer { self.progress = nil }
            var links: [String] = [], refused: [String] = []
            for source in sources {
                self.progress = tr("Attaching {0}…", source.title)
                do { links.append(try await self.store(source)) }
                catch is CancellationError { throw CancellationError() }
                catch { refused.append(tr("“{0}” could not be attached. {1}", source.title, error.localizedDescription)) }
            }
            // The text takes no insertion while the desk is busy, and nothing is left to wait for.
            self.busy = false
            let text = links.joined(separator: "\n")
            if let place, !text.isEmpty {
                // The save before this can have brought lines of another device.
                let there = min(TextMove(from: before, to: self.source)?.place(place) ?? place, self.source.utf16.count)
                self.insertLinks(text, at: NSRange(location: there, length: 0))
            } else if !text.isEmpty {
                self.insertLinks(text)
                #if os(iOS)
                self.editor?.focus()
                #endif
            }
            self.refreshLibrary(index: false)
            if !text.isEmpty { self.panel = nil }
            self.tellRefused(refused)
        }
    }
    /// Says which files could not be attached, and why.
    func tellRefused(_ refused: [String], untilSeen: Bool = false) {
        guard !refused.isEmpty else { return }
        // More than three lines would cover the page.
        inform(refused.prefix(3).joined(separator: "\n") + (refused.count > 3 ? "\n…" : ""), untilSeen: untilSeen)
    }
    private func store(_ source: AttachmentSource) async throws -> String {
        #if os(macOS)
        // A file that is in the vault already is only linked.
        if case .file(let file, _) = source {
            let root = core.root.resolvingSymlinksInPath().path + "/", path = file.resolvingSymlinksInPath().path
            if path.hasPrefix(root) {
                let entry = VaultEntry(path: String(path.dropFirst(root.count)), kind: path.lowercased().hasSuffix(".md") ? .note : .attachment)
                if let link = entry.link { return link }
            }
        }
        #endif
        let file = try await Task.detached(priority: .userInitiated) { try await source.read() }.value
        let result = try await core.get(Attachment.self, "attach",
            ["path": attachmentPath(file.name), "base64": file.base64, "number": true])
        return "![[" + result.path + "]]"
    }
    func chooseAttachment(_ way: AttachWay) {
        takeWord()
        guard editable, !composing, panel == nil else { return }
        attachWay = way
    }
}

/// The ways to attach something, as items of a menu.
struct AttachItems: View {
    let desk: Desk
    var body: some View {
        #if os(iOS)
        Button { desk.chooseAttachment(.photos) } label: { Label(tr("Add Photo…"), systemImage: "photo.on.rectangle") }
        if UIImagePickerController.isSourceTypeAvailable(.camera) {
            Button { desk.chooseAttachment(.camera) } label: { Label(tr("Take a Photo…"), systemImage: "camera") }
        }
        #endif
        Button { desk.chooseAttachment(.file) } label: { Label(tr("Attach File…"), systemImage: "paperclip") }
    }
}

/// The panels of the system for files, photos and the camera, over the note.
struct AttachPanels: ViewModifier {
    @ObservedObject var desk: Desk
    #if os(iOS)
    @State private var photos: [PhotosPickerItem] = []
    #endif

    private func shown(_ way: AttachWay) -> Binding<Bool> {
        Binding(get: { desk.attachWay == way }, set: { if !$0 && desk.attachWay == way { desk.attachWay = nil } })
    }
    func body(content: Content) -> some View {
        content
            .fileImporter(isPresented: shown(.file), allowedContentTypes: [.data], allowsMultipleSelection: true) { result in
                switch result {
                case .success(let files): desk.attach(files.map { .file($0) })
                case .failure(let error): desk.problem = error.localizedDescription
                }
            }
            #if os(iOS)
            .photosPicker(isPresented: shown(.photos), selection: $photos, maxSelectionCount: 20, matching: .images,
                          preferredItemEncoding: .current)
            .onChange(of: photos) { _, items in
                guard !items.isEmpty else { return }
                photos = []
                desk.attach(items.map { item in .picture { try await item.loadTransferable(type: Data.self) } })
            }
            .fullScreenCover(isPresented: shown(.camera)) {
                Camera { photo in
                    desk.attachWay = nil
                    if let photo { desk.attach([.picture { photo.jpegData(compressionQuality: 0.9) }]) }
                }
                .ignoresSafeArea()
            }
            #endif
    }
}

#if os(iOS)
private struct Camera: UIViewControllerRepresentable {
    let done: (UIImage?) -> Void
    func makeCoordinator() -> Coordinator { Coordinator(done) }
    func makeUIViewController(context: Context) -> UIImagePickerController {
        let controller = UIImagePickerController()
        controller.sourceType = .camera
        controller.delegate = context.coordinator
        return controller
    }
    func updateUIViewController(_ controller: UIImagePickerController, context: Context) {}
    @MainActor final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        private let done: (UIImage?) -> Void
        init(_ done: @escaping (UIImage?) -> Void) { self.done = done }
        func imagePickerController(_ picker: UIImagePickerController,
                                   didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            done(info[.originalImage] as? UIImage)
        }
        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { done(nil) }
    }
}
#endif
