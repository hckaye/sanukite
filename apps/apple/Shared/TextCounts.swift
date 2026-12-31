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
    /// Counts once the writing or the selecting rests, away from the main thread.
    func recount() {
        countJob?.cancel()
        let text = source, place = selection
        countJob = Task {
            do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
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
