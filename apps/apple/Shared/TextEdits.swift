import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

// TextKit reports UTF-16 positions. Preserve the common prefix and suffix of
// a burst of edits, including edits that touch a previously inserted section.
struct TextEdits {
    let originalLength: Int
    private(set) var length: Int
    private var prefix: Int
    private var suffix: Int
    private var changed = false
    private var valid = true
    var touched: Bool { changed || !valid }

    init(length: Int) {
        originalLength = length
        self.length = length
        prefix = length
        suffix = length
    }
    mutating func record(_ range: NSRange, delta: Int, newLength: Int) {
        guard valid, range.location != NSNotFound, range.location >= 0,
              range.location <= min(length, newLength), newLength - length == delta,
              range.length >= 0, range.length <= max(length, newLength) - range.location else {
            valid = false
            return
        }
        changed = true
        prefix = min(prefix, range.location)
        // Cover both pre- and post-edit extents, even if TextKit has widened
        // the range to include attribute changes during the same edit cycle.
        suffix = min(suffix, max(0, min(length, newLength) - NSMaxRange(range)))
        length = newLength
    }
    struct Change {
        let originalLength: Int
        let range: NSRange
        let replacement: [UInt16]

        func applying(to original: String) -> String? {
            // Work in code units so an edge through a combining sequence,
            // emoji or CRLF cannot normalize or truncate the adjacent text.
            var units = Array(original.utf16)
            guard units.count == originalLength else { return nil }
            units.replaceSubrange(range.location..<NSMaxRange(range), with: replacement)
            return String(decoding: units, as: UTF16.self)
        }
    }
    func change(in current: NSString) -> Change? {
        let count = length - prefix - suffix
        guard valid, changed, current.length == length, count >= 0, count <= 32_768,
              prefix + suffix <= originalLength else { return nil }
        var replacement = [UInt16](repeating: 0, count: count)
        if count > 0 {
            current.getCharacters(&replacement, range: NSRange(location: prefix, length: count))
        }
        return Change(originalLength: originalLength,
                      range: NSRange(location: prefix, length: originalLength - prefix - suffix),
                      replacement: replacement)
    }
}

extension NSTextStorage {
    /// Becomes another version of its text. Only what differs is replaced, so that the lines around it stay as they are.
    func become(_ text: String) {
        let now = Array(string.utf16), next = Array(text.utf16), shared = min(now.count, next.count)
        var start = 0, tail = 0
        while start < shared, now[start] == next[start] { start += 1 }
        guard start < max(now.count, next.count) else { return }
        while tail < shared - start, now[now.count - 1 - tail] == next[next.count - 1 - tail] { tail += 1 }
        // No letter is cut.
        if start > 0, UTF16.isLeadSurrogate(now[start - 1]) { start -= 1 }
        if tail > 0, UTF16.isTrailSurrogate(now[now.count - tail]) { tail -= 1 }
        replaceCharacters(in: NSRange(location: start, length: now.count - tail - start),
                          with: String(decoding: next[start..<(next.count - tail)], as: UTF16.self))
    }
}

// TextKit owns the live text, composition and Undo. Only read its storage on
// the main actor. An explicit save or navigation always wins over idle work.
@MainActor final class EditorBuffer: NSObject {
    private var edits = TextEdits(length: 0)
    /// The same since the last step of the journal. A composition is not a step before it ends.
    private var strokes = TextEdits(length: 0)
    private var job: Task<Void, Never>?
    private var sequence = 0

    func observe(_ storage: NSTextStorage) {
        NotificationCenter.default.addObserver(self, selector: #selector(edited(_:)),
            name: NSTextStorage.didProcessEditingNotification, object: storage)
        load(length: storage.length)
    }
    @objc private func edited(_ notification: Notification) {
        guard let storage = notification.object as? NSTextStorage,
              storage.editedMask.contains(.editedCharacters) else { return }
        sequence += 1
        edits.record(storage.editedRange, delta: storage.changeInLength, newLength: storage.length)
        strokes.record(storage.editedRange, delta: storage.changeInLength, newLength: storage.length)
    }
    /// Another text is in the view.
    func load(length: Int) {
        reset(length: length)
        strokes = TextEdits(length: length)
    }
    private func keepStep(_ desk: Desk, in storage: NSTextStorage) {
        guard strokes.touched else { return }
        desk.journal.add(strokes.change(in: storage.mutableString), after: desk.source)
        strokes = TextEdits(length: storage.length)
    }
    func reset(length: Int) {
        job?.cancel()
        job = nil
        edits = TextEdits(length: length)
    }
    func changed(_ desk: Desk, in storage: NSTextStorage, marked: Bool) {
        desk.composing = marked
        desk.changed()
        job?.cancel()
        if !marked { desk.followTyping { [weak storage] in storage?.string } }
        guard let owner = desk.editor else { return }
        let large = storage.length > Markdown.windowThreshold, document = desk.document
        job = Task { [weak self, weak desk, weak storage, weak owner] in
            do { try await Task.sleep(for: large ? .milliseconds(260) : .milliseconds(90)) }
            catch { return }
            guard let self, let desk, let storage, let owner, desk.editor === owner,
                  document == desk.document else { return }
            guard large, !desk.composing, let change = self.edits.change(in: storage.mutableString)
            else { desk.editor?.capture(); return }
            let previous = desk.source, sequence = self.sequence
            let updated = await Task.detached(priority: .userInitiated) { change.applying(to: previous) }.value
            guard !Task.isCancelled, desk.editor === owner, document == desk.document else { return }
            guard let updated, self.sequence == sequence, !desk.composing else { desk.editor?.capture(); return }
            self.reset(length: storage.length)
            desk.snapshot(updated, marked: false)
            self.keepStep(desk, in: storage)
        }
    }
    func capture(_ desk: Desk, in storage: NSTextStorage, marked: Bool) {
        guard desk.needsSnapshot || marked != desk.composing else { return }
        reset(length: storage.length)
        desk.snapshot(storage.string, marked: marked)
        guard !marked else { return }
        keepStep(desk, in: storage)
        desk.followTyping { [weak storage] in storage?.string }
    }
}
