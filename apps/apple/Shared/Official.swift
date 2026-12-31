import SwiftUI
import AuthenticationServices
#if os(iOS)
import StoreKit
#endif

private struct CloudConfig: Decodable {
    let endpoint: URL
    let oidc: [String: String]
    let monthly, annual, seller: String?
    let webMonthlyDisplay, webAnnualDisplay: String?
    static func load() -> Self? {
        guard let url = Bundle.main.url(forResource: "official", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let value = try? JSONDecoder().decode(Self.self, from: data),
              value.endpoint.scheme == "https", value.endpoint.host != nil,
              value.endpoint.query == nil, value.endpoint.fragment == nil,
              value.endpoint.user == nil, value.endpoint.password == nil else { return nil }
        return value
    }
}
private struct Challenge: Decodable { let url: URL; let pending: String }
private struct LoginToken: Codable { let token, refresh: String }
private struct Session: Codable { let id: UUID; let auth: LoginToken }
#if os(iOS)
private struct Reservation: Decodable {
    let account: UUID
    let source: String
    let reservedUntil: Int64
}
#endif
private struct Recovery: Codable { let account: UUID; let vault, key: String }
private struct NewKey: Decodable { let key: String }
#if os(macOS)
private struct Checkout: Decodable { let url: URL; let reference: String? }
#endif
private struct Account: Decodable {
    let account: UUID
    let expires: Double?
    let active: Bool
    let used: Int
    let storageNotice: String?
    let source: String?
}

private actor CloudAccess {
    let config: CloudConfig
    private var accountName: String { "official-account-" + config.endpoint.absoluteString }
    private var refreshing = false
    init(_ config: CloudConfig) { self.config = config }
    func stored() throws -> Bool { try Secret.get(accountName) != nil }
    func signOut() throws {
        try Secret.put(accountName, nil)
        try Secret.put("checkout-" + accountName, nil)
    }
    #if os(iOS)
    func reservePurchase(core: Core, expected: UUID) async throws {
        let session = try read(accountName, as: Session.self)
        guard session.id == expected else { throw Failure(tr("Sign in again.")) }
        let ticket = try await core.get(Reservation.self, "officialPreflight", [
            "endpoint": config.endpoint.absoluteString, "token": session.auth.token, "source": "apple"
        ])
        guard ticket.account == expected, ticket.source == "apple",
              Double(ticket.reservedUntil) > Date().timeIntervalSince1970 * 1000
        else { throw Failure(tr("Cannot verify purchase eligibility.")) }
    }
    #endif
    #if os(macOS)
    func hostedPage(core: Core, period: String?) async throws -> URL {
        let account = try await verify(core: core)
        let session = try read(accountName, as: Session.self)
        var fields = ["endpoint": config.endpoint.absoluteString, "token": session.auth.token]
        if let period {
            guard !account.active else { throw Failure(tr("Already subscribed.")) }
            fields["period"] = period
        }
        let result = try await core.get(Checkout.self, period == nil ? "officialManage" : "officialCheckout", fields)
        if let reference = result.reference { try Secret.put("checkout-" + accountName, reference) }
        return result.url
    }
    func verifyCheckout(core: Core) async throws -> Account {
        let existing = try await verify(core: core)
        guard !existing.active, let reference = try Secret.get("checkout-" + accountName) else { return existing }
        let result = try await verify(core: core, reference: reference)
        if result.active { try Secret.put("checkout-" + accountName, nil) }
        return result
    }
    #endif
    func delete(_ id: UUID, core: Core) async throws {
        let account = try await verify(core: core)
        let saved = try read(accountName, as: Session.self)
        guard account.account == id, saved.id == id else { throw Failure(tr("Verify the account to delete.")) }
        let result = try await core.get([String: Bool].self, "officialDelete", ["endpoint": config.endpoint.absoluteString,
            "token": saved.auth.token, "account": id.uuidString.lowercased()])
        guard result["deleting"] == true else { throw Failure(tr("Deletion could not be verified.")) }
        try signOut()
    }
    private func fetch(_ core: Core, _ token: String, reference: String?) async throws -> Account? {
        var input = ["endpoint": config.endpoint.absoluteString, "token": token]
        if let reference {
            #if os(iOS)
            input["source"] = "apple"
            #else
            input["source"] = "stripe"
            #endif
            input["reference"] = reference
        }
        do {
            return try await core.get(Account.self, reference == nil ? "officialAccount" : "officialSubscription", input)
        } catch is Unauthorized { return nil }
    }
    private func put(_ key: String, _ value: some Encodable) throws {
        try Secret.put(key, String(decoding: JSONEncoder().encode(value), as: UTF8.self))
    }
    private func read<T: Decodable>(_ key: String, as: T.Type) throws -> T {
        guard let value = try Secret.get(key) else { throw Failure(tr("Sign in to Sanukite Sync.")) }
        return try JSONDecoder().decode(T.self, from: Data(value.utf8))
    }
    func verify(core: Core, login: LoginToken? = nil, reference: String? = nil) async throws -> Account {
        guard !refreshing else { throw Failure(tr("Checking subscription…")) }
        refreshing = true
        defer { refreshing = false }
        let cached = try login == nil ? read(accountName, as: Session.self) : nil
        guard var auth = login ?? cached?.auth else { throw Failure(tr("Sign in to continue.")) }
        var response = try await fetch(core, auth.token, reference: reference)
        if response == nil && !auth.refresh.isEmpty {
            auth = try await core.get(LoginToken.self, "oidcRefresh", ["refresh": auth.refresh])
            response = try await fetch(core, auth.token, reference: reference)
        }
        guard let response, cached == nil || cached?.id == response.account else { throw Failure(tr("Sign in again.")) }
        try Task.checkCancellation()
        try put(accountName, Session(id: response.account, auth: auth))
        return response
    }
    func connect(_ core: Core, slot: String? = nil, key: String? = nil) async throws -> Connected {
        let account = try await verify(core: core)
        let session = try read(accountName, as: Session.self)
        let secretName = "official-vault-" + core.root.path
        let secret: Recovery
        if let slot, let key {
            guard account.active else { throw Failure(tr("Check your subscription.")) }
            secret = Recovery(account: account.account, vault: slot, key: key)
        } else {
            secret = try read(secretName, as: Recovery.self)
        }
        guard secret.account == session.id else { throw Failure(tr("This vault belongs to another account.")) }
        var input: [String: Any] = [
            "endpoint": config.endpoint.absoluteString, "token": session.auth.token,
            "vault": secret.vault, "key": secret.key
        ]
        let initial = slot != nil && key != nil
        if initial { input["review"] = true }
        try Task.checkCancellation()
        let accountData = try await core.get(Connected.self, "officialConnect", input)
        if initial { try put(secretName, secret) }
        return accountData
    }
}

@MainActor final class Official: ObservableObject {
    fileprivate let config = CloudConfig.load()
    fileprivate lazy var access = config.map(CloudAccess.init)
    @Published fileprivate var account: Account?
    @Published fileprivate var message = ""
    @Published private(set) var mayAdvertise = false
    #if os(iOS)
    @Published private(set) var products: [Product] = []
    @Published private(set) var preparing = false
    private var updates: Task<Void, Never>?
    #endif

