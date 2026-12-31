import Foundation

/// One message of a page whose scripts run, or nothing when any part of it is not as it must be.
/// The core checks the session, the permission, the code and the note after this.
struct PageMessage {
    struct Sender {
        let mainFrame: Bool
        let scheme, host: String
        let port: Int
    }
    static let limit = 3_000_000
    private static let calls: [String: Set<String>] = [
        "pickNote": [], "readNote": ["id"], "proposeEdit": ["id", "version", "text"]
    ]
    let seq: Double
    let call: String
    let fields: [String: String]
    /// What the core gets: the texts that were checked, and nothing else that the page sent.
    var request: [String: Any] {
        var all: [String: Any] = ["call": call]
        for (name, text) in fields { all[name] = text }
        return all
    }

    init?(_ body: Any, from sender: Sender, host: String) {
        guard sender.mainFrame, sender.scheme == Source.scheme, !host.isEmpty, sender.host == host, sender.port == 0,
              let values = body as? [String: Any],
              // A truth value is a number as well for Objective-C.
              let number = values["seq"] as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(),
              number.doubleValue.isFinite,
              let call = values["call"] as? String, let names = Self.calls[call],
              Set(values.keys) == names.union(["seq", "call"]) else { return nil }
        var fields: [String: String] = [:]
        var size = 0
        for name in names {
            guard let text = values[name] as? String else { return nil }
            size += text.utf8.count
            guard size <= Self.limit else { return nil }
            // JavaScript allows half a character, and JSON does not.
            fields[name] = String(decoding: text.utf8, as: UTF8.self)
        }
        seq = number.doubleValue
        self.call = call
        self.fields = fields
    }
}

// The scripts of a page run on the Mac. Phones and tablets get the same with this condition,
// once their stores allow it: the core has a switch of its own for them.
#if os(macOS)
import AppKit
import Network
import SwiftUI
import WebKit

/// The run of the page on display. It starts anew with every display.
struct PageRun {
    var starting = false
    var running = false
    /// This process could not see that the web view reaches nothing outside the page.
    var leaky = false
    /// A suggestion was left undecided, so later ones wait without a window of their own.
    var quiet = false
    var sheet: PageSheet? {
        didSet { if sheet == nil, let last = oldValue { closing = last } }
    }
    /// The sheet on its way out. The next one waits until it is gone.
    var closing: PageSheet?
    var next: PageSheet?
    var pick: PagePick?
    var free: Bool { sheet == nil && next == nil }
    /// Suggestions whose outcome the page has not heard.
    var waiting: [String] = []
}

/// What lies over the page. One at a time.
enum PageSheet: Identifiable {
    case grant, changes, pick(PagePick), review(Proposal)
    var id: String {
        switch self {
        case .grant: return "grant"
        case .changes: return "changes"
        case .pick: return "pick"
        case .review(let proposal): return proposal.id
        }
    }
}

/// The question which note a page may read. It has one answer.
@MainActor final class PagePick {
    let notes: [String]
    private var waiting: CheckedContinuation<String?, Never>?
    init(notes: [String], _ waiting: CheckedContinuation<String?, Never>) {
        self.notes = notes
        self.waiting = waiting
    }
    func settle(_ path: String?) {
        waiting?.resume(returning: path)
        waiting = nil
    }
}

private struct PageGrant: Decodable { let granted: Bool }
private struct PageNote: Decodable { let id, name: String }
private struct PageAnswer: Decodable {
    let reply: [String: String]
    let proposal: Proposal?
}

extension Desk {
    /// The state of the page for the line above it, where scripts may run.
    var runState: String {
        if pageRun.running { return tr("Running") }
        if pageRun.starting { return tr("Loading…") }
        if pageRun.leaky { return tr("Scripts disabled. WebKit could not block network access.") }
        return tr("Scripts stopped")
    }

