import SwiftUI
import WebKit
#if os(iOS)
import UIKit
#else
import AppKit
#endif

// HTML pages of the Vault and their source files. A page is drawn without scripts until the
// person allows this version to run them: see PageScripts.swift. The source is edited in a
// native view.

struct HtmlPage: Decodable {
    struct File: Decodable {
        let path, type: String
        let size: Int64
    }
    let session, entry, start, shim: String
    let files: [File]
    let missing, blocked: [String]
    let scripts, canGrant: Bool
    var granted: Bool
    // The core names the files of a page from the folder of the page.
    var folder: String {
        entry.range(of: "/", options: .backwards).map { String(entry[..<$0.upperBound]) } ?? ""
    }
    var sources: [String] { files.filter { Source.types.contains($0.type) }.map { folder + $0.path } }
}
struct PageAsset: Decodable { let type, base64, policy, features: String }
private struct PageStatus: Decodable { let current, granted: Bool }

enum Source {
    static let types: Set<String> = ["html", "htm", "css", "js", "mjs", "json"]
    static let scheme = "sanukite-app"
    static func isPage(_ path: String) -> Bool {
        ["html", "htm"].contains(Markdown.attachmentType(path) ?? "")
    }
    // Source files a link may mean: a path from the Vault root, from the folder of the note, or a file name.
    static func targets(_ link: String, note: String, all: [String]) -> [String] {
        var name = String(link.prefix(while: { $0 != "|" && $0 != "#" })).trimmingCharacters(in: .whitespaces)
        while name.hasPrefix("/") { name.removeFirst() }
        guard types.contains(Markdown.attachmentType(name) ?? "") else { return [] }
        // The core reports a Markdown link as "./" and the exact path from the Vault root.
        if name.hasPrefix("./") {
            name.removeFirst(2)
            return all.contains(name) ? [name] : []
        }
        let folder = note.range(of: "/", options: .backwards).map { String(note[..<$0.upperBound]) } ?? ""
        if all.contains(name) { return [name] }
        if all.contains(folder + name) { return [folder + name] }
        return all.filter { $0.hasSuffix("/" + name) }
    }
    // The address of a file of a page inside one display. Every segment of the path is escaped.
    static func address(host: String, path: String) -> URL? {
        URL(string: scheme + "://" + host + "/" + escaped(path))
    }
    static func escaped(_ path: String) -> String {
        var allowed = CharacterSet.alphanumerics
        allowed.insert(charactersIn: "-._~")
        return path.split(separator: "/", omittingEmptySubsequences: false)
            .map { $0.addingPercentEncoding(withAllowedCharacters: allowed) ?? "" }.joined(separator: "/")
    }
    // Who a suggestion is from. The core names the version of an app by its contents.
    static func author(_ source: String) -> String {
        guard source.hasPrefix("app/"), let end = source.range(of: "/", options: .backwards),
              end.lowerBound > source.index(source.startIndex, offsetBy: 3) else { return source }
        return tr("HTML App") + " · " + String(source[..<end.lowerBound].dropFirst(4))
    }
    // Every display gets an origin of its own.
    static func host() -> String {
        (0..<12).map { _ in String(format: "%02x", UInt8.random(in: .min ... .max)) }.joined()
    }
}

/// Source that was not saved when the app went out of sight, where the system can end it without a word.
struct KeptSource: Codable {
    let vault, path: String
    /// The file that the changes were made in.
    let version, base: String
    let text: String

    static let file = Core.base.appendingPathComponent("Unsaved Source.json")
    static func all() -> [KeptSource] {
        (try? Data(contentsOf: file)).flatMap { try? JSONDecoder().decode([KeptSource].self, from: $0) } ?? []
    }
    private static func write(_ items: [KeptSource]) {
        guard !items.isEmpty else {
            try? FileManager.default.removeItem(at: file)
            return
        }
        try? FileManager.default.createDirectory(at: Core.base, withIntermediateDirectories: true)
        try? JSONEncoder().encode(items).write(to: file, options: .atomic)
    }
    func keep() {
        // A vault that never opens again leaves no more than a few behind.
        let others = Self.all().filter { $0.vault != vault || $0.path != path }
        Self.write(Array(others.suffix(19)) + [self])
    }
    static func forget(_ path: String, in vault: String) {
        write(all().filter { $0.vault != vault || $0.path != path })
    }
}

