import CoreNFC
import Foundation

/// Reads the card an Android phone imitates while it asks for money. An iPhone
/// cannot imitate one itself without Apple's permission, so this only helps an
/// iPhone that pays an Android phone. The system shows its own sheet, which is
/// why it starts with a button.
final class NfcRadio: NSObject, Radio, NFCTagReaderSessionDelegate {
    let kind = RadioKind.nfc
    let mtu: UInt32 = 240
    private weak var listener: RadioListener?
    private var session: NFCTagReaderSession?
    private var asks = false, over = false
    private let gate = NSLock()
    private var out: [Data] = []
    var canRead: Bool { !asks && NFCTagReaderSession.readingAvailable }

    func open(asks: Bool, _ l: RadioListener) { self.asks = asks; listener = l; l.onState(kind, canRead ? .searching : .missing) }
    func tap() {
        guard canRead, session == nil else { return }
        session = NFCTagReaderSession(pollingOption: .iso14443, delegate: self, queue: DispatchQueue(label: "nfc"))
        session?.alertMessage = "Hold this iPhone against the back of the other phone."
        session?.begin()
    }
    func tagReaderSessionDidBecomeActive(_ s: NFCTagReaderSession) {}
    func tagReaderSession(_ s: NFCTagReaderSession, didInvalidateWithError e: Error) { session = nil; if !over { listener?.onState(kind, .searching) } }
    func tagReaderSession(_ s: NFCTagReaderSession, didDetect tags: [NFCTag]) {
        // The system has already chosen our application on the card.
        guard case .iso7816(let card)? = tags.first else { return s.restartPolling() }
        s.connect(to: tags[0]) { [weak self] e in
            guard let self, e == nil else { return s.restartPolling() }
            self.listener?.onState(self.kind, .ready); self.turn(s, card)
        }
    }
    private func turn(_ s: NFCTagReaderSession, _ card: NFCISO7816Tag) {
        if over { return s.invalidate() }
        gate.lock(); let p = out.isEmpty ? Data() : out.removeFirst(); gate.unlock()
        card.sendCommand(apdu: NFCISO7816APDU(instructionClass: 0x80, instructionCode: 0x10, p1Parameter: 0, p2Parameter: 0, data: p, expectedResponseLength: 256)) { [weak self] back, a, b, e in
            guard let self else { return }
            guard e == nil, a == 0x90, b == 0 else { self.listener?.onState(self.kind, .searching); return s.restartPolling() }
            if !back.isEmpty { self.listener?.onPacket(self.kind, back) }
            DispatchQueue.global().asyncAfter(deadline: .now() + (back.isEmpty && p.isEmpty ? 0.015 : 0)) { self.turn(s, card) }
        }
    }
    func free() -> Bool { gate.lock(); defer { gate.unlock() }; return out.count < 2 }
    func send(_ p: Data) { gate.lock(); out.append(p); gate.unlock() }
    func close() { over = true; session?.invalidate(); session = nil }
}
