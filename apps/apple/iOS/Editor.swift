import SwiftUI
import UIKit

struct Editor: UIViewRepresentable {
    @ObservedObject var desk: Desk
    func makeCoordinator() -> Coordinator { Coordinator(desk) }
    func makeUIView(context: Context) -> UITextView {
        let editor = UITextView(usingTextLayoutManager: true)
        editor.delegate = context.coordinator
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        editor.addGestureRecognizer(tap)
        editor.font = UIFont.preferredFont(forTextStyle: .body)
        editor.adjustsFontForContentSizeCategory = true
        editor.accessibilityLabel = "Markdown 本文"
        editor.backgroundColor = .clear
        editor.keyboardDismissMode = .interactive
        editor.smartQuotesType = .no
        editor.smartDashesType = .no
        editor.textContainerInset = UIEdgeInsets(top: 20, left: 18, bottom: 80, right: 18)
        desk.editor?.capture()
        context.coordinator.view = editor
        context.coordinator.buffer.observe(editor.textStorage)
        desk.editor = context.coordinator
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
        coordinator.applying = true
        defer { coordinator.applying = false }
        let fresh = coordinator.document != desk.document
        if fresh {
            coordinator.document = desk.document
            if coordinator.loaded != desk.textGeneration {
                coordinator.loaded = desk.textGeneration
                editor.text = desk.source
                coordinator.buffer.reset(length: editor.textStorage.length)
            }
            let selected = desk.selection
            let y = desk.scroll
            editor.selectedRange = selected
            if y > 0 { editor.setContentOffset(CGPoint(x: 0, y: y), animated: false) }
            else { editor.scrollRangeToVisible(selected) }
        }
        if editor.isEditable != desk.editable { editor.isEditable = desk.editable }
        if fresh || coordinator.mode != desk.mode || coordinator.lastPaint != desk.paint {
            coordinator.mode = desk.mode
            coordinator.lastPaint = desk.paint
            coordinator.decorate()
        }
    }
    @MainActor final class Coordinator: NSObject, UITextViewDelegate, UIGestureRecognizerDelegate, EditorLink {
        let desk: Desk
        weak var view: UITextView?
        var document = -1
        var loaded = -1
        var lastPaint = -1
        var mode: Editing?
        var applying = false
        let buffer = EditorBuffer()
        var painted = Markdown.PaintWindow()
        var scrollTask: Task<Void, Never>?
        init(_ desk: Desk) { self.desk = desk }
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard let view else { return false }
            return desk.mode != .source && view.markedTextRange == nil && view.selectedRange.length == 0 &&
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
            if desk.mode == .read {
                if let link = desk.structure.links.first(where: { $0.start <= index && index < $0.end }) {
                    desk.resolve(link.target)
                }
            } else if desk.mode == .live, view.isEditable,
                      let (range, value) = desk.structure.taskAt(index, in: view.textStorage.mutableString) {
                let selection = view.selectedRange
                view.selectedRange = range
                view.insertText(value)
                view.selectedRange = selection
                capture()
            }
        }
        // Tab accepts the first link candidate. Any other input passes through.
        func textView(_ editor: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard text == "\t", !applying, document == desk.document, desk.editor === self,
                  editor.markedTextRange == nil else { return true }
            return !desk.completeFirst(at: editor.selectedRange)
        }
        func textViewDidChange(_ editor: UITextView) {
            guard !applying, document == desk.document, desk.editor === self else { return }
            buffer.changed(desk, in: editor.textStorage, marked: editor.markedTextRange != nil)
        }
        func textViewDidChangeSelection(_ editor: UITextView) {
            guard !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = editor.selectedRange
            if desk.composing && editor.markedTextRange == nil { textViewDidChange(editor) }
        }
        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            guard !applying else { return }
            desk.scroll = scrollView.contentOffset.y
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
        func capture() {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = view.selectedRange
            desk.scroll = view.contentOffset.y
            buffer.capture(desk, in: view.textStorage, marked: view.markedTextRange != nil)
        }
        func insert(_ value: String, completion: Bool) {
            guard let view, view.markedTextRange == nil, desk.editable else { return }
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
        func undo() { view?.undoManager?.undo() }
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
            let font = UIFont.preferredFont(forTextStyle: .body)
            let defaults: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: UIColor.label]
            storage.beginEditing()
            storage.setAttributes(defaults, range: window)
            if desk.mode != .source && desk.annotationsReady {
                desk.structure.styles(in: window, reading: desk.mode == .read) { kind, range in
                    switch kind {
                    case "heading1", "heading2", "heading3", "heading4", "heading5", "heading6":
                        let style: UIFont.TextStyle = kind == "heading1" ? .title1 : .title3
                        storage.addAttribute(.font, value: UIFont.preferredFont(forTextStyle: style), range: range)
                    case "strong": storage.addAttribute(.font, value: UIFont.boldSystemFont(ofSize: font.pointSize), range: range)
                    case "italic": storage.addAttribute(.font, value: UIFont.italicSystemFont(ofSize: font.pointSize), range: range)
                    case "code": storage.addAttribute(.font, value: UIFont.monospacedSystemFont(ofSize: font.pointSize, weight: .regular), range: range)
                    case "strike": storage.addAttribute(.strikethroughStyle, value: 1, range: range)
                    case "underline": storage.addAttribute(.underlineStyle, value: 1, range: range)
                    case "link", "tag", "quote", "task":
                        storage.addAttribute(.foregroundColor, value: UIColor.systemTeal, range: range)
                    default: break
                    }
                }
            }
            storage.endEditing()
            view.typingAttributes = defaults
        }
    }
}
