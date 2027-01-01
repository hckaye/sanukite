import SwiftUI

/// The panels at the sides of the text.
enum SidePart { case sidebar, outline }

/// The room of a window. Where a panel would leave the text too narrow, it lies over the text.
struct SideRoom: Equatable {
    static let text: CGFloat = 420, narrowestSidebar: CGFloat = 210
    /// As wide as in the other apps of the system: a finger needs larger rows, and those have larger words.
    #if os(iOS)
    static let usualSidebar: CGFloat = 320
    #else
    static let usualSidebar: CGFloat = 265
    #endif
    var window = CGSize.zero
    /// How wide the panels are, or were last.
    var sidebar = SideRoom.usualSidebar, outline: CGFloat = 250

    /// A window that is higher than wide. The system of an iPad puts the sidebar over the text there.
    var isUpright: Bool { window.height > window.width }
    var widestSidebar: CGFloat {
        window.width > 0 ? min(420, max(Self.narrowestSidebar, window.width - Self.text)) : 420
    }
    /// Too narrow for the sidebar and the text side by side.
    var isSlim: Bool { window.width > 0 && window.width < Self.narrowestSidebar + Self.text }
    /// The edge of the outline stops before the text gets too narrow, as the outline would then lie over it.
    func widestOutline(besideSidebar: Bool) -> CGFloat {
        window.width > 0 ? max(190, min(360, window.width - (besideSidebar ? min(sidebar, widestSidebar) : 0) - Self.text)) : 360
    }
    /// The width of the sidebar in a window that got another size.
    static func held(_ wanted: CGFloat, widest: CGFloat) -> CGFloat { max(narrowestSidebar, min(wanted, widest)) }
    func outlineCovers(besideSidebar: Bool) -> Bool {
        window.width > 0 && window.width - (besideSidebar ? min(sidebar, widestSidebar) : 0) - outline < Self.text
    }
}

extension SideRoom {
    /// How many of the four tools of the header fit beside the buttons that always stay and a name of some words.
    /// The commands have the others.
    static func tools(in width: CGFloat) -> Int {
        width > 0 ? min(4, max(0, Int((width - 500) / (Look.bar + 8)))) : 4
    }
}

/// Takes the size that it gets, and gives all of it to what is inside. A split view would otherwise ask for the room
/// that its parts would like to have, and the window would cut it at both sides.
struct Exactly: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: 1100, height: 720))
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for view in subviews { view.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size)) }
    }
}

#if os(macOS)
/// Keeps the sidebar as wide as somebody made it while the window gets another size. The split view would take all
/// of the difference from it, until no name in it can be read.
struct SidebarHold: NSViewRepresentable {
    let widest: CGFloat
    func makeNSView(context: Context) -> Holder { Holder() }
    func updateNSView(_ view: Holder, context: Context) {
        guard view.widest != widest else { return }
        view.widest = widest
        view.needsLayout = true
    }

    final class Holder: NSView {
        var widest: CGFloat = 420
        private var wanted: CGFloat?, waits = false
        override func layout() {
            super.layout()
            guard let (split, side) = sidebar else { return }
            let width = side.frame.width, sized = window?.inLiveResize == true
            if wanted == nil {
                if width < SideRoom.narrowestSidebar { wanted = SideRoom.usualSidebar } else { wanted = width }
                // Of the two, the text gives and takes the room of the window.
                DispatchQueue.main.async { [weak split] in
                    guard let items = (split?.delegate as? NSSplitViewController)?.splitViewItems, items.count > 1,
                          items[0].holdingPriority <= items[1].holdingPriority else { return }
                    items[0].holdingPriority = items[1].holdingPriority + 10
                }
            }
            // Only the pointer makes it wider or narrower.
            if NSEvent.pressedMouseButtons & 1 != 0, !sized { wanted = max(width, SideRoom.narrowestSidebar) }
            else if abs(width - held) > 1 { put(after: sized ? 0 : 0.35) }
        }
        private var held: CGFloat { SideRoom.held(wanted ?? SideRoom.usualSidebar, widest: widest) }
        private var sidebar: (NSSplitView, NSView)? {
            var view = superview
            while let next = view {
                if let split = next as? NSSplitView {
                    guard split.isVertical, let side = split.arrangedSubviews.first, isDescendant(of: side),
                          !split.isSubviewCollapsed(side) else { return nil }
                    return (split, side)
                }
                view = next.superview
            }
            return nil
        }
        /// A sidebar that comes or goes is on its way for a moment.
        private func put(after delay: TimeInterval) {
            guard !waits else { return }
            waits = true
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                guard let self else { return }
                self.waits = false
                guard let (split, side) = self.sidebar, abs(side.frame.width - self.held) > 1 else { return }
                split.setPosition(self.held, ofDividerAt: 0)
            }
        }
    }
}

