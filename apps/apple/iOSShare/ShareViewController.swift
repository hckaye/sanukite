import UIKit
import UniformTypeIdentifiers

/// Stores what the share sheet hands over, says so, and closes. An extension may not open the app.
@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private let message = UILabel()

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        message.font = .preferredFont(forTextStyle: .body)
        message.adjustsFontForContentSizeCategory = true
        message.numberOfLines = 0
        message.textAlignment = .center
        message.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(message)
        NSLayoutConstraint.activate([
            message.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            message.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            message.centerYAnchor.constraint(equalTo: view.centerYAnchor)
        ])
        Task { await store() }
    }

    private func store() async {
        do {
            let folder = try SharedInbox.begin()
            do { try await fill(folder) } catch {
                try? FileManager.default.removeItem(at: folder)
                throw error
            }
            message.text = NSLocalizedString("Added. Open Sanukite to continue in a new note.", comment: "")
        } catch {
            message.text = SharedInbox.available
                ? NSLocalizedString("The shared content could not be read.", comment: "")
                : NSLocalizedString("This build cannot receive shared content.", comment: "")
        }
        UIAccessibility.post(notification: .announcement, argument: message.text)
        try? await Task.sleep(for: .seconds(1.4))
        extensionContext?.completeRequest(returningItems: nil)
    }

    private func fill(_ folder: URL) async throws {
        var title: String?, address: URL?, texts: [String] = [], files = 0, refused: [SharedInbox.Refused] = []
        for case let item as NSExtensionItem in extensionContext?.inputItems ?? [] {
            title = title ?? item.attributedTitle?.string
            for provider in item.attachments ?? [] {
                // What cannot be read does not keep the rest back. The app names it.
                var name = NSLocalizedString("a picture", comment: "")
                do {
                    if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                        try await copy(provider, into: folder, number: files)
                        files += 1
                    } else if provider.canLoadObject(ofClass: URL.self) {
                        name = NSLocalizedString("a link", comment: "")
                        address = try await load(URL.self, from: provider)
                    } else if provider.canLoadObject(ofClass: String.self) {
                        name = NSLocalizedString("a text", comment: "")
                        texts.append(try await load(String.self, from: provider))
                    }
                } catch {
                    refused.append(SharedInbox.Refused(name: provider.suggestedName ?? name, reason: error.localizedDescription))
                }
            }
            if texts.isEmpty, let words = item.attributedContentText?.string { texts.append(words) }
        }
        let body = SharedInbox.body(title: title, address: address, text: texts.joined(separator: "\n\n"))
        guard !body.isEmpty || files > 0 else { throw CocoaError(.fileReadUnknown) }
        try SharedInbox.finish(folder, text: body, refused: refused)
    }

    private func load<T: _ObjectiveCBridgeable>(_ type: T.Type, from provider: NSItemProvider) async throws -> T
    where T._ObjectiveCType: NSItemProviderReading {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<T, Error>) in
            _ = provider.loadObject(ofClass: type) { value, error in
                if let value { continuation.resume(returning: value) }
                else { continuation.resume(throwing: error ?? CocoaError(.fileReadUnknown)) }
            }
        }
    }

    // The provider deletes its file when the closure returns.
    private func copy(_ provider: NSItemProvider, into folder: URL, number: Int) async throws {
        let stamp = DateFormatter()
        stamp.locale = Locale(identifier: "en_US_POSIX")
        stamp.dateFormat = "yyyy-MM-dd HHmmss"
        let name = stamp.string(from: Date()) + (number == 0 ? "" : "-\(number + 1)")
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            _ = provider.loadFileRepresentation(forTypeIdentifier: UTType.image.identifier) { url, error in
                do {
                    guard let url else { throw error ?? CocoaError(.fileReadUnknown) }
                    let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
                    guard size <= SharedInbox.fileLimit else { throw CocoaError(.fileReadTooLarge) }
                    let kind = url.pathExtension.isEmpty ? "jpg" : url.pathExtension.lowercased()
                    try FileManager.default.copyItem(at: url, to: folder.appendingPathComponent(name + "." + kind))
                    continuation.resume()
                } catch { continuation.resume(throwing: error) }
            }
        }
    }
}
