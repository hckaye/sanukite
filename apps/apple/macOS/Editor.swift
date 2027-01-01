import SwiftUI
import AppKit

private final class NoteTextView: NSTextView {
    var activate: ((Int, Bool) -> Bool)?
    /// Makes the text larger or smaller by steps.
    var resize: ((Int) -> Void)?
    /// Takes files and pictures, at a place of the text or at the caret.
    var receive: (([AttachmentSource], Int?) -> Void)?
    private var travel: CGFloat = 0
    /// The widest line, or nil where the lines are as wide as the window. The column stands in its middle.
    var column: CGFloat? { didSet { if column != oldValue { fitColumn() } } }
    /// Without wrapping, a long line goes on to the right, and the view scrolls there.
    var wraps = true { didSet { if wraps != oldValue { fitLines() } } }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        fitColumn()
    }
    private func fitColumn() {
        let room = enclosingScrollView?.contentSize.width ?? bounds.width
        let side = wraps ? max(32, column.map { ((room - $0) / 2).rounded(.down) } ?? 32) : 32
        if textContainerInset.width != side { textContainerInset = NSSize(width: side, height: 26) }
    }
    private func fitLines() {
        guard let scroll = enclosingScrollView, let container = textContainer else { return }
        scroll.hasHorizontalScroller = !wraps
        isHorizontallyResizable = !wraps
        container.widthTracksTextView = wraps
        if wraps {
            setFrameSize(NSSize(width: scroll.contentSize.width, height: frame.height))
            fitColumn()
            container.size = NSSize(width: max(0, scroll.contentSize.width - 2 * textContainerInset.width),
                                    height: CGFloat.greatestFiniteMagnitude)
        } else {
            fitColumn()
            container.size = NSSize(width: 10_000_000, height: CGFloat.greatestFiniteMagnitude)
        }
    }
    // A view with a wheel of its own otherwise loses the smooth scrolling of the system.
    override class var isCompatibleWithResponsiveScrolling: Bool { true }

    // Command with the wheel and the gesture of two fingers change the size of the text.
    override func scrollWheel(with event: NSEvent) {
        guard event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command else {
            super.scrollWheel(with: event)
            return
        }
        guard event.momentumPhase.isEmpty else { return }
        step(event.scrollingDeltaY, by: event.hasPreciseScrollingDeltas ? 24 : 1)
    }
    override func magnify(with event: NSEvent) {
        if event.phase == .began { travel = 0 }
        step(event.magnification, by: 0.08)
    }
    // Plain text otherwise leaves Paste out for a picture, and writes the path of a dropped file.
    override var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
        super.readablePasteboardTypes + (isEditable && receive != nil ? AttachmentSource.pasteTypes : [])
    }
    override var acceptableDragTypes: [NSPasteboard.PasteboardType] {
        super.acceptableDragTypes + (receive != nil ? AttachmentSource.pasteTypes : [])
    }
    override func paste(_ sender: Any?) {
        let sources = isEditable && !hasMarkedText() ? AttachmentSource.from(.general) : []
        if let receive, !sources.isEmpty { receive(sources, nil) } else { super.paste(sender) }
    }
    private func takes(_ drag: NSDraggingInfo) -> Bool {
        isEditable && receive != nil && !hasMarkedText() && AttachmentSource.offered(by: drag.draggingPasteboard)
    }
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        takes(sender) ? .copy : super.draggingEntered(sender)
    }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        takes(sender) ? .copy : super.draggingUpdated(sender)
    }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool {
        takes(sender) || super.prepareForDragOperation(sender)
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let sources = takes(sender) ? AttachmentSource.from(sender.draggingPasteboard) : []
        guard let receive, !sources.isEmpty else { return super.performDragOperation(sender) }
        receive(sources, characterIndexForInsertion(at: convert(sender.draggingLocation, from: nil)))
        return true
    }
    private func step(_ distance: CGFloat, by size: CGFloat) {
        travel += distance
        let steps = Int(travel / size)
        guard steps != 0 else { return }
        travel = 0
        resize?(steps.signum())
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 1, let window, let text = textStorage?.mutableString {
            let point = window.convertPoint(toScreen: event.locationInWindow)
            let insertion = characterIndexForInsertion(at: convert(event.locationInWindow, from: nil))
            // An insertion point may be on either side of the glyph. Ignore
            // clicks past the end of a line, even when the line ends in a link.
            for index in [insertion, insertion - 1] where index >= 0 && index < text.length {
                let range = text.rangeOfComposedCharacterSequence(at: index)
                if firstRect(forCharacterRange: range, actualRange: nil).contains(point),
                   activate?(range.location, event.modifierFlags.contains(.command)) == true { return }
            }
        }
        super.mouseDown(with: event)
    }
}

