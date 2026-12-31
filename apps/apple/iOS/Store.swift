import SwiftUI
import StoreKit

@MainActor final class Store: ObservableObject {
    private let sku = "app.sanukite.removeads"
    private let cache = "store.removeAds"
    private var updates: Task<Void, Never>?
    private var generation = 0
    private var pending = false
    @Published private(set) var removed = UserDefaults.standard.bool(forKey: "store.removeAds")
    @Published private(set) var confirmed = false
    @Published private(set) var product: Product?
    @Published private(set) var message = ""
    @Published private(set) var purchasing = false

    func start() {
        if updates == nil {
            updates = Task { [weak self] in
                for await event in StoreKit.Transaction.updates {
                    guard let self else { return }
                    if case .verified(let transaction) = event, transaction.productID == self.sku {
                        self.apply(transaction.revocationDate == nil)
                        await transaction.finish()
                    } else if case .unverified = event {
                        self.confirmed = false
                    }
                }
            }
        }
        Task { await refresh() }
    }
    private func apply(_ value: Bool) {
        generation += 1
        pending = false
        removed = value
        UserDefaults.standard.set(value, forKey: cache)
        confirmed = true
        message = value ? tr("Ads removed") : ""
    }
    private func refresh() async {
        generation += 1
        let epoch = generation
        confirmed = false
        do {
            let products = try await Product.products(for: [sku])
            guard generation == epoch, let item = products.first(where: { $0.id == sku && $0.type == .nonConsumable }) else { return }
            product = item
            var entitled = false
            for await event in StoreKit.Transaction.currentEntitlements {
                if case .unverified = event { throw Failure(tr("Cannot verify purchase.")) }
                if case .verified(let item) = event, item.productID == sku, item.revocationDate == nil { entitled = true }
            }
            guard generation == epoch else { return }
            if pending && !entitled { return }
            if !purchasing { apply(entitled) }
        } catch { message = tr("Cannot verify purchase.") }
    }
    func restore() async {
        confirmed = false
        do { try await AppStore.sync(); await refresh() }
        catch { message = tr("Restore failed.") }
    }
    func buy() async {
        guard let product, confirmed, !removed, !purchasing else { return }
        generation += 1
        purchasing = true
        confirmed = false
        defer { purchasing = false }
        do {
            let result = try await product.purchase()
            switch result {
            case .success(.verified(let item)):
                guard item.productID == sku, item.revocationDate == nil else { return }
                apply(true)
                await item.finish()
            case .success(.unverified): message = tr("Verification failed.")
            case .pending: pending = true; message = tr("Purchase pending")
            case .userCancelled: message = tr("Purchase canceled."); confirmed = true
            @unknown default: break
            }
        } catch { message = tr("Purchase failed.") }
    }
    deinit { updates?.cancel() }
}

struct Advertising: View {
    @ObservedObject var store: Store
    var body: some View {
        Form {
            Section(tr("Remove Ads")) {
                Text(tr("One-time purchase. Restore with the same Apple Account. Not valid on Android."))
                if store.removed { Text(tr("Purchased")) }
                else if let product = store.product {
                    Button(tr("Remove Ads · {0}", product.displayPrice)) { Task { await store.buy() } }
                        .disabled(!store.confirmed || store.purchasing)
                } else { Text(tr("Purchases unavailable.")) }
                Button(tr("Restore Purchases")) { Task { await store.restore() } }
                if !store.message.isEmpty { Text(store.message).foregroundStyle(.secondary) }
            }
        }
    }
}

struct Sponsor: View {
    @ObservedObject var store: Store
    @ObservedObject var cloud: Official
    var body: some View {
        if cloud.mayAdvertise && store.confirmed && !store.removed && !store.purchasing,
           let sponsor = Bundle.main.object(forInfoDictionaryKey: "Sponsor") as? String, !sponsor.isEmpty,
           let contact = Bundle.main.object(forInfoDictionaryKey: "SponsorReport") as? String,
           let url = URL(string: "mailto:" + contact), !contact.isEmpty {
            Section(tr("Ads")) {
                Text(sponsor)
                Link(tr("Report Ad"), destination: url)
            }
        }
    }
}