    /// Only from displayPage, which gives every display a web view of its own.
    func endRun() {
        pageBridge?.closed = true
        pageBridge = nil
        pageRun.pick?.settle(nil)
        let closing = pageRun.sheet ?? pageRun.closing
        pageRun = PageRun()
        pageRun.closing = closing
    }
    func startRun() {
        guard let shown = page, shown.scripts, shown.canGrant, shown.granted, let vault = sourceVault else { return }
        let display = pageDisplay
        pageRun.starting = true
        perform {
            defer { if self.pageDisplay == display { self.pageRun.starting = false } }
            // The policy that this page gets now. Without the permission it lets no script run.
            let served = try? await vault.get(PageAsset.self, "appAsset",
                ["session": shown.session, "path": Source.escaped(shown.start)])
            guard self.pageDisplay == display else { return }
            guard let rules = served else { throw Failure(tr("Cannot display this page.")) }
            let isolated = await PageProbe.isolated(rules)
            guard self.pageDisplay == display else { return }
            self.pageRun.leaky = !isolated
            self.pageRun.running = isolated
        }
    }

    func runPage() {
        guard let shown = page, shown.scripts, shown.canGrant,
              !pageRun.running, !pageRun.starting, !pageRun.leaky else { return }
        if shown.granted { displayPage(run: true) } else { showPageSheet(.grant) }
    }
    /// Only the button of the native sheet records that this Mac may run this version.
    func grantPage() {
        guard case .grant? = pageRun.sheet, let shown = page, let vault = sourceVault else { return }
        let display = pageDisplay
        pageRun.sheet = nil
        perform {
            let answer = try await vault.get(PageGrant.self, "appGrant", ["session": shown.session])
            guard self.pageDisplay == display, self.page?.session == shown.session else { return }
            self.page?.granted = answer.granted
            self.displayPage(run: answer.granted)
        }
    }
    func showPageSheet(_ sheet: PageSheet) {
        guard pageRun.free else { return }
        if pageRun.closing == nil { pageRun.sheet = sheet } else { pageRun.next = sheet }
    }
    func pageSheetClosed() {
        guard pageRun.sheet == nil else { return }
        let closed = pageRun.closing, next = pageRun.next
        pageRun.closing = nil
        pageRun.next = nil
        if case .pick? = next {} else {
            pageRun.pick?.settle(nil)
            pageRun.pick = nil
        }
        if case .review? = closed { notifyPage(reviewed: true) } else { notifyPage() }
        if let next { showPageSheet(next) }
    }
    func stopPage() { displayPage(run: false) }
    func revokePage() {
        guard let shown = page, shown.granted, let vault = sourceVault else { return }
        displayPage(run: false)
        perform {
            try await vault.run("appRevoke", ["path": shown.entry])
            if self.page?.session == shown.session { self.page?.granted = false }
            self.inform(tr("Permission revoked. Pending suggestions from this app were discarded."))
            self.countWaiting()
        }
    }

    /// Answers a checked message of the display that sent it. Nothing goes back to an earlier one.
    fileprivate func answerPage(_ message: PageMessage, display: UUID) async throws -> [String: Any]? {
        guard pageRun.running, pageDisplay == display, let shown = page,
              let vault = sourceVault, vault.root == core.root else { return nil }
        if message.call == "pickNote" {
            guard let note = try await pickNote() else { throw Failure(tr("No note selected.")) }
            return ["id": note.id, "name": note.name]
        }
        let answer = try await vault.get(PageAnswer.self, "appMessage",
            ["session": shown.session, "message": message.request])
        guard pageRun.running, pageDisplay == display else { return nil }
        if let proposal = answer.proposal { proposed(proposal) }
        return answer.reply
    }
    /// The note that a page may read is chosen here, in a native list, and nowhere else.
    private func pickNote() async throws -> PageNote? {
        func free() -> Bool { pageRun.running && pageRun.free && !sourceShown }
        guard free(), let shown = page, let vault = sourceVault else { return nil }
        let display = pageDisplay
        let notes = try await vault.get([String].self, "list")
        guard pageDisplay == display, free() else { return nil }
        let chosen: String? = await withCheckedContinuation { waiting in
            let pick = PagePick(notes: notes, waiting)
            pageRun.pick?.settle(nil)
            pageRun.pick = pick
            showPageSheet(.pick(pick))
        }
        guard let path = chosen, pageDisplay == display, pageRun.running else { return nil }
        return try await vault.get(PageNote.self, "appPick", ["session": shown.session, "path": path])
    }
    func choosePageNote(_ path: String) {
        pageRun.pick?.settle(path)
        pageRun.pick = nil
        pageRun.sheet = nil
    }
    func sharePageNote() {
        let display = pageDisplay
        perform {
            guard let note = try await self.pickNote(), self.pageDisplay == display else { return }
            self.pageBridge?.post(["event": "note", "id": note.id, "name": note.name])
        }
    }

