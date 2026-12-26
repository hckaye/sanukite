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
        guard !controller.isScanning else { return }
        Task { @MainActor in
            do { try controller.startScanning() }
            catch { desk.scanner = false; desk.problem = tr("Camera unavailable. Enter the invitation link instead.") }
        }
    }
    static func dismantleUIViewController(_ controller: DataScannerViewController, coordinator: Coordinator) {
        controller.stopScanning()
    }
    @MainActor final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let desk: Desk
        init(_ desk: Desk) { self.desk = desk }
        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
                         allItems: [RecognizedItem]) {
            for item in addedItems {
                if case .barcode(let barcode) = item, let value = barcode.payloadStringValue {
                    dataScanner.stopScanning()
                    desk.pairingPin = ""
                    desk.invite = value
                    desk.scanner = false
                    break
                }
            }
        }
    }
}
