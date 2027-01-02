import GameController
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The keys of a real keyboard. The one on the screen comes up for nobody who only opens a note.
@MainActor enum RealKeys {
    /// Somebody has written with them since the app began.
    static var used = false
    static var ready: Bool { used && GCKeyboard.coalesced != nil }
}

/// A hardware keyboard formats the text and moves through the open link candidates. An on-screen
/// Return stays a line break there.
private final class NoteTextView: UITextView {
    weak var desk: Desk?
    /// Makes the text larger or smaller by steps, or gives it the default size for 0.
    var resize: ((Int) -> Void)?
    /// Takes the page on the clipboard as Markdown. False where the plain text is pasted.
    var pastePage: (() -> Bool)?
    /// Escape goes back one step.
    var escape: (() -> Void)?
    /// Goes to the next title that folds, or to the one before, or folds it for 0. Only while the text is read.
    var fold: ((Int) -> Void)?
    var hasFolds = false
    /// The widest line, or nil where the lines are as wide as the view. The column stands in its middle.
    var column: CGFloat? { didSet { if column != oldValue { setNeedsLayout() } } }
    /// The keyboard or a bar takes a part of the page. It gets the height from before.
    var shrunk: ((CGFloat) -> Void)?
    private var height: CGFloat = 0
    /// The last key of a hardware keyboard. After a tap the page stays as it is.
    private var lastKey = Date.distantPast
    var hasKeys: Bool { Date().timeIntervalSince(lastKey) < 1 }
    /// The view came into a window.
    var arrived: (() -> Void)?
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { arrived?() }
    }
    override func layoutSubviews() {
        let side = max(18, column.map { ((bounds.width - $0) / 2).rounded(.down) } ?? 18)
        if textContainerInset.left != side { textContainerInset = UIEdgeInsets(top: 20, left: side, bottom: 32, right: side) }
        // The system keeps the caret out of this room, so the line that is written has two lines below it.
        let room = min(48, (bounds.height / 4).rounded(.down))
        if contentInset.bottom != room { contentInset.bottom = room }
        super.layoutSubviews()
        let before = height
        height = bounds.height
        if before > height { shrunk?(before) }
    }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        lastKey = Date()
        RealKeys.used = true
        super.pressesBegan(presses, with: event)
    }

    /// The keys that this view takes itself, as the person has set them.
    private var ownKeys: [UIKeyCommand] = []
    func setKeys(_ preferences: EditorPreferences) {
        let sizes: [(AppCommand, Int)] = [(.larger, 1), (.smaller, -1), (.usualSize, 0)]
        ownKeys = sizes.compactMap { command, steps in
            own(preferences.chord(for: command.rawValue), command.rawValue, #selector(changeSize(_:)), steps)
        }
        guard desk != nil else { return }
        ownKeys += NoteStyle.allCases.compactMap { style in
            own(preferences.chord(for: style.name), style.name, #selector(applyFormat(_:)), style.rawValue)
        }
        for (command, action) in [(AppCommand.lineUp, "lineUp"), (AppCommand.lineDown, "lineDown")] {
            if let key = own(preferences.chord(for: command.rawValue), command.rawValue, #selector(applyFormat(_:)), action) { ownKeys.append(key) }
        }
        if preferences.isFree(.tick) {
            // Without a name, since the list that the system shows has the command already.
            let key = UIKeyCommand(title: "", action: #selector(tickTask), input: KeyChord.tick.key, modifierFlags: KeyChord.tick.flags)
            key.wantsPriorityOverSystemBehavior = true
            ownKeys.append(key)
        }
        ownKeys += [own(KeyChord("\t", .shift), "Outdent", #selector(applyFormat(_:)), "outdent"),
                    own(preferences.chord(for: AppCommand.toggle.rawValue), AppCommand.toggle.rawValue, #selector(followOrTick), "")]
            .compactMap { $0 }
    }

    private func own(_ chord: KeyChord, _ name: String, _ action: Selector, _ value: Any) -> UIKeyCommand? {
        guard let input = chord.input else { return nil }
        let command = UIKeyCommand(title: tr(name), action: action, input: input, modifierFlags: chord.flags, propertyList: value)
        command.wantsPriorityOverSystemBehavior = true
        return command
    }

    override var keyCommands: [UIKeyCommand]? {
        let own = (super.keyCommands ?? []) + ownKeys
        // An input method needs the key itself.
        guard markedTextRange == nil else { return own }
        guard let desk, desk.canChoose(at: selectedRange) else {
            let back = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(goBack))
            back.wantsPriorityOverSystemBehavior = true
            guard !isEditable, hasFolds else { return own + [back] }
            let folds: [(String, UIKeyModifierFlags, Int)] = [("\t", [], 1), ("\t", .shift, -1), ("\r", [], 0), (" ", [], 0)]
            return own + [back] + folds.map { input, flags, step -> UIKeyCommand in
                let command = UIKeyCommand(title: "", action: #selector(foldKey(_:)), input: input, modifierFlags: flags, propertyList: step)
                command.wantsPriorityOverSystemBehavior = true
                return command
            }
        }
        let keys = [(UIKeyCommand.inputDownArrow, #selector(chooseNext)), (UIKeyCommand.inputUpArrow, #selector(choosePrevious)),
                    ("\r", #selector(acceptChosen)), (UIKeyCommand.inputEscape, #selector(closeCandidates))]
        return keys.map { input, action in
            let command = UIKeyCommand(input: input, modifierFlags: [], action: action)
            command.wantsPriorityOverSystemBehavior = true
            return command
        } + own
    }
    @objc private func applyFormat(_ command: UIKeyCommand) {
        guard let action = command.propertyList as? String, markedTextRange == nil else { return }
        _ = desk?.format(action, at: selectedRange, in: textStorage.mutableString)
    }
    // A text view offers Paste for words only.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), isEditable, desk != nil, UIPasteboard.general.hasImages { return true }
        if action == #selector(pasteAndMatchStyle(_:)), desk != nil {
            // Without a form to lose, the menu of a finger has one item less.
            let board = UIPasteboard.general
            return isEditable && board.hasStrings && (RealKeys.ready || board.contains(pasteboardTypes: [UTType.html.identifier]))
        }
        return super.canPerformAction(action, withSender: sender)
    }
    override func paste(_ sender: Any?) {
        let sources = isEditable && desk != nil && markedTextRange == nil ? AttachmentSource.fromClipboard() : []
        if let desk, !sources.isEmpty { desk.attach(sources) }
        else if !isEditable || markedTextRange != nil || pastePage?() != true { super.paste(sender) }
    }
    // This view keeps no form of a text, so its own paste brings the words alone.
    override func pasteAndMatchStyle(_ sender: Any?) { super.paste(sender) }
    @objc private func followOrTick() { desk?.toggleOrFollow() }
    @objc private func tickTask() { desk?.tickTask() }
    @objc private func changeSize(_ command: UIKeyCommand) {
        if let steps = command.propertyList as? Int { resize?(steps) }
    }
    @objc func pinched(_ pinch: UIPinchGestureRecognizer) {
        guard pinch.state == .changed, abs(pinch.scale - 1) > 0.1 else { return }
        resize?(pinch.scale > 1 ? 1 : -1)
        pinch.scale = 1
    }
    @objc private func chooseNext() { _ = desk?.stepMatching(1, at: selectedRange) }
    @objc private func choosePrevious() { _ = desk?.stepMatching(-1, at: selectedRange) }
    @objc private func acceptChosen() { _ = desk?.completeChosen(at: selectedRange) }
    @objc private func closeCandidates() { _ = desk?.closeMatching() }
    @objc private func goBack() {
        // The list can still be that of the letter before.
        if desk?.closeMatching() != true { escape?() }
    }
    @objc private func foldKey(_ command: UIKeyCommand) {
        if let step = command.propertyList as? Int { fold?(step) }
    }
}

extension NoteTextView: NotePage {
    var pageTop: CGFloat { contentOffset.y + adjustedContentInset.top }
    var pageHeight: CGFloat { bounds.height - adjustedContentInset.top - (adjustedContentInset.bottom - contentInset.bottom) }
    var lastTop: CGFloat { contentSize.height + contentInset.bottom - pageHeight }
    var textTop: CGFloat { textContainerInset.top }
    var textLeft: CGFloat { textContainerInset.left }
    var caretPlace: Int { NSMaxRange(selectedRange) }
    var handMoves: Bool { isDragging || isDecelerating }
    func turn(to top: CGFloat) {
        setContentOffset(CGPoint(x: contentOffset.x, y: top - adjustedContentInset.top), animated: false)
    }
}

struct Editor: UIViewRepresentable {
    @ObservedObject var desk: Desk
    @EnvironmentObject private var preferences: EditorPreferences
    @Environment(\.dynamicTypeSize) private var dynamicType
    var preview = false
    var reading: EmbeddedReading? = nil
    func makeCoordinator() -> Coordinator { Coordinator(desk, preview: preview) }
    func makeUIView(context: Context) -> UITextView {
        let editor = NoteTextView(usingTextLayoutManager: true)
        if !preview && reading == nil { editor.desk = desk }
        editor.resize = { [weak preferences = self.preferences, weak desk = self.desk] in preferences?.resizeText($0, telling: desk) }
        editor.addGestureRecognizer(UIPinchGestureRecognizer(target: editor, action: #selector(NoteTextView.pinched(_:))))
        editor.delegate = context.coordinator
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        editor.addGestureRecognizer(tap)
        context.coordinator.arrowTap.addTarget(context.coordinator, action: #selector(Coordinator.arrowTapped(_:)))
        context.coordinator.arrowTap.delegate = context.coordinator
        editor.addGestureRecognizer(context.coordinator.arrowTap)
        editor.font = preferences.typography.font
        editor.adjustsFontForContentSizeCategory = true
        editor.isFindInteractionEnabled = true
        editor.backgroundColor = .clear
        editor.keyboardDismissMode = .interactive
        editor.smartQuotesType = .no
        editor.smartDashesType = .no
        // A format takes exactly its marks away, not a space beside them.
        editor.smartInsertDeleteType = .no
        editor.textContainerInset = UIEdgeInsets(top: 20, left: 18, bottom: 32, right: 18)
        editor.shrunk = { [weak coordinator = context.coordinator] in coordinator?.shrunk(from: $0) }
        editor.escape = { [weak coordinator = context.coordinator] in coordinator?.stepBack() }
        editor.fold = { [weak coordinator = context.coordinator] step in
            if step == 0 { _ = coordinator?.turnChosenFold() } else { _ = coordinator?.stepFold(step) }
        }
        if preview { desk.scrolling.preview = context.coordinator } else { desk.editor?.capture() }
        context.coordinator.view = editor
        context.coordinator.hold.page = editor
        (editor.textLayoutManager?.textContentManager as? NSTextContentStorage)?.delegate = context.coordinator.glyphs
        editor.textLayoutManager?.delegate = context.coordinator.glyphs
        if preview {
            editor.isEditable = false
        } else if reading != nil {
            editor.isEditable = false
            desk.reader = context.coordinator
        } else {
            context.coordinator.buffer.observe(editor.textStorage)
            editor.pastePage = { [weak coordinator = context.coordinator] in coordinator?.pastePage() ?? false }
            editor.addInteraction(UIDropInteraction(delegate: context.coordinator))
            // A large iPhone gets another view for the text when it turns. It goes on with the keyboard of the one
            // before, which has no time to tell that it lost it.
            if desk.editorFocused { context.coordinator.typedOn = desk.document }
            editor.arrived = { [weak coordinator = context.coordinator] in coordinator?.takeKeyboardBack() }
            desk.editor = context.coordinator
        }
        return editor
    }
    static func dismantleUIView(_ editor: UITextView, coordinator: Coordinator) {
        coordinator.capture()
        coordinator.scrollTask?.cancel()
        coordinator.moveTask?.cancel()
        coordinator.stopSearch()
        coordinator.hold.release()
        editor.delegate = nil
    }
    func updateUIView(_ editor: UITextView, context: Context) {
        let coordinator = context.coordinator
        guard editor.markedTextRange == nil else { return }
        editor.accessibilityLabel = preview ? tr("Preview") : tr("Note Body")
        coordinator.applying = true
        defer { coordinator.applying = false }
        let updated = coordinator.reading?.id != reading?.id
        let arranged = coordinator.arrange(editor, preferences) || coordinator.dynamicType != dynamicType
        if preview {
            if !desk.composing, !desk.needsSnapshot { showPreview(editor, coordinator, again: updated || arranged) }
            return
        }
        // Another version of the reading view, with other notes in it, stays where the last one was.
        let stay = updated && coordinator.document == desk.document && coordinator.loaded == desk.textGeneration
            ? coordinator.spot : nil
        coordinator.reading = reading
        let covered = reading == nil && desk.mode == .read && desk.reading != nil
        let uncovered = coordinator.covered && !covered
        // The reading view that covers the text begins where the text stands.
        if covered, let place = coordinator.spot { desk.spot = place }
        let moved = coordinator.document != desk.document, fresh = moved || updated || uncovered
        coordinator.covered = covered
        if fresh {
            let newText = coordinator.loaded != desk.textGeneration
            coordinator.document = desk.document
            if newText || updated {
                coordinator.loaded = desk.textGeneration
                // The same note with other notes in it, or with another tick.
                if let reading, !newText { editor.textStorage.become(reading.text) } else { editor.text = reading?.text ?? desk.source }
                if reading == nil {
                    editor.undoManager?.removeAllActions()
                    coordinator.buffer.load(length: editor.textStorage.length)
                    coordinator.offer(desk.journal.steps)
                }
            }
            let selected = reading?.displayRange(desk.selection) ?? desk.selection
            editor.selectedRange = selected
            if let stay { coordinator.hold.stay(stay, reading: reading) }
            else { coordinator.hold.land(desk, reading: reading, newText: newText) }
        }
        coordinator.keepPlace(besides: [desk.splitPreview, desk.focusMode])
        let editable = reading == nil && desk.editable
        // With real keys, the text of a note that somebody opened takes them at once, as on a Mac.
        if moved, reading == nil, desk.takesKeyboard, !desk.sheetStands, RealKeys.ready { coordinator.typedOn = desk.document }
        if editor.isEditable != editable {
            // A command that saves first takes the keyboard for that time only.
            if !editable && desk.busy && editor.isFirstResponder { coordinator.typedOn = desk.document }
            editor.isEditable = editable
        }
        if editable && editor.window != nil { coordinator.takeKeyboardBack() }
        // Looks that are on their way with the last key come without a page of plain text before them, also in another view.
        if !fresh && !arranged && desk.mode != .source && !desk.looksReady
            && coordinator.typography == preferences.typography { return }
        if fresh || arranged || coordinator.mode != desk.mode || coordinator.lastPaint != desk.paint ||
            coordinator.typography != preferences.typography {
            coordinator.typography = preferences.typography
            coordinator.dynamicType = dynamicType
            // The line with the caret stays in its place while the marks around it come and go.
            let writes = coordinator.mode != .read && reading == nil
            coordinator.mode = desk.mode
            coordinator.lastPaint = desk.paint
            coordinator.decorate(keepingCaret: writes)
            coordinator.offerFolds()
        }
    }
    /// The reading view beside the text. It follows each pause in the typing.
    private func showPreview(_ editor: UITextView, _ coordinator: Coordinator, again: Bool) {
        guard again || coordinator.document != desk.document || coordinator.lastPaint != desk.paint
                || coordinator.typography != preferences.typography else { return }
        let place = coordinator.spot
        let switched = coordinator.loaded != desk.textGeneration, moved = coordinator.document != desk.document
        coordinator.reading = reading
        coordinator.document = desk.document
        coordinator.loaded = desk.textGeneration
        coordinator.lastPaint = desk.paint
        coordinator.typography = preferences.typography
        coordinator.dynamicType = dynamicType
        coordinator.mode = .read
        let content = reading?.text ?? desk.source
        if switched { editor.text = content } else { editor.textStorage.become(content) }
        if moved || switched { coordinator.hold.land(desk, reading: reading, newText: switched) }
        else if let place { coordinator.hold.stay(place, reading: reading, enough: 8) }
        coordinator.decorate()
        coordinator.offerFolds()
    }
    @MainActor final class Coordinator: NSObject, UITextViewDelegate, UIGestureRecognizerDelegate, UIDropInteractionDelegate,
                                        EditorLink, JournalView {
        let desk: Desk
        let preview: Bool
        weak var view: UITextView?
        var document = -1
        var loaded = -1
        var lastPaint = -1
        var mode: Editing?
        var typography = NoteTypography()
        var dynamicType: DynamicTypeSize?
        var reading: EmbeddedReading?
        var covered = false
        var applying = false
        let buffer = EditorBuffer()
        let glyphs = GlyphParagraphs()
        var painted = Markdown.PaintWindow()
        var scrollTask: Task<Void, Never>?
        var moveTask: Task<Void, Never>?
        /// The text had the keyboard when something else went on for a moment. It is for this page.
        var typedOn: Int?
        let hold = PageHold()
        private var revealed = LiveReveal.nothing
        private var revealTask: Task<Void, Never>?
        /// The match that the search bar of the system shows, in the text of the view.
        private var match: NSRange?
        private var searchTask: Task<Void, Never>?
        private var finds = false
        /// The places of the words that are looked for, with the state that they were looked up for.
        private var matches: (key: SearchKey, places: [NSRange])?
        private struct SearchKey: Equatable {
            let words: String
            let count, note, length: Int
        }
        /// Takes a tap on the arrow of a title, before the text view brings the caret there.
        let arrowTap = UITapGestureRecognizer()
        /// The attributes of plain text.
        private var plain: [NSAttributedString.Key: Any]?
        /// The drawn block under the finger, as it was when the finger came down.
        private var pressed: BlockHit?
        /// The caret as it was when the finger came down, and whether its line showed the signs then.
        private var before = (caret: NSRange(location: 0, length: 0), shown: false)
        /// Where a tap on a block brought the caret. The text view then puts it where it saw the finger itself.
        private var landing: (place: Int, until: Date)?
        private var shownParts: [Bool] = []
        private var ticked: Int?
        private var spelling: Bool?
        private var keys: [String: KeyChord]?
        init(_ desk: Desk, preview: Bool) { self.desk = desk; self.preview = preview }
        /// Follows the settings of the page and the keys. Whether its lines have another width now.
        func arrange(_ view: UITextView, _ preferences: EditorPreferences) -> Bool {
            if spelling != preferences.writing.spelling {
                spelling = preferences.writing.spelling
                view.spellCheckingType = preferences.writing.spelling ? .default : .no
                if view.isFirstResponder { view.reloadInputViews() }
            }
            guard let view = view as? NoteTextView else { return false }
            if keys != preferences.keys {
                keys = preferences.keys
                view.setKeys(preferences)
            }
            let column = preferences.column
            guard view.column != column else { return false }
            view.column = column
            view.layoutIfNeeded()
            return true
        }
        /// The text gets the keyboard again that a command took from it.
        func takeKeyboardBack() {
            guard let page = typedOn else { return }
            typedOn = nil
            Task { [weak self] in
                guard let self, let view = self.view, !view.isFirstResponder else { return }
                if self.desk.busy {
                    self.typedOn = page
                    return
                }
                if page == self.document, self.desk.panel == nil, self.desk.fileAction == nil, self.desk.editable,
                   view.becomeFirstResponder() { return }
                if self.desk.sourceEditor === self, self.desk.editorFocused { self.desk.editorFocused = false }
            }
        }
        func textViewDidBeginEditing(_ editor: UITextView) {
            if desk.editor === self { desk.editorFocused = true }
            desk.countAgain()
            turnMarks()
        }
        func textViewDidEndEditing(_ editor: UITextView) {
            if desk.editor === self {
                desk.editorFocused = false
                desk.dismissMatching()
            }
            desk.countAgain()
            turnMarks()
            // The search bar of the system may have taken the keyboard.
            followSearch()
        }
        /// The line that is written does not go under the keyboard or a bar that comes up below it.
        func shrunk(from before: CGFloat) {
            guard !preview, reading == nil, let view, view.isFirstResponder, let page = hold.page,
                  let line = page.place(of: page.caretPlace) else { return }
            let below = line.top - page.pageTop
            if below >= 0, below < before { Task { [weak self] in self?.hold.followCaret() } }
        }
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard let view else { return false }
            if gestureRecognizer === arrowTap {
                return mode == .live && view.markedTextRange == nil && callout(at: touch.location(in: view)) != nil
            }
            landing = nil
            pressed = nil
            before = (view.selectedRange, view.isFirstResponder)
            if document == desk.document, desk.annotationsReady,
               mode == .read || (mode == .live && !preview && reading == nil && desk.editor === self) {
                pressed = hold.page?.block(at: touch.location(in: view))
            }
            return (preview || desk.mode != .source) && view.markedTextRange == nil && view.selectedRange.length == 0 &&
                desk.annotationsReady && !desk.busy
        }
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
            gestureRecognizer !== arrowTap && otherGestureRecognizer !== arrowTap
        }
        // Otherwise the caret would come to the title, and open what is to be folded.
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer) -> Bool {
            gestureRecognizer === arrowTap
        }
        @objc func arrowTapped(_ tap: UITapGestureRecognizer) {
            guard let view, !desk.busy, desk.panel == nil, let callout = callout(at: tap.location(in: view)) else { return }
            turn(callout)
        }
        @objc func tapped(_ tap: UITapGestureRecognizer) {
            guard let view, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, view.markedTextRange == nil, view.selectedRange.length == 0 else { return }
            guard preview || desk.mode != .source else { return }
            let hit = pressed
            pressed = nil
            // A link in a drawn table opens, like the others. A picture or a note shows its source.
            let index = hit?.wraps == true ? hit?.index : character(at: tap.location(in: view))
            if hit?.table != false, let index {
                let text = view.textStorage.mutableString, link = mode == .live ? desk.structure.opened(at: index, in: text) : nil
                if let link {
                    // Who writes in a link, or selects with Shift, wants the caret there.
                    if tap.modifierFlags.contains(.shift) || (before.shown && link.isTouched(by: before.caret)) { return }
                    // On the line of the caret a link shows its signs, and a finger goes to a letter of it.
                    if before.shown, before.caret.location <= text.length, link.location < text.length,
                       [60, 91].contains(text.character(at: link.location)),
                       NSLocationInRange(link.location, text.lineRange(for: before.caret)) { return }
                }
                if follow(index, inNewTab: tap.modifierFlags.contains(.command)) {
                    // The caret stays where it was, so that the same link opens again on the way back.
                    if link != nil, NSMaxRange(before.caret) <= text.length {
                        landing = (before.caret.location, Date().addingTimeInterval(0.35))
                        if view.selectedRange != before.caret { view.selectedRange = before.caret }
                    }
                    return
                }
            }
            if mode == .read {
                if let callout = callout(at: tap.location(in: view)) { turn(callout) }
            } else if let hit { land(hit) }
        }
        private func character(at point: CGPoint) -> Int? {
            guard let view, let character = view.characterRange(at: point),
                  view.firstRect(for: character).contains(point) else { return nil }
            return view.offset(from: view.beginningOfDocument, to: character.start)
        }
        /// Opens the link at a place, or ticks its task.
        private func follow(_ index: Int, inNewTab: Bool) -> Bool {
            // The places of an older page are no longer those of the text.
            guard let view, reading == nil || desk.pageIsCurrent else { return false }
            let parsed = reading?.markdown ?? desk.structure
            if let link = parsed.links.first(where: { $0.start <= index && index < $0.end }) {
                desk.resolve(link.target, inNewTab: inNewTab)
            } else if let link = parsed.webLink(at: index) {
                desk.open(link)
            } else if let tag = parsed.tag(at: index, in: view.textStorage.mutableString) {
                desk.searchTag(tag)
            } else if parsed.taskAt(index, in: view.textStorage.mutableString) != nil {
                _ = desk.toggleTask(at: reading?.sourceRange(NSRange(location: index, length: 0)).location ?? index)
            } else { return false }
            return true
        }
        /// Brings the caret into the source of a drawn block, which opens under the finger.
        private func land(_ hit: BlockHit) {
            guard let view, desk.editable else { return }
            if !view.isFirstResponder { view.becomeFirstResponder() }
            landing = (hit.place, Date().addingTimeInterval(0.35))
            view.selectedRange = NSRange(location: hit.place, length: 0)
            showMarks()
            hold.hold(hit.place, .below(hit.below), enough: 8)
        }
        func tick(_ range: NSRange, _ value: String) -> Bool {
            guard reading == nil, let view, !applying, document == desk.document, view.markedTextRange == nil,
                  NSMaxRange(range) <= view.textStorage.length else { return false }
            let selection = view.selectedRange, editable = view.isEditable
            applying = true
            ticked = range.location - 1
            if !editable { view.isEditable = true }
            view.selectedRange = range
            view.insertText(value)
            view.selectedRange = selection
            if !editable { view.isEditable = false }
            applying = false
            desk.changed()
            buffer.capture(desk, in: view.textStorage, marked: false)
            return true
        }
        /// Where something is put in that is let go over a place: never into the source of something that is drawn, into
        /// a link, or between signs that are hidden. Below the last line that is the end of the note.
        func opening(at point: CGPoint) -> Int? {
            guard let view else { return nil }
            if let place = hold.page?.block(at: point)?.place { return place }
            let text = view.textStorage.mutableString
            guard let position = hold.page?.isBelowText(point) == true ? view.endOfDocument : view.closestPosition(to: point)
            else { return nil }
            let place = view.offset(from: view.beginningOfDocument, to: position)
            guard document == desk.document, place <= text.length else { return place }
            guard desk.looksReady else { return Markdown.besideLink(place, in: text) }
            return mode == .live ? desk.structure.opening(at: place, in: text) : desk.structure.besideLink(place)
        }
        // Pictures and files of other apps. The entries of the vault have a place of their own to land.
        func dropInteraction(_ interaction: UIDropInteraction, canHandle session: UIDropSession) -> Bool {
            session.localDragSession == nil && desk.editable && session.items.contains { item in
                item.itemProvider.hasItemConformingToTypeIdentifier(UTType.image.identifier)
                    || item.itemProvider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
            }
        }
        func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: UIDropSession) -> UIDropProposal {
            UIDropProposal(operation: .copy)
        }
        func dropInteraction(_ interaction: UIDropInteraction, performDrop session: UIDropSession) {
            guard let view, let place = opening(at: session.location(in: view)) else { return }
            let page = desk.document, before = view.textStorage.string
            AttachmentSource.load(session.items.map { $0.itemProvider }) { [weak self, weak view] sources in
                guard let self, let view, self.desk.document == page else { return }
                // Somebody can have written on while the files were copied.
                self.desk.attach(sources, at: TextMove(from: before, to: view.textStorage.string)?.place(place) ?? place)
            }
        }
        /// Gives the command of the system the name that it has on the other clients.
        private func namePlainPaste(in items: [UIMenuElement]) {
            for item in items {
                if let menu = item as? UIMenu { namePlainPaste(in: menu.children) }
                else if let command = item as? UICommand, command.action == #selector(NoteTextView.pasteAndMatchStyle(_:)) {
                    command.title = tr("Paste as plain text")
                }
            }
        }
        /// The rows and columns of the table with the caret, in the menu of the text.
        func textView(_ editor: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
            guard reading == nil, !preview, desk.editor === self, editor.markedTextRange == nil else { return nil }
            namePlainPaste(in: suggestedActions)
            guard desk.inTable else { return UIMenu(children: suggestedActions) }
            let free = TableStep.allCases.filter { desk.offers($0) }
            let groups = TableStep.groups.map { group in
                UIMenu(options: .displayInline, children: group.map { step in
                    UIAction(title: tr(step.name), attributes: free.contains(step) ? [] : .disabled) { [weak self] _ in
                        self?.desk.format(step.rawValue)
                    }
                })
            }
            var items = suggestedActions
            // Behind the group with Cut and Copy.
            items.insert(UIMenu(title: tr("Table"), children: groups), at: min(1, items.count))
            return UIMenu(children: items)
        }
        // Tab accepts the chosen link candidate or indents, and Return goes on with a list. Any other
        // input passes through.
        func textView(_ editor: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            landing = nil
            guard text == "\t" || text == "\n", !applying, document == desk.document, desk.editor === self,
                  editor.markedTextRange == nil, range == editor.selectedRange else { return true }
            if text == "\t", desk.completeChosen(at: range) { return false }
            return !desk.format(text == "\t" ? "indent" : "enter", at: range, in: editor.textStorage.mutableString)
        }
        func textViewDidChange(_ editor: UITextView) {
            guard reading == nil, !applying, document == desk.document, desk.editor === self else { return }
            buffer.changed(desk, in: editor.textStorage, marked: editor.markedTextRange != nil)
            hold.followCaret()
        }
        func textViewDidChangeSelection(_ editor: UITextView) {
            guard !applying, document == desk.document, desk.editor === self else { return }
            if let landing, Date() < landing.until, editor.selectedRange.length == 0, editor.selectedRange.location != landing.place,
               landing.place <= editor.textStorage.length {
                // The delegate hears of this one again.
                editor.selectedRange = NSRange(location: landing.place, length: 0)
                return
            }
            desk.selection = reading?.sourceRange(editor.selectedRange) ?? editor.selectedRange
            if desk.composing && editor.markedTextRange == nil { textViewDidChange(editor) }
            // What is written beside a drawn block does not become a part of it.
            if editor.markedTextRange == nil, mode == .live, reading == nil, let plain,
               ReadingLayout.belongsToBlock(editor.typingAttributes) { editor.typingAttributes = plain }
            desk.caretMoved()
            if (editor as? NoteTextView)?.hasKeys == true { hold.followCaret() }
            turnMarks()
        }
        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) { hold.release() }
        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            pageMoved()
            guard !applying, preview || desk.editor === self else { return }
            if !preview {
                desk.scroll = scrollView.contentOffset.y
                desk.locateMatching()
            }
            guard let view, view.textStorage.length > Markdown.windowThreshold, scrollTask == nil else { return }
            scrollTask = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(45))
                guard let self, !Task.isCancelled else { return }
                self.scrollTask = nil
                guard !self.applying, !self.desk.composing else { return }
                self.applying = true
                defer { self.applying = false }
                self.decorate(force: false)
            }
        }
        func line(at offset: Int) -> CGRect? {
            guard let view, offset <= view.textStorage.length,
                  let position = view.position(from: view.beginningOfDocument, offset: offset) else { return nil }
            let rect = view.caretRect(for: position)
            guard !rect.isNull, !rect.isInfinite, rect.height > 0 else { return nil }
            return rect.offsetBy(dx: -view.bounds.minX, dy: -view.bounds.minY)
        }
        var spot: PageSpot? {
            guard document == desk.document, !covered,
                  let place = hold.target ?? hold.page?.spot(withCaret: mode != .read && reading == nil) else { return nil }
            guard let reading else { return place }
            return PageSpot(line: reading.sourceRange(NSRange(location: place.line, length: 0)).location, below: place.below)
        }
        func takeWord() {
            guard reading == nil, let view, !applying, view.markedTextRange != nil else { return }
            // The keyboard hears that its word is a part of the text now.
            view.inputDelegate?.selectionWillChange(view)
            view.unmarkText()
            view.inputDelegate?.selectionDidChange(view)
            guard document == desk.document, desk.sourceEditor === self else { return }
            buffer.changed(desk, in: view.textStorage, marked: view.markedTextRange != nil)
            buffer.capture(desk, in: view.textStorage, marked: view.markedTextRange != nil)
        }
        var chosen: NSRange {
            get { view?.selectedRange ?? NSRange(location: 0, length: 0) }
            set {
                guard let view, NSMaxRange(newValue) <= view.textStorage.length else { return }
                view.selectedRange = newValue
            }
        }
        func nameActions(_ items: [(name: String, act: () -> Bool)]) {
            (view as? NoteTextView)?.hasFolds = !items.isEmpty
            guard let view, !items.isEmpty || view.accessibilityCustomActions?.isEmpty == false else { return }
            view.accessibilityCustomActions = items.map { item in UIAccessibilityCustomAction(name: item.name) { _ in item.act() } }
        }
        func take(_ change: TextMove) -> Bool {
            guard reading == nil, let view, !applying, document == desk.document, view.markedTextRange == nil,
                  NSMaxRange(change.range) <= view.textStorage.length else { return false }
            let place = hold.target ?? hold.page?.spot(withCaret: mode != .read)
            let selection = change.place(view.selectedRange), editable = view.isEditable
            applying = true
            if !editable { view.isEditable = true }
            view.selectedRange = change.range
            if change.replacement.isEmpty {
                if change.range.length > 0 { view.deleteBackward() }
            } else { view.insertText(change.replacement) }
            if NSMaxRange(selection) <= view.textStorage.length { view.selectedRange = selection }
            if !editable { view.isEditable = false }
            applying = false
            desk.selection = view.selectedRange
            desk.changed()
            buffer.capture(desk, in: view.textStorage, marked: false)
            if let place { hold.stay(change.place(place), reading: nil, enough: 8) }
            return true
        }
        func capture() {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange) ?? view.selectedRange
            desk.scroll = view.contentOffset.y
            if let spot { desk.spot = spot }
            guard reading == nil else { return }
            buffer.capture(desk, in: view.textStorage, marked: view.markedTextRange != nil)
        }
        func insert(_ value: String, completion: Bool) {
            guard reading == nil, let view, view.markedTextRange == nil, desk.editable else { return }
            // SwiftUI brings the state of the desk to the view later. An insertion just after the
            // desk stops being busy would find the view still read-only.
            if !view.isEditable { view.isEditable = true }
            var value = value
            if completion {
                guard let found = Markdown.completion(value, in: view.textStorage.mutableString,
                                                      caret: view.selectedRange.location, tables: desk.tables) else { return }
                view.selectedRange = found.range
                value = found.link
            }
            view.becomeFirstResponder()
            view.insertText(value)
        }
        func replace(_ edit: NoteEdit) -> Bool {
            guard let view, !applying, document == desk.document, desk.editor === self,
                  desk.editable, view.markedTextRange == nil, NSMaxRange(edit.range) <= view.textStorage.length else { return false }
            guard edit.range.length > 0 || !edit.replacement.isEmpty else {
                view.selectedRange = edit.selection
                hold.followCaret()
                return true
            }
            let length = view.textStorage.length
            applying = true
            if !view.isEditable { view.isEditable = true }
            view.selectedRange = edit.range
            if edit.replacement.isEmpty { view.deleteBackward() }
            else { view.insertText(edit.replacement) }
            let applied = edit.applied(to: view.textStorage.mutableString, originalLength: length)
            if applied {
                view.selectedRange = edit.selection
                hold.followCaret()
            }
            applying = false
            if applied || !view.textStorage.string.utf8.elementsEqual(desk.source.utf8) { desk.changed() }
            capture()
            return applied
        }
        func pastePlain() {
            guard reading == nil, let view, view.markedTextRange == nil, desk.editable else { return }
            if !view.isEditable { view.isEditable = true }
            view.becomeFirstResponder()
            (view as? NoteTextView)?.pasteAndMatchStyle(nil)
        }
        var undoing: UndoManager? { view?.undoManager }
        func takeBack(_ step: TextJournal.Step) -> Bool {
            guard let view, document == desk.document, desk.ready, !desk.busy, view.markedTextRange == nil else { return false }
            applying = true
            view.inputDelegate?.textWillChange(view)
            let caret = view.textStorage.reverse(step, attributes: view.typingAttributes)
            view.inputDelegate?.textDidChange(view)
            if let caret {
                view.selectedRange = caret
                hold.hold(caret.location, .show)
            }
            applying = false
            guard let caret else { return false }
            desk.selection = caret
            desk.changed()
            buffer.capture(desk, in: view.textStorage, marked: false)
            return true
        }
        func undo() {
            takeWord()
            guard desk.editable, let view, view.markedTextRange == nil else { return }
            view.undoManager?.undo()
        }
        func redo() {
            takeWord()
            guard desk.editable, let view, view.markedTextRange == nil else { return }
            view.undoManager?.redo()
        }
        func focus() { view?.becomeFirstResponder() }
        func letGo() {
            typedOn = nil
            view?.resignFirstResponder()
        }
        func find(replace: Bool) {
            guard let view, view.markedTextRange == nil else { return }
            focus()
            view.findInteraction?.presentFindNavigator(showingReplace: replace)
            turnFinding(true)
            followSearch()
        }
        /// The bar below the text makes room for that of the search.
        private func turnFinding(_ on: Bool) {
            guard finds != on else { return }
            finds = on
            if desk.finding != on { desk.finding = on }
        }
        func endFind() {
            guard let search = view?.findInteraction, search.isFindNavigatorVisible || finds else { return }
            search.dismissFindNavigator()
            turnFinding(false)
        }
        var hasKeyboard: Bool { view?.isFirstResponder == true }
        func stepBack() {
            if let search = view?.findInteraction, search.isFindNavigatorVisible {
                endFind()
                focus()
            } else { desk.stepBack() }
        }
        func findMatch(_ step: Int) {
            // Without its bar there is nothing yet that could be looked for.
            guard let search = view?.findInteraction, search.isFindNavigatorVisible else { find(replace: false); return }
            if step > 0 { search.findNext() } else { search.findPrevious() }
        }
        /// The system does not tell which match it shows, and what is drawn hides the words under it. So this looks for
        /// the place as long as the search bar is there, and opens what is drawn or folded over it.
        private func followSearch() {
            guard !preview, searchTask == nil else { return }
            searchTask = Task { [weak self] in
                // The bar comes a moment after the keyboard went to it.
                try? await Task.sleep(for: .milliseconds(400))
                while self?.searches == true, !Task.isCancelled {
                    self?.turnFinding(true)
                    self?.showMatch()
                    try? await Task.sleep(for: .milliseconds(150))
                }
                guard let self, !Task.isCancelled else { return }
                self.searchTask = nil
                self.turnFinding(false)
                self.matches = nil
                guard self.match != nil else { return }
                self.match = nil
                self.showMarks()
            }
        }
        func stopSearch() {
            searchTask?.cancel()
            searchTask = nil
            turnFinding(false)
        }
        private var searches: Bool { view?.findInteraction?.isFindNavigatorVisible == true }
        private func showMatch() {
            guard let view, !applying, document == desk.document, desk.looksReady, let search = view.findInteraction,
                  let session = search.activeFindSession else { return }
            let words = search.searchText ?? "", index = session.highlightedResultIndex
            let text = view.textStorage.mutableString
            let key = SearchKey(words: words, count: session.resultCount, note: desk.textGeneration, length: text.length)
            if matches?.key != key { matches = (key, Self.places(of: words, count: key.count, in: text)) }
            guard let places = matches?.places else { return }
            let next = places.indices.contains(index) ? places[index] : nil
            guard next != match else { return }
            match = next
            guard let next else { showMarks(); return }
            let place = reading?.sourceRange(next).location ?? next.location
            if mode == .read {
                if desk.unfold(around: place) { desk.paint += 1 } else { return }
            } else { showMarks() }
            hold.hold(next.location, .show)
        }
        /// Where the words stand. The bar does not say how it compares letters, so the number of its matches tells.
        static func places(of words: String, count: Int, in text: NSString) -> [NSRange] {
            guard !words.isEmpty, count > 0 else { return [] }
            let ways: [NSString.CompareOptions] = [[.caseInsensitive], [.caseInsensitive, .diacriticInsensitive],
                                                   [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], []]
            for way in ways {
                var found: [NSRange] = [], rest = NSRange(location: 0, length: text.length)
                while found.count <= count {
                    let next = text.range(of: words, options: way, range: rest)
                    guard next.location != NSNotFound, next.length > 0 else { break }
                    found.append(next)
                    rest = NSRange(location: NSMaxRange(next), length: text.length - NSMaxRange(next))
                }
                if found.count == count { return found }
            }
            return []
        }
        /// What live preview shows as it is written, or nil in the other views. Without the keyboard
        /// no line has a caret that could be seen. The search bar brings its matches to light.
        func reveal() -> LiveReveal? {
            guard mode == .live, !preview, reading == nil, let view else { return nil }
            if let match, searches { return LiveReveal(match, in: view.textStorage.mutableString, of: desk.structure) }
            guard view.isFirstResponder else { return .nothing }
            return settled(LiveReveal(view.selectedRange, in: view.textStorage.mutableString, of: desk.structure))
        }
        /// A box that was just ticked stays a box, although the tap brought the caret to it.
        private func settled(_ wanted: LiveReveal) -> LiveReveal {
            guard wanted.marker >= 0, wanted.marker == ticked else {
                ticked = nil
                return wanted
            }
            var result = wanted
            result.marker = -1
            return result
        }
        /// Shows the marks on the line with the caret, and hides those of the line that it left.
        private func turnMarks() {
            guard mode == .live, revealTask == nil else { return }
            revealTask = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(20))
                guard let self else { return }
                self.revealTask = nil
                self.showMarks()
            }
        }
        private func showMarks() {
            guard let view, !applying, view.markedTextRange == nil, !desk.composing, document == desk.document,
                  desk.looksReady, let next = reveal(), next != revealed else { return }
            let storage = view.textStorage, all = NSRange(location: 0, length: storage.length)
            let parts = LookChange.joined(LiveReveal.parts(from: revealed, to: next).map { painted.clip(NSIntersectionRange($0, all)) })
            revealed = next
            applying = true
            defer { applying = false }
            hold.keep(withCaret: true) {
                for part in parts where part.length > 0 { paint(storage.mutableString.lineRange(for: part), in: storage) }
            }
        }
        /// Other parts of the window take room from the page or give it back, and its lines break elsewhere.
        func keepPlace(besides parts: [Bool]) {
            defer { shownParts = parts }
            if parts != shownParts, let place = spot { hold.stay(place, reading: reading) }
        }
        func decorate(force: Bool = true, keepingCaret: Bool? = nil) {
            guard let view, view.markedTextRange == nil, document == desk.document,
                  force || reading != nil || desk.looksReady || desk.mode == .source else { return }
            let storage = view.textStorage
            let target = painted.update(text: storage.mutableString, force: force) {
                let rect = view.bounds
                func offset(_ point: CGPoint) -> Int {
                    guard let position = view.closestPosition(to: point) else { return view.selectedRange.location }
                    return view.offset(from: view.beginningOfDocument, to: position)
                }
                return (offset(CGPoint(x: rect.minX, y: rect.minY)), offset(CGPoint(x: rect.maxX, y: rect.maxY)))
            }
            guard let window = target else { return }
            revealed = reveal() ?? .nothing
            defer { pageMoved() }
            hold.keep(withCaret: keepingCaret ?? (mode != .read && reading == nil)) { paint(window, in: storage) }
        }
        /// The looks follow the typing: only the lines that an edit changed are painted.
        func restyle(_ change: LookChange?) {
            guard let view, !applying, !preview, reading == nil, mode == .live, desk.mode == .live, document == desk.document,
                  desk.looksReady, view.markedTextRange == nil else { return }
            applying = true
            defer { applying = false }
            let storage = view.textStorage, next = reveal() ?? .nothing
            guard lastPaint == desk.paint, let change,
                  let parts = painted.parts(of: change, besides: [revealed.lines, next.lines], in: storage.mutableString) else {
                lastPaint = desk.paint
                decorate()
                return
            }
            revealed = next
            hold.keep(withCaret: true) { for part in parts { paint(part, in: storage) } }
        }
        private func paint(_ window: NSRange, in storage: NSTextStorage) {
            guard let view else { return }
            // A page with other notes brings its own looks. They belong to exactly its text, also while the looks of a
            // tick are on their way.
            let markdown: Markdown? = mode == .source ? nil : reading?.markdown ?? (desk.looksReady ? desk.structure : nil)
            // A block is drawn, or shows its source, as a whole.
            let window = mode == .live ? markdown?.whole(window, in: storage.mutableString) ?? window : window
            let plain = typography.apply(to: storage, in: window, markdown: markdown,
                                         reading: mode == .read, live: mode == .live ? revealed : nil,
                                         embeds: reading?.blocks ?? [],
                                         width: view.textContainer.size.width - 2 * view.textContainer.lineFragmentPadding,
                                         formula: { [desk] in desk.formulas.picture($0, size: $1, room: $2, core: desk.core) },
                                         picture: { [desk] in desk.picture($0, room: $1) },
                                         note: { [desk] in desk.embeds.preview($0.target, path: desk.note.path, core: desk.core) },
                                         folded: { [desk] in desk.isClosed($0) })
            self.plain = plain
            // While somebody types, this comes with every key and seldom changes.
            if !(view.typingAttributes as NSDictionary).isEqual(plain as NSDictionary) { view.typingAttributes = plain }
        }
    }
}