    /// A page asked for a change. Nothing is written before the review that every suggestion gets.
    private func proposed(_ proposal: Proposal) {
        pageRun.waiting.append(proposal.id)
        countWaiting()
        guard !pageRun.quiet, pageRun.free, !sourceShown, !busy, !composing else {
            inform(tr("New suggested changes"))
            return
        }
        showPageSheet(.review(proposal))
    }
    /// Tells the page what became of its suggestions, wherever they were decided.
    func notifyPage(reviewed: Bool = false) {
        guard pageRun.running, !pageRun.waiting.isEmpty, let vault = sourceVault else { return }
        let display = pageDisplay
        perform {
            let pending = Set(try await vault.get([Proposal].self, "proposals").map(\.id))
            let applied = try await vault.get([Proposal].self, "appliedProposals")
            guard self.pageDisplay == display else { return }
            for id in self.pageRun.waiting where !pending.contains(id) {
                var event: [String: Any] = ["event": "rejected", "proposalId": id]
                if let done = applied.first(where: { $0.id == id }) {
                    let saved = try await vault.get(Note.self, "read", ["path": done.path])
                    event = ["event": "saved", "proposalId": id, "version": saved.version]
                }
                guard self.pageDisplay == display, self.pageRun.running else { return }
                // Another look at the same time may have told it already.
                guard let place = self.pageRun.waiting.firstIndex(of: id) else { continue }
                self.pageRun.waiting.remove(at: place)
                self.pageBridge?.post(event)
            }
            if reviewed && !self.pageRun.waiting.isEmpty { self.pageRun.quiet = true }
        }
    }
    /// A running page stops soon after its code changes, whoever changed it.
    func watchPage() async {
        while !Task.isCancelled, pageRun.running {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, pageRun.running else { return }
            checkSource()
            notifyPage()
        }
    }
}

extension PageView {
    /// The web view of a page whose scripts run.
    @MainActor func makeRunning(_ handler: Handler, start: URL?) -> WKWebView {
        let display = desk.pageDisplay
        let bridge = PageBridge(host: handler.host) { [weak desk = self.desk] message in
            try await desk?.answerPage(message, display: display)
        }
        // A reply belongs to the document that asked, not to the next one in the same view.
        handler.committed = { [weak bridge] in bridge?.document += 1 }
        let view = PageView.web(handler, start: start, rules: PageBridge.rules) {
            PageBridge.arm($0, for: bridge, shim: page.shim)
        }
        bridge.view = view
        view.uiDelegate = bridge
        desk.pageBridge = bridge
        return view
    }
}