extension Core {
    /// Names the vault in what the app keeps for itself. iOS can move the folder of the app.
    var key: String { selectedFolder ? root.path : root.lastPathComponent }
}

extension Desk {
    /// Keeps unsaved source until it is saved or discarded.
    func keepSource() {
        guard panel == .app, sourceDirty, let file = sourceFile, let vault = sourceVault else { return }
        KeptSource(vault: vault.key, path: file.path, version: file.version, base: file.text, text: sourceText).keep()
        sourceKept = true
    }
    private func forgetSource() {
        guard sourceKept, let file = sourceFile, let vault = sourceVault else { return }
        sourceKept = false
        KeptSource.forget(file.path, in: vault.key)
    }
    /// Shows a file that was just read, with the changes of an earlier run that were not saved.
    private func beginSource(_ file: Note) {
        load(file)
        guard let vault = sourceVault else { return }
        // The window that wrote them can still be open.
        let elsewhere = Desk.windows.allObjects.contains { other in
            other !== self && other.sourceDirty && other.sourceFile?.path == file.path && other.sourceVault?.key == vault.key
        }
        guard !elsewhere, let kept = KeptSource.all().first(where: { $0.vault == vault.key && $0.path == file.path }) else { return }
        sourceKept = true
        guard kept.text != file.text else {
            forgetSource()
            return
        }
        // With the version that they were made in, a save never writes over what came into the file since.
        sourceFile = Note(path: file.path, text: kept.base, version: kept.version)
        sourceText = kept.text
        sourceDirty = true
        sourceShown = true
        sourceNotice = tr("Your unsaved changes from last time are here.")
            + (kept.version == file.version ? "" : "\n" + tr("The file was also edited elsewhere."))
    }

    var showsSource: Bool { sourceShown || pageEntry == nil }

