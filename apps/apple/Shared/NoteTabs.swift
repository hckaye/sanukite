import SwiftUI

struct NoteTabs: View {
    @ObservedObject var desk: Desk
    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 1) {
                    ForEach(desk.visibleTabs, id: \.self) { path in
                        tab(path).id(path)
                    }
                }
            }
            .frame(height: 38)
            .onChange(of: desk.note.path, initial: true) { _, path in
                proxy.scrollTo(path, anchor: .center)
            }
        }
    }

    private func tab(_ path: String) -> some View {
        let selected = desk.note.path == path
        let blank = selected && desk.note.version.isEmpty
        let title = blank ? tr("New Note") : VaultEntry(path: path, kind: .note).title
        return HStack(spacing: 4) {
            Button {
                if !selected { desk.go(path) }
            } label: {
                Text(title).lineLimit(1).truncationMode(.middle).frame(maxWidth: 165)
            }
            .accessibilityAddTraits(selected ? .isSelected : [])
            Button { desk.closeTab(path) } label: {
                Image(systemName: "xmark").font(.caption).frame(width: 26, height: 28)
            }.accessibilityLabel(tr("Close {0}", title))
        }
        .font(.callout)
        .padding(.leading, 10)
        .padding(.vertical, 3)
        .buttonStyle(.plain)
        .background(selected ? Color.accentColor.opacity(0.12) : Color.clear)
        .overlay(alignment: .bottom) { if selected { Color.accentColor.frame(height: 2) } }
        .help(path)
        .contextMenu {
            Button(tr("Close Tab")) { desk.closeTab(path) }
            if selected {
                Button(tr("Close Other Tabs")) {
                    for other in desk.tabs where other != path { desk.closeTab(other) }
                }
                #if os(macOS)
                Button(tr("Split Preview")) { desk.togglePreview() }
                #endif
            }
        }
    }
}
