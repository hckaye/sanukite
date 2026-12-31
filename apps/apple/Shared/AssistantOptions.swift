import SwiftUI

/// What answers in the AI panel. An iPhone and an iPad start no programs of others, so only an API
/// answers there.
enum AIService: String, CaseIterable, Codable {
    case codex, claude, gemini, openai
    static let offered: [AIService] = {
        #if os(iOS)
        return [.openai]
        #else
        return AIService.allCases
        #endif
    }()

    var title: String {
        switch self {
        case .codex: return "Codex"
        case .claude: return "Claude Code"
        case .gemini: return "Gemini CLI"
        case .openai: return tr("OpenAI-compatible API")
        }
    }
}

struct APIEndpoint: Codable, Equatable {
    enum Format: String, Codable { case chat, responses }
    var address = ""
    var format: Format = .chat

    var components: URLComponents? {
        guard address.utf8.count <= 4096, let url = URLComponents(string: address),
              ["https", "http"].contains(url.scheme?.lowercased() ?? ""),
              url.host?.isEmpty == false, url.user == nil, url.password == nil,
              url.query == nil, url.fragment == nil, url.url != nil,
              !address.contains("\\"), address.rangeOfCharacter(from: .whitespacesAndNewlines) == nil
        else { return nil }
        return url
    }
    var fixedFormat: Format? {
        guard var path = components?.percentEncodedPath else { return nil }
        while path.last == "/" { path.removeLast() }
        if path.hasSuffix("/chat/completions") { return .chat }
        if path.hasSuffix("/responses") { return .responses }
        return nil
    }
    /// Where the keychain has the key of this address.
    var account: String { "assistant " + address }
    func fields(key: String) -> [String: Any] {
        ["endpoint": address, "protocol": format.rawValue, "apiKey": key]
    }
}

// Only the endpoint and model choices go into defaults. A key goes into the keychain or stays in the panel, like drafts.
struct AssistantPreferences: Codable, Equatable {
    private struct Selection: Codable, Equatable {
        var model = ""
        var efforts: [String: String] = [:]
    }
    private static let key = "assistant.preferences"
    private var selections: [String: Selection] = [:]
    var service = AIService.offered[0]
    var endpoint = APIEndpoint() {
        didSet {
            if oldValue != endpoint { selections.removeValue(forKey: AIService.openai.rawValue) }
        }
    }
    /// Whether the keychain has the key after the app ends. A Mac keeps it only when someone asks for it.
    var savesKey: Bool {
        get {
            #if os(iOS)
            return saving ?? true
            #else
            return saving ?? false
            #endif
        }
        set { saving = newValue }
    }
    private var saving: Bool?
    init() {}

    var model: String {
        get { selections[service.rawValue]?.model ?? "" }
        set { selections[service.rawValue, default: Selection()].model = newValue }
    }
    var effort: String {
        get { service == .gemini ? "" : selections[service.rawValue]?.efforts[modelID] ?? "" }
        set {
            let model = modelID
            selections[service.rawValue, default: Selection()].efforts[model] = newValue.isEmpty ? nil : newValue
        }
    }
    var modelID: String { model.trimmingCharacters(in: .whitespacesAndNewlines) }
    var effortID: String { effort.trimmingCharacters(in: .whitespacesAndNewlines) }
    static func load() -> Self {
        guard let data = UserDefaults.standard.data(forKey: key),
              let value = try? JSONDecoder().decode(Self.self, from: data),
              AIService.offered.contains(value.service),
              value.endpoint.address.isEmpty || value.endpoint.components != nil else { return Self() }
        return value
    }
    func save() {
        guard endpoint.address.isEmpty || endpoint.components != nil else { return }
        UserDefaults.standard.set(try? JSONEncoder().encode(self), forKey: Self.key)
    }
}

struct AgentOptions: Decodable {
    let models: [String]
    let efforts: [String]
}

struct APISettings: View {
    @Environment(\.dismiss) private var dismiss
    @State private var endpoint: APIEndpoint
    @State private var key: String
    @State private var saves: Bool
    @FocusState private var editingAddress: Bool
    let busy: Bool
    let apply: (APIEndpoint, String, Bool) -> Void

    init(endpoint: APIEndpoint, key: String, saves: Bool, busy: Bool, apply: @escaping (APIEndpoint, String, Bool) -> Void) {
        _endpoint = State(initialValue: endpoint)
        _key = State(initialValue: key)
        _saves = State(initialValue: saves)
        self.busy = busy
        self.apply = apply
    }
    // Clear credentials in the edit itself, before the destination can be used.
    private var address: Binding<String> {
        Binding(get: { endpoint.address }, set: { text in
            let address = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if endpoint.address != address {
                key = ""
                endpoint.address = address
                if let fixed = endpoint.fixedFormat { endpoint.format = fixed }
            }
        })
    }
    private var format: Binding<APIEndpoint.Format> {
        Binding(get: { endpoint.format }, set: { next in
            if endpoint.format != next { key = ""; endpoint.format = next }
        })
    }

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(AIService.openai.title).font(.headline)
            Form { fields }
            warning
            HStack {
                Spacer()
                cancel.keyboardShortcut(.cancelAction)
                confirm.keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 460)
        .fixedSize(horizontal: false, vertical: true)
        .onAppear { editingAddress = endpoint.address.isEmpty }
    }
    #else
    var body: some View {
        NavigationStack {
            Form {
                Section { fields } footer: { Text(note) }
                warning
            }
            .navigationTitle(AIService.openai.title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { cancel }
                ToolbarItem(placement: .confirmationAction) { confirm }
            }
        }
        .onAppear { editingAddress = endpoint.address.isEmpty }
    }
    #endif

    @ViewBuilder private var fields: some View {
        TextField(tr("API URL"), text: address, prompt: Text(verbatim: "https://"))
            .focused($editingAddress)
            .onSubmit { editingAddress = false }
            .autocorrectionDisabled()
            #if os(iOS)
            .keyboardType(.URL).textInputAutocapitalization(.never)
            #endif
            .help(tr("Base URL or full endpoint URL"))
        Picker(tr("API Format"), selection: format) {
            Text(verbatim: "Chat Completions").tag(APIEndpoint.Format.chat)
            Text(verbatim: "Responses").tag(APIEndpoint.Format.responses)
        }.disabled(endpoint.fixedFormat != nil)
        SecureField(tr("API Key (optional)"), text: $key).help(note)
        Toggle(tr("Save API Key on This Device"), isOn: $saves).help(note)
    }
    private var note: String {
        saves ? tr("The key stays in the keychain of this device.") : tr("The key is forgotten when the app ends.")
    }
    @ViewBuilder private var warning: some View {
        if !editingAddress && !endpoint.address.isEmpty && endpoint.components == nil {
            Text(tr("Enter an HTTP or HTTPS URL without credentials, query parameters or a fragment."))
                .foregroundStyle(.danger).font(.callout)
        } else if endpoint.components?.scheme?.lowercased() == "http" && !key.isEmpty {
            Label(tr("HTTP sends the API key and messages without encryption."), systemImage: "exclamationmark.triangle")
                .foregroundStyle(.warning).font(.callout)
        }
    }
    private var cancel: some View { Button(tr("Cancel")) { dismiss() } }
    private var confirm: some View {
        Button(tr("Apply")) {
            apply(endpoint, key.trimmingCharacters(in: .whitespacesAndNewlines), saves)
            dismiss()
        }
        .disabled(busy || endpoint.components == nil)
    }
}
