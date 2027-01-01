import SwiftUI

extension Desk {
    /// The tabs in their order, those with a fixed place first.
    private func sortTabs() {
        tabs = tabs.filter { pinned.contains($0) } + tabs.filter { !pinned.contains($0) }
        saveTabs()
    }
    func saveTabs() {
        defaults.set(tabs, forKey: "tabs." + core.root.path)
        defaults.set(pinned.sorted(), forKey: "pinned." + core.root.path)
    }
    /// The tabs of the last time. The list of notes tells later which of them are gone.
    func restoreTabs() {
        tabs = defaults.stringArray(forKey: "tabs." + core.root.path) ?? []
        pinned = Set(defaults.stringArray(forKey: "pinned." + core.root.path) ?? [])
    }
    func pinTab(_ path: String) {
        if pinned.remove(path) == nil { pinned.insert(path) }
        sortTabs()
    }
    /// Puts a tab in the place of another one of its kind.
    @discardableResult
    func moveTab(_ path: String, to target: String) -> Bool {
        guard path != target, let from = tabs.firstIndex(of: path), let to = tabs.firstIndex(of: target),
              pinned.contains(path) == pinned.contains(target) else { return false }
        tabs.remove(at: from)
        tabs.insert(path, at: to)
        saveTabs()
        return true
    }
    /// The tab beside this one, where the two may change places.
    func neighbour(of path: String, _ step: Int) -> String? {
        guard let index = tabs.firstIndex(of: path), tabs.indices.contains(index + step),
              pinned.contains(tabs[index + step]) == pinned.contains(path) else { return nil }
        return tabs[index + step]
    }
    /// Moves the tab of the open note by one place.
    func shiftTab(_ step: Int) {
        if let other = neighbour(of: note.path, step) { moveTab(note.path, to: other) }
    }
    /// Closes the tabs beside this one. Those with a fixed place stay.
    func closeOtherTabs(_ path: String) {
        guard panel == nil, !busy else { return }
        let others = tabs.filter { $0 != path && !pinned.contains($0) }
        guard note.path != path, !pinned.contains(note.path) else {
            for other in others { close(other) }
            return
        }
        transition(leaving: true) {
            // Who chose a note that cannot be read hears it again.
            self.toldUnread.remove(path)
            let next = await self.firstTab(of: [path] + self.tabs.filter { $0 != path && self.pinned.contains($0) })
            let looks = await self.looks(ofAny: next)
            self.remember()
            for other in others { self.close(other) }
            self.show(next ?? self.untitled(), at: next.flatMap { self.tabPositions[$0.path] }, looks: looks)
        }
    }
    /// The notes that were on the screen last, without the open one.
    var recent: [String] {
        let visited = stack.reversed().filter { !$0.blank }.map { $0.position.path }
        let paths = visited + Array(tabs.reversed()) + closed.reversed().map { $0.path }
        var seen: Set<String> = [note.path], found: [String] = []
        for path in paths where found.count < 8 && seen.insert(path).inserted && tree.contains(path) { found.append(path) }
        return found
    }
    /// The path for a typed name that no note has yet, or nil where it cannot be the name of one.
    func creatable(_ typed: String) -> String? {
        let signs = CharacterSet(charactersIn: "\"#|[]:*?<>()\\").union(.newlines)
        guard typed.rangeOfCharacter(from: signs) == nil, !typed.hasPrefix("-") else { return nil }
        let parts = typed.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.allSatisfy({ !$0.isEmpty && !$0.hasPrefix(".") }) else { return nil }
        let file = typed.lowercased().hasSuffix(".md") ? typed : typed + ".md", name = String(file.dropLast(3))
        guard !name.isEmpty, !tree.hasNote(named: name) else { return nil }
        let folder = newNotesBeside && parts.count == 1 ? (note.path as NSString).deletingLastPathComponent : ""
        return folder.isEmpty ? file : folder + "/" + file
    }
    /// Whether the tab holds a new note without a file.
    func isBlank(_ path: String) -> Bool { path == note.path && note.version.isEmpty }
    func tabTitle(_ path: String) -> String {
        isBlank(path) ? tr("New Note") : VaultEntry(path: path, kind: .note).title
    }
    func reopenTab() {
        guard panel == nil, !busy else { return }
        closed.removeAll { tabs.contains($0.path) }
        // One whose file is gone waits until that is back. The others leave when their note is on the screen.
        guard let place = closed.lastIndex(where: { tree.contains($0.path) }) ?? closed.indices.last else { return }
        let last = closed[place]
        tabPositions[last.path] = last
        go(last.path, atTab: last.tab, pinned: last.pinned == true)
    }
}

