import SwiftUI
import AppKit

struct Editor: NSViewRepresentable {
    @ObservedObject var desk: Desk
    func makeCoordinator() -> Coordinator { Coordinator(desk) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        let editor = NSTextView(usingTextLayoutManager: true)
        editor.isRichText = false
        editor.allowsUndo = true
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.textContainerInset = NSSize(width: 32, height: 26)
        editor.textContainer?.widthTracksTextView = true
        editor.autoresizingMask = [.width]
        editor.isVerticallyResizable = true
        editor.isHorizontallyResizable = false
        editor.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        editor.drawsBackground = false
        editor.setAccessibilityLabel("Markdown 本文")
        editor.delegate = context.coordinator
        scroll.documentView = editor
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.scrolled(_:)),
            name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        desk.editor?.capture()
        context.coordinator.view = editor
        if let storage = editor.textStorage { context.coordinator.buffer.observe(storage) }
        desk.editor = context.coordinator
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
        c.applying = true
        defer { c.applying = false }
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
        if fresh || c.lastPaint != desk.paint || desk.mode != c.mode {
            c.lastPaint = desk.paint
            c.mode = desk.mode
            c.decorate()
        }
    }
    @MainActor final class Coordinator: NSObject, NSTextViewDelegate, EditorLink {
        let desk: Desk
        weak var view: NSTextView?
        var document = -1
        var loaded = -1
        var lastPaint = -1
        var mode: Editing?
        var applying = false
        let buffer = EditorBuffer()
        var painted = Markdown.PaintWindow()
        var scrollTask: Task<Void, Never>?
        init(_ desk: Desk) { self.desk = desk }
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
            desk.scroll = view.visibleRect.minY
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
        func decorate(force: Bool = true) {
            guard let view, !view.hasMarkedText(), let storage = view.textStorage, document == desk.document,
                  force || desk.annotationsReady || desk.mode == .source else { return }
            let target = painted.update(text: storage.mutableString, force: force) {
                let rect = view.visibleRect
                return (view.characterIndexForInsertion(at: NSPoint(x: rect.minX, y: rect.minY)),
                        view.characterIndexForInsertion(at: NSPoint(x: rect.maxX, y: rect.maxY)))
            }
            guard let window = target else { return }
            let font = NSFont.systemFont(ofSize: 17)
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineSpacing = 6
            let defaults: [NSAttributedString.Key: Any] = [
                .font: font, .paragraphStyle: paragraph, .foregroundColor: NSColor.textColor
            ]
            storage.beginEditing()
            storage.setAttributes(defaults, range: window)
            if desk.mode != .source && desk.annotationsReady {
                desk.structure.styles(in: window, reading: desk.mode == .read) { kind, range in
                    switch kind {
                    case "heading1", "heading2", "heading3", "heading4", "heading5", "heading6", "strong":
                        let size: CGFloat = kind == "heading1" ? 28 : kind == "strong" ? 17 : 21
                        storage.addAttribute(.font, value: NSFont.boldSystemFont(ofSize: size), range: range)
                    case "italic": storage.addAttribute(.font, value: NSFontManager.shared.convert(font, toHaveTrait: .italicFontMask), range: range)
                    case "code": storage.addAttribute(.font, value: NSFont.monospacedSystemFont(ofSize: 16, weight: .regular), range: range)
                    case "strike": storage.addAttribute(.strikethroughStyle, value: 1, range: range)
                    case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
                    case "link", "task", "tag", "quote": storage.addAttribute(.foregroundColor, value: NSColor.systemTeal, range: range)
                    default: break
                    }
                }
            }
            storage.endEditing()
            view.typingAttributes = defaults
        }
    }
}
