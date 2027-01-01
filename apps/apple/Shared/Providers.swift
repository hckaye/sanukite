import SwiftUI
import AuthenticationServices

private struct Login: Decodable {
    let url: URL
    let pending: String
    let user_code: String?
    let interval: Int?
}

extension WebAuthenticationSession {
    /// The page that a service answers with. Who closes the browser before that has decided so, and hears no error.
    @MainActor func answer(from page: URL) async throws -> URL {
        do { return try await authenticate(using: page, callbackURLScheme: "app.sanukite.oauth") }
        catch {
            if error.closesSignIn { throw CancellationError() }
            throw error
        }
    }
}

extension Error {
    var closesSignIn: Bool { (self as? ASWebAuthenticationSessionError)?.code == .canceledLogin }
}

struct Providers: View {
    @ObservedObject var desk: Desk
    @Environment(\.webAuthenticationSession) private var browser
    @Environment(\.openURL) private var openURL
    @State private var selected = Providers.enabled.first ?? ""
    @State private var folder = ""
    @State private var login: Login?
    @State private var enabledAt = Date.distantPast
    @State private var working = false
    static let services = ["dropbox": "Dropbox", "github": "GitHub", "onedrive": "OneDrive",
                                   "google": "Google Drive", "box": "Box"]
    private static let clients: [String: [String: String]] = {
        guard let url = Bundle.main.url(forResource: "providers", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let settings = try? JSONDecoder().decode([String: [String: String]].self, from: data)
        else { return [:] }
        return settings
    }()
    static let enabled = services.keys.filter { !(clients[$0]?["client_id"] ?? "").isEmpty }.sorted()
    private var hint: String {
        switch selected {
        case "github": return tr("Private repository (owner/repo)")
        case "google", "box": return tr("Folder ID")
        default: return tr("App Folder")
        }
    }
    var body: some View {
        Section(tr("External Services")) {
            if let login, let code = login.user_code {
                Text(tr("GitHub code: {0}", code)).textSelection(.enabled)
                Button(tr("Open GitHub")) { openURL(login.url) }
                Button(tr("Check Authorization")) {
                    if enabledAt > Date() { desk.problem = tr("Wait a few seconds before checking again."); return }
                    complete(login, callback: "")
                }
                Button(tr("Cancel")) { self.login = nil }
            } else {
                Picker(tr("Sync Destination"), selection: $selected) {
                    ForEach(Self.enabled, id: \.self) { key in
                        Text(Self.services[key] ?? key).tag(key)
                    }
                }
                .onChange(of: selected) { _, service in
                    folder = ["dropbox", "onedrive"].contains(service) ? desk.core.name : ""
                }
                if let config = Self.clients[selected], !(config["client_id"] ?? "").isEmpty {
                    TextField(hint, text: $folder)
                    Text(tr("Notes and attachments are sent to the provider. GitHub retains their history.")).font(.footnote)
                    Button(tr("Connect")) { begin(config) }.disabled(folder.isEmpty)
                }
            }
        }
        .disabled(working || desk.busy)
        .onAppear { if folder.isEmpty && ["dropbox", "onedrive"].contains(selected) { folder = desk.core.name } }
    }
    private func begin(_ settings: [String: String]) {
        working = true
        var input = settings
        input["root"] = folder
        input["provider"] = selected
        input["redirect_uri"] = "app.sanukite.oauth://callback"
        let current = desk.core, id = desk.syncID
        desk.perform {
            defer { working = false }
            let login = try await current.get(Login.self, "oauthBegin", ["settings": input])
            guard login.url.scheme == "https", desk.syncID == id, desk.panel == .sync else { return }
            if login.user_code != nil {
                enabledAt = Date().addingTimeInterval(Double(login.interval ?? 5))
                self.login = login
            } else {
                let url = try await browser.answer(from: login.url)
                if desk.syncID == id { complete(login, callback: url.absoluteString) }
            }
        }
    }
    private func complete(_ login: Login, callback: String) {
        desk.configureSync(provider: selected, destination: folder) { current in
            let account = try await current.get(Connected.self, "oauthComplete", [
                "pending": login.pending, "callback": callback, "review": true
            ])
            self.login = nil
            return account
        }
    }
}