    func listSources() {
        let current = core
        perform {
            let all = try await current.get([String].self, "sourceList")
            guard self.core.root == current.root else { return }
            self.sources = all
            self.panel = .sources
        }
    }
    func openSource(_ path: String) {
        let current = core
        perform { try await self.showSource(path, in: current) }
    }
    func showSource(_ path: String, in current: Core) async throws {
        let entry = Source.isPage(path) ? path : nil
        let file = try await current.get(Note.self, "sourceRead", ["path": path])
        var opened: HtmlPage?
        var failure = ""
        if let entry {
            // A page that cannot be displayed still opens as source, where it can be repaired.
            do { opened = try await current.get(HtmlPage.self, "appOpen", ["path": entry]) }
            catch { failure = error.localizedDescription }
        }
        guard core.root == current.root else {
            if let opened { try? await current.run("appClose", ["session": opened.session]) }
            return
        }
        endSource()
        sourceVault = current
        pageEntry = entry
        page = opened
        pageError = failure
        sourceShown = entry == nil
        beginSource(file)
        panel = .app
        displayPage(run: opened?.granted == true)
    }
    // Every display starts a new web view with an origin of its own, so nothing of a stopped page
    // stays behind. Scripts run only where this version already has the permission.
    func displayPage(run: Bool) {
        pageDisplay = UUID()
        endRun()
        if run { startRun() }
    }
    var pageRuns: Bool { pageRun.running }
    private func load(_ file: Note) {
        sourceFile = file
        sourceText = file.text
        sourceDirty = false
        sourceKept = false
        sourceLoad += 1
    }
    // Forgets the page and the source of a closed panel. The core drops its copy of the files.
    func endSource() {
        if let shown = page, let vault = sourceVault {
            Task { try? await vault.run("appClose", ["session": shown.session]) }
        }
        page = nil
        displayPage(run: false)
        // What lay over the page goes with its panel.
        pageRun = PageRun()
        pageRest = PageRest()
        pageEntry = nil
        pageError = ""
        sourceFile = nil
        sourceText = ""
        sourceDirty = false
        sourceKept = false
        sourceShown = false
        sourceNotice = ""
        sourceLeaving = false
        sourceNext = nil
        sourceVault = nil
    }
    func closePanel() { leaveSource { self.panel = nil } }
    // Runs the action at once, or after the person saved or discarded the unsaved source.
    func leaveSource(_ next: @escaping @MainActor () -> Void) {
        guard panel == .app, sourceDirty else { next(); return }
        sourceNext = next
        sourceLeaving = true
    }
    func settleSource(save: Bool) {
        guard let next = sourceNext else { return }
        sourceNext = nil
        if save { saveSource(then: next) }
        else if let file = sourceFile {
            forgetSource()
            load(file)
            next()
        }
    }
    func showPage(_ shown: Bool) {
        if shown {
            leaveSource {
                self.sourceShown = false
                self.checkSource()
            }
        } else { sourceShown = true }
    }
    func editSource(_ path: String) {
        guard let vault = sourceVault, path != sourceFile?.path else { return }
        leaveSource {
            self.perform {
                let file = try await vault.get(Note.self, "sourceRead", ["path": path])
                guard self.panel == .app, self.sourceVault?.root == vault.root else { return }
                self.sourceNotice = ""
                self.beginSource(file)
            }
        }
    }
    // Saves the source as typed. The page is read again, so the display shows the saved version.
    func saveSource(then next: (@MainActor () -> Void)? = nil) {
        // A repeated command would send the version that the save in flight replaces.
        guard !sourceSaving, let file = sourceFile, let vault = sourceVault else { return }
        let text = sourceText, entry = pageEntry
        sourceSaving = true
        perform {
            defer { self.sourceSaving = false }
            var saved = file
            if text != file.text {
                saved = try await vault.get(Note.self, "sourceSave",
                    ["path": file.path, "version": file.version, "text": text])
            }
            guard self.panel == .app, self.sourceFile?.path == file.path,
                  self.sourceFile?.version == file.version else { return }
            self.sourceFile = saved
            self.sourceDirty = self.sourceText != text
            self.sourceNotice = ""
            if !self.sourceDirty { self.forgetSource() } else if self.sourceKept { self.keepSource() }
            if let entry { await self.reopen(entry, in: vault) }
            next?()
        }
    }
    private func reopen(_ entry: String, in vault: Core) async {
        if let shown = page {
            page = nil
            displayPage(run: false)
            try? await vault.run("appClose", ["session": shown.session])
        }
        var opened: HtmlPage?
        var failure = ""
        do { opened = try await vault.get(HtmlPage.self, "appOpen", ["path": entry]) }
        catch { failure = error.localizedDescription }
        guard panel == .app, pageEntry == entry, page == nil, sourceVault?.root == vault.root else {
            if let opened { try? await vault.run("appClose", ["session": opened.session]) }
            return
        }
        page = opened
        pageError = failure
        displayPage(run: opened?.granted == true)
    }
    // Files change under an open panel through sync or another app.
    func checkSource() {
        guard panel == .app, let file = sourceFile, let vault = sourceVault else { return }
        let entry = pageEntry, shown = page
        perform {
            if let entry {
                var status: PageStatus?
                if let shown { status = try? await vault.get(PageStatus.self, "appStatus", ["session": shown.session]) }
                guard self.panel == .app, self.pageEntry == entry, self.page?.session == shown?.session else { return }
                if status?.current != true {
                    let ran = self.pageRuns
                    await self.reopen(entry, in: vault)
                    if ran { self.sourceNotice = tr("Scripts stopped because the app changed.") }
                    else if shown != nil { self.sourceNotice = tr("Reloaded after an external change.") }
                } else if self.pageRuns, status?.granted != true {
                    // The permission was taken back in another window.
                    self.page?.granted = false
                    self.displayPage(run: false)
                }
            }
            let latest = try await vault.get(Note.self, "sourceRead", ["path": file.path])
            guard self.panel == .app, self.sourceFile?.path == file.path,
                  self.sourceFile?.version == file.version, latest.version != file.version else { return }
            if self.sourceDirty {
                self.sourceNotice = tr("The file was also edited elsewhere.")
            } else { self.load(latest) }
        }
    }
    func pageFailed(_ session: String, _ reason: String) {
        guard let shown = page, shown.session == session else { return }
        // Nobody saw the page, and it did nothing wrong: iOS takes the memory of apps out of sight.
        if pageRest.place != .here {
            pageRest.lost = pageRuns
            if pageRest.place == .back { restorePage() }
            return
        }
        if pageRuns {
            displayPage(run: false)
            sourceNotice = tr("The page stopped responding and reloaded without scripts.")
            return
        }
        page = nil
        sourceNotice = ""
        pageError = reason
        if let vault = sourceVault { Task { try? await vault.run("appClose", ["session": session]) } }
    }
}

