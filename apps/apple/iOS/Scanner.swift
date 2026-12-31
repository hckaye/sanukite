import SwiftUI
import VisionKit

struct InviteScanner: UIViewControllerRepresentable {
    @ObservedObject var desk: Desk
    func makeCoordinator() -> Coordinator { Coordinator(desk) }
    func makeUIViewController(context: Context) -> DataScannerViewController {
        let controller = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])],
                                                    recognizesMultipleItems: false)
        controller.delegate = context.coordinator
        return controller
    }
    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {
        guard !controller.isScanning, context.coordinator.inspection == nil else { return }
        Task { @MainActor in
            guard desk.scanner, desk.panel == .sync, !controller.isScanning else { return }
            do { try controller.startScanning() }
            catch { await desk.readInvitation(nil, session: desk.panelSession) }
        }
    }
    static func dismantleUIViewController(_ controller: DataScannerViewController, coordinator: Coordinator) {
        coordinator.inspection?.cancel()
        controller.stopScanning()
    }
    @MainActor final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let desk: Desk
        var inspection: Task<Void, Never>?
        init(_ desk: Desk) { self.desk = desk }
        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
                         allItems: [RecognizedItem]) {
            guard inspection == nil else { return }
            for item in addedItems {
                if case .barcode(let barcode) = item, let value = barcode.payloadStringValue {
                    dataScanner.stopScanning()
                    let session = desk.panelSession
                    inspection = Task { [desk] in await desk.readInvitation(value, session: session) }
                    break
                }
            }
        }
    }
}