    func start(core: Core) async {
        guard let access else { mayAdvertise = true; return }
        do {
            let loggedIn = try await access.stored()
            if loggedIn { try await verify(core: core) }
            else { mayAdvertise = true }
        } catch { mayAdvertise = false }
        #if os(iOS)
        guard let monthly = config?.monthly, let annual = config?.annual,
              !monthly.isEmpty, !annual.isEmpty, monthly != annual else { return }
        let ids = [monthly, annual]
        if updates == nil {
            updates = Task { [weak self] in
                for await event in StoreKit.Transaction.updates {
                    guard let self else { return }
                    if case .verified(let item) = event, ids.contains(item.productID) {
                        await self.claim(item, core: core)
                    }
                }
            }
        }
        products = (try? await Product.products(for: ids))?.filter { $0.type == .autoRenewable } ?? []
        #endif
    }
    fileprivate func verify(core: Core, login: LoginToken? = nil, reference: String? = nil) async throws {
        guard let access else { throw Failure(tr("Sanukite Sync is not configured.")) }
        mayAdvertise = false
        account = try await access.verify(core: core, login: login, reference: reference)
        mayAdvertise = account?.active == false
    }
    func renew(core: Core) async throws {
        guard let access else { throw Failure(tr("Sanukite Sync is not configured.")) }
        let account = try await access.connect(core)
        try Task.checkCancellation()
        let path = core.root.path
        try await Task.detached { try Secret.put(path, account.credentials) }.value
    }
    func refreshStorage(core: Core) async {
        guard account != nil else { return }
        try? await verify(core: core)
    }
    #if os(iOS)
    fileprivate func buy(_ product: Product, desk: Desk) async {
        guard !preparing, let access, let owner = account?.account, account?.active == false else { return }
        let core = desk.core
        preparing = true
        defer { preparing = false }
        message = ""
        do {
            try await verify(core: core)
            guard account?.account == owner, account?.active == false else { return }
            try await access.reservePurchase(core: core, expected: owner)
            try Task.checkCancellation()
            guard desk.core.root == core.root, desk.panel == .sync,
                  account?.account == owner, account?.active == false else { return }
            mayAdvertise = false
            let result = try await product.purchase(options: [.appAccountToken(owner)])
            switch result {
            case .success(.verified(let item)): await claim(item, core: core)
            case .success(.unverified): message = tr("Purchase verification failed.")
            case .pending: message = tr("Purchase pending")
            case .userCancelled: message = tr("Canceled")
            @unknown default: break
            }
        } catch is CancellationError { return }
        catch let error as Failure { message = error.localizedDescription }
        catch is Unauthorized { message = tr("Sign in again.") }
        catch { message = tr("Cannot verify subscription. Restore your purchase if already subscribed.") }
    }
    fileprivate func restore(core: Core) async {
        do {
            try await AppStore.sync()
            try await verify(core: core)
            for await event in StoreKit.Transaction.currentEntitlements {
                if case .verified(let item) = event,
                   item.productID == config?.monthly || item.productID == config?.annual {
                    await claim(item, core: core)
                }
            }
        } catch { message = tr("Sign in before restoring purchases.") }
    }
    private func claim(_ item: StoreKit.Transaction, core: Core) async {
        guard let owner = account?.account, item.appAccountToken == owner else {
            message = tr("Sign in with the account used for the purchase.")
            return
        }
        do {
            try await verify(core: core, reference: String(item.id))
            if account?.active == true || item.revocationDate != nil {
                await item.finish()
                message = ""
            }
        } catch { message = tr("Subscription unavailable. Try restoring it later.") }
    }
    #endif
}

private struct DeviceLogin: View {
    private struct Step: Decodable {
        let qr: Data?
        let url, user_code, pending, token, refresh: String?
        let interval: UInt64?
        let expires: TimeInterval?
    }
    let core: Core
    let cloud: Official
    let config: CloudConfig
    @Environment(\.dismiss) private var dismiss
    @State private var image: Image?
    @State private var instructions = ""
    @State private var failed = false
    @State private var request: Task<Void, Never>?