/// Every open tab with the folder of its note, for more tabs than their strip shows.
struct OpenTabs: View {
    @ObservedObject var desk: Desk
    var body: some View {
        List(desk.visibleTabs, id: \.self) { row($0) }
    }
    private func row(_ path: String) -> some View {
        let selected = desk.note.path == path, folder = VaultEntry(path: path, kind: .note).parent
        return Button {
            if selected { desk.closePanel() } else { desk.go(path) }
        } label: {
            HStack(spacing: 8) {
                Image(systemName: "checkmark").foregroundStyle(.jade).opacity(selected ? 1 : 0)
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: desk.tabTitle(path)).oneLine()
                    if !folder.isEmpty { Text(verbatim: folder).font(.caption).foregroundStyle(.muted).oneLine() }
                }
                Spacer(minLength: 0)
                if desk.pinned.contains(path) {
                    Image(systemName: "pin.fill").font(.caption).foregroundStyle(.muted)
                }
            }
            .frame(maxWidth: .infinity, minHeight: Look.target, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(desk.busy)
        .accessibilityLabel(desk.pinned.contains(path) ? tr("{0}, pinned", desk.tabTitle(path)) : desk.tabTitle(path))
        .accessibilityValue(folder)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct NoteTabs: View {
    @ObservedObject var desk: Desk
    #if os(macOS)
    private let height: CGFloat = 38, widest: CGFloat = 165
    #else
    @ScaledMetric private var height: CGFloat = 44
    @ScaledMetric private var widest: CGFloat = 165
    #endif
    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 1) {
                    ForEach(desk.visibleTabs, id: \.self) { path in
                        tab(path).modifier(TabDrag(desk: desk, path: path)).id(path)
                    }
                }
            }
            .frame(height: height)
            .onChange(of: desk.note.path, initial: true) { _, path in show(path, proxy) }
            .onChange(of: desk.visibleTabs.count) { _, _ in show(desk.note.path, proxy) }
        }
    }
    private func show(_ path: String, _ proxy: ScrollViewProxy) {
        proxy.scrollTo(path, anchor: .center)
        // A tab that has just come has no place yet.
        Task { @MainActor in proxy.scrollTo(path, anchor: .center) }
    }

    private func tab(_ path: String) -> some View {
        let selected = desk.note.path == path, pinned = desk.pinned.contains(path)
        let blank = desk.isBlank(path), title = desk.tabTitle(path)
        return HStack(spacing: 4) {
            Button {
                if !selected { desk.go(path) }
            } label: {
                HStack(spacing: 5) {
                    if pinned { Image(systemName: "pin.fill").font(.caption2).foregroundStyle(.muted).accessibilityHidden(true) }
                    Text(title).lineLimit(1).truncationMode(.middle).frame(maxWidth: widest)
                }
                .frame(minWidth: Look.target, maxHeight: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .accessibilityLabel(pinned ? tr("{0}, pinned", title) : title)
            .accessibilityAddTraits(selected ? .isSelected : [])
            if !pinned {
                Button { desk.closeTab(path) } label: {
                    Image(systemName: "xmark").font(.caption).frame(minWidth: Look.target, maxHeight: .infinity).contentShape(Rectangle())
                }.accessibilityLabel(tr("Close {0}", title))
            }
        }
        .font(.callout)
        .padding(.leading, 10)
        .padding(.trailing, pinned ? 10 : 0)
        .buttonStyle(.plain)
        .background(selected ? Color.jade.opacity(0.12) : Color.clear)
        .overlay(alignment: .bottom) { if selected { Color.jade.frame(height: 2) } }
        .help(blank ? "" : VaultEntry(path: path, kind: .note).hint)
        .contextMenu {
            Button(tr("Close Tab")) { desk.closeTab(path) }
            Button(tr("Close Other Tabs")) { desk.closeOtherTabs(path) }.disabled(desk.tabs.count < 2)
            Button(tr("Reopen Closed Tab")) { desk.reopenTab() }.disabled(desk.closed.isEmpty)
            if !blank {
                Divider()
                Button(pinned ? tr("Unpin Tab") : tr("Pin Tab")) { desk.pinTab(path) }
                if let other = desk.neighbour(of: path, -1) { Button(tr("Move Tab Left")) { desk.moveTab(path, to: other) } }
                if let other = desk.neighbour(of: path, 1) { Button(tr("Move Tab Right")) { desk.moveTab(path, to: other) } }
                Divider()
                Button(tr("Rename…")) { desk.fileAction = .rename(VaultEntry(path: path, kind: .note)) }
            }
            if selected && desk.wide { Button(tr("Split View")) { desk.togglePreview() } }
        }
    }
}

/// A tab takes the place of the one it is dropped on. Over the text it becomes a link, as in the list.
private struct TabDrag: ViewModifier {
    let desk: Desk
    let path: String
    @State private var targeted = false
    func body(content: Content) -> some View {
        if VaultDrag.available && desk.tabs.contains(path) {
            content
                .overlay(alignment: .leading) { if targeted { Color.jade.frame(width: 3) } }
                .draggable(VaultDrag(session: desk.syncID, path: path))
                .dropDestination(for: VaultDrag.self) { items, _ in
                    guard let item = items.first, items.count == 1, item.session == desk.syncID else { return false }
                    return desk.moveTab(item.path, to: path)
                } isTargeted: { targeted = $0 }
        } else {
            content
        }
    }
}
