import SwiftUI
import UIKit

/// Tells whether the keyboard of the screen is open. Real keys leave a low bar at most.
struct KeyboardWatch: ViewModifier {
    @Binding var open: Bool
    func body(content: Content) -> some View {
        content
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
                turn((note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue, of: note.object as? UIScreen)
            }
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in turn(nil, of: nil) }
    }
    private func turn(_ frame: CGRect?, of screen: UIScreen?) {
        let height = (screen ?? UIScreen.main).bounds.height
        let next = frame.map { Self.isOpen($0, height: height) } ?? false
        if open != next { open = next }
    }
    static func isOpen(_ frame: CGRect, height: CGFloat) -> Bool {
        frame.height > 140 && frame.minY < height - 140
    }
}

/// The formats above the keyboard of the screen, in the order that Android has too. The row scrolls.
enum WritingTool: String, CaseIterable, Identifiable {
    case undo, redo, link, tasks, attach, indent, outdent, heading1, heading2, heading3, text
    case bold, italic, strike, code, bullets, numbers, quote, codeblock, table, rule, weblink

    var id: String { rawValue }
    /// The English name.
    var name: String {
        switch self {
        case .undo: return "Undo"
        case .redo: return "Redo"
        case .link: return "Insert Link"
        case .attach: return "Attach"
        case .indent: return "Indent"
        case .outdent: return "Outdent"
        default: return NoteStyle(rawValue: rawValue)?.name ?? rawValue
        }
    }
    /// What stands on the button where no symbol says it better.
    var letters: String? {
        switch self {
        case .link: return "[[ ]]"
        case .heading1: return "H1"
        case .heading2: return "H2"
        case .heading3: return "H3"
        default: return nil
        }
    }
    var symbol: String {
        switch self {
        case .undo: return "arrow.uturn.backward"
        case .redo: return "arrow.uturn.forward"
        case .tasks: return "checklist"
        case .attach: return "paperclip"
        case .indent: return "increase.indent"
        case .outdent: return "decrease.indent"
        case .text: return "paragraphsign"
        case .bold: return "bold"
        case .italic: return "italic"
        case .strike: return "strikethrough"
        case .code: return "chevron.left.forwardslash.chevron.right"
        case .bullets: return "list.bullet"
        case .numbers: return "list.number"
        case .quote: return "text.quote"
        case .codeblock: return "curlybraces"
        case .table: return "tablecells"
        case .rule: return "minus"
        case .weblink: return "link"
        case .link, .heading1, .heading2, .heading3: return "textformat"
        }
    }
    @MainActor func use(_ desk: Desk) {
        switch self {
        case .undo: desk.editor?.undo()
        case .redo: desk.editor?.redo()
        case .link: desk.insertLink()
        case .attach: break
        default: desk.format(rawValue)
        }
    }
}

/// Stands above the keyboard while somebody writes in the note.
struct WritingRow: View {
    let desk: Desk
    var body: some View {
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    ForEach(WritingTool.allCases) { tool in
                        if tool == .attach {
                            Menu { AttachItems(desk: desk) } label: { face(tool) }.accessibilityLabel(tr(tool.name))
                        } else {
                            Button { tool.use(desk) } label: { face(tool) }
                                .accessibilityLabel(tr(tool.name))
                                .accessibilityShowsLargeContentViewer { Label(tr(tool.name), systemImage: tool.symbol) }
                        }
                    }
                }
                .padding(.horizontal, 6)
            }
            Divider().frame(height: 24)
            BarButton("keyboard.chevron.compact.down", tr("Hide Keyboard")) { desk.editor?.letGo() }
                .padding(.horizontal, 4)
        }
        .buttonStyle(.plain)
        .frame(height: 48)
        .background(Color.panelGround)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
    private func face(_ tool: WritingTool) -> some View {
        Group {
            if let letters = tool.letters { Text(verbatim: letters).font(.callout.weight(.semibold)).fixedSize() }
            else { Image(systemName: tool.symbol) }
        }
        .foregroundStyle(Color.primary)
        .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
    }
}
