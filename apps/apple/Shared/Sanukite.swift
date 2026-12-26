import SwiftUI
import QuickLook
import UniformTypeIdentifiers
#if os(iOS)
import VisionKit
#endif

@main
struct SanukiteApp: App {
    var body: some Scene {
        WindowGroup {
            Workspace()
                #if os(macOS)
                .frame(minWidth: 760, minHeight: 480)
                #endif
        }
        .commands { WorkspaceCommands() }
    }
}

private struct DeskKey: FocusedValueKey { typealias Value = Desk }
private struct SidebarKey: FocusedValueKey { typealias Value = Binding<NavigationSplitViewVisibility> }
extension FocusedValues {
    var desk: Desk? {
        get { self[DeskKey.self] }
        set { self[DeskKey.self] = newValue }
    }
    var sidebarVisibility: Binding<NavigationSplitViewVisibility>? {
        get { self[SidebarKey.self] }
        set { self[SidebarKey.self] = newValue }
    }
}

// Menus on macOS and the hardware-keyboard shortcuts on iPad. Each window publishes
// its own Desk, so a command reaches the focused window only. The Desk is passed as
// a plain value: its frequent updates while typing must not rebuild the menus.
struct WorkspaceCommands: Commands {
    @FocusedValue(\.desk) private var desk: Desk?
    @FocusedBinding(\.sidebarVisibility) private var sidebar: NavigationSplitViewVisibility?

    var body: some Commands {
        // ⌘N creates a note, as on the other desktop clients, in place of a new window.
        CommandGroup(replacing: .newItem) {
            Group {
                Button("新規メモ") { desk?.go() }.keyboardShortcut("n")
                Button("ノートを開く") { show(.library) }.keyboardShortcut("o")
                Button("保存") {
                    if desk?.panel == .app { desk?.saveSource() } else { desk?.checkpoint() }
                }.keyboardShortcut("s")
            }.disabled(desk == nil)
        }
        CommandGroup(before: .sidebar) {
            Group {
                Button("ライブ") { desk?.switchMode(.live) }.keyboardShortcut("1")
                Button("原文") { desk?.switchMode(.source) }.keyboardShortcut("2")
                Button("閲覧") { desk?.switchMode(.read) }.keyboardShortcut("3")
            }.disabled(desk == nil)
            // iPadOS has this command and its shortcut in the menu of every split view, and
            // ends an app that adds the shortcut a second time.
            #if os(macOS)
            Button("サイドバーを切り替え") { toggleSidebar() }
                .keyboardShortcut("s", modifiers: [.control, .command]).disabled(sidebar == nil)
            #endif
            Divider()
        }
        CommandMenu("ノート") {
            Group {
                Button("戻る") { desk?.back() }.keyboardShortcut("[")
                Button("リンクを挿入") { desk?.insertSnippet("[[") }.keyboardShortcut("k")
                Button("タスクを挿入") { desk?.insertSnippet("- [ ] ") }
                    .keyboardShortcut("l", modifiers: [.command, .shift])
                Divider()
                Button("コマンド") { show(.commands) }.keyboardShortcut("p")
                Button(Panel.changes.title) { show(.changes) }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                Button("同期") { desk?.syncNow() }.keyboardShortcut("r")
            }.disabled(desk == nil)
        }
    }
    // A busy sheet disables its own buttons. A key equivalent must not replace it either.
    @MainActor private func show(_ panel: Panel) {
        guard let desk, !desk.busy else { return }
        desk.present(panel)
    }
    #if os(macOS)
    private func toggleSidebar() {
        let hidden = sidebar == NavigationSplitViewVisibility.detailOnly
        sidebar = hidden ? NavigationSplitViewVisibility.all : NavigationSplitViewVisibility.detailOnly
    }
    #endif
}

struct Workspace: View {
    @StateObject private var desk = Desk()
    @Environment(\.scenePhase) private var phase
    @State private var side: NavigationSplitViewVisibility = .automatic
    @State private var inspector = false
    #if os(macOS)
    @State private var assistant: URL?
    #else
    @StateObject private var store = Store()
    @Environment(\.horizontalSizeClass) private var size
    #endif

    private var compact: Bool {
        #if os(iOS)
        size == .compact
        #else
        false
        #endif
    }
    // A compact window has no sidebar column to toggle.
    private var sidebar: Binding<NavigationSplitViewVisibility>? { compact ? nil : $side }

