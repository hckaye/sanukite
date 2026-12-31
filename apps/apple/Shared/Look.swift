import SwiftUI

/// The colours that every client shares, on a light and on a dark page. Text has a contrast of at
/// least 4.5 to 1 with the page, and an icon or a mark at least 3 to 1.
enum Look {
    static let jade = CodeColors.pair(0x057253, 0x7AE0BA)
    static let muted = CodeColors.pair(0x665E5C, 0xB1BBB8)
    static let danger = CodeColors.pair(0xB3261E, 0xFFB4AB)
    static let warning = CodeColors.pair(0x7A4F01, 0xF5D48B)
    /// The button that begins something, with its ink. Both stay the same on a dark page.
    static let fill = CodeColors.pair(0xA1F3CD, 0xA1F3CD)
    static let ink = CodeColors.pair(0x132421, 0x132421)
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
    static var jadeFill: Color { Look.fill.onPage }
    static var jadeInk: Color { Look.ink.onPage }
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
