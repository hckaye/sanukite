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
    @State private var confirming = false
    @State private var error = ""
    @State private var request: Task<Void, Never>?
    @State private var finished: String?
    @State private var appRequest = false
    @State private var offered = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Picker(tr("AI Tool"), selection: $selected) {
                    ForEach(["codex", "claude", "gemini"], id: \.self) { id in
                        Text((agents[id] ?? id) + (available[id] == false ? tr(" (not installed)") : "")).tag(id)
                    }
                }
                .labelsHidden().frame(width: 165).disabled(request != nil)
                .onChange(of: selected) { _, _ in reset() }
                Text(core.name).foregroundStyle(.secondary).lineLimit(1)
                Spacer()
                if let finished {
                    Button(tr("Compare with Selection")) { desk.suggest(finished) }
                    if offered > 0 {
                        Button(tr("Review Files ({0})", offered)) { desk.offerFiles(finished) }
                            .help(tr("Review file changes before saving."))
                    }
                }
                Button(tr("New Chat")) { reset() }.disabled(request != nil)
                Button(tr("Close"), action: close)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(turns) { turn in
                            Text(turn.question).font(.body.weight(.semibold))
                            Text(turn.response.isEmpty ? tr("Waiting…") : turn.response).textSelection(.enabled)
                        }
                        Color.clear.frame(height: 1).id("bottom")
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: turns.last?.response) { _, _ in proxy.scrollTo("bottom") }
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            HStack {
                TextField("", text: $draft, axis: .vertical)
                    .accessibilityLabel(tr("Message"))
                    .help(tr("Message"))
                    .lineLimit(1...5).textFieldStyle(.roundedBorder)
                Toggle(tr("Create App"), isOn: $appRequest).toggleStyle(.button).disabled(request != nil)
                    .help(tr("Review proposed HTML files before saving."))
                if request != nil {
                    Button(tr("Stop")) { request?.cancel() }
                } else {
                    Button(tr("Send")) {
                        if confirmed { send() } else { confirming = true }
                    }
                        .keyboardShortcut(.return, modifiers: .command)
                        .disabled(available[selected] != true || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .confirmationDialog(tr("Send to {0}?", agents[selected] ?? selected), isPresented: $confirming,
                                            titleVisibility: .visible) {
                            Button(tr("Send")) { confirmed = true; send() }
                            Button(tr("Cancel"), role: .cancel) {}
                        } message: {
                            Text(tr("Your message and notes may be sent to the provider. Direct edits by the tool bypass review."))
                        }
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
                        else { error = tr("Cannot run the AI tool. Check the CLI sign-in.") }
                        break
                    }
                    try await Task.sleep(for: .milliseconds(150))
                }
            } catch is CancellationError { }
            catch { self.error = error.localizedDescription }
            if let id { try? await core.run("agentStop", ["id": id]) }
            if Task.isCancelled && turns[index].response.isEmpty { turns[index].response = tr("Stopped") }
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
            guard let range = Range(savedSelection, in: text) else { throw Failure(tr("Select text in the note.")) }
            self.proposal = try await self.core.get(Proposal.self, "agentPropose", [
                "id": answer, "path": self.note.path, "version": self.note.version,
                "start": text[..<range.lowerBound].utf8.count, "end": text[..<range.upperBound].utf8.count
            ])
            self.panel = .preview
        }
    }
}
