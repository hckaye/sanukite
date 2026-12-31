import SwiftUI

/// Opens what the widget asked for, then adds what the share sheet left, once the Vault is ready.
struct QuickEntryGate: ViewModifier {
    @ObservedObject var desk: Desk
    @Environment(\.scenePhase) private var phase
    @State private var entry: QuickEntry?
    private struct Turn: Equatable {
        let open: Bool
        let entry: QuickEntry?
    }
    func body(content: Content) -> some View {
        content
            .onOpenURL { entry = QuickEntry(url: $0) ?? entry }
            .task(id: Turn(open: phase == .active && desk.ready && !desk.busy && !desk.composing, entry: entry)) {
                guard phase == .active, desk.ready, !desk.busy, !desk.composing else { return }
                if let next = entry {
                    entry = nil
                    if next == .daily { desk.openDailyNote() } else { desk.startNote() }
                } else if desk.hasShared { desk.addShared() }
            }
    }
}
