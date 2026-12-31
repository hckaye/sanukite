import SwiftUI

/// The help of the settings: the manual, and what the app is made of.
struct HelpSection: View {
    var desk: Desk?
    private var version: String {
        let info = Bundle.main.infoDictionary
        return [info?["CFBundleShortVersionString"] as? String, (info?["CFBundleVersion"] as? String).map { "(" + $0 + ")" }]
            .compactMap { $0 }.joined(separator: " ")
    }
    var body: some View {
        Section(tr("Help")) {
            if let manual = Shortcuts.manual { Link(tr("Manual"), destination: manual) }
            NavigationLink(tr("Licences of the Parts")) { Licences().navigationTitle(tr("Licences of the Parts")) }
            LabeledContent(tr("Version"), value: version)
            Text(tr("Notes stay on your devices as Markdown files. Sync and AI are used only when you set them up."))
                .font(.footnote).foregroundStyle(.muted)
            #if os(iOS)
            if let desk {
                Button(tr("Remove Ads or Restore Purchase")) { desk.present(.ads) }
            }
            #endif
        }
    }
}

private struct Licences: View {
    @State private var lines: [Substring]?
    var body: some View {
        Group {
            if let lines {
                // The list is long, so only the lines on the screen are laid out.
                List(lines.indices, id: \.self) { index in
                    Text(verbatim: String(lines[index])).font(.caption.monospaced()).textSelection(.enabled)
                        .listRowSeparator(.hidden)
                }
                .overlay {
                    if lines.isEmpty { Text(tr("This build has no list. Packages of Sanukite contain it.")).padding() }
                }
            } else { ProgressView() }
        }
        .task {
            lines = await Task.detached { () -> [Substring] in
                guard let file = Bundle.main.url(forResource: "THIRD-PARTY-NOTICES", withExtension: "txt"),
                      let text = try? String(contentsOf: file, encoding: .utf8) else { return [] }
                return text.split(separator: "\n", omittingEmptySubsequences: false)
            }.value
        }
    }
}
