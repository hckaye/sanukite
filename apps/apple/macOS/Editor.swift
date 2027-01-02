import SwiftUI
import AppKit

private final class NoteTextView: NSTextView {
    var activate: ((Int, Bool) -> Bool)?
    /// Makes the text larger or smaller by steps.
    var resize: ((Int) -> Void)?
    /// Takes files and pictures, at a place of the text or at the caret.
    var receive: (([AttachmentSource], Int?) -> Void)?
    /// Takes the page on the clipboard as Markdown. False where the plain text is pasted.
    var pastePage: (() -> Bool)?
    /// Where something is put in that is let go over a place.
    var opening: ((NSPoint) -> Int?)?
    /// A click on the title of a callout that folds, or on a link in a drawn row of the reading view.
    var touch: ((NSPoint) -> Bool)?
    /// The keys of the reading view: to the next title that folds, to the one before, and 0 to fold it. Whether it was taken.
    var fold: ((Int) -> Bool)?
    /// What a plain click at a place opens while somebody writes, and nil where it only brings the caret.
    var link: ((NSPoint) -> (() -> Void)?)?
    /// Whether the pointer is over something that a click opens.
    var opens: ((NSPoint) -> Bool)?
    /// Opens it in a new tab.
    var openApart: ((NSPoint) -> Bool)?
    /// A link opens a moment after the click, unless a second click comes.
    private var awaited: Task<Void, Never>?
    private var pointerArea: NSTrackingArea?
    /// A click on a drawn block, with or without Command. Whether it was taken.
    var press: ((NSPoint, Bool) -> Bool)?
    /// Brings the caret to the drawn cell under the pointer, and keeps it there until the menu for it is made.
    var aim: ((NSPoint?) -> Void)?
    /// Ticks the task at the caret. False where the key for it belongs to another command.
    var tick: (() -> Bool)?
    /// The keyboard came to the text or left it.
    var focusMoved: (() -> Void)?
    /// Brings a match of the search to its place on the page.
    var showMatch: ((Int) -> Void)?
    /// The match comes from a key or a menu, while the text and not the search bar has the keyboard.
    var searches = false
    fileprivate var scrolling = false
    private var lastWheel = Date.distantPast
    private var travel: CGFloat = 0
    /// The widest line, or nil where the lines are as wide as the window. The column stands in its middle.
    var column: CGFloat? { didSet { if column != oldValue { fitColumn() } } }
    /// Without wrapping, a long line goes on to the right, and the view scrolls there.
    var wraps = true { didSet { if wraps != oldValue { fitLines() } } }

