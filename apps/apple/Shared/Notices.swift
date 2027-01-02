import Accessibility
import SwiftUI

/// Something that happened and asks for nothing. It leaves by itself.
struct News: Identifiable {
    let id = UUID()
    let text: String
    let undo: (@MainActor () -> Void)?
    /// Leads to the changes that wait for a decision.
    var review: (@MainActor () -> Void)?
}

/// Hands a message to the screen reader, which does not look at the line where it appears.
@MainActor func announce(_ text: String) {
    AccessibilityNotification.Announcement(AttributedString(text)).post()
}

extension Desk {
    /// Whether somebody can see what the window shows.
    private var isInFront: Bool {
        let window = (sourceEditor as? Editor.Coordinator)?.view?.window
        #if os(iOS)
        if let scene = window?.windowScene { return scene.activationState == .foregroundActive }
        return UIApplication.shared.applicationState == .active
        #else
        return NSApp.isActive && window?.isKeyWindow != false
        #endif
    }
    /// With `untilSeen`, the time of the message begins when somebody comes back to the window.
    func inform(_ text: String, undo: (@MainActor () -> Void)? = nil, review: (@MainActor () -> Void)? = nil,
                untilSeen: Bool = false) {
        let item = News(text: text, undo: undo, review: review)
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
            let time = undo == nil ? 8 : 12
            var left = time, away = false
            while left > 0 || self?.newsHeld == true {
                try? await Task.sleep(for: .seconds(1))
                guard let self, self.news?.id == item.id else { return }
                if untilSeen && !self.isInFront {
                    left = time
                    away = true
                    continue
                }
                if away { announce(text) }
                away = false
                left -= 1
            }
            if self?.news?.id == item.id { self?.news = nil }
        }
    }
    /// Tells what was done, with a button that takes it back.
    func offerUndo(_ text: String, leaving: Bool = false, untilSeen: Bool = false, review: (@MainActor () -> Void)? = nil,
                   _ body: @escaping @MainActor () async throws -> Void) {
        let root = core.root
        let undo: @MainActor () -> Void = { [weak self] in
            guard let self, self.core.root == root else { return }
            self.transition(leaving: leaving, body)
        }
        inform(text, undo: undo, review: review, untilSeen: untilSeen)
    }
}

/// The folder of the vault gives no answer.
struct Unresponsive: LocalizedError {
    var errorDescription: String? { tr("The storage location did not respond.") }
}

/// Text that could not go into its file when the note was left.
struct KeptText {
    let title, reason: String
    let inDrafts: Bool
    let root: URL
    @MainActor func tell(_ desk: Desk) {
        desk.problem = inDrafts ? tr("“{0}” could not be saved ({1}). Your text is kept under “Drafts and History”.", title, reason)
            : tr("“{0}” could not be saved ({1}). Your text is kept in the scratchpad.", title, reason)
        desk.draftsWait = inDrafts && desk.core.root == root
    }
}

#if os(macOS)
/// Quitting waits a moment for text that is not saved yet, and never longer than that.
@MainActor final class QuitDelegate: NSObject, NSApplicationDelegate {
    static let desks = NSHashTable<Desk>.weakObjects()
    private var answered = false
    private func quit(_ app: NSApplication) {
        guard !answered else { return }
        answered = true
        app.reply(toApplicationShouldTerminate: true)
    }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        for desk in Self.desks.allObjects { desk.keepSource() }
        let open = Self.desks.allObjects.filter { $0.hasUnfinishedEdits }
        guard !open.isEmpty else { return .terminateNow }
        answered = false
        Task {
            for desk in open { await desk.keepBeforeClosing() }
            self.quit(sender)
        }
        Task {
            try? await Task.sleep(for: .seconds(10))
            self.quit(sender)
        }
        return .terminateLater
    }
}
#endif

/// What goes by itself: the work that is going on, and news for some seconds. It lies over the lower edge of the page
/// and moves nothing.
struct PassingNews: View {
    @ObservedObject var desk: Desk
    var body: some View {
        VStack(spacing: 8) {
            if let progress = desk.progress {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(progress).font(.callout)
                }
                .padding(.vertical, 8).modifier(NewsCard())
            }
            if let news = desk.news {
                HStack(spacing: 10) {
                    Image(systemName: "info.circle").foregroundStyle(.muted).accessibilityHidden(true)
                    Text(news.text).font(.callout)
                    if let undo = news.undo {
                        Button(tr("Undo")) {
                            desk.news = nil
                            undo()
                            desk.refocus()
                        }.disabled(desk.busy)
                    }
                    // The news stays there, for who comes back to take the move back.
                    if let review = news.review { Button(tr("Suggested Changes")) { review() }.disabled(desk.busy) }
                    Button {
                        desk.news = nil
                        desk.refocus()
                    } label: {
                        Image(systemName: "xmark").frame(minWidth: Look.target, minHeight: Look.target).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(tr("Dismiss This Message"))
                }
                .modifier(NewsCard())
                .onHover { desk.newsHeld = $0 }
            }
        }
        .padding(12)
    }
}

private struct NewsCard: ViewModifier {
    func body(content: Content) -> some View {
        content.padding(.horizontal, 14).padding(.vertical, 4)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
            .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(Color.muted.opacity(0.4)) }
            .shadow(color: .black.opacity(0.16), radius: 8, y: 3)
    }
}

/// A problem, until someone closes it.
struct Notice: View {
    @ObservedObject var desk: Desk
    var body: some View {
        // The buttons go below the words where both do not fit.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                words.frame(idealWidth: 280, maxWidth: .infinity, alignment: .leading)
                buttons
            }
            VStack(alignment: .leading, spacing: 8) {
                words.frame(idealWidth: 100, maxWidth: .infinity, alignment: .leading)
                HStack(spacing: 16) { buttons }
            }
            VStack(alignment: .leading, spacing: 10) {
                words
                buttons
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding().background(Color.orange.opacity(0.12))
    }
    private var words: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "exclamationmark.triangle").accessibilityHidden(true)
            Text(desk.problem).font(.callout)
        }
    }
    @ViewBuilder private var buttons: some View {
        if desk.saveFailed && desk.dirty {
            if !desk.note.version.isEmpty { Button(tr("Compare…")) { desk.history() } }
            Button(tr("Save as Another Note")) { desk.recover(desk.source) }
            if desk.core.selectedFolder { Button(tr("Save a Local Copy")) { desk.saveLocally() } }
        } else if desk.draftsWait {
            Button(tr("Review")) {
                desk.problem = ""
                desk.history()
            }
        } else if desk.folderWaits {
            Button(tr("Reconnect Folder")) { desk.reconnect() }.disabled(desk.busy)
            Button(tr("Open Another Folder…")) { desk.present(.vault) }.disabled(desk.busy)
        }
        Button(tr("Close")) {
            desk.problem = ""
            desk.refocus()
        }
    }
}
