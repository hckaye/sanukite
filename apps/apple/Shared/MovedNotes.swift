import Foundation

/// Notes that another program gave another name or place, or took away. The open one is looked after in the desk.
extension Desk {
    /// Where a note is whose file may be gone: its own path when it is there, another one, or nil where nobody knows.
    func whereabouts(of path: String, in current: Core) async -> String? {
        let known = journals.first { $0.path == path }.map { (version: $0.version, text: $0.journal.base) }
        return await Task.detached(priority: .userInitiated) { () -> String? in
            current.lacks(path) ? current.moved(path, version: known?.version ?? "", text: known?.text) : path
        }.value
    }
    /// A note that is not on the screen goes on where it is now, with its tab, its place and the ways back to it.
    func goOn(_ path: String, at place: String) {
        if tabs.contains(place) { forget(path) }
        relocate(path, to: place)
    }
    /// Another program moved a note, perhaps together with its folder. The others go along before anyone misses them.
    func bringOthers() {
        let known = tabs + closed.map(\.path) + (stack + ahead).filter { !$0.blank }.map { $0.position.path }
        let others = Set(known).subtracting([note.path]).sorted(), current = core
        Task { _ = await follow(others, in: current) }
    }
    /// Returns those that nobody found.
    private func follow(_ paths: [String], in current: Core) async -> [String] {
        var lost: [String] = []
        for path in paths {
            let place = await whereabouts(of: path, in: current)
            guard current.root == core.root else { return [] }
            if path == note.path { continue }
            guard let place else { lost.append(path); continue }
            if place != path { goOn(path, at: place) }
        }
        return lost
    }
    /// The files of these tabs are gone. That can be for a moment only, so they get the same time as the open note.
    /// One that is not found then leaves the tabs, and can be opened again from the closed ones once its file is back.
    func missTabs(_ paths: [String]) {
        lostTabs.formUnion(paths)
        guard !lostTabs.isEmpty, !seeksTabs else { return }
        seeksTabs = true
        Task {
            defer { seeksTabs = false }
            while !lostTabs.isEmpty {
                try? await Task.sleep(for: .seconds(2))
                // First it is known what became of the open note.
                while missed != nil || busy { try? await Task.sleep(for: .milliseconds(100)) }
                let current = core, lost = tabs.filter { lostTabs.contains($0) && $0 != note.path }
                lostTabs = []
                for path in await follow(lost, in: current) where path != note.path { close(path) }
            }
        }
    }
    /// The note of the last time is not where it was. Until it is known what became of it, the page is a blank one.
    func seekLast(_ last: Position) {
        let current = core, page = document
        Task {
            @MainActor func waits() -> Bool {
                current.root == core.root && document == page && note.version.isEmpty && !dirty && !composing
            }
            let place = await whereabouts(of: last.path, in: current)
            // Something else can go on for a moment.
            while busy && waits() { try? await Task.sleep(for: .milliseconds(50)) }
            guard waits() else { return }
            if let place {
                let found: Note
                do { found = try await current.get(Note.self, "read", ["path": place]) }
                catch {
                    if waits() { tellUnread(place, error.localizedDescription) }
                    return
                }
                let looks = await self.looks(of: found)
                guard waits() else { return }
                if place != last.path {
                    goOn(last.path, at: place)
                    bringOthers()
                    tellMove(from: last.path, to: place)
                }
                var there = last
                there.path = place
                show(found, at: there, keepPanel: true, looks: looks)
                return
            }
            let kept = try? await current.get(Note.self, "missingNote", ["path": last.path])
            let tab = tabs.firstIndex(of: last.path), fixed = pinned.contains(last.path)
            let next = await nextTab(beside: last.path), looks = await self.looks(ofAny: next)
            guard waits() else { return }
            tabPositions[last.path] = last
            close(last.path)
            defaults.removeObject(forKey: "position." + core.root.path)
            if let next { showNeighbour(next, looks: looks) }
            let words = tr("“{0}” was deleted.", VaultEntry(path: last.path, kind: .note).title)
            guard let kept else { inform(words, untilSeen: true); return }
            offerUndo(words, leaving: true, untilSeen: true) {
                try await self.bringBack(kept, at: last, tab: tab, pinned: fixed)
            }
        }
    }
    /// The vault is open, and only the note of the last time is not.
    func tellUnread(_ path: String, _ reason: String) {
        toldUnread.insert(path)
        problem = UnreadNote(path: path, reason: reason).words
    }
    /// Notes that cannot be read hold nobody back. The first new one among them is named, where no other problem stands.
    func tellPassed(_ notes: [UnreadNote]) {
        guard problem.isEmpty, let first = notes.first(where: { !toldUnread.contains($0.path) }) else { return }
        toldUnread.insert(first.path)
        problem = first.words
    }
    func tellMove(from old: String, to next: String) {
        let old = VaultEntry(path: old, kind: .note), new = VaultEntry(path: next, kind: .note)
        let moved = old.title == new.title
        inform(tr("“{0}” is now “{1}”.", moved ? old.shown : old.title, moved ? new.shown : new.title), untilSeen: true)
    }
}

/// A note that is there and cannot be read.
struct UnreadNote {
    let path, reason: String
    var words: String { tr("“{0}” couldn’t be opened. {1}", VaultEntry(path: path, kind: .note).title, reason) }
}

extension Core {
    /// Where a note is whose file is gone, or nil where nobody knows. It is its own path where the file just came back.
    /// Another program can have written in the note before it moved it, and the index knows what it held then.
    func moved(_ path: String, version: String, text: String?) -> String? {
        guard lacks(path) else { return nil }
        if let text, let place = try? decoded(String?.self, "moved", ["path": path, "version": version, "text": text]) { return place }
        return try? decoded(String?.self, "moved", ["path": path, "version": ""])
    }
}