    var body: some View {
        Group {
            if compact {
                NavigationStack { paper }
            } else {
                NavigationSplitView(columnVisibility: $side) {
                    VStack(alignment: .leading) {
                        Button { desk.present(.vault) } label: {
                            HStack {
                                Image(systemName: "square.stack.3d.up.fill").foregroundStyle(.teal)
                                Text(desk.core.name).font(.headline).lineLimit(1)
                                Image(systemName: "chevron.down").font(.caption)
                            }
                        }
                        .buttonStyle(.plain)
                        .padding()
                        Library(desk: desk)
                    }
                    .navigationSplitViewColumnWidth(min: 210, ideal: 265, max: 420)
                } detail: {
                    paper.inspector(isPresented: $inspector) {
                        Outline(desk: desk).inspectorColumnWidth(min: 190, ideal: 250, max: 360)
                    }
                }
            }
        }
        .tint(.teal)
        .focusedSceneValue(\.desk, desk)
        .focusedSceneValue(\.sidebarVisibility, sidebar)
        // An open panel presents the preview itself. Only the frontmost surface may present.
        .quickLookPreview(Binding(get: { desk.panel == nil ? desk.quickLook : nil },
                                  set: { if $0 == nil { desk.closeQuickLook() } }))
        .sheet(isPresented: Binding(get: { desk.panel != nil }, set: { if !$0 { desk.panel = nil } })) {
            Panels(desk: desk)
                #if os(iOS)
                .environmentObject(store)
                #else
                .frame(minWidth: desk.panel == .app ? 760 : 500, minHeight: desk.panel == .app ? 560 : 440)
                #endif
        }
        .onChange(of: phase) { _, mode in
            guard desk.ready else { return }
            if mode == .active {
                desk.checkSource()
                desk.resumeSync()
                if desk.core.selectedFolder { desk.refreshLibrary() }
            } else {
                desk.editor?.capture()
                desk.checkpoint()
            }
        }
        .task { await desk.start() }
        .task(id: phase == .active && desk.ready) {
            guard phase == .active, desk.ready else { return }
            #if os(iOS)
            await Task.yield()
            guard !Task.isCancelled else { return }
            store.start()
            #endif
            await desk.cloud.start(core: desk.core)
        }
        .task(id: phase == .active && desk.canWatch ? desk.syncID : nil) {
            if phase == .active && desk.canWatch { await desk.watch() }
        }
    }

    private var paper: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Button { desk.present(.vault) } label: {
                    Image(systemName: "square.stack.3d.up").frame(minWidth: 30, minHeight: 38)
                }.accessibilityLabel("Vault 管理")
                VStack(alignment: .leading, spacing: 3) {
                    Text(desk.note.path.isEmpty ? "Sanukite" : desk.note.path)
                        .font(.headline).lineLimit(1).truncationMode(.middle)
                    Text(desk.status).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Button(desk.connection) { desk.present(.sync) }.font(.footnote)
                Button { desk.present(.commands) } label: {
                    Image(systemName: "ellipsis.circle").frame(minWidth: 36, minHeight: 40)
                }.accessibilityLabel("コマンドを開く")
            }
            .buttonStyle(.plain)
            .padding(.horizontal, 16)
            .padding(.vertical, 7)
            Divider()
            #if os(macOS)
            VSplitView {
                Editor(desk: desk).frame(minHeight: 180)
                if assistant == desk.core.root {
                    Assistant(core: desk.core, desk: desk) { assistant = nil }
                }
            }
            .onChange(of: desk.core.root) { _, _ in assistant = nil }
            #else
            Editor(desk: desk)
            #endif
            if !desk.matching.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 14) {
                        ForEach(desk.matching, id: \.self) { item in
                            Button { desk.complete(item) } label: {
                                HStack(spacing: 5) {
                                    Text(verbatim: item.label)
                                    // The folder or the note tells same-named candidates apart.
                                    if !item.detail.isEmpty {
                                        Text(verbatim: item.detail).font(.caption).foregroundStyle(.secondary)
                                    }
                                }
                            }
                            .help(item == desk.matching.first ? item.insert + "　Tab で挿入" : item.insert)
                        }
                    }.padding(.horizontal)
                }
            }
            if !desk.problem.isEmpty && desk.panel == nil { Notice(desk: desk) }
            Divider()
            HStack {
                icon("chevron.left", "戻る") { desk.back() }
                Spacer()
                icon("magnifyingglass", "検索") { desk.present(.library) }
                Spacer()
                Button { desk.go() } label: {
                    Image(systemName: "plus").font(.headline).foregroundStyle(.white)
                        .frame(width: 42, height: 36).background(Color.teal, in: Capsule())
                }.accessibilityLabel("新規メモ")
                Spacer()
                icon("list.bullet.indent", "見出しとリンク") {
                    if compact { desk.present(.outline) } else { inspector.toggle() }
                }
                Spacer()
                #if os(macOS)
                icon("sparkles", "AI に相談") {
                    if assistant == nil { assistant = desk.core.root } else { assistant = nil }
                }
                Spacer()
                #endif
                icon("slider.horizontal.3", "Vault と設定") { desk.present(.vault) }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .buttonStyle(.plain)
            .background(.bar)
        }
        #if os(iOS)
        .toolbar {
            ToolbarItemGroup(placement: .keyboard) {
                Button("[[") { desk.editor?.insert("[[", completion: false) }.accessibilityLabel("リンク")
                Spacer()
                Button("タスク") { desk.editor?.insert("- [ ] ", completion: false) }
                Spacer()
                Button("字下げ") { desk.editor?.insert("    ", completion: false) }
                Spacer()
                Button("元に戻す") { desk.editor?.undo() }
            }
        }
        #endif
    }
    private func icon(_ image: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: image).frame(minWidth: 40, minHeight: 40) }
            .accessibilityLabel(label)
    }
}

