import SwiftUI
import WidgetKit

struct QuickNoteEntry: TimelineEntry { let date: Date }

/// The widget shows two buttons and no text of a note, so its content never changes.
struct QuickNoteProvider: TimelineProvider {
    func placeholder(in context: Context) -> QuickNoteEntry { QuickNoteEntry(date: .now) }
    func getSnapshot(in context: Context, completion: @escaping (QuickNoteEntry) -> Void) {
        completion(QuickNoteEntry(date: .now))
    }
    func getTimeline(in context: Context, completion: @escaping (Timeline<QuickNoteEntry>) -> Void) {
        completion(Timeline(entries: [QuickNoteEntry(date: .now)], policy: .never))
    }
}

struct QuickNoteView: View {
    @Environment(\.widgetFamily) private var family
    var body: some View {
        Group {
            switch family {
            case .accessoryCircular:
                ZStack {
                    AccessoryWidgetBackground()
                    Image(systemName: "square.and.pencil").font(.title2)
                }
                .accessibilityLabel(Text("New Note"))
                .widgetURL(QuickEntry.note.url)
            case .systemMedium:
                HStack(spacing: 12) {
                    Link(destination: QuickEntry.note.url) { button("New Note", "square.and.pencil", filled: true) }
                    Link(destination: QuickEntry.daily.url) { button("Today’s Note", "calendar", filled: false) }
                }
            default:
                button("New Note", "square.and.pencil", filled: true).widgetURL(QuickEntry.note.url)
            }
        }
        .containerBackground(.background, for: .widget)
    }
    private func button(_ title: LocalizedStringKey, _ image: String, filled: Bool) -> some View {
        VStack(spacing: 8) {
            Image(systemName: image).font(.title)
            Text(title).font(.headline).lineLimit(1).minimumScaleFactor(0.7)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .foregroundStyle(filled ? Color.white : Color.teal)
        .background(filled ? Color.teal : Color.teal.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))
    }
}

@main
struct QuickNoteWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "app.sanukite.quick-note", provider: QuickNoteProvider()) { _ in QuickNoteView() }
            .configurationDisplayName("New Note")
            .description("Start writing in Sanukite right away.")
            .supportedFamilies([.systemSmall, .systemMedium, .accessoryCircular])
    }
}