struct SourceList: View {
    @ObservedObject var desk: Desk
    var body: some View {
        List {
            Section {
                ForEach(desk.sources, id: \.self) { path in
                    Button(path) { desk.openSource(path) }
                }
            }
        }
        .overlay { if desk.sources.isEmpty { EmptyLine(tr("No HTML apps or source files.")) } }
    }
}

struct HtmlApp: View {
    @ObservedObject var desk: Desk
    var body: some View {
        let source = desk.showsSource
        VStack(spacing: 0) {
            bar(source).padding(.horizontal).padding(.vertical, 6)
            if source, let page = desk.page, page.sources.count > 1 {
                Picker(tr("File"), selection: Binding(get: { desk.sourceFile?.path ?? "" },
                                                    set: { desk.editSource($0) })) {
                    ForEach(page.sources, id: \.self) { path in
                        Text(String(path.dropFirst(page.folder.count))).tag(path)
                    }
                }
                .pickerStyle(.menu).padding(.horizontal)
            }
            if !desk.sourceNotice.isEmpty {
                Text(desk.sourceNotice).font(.footnote).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal).padding(.vertical, 4)
            }
            Divider()
            ZStack {
                // The editor stays in place behind the page, so its selection, scroll position and
                // undo history survive a look at the display.
                SourceEditor(desk: desk, active: source).opacity(source ? 1 : 0)
                    .allowsHitTesting(source).accessibilityHidden(!source)
                // A running page keeps its state behind the source.
                if !source || desk.pageRuns {
                    if desk.pageRun.starting {
                        ProgressView(tr("Loading…")).frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if let page = desk.page, let vault = desk.sourceVault {
                        PageView(desk: desk, page: page, vault: vault, run: desk.pageRuns, shown: !source)
                            .id(desk.pageDisplay)
                            #if os(iOS)
                            // WebKit itself keeps the text clear of the edges and of the keyboard.
                            .ignoresSafeArea(.container, edges: [.horizontal, .bottom])
                            #endif
                            .opacity(source ? 0 : 1).allowsHitTesting(!source).accessibilityHidden(source)
                    } else {
                        VStack(spacing: 12) {
                            Text(desk.pageError.isEmpty ? tr("Cannot display this page.") : desk.pageError)
                            Button(tr("Reload")) { desk.checkSource() }
                            Button(tr("Open Source")) { desk.showPage(false) }
                        }
                        .padding().frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            }
            if !source, let page = desk.page {
                let skipped = page.missing.count + page.blocked.count
                if skipped > 0 {
                    Text(tr("Skipped resources: {0}", skipped))
                        .font(.footnote).foregroundStyle(.muted).padding(.horizontal).padding(.vertical, 5)
                }
            }
        }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .modifier(PageCare(desk: desk))
        .confirmationDialog(tr("Save changes to “{0}”?", desk.sourceFile?.path ?? ""),
                            isPresented: $desk.sourceLeaving, titleVisibility: .visible) {
            Button(tr("Save")) { desk.settleSource(save: true) }
            Button(tr("Discard"), role: .destructive) { desk.settleSource(save: false) }
            Button(tr("Cancel"), role: .cancel) { desk.sourceNext = nil }
        }
    }
    #if os(iOS)
    /// The buttons go below the name where both do not fit, and large letters make them scroll.
    private func bar(_ source: Bool) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                name(source)
                buttons(source)
            }
            VStack(alignment: .leading, spacing: 8) {
                name(source)
                HStack(spacing: 8) { buttons(source) }
            }
            VStack(alignment: .leading, spacing: 8) {
                name(source)
                ScrollView(.horizontal) { HStack(spacing: 8) { buttons(source) } }
            }
        }
        .buttonStyle(.bordered).lineLimit(1)
    }
    #else
    private func bar(_ source: Bool) -> some View {
        HStack(spacing: 12) {
            name(source)
            buttons(source)
        }
    }
    #endif
    private func name(_ source: Bool) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text((source ? desk.sourceFile?.path : desk.pageEntry) ?? "")
                .font(.subheadline).lineLimit(1).truncationMode(.middle)
            Text(state(source)).font(.caption).foregroundStyle(.muted).lineLimit(3)
        }
        .frame(idealWidth: 160, maxWidth: .infinity, alignment: .leading)
    }
    @ViewBuilder private func buttons(_ source: Bool) -> some View {
        if !source { PageButtons(desk: desk) }
        if source { Button(tr("Save")) { desk.saveSource() }.disabled(!desk.sourceDirty) }
        if desk.pageEntry != nil { Button(source ? tr("View") : tr("Source")) { desk.showPage(source) } }
    }
    private func state(_ source: Bool) -> String {
        if source { return desk.sourceDirty ? tr("Unsaved") : tr("Source") }
        guard let page = desk.page else { return tr("Unavailable") }
        guard page.scripts else { return tr("Static page") }
        return page.canGrant ? desk.runState : tr("Scripts disabled")
    }
}

