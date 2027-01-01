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
