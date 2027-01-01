import SwiftUI

/// A web or mail address of the note.
struct WebLink: Decodable {
    let address: String
    let start, end: Int
    /// Only addresses that a click may hand to the system.
    var url: URL? {
        guard let url = URL(string: address), ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") else { return nil }
        return url
    }
}

extension Markdown {
    /// A target as a person reads it: a note without its ending, a relative path without its first step.
    static func shownTarget(_ target: String) -> String {
        let link = target.hasPrefix("./") ? String(target.dropFirst(2)) : target
        let parts = link.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false)
        guard let file = parts.first, file.lowercased().hasSuffix(".md"), file.count > 3 else { return link }
        return String(file.dropLast(3)) + (parts.count > 1 ? "#" + String(parts[1]) : "")
    }
    func webLink(at offset: Int) -> WebLink? { web.first { $0.start <= offset && offset < $0.end } }
    /// The box of the task on the line of an offset.
    func box(onLineOf offset: Int, in text: NSString) -> Int? {
        guard offset <= text.length else { return nil }
        let line = text.lineRange(for: NSRange(location: offset, length: 0))
        return spans.first { $0.kind == "task" && $0.start >= line.location && $0.end <= NSMaxRange(line) && $0.end >= $0.start + 3 }
            .map { $0.end - 3 }
    }
}

extension Desk {
    /// Opens an address in the browser or the mail program of the system, after a click only.
    func open(_ link: WebLink) {
        guard let url = link.url else { return }
        browse(url)
    }
    static func openInSystem(_ url: URL) {
        #if os(iOS)
        UIApplication.shared.open(url)
        #else
        NSWorkspace.shared.open(url)
        #endif
    }
    /// Ticks a task or takes the tick away, in every view. The editor keeps the text and its undo
    /// also while the note is only read.
    func toggleTask(at offset: Int) -> Bool {
        guard ready, !busy, !composing, annotationsReady, let sourceEditor,
              let (range, value) = structure.taskAt(offset, in: source as NSString) else { return false }
        let page = pageIsCurrent ? reading : nil
        guard sourceEditor.tick(range, value) else { return false }
        keepReading(page?.replacing(range, with: value))
        return true
    }
    /// The task of the line with the caret, and nothing else.
    func tickTask() {
        takeWord()
        guard panel == nil, annotationsReady, let box = structure.box(onLineOf: selection.location, in: source as NSString) else { return }
        _ = toggleTask(at: box)
    }
    /// The link at the caret, or the task of its line, or the title of a callout that folds.
    func toggleOrFollow() {
        takeWord()
        guard ready, !busy, !composing, panel == nil, annotationsReady else { return }
        let caret = selection.location
        if let link = structure.links.first(where: { $0.start <= caret && caret <= $0.end }) { resolve(link.target) }
        else if let link = structure.web.first(where: { $0.start <= caret && caret <= $0.end }) { open(link) }
        else if let box = structure.box(onLineOf: caret, in: source as NSString) { _ = toggleTask(at: box) }
        else if let title = structure.callouts.first(where: { $0.title <= caret && caret < $0.body.location }) {
            (sourceEditor as? Editor.Coordinator)?.turn(title)
        }
    }
}
