import SwiftUI

/// Where a list for the line of the caret goes: under the line, or over it when there is more room above.
func suggestionPlace(line: CGRect, list: CGSize, in room: CGSize, gap: CGFloat = 4) -> CGRect {
    let below = max(0, room.height - line.maxY - gap), above = max(0, line.minY - gap)
    let under = list.height <= below || below >= above
    let height = min(list.height, under ? below : above)
    let x = max(0, min(line.minX, room.width - list.width))
    return CGRect(x: x, y: under ? line.maxY + gap : line.minY - gap - height, width: min(list.width, room.width), height: height)
}

extension LinkCandidate {
    /// A link can come before its note. A click on it makes the note.
    init?(newNote typed: String) {
        let name = typed.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, !name.contains("#") else { return nil }
        self.init(insert: name, label: tr("Link to a new note: {0}", name), detail: "", kind: "new")
    }
}

struct TagCandidates: Decodable {
    let typed: String
    let tags: [VaultTag]
    var items: [LinkCandidate] {
        tags.map { LinkCandidate(insert: $0.tag, label: "#" + $0.tag, detail: String($0.count), kind: "tag") }
    }
}

/// The names that fit the text after "[[", or the tags after "#", next to the caret. The editor keeps the focus and
/// the keyboard.
struct LinkSuggestions: View {
    @ObservedObject var desk: Desk
    #if os(macOS)
    private let row: CGFloat = 28
    #else
    @ScaledMetric private var row: CGFloat = 44
    #endif
    var body: some View {
        GeometryReader { area in
            if let line = desk.suggestionLine, desk.canComplete, line.maxY > 0, line.minY < area.size.height {
                let size = CGSize(width: 320, height: min(row * CGFloat(desk.matching.count), row * 6.5) + 8)
                let place = suggestionPlace(line: line, list: size, in: area.size)
                list.frame(width: place.width, height: place.height)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
                    .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color.muted.opacity(0.7)) }
                    .shadow(color: .black.opacity(0.16), radius: 8, y: 3)
                    .offset(x: place.minX, y: place.minY)
            }
        }
    }
    private var list: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(Array(desk.matching.enumerated()), id: \.element) { index, item in
                        let active = index == desk.matchingIndex
                        Button { desk.complete(item) } label: {
                            HStack(spacing: 14) {
                                Text(verbatim: item.label).lineLimit(1)
                                Spacer(minLength: 0)
                                // The folder or the note tells candidates of the same name apart.
                                if !item.detail.isEmpty {
                                    Text(verbatim: item.detail).font(.caption).foregroundStyle(.muted)
                                        .lineLimit(1).truncationMode(.middle)
                                }
                            }
                            .padding(.horizontal, 10)
                            .frame(maxWidth: .infinity, minHeight: row, maxHeight: row)
                            .background(active ? Color.jade.opacity(0.18) : .clear,
                                        in: RoundedRectangle(cornerRadius: 6))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(item.insert == item.label || ["new", "tag"].contains(item.kind) ? "" : item.insert)
                        .accessibilityAddTraits(active ? .isSelected : [])
                    }
                }.padding(4)
            }
            .onChange(of: desk.matchingIndex) { _, index in
                if desk.matching.indices.contains(index) { proxy.scrollTo(desk.matching[index]) }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(desk.matching.first?.kind == "tag" ? tr("Tags") : tr("Link suggestions"))
    }
}