    /// Escape goes back one step. A text that is only read hears of the key here.
    var escape: (() -> Void)?
    override func cancelOperation(_ sender: Any?) {
        escape?()
    }
    override func becomeFirstResponder() -> Bool {
        let taken = super.becomeFirstResponder()
        if taken { focusMoved?() }
        return taken
    }
    override func resignFirstResponder() -> Bool {
        let left = super.resignFirstResponder()
        if left { focusMoved?() }
        return left
    }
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
            lastWheel = Date()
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
        let writes = isEditable && !hasMarkedText()
        let sources = writes ? AttachmentSource.from(.general) : []
        if let receive, !sources.isEmpty { receive(sources, nil) }
        else if !writes || pastePage?() != true { super.paste(sender) }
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
        let point = convert(sender.draggingLocation, from: nil)
        receive(sources, opening?(point) ?? characterIndexForInsertion(at: point))
        return true
    }
    private func step(_ distance: CGFloat, by size: CGFloat) {
        travel += distance
        let steps = Int(travel / size)
        guard steps != 0 else { return }
        travel = 0
        resize?(steps.signum())
    }

    // The system only brings a match to the edge of the page.
    override func scrollRangeToVisible(_ range: NSRange) {
        let bar = enclosingScrollView?.isFindBarVisible == true && window?.firstResponder !== self
        if let showMatch, searches || bar, range.location != NSNotFound { showMatch(range.location) }
        else { super.scrollRangeToVisible(range) }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.modifierFlags.intersection([.command, .shift, .option, .control]) == .command, window?.firstResponder === self,
           event.characters(byApplyingModifiers: .command)?.lowercased() == KeyChord.tick.key, !hasMarkedText(),
           tick?() == true { return true }
        return super.performKeyEquivalent(with: event)
    }
    override func keyDown(with event: NSEvent) {
        let keys = event.modifierFlags.intersection([.command, .shift, .option, .control])
        let step = event.keyCode == 48 ? (keys == .shift ? -1 : 1) : 0
        if !isEditable, keys.isEmpty || (keys == .shift && step != 0), [36, 48, 49, 76].contains(event.keyCode),
           fold?(step) == true { return }
        super.keyDown(with: event)
    }
    override func menu(for event: NSEvent) -> NSMenu? {
        let pressed = event.type == .rightMouseDown || event.type == .leftMouseDown
        if pressed { aim?(convert(event.locationInWindow, from: nil)) }
        defer { if pressed { aim?(nil) } }
        return super.menu(for: event)
    }
    override func mouseDown(with event: NSEvent) {
        awaited?.cancel()
        let keys = event.modifierFlags.intersection([.command, .shift, .option, .control])
        if event.clickCount == 1, keys.isEmpty, touch?(convert(event.locationInWindow, from: nil)) == true { return }
        if event.clickCount == 1, keys.isEmpty, link?(convert(event.locationInWindow, from: nil)) != nil {
            guard comesUp(event) else { super.mouseDown(with: event); return }
            // The note can have changed while the button was down.
            guard let open = link?(convert(event.locationInWindow, from: nil)) else { return }
            awaited = Task {
                try? await Task.sleep(for: .seconds(min(NSEvent.doubleClickInterval, 0.2)))
                if !Task.isCancelled { open() }
            }
            return
        }
        if event.clickCount == 1, keys.isEmpty || keys == .command,
           press?(convert(event.locationInWindow, from: nil), keys == .command) == true { return }
        if event.clickCount == 1, let index = letter(at: convert(event.locationInWindow, from: nil)),
           activate?(index, event.modifierFlags.contains(.command)) == true { return }
        super.mouseDown(with: event)
    }
    /// The middle button opens a link in a new tab, as Command does.
    override func otherMouseDown(with event: NSEvent) {
        guard event.buttonNumber == 2, openApart?(convert(event.locationInWindow, from: nil)) == true else {
            super.otherMouseDown(with: event)
            return
        }
    }
    /// The letter under a place, or nil beside the text. An insertion point may be on either side of it, and the room
    /// behind the end of a line belongs to no letter.
    func letter(at point: NSPoint) -> Int? {
        guard let window, let text = textStorage?.mutableString else { return nil }
        let place = window.convertPoint(toScreen: convert(point, to: nil)), insertion = characterIndexForInsertion(at: point)
        for index in [insertion, insertion - 1] where index >= 0 && index < text.length {
            let range = text.rangeOfComposedCharacterSequence(at: index)
            if firstRect(forCharacterRange: range, actualRange: nil).contains(place) { return range.location }
        }
        return nil
    }
    /// Waits for the button to come up. False where the pointer moved on, which selects text.
    private func comesUp(_ event: NSEvent) -> Bool {
        guard let window else { return false }
        while let next = window.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]) {
            if next.type == .leftMouseUp { return true }
            let from = event.locationInWindow, to = next.locationInWindow
            guard hypot(to.x - from.x, to.y - from.y) < 4 else {
                window.postEvent(next, atStart: true)
                return false
            }
        }
        return false
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard pointerArea == nil else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self, userInfo: nil)
        addTrackingArea(area)
        pointerArea = area
    }
    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        if opens?(convert(event.locationInWindow, from: nil)) == true { NSCursor.pointingHand.set() }
    }
}

