import Accessibility
import SwiftUI

/// Something that happened and asks for nothing. It leaves by itself.
struct News: Identifiable {
    let id = UUID()
    let text: String
    let undo: (@MainActor () -> Void)?
}

/// Hands a message to the screen reader, which does not look at the line where it appears.
@MainActor func announce(_ text: String) {
    AccessibilityNotification.Announcement(text).post()
}

extension Desk {
    func inform(_ text: String, undo: (@MainActor () -> Void)? = nil) {
        let item = News(text: text, undo: undo)
        news = item
        newsHeld = false
        announce(text)
        // Who hears the message needs longer to reach its button.
        #if os(iOS)
        let listening = UIAccessibility.isVoiceOverRunning
        #else
        let listening = NSWorkspace.shared.isVoiceOverEnabled
        #endif
        guard undo == nil || !listening else { return }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(undo == nil ? 8 : 12))
            while self?.newsHeld == true { try? await Task.sleep(for: .seconds(1)) }
            if self?.news?.id == item.id { self?.news = nil }
        }
    }
    /// Tells what was done, with a button that takes it back.
    func offerUndo(_ text: String, _ body: @escaping @MainActor () async throws -> Void) {
        let root = core.root
        inform(text) { [weak self] in
            guard let self, self.core.root == root else { return }
            self.transition(body)
        }
    }
}

/// The line that says what happened: a problem until someone closes it, news for some seconds.
struct Notices: View {
    @ObservedObject var desk: Desk
    var body: some View {
        if !desk.problem.isEmpty { Notice(desk: desk) }
        if let news = desk.news {
            HStack(spacing: 10) {
                Image(systemName: "info.circle").foregroundStyle(.secondary).accessibilityHidden(true)
                Text(news.text).font(.callout)
                Spacer()
                if let undo = news.undo {
                    Button(tr("Undo")) {
                        desk.news = nil
                        undo()
                    }.disabled(desk.busy)
                }
                Button { desk.news = nil } label: {
                    Image(systemName: "xmark").frame(minWidth: 28, minHeight: 28).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("Dismiss This Message"))
            }
            .padding(.horizontal).padding(.vertical, 8)
            .background(Color.secondary.opacity(0.12))
            .onHover { desk.newsHeld = $0 }
        }
    }
}

struct Notice: View {
    @ObservedObject var desk: Desk
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle").accessibilityHidden(true)
            Text(desk.problem).font(.callout)
            Spacer()
            if desk.core.selectedFolder && desk.dirty {
                Button(tr("Save a Local Copy")) { desk.saveLocally() }
            }
            Button(tr("Close")) { desk.problem = "" }
        }.padding().background(Color.orange.opacity(0.12))
    }
}
