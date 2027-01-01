import SwiftUI
import CoreTransferable
import UniformTypeIdentifiers

struct VaultDrag: Codable, Transferable {
    private static let contentType = UTType(exportedAs: "app.sanukite.vault-entry", conformingTo: .data)
    let session: UUID
    let path: String

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(for: Self.self, contentType: contentType).visibility(.ownProcess)
    }

    @MainActor static var available: Bool {
        #if os(iOS)
        UIDevice.current.userInterfaceIdiom == .pad
        #else
        true
        #endif
    }

    @MainActor static func source(_ items: [Self], in desk: Desk) -> VaultEntry? {
        guard items.count == 1, let item = items.first, item.session == desk.syncID,
              desk.ready, !desk.busy, !desk.composing else { return nil }
        if let source = desk.treeRows.first(where: { $0.path == item.path }) {
            return source.kind == .source || source.kind == .hidden ? nil : source
        }
        if desk.hits.contains(where: { $0.path == item.path }) { return VaultEntry(path: item.path, kind: .note) }
        return nil
    }
}

extension Markdown {
    /// Where something goes that was let go at a place of live preview: not between signs that the page hides, nor
    /// before those that begin a line, and not into a link or the properties.
    func opening(at place: Int, in text: NSString) -> Int {
        if let properties, NSMaxRange(properties) < text.length, NSLocationInRange(place, properties) || place == NSMaxRange(properties) {
            return NSMaxRange(properties) + 1
        }
        let line = text.lineRange(for: NSRange(location: place, length: 0)), near = spans(around: place), edge = besideLink(place)
        // A link can begin or end on another line.
        guard edge >= line.location, edge <= NSMaxRange(line) else { return edge }
        let signs = near.filter { ["hidden", "bullet", "number", "task", "link"].contains($0.kind) && $0.end <= NSMaxRange(line) && $0.start >= line.location }
        var place = edge, words = line.location
        // A link comes before its own signs.
        for sign in signs.sorted(by: { ($0.start, -$0.end) < ($1.start, -$1.end) }) {
            let source = text.substring(with: NSRange(location: sign.start, length: sign.end - sign.start))
            let begins = sign.kind == "hidden" ? source.contains { "#>".contains($0) } : sign.kind != "link"
            let gap = sign.start > words ? text.substring(with: NSRange(location: words, length: sign.start - words)) : ""
            if begins, gap.allSatisfy(\.isWhitespace) {
                guard sign.end > words else { continue }
                words = sign.end
                if words < text.length, text.character(at: words) == 32 { words += 1 }
            } else if sign.start < place, place < sign.end {
                place = place - sign.start < sign.end - place ? sign.start : sign.end
            }
        }
        if let name = entities.first(where: { $0.start < place && place < $0.end }) {
            place = place - name.start < name.end - place ? name.start : name.end
        }
        return max(place, words)
    }
    /// The nearer edge of the link or picture around a place, or the place itself outside of one.
    func besideLink(_ place: Int) -> Int {
        let around = spans(around: place).filter { $0.kind == "link" && $0.start < place && place < $0.end }
        // A picture can be the words of a link.
        guard let link = around.min(by: { $0.start < $1.start }) else { return place }
        return place - link.start < link.end - place ? link.start : link.end
    }
    private static let written = try? NSRegularExpression(pattern: #"!?\[\[[^\[\]\n]++\]\]|"#
        + #"!?\[(?:[^\[\]\n]++|!?\[[^\[\]\n]*+\](?:\([^()\n]*+\))?)*+\]\((?:[^()\n]++|\([^()\n]*+\))*+\)|https?://[^\s<>]++"#)
    /// The same by the letters alone, for a text that is too new for its looks.
    static func besideLink(_ place: Int, in text: NSString) -> Int {
        let line = text.lineRange(for: NSRange(location: place, length: 0)), start = max(line.location, place - 2000)
        let near = NSRange(location: start, length: min(NSMaxRange(line), place + 2000) - start)
        guard let link = written?.matches(in: text as String, range: near).map(\.range)
            .first(where: { $0.location < place && place < NSMaxRange($0) }) else { return place }
        return place - link.location < NSMaxRange(link) - place ? link.location : NSMaxRange(link)
    }
}

struct LinkDrop: ViewModifier {
    let desk: Desk
    @State private var targeted = false

    func body(content: Content) -> some View {
        if VaultDrag.available {
            content
                .overlay {
                    if targeted && desk.editable {
                        Rectangle().strokeBorder(Color.jade, lineWidth: 2).allowsHitTesting(false)
                    }
                }
                .dropDestination(for: VaultDrag.self) { items, point in
                    desk.takeWord()
                    guard let source = VaultDrag.source(items, in: desk), let link = source.link,
                          desk.editable, desk.panel == nil,
                          let editor = desk.editor as? Editor.Coordinator, let view = editor.view else { return false }
                    #if os(macOS)
                    guard let scroll = view.enclosingScrollView else { return false }
                    let y = scroll.isFlipped ? point.y : scroll.bounds.height - point.y
                    let location = view.convert(CGPoint(x: point.x, y: y), from: scroll)
                    #else
                    let location = CGPoint(x: point.x + view.bounds.minX, y: point.y + view.bounds.minY)
                    #endif
                    guard let offset = editor.opening(at: location), offset >= 0, offset <= desk.source.utf16.count else { return false }
                    let edit = NoteEdit(range: NSRange(location: offset, length: 0), replacement: link,
                                        selection: NSRange(location: offset + link.utf16.count, length: 0))
                    editor.focus()
                    return editor.replace(edit)
                } isTargeted: { targeted = $0 }
        } else {
            content
        }
    }
}

struct FolderDrop: ViewModifier {
    let desk: Desk
    let folder: String
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .background(targeted ? Color.jade.opacity(0.22) : .clear, in: RoundedRectangle(cornerRadius: 5))
            .dropDestination(for: VaultDrag.self) { items, _ in
                guard let source = VaultDrag.source(items, in: desk), source.parent != folder,
                      source.kind != .source,
                      folder.isEmpty || desk.tree.destinations(for: source).contains(folder) else { return false }
                let move = FileAction.move(source)
                guard let path = move.destination(folder: folder, name: source.name) else { return false }
                desk.apply(move, to: path)
                return true
            } isTargeted: { targeted = $0 }
    }
}

extension View {
    @MainActor @ViewBuilder
    func vaultDrag(_ entry: VaultEntry, in desk: Desk) -> some View {
        if VaultDrag.available {
            let row = self.padding(.horizontal, 5)
                #if os(iOS)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                #else
                .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
                #endif
                .contentShape(Rectangle())
            let drag = VaultDrag(session: desk.syncID, path: entry.path)
            switch entry.kind {
            case .folder: row.draggable(drag).listRowInsets(EdgeInsets()).modifier(FolderDrop(desk: desk, folder: entry.path))
            case .note, .attachment: row.draggable(drag).listRowInsets(EdgeInsets())
            case .source, .hidden: row.listRowInsets(EdgeInsets())
            }
        } else {
            self
        }
    }
}
