import SwiftUI

private struct AgentID: Decodable { let id: String }
private struct Reply: Decodable {
    let text: String
    let closed, success: Bool
    let session: String?
    // Paths of the files a finished answer offers.
    let files: [String]?
}
private struct Turn: Identifiable {
    let id = UUID()
    let question: String
    var response = ""
}

/// An explicit prompt starts the selected, installed CLI. No shell input, commands
/// from notes, automatic requests, or credentials are accepted by this panel.
struct Assistant: View {
    let core: Core
    @ObservedObject var desk: Desk
    let close: () -> Void
    private let agents = ["codex": "Codex", "claude": "Claude Code", "gemini": "Gemini CLI"]
    @State private var available = [String: Bool]()
    @State private var selected = "codex"
    @State private var session = ""
    @State private var turns: [Turn] = []
    @State private var draft = ""
    @State private var confirmed = false
    @State private var error = ""
    @State private var request: Task<Void, Never>?
    @State private var finished: String?
    @State private var appRequest = false
    @State private var offered = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("AI に相談", systemImage: "sparkles").font(.headline)
                Picker("アシスタント", selection: $selected) {
                    ForEach(["codex", "claude", "gemini"], id: \.self) { id in
                        Text((agents[id] ?? id) + (available[id] == false ? "  未検出" : "")).tag(id)
                    }
                }
                .labelsHidden().frame(width: 165).disabled(request != nil)
                .onChange(of: selected) { _, _ in reset() }
                Text(core.name).foregroundStyle(.secondary).lineLimit(1)
                Spacer()
                if let finished {
                    Button("回答を選択位置に提案") { desk.suggest(finished) }
                    if offered > 0 {
                        Button("生成されたファイルを確認　\(offered) 件") { desk.offerFiles(finished) }
                            .help("回答に含まれるファイルと現在の内容の差分を確認してから保存します。")
                    }
                }
                Button("新しい相談") { reset() }.disabled(request != nil)
                Button("閉じる", action: close)
            }
            if !confirmed {
                Toggle("この Vault で選択した AI ツールを使用する", isOn: $confirmed)
                Text("ローカル CLI の認証と設定を使います。ノートが外部に送信される場合があります。信頼できる Vault でのみ実行してください。")
                    .font(.caption).foregroundStyle(.secondary)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(turns) { turn in
                            Text(turn.question).font(.body.weight(.semibold))
                            Text(turn.response.isEmpty ? "応答を待っています…" : turn.response).textSelection(.enabled)
                        }
                        Color.clear.frame(height: 1).id("bottom")
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: turns.last?.response) { _, _ in proxy.scrollTo("bottom") }
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            HStack {
                TextField("この Vault について質問", text: $draft, axis: .vertical)
                    .lineLimit(1...5).textFieldStyle(.roundedBorder)
                Toggle("アプリ作成", isOn: $appRequest).toggleStyle(.button).disabled(request != nil)
                    .help("HTML アプリの作成を依頼します。回答に含まれるファイルは、差分を確認して承認するまで保存しません。")
                if request != nil {
                    Button("停止") { request?.cancel() }
                } else {
                    Button("送信") { send() }
                        .keyboardShortcut(.return, modifiers: .command)
                        .disabled(!confirmed || available[selected] != true || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .padding(14).frame(minHeight: 160, idealHeight: 280)
        .task {
            do { available = try await core.get([String: Bool].self, "agentAvailability") }
            catch { self.error = error.localizedDescription }
        }
        .onDisappear { request?.cancel(); release() }
    }
    private func reset() {
        release()
        turns = []
        draft = ""
        session = ""
        confirmed = false
        error = ""
    }
    private func release() {
        guard let finished else { return }
        self.finished = nil
        offered = 0
        Task { try? await core.run("agentStop", ["id": finished]) }
    }
    private func send() {
        release()
        // For an app, the core adds the rules of HTML apps and the form of an answer whose files can be reviewed.
        var input: [String: Any] = ["agent": selected, "prompt": draft, "app": appRequest]
        if !session.isEmpty { input["session"] = session }
        let fields = input
        let index = turns.count
        turns.append(Turn(question: draft))
        draft = ""
        error = ""
        request = Task { @MainActor in
            var id: String?
            do {
                let handle = try await core.get(AgentID.self, "agentStart", fields)
                id = handle.id
                while !Task.isCancelled {
                    let reply = try await core.get(Reply.self, "agentRead", ["id": handle.id])
                    turns[index].response = reply.text
                    if reply.closed {
                        if reply.success && !Task.isCancelled {
                            session = reply.session ?? ""
                            finished = handle.id
                            offered = reply.files?.count ?? 0
                            id = nil
                        }
                        else { error = "AI の実行に失敗しました。CLI の認証設定を確認してください。" }
                        break
                    }
                    try await Task.sleep(for: .milliseconds(150))
                }
            } catch is CancellationError { }
            catch { self.error = error.localizedDescription }
            if let id { try? await core.run("agentStop", ["id": id]) }
            if Task.isCancelled && turns[index].response.isEmpty { turns[index].response = "停止しました" }
            request = nil
        }
    }
}

extension Desk {
    // Every file of the answer becomes a proposal. Nothing is written before the review approves it.
    func offerFiles(_ answer: String) {
        transition {
            _ = try await self.core.get([Proposal].self, "agentPropose", ["id": answer, "files": true])
            self.panel = .changes
        }
    }
    func suggest(_ answer: String) {
        editor?.capture()
        let savedSelection = selection
        transition {
            let text = self.note.text
            guard let range = Range(savedSelection, in: text) else { throw Failure("本文の選択範囲を確認してください") }
            self.proposal = try await self.core.get(Proposal.self, "agentPropose", [
                "id": answer, "path": self.note.path, "version": self.note.version,
                "start": text[..<range.lowerBound].utf8.count, "end": text[..<range.upperBound].utf8.count
            ])
            self.panel = .preview
        }
    }
}
