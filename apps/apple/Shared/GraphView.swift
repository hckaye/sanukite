import SwiftUI

struct NoteGraph: Decodable {
    struct Node: Decodable, Identifiable {
        let path, label: String
        let x, y: Double
        let degree: Int
        var id: String { path }
    }
    struct Edge: Decodable { let source, target: Int }
    let nodes: [Node]
    let edges: [Edge]
    let truncated: Bool

    func neighbors(of index: Int) -> Set<Int> {
        Set(edges.compactMap { edge in
            if edge.source == index { return edge.target }
            if edge.target == index { return edge.source }
            return nil
        })
    }
}

struct GraphView: View {
    @ObservedObject var desk: Desk
    @State private var local = false
    @State private var depth = 1
    @State private var orphans = true
    @State private var query = ""
    @State private var listing = false
    @State private var graph: NoteGraph?
    @State private var loading = true

    private var path: String { local && !desk.note.version.isEmpty ? desk.note.path : "" }
    /// What the graph is to show. When only the index or the text of a note is new, the zoom and the place stay.
    private var subject: [String] { [desk.core.root.path, path, query, String(depth), String(orphans)] }
    private var request: [String] { subject + [desk.syncID.uuidString, desk.note.version, String(desk.indexing)] }

    var body: some View {
        VStack(spacing: 10) {
            HStack {
                Picker(tr("Graph"), selection: $local) {
                    Text(tr("Vault")).tag(false)
                    Text(tr("Current Note")).tag(true)
                }
                .pickerStyle(.segmented).labelsHidden().disabled(desk.note.version.isEmpty)
                Menu {
                    Toggle(tr("Include Unlinked Notes"), isOn: $orphans)
                    if local {
                        Picker(tr("Depth"), selection: $depth) {
                            ForEach(1...5, id: \.self) { Text(String($0)).tag($0) }
                        }
                    }
                } label: {
                    Label(tr("Graph Options"), systemImage: "slider.horizontal.3")
                }
                .labelStyle(.iconOnly).fixedSize()
                Button { listing.toggle() } label: {
                    Label(listing ? tr("Graph") : tr("List"), systemImage: listing ? "point.3.connected.trianglepath.dotted" : "list.bullet")
                }
                .labelStyle(.iconOnly)
            }
            TextField(tr("Search Notes"), text: $query)
                .modifier(SearchLook()).autocorrectionDisabled()
            Group {
                if let graph, !graph.nodes.isEmpty {
                    if listing {
                        List(graph.nodes) { node in
                            Button { desk.visit(node.path) } label: {
                                HStack {
                                    EntryName(node.path)
                                    Text(verbatim: String(node.degree)).foregroundStyle(.muted)
                                }.contentShape(Rectangle())
                            }.buttonStyle(.plain)
                        }
                    } else {
                        GraphCanvas(graph: graph, current: desk.note.path) { desk.visit($0) }
                            .id(subject)
                    }
                } else if !loading {
                    EmptyLine(tr("No results"))
                } else { Color.clear }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .disabled(loading || desk.busy)
            .overlay { if loading { ProgressView() } }
            if let graph, graph.truncated {
                Text(tr("Showing {0} notes. Refine the search to see others.", graph.nodes.count))
                    .font(.caption).foregroundStyle(.muted)
            }
        }
        .padding()
        .task(id: request) {
            loading = true
            defer { if !Task.isCancelled { loading = false } }
            do {
                if !query.isEmpty { try await Task.sleep(for: .milliseconds(140)) }
                var fields: [String: Any] = ["query": query, "orphans": orphans, "limit": 100]
                if !path.isEmpty { fields["path"] = path; fields["depth"] = depth }
                let result = try await desk.core.get(NoteGraph.self, "graph", fields)
                try Task.checkCancellation()
                graph = result
            } catch {
                if !Task.isCancelled { graph = nil; desk.problem = error.localizedDescription }
            }
        }
    }
}

private struct GraphCanvas: View {
    let graph: NoteGraph
    let current: String
    let open: (String) -> Void
    @GestureState private var pinch: CGFloat = 1
    @GestureState private var drag: CGSize = .zero
    @State private var zoom: CGFloat = 1
    @State private var offset: CGSize = .zero
    /// By its path, since its number is another one after the index was read again.
    @State private var hovered: String?

