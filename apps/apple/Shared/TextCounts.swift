import SwiftUI

/// The words and characters of a text, or of the selection in it.
struct TextCounts: Equatable {
    let words, characters: Int
    let selected: Bool

    /// Nil when it was given up for a newer count. The system tells Japanese words apart.
    static func of(_ text: String, selected: Bool = false) -> TextCounts? {
        var words = 0, characters = 0
        text.enumerateSubstrings(in: text.startIndex..., options: [.byWords, .substringNotRequired]) { _, _, _, stop in
            words += 1
            stop = Task.isCancelled
        }
        if Task.isCancelled { return nil }
        for character in text where !character.isNewline { characters += 1 }
        return TextCounts(words: words, characters: characters, selected: selected)
    }
    var label: String {
        selected ? tr("Selection · Words: {0} · Characters: {1}", words.formatted(), characters.formatted())
            : tr("Words: {0} · Characters: {1}", words.formatted(), characters.formatted())
    }
}

extension Desk {
    /// The selection is another one, or the keyboard came to it or left it.
    func countAgain() {
        if selection.length > 0 || counts?.selected == true { recount() }
    }
    /// What the count is about: the selection of a person. A search selects what it found too, and nobody writes there.
    var counted: NSRange { editor?.hasKeyboard == true ? selection : NSRange(location: 0, length: 0) }
    /// Counts once the writing or the selecting rests, away from the main thread.
    func recount() {
        countJob?.cancel()
        countJob = Task {
            do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
            let text = source, place = counted
            let count = Task.detached(priority: .utility) { () -> TextCounts? in
                guard place.length > 0 else { return TextCounts.of(text) }
                let whole = text as NSString
                return NSMaxRange(place) <= whole.length ? TextCounts.of(whole.substring(with: place), selected: true) : nil
            }
            let found = await withTaskCancellationHandler { await count.value } onCancel: { count.cancel() }
            if !Task.isCancelled, let found, found != counts { counts = found }
        }
    }
}
