import Foundation

struct AgentReply: Decodable {
    let text: String
    let closed, success: Bool
    let session: String?
    // Paths of the files a finished answer offers.
    let files: [String]?
}

/// The conversation with an AI. It belongs to the window and its vault, so that it is still there
/// after the panel was closed. Nothing is read and nobody is asked before the panel opens.
@MainActor final class AssistantPanel: ObservableObject {
    struct Turn: Identifiable {
        let id = UUID()
        let question: String
        var response = ""
        var failed = false
    }
    private struct AgentID: Decodable { let id: String }

    /// The panel below the text. On an iPhone it is a sheet like the others.
    @Published var isOpen = false
    @Published var editingAPI = false
    /// The address is to be asked for as soon as the open sheet has closed.
    var waitingForSheet = false
    @Published var preferences = AssistantPreferences() {
        didSet { if loaded && preferences != oldValue { preferences.save() } }
    }
    @Published private(set) var loaded = false
    @Published private(set) var available: [String: Bool] = [:]
    @Published private(set) var options: AgentOptions?
    @Published private(set) var remoteModels: [String] = []
    @Published private(set) var turns: [Turn] = []
    @Published var draft = ""
    @Published var confirmed = false
    @Published private(set) var error = ""
    @Published var appRequest = false
    /// The answer that can be compared with the selection, and the number of files in it.
    @Published private(set) var finished: String?
    @Published private(set) var offered = 0
    @Published private(set) var fetching = false
    @Published private(set) var working = false
    /// Somebody wanted to send while nobody can answer. The panel then says what to do first.
    @Published private(set) var explains = false
    private(set) var apiKey = ""
    private var core: Core?
    private var session = ""
    private var fetch: Task<Void, Never>?
    private var request: Task<Void, Never>?

    var usesAPI: Bool { preferences.service == .openai }
    /// Nothing answers here yet: no program of this computer, and no address of an API.
    var hasNobody: Bool {
        guard loaded, preferences.endpoint.components == nil else { return false }
        #if os(macOS)
        return !available.isEmpty && !available.values.contains(true)
        #else
        return true
        #endif
    }
    /// What the panel needs before anything.
    static var purpose: String {
        #if os(macOS)
        tr("The AI panel uses Codex, Claude Code or Gemini CLI on this computer, or an OpenAI-compatible API. Install one of them or enter an address.")
        #else
        tr("The AI panel uses an OpenAI-compatible API. Enter its address in the settings.")
        #endif
    }
    /// Whether the chosen service is not there, or has no address.
    var needsSettings: Bool {
        usesAPI ? preferences.endpoint.components == nil : available[preferences.service.rawValue] == false
    }
    /// What to do before the first message, or nil where one can go.
    var needs: String? {
        if needsSettings { return Self.purpose }
        return usesAPI && preferences.modelID.isEmpty ? tr("Enter a model ID.") : nil
    }
    func explain() {
        guard let needs else { return }
        explains = true
        announce(needs)
    }
    var canSend: Bool {
        guard !editingAPI, !working, !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        if usesAPI { return preferences.endpoint.components != nil && !preferences.modelID.isEmpty }
        return available[preferences.service.rawValue] == true
    }

    /// The panel is on the screen, over the notes of a vault.
    func appear(in vault: Core) async {
        if core?.root != vault.root {
            clear()
            core = vault
        }
        if !loaded {
            preferences = AssistantPreferences.load()
            loaded = true
            readKey()
        }
        #if os(macOS)
        do { available = try await vault.get([String: Bool].self, "agentAvailability") }
        catch { if !Task.isCancelled && !usesAPI { self.error = error.localizedDescription } }
        #endif
    }
    /// Another vault is open, or the window closes. A conversation never goes from one vault to another.
    func leave() {
        isOpen = false
        editingAPI = false
        waitingForSheet = false
        clear()
    }
    private func clear() {
        request?.cancel()
        cancelFetch()
        remoteModels = []
        resetChat()
    }

    func choose(_ next: AIService) {
        guard next != preferences.service, !working else { return }
        if next == .openai && preferences.endpoint.address.isEmpty {
            editingAPI = true
            return
        }
        resetConnection()
        options = nil
        preferences.service = next
        readKey()
    }
    func connect(_ endpoint: APIEndpoint, key: String, saving: Bool) {
        guard !working, !usesAPI || endpoint != preferences.endpoint || key != apiKey || saving != preferences.savesKey else { return }
        let former = preferences.endpoint
        resetConnection()
        if !usesAPI { options = nil }
        preferences.service = .openai
        preferences.endpoint = endpoint
        preferences.savesKey = saving
        apiKey = key
        do {
            if former.address != endpoint.address, !former.address.isEmpty { try Secret.put(former.account, nil) }
            try Secret.put(endpoint.account, key.isEmpty || !saving ? nil : key)
        } catch { self.error = error.localizedDescription }
    }
    private func readKey() {
        apiKey = usesAPI && !preferences.endpoint.address.isEmpty ? (try? Secret.get(preferences.endpoint.account)) ?? "" : ""
    }