// A web view that only draws. Scripts are off in the engine, the data store keeps nothing, a
// content rule list blocks every load that is not a file of this page, and the files come from
// the copy the core holds. Where scripts may run, PageScripts.swift turns them on.
struct PageView {
    let desk: Desk
    let page: HtmlPage
    let vault: Core
    let run: Bool
    let shown: Bool
    static let rules = (id: "sanukite-static-page", text: """
    [{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
     {"trigger":{"url-filter":"^sanukite-app://"},"action":{"type":"ignore-previous-rules"}},
     {"trigger":{"url-filter":"^data:"},"action":{"type":"ignore-previous-rules"}}]
    """)

    @MainActor func makeCoordinator() -> Handler {
        let session = page.session, vault = self.vault, still = !run
        return Handler(host: Source.host(), fetch: { path in
            try? await vault.get(PageAsset.self, "appAsset", ["session": session, "path": path, "static": still])
        }, failed: { [weak desk = self.desk] reason in desk?.pageFailed(session, reason) })
    }
    @MainActor func make(_ handler: Handler) -> WKWebView {
        let start = Source.address(host: handler.host, path: page.start)
        let view = run ? makeRunning(handler, start: start) : PageView.web(handler, start: start)
        #if os(iOS)
        view.accessibilityLabel = page.entry
        #else
        view.setAccessibilityLabel(page.entry)
        #endif
        return view
    }
    @MainActor static func web(_ handler: Handler, start: URL?, rules: (id: String, text: String) = PageView.rules,
                               prepare: @MainActor (WKWebViewConfiguration) -> Void = { _ in }) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.setURLSchemeHandler(handler, forURLScheme: Source.scheme)
        #if os(iOS)
        configuration.dataDetectorTypes = []
        configuration.allowsInlineMediaPlayback = true
        configuration.allowsPictureInPictureMediaPlayback = false
        // Two fingers enlarge every page, also one that forbids it.
        configuration.ignoresViewportScaleLimits = true
        #endif
        prepare(configuration)
        let view = PageWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = handler
        view.uiDelegate = handler
        view.allowsBackForwardNavigationGestures = false
        #if os(iOS)
        // WebKit then asks the handler for the menu of a long press, and there is none. Without
        // the previews it would show a menu of its own that leads out of the page.
        view.allowsLinkPreview = true
        #else
        view.allowsLinkPreview = false
        #endif
        // The page loads only after the rules that keep it off the network are in place.
        WKContentRuleListStore.default().compileContentRuleList(
            forIdentifier: rules.id, encodedContentRuleList: rules.text) { [weak view] list, _ in
            Task { @MainActor in
                guard let view, !handler.closed else { return }
                guard let list, let start else {
                    handler.failed(tr("Page blocked. Network isolation is unavailable."))
                    return
                }
                view.configuration.userContentController.add(list)
                view.load(URLRequest(url: start))
            }
        }
        return view
    }
    // The page can neither load nor say anything from here on, and its process ends with the view.
    @MainActor static func dismantle(_ view: WKWebView, _ handler: Handler) {
        handler.closed = true
        view.stopLoading()
        view.navigationDelegate = nil
        view.uiDelegate = nil
        view.configuration.userContentController.removeAllUserScripts()
        view.configuration.userContentController.removeAllScriptMessageHandlers()
    }

    @MainActor final class Handler: NSObject, WKURLSchemeHandler, WKNavigationDelegate, WKUIDelegate {
        let host: String
        let fetch: @MainActor (String) async -> PageAsset?
        let failed: @MainActor (String) -> Void
        var committed: (@MainActor () -> Void)?
        var closed = false
        // WebKit raises an exception when a stopped task receives an answer.
        private var live = Set<ObjectIdentifier>()
        init(host: String, fetch: @escaping @MainActor (String) async -> PageAsset?,
             failed: @escaping @MainActor (String) -> Void) {
            self.host = host
            self.fetch = fetch
            self.failed = failed
        }
        private func local(_ url: URL?) -> Bool {
            url?.scheme == Source.scheme && url?.host == host && url?.port == nil
        }
        // The only source of bytes for a page: a file of the copy on display, or a failure.
        func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
            let id = ObjectIdentifier(task)
            live.insert(id)
            let request = task.request
            Task { @MainActor in
                var asset: PageAsset?
                if let url = request.url, (request.httpMethod ?? "GET") == "GET", self.local(url), !self.closed {
                    let path = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath ?? ""
                    asset = await self.fetch(path)
                }
                guard self.live.remove(id) != nil else { return }
                guard let url = request.url, let asset, let body = Data(base64Encoded: asset.base64),
                      let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: [
                        "Content-Type": asset.type, "Content-Length": String(body.count),
                        "Content-Security-Policy": asset.policy, "Permissions-Policy": asset.features,
                        "X-Content-Type-Options": "nosniff", "Referrer-Policy": "no-referrer",
                        "Cache-Control": "no-store"])
                else {
                    task.didFailWithError(URLError(.fileDoesNotExist))
                    return
                }
                task.didReceive(response)
                task.didReceive(body)
                task.didFinish()
            }
        }
        func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {
            live.remove(ObjectIdentifier(task))
        }
        // A link leads to another file of this page or nowhere. No frame, window or download starts.
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            local(action.request.url) && action.targetFrame?.isMainFrame == true
                && !action.shouldPerformDownload ? .allow : .cancel
        }
        func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse) async -> WKNavigationResponsePolicy {
            local(response.response.url) && response.canShowMIMEType ? .allow : .cancel
        }
        func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) { committed?() }
        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            failed(tr("The page stopped responding."))
        }

        // No second window, no camera and no microphone.
        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }
        func webView(_ webView: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
                     initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType) async -> WKPermissionDecision { .deny }
        #if os(iOS)
        // What a Mac does not have, or refuses by itself: the sensors, the menu of a long press with
        // its sharing and saving, and the choice of a photo or a file.
        func webView(_ webView: WKWebView, requestDeviceOrientationAndMotionPermissionFor origin: WKSecurityOrigin,
                     initiatedByFrame frame: WKFrameInfo,
                     decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void) {
            decisionHandler(.deny)
        }
        func webView(_ webView: WKWebView, contextMenuConfigurationForElement elementInfo: WKContextMenuElementInfo,
                     completionHandler: @escaping @MainActor @Sendable (UIContextMenuConfiguration?) -> Void) {
            completionHandler(nil)
        }
        // Before this version only the guards of PageBridge stand in the way.
        @available(iOS 18.4, *)
        func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                     initiatedByFrame frame: WKFrameInfo,
                     completionHandler: @escaping @MainActor @Sendable ([URL]?) -> Void) {
            completionHandler(nil)
        }
        #endif
    }
}