/// The only way between a running page and the app. The page sends messages and gets data.
/// It holds no native object.
@MainActor final class PageBridge: NSObject, WKScriptMessageHandler, WKUIDelegate {
    static let name = "sanukite"
    static let rules = (id: "sanukite-running-page", text: """
    [{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
     {"trigger":{"url-filter":"^sanukite-app://"},"action":{"type":"ignore-previous-rules"}},
     {"trigger":{"url-filter":"^data:"},"action":{"type":"ignore-previous-rules"}},
     {"trigger":{"url-filter":"^blob:"},"action":{"type":"ignore-previous-rules"}}]
    """)
    // WKWebView has no switch for these. The commands of the person, such as ⌘C, stay.
    private static let guards = """
    (() => {
      for (const name of ['clipboard', 'share'])
        Object.defineProperty(Navigator.prototype, name, { value: undefined });
      const run = Document.prototype.execCommand, small = String.prototype.toLowerCase, apply = Reflect.apply;
      Object.defineProperty(Document.prototype, 'execCommand', { value: function (name, shows, value) {
        const command = apply(small, `${name}`, []);
        if (command === 'copy' || command === 'cut' || command === 'paste') return false;
        return apply(run, this, [command, shows, value]);
      } });
    })();
    """

    /// Turns the scripts on, and off what a page must not have. The page that tries to get out
    /// runs with the same settings.
    static func arm(_ configuration: WKWebViewConfiguration, for receiver: WKScriptMessageHandler, shim: String) {
        // What the content rules and the policy of the page never see goes to a proxy address
        // where nothing listens: port 9 (discard) refuses connections on a normal installation.
        var proxy = ProxyConfiguration(httpCONNECTProxy: NWEndpoint.hostPort(host: "127.0.0.1", port: 9), tlsOptions: nil)
        proxy.allowFailover = false
        configuration.websiteDataStore.proxyConfigurations = [proxy]
        configuration.defaultWebpagePreferences.allowsContentJavaScript = true
        // WebRTC opens sockets of its own, past the rules and the proxy. This is the public
        // setting that takes it out of the engine, and PageProbe looks whether it is gone.
        configuration.defaultWebpagePreferences.isLockdownModeEnabled = true
        configuration.preferences.isFraudulentWebsiteWarningEnabled = false
        configuration.preferences.isElementFullscreenEnabled = false
        configuration.allowsAirPlayForMediaPlayback = false
        let content = configuration.userContentController
        content.add(receiver, name: name)
        for source in [guards, shim] where !source.isEmpty {
            content.addUserScript(WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
    }

    let host: String
    private let answer: @MainActor (PageMessage) async throws -> [String: Any]?
    weak var view: WKWebView?
    var closed = false
    var document = 0
    init(host: String, answer: @escaping @MainActor (PageMessage) async throws -> [String: Any]?) {
        self.host = host
        self.answer = answer
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        let frame = message.frameInfo, origin = frame.securityOrigin
        let sender = PageMessage.Sender(mainFrame: frame.isMainFrame, scheme: origin.protocol,
                                        host: origin.host, port: origin.port)
        guard !closed, let view, message.webView === view,
              let request = PageMessage(message.body, from: sender, host: host) else { return }
        let asked = document
        Task {
            var reply: [String: Any] = ["seq": request.seq, "ok": true]
            do {
                guard let data = try await self.answer(request) else { return }
                reply["data"] = data
            } catch {
                reply["ok"] = false
                reply["error"] = error.localizedDescription
            }
            guard asked == self.document else { return }
            self.post(reply)
        }
    }
    /// The data travels as an argument and never as a part of the script.
    func post(_ data: [String: Any]) {
        guard !closed, let view else { return }
        view.callAsyncJavaScript("window.__sanukiteReceive(data); return true", arguments: ["data": data],
                                 in: nil, in: .page) { _ in }
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }
    func webView(_ webView: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
                 initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType) async -> WKPermissionDecision { .deny }
}

/// Before the first script of a page runs, a page of this app has tried to get out of a web view
/// with the same settings, and a socket of this process has seen nothing of it.
@MainActor enum PageProbe {
    private static var known: Bool?
    private static let page = """
    <!doctype html><meta charset="utf-8"><body><script>
    (async () => {
      const out = '127.0.0.1:' + new URLSearchParams(location.search).get('tcp');
      const within = attempt => Promise.race([
        attempt.then(() => 'reached', () => 'blocked'),
        new Promise(done => setTimeout(() => done('silent'), 1200))
      ]);
      for (const rel of ['preconnect', 'prefetch']) {
        const link = document.createElement('link');
        link.rel = rel;
        link.href = 'http://' + out + '/' + rel;
        document.head.append(link);
      }
      try { navigator.sendBeacon('http://' + out + '/beacon', 'x'); } catch (_) {}
      const tried = await Promise.all([
        within(fetch('http://' + out + '/fetch')),
        within(new Promise((ok, no) => { const i = new Image(); i.onload = ok; i.onerror = no; i.src = 'http://' + out + '/image'; })),
        within(new Promise((ok, no) => { const w = new WebSocket('ws://' + out + '/socket'); w.onopen = ok; w.onerror = no; }))
      ]);
      // A frame without an address has globals of its own.
      const blank = document.createElement('iframe');
      document.body.append(blank);
      const has = w => !!w && ('RTCPeerConnection' in w || 'webkitRTCPeerConnection' in w);
      const rtc = has(window) || has(blank.contentWindow) ? 'present' : 'absent';
      window.webkit.messageHandlers.sanukite.postMessage({ probe: tried.join(','), rtc });
    })();
    </script>
    """

    static func isolated(_ rules: PageAsset) async -> Bool {
        if let known { return known }
        let found = await look(rules)
        // Without an answer nothing is known yet, and the next run asks again.
        if let found { known = found }
        return found ?? false
    }
    private static func look(_ rules: PageAsset) async -> Bool? {
        guard let trap = Trap() else { return nil }
        let served = PageAsset(type: "text/html; charset=utf-8", base64: Data(page.utf8).base64EncodedString(),
                               policy: rules.policy, features: rules.features)
        let handler = PageView.Handler(host: Source.host(), fetch: { $0 == "/probe" ? served : nil }, failed: { _ in })
        let ear = Ear()
        let start = URL(string: "\(Source.scheme)://\(handler.host)/probe?tcp=\(trap.port)")
        let view = PageView.web(handler, start: start, rules: PageBridge.rules) {
            PageBridge.arm($0, for: ear, shim: "")
        }
        defer { PageView.dismantle(view, handler) }
        for _ in 0..<200 where ear.report == nil { try? await Task.sleep(for: .milliseconds(40)) }
        guard let report = ear.report else { return nil }
        // A connection opened before the report would be here by now.
        try? await Task.sleep(for: .milliseconds(200))
        let tried = (report["probe"] ?? "").split(separator: ",")
        return trap.silent && report["rtc"] == "absent"
            && tried.count == 3 && tried.allSatisfy { $0 == "blocked" || $0 == "silent" }
    }

    @MainActor private final class Ear: NSObject, WKScriptMessageHandler {
        var report: [String: String]?
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            report = message.body as? [String: String]
        }
    }
    /// A socket of this Mac that nobody should reach.
    private final class Trap {
        let port: UInt16
        private let descriptor: Int32
        init?() {
            let made = socket(AF_INET, SOCK_STREAM, 0)
            guard made >= 0 else { return nil }
            var address = sockaddr_in()
            address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
            address.sin_family = sa_family_t(AF_INET)
            address.sin_addr.s_addr = inet_addr("127.0.0.1")
            var size = socklen_t(MemoryLayout<sockaddr_in>.size)
            let bound = withUnsafeMutablePointer(to: &address) { pointer in
                pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { place in
                    bind(made, place, size) == 0 && getsockname(made, place, &size) == 0
                }
            }
            guard bound, listen(made, 8) == 0, fcntl(made, F_SETFL, O_NONBLOCK) == 0 else {
                close(made)
                return nil
            }
            descriptor = made
            port = UInt16(bigEndian: address.sin_port)
        }
        deinit { close(descriptor) }
        var silent: Bool { accept(descriptor, nil, nil) < 0 && errno == EWOULDBLOCK }
    }
}

struct PageButtons: View {
    @ObservedObject var desk: Desk
    var body: some View {
        if let page = desk.page {
            if !desk.pageRun.waiting.isEmpty {
                Button(tr("Suggested Changes")) { desk.showPageSheet(.changes) }
            }
            if desk.pageRun.running {
                Button(tr("Choose a Note")) { desk.sharePageNote() }
                Button(tr("Stop")) { desk.stopPage() }
            } else if page.scripts, page.canGrant, !desk.pageRun.starting, !desk.pageRun.leaky {
                Button(page.granted ? tr("Resume") : tr("Run This Version…")) { desk.runPage() }
            }
            if page.granted { Button(tr("Revoke Permission")) { desk.revokePage() } }
        }
    }
}

struct PageSheetView: View {
    @ObservedObject var desk: Desk
    let sheet: PageSheet
    var body: some View {
        NavigationStack {
            content.toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(asks ? tr("Cancel") : tr("Close")) { desk.pageRun.sheet = nil }.disabled(desk.busy)
                }
            }
        }
        .frame(minWidth: 520, minHeight: 420)
    }
    private var asks: Bool {
        switch sheet {
        case .grant, .pick: return true
        case .changes, .review: return false
        }
    }
    @ViewBuilder private var content: some View {
        switch sheet {
        case .grant: if let page = desk.page { GrantSummary(desk: desk, page: page) }
        case .pick(let pick): NoteChoice(desk: desk, notes: pick.notes)
        case .changes: ProposalReview(desk: desk, single: nil)
        case .review(let proposal): ProposalReview(desk: desk, single: proposal)
        }
    }
}

