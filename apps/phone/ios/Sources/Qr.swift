import AVFoundation
import SwiftUI

/// Dark squares on white, with the white border readers need.
struct Code: View {
    let q: QrCode?, about: String
    var body: some View {
        Canvas { g, size in
            guard let q else { return }
            let n = Int(q.size), cell = size.width / CGFloat(n + 8)
            var p = Path()
            for y in 0..<n {
                var x = 0
                while x < n {
                    guard q.dark[y * n + x] else { x += 1; continue }
                    let from = x
                    while x < n, q.dark[y * n + x] { x += 1 }
                    // Runs in one piece, a hair larger, so that no light shows between.
                    p.addRect(CGRect(x: CGFloat(from + 4) * cell, y: CGFloat(y + 4) * cell, width: CGFloat(x - from) * cell + 0.3, height: cell + 0.3))
                }
            }
            g.fill(p, with: .color(.black))
        }
        .background(Color.white).aspectRatio(1, contentMode: .fit).accessibilityElement().accessibilityLabel(about)
    }
}

/// What the camera reads, one text after another.
struct Camera: UIViewRepresentable {
    var front = false
    let onText: (String) -> Void
    func makeCoordinator() -> Eye { Eye() }
    func makeUIView(context: Context) -> Window { let w = Window(); context.coordinator.onText = onText; context.coordinator.start(w, front); return w }
    func updateUIView(_ w: Window, context: Context) { context.coordinator.onText = onText; context.coordinator.use(front) }
    static func dismantleUIView(_ w: Window, coordinator: Eye) { coordinator.stop() }

    final class Window: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var picture: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    }
    final class Eye: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        var onText: (String) -> Void = { _ in }
        private let session = AVCaptureSession(), line = DispatchQueue(label: "camera")
        private var front: Bool?
        func start(_ w: Window, _ front: Bool) {
            w.picture.session = session; w.picture.videoGravity = .resizeAspectFill; w.clipsToBounds = true
            AVCaptureDevice.requestAccess(for: .video) { ok in if ok { self.use(front) } }
        }
        func use(_ f: Bool) {
            line.async {
                guard self.front != f, AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
                      let d = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: f ? .front : .back), let i = try? AVCaptureDeviceInput(device: d) else { return }
                self.front = f
                self.session.beginConfiguration()
                self.session.inputs.forEach(self.session.removeInput); self.session.outputs.forEach(self.session.removeOutput)
                if self.session.canSetSessionPreset(.hd1920x1080) { self.session.sessionPreset = .hd1920x1080 }
                let o = AVCaptureMetadataOutput()
                if self.session.canAddInput(i) { self.session.addInput(i) }
                if self.session.canAddOutput(o) { self.session.addOutput(o); o.setMetadataObjectsDelegate(self, queue: .main); if o.availableMetadataObjectTypes.contains(.qr) { o.metadataObjectTypes = [.qr] } }
                self.session.commitConfiguration()
                if !self.session.isRunning { self.session.startRunning() }
            }
        }
        func stop() { line.async { self.session.stopRunning() } }
        func metadataOutput(_ o: AVCaptureMetadataOutput, didOutput m: [AVMetadataObject], from c: AVCaptureConnection) { for x in m { if let t = (x as? AVMetadataMachineReadableCodeObject)?.stringValue { onText(t) } } }
    }
}

/// The screen as a radio: shows packets as pictures and reads theirs.
final class QrRadio: ObservableObject, Radio {
    let kind = RadioKind.qr
    let mtu = pictureBytes()
    @Published private(set) var picture: QrCode?
    private weak var listener: RadioListener?
    private var last = Date.distantPast
    func open(asks: Bool, _ l: RadioListener) { listener = l; l.onState(kind, .ready) }
    /// Eight pictures a second: a camera has to catch each one still.
    func free() -> Bool { Date().timeIntervalSince(last) > 0.125 }
    func send(_ p: Data) { last = Date(); if let q = try? packetQr(packet: p) { DispatchQueue.main.async { self.picture = q } } }
    func seen(_ p: Data) { listener?.onPacket(kind, p) }
    func close() { listener = nil }
}