    var body: some View {
        VStack(spacing: 6) {
            GeometryReader { proxy in
                let size = proxy.size
                let scale = clipped(zoom * pinch)
                let points = graph.nodes.map { point($0, size: size, scale: scale) }
                let chosen = hovered.flatMap { path in graph.nodes.firstIndex { $0.path == path } }
                let neighbors = chosen.map { graph.neighbors(of: $0) } ?? []
                ZStack(alignment: .topLeading) {
                    Canvas { context, _ in
                        for edge in graph.edges where points.indices.contains(edge.source) && points.indices.contains(edge.target) {
                            var link = Path()
                            link.move(to: points[edge.source])
                            link.addLine(to: points[edge.target])
                            let highlighted = chosen == edge.source || chosen == edge.target
                            context.stroke(link, with: .color(highlighted ? Color.jade : Color.muted.opacity(0.7)),
                                           lineWidth: highlighted ? 2 : 1)
                        }
                    }.accessibilityHidden(true)
                    ForEach(graph.nodes.indices, id: \.self) { index in
                        let node = graph.nodes[index]
                        let active = chosen == index || current == node.path || neighbors.contains(index)
                        nodeButton(node, active: active, scale: scale)
                            .position(points[index])
                            .zIndex(chosen == index ? 2 : active ? 1 : 0)
                    }
                }
                .contentShape(Rectangle())
                .simultaneousGesture(DragGesture(minimumDistance: 6)
                    .updating($drag) { gesture, value, _ in value = gesture.translation }
                    .onEnded { gesture in
                        offset.width += gesture.translation.width
                        offset.height += gesture.translation.height
                    })
                .simultaneousGesture(MagnifyGesture()
                    .updating($pinch) { gesture, value, _ in value = gesture.magnification }
                    .onEnded { setZoom(zoom * $0.magnification) })
                .clipped()
                #if os(macOS)
                .background(Self.ground, in: RoundedRectangle(cornerRadius: 10))
                #endif
            }
            HStack {
                Button { setZoom(zoom / 1.4) } label: { Label(tr("Zoom Out"), systemImage: "minus.magnifyingglass") }
                    .disabled(zoom <= 0.6)
                Button { zoom = 1; offset = .zero } label: {
                    Text(verbatim: "\(Int((zoom * 100).rounded()))%").monospacedDigit()
                }.accessibilityLabel(tr("Reset Zoom"))
                Button { setZoom(zoom * 1.4) } label: { Label(tr("Zoom In"), systemImage: "plus.magnifyingglass") }
                    .disabled(zoom >= 6)
            }
            .labelStyle(.iconOnly)
        }
    }

    /// What is behind the graph. On the grey panel of a Mac it stands on a page of its own.
    private static var ground: Color {
        #if os(macOS)
        Color.page
        #else
        Color(uiColor: .systemBackground)
        #endif
    }
    private func clipped(_ value: CGFloat) -> CGFloat { max(0.6, min(6, value)) }

    private func setZoom(_ value: CGFloat) {
        let next = clipped(value)
        offset = CGSize(width: offset.width * next / zoom, height: offset.height * next / zoom)
        zoom = next
    }

    private func point(_ node: NoteGraph.Node, size: CGSize, scale: CGFloat) -> CGPoint {
        let x = (CGFloat(node.x) - 0.5) * max(0, size.width - 84) * scale
        let y = (CGFloat(node.y) - 0.5) * max(0, size.height - 64) * scale
        return CGPoint(x: size.width / 2 + x + offset.width + drag.width,
                       y: size.height / 2 + y + offset.height + drag.height)
    }

    private func nodeButton(_ node: NoteGraph.Node, active: Bool, scale: CGFloat) -> some View {
        let diameter = min(24, 9 + 3 * CGFloat(max(node.degree, 0)).squareRoot())
        return Button { open(node.path) } label: {
            Circle()
                .fill(active ? Color.jade : Color.muted)
                .frame(width: diameter, height: diameter)
                .overlay(alignment: .bottom) {
                    if active || CGFloat(graph.nodes.count) <= 25 * scale {
                        Text(verbatim: node.label).font(.caption).lineLimit(1).truncationMode(.middle)
                            .frame(maxWidth: 100).fixedSize()
                            .background(Self.ground.opacity(0.85)).offset(y: 16).allowsHitTesting(false)
                    }
                }
                .frame(width: 30, height: 30).contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: VaultEntry(file: node.path).shown))
        .accessibilityValue(tr("Links: {0}", node.degree))
        .help(VaultEntry(file: node.path).shown)
        .onHover { inside in
            if inside { hovered = node.path }
            else if hovered == node.path { hovered = nil }
        }
    }
}
