import BackgroundTasks
import UIKit
import Combine
import Foundation

@MainActor final class SyncAppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        BackgroundSync.shared.register()
        return true
    }
}

extension SyncStatus {
    var allowsBackgroundSync: Bool {
        linked && !review && pendingDeletes == 0 && drafts == 0 && conflicts == 0
    }
}

@MainActor final class BackgroundSync: ObservableObject {
    static let shared = BackgroundSync()
    static let identifier = "app.sanukite.sync"
    private let key = "backgroundSyncVaults"
    private let desks = NSHashTable<Desk>.weakObjects()
    private var registered = false
    private var active: BGTask?
    private var worker: Task<Void, Never>?
    private var transfer: (core: Core, id: String, work: Task<Void, Error>)?
    @Published private(set) var unavailable = false
    @Published private var enabled = Set<String>()

    private init() {
        enabled = Set(UserDefaults.standard.stringArray(forKey: key) ?? [])
    }

    func register() {
        registered = BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.identifier, using: .main) { task in
            Task { @MainActor in BackgroundSync.shared.start(task) }
        }
    }

    func track(_ desk: Desk) { desks.add(desk) }

    // Only the name of a local vault is saved. Never retain a Files bookmark, URL or token here.
    static func localName(_ core: Core) -> String? {
        let name = core.root.lastPathComponent
        guard !core.external, !core.selectedFolder, !core.isScratch, !name.isEmpty, !name.hasPrefix("."),
              core.root.deletingLastPathComponent().standardizedFileURL.path == Core.local.standardizedFileURL.path
        else { return nil }
        return name
    }

    func isEnabled(_ core: Core) -> Bool {
        guard let name = Self.localName(core) else { return false }
        return enabled.contains(name)
    }

    func setEnabled(_ value: Bool, for core: Core) {
        guard let name = Self.localName(core), enabled.contains(name) != value else { return }
        if value { enabled.insert(name) }
        else {
            enabled.remove(name)
            if enabled.isEmpty || transfer?.core.root.path == core.root.path { stop() }
        }
        UserDefaults.standard.set(Array(enabled), forKey: key)
        schedule()
    }

    func schedule() {
        if enabled.isEmpty {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.identifier)
            unavailable = false
            return
        }
        guard registered, UIApplication.shared.backgroundRefreshStatus == .available else {
            unavailable = true
            return
        }
        let request = BGAppRefreshTaskRequest(identifier: Self.identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        do {
            try BGTaskScheduler.shared.submit(request)
            unavailable = false
        } catch { unavailable = true }
    }

    private func permits(_ core: Core) -> Bool {
        guard !Task.isCancelled, isEnabled(core), UIApplication.shared.applicationState == .background,
              UIApplication.shared.isProtectedDataAvailable else { return false }
        return desks.allObjects.allSatisfy { desk in
            desk.core.root.path != core.root.path ||
                (desk.ready && desk.syncPhase == .active && !desk.syncing && !desk.busy &&
                 !desk.hasUnfinishedEdits && !desk.sourceDirty)
        }
    }

    private func start(_ task: BGTask) {
        guard active == nil else { task.setTaskCompleted(success: false); return }
        active = task
        task.expirationHandler = { [weak task] in
            Task { @MainActor in
                guard let task, BackgroundSync.shared.active === task else { return }
                BackgroundSync.shared.stop()
            }
        }
        schedule()
        let deadline = Date(timeIntervalSinceNow: 23)
        worker = Task {
            var success = true
            for name in enabled.shuffled() {
                guard !Task.isCancelled else { return }
                guard deadline.timeIntervalSinceNow > 1 else { success = false; break }
                let core = Core(root: Core.local.appendingPathComponent(name), external: false)
                guard Self.localName(core) == name, permits(core) else { continue }
                do {
                    let token = try await Task.detached(priority: .utility) { () throws -> String? in
                        let file = try core.root.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                        guard file.isDirectory == true, file.isSymbolicLink != true else { return nil }
                        let status = try core.decoded(SyncStatus.self, "status", [:])
                        guard status.allowsBackgroundSync else { return nil }
                        return try Secret.get(core.root.path)
                    }.value
                    guard let token, permits(core), deadline.timeIntervalSinceNow > 1 else { continue }
                    let id = UUID().uuidString
                    let work = Task.detached(priority: .utility) {
                        try Task.checkCancellation()
                        _ = try core.process("sync", ["credentials": token, "background": true, "syncId": id,
                                                      "deadlineMs": Int64(deadline.timeIntervalSince1970 * 1000)])
                    }
                    transfer = (core, id, work)
                    try await work.value
                } catch { success = false }
                guard !Task.isCancelled else { return }
                transfer = nil
            }
            if !Task.isCancelled { finish(success: success) }
        }
    }

    func stop() {
        worker?.cancel()
        if let transfer {
            transfer.work.cancel()
            _ = try? transfer.core.process("cancelSync", ["syncId": transfer.id])
        }
        finish(success: false)
    }

    private func finish(success: Bool) {
        guard let task = active else { return }
        active = nil
        transfer = nil
        worker = nil
        task.expirationHandler = nil
        task.setTaskCompleted(success: success)
    }
}
