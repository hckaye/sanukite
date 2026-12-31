import SwiftUI

/// Model IDs and effort levels may be newer than the presets available locally, so they can be typed.
struct AssistantChoice: View {
    let title: String
    let prompt: String
    let choices: [String]
    var allowsDefault = true
    @Binding var value: String

    var body: some View {
        HStack(spacing: 4) {
            TextField(title, text: $value, prompt: Text(verbatim: prompt).foregroundStyle(.muted))
                .textFieldStyle(.roundedBorder).autocorrectionDisabled().textInputAutocapitalization(.never)
                .accessibilityLabel(title)
            if !choices.isEmpty {
                Menu {
                    if allowsDefault { Button(tr("Default")) { value = "" } }
                    ForEach(choices, id: \.self) { choice in
                        Button { value = choice } label: {
                            if choice == value { Label(choice, systemImage: "checkmark") } else { Text(verbatim: choice) }
                        }
                    }
                } label: {
                    Image(systemName: "chevron.up.chevron.down").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                }
                .accessibilityLabel(tr("Choose: {0}", title))
            }
        }
    }
}
