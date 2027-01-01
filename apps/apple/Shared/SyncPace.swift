import Foundation

/// What a window said about syncs that did not work, until one works.
struct SyncTrouble {
    /// The words of its notices.
    private(set) var told: Set<String> = []
    /// The connection is lost for now, and the next attempt can work without anybody.
    private(set) var passes = false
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