struct Notice: View {
    @ObservedObject var desk: Desk
    var body: some View {
        HStack {
            Text(desk.problem).font(.callout)
            Spacer()
            if desk.core.selectedFolder && desk.dirty {
                Button("端末に退避") { desk.saveLocally() }
            }
            Button("閉じる") { desk.problem = "" }
        }.padding().background(Color.orange.opacity(0.12))
    }
}
struct Library: View {
    @ObservedObject var desk: Desk
    @FocusState private var focused: Bool
    private var anchor: String? {
        guard let path = desk.resultAnchor, desk.hits.contains(where: { $0.path == path }) else { return nil }
        return path
    }
    private var rangeLabel: String {
        if desk.hits.isEmpty { return desk.searching ? "検索中" : "0 件" }
        let offset = desk.searchPosition.offset
        return "\(offset + 1)–\(offset + desk.hits.count) 件"
    }
    var body: some View {
        VStack {
            HStack {
                TextField("ノート・別名・本文を検索", text: $desk.query).focused($focused)
                    .textFieldStyle(.roundedBorder)
                if desk.indexing || desk.searching { ProgressView().controlSize(.small) }
                else {
                    Button { desk.refreshLibrary() } label: { Image(systemName: "arrow.clockwise") }
                        .accessibilityLabel("一覧を更新")
                }
            }.padding(.horizontal)
            ScrollViewReader { proxy in
                List(desk.hits) { hit in
                    Button { desk.go(hit.path, fromSearch: true) } label: {
                        VStack(alignment: .leading, spacing: 5) {
                            Text(hit.path).font(.body.weight(.medium)).lineLimit(2)
                            if !hit.snippet.isEmpty { Text(hit.snippet).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .listRowBackground(desk.note.path == hit.path ? Color.teal.opacity(0.13) : Color.clear)
                }
                .id(desk.searchPosition.offset)
                .onChange(of: anchor, initial: true) { _, path in
                    if let path {
                        proxy.scrollTo(path, anchor: .center)
                        desk.resultAnchor = nil
                    }
                }
            }
            if !desk.searchPosition.term.isEmpty {
                HStack(spacing: 6) {
                    Button("前へ") { desk.previousPage() }.disabled(desk.searchPosition.pages.isEmpty)
                    Text(rangeLabel)
                        .font(.caption.monospacedDigit())
                        .lineLimit(1).minimumScaleFactor(0.75)
                        .frame(maxWidth: .infinity)
                    Button("次へ") { desk.nextPage() }.disabled(!desk.hasNextPage)
                }
                .font(.callout)
                .disabled(desk.searching || desk.busy)
                .padding(.horizontal, 12)
                .padding(.bottom, 8)
            }
        }
        .onAppear { if desk.panel == .library { focused = true } }
    }
}

struct Outline: View {
    @ObservedObject var desk: Desk
    var body: some View {
        List {
            Section("見出し") {
                ForEach(desk.structure.headings, id: \.start) { heading in
                    Button(heading.title) { desk.jump(heading.start) }
                }
            }
            if !desk.choices.isEmpty {
                Section("リンク先を選択") {
                    ForEach(desk.choices, id: \.self) { path in Button(path) { desk.chooseLink(path) } }
                }
            }
            Section("リンク") {
                ForEach(Array(Set(desk.structure.links.map(\.target))).sorted(), id: \.self) { link in
                    Button(link) { desk.resolve(link) }
                }
            }
            Section("被リンク　" + String(desk.incoming.count)) {
                ForEach(desk.incoming, id: \.self) { path in Button(path) { desk.go(path) } }
            }
        }
    }
}

/// What the file panel of the system is asked for.
enum FileChoice: Equatable { case vault(osSync: Bool), export, attachment, plugin }

struct Panels: View {
    @ObservedObject var desk: Desk
    #if os(iOS)
    @EnvironmentObject private var store: Store
    #endif
    @State private var rename = ""
    @State private var name = ""
    @State private var choosing = false
    @State private var choice = FileChoice.vault(osSync: true)
    @State private var pluginChosen: ((Result<URL, Error>) -> Void)?
    @State private var confirmDelete = false

    var body: some View {
        NavigationStack {
            VStack {
                if let panel = desk.panel {
                    content(panel).navigationTitle(panel.title)
                }
                if desk.busy { ProgressView() }
                if !desk.problem.isEmpty { Notice(desk: desk) }
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("閉じる") { desk.closePanel() }.disabled(desk.busy) }
            }
        }
        .quickLookPreview(Binding(get: { desk.panel != nil ? desk.quickLook : nil },
                                  set: { if $0 == nil { desk.closeQuickLook() } }))
        // One file panel serves every request of this sheet. When the sheet attached one for
        // the folder of a Vault, one for an attachment and one for the folder of an
        // extension, only the one for the attachment opened.
        .fileImporter(isPresented: $choosing, allowedContentTypes: choice == .attachment ? [.data] : [.folder]) { result in
            if choice == .plugin {
                pluginChosen?(result)
                pluginChosen = nil
                return
            }
            switch result {
            case .success(let url):
                switch choice {
                case .vault(let osSync): desk.choose(url, osSync: osSync)
                case .export: desk.export(url)
                case .attachment: desk.attach(url)
                case .plugin: break
                }
            case .failure(let error): desk.problem = error.localizedDescription
            }
        }
    }
    private func choose(_ wanted: FileChoice) {
        choice = wanted
        choosing = true
    }
    @ViewBuilder private func content(_ panel: Panel) -> some View {
        switch panel {
        case .library: Library(desk: desk)
        case .outline: Outline(desk: desk)
        case .sync: Connection(desk: desk).id(desk.syncID)
        case .vault:
            Form {
                Section("端末の Vault") {
                    Button("端末の一時メモを開く") { desk.openScratch() }
                    ForEach(desk.localVaults, id: \.self) { name in
                        Button(name) { desk.local(name) }
                    }
                    TextField("新しい Vault 名", text: $name)
                    Button("作成") { desk.local(name) }.disabled(name.isEmpty || desk.localVaults.contains(name))
                }
                Section("保存先") {
                    if desk.canReconnect {
                        Button("前回のフォルダに再接続") { desk.reconnect() }
                    }
                    if desk.core.selectedFolder && desk.dirty {
                        Button("編集内容を端末の一時メモに保存") { desk.saveLocally() }
                    }
                    #if os(macOS)
                    Button("同期していないローカルフォルダを開く") { choose(.vault(osSync: false)) }
                    #endif
                    Button("OS 同期フォルダを開く") { choose(.vault(osSync: true)) }
                    Text("OS 同期フォルダの同期は iCloud Drive など提供元が担当します。").font(.footnote)
                    Button("別のフォルダに書き出す") { choose(.export) }
                    Button("HTML アプリとソース") { desk.listSources() }
                    Button("同期設定") { desk.panel = .sync }
                }
                #if os(iOS)
                Section("設定") { Button("広告の削除と復元") { desk.panel = .ads } }
                Sponsor(store: store, cloud: desk.cloud)
                #endif
            }.formStyle(.grouped)
        case .commands:
            Form {
                Picker("表示", selection: $desk.mode) {
                    ForEach(Editing.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }.pickerStyle(.segmented)
                #if os(iOS)
                Text("ライブではタスクの [ ] をタップして完了を切り替え、閲覧ではリンクや埋め込みをタップしてノートや添付を開けます。")
                    .font(.footnote).foregroundStyle(.secondary)
                #endif
                Section("ノート") {
                    TextField("ファイル名", text: $rename)
                    Button("名前を変更") { desk.rename(rename) }.disabled(rename.isEmpty)
                    Button("添付を挿入") { choose(.attachment) }.disabled(desk.mode == .read)
                    Button("下書きと版の履歴") { desk.history() }
                    Button("削除・移動前のノートを復元") { desk.panel = .missing }
                    if desk.hasSyncHistory { Button(Panel.syncHistory.title) { desk.panel = .syncHistory } }
                    if desk.dirty { Button("編集内容を別名で保存") { desk.recover(desk.source) } }
                    if desk.dirty && desk.core.selectedFolder {
                        Button("編集内容を端末の一時メモに保存") { desk.saveLocally() }
                    }
                }
                Section("同梱プラグイン") {
                    if desk.selection.length == 0 {
                        Text("本文を選択してからコマンドを開いてください。")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    Button("選択範囲の未完了タスクを一覧表示") { desk.command(action: "taskList") }
                        .disabled(!desk.canRunCommand)
                    Button("選択した中黒の箇条書きを Markdown に変換") { desk.command() }
                        .disabled(!desk.canRunCommand)
                    if desk.lastApproval != nil { Button("直前の提案を取り消す") { desk.undoApproval() } }
                }
                #if os(macOS)
                Extensions(desk: desk, session: desk.panelSession) { chosen in
                    pluginChosen = chosen
                    choose(.plugin)
                }.id(desk.panelSession)
                #else
                Section("変更の提案") {
                    Button(Panel.changes.title) { desk.panel = .changes }
                }
                #endif
                Button("ノートを削除", role: .destructive) { confirmDelete = true }
                    .confirmationDialog("このノートを削除しますか？", isPresented: $confirmDelete) {
                        Button("削除", role: .destructive) { desk.remove() }
                    }
            }.formStyle(.grouped).onAppear { rename = desk.note.path }
        case .commandList:
            if let list = desk.commandList {
                List {
                    Section("実行元") {
                        Text(verbatim: list.source).font(.caption).textSelection(.enabled)
                    }
                    Section("読み取り専用 · \(list.items.count) 件") {
                        if list.items.isEmpty { Text("選択範囲に該当する項目はありません。") }
                        ForEach(list.items.indices, id: \.self) { index in
                            let item = list.items[index]
                            VStack(alignment: .leading, spacing: 4) {
                                Text(verbatim: item.title).font(.body.weight(.medium))
                                if let description = item.description, !description.isEmpty {
                                    Text(verbatim: description).font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            .textSelection(.enabled)
                        }
                    }
                }
            }
        case .changes:
            ProposalReview(desk: desk, single: nil)
        case .sources: SourceList(desk: desk)
        case .app: HtmlApp(desk: desk)
        #if os(macOS)
        case .preview:
            if let proposal = desk.proposal { ProposalReview(desk: desk, single: proposal).id(proposal.id) }
        #else
        case .preview:
            if let proposal = desk.proposal {
                List {
                    Section("提案元") {
                        Text(proposal.source)
                        Text(proposal.path)
                    }
                    Section("変更前") { Text(proposal.before).textSelection(.enabled) }
                    Section("変更後") { Text(proposal.after).textSelection(.enabled) }
                    Button("採用") { desk.review(true) }
                    Button("却下") { desk.review(false) }
                }
            }
        #endif
        case .missing:
            MissingNotes(desk: desk).id(desk.panelSession)
        case .syncHistory:
            SyncHistory(desk: desk, root: desk.core.root, path: desk.note.path, generation: desk.document)
                .id(desk.document)
        case .conflicts, .history:
            List {
                if panel == .history && desk.hasSyncHistory {
                    Button(Panel.syncHistory.title) { desk.panel = .syncHistory }
                }
                ForEach(desk.records) { record in
                    Section(record.path ?? desk.note.path) {
                        if panel == .conflicts { Conflict(desk: desk, record: record) }
                        else if let text = record.text {
                            Text(text).textSelection(.enabled)
                            // Only a draft carries its path. The history of a note is kept.
                            Button("新規メモとして復元") {
                                desk.recover(text, draft: record.path == nil ? nil : record.id)
                            }
                        }
                    }
                }
            }
        case .ads:
            #if os(iOS)
            Advertising(store: store)
            #else
            EmptyView()
            #endif
        }
    }
}

struct Conflict: View {
    @ObservedObject var desk: Desk
    let record: Version
    @State private var merged = ""
    @State private var pending: String?
    private var decision: String {
        switch pending {
        case "local": return "端末の版を使用しますか？"
        case "remote": return "同期先の版を使用しますか？"
        default: return "統合した内容を保存しますか？"
        }
    }
    var body: some View {
        Text("この端末").font(.headline)
        Text(record.local ?? "（削除）").textSelection(.enabled)
        Text("同期先").font(.headline)
        Text(record.remote ?? "（削除）").textSelection(.enabled)
        Button("両方を保持") { choose("both") }
            .confirmationDialog(decision, isPresented: Binding(
                get: { pending != nil }, set: { if !$0 { pending = nil } }
            ), titleVisibility: .visible, presenting: pending) { choice in
                Button("適用", role: .destructive) { choose(choice) }
                Button("キャンセル", role: .cancel) {}
            } message: { choice in
                if (choice == "local" && record.local == nil) || (choice == "remote" && record.remote == nil) {
                    Text("このファイルを削除します。")
                } else { Text("両方の版を選んだ内容で置き換えます。") }
            }
        if record.choices?.contains("local") == true {
            Button("端末の版を使用") { pending = "local" }
        }
        Button("同期先の版を使用") { pending = "remote" }
        if record.choices?.contains("manual") == true {
            TextEditor(text: $merged).frame(minHeight: 120).onAppear { merged = record.local ?? record.remote ?? "" }
                .accessibilityLabel("統合した内容")
            Button("手動統合して保存") { pending = "manual" }
        }
    }
    private func choose(_ choice: String) { desk.settle(record.id, choice: choice, merged: merged) }
}

struct Connection: View {
    @ObservedObject var desk: Desk
    @State private var origin: String?
    @State private var invalidInvite = false
    var body: some View {
        Form {
            Section(desk.core.name) { Text(desk.connection) }
            if desk.core.isScratch {
                Text("一時メモは端末内に保存されます。Vault 管理から元のフォルダに再接続できます。")
            } else if desk.core.external {
                Text("同期は OS またはファイル提供元が行います。同時に別の同期先を選ぶことはできません。")
                Button("原本と一覧を再確認") { desk.sync(); desk.refreshLibrary() }
                if desk.dirty {
                    Text("外部と端末の両方で変更した場合、端末にコピーを保存してから原本を開き直せます。")
                    Button("編集内容を端末の一時メモに保存") { desk.saveLocally() }
                }
            } else if desk.syncPhase == .checking {
                ProgressView("接続を確認中")
            } else if desk.syncPhase == .unavailable {
                Text("接続状態を確認できないため同期を停止しています。")
                Button("再確認") { desk.resumeSync() }
            } else if desk.linked {
                SyncControls(desk: desk, id: desk.syncID)
                if desk.provider == "official" { OfficialView(desk: desk, cloud: desk.cloud) }
            } else {
                OfficialView(desk: desk, cloud: desk.cloud)
                Providers(desk: desk)
                Section("Sanukite Server") {
                    Text("承認後にノートと添付を送信します。サーバーの管理者は内容を閲覧できる場合があります。").font(.footnote)
                    SecureField("招待文字列", text: $desk.invite)
                        .onChange(of: desk.invite) { _, _ in
                            origin = nil
                            invalidInvite = false
                            desk.pairingPin = ""
                        }
                        .task(id: desk.invite) {
                            let code = desk.invite
                            guard !code.isEmpty else { return }
                            let info = try? await desk.core.get([String: String].self, "inspectInvite", ["invite": code])
                            guard !Task.isCancelled, desk.invite == code else { return }
                            origin = info?["origin"]
                            invalidInvite = origin == nil
                        }
                    if let origin {
                        Text("接続先  \(origin)").textSelection(.enabled)
                    } else if invalidInvite {
                        Text("招待文字列を確認してください。").foregroundStyle(.red)
                    }
                    SecureField("PIN（設定された招待のみ）", text: $desk.pairingPin)
                        #if os(iOS)
                        .keyboardType(.numberPad)
                        #endif
                        .disabled(origin == nil)
                        .onDisappear { desk.pairingPin = "" }
                    #if os(iOS)
                    if DataScannerViewController.isSupported && DataScannerViewController.isAvailable {
                        Button("招待 QR を読み取る") { desk.scanner = true }
                            .sheet(isPresented: $desk.scanner) { InviteScanner(desk: desk) }
                    }
                    #endif
                    Button("接続して内容を確認") { desk.pair() }.disabled(origin == nil || desk.busy)
                }
            }
        }.formStyle(.grouped)
    }
}
