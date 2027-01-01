import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The latest changes of a note. The text view forgets how to undo when another note comes to the
/// screen. These steps bring it back with the note, a pause in the typing at a time.
struct TextJournal {
    struct Step: Equatable {
        /// `new` begins here in the text after the step, and `old` was here before it.
        let location: Int
        let old, new: [UInt16]
        var size: Int { old.count + new.count }
        var inverse: Step { Step(location: location, old: new, new: old) }
    }
    static let longest = 200, largest = 200_000
    private(set) var steps: [Step] = []
    /// The text after the last step.
    private(set) var base: String
    private var size = 0
    private var latest: ContinuousClock.Instant?
    init(_ text: String) { base = text }

    /// Adds what a pause ended. Nothing in place of a change means that it was too large to keep.
    mutating func add(_ change: TextEdits.Change?, after text: String, at time: ContinuousClock.Instant = .now) {
        let before = base as NSString
        base = text
        guard let change, change.range.length <= Self.largest, NSMaxRange(change.range) <= before.length else {
            steps = []
            size = 0
            return
        }
        var old = [UInt16](repeating: 0, count: change.range.length)
        if !old.isEmpty { before.getCharacters(&old, range: change.range) }
        var step = Step(location: change.range.location, old: old, new: change.replacement)
        guard step.old != step.new else { return }
        let pause = latest.map { $0.duration(to: time) }
        latest = time
        if let last = steps.last {
            if step == last.inverse {
                steps.removeLast()
                size -= last.size
                return
            }
            // Words typed without a rest are one step.
            if step.old.isEmpty, last.old.isEmpty, step.location == last.location + last.new.count,
               last.new.count < 200, let pause, pause < .seconds(1) {
                steps.removeLast()
                size -= last.size
                step = Step(location: last.location, old: [], new: last.new + step.new)
            }
        }
        steps.append(step)
        size += step.size
        while steps.count > Self.longest || (size > Self.largest && !steps.isEmpty) { size -= steps.removeFirst().size }
    }
}

extension Desk {
    /// The steps of the other tabs, the note that was left last at the end. The text of each tells where the note is
    /// when another program moves it.
    struct KeptJournal {
        var path: String
        let version: String
        let journal: TextJournal
    }
    /// Another text comes to the screen.
    func turnJournal(to next: Note) {
        // The same text under a new name.
        if !note.version.isEmpty, next.version == note.version, journal.base == next.text { return }
        journals.removeAll { $0.path == note.path }
        // A note that gave its tab to another one is still on the way back.
        let path = note.path, reachable = tabs.contains(path) || (stack + ahead).contains { !$0.blank && $0.position.path == path }
        if !note.version.isEmpty, reachable, journal.base == note.text {
            journals.append(KeptJournal(path: note.path, version: note.version, journal: journal))
            if journals.count > 20 { journals.removeFirst() }
        }
        // Steps for a text that changed elsewhere since would write into the wrong places.
        let kept = journals.first { $0.path == next.path && $0.version == next.version && $0.journal.base == next.text }
        journals.removeAll { $0.path == next.path }
        journal = kept?.journal ?? TextJournal(next.text)
    }
}

@MainActor protocol JournalView: AnyObject {
    var undoing: UndoManager? { get }
    /// Puts the old text back. False where the text is not the one of the step.
    func takeBack(_ step: TextJournal.Step) -> Bool
}
extension JournalView {
    /// Gives the steps to the undo manager, each as one of its own.
    func offer(_ steps: [TextJournal.Step]) {
        guard !steps.isEmpty, let manager = undoing, manager.groupingLevel == 0 else { return }
        let grouped = manager.groupsByEvent
        manager.groupsByEvent = false
        for step in steps {
            manager.beginUndoGrouping()
            offer(step)
            manager.endUndoGrouping()
        }
        manager.groupsByEvent = grouped
    }
    private func offer(_ step: TextJournal.Step) {
        undoing?.registerUndo(withTarget: self) { view in
            // During an undo, this becomes the step that does it again.
            if view.takeBack(step) { view.offer(step.inverse) }
        }
    }
}

extension NSTextStorage {
    func reverse(_ step: TextJournal.Step, attributes: [NSAttributedString.Key: Any]) -> NSRange? {
        let place = NSRange(location: step.location, length: step.new.count)
        guard NSMaxRange(place) <= length else { return nil }
        var found = [UInt16](repeating: 0, count: place.length)
        if !found.isEmpty { mutableString.getCharacters(&found, range: place) }
        guard found == step.new else { return nil }
        replaceCharacters(in: place, with: NSAttributedString(string: String(decoding: step.old, as: UTF16.self), attributes: attributes))
        return NSRange(location: step.location + step.old.count, length: 0)
    }
}
