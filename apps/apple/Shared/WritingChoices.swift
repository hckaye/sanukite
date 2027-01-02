import Foundation
#if os(iOS)
import UIKit
#endif

/// The view that a window begins with.
enum StartView: String, CaseIterable {
    case live, source, split, read
    var title: String { self == .split ? tr("Split View") : editing.title }
    var editing: Editing {
        switch self {
        case .live, .split: return .live
        case .source: return .source
        case .read: return .read
        }
    }
    /// An iPhone has no room for two views.
    @MainActor static var offered: [StartView] {
        #if os(iOS)
        if UIDevice.current.userInterfaceIdiom != .pad { return allCases.filter { $0 != .split } }
        #endif
        return allCases
    }
}

/// How notes are written on this device. The windows read it where they need it.
struct WritingChoices: Equatable {
    static let indents = [2, 4, 8], delays = [300, 500, 1000, 2000]
    var view = StartView.live
    var limitsWidth = false
    var continuesLists = true
    var wraps = true
    /// What was copied from a page of the web comes as Markdown.
    var pastesPages = true
    /// The spaces of one level of a list.
    var indent = 4
    #if os(iOS)
    /// Phones and tablets have always followed the choice of the system here.
    var spelling = true
    #else
    var spelling = false
    #endif
    /// Milliseconds from the last change to the save.
    var delay = 300
    var showsCounts = true
    var showsTools = true

    init() {}
    init(_ defaults: UserDefaults) {
        func flag(_ key: String, _ initial: Bool) -> Bool { defaults.object(forKey: key) as? Bool ?? initial }
        view = StartView(rawValue: defaults.string(forKey: "defaultView") ?? "") ?? .live
        limitsWidth = flag("limitWidth", false)
        continuesLists = flag("continueLists", true)
        wraps = flag("wrapLines", true)
        pastesPages = flag("pastePages", true)
        spelling = flag("spellCheck", spelling)
        showsCounts = flag("showCounts", true)
        showsTools = flag("showTools", true)
        let indent = defaults.integer(forKey: "indentSize"), delay = defaults.integer(forKey: "saveDelay")
        if Self.indents.contains(indent) { self.indent = indent }
        if Self.delays.contains(delay) { self.delay = delay }
    }
    /// Only what differs from the beginning is written.
    func save(to defaults: UserDefaults) {
        let initial = WritingChoices()
        func keep<Value: Equatable>(_ key: String, _ value: Value, _ usual: Value) {
            if value == usual { defaults.removeObject(forKey: key) } else { defaults.set(value, forKey: key) }
        }
        keep("defaultView", view.rawValue, initial.view.rawValue)
        keep("limitWidth", limitsWidth, initial.limitsWidth)
        keep("continueLists", continuesLists, initial.continuesLists)
        keep("wrapLines", wraps, initial.wraps)
        keep("pastePages", pastesPages, initial.pastesPages)
        keep("indentSize", indent, initial.indent)
        keep("spellCheck", spelling, initial.spelling)
        keep("saveDelay", delay, initial.delay)
        keep("showCounts", showsCounts, initial.showsCounts)
        keep("showTools", showsTools, initial.showsTools)
    }
}

extension Desk {
    var writing: WritingChoices { WritingChoices(defaults) }
    /// Shows the note in the view of the settings.
    func begin(in view: StartView) {
        switchMode(view.editing)
        guard mode == view.editing, splitPreview != (view == .split) else { return }
        splitPreview = view == .split
        if splitPreview { focusMode = false }
    }

    /// Where the next new note goes: beside the open one, or to the top of the vault. Kept for each vault.
    var newNotesBeside: Bool {
        get { defaults.bool(forKey: "newNotes." + core.root.path) }
        set {
            objectWillChange.send()
            defaults.set(newValue, forKey: "newNotes." + core.root.path)
        }
    }
    static var usualAttachments: String { tr("Attachments") }
    /// The folder for attachments, or nothing for the top of the vault. Kept for each vault.
    var attachmentFolder: String {
        get { defaults.string(forKey: "attachments." + core.root.path) ?? Self.usualAttachments }
        set {
            objectWillChange.send()
            let key = "attachments." + core.root.path
            if newValue == Self.usualAttachments { defaults.removeObject(forKey: key) } else { defaults.set(newValue, forKey: key) }
        }
    }
    func attachmentPath(_ name: String) -> String { attachmentFolder.isEmpty ? name : attachmentFolder + "/" + name }
    /// The path that a person typed for a folder, or nil where no folder can have it.
    static func folderPath(_ typed: String) -> String? {
        var path = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        while path.hasSuffix("/") { path.removeLast() }
        guard !path.isEmpty else { return "" }
        let wrong = CharacterSet(charactersIn: "\\:*?\"<>|#^[]").union(.controlCharacters)
        let valid = path.split(separator: "/", omittingEmptySubsequences: false).allSatisfy { part in
            !part.isEmpty && !part.hasPrefix(".") && !part.hasSuffix(".") && !part.hasPrefix(" ") && !part.hasSuffix(" ")
                && part.rangeOfCharacter(from: wrong) == nil
        }
        return valid ? path : nil
    }
}