    /// Only local presets are looked up while someone types the name of a model.
    func lookUp() async {
        guard loaded, let core else { return }
        let previous = preferences.effortID
        do {
            try await Task.sleep(for: .milliseconds(160))
            let fields = ["agent": preferences.service.rawValue, "model": preferences.modelID]
            let choices = try await core.get(AgentOptions.self, "agentOptions", fields)
            try Task.checkCancellation()
            options = choices
            let effort = preferences.effortID
            if !effort.isEmpty && !choices.efforts.contains(effort) && (choices.efforts.isEmpty || previous == effort) {
                preferences.effort = ""
            }
        } catch {
            if !Task.isCancelled { self.error = error.localizedDescription }
        }
    }
    func cancelFetch() {
        fetch?.cancel()
        fetch = nil
        fetching = false
    }
    func fetchModels() {
        guard usesAPI, preferences.endpoint.components != nil, !fetching, !working, let core else { return }
        let fields = preferences.endpoint.fields(key: apiKey)
        error = ""
        fetching = true
        fetch = Task {
            defer { if !Task.isCancelled { fetching = false } }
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
    func resetChat() {
        release()
        forget(session)
        turns = []
        session = ""
        confirmed = false
        explains = false
        error = ""
    }
    private func forget(_ previous: String) {
        guard !previous.isEmpty, let core else { return }
        Task { try? await core.run("agentForget", ["session": previous]) }
    }
    private func release() {
        guard let finished, let core else { return }
        self.finished = nil
        offered = 0
        Task { try? await core.run("agentStop", ["id": finished]) }
    }
    private func redacted(_ text: String) -> String {
        apiKey.isEmpty ? text : text.replacingOccurrences(of: apiKey, with: "••••")
    }

    func stop() { request?.cancel() }
    func send() {
        guard canSend, let core else { return }
        cancelFetch()
        release()
        var input: [String: Any] = [
            "agent": preferences.service.rawValue, "prompt": draft, "app": appRequest,
            "model": preferences.modelID, "effort": preferences.effortID
        ]
        if usesAPI { input.merge(preferences.endpoint.fields(key: apiKey)) { _, new in new } }
        if !session.isEmpty { input["session"] = session }
        let fields = input, turn = Turn(question: draft)
        turns.append(turn)
        draft = ""
        error = ""
        working = true
        request = Task {
            await follow(turn, fields, in: core)
            working = false
            request = nil
        }
    }
    private func follow(_ turn: Turn, _ fields: [String: Any], in core: Core) async {
        var id: String?
        do {
            try Task.checkCancellation()
            let handle = try await core.get(AgentID.self, "agentStart", fields)
            id = handle.id
            while !Task.isCancelled {
                let reply = try await core.get(AgentReply.self, "agentRead", ["id": handle.id])
                guard !Task.isCancelled, turns.last?.id == turn.id else {
                    if let unused = reply.session, unused != session { forget(unused) }
                    break
                }
                if reply.closed && !reply.success {
                    fail(turn, reply.text.isEmpty ? tr("No response.") : reply.text)
                    break
                }
                if turns[turns.count - 1].response != reply.text { turns[turns.count - 1].response = reply.text }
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
                fail(turn, error.localizedDescription)
                if id == nil && draft.isEmpty { draft = turn.question }
            }
        }
        if let id { try? await core.run("agentStop", ["id": id]) }
        if Task.isCancelled, turns.last?.id == turn.id, turns.last?.response.isEmpty == true { fail(turn, tr("Stopped")) }
    }
    private func fail(_ turn: Turn, _ message: String) {
        guard turns.last?.id == turn.id else { return }
        turns[turns.count - 1].response = redacted(message)
        turns[turns.count - 1].failed = true
    }
}

extension Desk {
    /// The panel goes below the text where there is room, and over it on an iPhone.
    func toggleAssistant() {
        guard ready, !busy else { return }
        guard wide else {
            if panel == .assistant { panel = nil } else { present(.assistant) }
            return
        }
        assistant.isOpen = focusMode || !assistant.isOpen
        focusMode = false
        if assistant.isOpen, panel == .commands { panel = nil }
    }
    /// Asks for the address of the API in the panel.
    func configureAssistant() {
        guard wide else {
            present(.assistant)
            assistant.editingAPI = panel == .assistant
            return
        }
        assistant.waitingForSheet = panel != nil
        guard panel == nil else {
            closePanel()
            return
        }
        focusMode = false
        assistant.isOpen = true
        assistant.editingAPI = true
    }
    // Every file of the answer becomes a proposal. Nothing is written before the review approves it.
    func offerFiles(_ answer: String) {
        transition {
            _ = try await self.core.get([Proposal].self, "agentPropose", ["id": answer, "files": true])
            self.panel = .changes
        }
    }
    func suggest(_ answer: String) {
        takeWord()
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
