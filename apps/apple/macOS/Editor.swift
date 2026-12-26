import SwiftUI
import AppKit

private final class NoteTextView: NSTextView {
    var activate: ((Int, Bool) -> Bool)?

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
    func makeCoordinator() -> Coordinator { Coordinator(desk, preview: preview) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        let editor = NoteTextView(usingTextLayoutManager: true)
        editor.activate = { [weak coordinator = context.coordinator] index, command in
            coordinator?.activate(at: index, command: command) ?? false
        }
        editor.isRichText = false
        editor.isEditable = !preview
        editor.allowsUndo = !preview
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
        editor.delegate = context.coordinator
        scroll.documentView = editor
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.scrolled(_:)),
            name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        context.coordinator.view = editor
        if !preview {
            desk.editor?.capture()
            if let storage = editor.textStorage { context.coordinator.buffer.observe(storage) }
            desk.editor = context.coordinator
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
        if preview {
            guard !desk.composing, !desk.needsSnapshot else { return }
            if c.document != desk.document || c.lastPaint != desk.paint || c.typography != preferences.typography {
                let switched = c.loaded != desk.textGeneration
                c.document = desk.document
                c.loaded = desk.textGeneration
                c.lastPaint = desk.paint
                c.typography = preferences.typography
                c.mode = .read
                let y = switched ? desk.scroll : view.visibleRect.minY
                if switched || view.string != desk.source { view.string = desk.source }
                c.decorate()
                scroll.contentView.scroll(to: CGPoint(x: 0, y: y))
            }
            return
        }
        let fresh = c.document != desk.document
        if fresh {
            c.document = desk.document
            if c.loaded != desk.textGeneration {
                c.loaded = desk.textGeneration
                view.string = desk.source
                view.undoManager?.removeAllActions()
                c.buffer.reset(length: view.textStorage?.length ?? 0)
            }
            view.setSelectedRange(desk.selection)
            if desk.scroll > 0 { scroll.contentView.scroll(to: CGPoint(x: 0, y: desk.scroll)) }
            else { view.scrollRangeToVisible(desk.selection) }
            if desk.ready { view.window?.makeFirstResponder(view) }
        }
        if view.isEditable != desk.editable { view.isEditable = desk.editable }
        if fresh || c.lastPaint != desk.paint || desk.mode != c.mode || c.typography != preferences.typography {
            c.typography = preferences.typography
            c.lastPaint = desk.paint
            c.mode = desk.mode
            c.decorate()
        }
    }
    @MainActor final class Coordinator: NSObject, NSTextViewDelegate, EditorLink {
        let desk: Desk
        let preview: Bool
        var typography = NoteTypography()
        weak var view: NSTextView?
        var document = -1
        var loaded = -1
        var lastPaint = -1
        var mode: Editing?
        var applying = false
        let buffer = EditorBuffer()
        var painted = Markdown.PaintWindow()
        var scrollTask: Task<Void, Never>?
        init(_ desk: Desk, preview: Bool) { self.desk = desk; self.preview = preview }
        func textDidChange(_ notification: Notification) {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self else { return }
            buffer.changed(desk, in: storage, marked: view.hasMarkedText())
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = view.selectedRange()
            if desk.composing && !view.hasMarkedText() { textDidChange(notification) }
        }
        // Tab accepts the first link candidate. Otherwise the text view inserts the tab itself.
        func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            guard commandSelector == #selector(NSResponder.insertTab(_:)), !applying, document == desk.document,
                  desk.editor === self, !textView.hasMarkedText() else { return false }
            return desk.completeFirst(at: textView.selectedRange())
        }
        @objc func scrolled(_ notification: Notification) {
            guard let view, !applying else { return }
            if !preview { desk.scroll = view.visibleRect.minY }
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
        func capture() {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self else { return }
            desk.selection = view.selectedRange()
            desk.scroll = view.visibleRect.minY
            buffer.capture(desk, in: storage, marked: view.hasMarkedText())
        }
        func insert(_ value: String, completion: Bool) {
            guard let view, !view.hasMarkedText(), desk.editable else { return }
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
        func undo() { view?.undoManager?.undo() }
        func focus() {
            if let view { view.window?.makeFirstResponder(view) }
        }
        func activate(at index: Int, command: Bool) -> Bool {
            guard let view, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, !view.hasMarkedText() else { return false }
            if preview || desk.mode == .read || command {
                guard let link = desk.structure.links.first(where: { $0.start <= index && index < $0.end })
                else { return false }
                desk.resolve(link.target)
                return true
            }
            guard desk.mode == .live, view.isEditable, let storage = view.textStorage,
                  let (range, value) = desk.structure.taskAt(index, in: storage.mutableString) else { return false }
            let selection = view.selectedRange()
            view.insertText(value, replacementRange: range)
            view.setSelectedRange(selection)
            capture()
            return true
        }
        func find(replace: Bool) {
            guard let view, !view.hasMarkedText() else { return }
            focus()
            let command = NSMenuItem()
            let action: NSTextFinder.Action = replace ? .showReplaceInterface : .showFindInterface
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
            let markdown = mode != .source && desk.annotationsReady ? desk.structure : nil
            view.typingAttributes = typography.apply(to: storage, in: window, markdown: markdown, reading: mode == .read)
        }
    }
}
