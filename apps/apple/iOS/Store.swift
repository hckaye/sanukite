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
        message = value ? "広告削除を購入済み" : ""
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
                if case .unverified = event { throw Failure("購入情報を検証できません") }
                if case .verified(let item) = event, item.productID == sku, item.revocationDate == nil { entitled = true }
            }
            guard generation == epoch else { return }
            if pending && !entitled { return }
            if !purchasing { apply(entitled) }
        } catch { message = "購入情報を確認できません。再度お試しください。" }
    }
    func restore() async {
        confirmed = false
        do { try await AppStore.sync(); await refresh() }
        catch { message = "復元を完了できませんでした" }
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
            case .success(.unverified): message = "検証を完了できませんでした"
            case .pending: pending = true; message = "購入の確定を待っています"
            case .userCancelled: message = "購入をキャンセルしました"; confirmed = true
            @unknown default: break
            }
        } catch { message = "購入を完了できませんでした" }
    }
    deinit { updates?.cancel() }
}

struct Advertising: View {
    @ObservedObject var store: Store
    var body: some View {
        Form {
            Section("広告の削除") {
                Text("買い切りで広告を削除します。同じ Apple Account で復元できます。Android には引き継がれません。")
                if store.removed { Text("購入済み") }
                else if let product = store.product {
                    Button("広告を削除　" + product.displayPrice) { Task { await store.buy() } }
                        .disabled(!store.confirmed || store.purchasing)
                } else { Text("現在ストアで購入できません。") }
                Button("購入を復元") { Task { await store.restore() } }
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
            Section("広告") {
                Text(sponsor)
                Text("無料版の共通スポンサー枠です。利用情報は使いません。").font(.footnote)
                Link("この広告を報告", destination: url)
            }
        }
    }
}