/// The line before a part at the right or below. A pointer drags it, and the part becomes larger or smaller.
struct DragEdge: View {
    let upright: Bool
    let size: CGFloat
    let range: ClosedRange<CGFloat>
    let change: (CGFloat) -> Void
    @State private var before: CGFloat?
    @State private var pointed = false
    var body: some View {
        Divider()
            .overlay {
                Color.clear
                    .frame(width: upright ? 9 : nil, height: upright ? nil : 9)
                    .contentShape(Rectangle())
                    .onHover { point($0) }
                    .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                        .onChanged { drag in
                            let from = before ?? size, way = upright ? drag.translation.width : drag.translation.height
                            before = from
                            change(min(max(from - way, range.lowerBound), range.upperBound))
                        }
                        .onEnded { _ in before = nil })
            }
            .zIndex(1)
            .onDisappear { point(false) }
            .accessibilityHidden(true)
    }
    private func point(_ inside: Bool) {
        guard inside != pointed else { return }
        pointed = inside
        if !inside { NSCursor.pop() }
        else if upright { NSCursor.resizeLeftRight.push() }
        else { NSCursor.resizeUpDown.push() }
    }
}
#endif

/// A panel that lies over the text. A click beside it closes it.
struct CoverPanel<Content: View>: View {
    @ObservedObject var desk: Desk
    let width: CGFloat
    var edge = HorizontalEdge.trailing
    @ViewBuilder let content: () -> Content
    var body: some View {
        ZStack(alignment: edge == .trailing ? .trailing : .leading) {
            Color.black.opacity(0.15).contentShape(Rectangle())
                .onTapGesture { close() }
                .accessibilityElement().accessibilityLabel(tr("Close")).accessibilityAddTraits(.isButton)
                .accessibilityAction { close() }
            content()
                .frame(width: width).frame(maxHeight: .infinity)
                .background(.background)
                .compositingGroup()
                .shadow(color: .black.opacity(0.25), radius: 12)
                .modifier(EscapeToText(desk: desk))
        }
    }
    private func close() {
        desk.cover = nil
        desk.refocus()
    }
}

/// Escape leads from a panel back to the text.
struct EscapeToText: ViewModifier {
    let desk: Desk
    func body(content: Content) -> some View {
        #if os(macOS)
        content.onExitCommand { desk.backToText() }
        #else
        content.onKeyPress(.escape) {
            desk.backToText()
            return .handled
        }
        #endif
    }
}

extension Desk {
    /// Something that had the keyboard is gone. A Mac then gives it to nobody. On an iPhone or iPad the text kept it,
    /// or did not have it.
    func refocus() {
        #if os(macOS)
        if panel == nil && fileAction == nil { editor?.focus() }
        #endif
    }
}

/// Tells how large something is.
struct Measured: ViewModifier {
    let change: (CGSize) -> Void
    func body(content: Content) -> some View {
        content.background {
            GeometryReader { area in
                Color.clear.onChange(of: area.size, initial: true) { _, size in change(size) }
            }
        }
    }
}