#if os(iOS)
/// The menu of a selection keeps Copy. Sharing and looking words up lead out of the page.
final class PageWebView: WKWebView {
    override func buildMenu(with builder: UIMenuBuilder) {
        super.buildMenu(with: builder)
        builder.remove(menu: .share)
        builder.remove(menu: .lookup)
    }
}

extension PageView: UIViewRepresentable {
    /// How much a page grows with the letters of the system. Pages rarely follow them by themselves.
    static func zoom(_ size: UIContentSizeCategory) -> CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: size)
        let scale = UIFontMetrics(forTextStyle: .body).scaledValue(for: 100, compatibleWith: traits) / 100
        return min(max(scale, 0.8), 2)
    }
    func makeUIView(context: Context) -> WKWebView { make(context.coordinator) }
    func updateUIView(_ view: WKWebView, context: Context) {
        // Reading the size here brings the next change of it to this place.
        _ = context.environment.dynamicTypeSize
        let zoom = PageView.zoom(UIApplication.shared.preferredContentSizeCategory)
        if view.pageZoom != zoom { view.pageZoom = zoom }
        // The keyboard goes to the source while it covers a running page.
        if !shown { view.endEditing(true) }
    }
    static func dismantleUIView(_ view: WKWebView, coordinator: Handler) { dismantle(view, coordinator) }
}

