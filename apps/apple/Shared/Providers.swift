import SwiftUI
import AuthenticationServices

private struct Login: Decodable {
    let url: URL
    let pending: String
    let user_code: String?
    let interval: Int?
}

struct Providers: View {
    @ObservedObject var desk: Desk
    @Environment(\.webAuthenticationSession) private var browser
    @Environment(\.openURL) private var openURL
    @State private var selected = "dropbox"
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
    private var hint: String {
        switch selected {
        case "github": return "非公開リポジトリ owner/repo"
        case "google", "box": return "許可したフォルダ ID"
        default: return "アプリ内フォルダ名"
        }
    }
    var body: some View {
        Section("外部サービス") {
            if let login, let code = login.user_code {
                Text("GitHub の確認コード　" + code).textSelection(.enabled)
                Button("GitHub を開く") { openURL(login.url) }
                Button("許可を確認") {
                    if enabledAt > Date() { desk.problem = "数秒待ってから確認してください"; return }
                    complete(login, callback: "")
                }
                Button("取消") { self.login = nil }
            } else {
                Picker("同期先", selection: $selected) {
                    ForEach(Self.services.keys.sorted(), id: \.self) { key in
                        Text(Self.services[key] ?? key).tag(key)
                    }
                }
                .onChange(of: selected) { _, service in
                    folder = ["dropbox", "onedrive"].contains(service) ? desk.core.name : ""
                }
                if let config = Self.clients[selected], !(config["client_id"] ?? "").isEmpty {
                    TextField(hint, text: $folder)
                    Text("本文・添付は提供元に送信され、GitHub では履歴に残ります。").font(.footnote)
                    Button("接続して内容を確認") { begin(config) }.disabled(folder.isEmpty)
                } else {
                    Text("このビルドではアプリ登録が未設定です。OS フォルダまたは Sanukite Server を利用できます。")
                        .font(.footnote)
                }
            }
        }
        .disabled(working || desk.busy)
        .onAppear { if folder.isEmpty { folder = desk.core.name } }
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
                let url = try await browser.authenticate(using: login.url, callbackURLScheme: "app.sanukite.oauth")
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
