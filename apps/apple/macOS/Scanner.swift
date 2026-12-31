import AppKit
import AVFoundation
import CoreMedia
import SwiftUI
import Vision

struct InviteScanner: View {
    @ObservedObject var desk: Desk
    @Environment(\.scenePhase) private var phase
    @State private var camera = InvitationCamera()
    @State private var scanning = false

    var body: some View {
        CameraPreview(session: camera.session)
            .frame(width: 480, height: 320)
            .accessibilityLabel(tr("Scan Invitation Code"))
            .overlay { if !scanning { ProgressView() } }
            .task {
                let session = desk.panelSession
                guard AVCaptureDevice.default(for: .video) != nil,
                      await AVCaptureDevice.requestAccess(for: .video) else {
                    await desk.readInvitation(nil, session: session)
                    return
                }
                guard !Task.isCancelled, desk.scanner, session == desk.panelSession else { return }
                scanning = true
                let code = await camera.read()
                camera.stop()
                await desk.readInvitation(code, session: session)
            }
            .onChange(of: phase) { _, value in
                if scanning && value != .active { desk.scanner = false }
            }
            .onDisappear { camera.stop() }
    }
}

private struct CameraPreview: NSViewRepresentable {
    let session: AVCaptureSession
    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspect
        view.layer = layer
        view.wantsLayer = true
        return view
    }
    func updateNSView(_ view: NSView, context: Context) {}
}

// Capture, detection and teardown share a serial queue. No frame leaves this process.
private final class InvitationCamera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "app.sanukite.camera", qos: .userInitiated)
    private let output = AVCaptureVideoDataOutput()
    private var events: AsyncStream<String>.Continuation?
    private var observer: NSObjectProtocol?
    private var stopped = false
    private var nextFrame: TimeInterval = 0

    func read() async -> String? {
        let (stream, continuation) = AsyncStream<String>.makeStream(bufferingPolicy: .bufferingNewest(1))
        queue.async {
            guard !self.stopped else { continuation.finish(); return }
            self.events = continuation
            guard let device = AVCaptureDevice.default(for: .video),
                  let input = try? AVCaptureDeviceInput(device: device),
                  self.session.canAddInput(input) else { self.finish(); return }
            self.session.addInput(input)
            self.output.alwaysDiscardsLateVideoFrames = true
            self.output.setSampleBufferDelegate(self, queue: self.queue)
            guard self.session.canAddOutput(self.output) else { self.finish(); return }
            self.session.addOutput(self.output)
            self.observer = NotificationCenter.default.addObserver(
                forName: AVCaptureSession.runtimeErrorNotification, object: self.session, queue: nil
            ) { [weak self] _ in self?.stop() }
            self.session.startRunning()
            if !self.session.isRunning { self.finish() }
        }
        var iterator = stream.makeAsyncIterator()
        return await iterator.next()
    }

    func stop() {
        queue.async { self.finish() }
    }

    private func finish() {
        guard !stopped else { return }
        stopped = true
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        output.setSampleBufferDelegate(nil, queue: nil)
        if session.isRunning { session.stopRunning() }
        events?.finish()
        events = nil
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let time = ProcessInfo.processInfo.systemUptime
        guard !stopped, time >= nextFrame, let buffer = CMSampleBufferGetImageBuffer(sample) else { return }
        nextFrame = time + 0.14
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        do {
            try VNImageRequestHandler(cvPixelBuffer: buffer, options: [:]).perform([request])
            if let code = request.results?.compactMap(\.payloadStringValue).first {
                events?.yield(code)
                stop()
            }
        } catch { stop() }
    }
}
