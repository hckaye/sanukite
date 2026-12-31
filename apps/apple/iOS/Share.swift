import UIKit

extension Desk {
    /// Hands the text of a note to another app.
    func shareText(_ path: String) {
        perform { self.share(try await self.text(of: path)) }
    }
    /// Hands a copy of the Markdown file to another app, which sees nothing else of the vault.
    func shareFile(_ path: String) {
        perform {
            let text = try await self.text(of: path)
            // Only the last one is kept, in a folder that no other file of the app is in.
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("share", isDirectory: true)
            try? FileManager.default.removeItem(at: folder)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let file = folder.appendingPathComponent(VaultEntry(path: path, kind: .note).name)
            try Data(text.utf8).write(to: file)
            self.share(file)
        }
    }
    /// The open note is taken with its unsaved text.
    private func text(of path: String) async throws -> String {
        editor?.capture()
        if path == note.path { return source }
        return try await core.get(Note.self, "read", ["path": path]).text
    }
    private func share(_ item: Any) {
        guard var host = (editor as? Editor.Coordinator)?.view?.window?.rootViewController else { return }
        while let next = host.presentedViewController, !next.isBeingDismissed { host = next }
        let sheet = UIActivityViewController(activityItems: [item], applicationActivities: nil)
        // An iPad shows it as a popover, which needs a place.
        if let popover = sheet.popoverPresentationController {
            popover.sourceView = host.view
            popover.sourceRect = CGRect(x: host.view.bounds.midX, y: host.view.bounds.midY, width: 1, height: 1)
            popover.permittedArrowDirections = []
        }
        host.present(sheet, animated: true)
    }
}
