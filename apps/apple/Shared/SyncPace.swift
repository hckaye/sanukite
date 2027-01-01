import Foundation
import Network

/// What a window said about syncs that did not work, until one works.
struct SyncTrouble {
    /// The words of its notices.
    private(set) var told: Set<String> = []
    /// The connection is lost for now, and the next attempt can work without anybody.
    private(set) var passes = false
    /// How long a window waits before it syncs again by itself.
    var pause: Duration { passes ? .seconds(30) : .seconds(90) }
    /// How long it waits until it looks again whether that time is over. Another sync can end meanwhile, and fail. Where
    /// nothing is to begin by itself, there is no hurry.
    static func rest(_ left: Duration, spare: Bool) -> Duration {
        spare ? .seconds(60) : max(.seconds(3), min(left, .seconds(30)))
    }
    /// Whether a failure needs a notice. Every save tries again, so the same words come once, and a connection that is
    /// lost for now is left to the state above the text. Who asked for the sync gets an answer.
    mutating func tells(_ error: Error, asked: Bool) -> Bool {
        passes = error is TemporaryFailure
        let words = error.localizedDescription
        guard asked || (!passes && !told.contains(words)) else { return false }
        told.insert(words)
        return true
    }
}

/// A sync that runs. All windows that show its vault share it.
@MainActor final class SyncRun {
    private static var running: [String: SyncRun] = [:]
    static func key(_ core: Core) -> String { core.root.standardizedFileURL.path }
    static func of(_ core: Core) -> SyncRun? { running[key(core)] }

    let id = UUID().uuidString
    let core: Core
    let provider: String
    /// Something was written that this sync can have passed already, so another one follows.
    var again = false
    private(set) var stopped = false

    init(_ core: Core, provider: String) {
        self.core = core
        self.provider = provider
        Self.running[Self.key(core)] = self
    }
    func end() {
        if Self.of(core) === self { Self.running[Self.key(core)] = nil }
    }
    /// What was not sent stays for the next sync.
    func stop() {
        guard !stopped else { return }
        stopped = true
        again = false
        Task {
            // The core may not have begun yet.
            while SyncRun.of(core) === self {
                let heard = try? await core.get(Bool.self, "cancelSync", ["syncId": id])
                if heard == true { return }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }
    /// A window went to another vault. The words that it left get some time to arrive, and nobody waits for that.
    func leave() {
        Task {
            try? await Task.sleep(for: .seconds(10))
            if !Desk.windows.allObjects.contains(where: { $0.syncRun === self }) { stop() }
        }
    }
}

/// What the system asks of work that nobody waits for.
@MainActor final class SystemWishes {
    static let shared = SystemWishes()
    private let monitor = NWPathMonitor()
    private var sparesData = false
    /// Low power mode is on, or low data mode for the network in use.
    var spare: Bool { sparesData || ProcessInfo.processInfo.isLowPowerModeEnabled }
    private init() {
        monitor.pathUpdateHandler = { @Sendable path in
            let spares = path.isConstrained
            Task { @MainActor in SystemWishes.shared.sparesData = spares }
        }
        monitor.start(queue: DispatchQueue(label: "app.sanukite.network"))
    }
}
