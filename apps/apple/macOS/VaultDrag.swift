import SwiftUI
import CoreTransferable
import UniformTypeIdentifiers

private struct VaultDrag: Codable, Transferable {
    private static let contentType = UTType(exportedAs: "app.sanukite.desktop.vault-entry", conformingTo: .data)
    let session: UUID
    let path: String

    static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(for: Self.self, contentType: contentType).visibility(.ownProcess)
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
            .background(targeted ? Color.accentColor.opacity(0.22) : .clear, in: RoundedRectangle(cornerRadius: 5))
            .dropDestination(for: VaultDrag.self) { items, _ in
                guard items.count == 1, let item = items.first, item.session == desk.syncID,
                      desk.ready, !desk.busy,
                      let source = desk.treeRows.first(where: { $0.path == item.path }),
                      source.kind == .note || source.kind == .folder, source.parent != folder,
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
        if entry.kind == .folder || entry.kind == .note {
            let row = self.padding(.horizontal, 5)
                .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
                .contentShape(Rectangle())
                .draggable(VaultDrag(session: desk.syncID, path: entry.path))
                .listRowInsets(EdgeInsets())
            if entry.kind == .folder {
                row.modifier(FolderDrop(desk: desk, folder: entry.path))
            } else {
                row
            }
        } else {
            self
        }
    }
}
