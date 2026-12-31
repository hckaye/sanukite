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
    var failed = false
}

struct Assistant: View {
    let core: Core
    @ObservedObject var desk: Desk
    @ObservedObject var panel: AssistantPanel
    @State private var available = [String: Bool]()
    @State private var preferences = AssistantPreferences()
    @State private var loaded = false
    @State private var options: AgentOptions?
    @State private var apiKey = ""
    @State private var remoteModels: [String] = []
    @State private var fetching: Task<Void, Never>?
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

    private var usesAPI: Bool { preferences.service == .openai }
    private var connectionSheet: Binding<Bool> {
        Binding(get: { loaded && panel.editingAPI }, set: { panel.editingAPI = $0 })
    }
    private var canSend: Bool {
        guard !panel.editingAPI, request == nil,
              !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        if usesAPI { return preferences.endpoint.components != nil && !preferences.modelID.isEmpty }
        return available[preferences.service.rawValue] == true
    }
    private var service: Binding<AIService> {
        Binding(get: { preferences.service }, set: { next in
            guard next != preferences.service, request == nil else { return }
            if next == .openai && preferences.endpoint.address.isEmpty {
                panel.editingAPI = true
                return
            }
            resetConnection()
            options = nil
            preferences.service = next
        })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            header
            modelControls
            conversation
            if !error.isEmpty {
                Text(verbatim: error).foregroundStyle(.danger).lineLimit(2).help(error).textSelection(.enabled)
            }
            composer
        }
        .padding(14).frame(minHeight: 160, idealHeight: 300)
        .onAppear {
            if !loaded {
                preferences = AssistantPreferences.load()
                loaded = true
            }
        }
        .onChange(of: preferences) { _, value in value.save() }
        .task {
            do { available = try await core.get([String: Bool].self, "agentAvailability") }
            catch { if !Task.isCancelled && !usesAPI { self.error = error.localizedDescription } }
        }
        .task(id: loaded ? [preferences.service.rawValue, preferences.modelID] : []) {
            guard loaded else { return }
            let previousEffort = preferences.effortID
            do {
                // Only local presets are looked up while typing.
                try await Task.sleep(for: .milliseconds(160))
                let fields = ["agent": preferences.service.rawValue, "model": preferences.modelID]
                let choices = try await core.get(AgentOptions.self, "agentOptions", fields)
                try Task.checkCancellation()
                options = choices
                let effort = preferences.effortID
                if !effort.isEmpty && !choices.efforts.contains(effort) &&
                    (choices.efforts.isEmpty || previousEffort == effort) {
                    preferences.effort = ""
                }
            } catch {
                if !Task.isCancelled { self.error = error.localizedDescription }
            }
        }
        .sheet(isPresented: connectionSheet) {
            APISettings(endpoint: preferences.endpoint, key: apiKey, busy: request != nil) { endpoint, key in
                guard request == nil, !usesAPI || endpoint != preferences.endpoint || key != apiKey else { return }
                resetConnection()
                if !usesAPI { options = nil }
                preferences.service = .openai
                preferences.endpoint = endpoint
                apiKey = key
            }
        }
        .onDisappear {
            request?.cancel()
            resetConnection()
        }
    }

    private var header: some View {
        HStack {
            Picker(tr("AI Tool"), selection: service) {
                ForEach(AIService.allCases, id: \.self) { tool in
                    let missing = tool != .openai && available[tool.rawValue] == false
                    Text(missing ? tr("{0} (not installed)", tool.title) : tool.title).tag(tool)
                }
            }
            .labelsHidden().frame(width: 165).disabled(request != nil)
            if usesAPI {
                Button { panel.editingAPI = true } label: {
                    Label(preferences.endpoint.components?.host ?? tr("API Settings"), systemImage: "slider.horizontal.3")
                        .lineLimit(1).truncationMode(.middle)
                }
                .disabled(request != nil)
                .accessibilityLabel(tr("API Settings"))
                .help(preferences.endpoint.address.isEmpty ? tr("API Settings") : preferences.endpoint.address)
            } else {
                Text(core.name).foregroundStyle(.muted).lineLimit(1)
            }
            Spacer(minLength: 0)
            Button { resetChat() } label: {
                Label(tr("New Chat"), systemImage: "square.and.pencil")
            }
            .labelStyle(.iconOnly).help(tr("New Chat")).disabled(request != nil)
            Button(tr("Close")) { panel.close() }
        }
    }

    private var modelControls: some View {
        HStack(spacing: 8) {
            AssistantChoice(title: tr("Model"), prompt: usesAPI ? tr("Model ID") : tr("Default Model"),
                            choices: remoteModels.isEmpty ? (options?.models ?? []) : remoteModels,
                            allowsDefault: !usesAPI, value: $preferences.model)
                .frame(minWidth: 90, maxWidth: .infinity)
            if preferences.service != .gemini && options?.efforts.isEmpty != true {
                AssistantChoice(title: tr("Reasoning Effort"), prompt: tr("Default Effort"),
                                choices: options?.efforts ?? [], value: $preferences.effort)
                    .frame(minWidth: 90, idealWidth: 145, maxWidth: 170)
            }
            if usesAPI {
                if fetching != nil {
                    ProgressView().controlSize(.small)
                    Button(tr("Cancel")) { cancelFetch() }
                } else {
                    Button(action: fetchModels) {
                        ViewThatFits(in: .horizontal) {
                            Text(tr("Fetch Models"))
                            Image(systemName: "arrow.down.circle")
                        }
                    }
                    .accessibilityLabel(tr("Fetch Models")).help(tr("Fetch Models"))
                    .disabled(preferences.endpoint.components == nil)
                }
            }
        }
        .disabled(request != nil)
    }

    private var conversation: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(turns) { turn in
                        Text(verbatim: turn.question).font(.body.weight(.semibold)).textSelection(.enabled)
                        Text(verbatim: turn.response.isEmpty ? tr("Waiting…") : turn.response)
                            .foregroundStyle(turn.failed ? Color.danger : Color.primary)
                            .textSelection(.enabled)
                    }
                    if let finished {
                        HStack {
                            Button(tr("Compare with Selection")) { desk.suggest(finished) }
                            if offered > 0 {
                                Button(tr("Review Files ({0})", offered)) { desk.offerFiles(finished) }
                                    .help(tr("Review file changes before saving."))
                            }
                        }
                    }
                    Color.clear.frame(height: 1).id("bottom")
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            .onChange(of: turns.last?.response) { _, _ in proxy.scrollTo("bottom") }
            .onChange(of: finished) { _, _ in proxy.scrollTo("bottom") }
        }
    }

    private var composer: some View {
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
                let destination = usesAPI ? preferences.endpoint.address : preferences.service.title
                Button(tr("Send")) {
                    if confirmed { send() } else { confirming = true }
                }
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(!canSend)
                .confirmationDialog(tr("Send to {0}?", destination), isPresented: $confirming,
                                    titleVisibility: .visible) {
                    Button(tr("Send")) { confirmed = true; send() }
                    Button(tr("Cancel"), role: .cancel) {}
                } message: {
                    if usesAPI {
                        Text(tr("The API receives your message and this chat’s history."))
                    } else {
                        Text(tr("Your message and notes may be sent to the provider. Direct edits by the tool bypass review."))
                    }
                }
            }
        }
    }

    private func cancelFetch() {
        fetching?.cancel()
        fetching = nil
    }
    private func fetchModels() {
        guard usesAPI, preferences.endpoint.components != nil, fetching == nil, request == nil else { return }
        let fields = preferences.endpoint.fields(key: apiKey)
        error = ""
        fetching = Task { @MainActor in
            defer { if !Task.isCancelled { fetching = nil } }
            do {
                try Task.checkCancellation()
                let list = try await core.get([String].self, "agentModels", fields)
                try Task.checkCancellation()
                var seen = Set<String>()
                remoteModels = list.filter { !$0.isEmpty && seen.insert($0).inserted }
                if remoteModels.isEmpty { error = tr("No models returned.") }
            } catch {
                if !Task.isCancelled { self.error = redacted(error.localizedDescription) }
            }
        }
    }
    private func resetConnection() {
        cancelFetch()
        apiKey = ""
        remoteModels = []
        resetChat()
    }
    private func resetChat() {
        release()
        forget(session)
        turns = []
        session = ""
        confirmed = false
        confirming = false
        error = ""
    }
    private func forget(_ previous: String) {
        guard !previous.isEmpty else { return }
        Task { try? await core.run("agentForget", ["session": previous]) }
    }
    private func release() {
        guard let finished else { return }
        self.finished = nil
        offered = 0
        Task { try? await core.run("agentStop", ["id": finished]) }
    }
    private func redacted(_ text: String) -> String {
        apiKey.isEmpty ? text : text.replacingOccurrences(of: apiKey, with: "••••")
    }

    private func send() {
        guard canSend else { return }
        cancelFetch()
        release()
        var input: [String: Any] = [
            "agent": preferences.service.rawValue, "prompt": draft, "app": appRequest,
            "model": preferences.modelID, "effort": preferences.effortID
        ]
        if usesAPI { input.merge(preferences.endpoint.fields(key: apiKey)) { _, new in new } }
        if !session.isEmpty { input["session"] = session }
        let fields = input
        let turn = Turn(question: draft)
        turns.append(turn)
        draft = ""
        error = ""
        request = Task { @MainActor in
            var id: String?
            do {
                try Task.checkCancellation()
                let handle = try await core.get(AgentID.self, "agentStart", fields)
                id = handle.id
                while !Task.isCancelled {
                    let reply = try await core.get(Reply.self, "agentRead", ["id": handle.id])
                    guard !Task.isCancelled, turns.last?.id == turn.id else {
                        if let unused = reply.session, unused != session { forget(unused) }
                        break
                    }
                    if reply.closed && !reply.success {
                        failed(turn, message: reply.text.isEmpty ? tr("No response.") : reply.text)
                        break
                    }
                    if turns.last?.response != reply.text {
                        let index = turns.count - 1
                        turns[index].response = reply.text
                    }
                    if reply.closed {
                        let next = reply.session ?? ""
                        if next != session { forget(session); session = next }
                        finished = handle.id
                        offered = reply.files?.count ?? 0
                        id = nil
                        break
                    }
                    try await Task.sleep(for: .milliseconds(150))
                }
            } catch is CancellationError {} catch {
                if !Task.isCancelled {
                    failed(turn, message: error.localizedDescription)
                    if id == nil && draft.isEmpty { draft = turn.question }
                }
            }
            if let id { try? await core.run("agentStop", ["id": id]) }
            if Task.isCancelled, turns.last?.id == turn.id, turns.last?.response.isEmpty == true {
                failed(turn, message: tr("Stopped"))
            }
            request = nil
        }
    }

    private func failed(_ turn: Turn, message: String) {
        guard turns.last?.id == turn.id else { return }
        let index = turns.count - 1
        turns[index].response = redacted(message)
        turns[index].failed = true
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
