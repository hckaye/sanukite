import SwiftUI

/// The part of the note that is on the screen, by its heading. Only the outline listens to it, since it changes
/// while the page scrolls.
@MainActor final class PagePart: ObservableObject {
    /// The place in the list of headings, or nil where the first one is still below the page.
    @Published private(set) var heading: Int?
    /// The heading that a person went to. It stays the present one until a hand moves the page.
    private var chosen: Int?

    func choose(_ offset: Int, of headings: [Heading]) {
        chosen = offset
        saw(offset, byHand: false, headings)
    }
    /// `end` is the last place on the page. Above the first heading that one is the present one as soon as it can be
    /// seen, and so it is at the top of a short note.
    func saw(_ offset: Int, byHand: Bool, _ headings: [Heading], end: Int? = nil) {
        if byHand { chosen = nil }
        let place = chosen ?? offset, after = headings.firstPlace { $0.start > place }
        let begins = after == 0 && (headings.first?.start ?? .max) <= (end ?? -1)
        let next = after > 0 ? after - 1 : begins ? 0 : nil
        if heading != next { heading = next }
    }
    /// The text changes.
    func forget() { chosen = nil }
    /// Another note comes.
    func clear() {
        chosen = nil
        if heading != nil { heading = nil }
    }
}

/// The text and the reading view beside it scroll together. The one that is moved leads, and what the other one does
/// then is only an answer.
@MainActor final class SplitScroll {
    weak var preview: EditorLink?
    private var answers: [Bool: Date] = [:]

    /// Whether a movement of one side goes on to the other. The text is where somebody writes, so only a hand on the
    /// reading view moves it.
    func leads(preview: Bool, byHand: Bool, at time: Date = Date()) -> Bool {
        if byHand {
            answers[preview] = nil
            return true
        }
        guard !preview else { return false }
        return answers[preview].map { time >= $0 } ?? true
    }
    func answered(preview: Bool, at time: Date = Date()) { answers[preview] = time.addingTimeInterval(0.4) }
}

extension Desk {
    /// The reading view stands beside the text.
    var isSplit: Bool { wide && splitPreview && !focusMode }
    func sideMoved(preview: Bool, byHand: Bool, to spot: PageSpot?) {
        guard isSplit, let spot, scrolling.leads(preview: preview, byHand: byHand),
              let other = preview ? editor : scrolling.preview else { return }
        scrolling.answered(preview: !preview)
        other.follow(spot)
    }
}

extension NotePage {
    /// The place that stands for what is read: the first line at the top of the note, and further down one a quarter
    /// below the edge. At the very end of the note it is the last line.
    var partOnScreen: Int? {
        guard pageHeight > 1, let layout = textLayoutManager else { return nil }
        func offset(_ place: NSTextLocation) -> Int { layout.offset(from: layout.documentRange.location, to: place) }
        let ends = pageTop > 1 && pageTop >= lastTop - 1
        if ends { return offset(layout.documentRange.endLocation) }
        let below = min(max(pageTop, 0), pageHeight / 4)
        guard let fragment = layout.textLayoutFragment(for: CGPoint(x: 0, y: max(0, pageTop + below - textTop))) else { return nil }
        return offset(fragment.rangeInElement.location)
    }
    /// The place where the last line on the page begins, or the end of a text that ends before it.
    var endOnScreen: Int? {
        guard pageHeight > 1, let layout = textLayoutManager else { return nil }
        let last = layout.textLayoutFragment(for: CGPoint(x: 0, y: max(0, pageTop + pageHeight - textTop - 1)))
        return layout.offset(from: layout.documentRange.location, to: last?.rangeInElement.location ?? layout.documentRange.endLocation)
    }
}

extension Editor.Coordinator {
    /// Tells the outline and the view beside this one where the page is, once for each frame.
    func pageMoved() {
        guard moveTask == nil else { return }
        moveTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(16))
            guard let self else { return }
            self.moveTask = nil
            guard let page = self.hold.page, self.document == self.desk.document, !self.covered, page.pageHeight > 1 else { return }
            @MainActor func source(_ place: Int) -> Int { self.reading?.sourceRange(NSRange(location: place, length: 0)).location ?? place }
            let byHand = page.handMoves
            if !self.preview, self.desk.looksReady, let place = page.partOnScreen {
                self.desk.part.saw(source(place), byHand: byHand, self.desk.structure.headings, end: page.endOnScreen.map { source($0) })
            }
            guard self.desk.isSplit, let top = page.spot(withCaret: false) else { return }
            self.desk.sideMoved(preview: self.preview, byHand: byHand, to: PageSpot(line: source(top.line), below: top.below))
        }
    }
    /// The other side moved.
    func follow(_ spot: PageSpot) {
        guard document == desk.document, !covered else { return }
        hold.stay(spot, reading: reading, enough: 4)
    }
}