struct SourceEditor: UIViewRepresentable {
    @ObservedObject var desk: Desk
    let active: Bool
    func makeCoordinator() -> Coordinator { Coordinator(desk) }
    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.delegate = context.coordinator
        view.font = UIFont.monospacedSystemFont(ofSize: 14, weight: .regular)
        view.backgroundColor = .clear
        view.autocorrectionType = .no
        view.autocapitalizationType = .none
        view.spellCheckingType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.keyboardDismissMode = .interactive
        view.textContainerInset = UIEdgeInsets(top: 12, left: 12, bottom: 60, right: 12)
        view.accessibilityLabel = tr("Source")
        return view
    }
    func updateUIView(_ view: UITextView, context: Context) {
        if context.coordinator.loaded != desk.sourceLoad {
            context.coordinator.loaded = desk.sourceLoad
            view.text = desk.sourceText
            view.undoManager?.removeAllActions()
            view.selectedRange = NSRange(location: 0, length: 0)
            view.setContentOffset(.zero, animated: false)
        }
        if view.isEditable != active { view.isEditable = active }
        if !active && view.isFirstResponder { view.resignFirstResponder() }
    }
    @MainActor final class Coordinator: NSObject, UITextViewDelegate {
        let desk: Desk
        var loaded = -1
        init(_ desk: Desk) { self.desk = desk }
        func textViewDidChange(_ view: UITextView) {
            desk.sourceText = view.text
            if !desk.sourceDirty { desk.sourceDirty = true }
        }
    }
}
#else
/// The menu of WebKit offers downloads, new windows and sharing. A page has none of them.
final class PageWebView: WKWebView {
    override func willOpenMenu(_ menu: NSMenu, with event: NSEvent) {
        super.willOpenMenu(menu, with: event)
        menu.removeAllItems()
    }
}

extension PageView: NSViewRepresentable {
    func makeNSView(context: Context) -> WKWebView { make(context.coordinator) }
    func updateNSView(_ view: WKWebView, context: Context) {
        // The keys go to the source while it covers a running page.
        guard !shown, let focus = view.window?.firstResponder as? NSView, focus.isDescendant(of: view) else { return }
        view.window?.makeFirstResponder(nil)
    }
    static func dismantleNSView(_ view: WKWebView, coordinator: Handler) { dismantle(view, coordinator) }
}

struct SourceEditor: NSViewRepresentable {
    @ObservedObject var desk: Desk
    let active: Bool
    func makeCoordinator() -> Coordinator { Coordinator(desk) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        scroll.drawsBackground = false
        guard let view = scroll.documentView as? NSTextView else { return scroll }
        view.isRichText = false
        view.allowsUndo = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.isGrammarCheckingEnabled = false
        view.font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        view.textContainerInset = NSSize(width: 10, height: 10)
        view.drawsBackground = false
        view.setAccessibilityLabel(tr("Source"))
        view.delegate = context.coordinator
        context.coordinator.view = view
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = context.coordinator.view else { return }
        if context.coordinator.loaded != desk.sourceLoad {
            context.coordinator.loaded = desk.sourceLoad
            view.string = desk.sourceText
            view.undoManager?.removeAllActions()
            view.setSelectedRange(NSRange(location: 0, length: 0))
            view.scrollRangeToVisible(NSRange(location: 0, length: 0))
        }
        if view.isEditable != active { view.isEditable = active }
        if !active && view.window?.firstResponder === view { view.window?.makeFirstResponder(nil) }
    }
    @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
        let desk: Desk
        weak var view: NSTextView?
        var loaded = -1
        init(_ desk: Desk) { self.desk = desk }
        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            desk.sourceText = view.string
            if !desk.sourceDirty { desk.sourceDirty = true }
        }
    }
}
#endif