/// What the person agrees to: every file whose content belongs to this version.
private struct GrantSummary: View {
    let desk: Desk
    let page: HtmlPage
    var body: some View {
        List {
            VStack(alignment: .leading, spacing: 8) {
                Text(tr("Run “{0}”", page.entry)).font(.headline)
                Text(tr("Run JavaScript in this vault?"))
                Text(tr("The app can read selected notes and suggest edits. Saving requires your approval. Network and other files are blocked. Changes to the app require new permission."))
            }
            .fixedSize(horizontal: false, vertical: true).padding(.vertical, 6)
            Section(tr("Files ({0})", page.files.count)) {
                ForEach(page.files, id: \.path) { file in
                    HStack {
                        Text(verbatim: file.path)
                        Spacer()
                        Text(verbatim: file.size.formatted() + " B").foregroundStyle(.muted)
                    }
                }
            }
            if !page.missing.isEmpty { names(tr("Missing Files"), page.missing) }
            if !page.blocked.isEmpty { names(tr("Blocked External Files"), page.blocked) }
        }
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(tr("Run This Version")) { desk.grantPage() } }
        }
    }
    private func names(_ title: String, _ all: [String]) -> some View {
        Section(title) { ForEach(Array(all.prefix(20)), id: \.self) { Text(verbatim: $0) } }
    }
}

private struct NoteChoice: View {
    @ObservedObject var desk: Desk
    let notes: [String]
    @State private var query = ""
    var body: some View {
        let matches = query.isEmpty ? notes : notes.filter { $0.localizedCaseInsensitiveContains(query) }
        VStack(alignment: .leading) {
            Text(tr("Share a Note with “{0}”", desk.pageEntry ?? "")).font(.headline).padding([.horizontal, .top])
            List(matches, id: \.self) { path in
                Button { desk.choosePageNote(path) } label: {
                    Text(verbatim: path).lineLimit(2).truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .overlay { if matches.isEmpty { Text(tr("No results")).foregroundStyle(.muted) } }
        }
        .searchable(text: $query, prompt: Text(tr("Search Notes")))
    }
}

/// The menu of WebKit offers downloads, new windows and sharing. A page has none of them.
final class PageWebView: WKWebView {
    override func willOpenMenu(_ menu: NSMenu, with event: NSEvent) {
        super.willOpenMenu(menu, with: event)
        menu.removeAllItems()
    }
}
#endif
