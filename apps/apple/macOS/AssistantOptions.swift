import AppKit
import SwiftUI

enum AIService: String, CaseIterable, Codable {
    case codex, claude, gemini, openai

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
    func fields(key: String) -> [String: Any] {
        ["endpoint": address, "protocol": format.rawValue, "apiKey": key]
    }
}

// Only the endpoint and model choices go into defaults. Keys and drafts stay in the panel.
struct AssistantPreferences: Codable, Equatable {
    private struct Selection: Codable, Equatable {
        var model = ""
        var efforts: [String: String] = [:]
    }
    private static let key = "assistant.preferences"
    private var selections: [String: Selection] = [:]
    var service = AIService.codex
    var endpoint = APIEndpoint() {
        didSet {
            if oldValue != endpoint { selections.removeValue(forKey: AIService.openai.rawValue) }
        }
    }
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

// Settings opens the existing sheet in the frontmost editor. Credentials stay in that panel.
@MainActor final class AssistantPanel: ObservableObject {
    private weak var desk: Desk?
    private(set) var waitingForSheet = false
    @Published var root: URL?
    @Published var editingAPI = false

    var window: NSWindow? { (desk?.editor as? Editor.Coordinator)?.view?.window }

    func attach(_ desk: Desk, to preferences: EditorPreferences) {
        self.desk = desk
        preferences.assistantPanels.add(self)
        if preferences.configureOnLaunch {
            preferences.configureOnLaunch = false
            configure()
        }
    }

    func configure() {
        guard let desk else { return }
        window?.makeKeyAndOrderFront(nil)
        waitingForSheet = desk.panel != nil
        guard !waitingForSheet else { return }
        desk.focusMode = false
        root = desk.core.root
        editingAPI = true
    }

    func close() {
        waitingForSheet = false
        editingAPI = false
        root = nil
    }
}

struct APISettingsButton: View {
    @EnvironmentObject private var preferences: EditorPreferences
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(AIService.openai.title + "…") {
            let panels = preferences.assistantPanels.allObjects
            for window in NSApp.orderedWindows {
                if let panel = panels.first(where: { $0.window === window }) {
                    panel.configure()
                    return
                }
            }
            preferences.configureOnLaunch = true
            openWindow(id: "notes")
        }
    }
}

/// Model IDs and effort levels may be newer than the presets available locally.
struct AssistantChoice: NSViewRepresentable {
    let title: String
    let prompt: String
    let choices: [String]
    var allowsDefault = true
    @Binding var value: String
    @Environment(\.isEnabled) private var enabled

    func makeCoordinator() -> Coordinator { Coordinator($value) }
    func makeNSView(context: Context) -> NSComboBox {
        let field = NSComboBox(frame: .zero)
        field.delegate = context.coordinator
        field.isEditable = true
        field.completes = false
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }
    func updateNSView(_ field: NSComboBox, context: Context) {
        let owner = context.coordinator
        owner.selection = $value
        owner.applying = true
        defer { owner.applying = false }
        field.isEnabled = enabled
        field.setAccessibilityLabel(title)
        field.toolTip = title
        field.placeholderString = prompt
        guard (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return }
        let items = (allowsDefault ? [tr("Default")] : []) + choices
        if owner.items != items || owner.allowsDefault != allowsDefault {
            owner.items = items
            owner.allowsDefault = allowsDefault
            field.removeAllItems()
            field.addItems(withObjectValues: items)
        }
        if field.stringValue != value { field.stringValue = value }
    }

    @MainActor final class Coordinator: NSObject, NSComboBoxDelegate {
        var applying = false
        var items: [String] = []
        var allowsDefault = true
        var selection: Binding<String>
        init(_ selection: Binding<String>) { self.selection = selection }

        func comboBoxSelectionDidChange(_ note: Notification) {
            guard !applying, let field = note.object as? NSComboBox else { return }
            let index = field.indexOfSelectedItem
            guard items.indices.contains(index) else { return }
            selection.wrappedValue = allowsDefault && index == 0 ? "" : items[index]
        }
        func controlTextDidChange(_ note: Notification) {
            guard !applying, let field = note.object as? NSComboBox,
                  (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return }
            let text = field.stringValue
            selection.wrappedValue = allowsDefault && field.indexOfSelectedItem == 0 && text == items.first ? "" : text
        }
    }
}

struct APISettings: View {
    @Environment(\.dismiss) private var dismiss
    @State private var endpoint: APIEndpoint
    @State private var key: String
    @FocusState private var editingAddress: Bool
    let busy: Bool
    let apply: (APIEndpoint, String) -> Void

    init(endpoint: APIEndpoint, key: String, busy: Bool, apply: @escaping (APIEndpoint, String) -> Void) {
        _endpoint = State(initialValue: endpoint)
        _key = State(initialValue: key)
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
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(AIService.openai.title).font(.headline)
            Form {
                TextField(tr("API URL"), text: address)
                    .focused($editingAddress)
                    .onSubmit { editingAddress = false }
                    .autocorrectionDisabled()
                    .help(tr("Base URL or full endpoint URL"))
                Picker(tr("API Format"), selection: format) {
                    Text(verbatim: "Chat Completions").tag(APIEndpoint.Format.chat)
                    Text(verbatim: "Responses").tag(APIEndpoint.Format.responses)
                }.disabled(endpoint.fixedFormat != nil)
                SecureField(tr("API Key (optional)"), text: $key)
                    .help(tr("The key is cleared when you close the panel or change services."))
            }
            if !editingAddress && !endpoint.address.isEmpty && endpoint.components == nil {
                Text(tr("Enter an HTTP or HTTPS URL without credentials, query parameters or a fragment."))
                    .foregroundStyle(.danger).font(.callout)
            } else if endpoint.components?.scheme?.lowercased() == "http" && !key.isEmpty {
                Label(tr("HTTP sends the API key and messages without encryption."), systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.warning).font(.callout)
            }
            HStack {
                Spacer()
                Button(tr("Cancel")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(tr("Apply")) {
                    apply(endpoint, key.trimmingCharacters(in: .whitespacesAndNewlines))
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(busy || endpoint.components == nil)
            }
        }
        .padding(20)
        .frame(width: 460)
        .fixedSize(horizontal: false, vertical: true)
        .onAppear { editingAddress = endpoint.address.isEmpty }
    }
}