extension NoteTextView: NotePage {
    private var clip: NSClipView? { enclosingScrollView?.contentView }
    var pageTop: CGFloat { clip?.bounds.minY ?? 0 }
    var pageHeight: CGFloat { clip?.bounds.height ?? 0 }
    var lastTop: CGFloat { frame.height + (enclosingScrollView?.contentInsets.bottom ?? 0) - pageHeight }
    var textTop: CGFloat { textContainerOrigin.y }
    var textLeft: CGFloat { textContainerOrigin.x }
    var caretPlace: Int { NSMaxRange(selectedRange()) }
    var handMoves: Bool { scrolling || Date().timeIntervalSince(lastWheel) < 0.25 }
    func turn(to top: CGFloat) {
        guard let scroll = enclosingScrollView else { return }
        scroll.contentView.scroll(to: NSPoint(x: scroll.contentView.bounds.minX, y: top))
        scroll.reflectScrolledClipView(scroll.contentView)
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
        // The last line keeps room below it, and the text view keeps the caret out of that room.
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: 48, right: 0)
        scroll.scrollerInsets = NSEdgeInsets(top: 0, left: 0, bottom: -48, right: 0)
        let editor = NoteTextView(usingTextLayoutManager: true)
        editor.activate = { [weak coordinator = context.coordinator] index, command in
            coordinator?.activate(at: index, command: command) ?? false
        }
        editor.touch = { [weak coordinator = context.coordinator] in coordinator?.touch(at: $0) ?? false }
        editor.fold = { [weak coordinator = context.coordinator] step in
            (step == 0 ? coordinator?.turnChosenFold() : coordinator?.stepFold(step)) ?? false
        }
        editor.tick = { [weak preferences = self.preferences, weak desk = self.desk] in
            guard let preferences, let desk, preferences.isFree(.tick) else { return false }
            desk.tickTask()
            return true
        }
        if !preview { editor.focusMoved = { [weak coordinator = context.coordinator] in coordinator?.keyboardMoved() } }
        editor.opens = { [weak coordinator = context.coordinator] in coordinator?.opens(at: $0) ?? false }
        editor.openApart = { [weak coordinator = context.coordinator] in coordinator?.openApart(at: $0) ?? false }
        if !preview && reading == nil {
            editor.link = { [weak coordinator = context.coordinator] in coordinator?.link(at: $0) }
            editor.press = { [weak coordinator = context.coordinator] in coordinator?.press(at: $0, command: $1) ?? false }
            editor.aim = { [weak coordinator = context.coordinator] in coordinator?.aim(at: $0) }
            editor.opening = { [weak coordinator = context.coordinator] in coordinator?.opening(at: $0) }
            editor.pastePage = { [weak coordinator = context.coordinator] in coordinator?.pastePage() ?? false }
            editor.receive = { [weak desk = self.desk] sources, place in desk?.attach(sources, at: place) }
        }
        editor.resize = { [weak preferences = self.preferences, weak desk = self.desk] in preferences?.resizeText($0, telling: desk) }
        editor.escape = { [weak coordinator = context.coordinator] in coordinator?.stepBack() }
        editor.showMatch = { [weak coordinator = context.coordinator] in coordinator?.showMatch($0) }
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
        scroll.contentView.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.resized(_:)),
            name: NSView.frameDidChangeNotification, object: scroll.contentView)
        for (name, action) in [(NSScrollView.willStartLiveScrollNotification, #selector(Coordinator.handBegins(_:))),
                               (NSScrollView.didEndLiveScrollNotification, #selector(Coordinator.handEnds(_:)))] {
            NotificationCenter.default.addObserver(context.coordinator, selector: action, name: name, object: scroll)
        }
        context.coordinator.view = editor
        context.coordinator.hold.page = editor
        (editor.textLayoutManager?.textContentManager as? NSTextContentStorage)?.delegate = context.coordinator.glyphs
        editor.textLayoutManager?.delegate = context.coordinator.glyphs
        if preview { desk.scrolling.preview = context.coordinator }
        else {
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
        coordinator.moveTask?.cancel()
        coordinator.hold.release()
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
                let place = c.spot, switched = c.loaded != desk.textGeneration, moved = c.document != desk.document
                c.reading = reading
                c.document = desk.document
                c.loaded = desk.textGeneration
                c.lastPaint = desk.paint
                c.typography = preferences.typography
                c.mode = .read
                let content = reading?.text ?? desk.source
                if switched { view.string = content } else { view.textStorage?.become(content) }
                if moved || switched { c.hold.land(desk, reading: reading, newText: switched) }
                else if let place { c.hold.stay(place, reading: reading, enough: 8) }
                c.decorate()
                c.offerFolds()
            }
            return
        }
        // Another version of the reading view, with other notes in it, stays where the last one was.
        let stay = updated && c.document == desk.document && c.loaded == desk.textGeneration ? c.spot : nil
        c.reading = reading
        let covered = reading == nil && desk.mode == .read && desk.reading != nil
        let uncovered = c.covered && !covered
        // The reading view that covers the text begins where the text stands.
        if covered, let place = c.spot { desk.spot = place }
        let moved = c.document != desk.document, fresh = moved || updated || uncovered
        c.covered = covered
        if fresh {
            let newText = c.loaded != desk.textGeneration
            c.document = desk.document
            if newText || updated {
                c.loaded = desk.textGeneration
                // The same note with other notes in it, or with another tick.
                if let reading, !newText { view.textStorage?.become(reading.text) } else { view.string = reading?.text ?? desk.source }
                if reading == nil {
                    view.undoManager?.removeAllActions()
                    c.buffer.load(length: view.textStorage?.length ?? 0)
                    c.offer(desk.journal.steps)
                }
            }
            let selected = reading?.displayRange(desk.selection) ?? desk.selection
            view.setSelectedRange(selected)
            if let stay { c.hold.stay(stay, reading: reading) }
            else { c.hold.land(desk, reading: reading, newText: newText) }
            let away = desk.leavesKeyboard && desk.mode != .read
            if desk.ready && !covered && !away { c.claimKeyboard(asked: moved && desk.takesKeyboard) }
        }
        c.keepPlace(besides: [desk.splitPreview, desk.focusMode])
        let editable = reading == nil && desk.editable
        if view.isEditable != editable { view.isEditable = editable }
        // Looks that are on their way with the last key come without a page of plain text before them, also in another view.
        if !fresh && !arranged && desk.mode != .source && !desk.looksReady && c.typography == preferences.typography { return }
        if fresh || arranged || c.lastPaint != desk.paint || desk.mode != c.mode || c.typography != preferences.typography {
            c.typography = preferences.typography
            c.lastPaint = desk.paint
            // The line with the caret stays in its place while the marks around it come and go.
            let writes = c.mode != .read && reading == nil
            c.mode = desk.mode
            c.decorate(keepingCaret: writes)
            c.offerFolds()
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
        var moveTask: Task<Void, Never>?
        let hold = PageHold()
        private var revealed = LiveReveal.nothing
        private var revealTask: Task<Void, Never>?
        /// The attributes of plain text.
        private var plain: [NSAttributedString.Key: Any]?
        private var height: CGFloat = 0
        private var shownParts: [Bool] = []
        private var ticked: Int?
        private var spelling: Bool?
        /// The cell that the next menu is about. Its source is under the pointer by then, and the text view would
        /// choose another word of it.
        private var aimed: Int?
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
            hold.followCaret()
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view, !applying, document == desk.document, desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange()) ?? view.selectedRange()
            if desk.composing && !view.hasMarkedText() { textDidChange(notification) }
            // What is written beside a drawn block does not become a part of it.
            if !view.hasMarkedText(), mode == .live, reading == nil, let plain,
               ReadingLayout.belongsToBlock(view.typingAttributes) { view.typingAttributes = plain }
            desk.caretMoved()
            // After a click the page stays as it is.
            if NSApp.currentEvent?.type == .keyDown { hold.followCaret() }
            turnMarks()
        }
        /// The rows and columns of the table with the caret, in the menu of the text. The system may bring the same
        /// menu again, with what was added the last time.
        func textView(_ view: NSTextView, menu: NSMenu, for event: NSEvent, at charIndex: Int) -> NSMenu? {
            let own = NSUserInterfaceItemIdentifier("table"), plain = NSUserInterfaceItemIdentifier("plain")
            for item in menu.items where item.identifier == own || item.identifier == plain { menu.removeItem(item) }
            if reading == nil, !preview, let paste = menu.items.firstIndex(where: { $0.action == #selector(NSText.paste(_:)) }) {
                let item = NSMenuItem(title: tr("Paste as plain text"), action: #selector(NSTextView.pasteAsPlainText(_:)), keyEquivalent: "")
                item.identifier = plain
                menu.insertItem(item, at: paste + 1)
            }
            if let aimed { view.setSelectedRange(NSRange(location: aimed, length: 0)) }
            guard reading == nil, !preview, desk.editor === self, !view.hasMarkedText(), desk.inTable else { return menu }
            let steps = NSMenu(title: tr("Table"))
            steps.autoenablesItems = false
            for group in TableStep.groups {
                if steps.numberOfItems > 0 { steps.addItem(.separator()) }
                for step in group {
                    let item = NSMenuItem(title: tr(step.name), action: #selector(changeTable(_:)), keyEquivalent: "")
                    item.target = self
                    item.representedObject = step.rawValue
                    item.isEnabled = desk.offers(step)
                    steps.addItem(item)
                }
            }
            let table = NSMenuItem(title: tr("Table"), action: nil, keyEquivalent: ""), line = NSMenuItem.separator()
            table.submenu = steps
            for (place, item) in [table, line].enumerated() {
                item.identifier = own
                menu.insertItem(item, at: place)
            }
            return menu
        }
        @objc func changeTable(_ item: NSMenuItem) {
            if let step = item.representedObject as? String { desk.format(step) }
        }
        // The keys of the open link candidates. Otherwise the text view handles them itself.
        func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            if commandSelector == #selector(NSStandardKeyBindingResponding.cancelOperation(_:)), !textView.hasMarkedText() {
                if desk.editor !== self || !desk.closeMatching() { stepBack() }
                return true
            }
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
            case #selector(NSStandardKeyBindingResponding.complete(_:)): return desk.canChoose(at: caret) && desk.closeMatching()
            default: return false
            }
        }
        @objc func handBegins(_ notification: Notification) {
            (view as? NoteTextView)?.scrolling = true
            hold.release()
        }
        @objc func handEnds(_ notification: Notification) { (view as? NoteTextView)?.scrolling = false }
        /// A line that is being written does not go under a bar that comes up below it.
        @objc func resized(_ notification: Notification) {
            guard let page = hold.page else { return }
            let before = height
            height = page.pageHeight
            guard before > height, !preview, reading == nil, let view, view.window?.firstResponder === view,
                  let line = page.place(of: page.caretPlace) else { return }
            let below = line.top - page.pageTop
            if below >= 0, below < before { Task { [weak self] in self?.hold.followCaret() } }
        }
        @objc func scrolled(_ notification: Notification) {
            pageMoved()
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
        var spot: PageSpot? {
            guard document == desk.document, !covered,
                  let place = hold.target ?? hold.page?.spot(withCaret: mode != .read && reading == nil) else { return nil }
            guard let reading else { return place }
            return PageSpot(line: reading.sourceRange(NSRange(location: place.line, length: 0)).location, below: place.below)
        }
        /// The text gets the keyboard with a note that somebody asked for. What only changes by itself does not take it
        /// from the search in the sidebar or from another field.
        func claimKeyboard(asked: Bool) {
            guard let view, let window = view.window else { return }
            let now = window.firstResponder
            if asked || now == nil || now === window || now is NoteTextView { window.makeFirstResponder(view) }
        }
        func takeWord() {
            guard reading == nil, let view, let storage = view.textStorage, !applying, view.hasMarkedText() else { return }
            view.unmarkText()
            view.inputContext?.discardMarkedText()
            guard document == desk.document, desk.sourceEditor === self else { return }
            buffer.changed(desk, in: storage, marked: view.hasMarkedText())
            buffer.capture(desk, in: storage, marked: view.hasMarkedText())
        }
        var chosen: NSRange {
            get { view?.selectedRange() ?? NSRange(location: 0, length: 0) }
            set {
                guard let view, NSMaxRange(newValue) <= view.textStorage?.length ?? 0 else { return }
                view.setSelectedRange(newValue)
            }
        }
        func nameActions(_ items: [(name: String, act: () -> Bool)]) {
            guard let view, !items.isEmpty || view.accessibilityCustomActions()?.isEmpty == false else { return }
            view.setAccessibilityCustomActions(items.map { item in NSAccessibilityCustomAction(name: item.name, handler: { item.act() }) })
        }
        func take(_ change: TextMove) -> Bool {
            guard reading == nil, let view, let storage = view.textStorage, !applying, document == desk.document,
                  !view.hasMarkedText(), NSMaxRange(change.range) <= storage.length else { return false }
            let place = hold.target ?? hold.page?.spot(withCaret: mode != .read)
            let selection = change.place(view.selectedRange()), editable = view.isEditable
            applying = true
            if !editable { view.isEditable = true }
            view.breakUndoCoalescing()
            view.insertText(change.replacement, replacementRange: change.range)
            view.breakUndoCoalescing()
            if NSMaxRange(selection) <= storage.length { view.setSelectedRange(selection) }
            if !editable { view.isEditable = false }
            applying = false
            desk.selection = view.selectedRange()
            desk.changed()
            buffer.capture(desk, in: storage, marked: false)
            if let place { hold.stay(change.place(place), reading: nil, enough: 8) }
            return true
        }
        /// A click in the reading view on a link in a drawn row, or anywhere on a title that folds. Its links come first.
        func touch(at point: NSPoint) -> Bool {
            if mode == .read, let hit = hold.page?.block(at: point), hit.wraps {
                return hit.index.map { activate(at: $0, command: false) } ?? false
            }
            guard !desk.busy, desk.panel == nil, let callout = callout(at: point) else { return false }
            if mode == .read, let view {
                let parsed = reading?.markdown ?? desk.structure, index = view.characterIndexForInsertion(at: point)
                if parsed.links.contains(where: { $0.start <= index && index < $0.end }) || parsed.webLink(at: index) != nil { return false }
            }
            return turn(callout)
        }
        func capture() {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self else { return }
            desk.selection = reading?.sourceRange(view.selectedRange()) ?? view.selectedRange()
            desk.scroll = view.visibleRect.minY
            if let spot { desk.spot = spot }
            guard reading == nil else { return }
            buffer.capture(desk, in: storage, marked: view.hasMarkedText())
        }
        func insert(_ value: String, completion: Bool) {
            guard reading == nil, let view, !view.hasMarkedText(), desk.editable else { return }
            // SwiftUI brings the state of the desk to the view later, and a text view that is not
            // editable refuses every change. An insertion just after the desk stops being busy
            // would find the view still read-only.
            if !view.isEditable { view.isEditable = true }
            guard completion else {
                view.insertText(value, replacementRange: view.selectedRange())
                return
            }
            guard let text = view.textStorage?.mutableString,
                  let found = Markdown.completion(value, in: text, caret: view.selectedRange().location, tables: desk.tables) else { return }
            view.insertText(found.link, replacementRange: found.range)
        }
        func replace(_ edit: NoteEdit) -> Bool {
            guard let view, let storage = view.textStorage, !applying, document == desk.document,
                  desk.editor === self, desk.editable, !view.hasMarkedText(),
                  NSMaxRange(edit.range) <= storage.length else { return false }
            guard edit.range.length > 0 || !edit.replacement.isEmpty else {
                view.setSelectedRange(edit.selection)
                hold.followCaret()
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
                hold.followCaret()
            }
            applying = false
            if applied || !storage.string.utf8.elementsEqual(desk.source.utf8) { desk.changed() }
            capture()
            return applied
        }
        func pastePlain() {
            guard reading == nil, let view, !view.hasMarkedText(), desk.editable else { return }
            if !view.isEditable { view.isEditable = true }
            view.pasteAsPlainText(nil)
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
                hold.hold(caret.location, .show)
            }
            applying = false
            guard let caret else { return false }
            desk.selection = caret
            desk.changed()
            buffer.capture(desk, in: storage, marked: false)
            return true
        }
        func undo() {
            takeWord()
            view?.undoManager?.undo()
        }
        func redo() {
            takeWord()
            view?.undoManager?.redo()
        }
        func focus() {
            if let view { view.window?.makeFirstResponder(view) }
        }
        func letGo() {
            if let view, view.window?.firstResponder === view { view.window?.makeFirstResponder(nil) }
        }
        var hasKeyboard: Bool { view.map { $0.window?.firstResponder === $0 } ?? false }
        func keyboardMoved() {
            if desk.editor === self { desk.countAgain() }
            turnMarks()
        }
        /// What a plain click opens in live preview: a link, an address or a tag. Where the caret is in it already, the
        /// click only brings the caret to another place.
        func link(at point: NSPoint) -> (() -> Void)? {
            guard mode == .live, desk.mode == .live, let index = linked(at: point), let view, let text = view.textStorage?.mutableString,
                  let place = desk.structure.opened(at: index, in: text),
                  !(revealed.shows(place) && place.isTouched(by: view.selectedRange())) else { return nil }
            return { [weak self] in _ = self?.activate(at: index, command: false, clicked: true) }
        }
        /// Whether a click at a place opens something, perhaps with Command.
        func opens(at point: NSPoint) -> Bool {
            if mode == .live { return link(at: point) != nil }
            guard mode == .read, let index = linked(at: point), let text = view?.textStorage?.mutableString else { return false }
            let parsed = reading?.markdown ?? desk.structure
            return parsed.opened(at: index, in: text) != nil
        }
        func openApart(at point: NSPoint) -> Bool {
            guard opens(at: point), let index = linked(at: point) else { return false }
            return activate(at: index, command: true)
        }
        /// The letter under a place where links open now.
        private func linked(at point: NSPoint) -> Int? {
            guard let view = view as? NoteTextView, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, !desk.composing, !view.hasMarkedText() else { return nil }
            if let hit = hold.page?.block(at: point) {
                // A picture or a note shows its source.
                guard hit.table else { return nil }
                if hit.wraps { return hit.index }
            }
            return view.letter(at: point)
        }
        func activate(at index: Int, command: Bool, clicked: Bool = false) -> Bool {
            guard let view, !applying, !desk.busy, desk.panel == nil, document == desk.document,
                  desk.annotationsReady, !view.hasMarkedText() else { return false }
            // The places of an older page are no longer those of the text.
            guard let text = view.textStorage?.mutableString, reading == nil || desk.pageIsCurrent else { return false }
            let parsed = reading?.markdown ?? desk.structure
            if preview || desk.mode != .source, parsed.taskAt(index, in: text) != nil {
                return desk.toggleTask(at: reading?.sourceRange(NSRange(location: index, length: 0)).location ?? index)
            }
            guard preview || desk.mode == .read || command || clicked else { return false }
            if let tag = parsed.tag(at: index, in: text) { desk.searchTag(tag) }
            else if let link = parsed.links.first(where: { $0.start <= index && index < $0.end }) {
                // In the source, Command only tells a click on a link from one that brings the caret.
                desk.resolve(link.target, inNewTab: command && (preview || desk.mode != .source))
            }
            else if let link = parsed.webLink(at: index) { desk.open(link) }
            else { return false }
            return true
        }
        /// Brings the caret into the source of a drawn block, which opens under the pointer.
        func press(at point: NSPoint, command: Bool) -> Bool {
            guard let hit = drawn(at: point) else { return false }
            if command {
                if let index = hit.index { _ = activate(at: index, command: true) }
                return hit.wraps
            }
            land(hit)
            return true
        }
        /// The same for a menu, which is about the cell under the pointer. Nil once the menu is made.
        func aim(at point: NSPoint?) {
            if let point {
                aimed = nil
                guard let hit = drawn(at: point), hit.table else { return }
                land(hit)
                aimed = hit.place
            } else if let place = aimed {
                aimed = nil
                view?.setSelectedRange(NSRange(location: place, length: 0))
            }
        }
        private func drawn(at point: NSPoint) -> BlockHit? {
            guard mode == .live, let view, !applying, document == desk.document, desk.editor === self, desk.annotationsReady,
                  !desk.composing, !view.hasMarkedText() else { return nil }
            return hold.page?.block(at: point)
        }
        private func land(_ hit: BlockHit) {
            guard let view else { return }
            view.window?.makeFirstResponder(view)
            view.setSelectedRange(NSRange(location: hit.place, length: 0))
            showMarks()
            hold.hold(hit.place, .below(hit.below), enough: 8)
        }
        /// Where something is put in that is let go over a place: never into the source of something that is drawn, into
        /// a link, or between signs that are hidden. Below the last line that is the end of the note.
        func opening(at point: NSPoint) -> Int? {
            guard let view, let text = view.textStorage?.mutableString else { return nil }
            if let place = hold.page?.block(at: point)?.place { return place }
            let place = hold.page?.isBelowText(point) == true ? text.length : view.characterIndexForInsertion(at: point)
            guard document == desk.document, place <= text.length else { return place }
            guard desk.looksReady else { return Markdown.besideLink(place, in: text) }
            return mode == .live ? desk.structure.opening(at: place, in: text) : desk.structure.besideLink(place)
        }
        func tick(_ range: NSRange, _ value: String) -> Bool {
            guard reading == nil, let view, let storage = view.textStorage, !applying, document == desk.document,
                  !view.hasMarkedText(), NSMaxRange(range) <= storage.length else { return false }
            let selection = view.selectedRange(), editable = view.isEditable
            applying = true
            ticked = range.location - 1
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
        /// The search bar closes first, also when the keyboard is in the text.
        func stepBack() {
            guard let view, view.enclosingScrollView?.isFindBarVisible == true else {
                desk.stepBack()
                return
            }
            let command = NSMenuItem()
            command.tag = Int(NSTextFinder.Action.hideFindInterface.rawValue)
            NSApp.sendAction(NSSelectorFromString("performTextFinderAction:"), to: view, from: command)
            focus()
        }
        func find(replace: Bool) { search(replace ? .showReplaceInterface : .showFindInterface) }
        func findMatch(_ step: Int) { search(step > 0 ? .nextMatch : .previousMatch) }
        private func search(_ action: NSTextFinder.Action) {
            guard let view, !view.hasMarkedText() else { return }
            focus()
            let command = NSMenuItem()
            command.tag = Int(action.rawValue)
            guard let page = view as? NoteTextView, action != .showReplaceInterface, action != .showFindInterface else {
                NSApp.sendAction(NSSelectorFromString("performTextFinderAction:"), to: view, from: command)
                return
            }
            page.searches = true
            NSApp.sendAction(NSSelectorFromString("performTextFinderAction:"), to: view, from: command)
            Task { [weak page] in
                try? await Task.sleep(for: .milliseconds(300))
                page?.searches = false
            }
        }
        /// Brings a match to its place on the page, and opens the callout that hides it.
        func showMatch(_ place: Int) {
            let source = reading?.sourceRange(NSRange(location: place, length: 0)).location ?? place
            if mode == .read, desk.unfold(around: source) { desk.paint += 1 }
            hold.hold(place, .show)
        }
        /// What live preview shows as it is written, or nil in the other views. Without the keyboard, the text has
        /// no caret that could be seen. The search bar brings its matches to light.
        func reveal() -> LiveReveal? {
            guard mode == .live, !preview, reading == nil, let view, let text = view.textStorage?.mutableString else { return nil }
            guard view.window?.firstResponder === view || view.enclosingScrollView?.isFindBarVisible == true else { return .nothing }
            return settled(LiveReveal(view.selectedRange(), in: text, of: desk.structure))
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
        func turnMarks() {
            guard mode == .live, revealTask == nil else { return }
            revealTask = Task { [weak self] in
                // The text must not move while the button of a pointer is down on it.
                repeat { try? await Task.sleep(for: .milliseconds(20)) } while NSEvent.pressedMouseButtons & 1 == 1
                guard let self else { return }
                self.revealTask = nil
                self.showMarks()
            }
        }
        private func showMarks() {
            guard let view, let storage = view.textStorage, !applying, !view.hasMarkedText(), !desk.composing,
                  document == desk.document, desk.looksReady, let next = reveal(), next != revealed else { return }
            let all = NSRange(location: 0, length: storage.length)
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
            guard let view, !view.hasMarkedText(), let storage = view.textStorage, document == desk.document,
                  force || reading != nil || desk.looksReady || desk.mode == .source else { return }
            let target = painted.update(text: storage.mutableString, force: force) {
                let rect = view.visibleRect
                return (view.characterIndexForInsertion(at: NSPoint(x: rect.minX, y: rect.minY)),
                        view.characterIndexForInsertion(at: NSPoint(x: rect.maxX, y: rect.maxY)))
            }
            guard let window = target else { return }
            revealed = reveal() ?? .nothing
            defer { pageMoved() }
            hold.keep(withCaret: keepingCaret ?? (mode != .read && reading == nil)) { paint(window, in: storage) }
        }
        /// The looks follow the typing: only the lines that an edit changed are painted.
        func restyle(_ change: LookChange?) {
            guard let view, let storage = view.textStorage, !applying, !preview, reading == nil, mode == .live, desk.mode == .live,
                  document == desk.document, desk.looksReady, !view.hasMarkedText() else { return }
            applying = true
            defer { applying = false }
            let next = reveal() ?? .nothing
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
            // A page whose long lines do not wrap has no width. What is drawn then takes that of the window.
            let endless = (view as? NoteTextView)?.wraps == false
            let room = (endless ? view.enclosingScrollView?.contentSize.width : nil).map { $0 - 2 * view.textContainerInset.width }
                ?? view.textContainer?.size.width ?? 0
            let padding = view.textContainer?.lineFragmentPadding ?? 0
            let plain = typography.apply(to: storage, in: window, markdown: markdown,
                                         reading: mode == .read, live: mode == .live ? revealed : nil,
                                         embeds: reading?.blocks ?? [],
                                         width: max(0, room - 2 * padding),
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
