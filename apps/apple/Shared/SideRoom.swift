import SwiftUI

/// The panels at the sides of the text.
enum SidePart { case sidebar, outline }

/// The room of a window. Where a panel would leave the text too narrow, it lies over the text.
struct SideRoom: Equatable {
    static let text: CGFloat = 420, narrowestSidebar: CGFloat = 210
    var window = CGSize.zero
    /// How wide the panels are, or were last.
    var sidebar: CGFloat = 265, outline: CGFloat = 250

    /// A window that is higher than wide. The system of an iPad puts the sidebar over the text there.
    var isUpright: Bool { window.height > window.width }
    var widestSidebar: CGFloat {
        window.width > 0 ? min(420, max(Self.narrowestSidebar, window.width - Self.text)) : 420
    }
    func outlineCovers(besideSidebar: Bool) -> Bool {
        window.width > 0 && window.width - (besideSidebar ? min(sidebar, widestSidebar) : 0) - outline < Self.text
    }
}

/// A panel that lies over the text. A click beside it closes it.
struct CoverPanel<Content: View>: View {
    @ObservedObject var desk: Desk
    let width: CGFloat
    @ViewBuilder let content: () -> Content
    var body: some View {
        ZStack(alignment: .trailing) {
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
