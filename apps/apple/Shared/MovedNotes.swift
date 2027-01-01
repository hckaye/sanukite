import Foundation

/// A folder whose notes are below another one now, as the new path of one of them tells.
struct FolderShift: Equatable {
    let from, to: String
    let seen: Date

    /// Nil where the note only has another name.
    init?(of old: String, to next: String, at time: Date = Date()) {
        var before = old.split(separator: "/"), after = next.split(separator: "/")
        guard before.count > 1, before.last == after.last else { return nil }
        before.removeLast()
        after.removeLast()
        while before.count > 1, after.count > 1, before.last == after.last {
            before.removeLast()
            after.removeLast()
        }
        guard before != after else { return nil }
        from = before.joined(separator: "/")
        to = after.joined(separator: "/")
        seen = time
    }
    /// Where a note of the folder would be now.
    func place(of path: String) -> String? {
        guard path.hasPrefix(from + "/") else { return nil }
        let inside = String(path.dropFirst(from.count + 1))
        return to.isEmpty ? inside : to + "/" + inside
    }
}

/// Notes that another program gave another name or place, or took away. The open one is looked after in the desk.
extension Desk {
    /// Where a note is whose file may be gone: its own path when it is there, another one, or nil where nobody knows.
    func whereabouts(of path: String, in current: Core) async -> String? {
        // A folder that got its name long ago says nothing about a note that goes now.
        let near = shifts.filter { $0.seen.timeIntervalSinceNow > -60 }.reversed().compactMap { $0.place(of: path) }
        let kept = journals.first { $0.path == path }.map { (version: $0.version, text: $0.journal.base) }
        return await Task.detached(priority: .userInitiated) { () -> String? in
            guard current.lacks(path) else { return path }
            let beside = near.first { !current.lacks($0) }
            var known = kept
            if known == nil, let last = try? current.decoded(Note.self, "missingNote", ["path": path]) { known = (last.version, last.text) }
            guard let known else { return beside }
            if let beside, (try? current.decoded(Note.self, "read", ["path": beside]))?.version == known.version { return beside }
            return current.moved(path, version: known.version, text: known.text) ?? beside
        }.value
    }
    /// A note that is not on the screen goes on where it is now, with its tab, its place and the ways back to it.
    func goOn(_ path: String, at place: String) {
        if tabs.contains(place) { forget(path) }
        relocate(path, to: place)
        learn(path, place)
    }
    /// Keeps in mind which folder got another name or place.
    private func learn(_ old: String, _ next: String) {
        guard let shift = FolderShift(of: old, to: next) else { return }
        shifts.removeAll { $0.from == shift.from && $0.to == shift.to }
        shifts.append(shift)
    }
    /// The notes of the same folder went along. They are not waited for, since it is known where they are.
    func bringOthers(of old: String, to next: String) {
        learn(old, next)
        guard let shift = FolderShift(of: old, to: next) else { return }
        let known = tabs + closed.map(\.path) + (stack + ahead).filter { !$0.blank }.map { $0.position.path }
        let others = Set(known.filter { $0 != note.path && shift.place(of: $0) != nil }).sorted(), current = core
        guard !others.isEmpty else { return }
        Task { _ = await follow(others, in: current) }
    }
    /// Returns those that nobody found.
    private func follow(_ paths: [String], in current: Core) async -> [String] {
        var left = paths, known = 0
        repeat {
            known = shifts.count
            var lost: [String] = []
            for path in left {
                let place = await whereabouts(of: path, in: current)
                guard current.root == core.root else { return [] }
                if path == note.path { continue }
                guard let place else { lost.append(path); continue }
                if place != path { goOn(path, at: place) }
            }
            left = lost
        // One that was found later tells where the others of its folder are.
        } while !left.isEmpty && shifts.count > known
        return left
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
                // What became of the open note tells where its folder is.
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
                guard let found = try? await current.get(Note.self, "read", ["path": place]) else { return }
                let looks = await self.looks(of: found)
                guard waits() else { return }
                if place != last.path {
                    goOn(last.path, at: place)
                    bringOthers(of: last.path, to: place)
                    tellMove(from: last.path, to: place)
                }
                var there = last
                there.path = place
                show(found, at: there, keepPanel: true, looks: looks)
                return
            }
            let kept = try? await current.get(Note.self, "missingNote", ["path": last.path])
            let tab = tabs.firstIndex(of: last.path), fixed = pinned.contains(last.path)
            let next = try? await nextTab(beside: last.path), looks = await self.looks(ofAny: next)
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
    func tellMove(from old: String, to next: String) {
        let old = VaultEntry(path: old, kind: .note), new = VaultEntry(path: next, kind: .note)
        let moved = old.title == new.title
        inform(tr("“{0}” is now “{1}”.", moved ? old.shown : old.title, moved ? new.shown : new.title), untilSeen: true)
    }
}

extension Core {
    /// Where a note is whose file is gone, or nil where nobody knows. It is its own path where the file just came back.
    func moved(_ path: String, version: String, text: String) -> String? {
        guard lacks(path) else { return nil }
        return try? decoded(String?.self, "moved", ["path": path, "version": version, "text": text])
    }
}
