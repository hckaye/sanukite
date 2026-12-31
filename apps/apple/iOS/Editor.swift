import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// A hardware keyboard formats the text and moves through the open link candidates. An on-screen
/// Return stays a line break there.
private final class NoteTextView: UITextView {
    weak var desk: Desk?
    /// Makes the text larger or smaller by steps, or gives it the default size for 0.
    var resize: ((Int) -> Void)?
    /// The widest line, or nil where the lines are as wide as the view. The column stands in its middle.
    var column: CGFloat? { didSet { if column != oldValue { setNeedsLayout() } } }
    override func layoutSubviews() {
        let side = max(18, column.map { ((bounds.width - $0) / 2).rounded(.down) } ?? 18)
        if textContainerInset.left != side { textContainerInset = UIEdgeInsets(top: 20, left: side, bottom: 80, right: side) }
        super.layoutSubviews()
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
        guard let desk, markedTextRange == nil, desk.canChoose(at: selectedRange) else { return own }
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
        return super.canPerformAction(action, withSender: sender)
    }
    override func paste(_ sender: Any?) {
        let sources = isEditable && desk != nil && markedTextRange == nil ? AttachmentSource.fromClipboard() : []
        if let desk, !sources.isEmpty { desk.attach(sources) } else { super.paste(sender) }
    }
    @objc private func followOrTick() { desk?.toggleOrFollow() }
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
    @objc private func closeCandidates() { desk?.dismissMatching() }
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
        editor.font = preferences.typography.font
        editor.adjustsFontForContentSizeCategory = true
        editor.isFindInteractionEnabled = true
        editor.backgroundColor = .clear
        editor.keyboardDismissMode = .interactive
        editor.smartQuotesType = .no
        editor.smartDashesType = .no
        // A format takes exactly its marks away, not a space beside them.
        editor.smartInsertDeleteType = .no
        editor.textContainerInset = UIEdgeInsets(top: 20, left: 18, bottom: 80, right: 18)
        if !preview { desk.editor?.capture() }
        context.coordinator.view = editor
        (editor.textLayoutManager?.textContentManager as? NSTextContentStorage)?.delegate = context.coordinator.glyphs
        editor.textLayoutManager?.delegate = context.coordinator.glyphs
        if preview {
            editor.isEditable = false
        } else if reading != nil {
            editor.isEditable = false
            desk.reader = context.coordinator
        } else {
            context.coordinator.buffer.observe(editor.textStorage)
            editor.addInteraction(UIDropInteraction(delegate: context.coordinator))
            desk.editor = context.coordinator
        }
        return editor
    }
    static func dismantleUIView(_ editor: UITextView, coordinator: Coordinator) {
        coordinator.capture()
        coordinator.scrollTask?.cancel()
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
        coordinator.reading = reading
        let covered = reading == nil && desk.mode == .read && desk.reading != nil
        let uncovered = coordinator.covered && !covered
        let fresh = coordinator.document != desk.document || updated || uncovered
        coordinator.covered = covered
        if fresh {
            coordinator.document = desk.document
            if coordinator.loaded != desk.textGeneration || updated {
                coordinator.loaded = desk.textGeneration
                editor.text = reading?.text ?? desk.source
                if reading == nil {
                    editor.undoManager?.removeAllActions()
                    coordinator.buffer.load(length: editor.textStorage.length)
                    coordinator.offer(desk.journal.steps)
                }
            }
            let selected = reading?.displayRange(desk.selection) ?? desk.selection
            let y = desk.scroll
            editor.selectedRange = selected
            let shifted = selected != desk.selection || (uncovered && selected.location > 0)
            if y > 0 && !shifted {
                editor.setContentOffset(CGPoint(x: 0, y: y), animated: false)
            } else { editor.scrollRangeToVisible(selected) }
        }
        let editable = reading == nil && desk.editable
        if editor.isEditable != editable { editor.isEditable = editable }
        if fresh || arranged || coordinator.mode != desk.mode || coordinator.lastPaint != desk.paint ||
            coordinator.typography != preferences.typography {
            coordinator.typography = preferences.typography
            coordinator.dynamicType = dynamicType
            coordinator.mode = desk.mode
            coordinator.lastPaint = desk.paint
            coordinator.decorate()
        }
    }
    /// The reading view beside the text. It follows each pause in the typing.
    private func showPreview(_ editor: UITextView, _ coordinator: Coordinator, again: Bool) {
        guard again || coordinator.document != desk.document || coordinator.lastPaint != desk.paint
                || coordinator.typography != preferences.typography else { return }
        let switched = coordinator.loaded != desk.textGeneration
        coordinator.reading = reading
        coordinator.document = desk.document
        coordinator.loaded = desk.textGeneration
        coordinator.lastPaint = desk.paint
        coordinator.typography = preferences.typography
        coordinator.dynamicType = dynamicType
        coordinator.mode = .read
        let place = switched ? CGPoint(x: 0, y: desk.scroll) : editor.contentOffset
        let content = reading?.text ?? desk.source
        if switched || editor.text != content { editor.text = content }
        coordinator.decorate()
        editor.setContentOffset(place, animated: false)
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
        func textViewDidBeginEditing(_ editor: UITextView) {
            if desk.editor === self { desk.editorFocused = true }
        }
        func textViewDidEndEditing(_ editor: UITextView) {
            if desk.editor === self {
                desk.editorFocused = false
                desk.dismissMatching()
            }
        }
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard let view else { return false }
            return (preview || desk.mode != .source) && view.markedTextRange == nil && view.selectedRange.length == 0 &&
                desk.annotationsReady && !desk.busy
        }
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool { true }
        @objc func tapped(_ tap: UITapGestureRecognizer) {
            guard let view, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, view.markedTextRange == nil, view.selectedRange.length == 0 else { return }
            let point = tap.location(in: view)
            guard let character = view.characterRange(at: point), view.firstRect(for: character).contains(point) else { return }
            let index = view.offset(from: view.beginningOfDocument, to: character.start)
            let parsed = reading?.markdown ?? desk.structure
            guard preview || desk.mode != .source else { return }
            if let link = parsed.links.first(where: { $0.start <= index && index < $0.end }) {
                desk.resolve(link.target)
            } else if let link = parsed.webLink(at: index) {
                desk.open(link)
            } else if preview || desk.mode == .read, let tag = parsed.tag(at: index, in: view.textStorage.mutableString) {
                desk.searchTag(tag)
            } else if parsed.taskAt(index, in: view.textStorage.mutableString) != nil {
                _ = desk.toggleTask(at: reading?.sourceRange(NSRange(location: index, length: 0)).location ?? index)
            }
        }
        func tick(_ range: NSRange, _ value: String) -> Bool {
            guard reading == nil, let view, !applying, document == desk.document, view.markedTextRange == nil,
                  NSMaxRange(range) <= view.textStorage.length else { return false }
            let selection = view.selectedRange, editable = view.isEditable
            applying = true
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
            guard let view, let position = view.closestPosition(to: session.location(in: view)) else { return }
            let place = view.offset(from: view.beginningOfDocument, to: position), page = desk.document
            AttachmentSource.load(session.items.map { $0.itemProvider }) { [weak self] sources in
                guard let self, self.desk.document == page else { return }
                self.desk.attach(sources, at: place)
            }
        }
        // Tab accepts the chosen link candidate or indents, and Return goes on with a list. Any other
        // input passes through.
        func textView(_ editor: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard text == "\t" || text == "\n", !applying, document == desk.document, desk.editor === self,
                  editor.markedTextRange == nil, range == editor.selectedRange else { return true }
            if text == "\t", desk.completeChosen(at: range) { return false }
            return !desk.format(text == "\t" ? "indent" : "enter", at: range, in: editor.textStorage.mutableString)
        }
        func textViewDidChange(_ editor: UITextView) {
            guard reading == nil, !applying, document == desk.document, desk.editor === self else { return }
            buffer.changed(desk, in: editor.textStorage, marked: editor.markedTextRange != nil)
        }
        func textViewDidChangeSelection(_ editor: UITextView) {
            guard !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = reading?.sourceRange(editor.selectedRange) ?? editor.selectedRange
            if desk.composing && editor.markedTextRange == nil { textViewDidChange(editor) }
            desk.caretMoved()
        }
        func scrollViewDidScroll(_ scrollView: UIScrollView) {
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
        func capture() {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange) ?? view.selectedRange
            desk.scroll = view.contentOffset.y
            guard reading == nil else { return }
            buffer.capture(desk, in: view.textStorage, marked: view.markedTextRange != nil)
        }
        func insert(_ value: String, completion: Bool) {
            guard reading == nil, let view, view.markedTextRange == nil, desk.editable else { return }
            // SwiftUI brings the state of the desk to the view later. An insertion just after the
            // desk stops being busy would find the view still read-only.
            if !view.isEditable { view.isEditable = true }
            if completion {
                guard let range = Markdown.completionRange(in: view.textStorage.mutableString,
                                                           caret: view.selectedRange.location) else { return }
                view.selectedRange = range
            }
            view.becomeFirstResponder()
            view.insertText(value)
        }
        func replace(_ edit: NoteEdit) -> Bool {
            guard let view, !applying, document == desk.document, desk.editor === self,
                  desk.editable, view.markedTextRange == nil, NSMaxRange(edit.range) <= view.textStorage.length else { return false }
            guard edit.range.length > 0 || !edit.replacement.isEmpty else {
                view.selectedRange = edit.selection
                view.scrollRangeToVisible(edit.selection)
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
                view.scrollRangeToVisible(edit.selection)
            }
            applying = false
            if applied || !view.textStorage.string.utf8.elementsEqual(desk.source.utf8) { desk.changed() }
            capture()
            return applied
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
                view.scrollRangeToVisible(caret)
            }
            applying = false
            guard let caret else { return false }
            desk.selection = caret
            desk.changed()
            buffer.capture(desk, in: view.textStorage, marked: false)
            return true
        }
        func undo() {
            guard desk.editable, let view, view.markedTextRange == nil else { return }
            view.undoManager?.undo()
        }
        func redo() {
            guard desk.editable, let view, view.markedTextRange == nil else { return }
            view.undoManager?.redo()
        }
        func focus() { view?.becomeFirstResponder() }
        func find(replace: Bool) {
            guard let view, view.markedTextRange == nil else { return }
            focus()
            view.findInteraction?.presentFindNavigator(showingReplace: replace)
        }
        func findMatch(_ step: Int) {
            // Without its bar there is nothing yet that could be looked for.
            guard let search = view?.findInteraction, search.isFindNavigatorVisible else { find(replace: false); return }
            if step > 0 { search.findNext() } else { search.findPrevious() }
        }
        func decorate(force: Bool = true) {
            guard let view, view.markedTextRange == nil, document == desk.document,
                  force || desk.annotationsReady || desk.mode == .source else { return }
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
            let markdown = mode != .source && desk.annotationsReady ? (reading?.markdown ?? desk.structure) : nil
            view.typingAttributes = typography.apply(to: storage, in: window, markdown: markdown,
                                                     reading: mode == .read, embeds: reading?.blocks ?? [],
                                                     width: view.textContainer.size.width - 2 * view.textContainer.lineFragmentPadding,
                                                     formula: { [desk] in desk.formulas.picture($0, size: $1, room: $2, core: desk.core) },
                                                     picture: { [desk] in desk.picture($0, room: $1) })
        }
    }
}