struct Editor: NSViewRepresentable {
    @ObservedObject var desk: Desk
    @EnvironmentObject private var preferences: EditorPreferences
    var preview = false
    var reading: EmbeddedReading? = nil
    func makeCoordinator() -> Coordinator { Coordinator(desk, preview: preview) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        let editor = NoteTextView(usingTextLayoutManager: true)
        editor.activate = { [weak coordinator = context.coordinator] index, command in
            coordinator?.activate(at: index, command: command) ?? false
        }
        if !preview && reading == nil {
            editor.receive = { [weak desk = self.desk] sources, place in desk?.attach(sources, at: place) }
        }
        editor.resize = { [weak preferences = self.preferences, weak desk = self.desk] in preferences?.resizeText($0, telling: desk) }
        editor.isRichText = false
        editor.isEditable = !preview && reading == nil
        editor.allowsUndo = !preview && reading == nil
        editor.usesFindBar = true
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.textContainerInset = NSSize(width: 32, height: 26)
        editor.textContainer?.widthTracksTextView = true
        editor.autoresizingMask = [.width]
        editor.isVerticallyResizable = true
        editor.isHorizontallyResizable = false
        editor.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        editor.drawsBackground = false
        editor.updateDragTypeRegistration()
        editor.delegate = context.coordinator
        scroll.documentView = editor
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.scrolled(_:)),
            name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        context.coordinator.view = editor
        (editor.textLayoutManager?.textContentManager as? NSTextContentStorage)?.delegate = context.coordinator.glyphs
        editor.textLayoutManager?.delegate = context.coordinator.glyphs
        if !preview {
            desk.editor?.capture()
            if reading != nil { desk.reader = context.coordinator }
            else {
                if let storage = editor.textStorage { context.coordinator.buffer.observe(storage) }
                desk.editor = context.coordinator
            }
        }
        return scroll
    }
    static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
        coordinator.capture()
        coordinator.scrollTask?.cancel()
        coordinator.view?.delegate = nil
        NotificationCenter.default.removeObserver(coordinator)
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let c = context.coordinator
        guard let view = c.view, !view.hasMarkedText() else { return }
        view.setAccessibilityLabel(preview ? tr("Preview") : tr("Note Body"))
        c.applying = true
        defer { c.applying = false }
        let updated = c.reading?.id != reading?.id
        let arranged = c.arrange(view, preferences)
        if preview {
            guard !desk.composing, !desk.needsSnapshot else { return }
            if updated || arranged || c.document != desk.document || c.lastPaint != desk.paint || c.typography != preferences.typography {
                c.reading = reading
                let switched = c.loaded != desk.textGeneration
                c.document = desk.document
                c.loaded = desk.textGeneration
                c.lastPaint = desk.paint
                c.typography = preferences.typography
                c.mode = .read
                let y = switched ? desk.scroll : view.visibleRect.minY
                let content = reading?.text ?? desk.source
                if switched || updated || view.string != content { view.string = content }
                c.decorate()
                scroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            }
            return
        }
        c.reading = reading
        let covered = reading == nil && desk.mode == .read && desk.reading != nil
        let uncovered = c.covered && !covered
        let fresh = c.document != desk.document || updated || uncovered
        c.covered = covered
        if fresh {
            c.document = desk.document
            if c.loaded != desk.textGeneration || updated {
                c.loaded = desk.textGeneration
                view.string = reading?.text ?? desk.source
                if reading == nil {
                    view.undoManager?.removeAllActions()
                    c.buffer.load(length: view.textStorage?.length ?? 0)
                    c.offer(desk.journal.steps)
                }
            }
            let selected = reading?.displayRange(desk.selection) ?? desk.selection
            view.setSelectedRange(selected)
            let shifted = selected != desk.selection || (uncovered && selected.location > 0)
            if desk.scroll > 0 && !shifted {
                scroll.contentView.scroll(to: CGPoint(x: 0, y: desk.scroll))
            } else { view.scrollRangeToVisible(selected) }
            if desk.ready && !covered { view.window?.makeFirstResponder(view) }
        }
        let editable = reading == nil && desk.editable
        if view.isEditable != editable { view.isEditable = editable }
        if fresh || arranged || c.lastPaint != desk.paint || desk.mode != c.mode || c.typography != preferences.typography {
            c.typography = preferences.typography
            c.lastPaint = desk.paint
            c.mode = desk.mode
            c.decorate()
        }
    }
    @MainActor final class Coordinator: NSObject, NSTextViewDelegate, EditorLink, JournalView {
        let desk: Desk
        let preview: Bool
        var typography = NoteTypography()
        weak var view: NSTextView?
        var document = -1
        var loaded = -1
        var lastPaint = -1
        var mode: Editing?
        var reading: EmbeddedReading?
        var covered = false
        var applying = false
        let buffer = EditorBuffer()
        let glyphs = GlyphParagraphs()
        var painted = Markdown.PaintWindow()
        var scrollTask: Task<Void, Never>?
        private var spelling: Bool?
        init(_ desk: Desk, preview: Bool) { self.desk = desk; self.preview = preview }
        /// Follows the settings of the page. Whether its lines have another width now.
        func arrange(_ view: NSTextView, _ preferences: EditorPreferences) -> Bool {
            let reads = preview || reading != nil || desk.mode == .read
            if !preview, spelling != preferences.writing.spelling {
                spelling = preferences.writing.spelling
                view.isContinuousSpellCheckingEnabled = preferences.writing.spelling
            }
            guard let view = view as? NoteTextView else { return false }
            let wraps = reads || preferences.writing.wraps, column = preferences.column
            guard view.wraps != wraps || view.column != column else { return false }
            view.wraps = wraps
            view.column = column
            return true
        }
        func textDidChange(_ notification: Notification) {
            guard reading == nil, let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self else { return }
            buffer.changed(desk, in: storage, marked: view.hasMarkedText())
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange()) ?? view.selectedRange()
            if desk.composing && !view.hasMarkedText() { textDidChange(notification) }
            desk.caretMoved()
        }
        // The keys of the open link candidates. Otherwise the text view handles them itself.
        func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            guard !applying, document == desk.document, desk.editor === self, desk.editable,
                  !textView.hasMarkedText(), let text = textView.textStorage?.mutableString else { return false }
            let caret = textView.selectedRange()
            switch commandSelector {
            case #selector(NSStandardKeyBindingResponding.moveDown(_:)): return desk.stepMatching(1, at: caret)
            case #selector(NSStandardKeyBindingResponding.moveUp(_:)): return desk.stepMatching(-1, at: caret)
            case #selector(NSStandardKeyBindingResponding.insertNewline(_:)):
                return desk.completeChosen(at: caret) || desk.format("enter", at: caret, in: text)
            case #selector(NSStandardKeyBindingResponding.insertTab(_:)):
                return desk.completeChosen(at: caret) || desk.format("indent", at: caret, in: text)
            case #selector(NSStandardKeyBindingResponding.insertBacktab(_:)):
                _ = desk.format("outdent", at: caret, in: text)
                return true
            case #selector(NSStandardKeyBindingResponding.cancelOperation(_:)),
                 #selector(NSStandardKeyBindingResponding.complete(_:)):
                guard desk.canChoose(at: caret) else { return false }
                desk.dismissMatching()
                return true
            default: return false
            }
        }
        @objc func scrolled(_ notification: Notification) {
            guard let view, !applying else { return }
            if !preview && desk.editor === self {
                desk.scroll = view.visibleRect.minY
                desk.locateMatching()
            }
            guard let storage = view.textStorage, storage.length > Markdown.windowThreshold, scrollTask == nil else { return }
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
            guard let view, let window = view.window, let scroll = view.enclosingScrollView,
                  offset <= view.textStorage?.length ?? 0 else { return nil }
            let screen = view.firstRect(forCharacterRange: NSRange(location: offset, length: 0), actualRange: nil)
            guard screen.height > 0 else { return nil }
            var rect = scroll.convert(window.convertFromScreen(screen), from: nil)
            if !scroll.isFlipped { rect.origin.y = scroll.bounds.height - rect.maxY }
            return rect
        }
        func capture() {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange()) ?? view.selectedRange()
            desk.scroll = view.visibleRect.minY
            guard reading == nil else { return }
            buffer.capture(desk, in: storage, marked: view.hasMarkedText())
        }
        func insert(_ value: String, completion: Bool) {
            guard reading == nil, let view, !view.hasMarkedText(), desk.editable else { return }
            // SwiftUI brings the state of the desk to the view later, and a text view that is not
            // editable refuses every change. An insertion just after the desk stops being busy
            // would find the view still read-only.
            if !view.isEditable { view.isEditable = true }
            var selection = view.selectedRange()
            if completion {
                guard let storage = view.textStorage,
                      let range = Markdown.completionRange(in: storage.mutableString, caret: selection.location)
                else { return }
                selection = range
            }
            view.insertText(value, replacementRange: selection)
        }
        func replace(_ edit: NoteEdit) -> Bool {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self, desk.editable, !view.hasMarkedText(),
                  NSMaxRange(edit.range) <= storage.length else { return false }
            guard edit.range.length > 0 || !edit.replacement.isEmpty else {
                view.setSelectedRange(edit.selection)
                view.scrollRangeToVisible(edit.selection)
                return true
            }
            let length = storage.length
            applying = true
            if !view.isEditable { view.isEditable = true }
            view.breakUndoCoalescing()
            view.insertText(edit.replacement, replacementRange: edit.range)
            view.breakUndoCoalescing()
            let applied = edit.applied(to: storage.mutableString, originalLength: length)
            if applied {
                view.setSelectedRange(edit.selection)
                view.scrollRangeToVisible(edit.selection)
            }
            applying = false
            if applied || !storage.string.utf8.elementsEqual(desk.source.utf8) { desk.changed() }
            capture()
            return applied
        }
        var undoing: UndoManager? { view?.undoManager }
        func takeBack(_ step: TextJournal.Step) -> Bool {
            guard let view, let storage = view.textStorage, document == desk.document, desk.ready, !desk.busy,
                  !view.hasMarkedText() else { return false }
            applying = true
            view.breakUndoCoalescing()
            let caret = storage.reverse(step, attributes: view.typingAttributes)
            if let caret {
                view.didChangeText()
                view.setSelectedRange(caret)
                view.scrollRangeToVisible(caret)
            }
            applying = false
            guard let caret else { return false }
            desk.selection = caret
            desk.changed()
            buffer.capture(desk, in: storage, marked: false)
            return true
        }
        func undo() { view?.undoManager?.undo() }
        func redo() { view?.undoManager?.redo() }
        func focus() {
            if let view { view.window?.makeFirstResponder(view) }
        }
        func activate(at index: Int, command: Bool) -> Bool {
            guard let view, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, !view.hasMarkedText() else { return false }
            guard let text = view.textStorage?.mutableString else { return false }
            let parsed = reading?.markdown ?? desk.structure
            if preview || desk.mode != .source, parsed.taskAt(index, in: text) != nil {
                return desk.toggleTask(at: reading?.sourceRange(NSRange(location: index, length: 0)).location ?? index)
            }
            guard preview || desk.mode == .read || command else { return false }
            if let tag = parsed.tag(at: index, in: text) { desk.searchTag(tag) }
            else if let link = parsed.links.first(where: { $0.start <= index && index < $0.end }) { desk.resolve(link.target) }
            else if let link = parsed.webLink(at: index) { desk.open(link) }
            else { return false }
            return true
        }
        func tick(_ range: NSRange, _ value: String) -> Bool {
            guard reading == nil, let view, let storage = view.textStorage, !applying, document == desk.document,
                  !view.hasMarkedText(), NSMaxRange(range) <= storage.length else { return false }
            let selection = view.selectedRange(), editable = view.isEditable
            applying = true
            if !editable { view.isEditable = true }
            view.breakUndoCoalescing()
            view.insertText(value, replacementRange: range)
            view.breakUndoCoalescing()
            view.setSelectedRange(selection)
            if !editable { view.isEditable = false }
            applying = false
            desk.changed()
            buffer.capture(desk, in: storage, marked: false)
            return true
        }
        func find(replace: Bool) { search(replace ? .showReplaceInterface : .showFindInterface) }
        func findMatch(_ step: Int) { search(step > 0 ? .nextMatch : .previousMatch) }
        private func search(_ action: NSTextFinder.Action) {
            guard let view, !view.hasMarkedText() else { return }
            focus()
            let command = NSMenuItem()
            command.tag = Int(action.rawValue)
            NSApp.sendAction(NSSelectorFromString("performTextFinderAction:"), to: view, from: command)
        }
        func decorate(force: Bool = true) {
            guard let view, !view.hasMarkedText(), let storage = view.textStorage, document == desk.document,
                  force || desk.annotationsReady || desk.mode == .source else { return }
            let target = painted.update(text: storage.mutableString, force: force) {
                let rect = view.visibleRect
                return (view.characterIndexForInsertion(at: NSPoint(x: rect.minX, y: rect.minY)),
                        view.characterIndexForInsertion(at: NSPoint(x: rect.maxX, y: rect.maxY)))
            }
            guard let window = target else { return }
            let markdown = mode != .source && desk.annotationsReady ? (reading?.markdown ?? desk.structure) : nil
            view.typingAttributes = typography.apply(to: storage, in: window, markdown: markdown,
                                                     reading: mode == .read, embeds: reading?.blocks ?? [],
                                                     width: view.textContainer.map { $0.size.width - 2 * $0.lineFragmentPadding } ?? 0,
                                                     formula: { [desk] in desk.formulas.picture($0, size: $1, room: $2, core: desk.core) },
                                                     picture: { [desk] in desk.picture($0, room: $1) })
        }
    }
}
