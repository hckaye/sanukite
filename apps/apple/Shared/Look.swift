import SwiftUI

/// The colours that every client shares, on a light and on a dark page. Text has a contrast of at
/// least 4.5 to 1 with the page, and an icon or a mark at least 3 to 1.
enum Look {
    static let jade = CodeColors.pair(0x057253, 0x7AE0BA)
    static let muted = CodeColors.pair(0x665E5C, 0xB1BBB8)
    static let danger = CodeColors.pair(0xB3261E, 0xFFB4AB)
    static let warning = CodeColors.pair(0x7A4F01, 0xF5D48B)
    /// The ground of words that are marked as with a pen.
    static let marker = CodeColors.pair(0xF5C542, 0xF5C542, opacity: (0.42, 0.3))
    /// The button that begins something, with its ink. Both stay the same on a dark page.
    static let fill = CodeColors.pair(0xA1F3CD, 0xA1F3CD)
    static let ink = CodeColors.pair(0x132421, 0x132421)
    /// The page, the letters on it, and the parts beside it.
    static let page = CodeColors.pair(0xFFFEFC, 0x1A1E21, strong: (0xFFFFFF, 0x000000))
    static let text = CodeColors.pair(0x1F2322, 0xE6EBE9, strong: (0x000000, 0xFFFFFF))
    static let panel = CodeColors.pair(0xF7F6F2, 0x20262A, strong: (0xFFFFFF, 0x000000))
    /// The ground of some code between words, and of a block of it. It has the colour of the letters.
    static let code = CodeColors.pair(0x1F2322, 0xE6EBE9, opacity: (0.08, 0.12))
    static let codeBlock = CodeColors.pair(0x1F2322, 0xE6EBE9, opacity: (0.06, 0.07))
    /// The same as it looks on the page. Lines that share a row of pixels show no seam in it.
    static let listing = CodeColors.pair(0xF2F1EF, 0x282C2F, strong: (0xF0F0F0, 0x121212))
    /// The thin lines between parts, as in a table.
    static let rule = CodeColors.pair(0xECE9E4, 0x333B3F, strong: (0x000000, 0xFFFFFF))
    /// The edge of something empty that can be filled.
    static let field = CodeColors.pair(0x8C8682, 0x75817D, strong: (0x000000, 0xFFFFFF))
    /// The bar beside a quote.
    static let quote = CodeColors.pair(0x057253, 0x7AE0BA, opacity: (0.45, 0.45))
    /// The smallest side of what is pressed: a finger needs more room than a pointer.
    #if os(iOS)
    static let target: CGFloat = 44, bar: CGFloat = 44
    #else
    static let target: CGFloat = 28, bar: CGFloat = 40
    #endif
}

private struct BarHeight: EnvironmentKey { static let defaultValue: CGFloat = Look.bar }
extension EnvironmentValues {
    /// The height of the buttons of a bar. It is lower where the keyboard leaves little room for the text.
    var barHeight: CGFloat {
        get { self[BarHeight.self] }
        set { self[BarHeight.self] = newValue }
    }
}

private extension NoteColor {
    var onPage: Color {
        #if os(iOS)
        return Color(uiColor: self)
        #else
        return Color(nsColor: self)
        #endif
    }
}

extension ShapeStyle where Self == Color {
    /// Links, icons, tasks and what is active.
    static var jade: Color { Look.jade.onPage }
    /// Text beside the main text.
    static var muted: Color { Look.muted.onPage }
    static var danger: Color { Look.danger.onPage }
    static var warning: Color { Look.warning.onPage }
    static var page: Color { Look.page.onPage }
    static var panelGround: Color { Look.panel.onPage }
    static var jadeFill: Color { Look.fill.onPage }
    static var jadeInk: Color { Look.ink.onPage }
}

/// One line, or some more where the letters are so large that a line holds only a few words.
private struct OneLine: ViewModifier {
    @Environment(\.dynamicTypeSize) private var size
    func body(content: Content) -> some View {
        content.lineLimit(size.isAccessibilitySize ? 4 : 1).truncationMode(.middle)
    }
}
extension View {
    func oneLine() -> some View { modifier(OneLine()) }
}

/// The one button of a page that goes on.
struct MainButton: View {
    let title: String
    let action: () -> Void
    init(_ title: String, action: @escaping () -> Void) {
        self.title = title
        self.action = action
    }
    var body: some View {
        Button(action: action) { Text(verbatim: title).foregroundStyle(Color.jadeInk) }
            .buttonStyle(.borderedProminent).tint(Color.jadeFill)
    }
}
