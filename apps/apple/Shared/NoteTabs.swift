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
    /// Closes the tabs beside this one. Those with a fixed place stay.
    func closeOtherTabs(_ path: String) {
        guard panel == nil, !busy else { return }
        let others = tabs.filter { $0 != path && !pinned.contains($0) }
        guard note.path != path, !pinned.contains(note.path) else {
            for other in others { close(other) }
            return
        }
        transition(leaving: true) {
            let next = try await self.core.get(Note.self, "read", ["path": path])
            self.remember()
            for other in others { self.close(other) }
            self.show(next, at: self.tabPositions[path])
        }
    }
    func reopenTab() {
        guard panel == nil, !busy else { return }
        while let last = closed.popLast() {
            guard !tabs.contains(last.path) else { continue }
            tabPositions[last.path] = last
            go(last.path)
            return
        }
    }
}

struct NoteTabs: View {
    @ObservedObject var desk: Desk
    #if os(macOS)
    private let height: CGFloat = 38, target: CGFloat = 28
    #else
    @ScaledMetric private var height: CGFloat = 44
    private let target: CGFloat = 40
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
            .onChange(of: desk.note.path, initial: true) { _, path in
                proxy.scrollTo(path, anchor: .center)
            }
        }
    }

    private func tab(_ path: String) -> some View {
        let selected = desk.note.path == path, pinned = desk.pinned.contains(path)
        let blank = selected && desk.note.version.isEmpty
        let title = blank ? tr("New Note") : VaultEntry(path: path, kind: .note).title
        return HStack(spacing: 4) {
            Button {
                if !selected { desk.go(path) }
            } label: {
                HStack(spacing: 5) {
                    if pinned { Image(systemName: "pin.fill").font(.caption2).foregroundStyle(.secondary).accessibilityHidden(true) }
                    Text(title).lineLimit(1).truncationMode(.middle).frame(maxWidth: 165)
                }
                .frame(maxHeight: .infinity).contentShape(Rectangle())
            }
            .accessibilityLabel(pinned ? tr("{0}, pinned", title) : title)
            .accessibilityAddTraits(selected ? .isSelected : [])
            if !pinned {
                Button { desk.closeTab(path) } label: {
                    Image(systemName: "xmark").font(.caption).frame(minWidth: target, maxHeight: .infinity).contentShape(Rectangle())
                }.accessibilityLabel(tr("Close {0}", title))
            }
        }
        .font(.callout)
        .padding(.leading, 10)
        .padding(.trailing, pinned ? 10 : 0)
        .buttonStyle(.plain)
        .background(selected ? Color.accentColor.opacity(0.12) : Color.clear)
        .overlay(alignment: .bottom) { if selected { Color.accentColor.frame(height: 2) } }
        .help(path)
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
            #if os(macOS)
            if selected { Button(tr("Split Preview")) { desk.togglePreview() } }
            #endif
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
                .overlay(alignment: .leading) { if targeted { Color.accentColor.frame(width: 3) } }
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
