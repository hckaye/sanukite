import AppKit
import SwiftUI

/// Model IDs and effort levels may be newer than the presets available locally.
struct AssistantChoice: NSViewRepresentable {
    let title: String
    let prompt: String
    let choices: [String]
    var allowsDefault = true
    @Binding var value: String
    @Environment(\.isEnabled) private var enabled

    func makeCoordinator() -> Coordinator { Coordinator($value) }
    func makeNSView(context: Context) -> NSComboBox {
        let field = NSComboBox(frame: .zero)
        field.delegate = context.coordinator
        field.isEditable = true
        field.completes = false
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }
    func updateNSView(_ field: NSComboBox, context: Context) {
        let owner = context.coordinator
        owner.selection = $value
        owner.applying = true
        defer { owner.applying = false }
        field.isEnabled = enabled
        field.setAccessibilityLabel(title)
        field.toolTip = title
        field.placeholderString = prompt
        guard (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return }
        let items = (allowsDefault ? [tr("Default")] : []) + choices
        if owner.items != items || owner.allowsDefault != allowsDefault {
            owner.items = items
            owner.allowsDefault = allowsDefault
            field.removeAllItems()
            field.addItems(withObjectValues: items)
        }
        if field.stringValue != value { field.stringValue = value }
    }

    @MainActor final class Coordinator: NSObject, NSComboBoxDelegate {
        var applying = false
        var items: [String] = []
        var allowsDefault = true
        var selection: Binding<String>
        init(_ selection: Binding<String>) { self.selection = selection }

        func comboBoxSelectionDidChange(_ note: Notification) {
            guard !applying, let field = note.object as? NSComboBox else { return }
            let index = field.indexOfSelectedItem
            guard items.indices.contains(index) else { return }
            selection.wrappedValue = allowsDefault && index == 0 ? "" : items[index]
        }
        func controlTextDidChange(_ note: Notification) {
            guard !applying, let field = note.object as? NSComboBox,
                  (field.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return }
            let text = field.stringValue
            selection.wrappedValue = allowsDefault && field.indexOfSelectedItem == 0 && text == items.first ? "" : text
        }
    }
}
