import Foundation
import Network

/// Wi-Fi. Between iPhones it needs no network at all; an Android phone is
/// found when both are in the same Wi-Fi or one is the other's hotspot. The
/// Wi-Fi needs no internet.
final class WifiRadio: Radio {
    let kind = RadioKind.wifi
    let mtu: UInt32 = 8 * 1024
    private let line = DispatchQueue(label: "wifi")
    private weak var listener: RadioListener?
    private var waits: NWListener?, looks: NWBrowser?
    private final class Link { let c: NWConnection; let cut = PacketStream(); var busy = 0; var up = false; init(_ c: NWConnection) { self.c = c } }
    private var links: [Link] = []
    private let gate = NSLock()
    private var tried: Set<NWEndpoint> = []
    private static var how: NWParameters { let p = NWParameters.tcp; p.includePeerToPeer = true; (p.defaultProtocolStack.transportProtocol as? NWProtocolTCP.Options)?.noDelay = true; return p }

    func open(asks: Bool, _ l: RadioListener) {
        listener = l; l.onState(kind, .searching)
        if asks {
            guard let w = try? NWListener(using: Self.how) else { return l.onState(kind, .missing) }
            w.service = NWListener.Service(name: "bhram-" + UUID().uuidString.prefix(8).lowercased(), type: "_bhram._tcp")
            w.newConnectionHandler = { [weak self] in self?.add($0) }
            w.stateUpdateHandler = { [weak self] s in if case .failed = s, let s = self { s.listener?.onState(s.kind, .missing) } }
            w.start(queue: line); waits = w
        } else {
            let b = NWBrowser(for: .bonjour(type: "_bhram._tcp", domain: nil), using: Self.how)
            b.browseResultsChangedHandler = { [weak self] found, _ in
                guard let self else { return }
                for r in found where self.tried.insert(r.endpoint).inserted { self.add(NWConnection(to: r.endpoint, using: Self.how)) }
            }
            b.start(queue: line); looks = b
        }
    }
    private func add(_ c: NWConnection) {
        let l = Link(c)
        gate.lock(); if links.count >= 4 { gate.unlock(); c.cancel(); return }; links.append(l); gate.unlock()
        c.stateUpdateHandler = { [weak self, weak l] s in
            guard let self, let l else { return }
            switch s {
            case .ready: self.gate.lock(); l.up = true; self.gate.unlock(); self.listener?.onState(self.kind, .ready); self.read(l)
            case .failed, .cancelled: self.drop(l)
            default: break
            }
        }
        c.start(queue: line)
    }
    private func read(_ l: Link) {
        l.c.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { [weak self] d, _, end, e in
            guard let self else { return }
            if let d, !d.isEmpty { guard let p = try? l.cut.take(bytes: d) else { return l.c.cancel() }; p.forEach { self.listener?.onPacket(self.kind, $0) } }
            if end || e != nil { l.c.cancel() } else { self.read(l) }
        }
    }
    private func drop(_ l: Link) {
        gate.lock(); links.removeAll { $0 === l }; let none = !links.contains { $0.up }; tried.remove(l.c.endpoint); gate.unlock()
        if none { listener?.onState(kind, .searching) }
    }
    func free() -> Bool { gate.lock(); defer { gate.unlock() }; return links.contains { $0.up && $0.busy < 4 } }
    func send(_ p: Data) {
        gate.lock(); let to = links.filter { $0.up && $0.busy < 4 }; to.forEach { $0.busy += 1 }; gate.unlock()
        for l in to { guard let w = try? l.cut.wrap(packet: p) else { continue }
            l.c.send(content: w, completion: .contentProcessed { [weak self] _ in self?.gate.lock(); l.busy -= 1; self?.gate.unlock() }) }
    }
    func close() { waits?.cancel(); looks?.cancel(); gate.lock(); let l = links; gate.unlock(); l.forEach { $0.c.cancel() } }
}