    var body: some View {
        VStack(spacing: 14) {
            Text(tr("Sign In with a QR Code")).font(.title2)
            ScrollView {
                if let image {
                    image.resizable().interpolation(.none).scaledToFit().frame(maxWidth: 260, maxHeight: 260)
                } else if !failed { ProgressView() }
                Text(instructions).multilineTextAlignment(.center).textSelection(.enabled)
            }
            Button(failed ? tr("Close") : tr("Cancel")) {
                request?.cancel()
                dismiss()
            }
        }.padding(24).frame(minWidth: 290)
        #if os(macOS)
        .frame(width: 410, height: 510)
        #endif
        .onAppear { request = Task { await authenticate() } }
        .onDisappear { request?.cancel() }
    }

    @MainActor private func authenticate() async {
        do {
            var fields = config.oidc
            fields["redirect_uri"] = "app.sanukite.oauth://callback"
            var step = try await core.get(Step.self, "oidcDeviceBegin", ["settings": fields])
            try Task.checkCancellation()
            guard let data = step.qr, let url = step.url, let code = step.user_code,
                  let expires = step.expires else { throw Failure(tr("Cannot fetch QR code.")) }
            #if os(iOS)
            guard let bitmap = UIImage(data: data) else { throw Failure(tr("Cannot display QR code.")) }
            image = Image(uiImage: bitmap)
            #else
            guard let bitmap = NSImage(data: data) else { throw Failure(tr("Cannot display QR code.")) }
            image = Image(nsImage: bitmap)
            #endif
            let time = Date(timeIntervalSince1970: expires).formatted(date: .omitted, time: .standard)
            instructions = tr("Scan on another device. Check the URL and code before approving.\n{0}\n{1} · Expires {2}", url, code, time)
            while let pending = step.pending, let interval = step.interval {
                try await Task.sleep(nanoseconds: interval * 1_000_000_000)
                step = try await core.get(Step.self, "oidcDevicePoll", ["pending": pending])
            }
            try Task.checkCancellation()
            guard let token = step.token, let refresh = step.refresh else { throw Failure(tr("Sign-in could not be verified.")) }
            try await cloud.verify(core: core, login: LoginToken(token: token, refresh: refresh))
            dismiss()
        } catch {
            if !Task.isCancelled {
                image = nil
                failed = true
                instructions = tr("Sign-in failed.")
            }
        }
    }
}

struct OfficialView: View {
    @ObservedObject var desk: Desk
    @ObservedObject var cloud: Official
    @Environment(\.webAuthenticationSession) private var browser
    @Environment(\.openURL) private var openURL
    @State private var slot = "1"
    @State private var key = ""
    @State private var reveal = false
    @State private var confirmed = false
    @State private var delete = false
    @State private var deviceLogin = false
    #if os(iOS)
    @State private var manage = false
    #endif
    var body: some View {
        if let config = cloud.config {
            Section("Sanukite Sync") {
                if let account = cloud.account {
                    if account.active {
                        Text(tr("Active · {0} MB / 5 GB", account.used / 1_000_000))
                        if let notice = account.storageNotice, !notice.isEmpty {
                            Text(verbatim: notice).font(.callout)
                        }
                        if let expiry = account.expires {
                            Text(tr("Expires {0}", Date(timeIntervalSince1970: expiry / 1000).formatted()))
                        }
                        #if os(iOS)
                        if account.source == "apple" {
                            Button(tr("Manage Subscription")) { manage = true }
                                .manageSubscriptionsSheet(isPresented: $manage)
                        }
                        #else
                        if account.source == "stripe" { Button(tr("Manage Subscription")) { hostedPage(nil) } }
                        #endif
                        if !desk.linked { keyEntry }
                    } else {
                        Text(tr("3 vaults, 5 GB total, up to 30 days of history, no ads."))
                        #if os(iOS)
                        if let seller = config.seller, !seller.isEmpty {
                            Text(tr("{0} · Renews automatically. Cancel in the App Store. Data is deleted 30 days after expiry. Backups expire within the following 30 days.", seller))
                            ForEach(cloud.products, id: \.id) { product in
                                Button(product.displayName + " · " + product.displayPrice) {
                                    Task { await cloud.buy(product, desk: desk) }
                                }.disabled(cloud.preparing)
                            }
                        }
                        #else
                        if let seller = config.seller, !seller.isEmpty,
                           let month = config.webMonthlyDisplay, let year = config.webAnnualDisplay {
                            Text(tr("{0} · Renews automatically. Cancel in Manage Subscription. Downloads remain available for 30 days after expiry. Backups expire within the following 30 days.", seller))
                            Button(tr("Monthly · {0}", month)) { hostedPage("month") }
                            Button(tr("Annual · {0}", year)) { hostedPage("year") }
                            Button(tr("Check Payment")) {
                                desk.perform { cloud.account = try await cloud.access?.verifyCheckout(core: desk.core) }
                            }
                        } else { Text(tr("Sign in with a subscribed account.")) }
                        #endif
                    }
                    #if os(iOS)
                    if cloud.preparing { ProgressView(tr("Checking availability…")) }
                    Button(tr("Restore Subscription")) { Task { await cloud.restore(core: desk.core) } }
                    #endif
                    if !desk.linked {
                        Button(tr("Sign Out")) {
                            desk.perform {
                                try await cloud.access?.signOut()
                                cloud.account = nil
                            }
                        }
                    }
                    Button(tr("Delete Account"), role: .destructive) { delete = true }
                        .confirmationDialog(tr("Delete your account and all vaults in the cloud?"),
                                            isPresented: $delete, titleVisibility: .visible) {
                            Button(tr("Delete Permanently"), role: .destructive) {
                                let id = desk.syncID, current = desk.core
                                desk.perform {
                                    try await cloud.access?.delete(account.account, core: current)
                                    cloud.account = nil
                                    if desk.syncID == id && desk.provider == "official" { desk.unlink() }
                                }
                            }
                        } message: {
                            Text(tr("This cannot be undone. Local notes will remain. Cancel automatic renewal separately in the store."))
                        }
                } else {
                    Button(tr("Sign In")) { login(config) }
                    if config.oidc["device_url"] != nil {
                        Button(tr("Sign In on Another Device")) { deviceLogin = true }
                            .sheet(isPresented: $deviceLogin) {
                                DeviceLogin(core: desk.core, cloud: cloud, config: config)
                            }
                    }
                }
                if !cloud.message.isEmpty { Text(cloud.message) }
            }
        }
    }
    #if os(macOS)
    private func hostedPage(_ period: String?) {
        desk.perform {
            guard let access = cloud.access else { return }
            let url = try await access.hostedPage(core: desk.core, period: period)
            openURL(url)
        }
    }
    #endif
    private func login(_ config: CloudConfig) {
        desk.perform {
            var fields = config.oidc
            fields["redirect_uri"] = "app.sanukite.oauth://callback"
            let request = try await desk.core.get(Challenge.self, "oidcBegin", ["settings": fields])
            guard request.url.scheme == "https" else { throw Failure(tr("Invalid sign-in address.")) }
            let reply = try await browser.authenticate(using: request.url, callbackURLScheme: "app.sanukite.oauth")
            let token = try await desk.core.get(LoginToken.self, "oidcComplete", [
                "pending": request.pending, "callback": reply.absoluteString
            ])
            try await cloud.verify(core: desk.core, login: token)
        }
    }
    @ViewBuilder private var keyEntry: some View {
        Picker(tr("Vault"), selection: $slot) {
            ForEach(["1", "2", "3"], id: \.self) { Text($0).tag($0) }
        }
        Text(tr("Use the original key for an existing vault. If you lose both your devices and your key, no one can recover your data."))
        SecureField(tr("Recovery Key"), text: $key).onChange(of: key) { _, _ in confirmed = false }
        Button(tr("Generate Key for New Vault")) {
            desk.perform {
                let result = try await desk.core.get(NewKey.self, "officialKey")
                key = result.key
                reveal = true
            }
        }
        if reveal { Text(key).textSelection(.enabled) }
        Toggle(tr("I saved a copy of the recovery key."), isOn: $confirmed)
        Button(tr("Review Encryption")) {
            guard let access = cloud.access else { return }
            let target = slot, recovery = key
            desk.configureSync(provider: "official", destination: "Vault " + target) { current in
                let connected = try await access.connect(current, slot: target, key: recovery)
                key = ""
                return connected
            }
        }.disabled(!confirmed || key.isEmpty || desk.busy)
    }
}
