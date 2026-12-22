import CoreBluetooth
import Foundation

/// Bluetooth LE. The phone that asks announces itself and opens a channel; the
/// one that pays looks for it, reads the channel's number and connects. The
/// same on Android, so the two can talk. The link itself is not encrypted: the
/// core seals what matters.
final class BleRadio: NSObject, Radio, Room, CBCentralManagerDelegate, CBPeripheralManagerDelegate, CBPeripheralDelegate {
    static let service = CBUUID(string: "6D2B7A10-4B48-5241-4D00-0B4852414D31")
    /// Two bytes, little endian: the number of the channel.
    static let channel = CBUUID(string: "6D2B7A11-4B48-5241-4D00-0B4852414D31")
    /// Read by every phone near: does anyone else hold this note? Empty while
    /// there is no offer. Whoever does writes the answer in pieces.
    static let question = CBUUID(string: "6D2B7A12-4B48-5241-4D00-0B4852414D31")
    static let answer = CBUUID(string: "6D2B7A13-4B48-5241-4D00-0B4852414D31")
    let kind = RadioKind.bluetooth
    let mtu: UInt32 = 1724
    private let line = DispatchQueue(label: "ble")
    private weak var listener: RadioListener?
    private var central: CBCentralManager?, own: CBPeripheralManager?
    private var known: [UUID: (CBPeripheral, Date)] = [:]
    private var channels: [CBL2CAPChannel] = []
    private let gate = NSLock()
    private var links: [StreamLink] = []
    /// These belong to `line`.
    private var asked = Data(), heard: ((Data) -> Void)?, pieces: [UUID: NearbyPieces] = [:]

    func ask(_ question: Data, heard: @escaping (Data) -> Void) { line.async { self.heard = heard; self.asked = question } }

    func open(asks: Bool, _ l: RadioListener) {
        listener = l
        if asks { own = CBPeripheralManager(delegate: self, queue: line) } else { central = CBCentralManager(delegate: self, queue: line) }
    }
    private func ready(_ s: CBManagerState) -> Bool {
        switch s {
        case .poweredOn: listener?.onState(kind, .searching); return true
        case .poweredOff: listener?.onState(kind, .off)
        case .unauthorized: listener?.onState(kind, .noPermission)
        case .unsupported: listener?.onState(kind, .missing)
        default: break
        }
        return false
    }
    private func add(_ c: CBL2CAPChannel) {
        guard let i = c.inputStream, let o = c.outputStream else { return }
        channels.append(c) // it closes when nobody holds it
        let link = StreamLink(i, o, onPacket: { [weak self] in if let s = self { s.listener?.onPacket(s.kind, $0) } }, onEnd: { [weak self] l in
            guard let s = self else { return }
            s.gate.lock(); s.links.removeAll { $0 === l }; let none = s.links.isEmpty; s.gate.unlock()
            if none { s.listener?.onState(s.kind, .searching) }
        })
        gate.lock(); links.append(link); gate.unlock()
        listener?.onState(kind, .ready)
    }

    // ---- asks: waits for the other phone ----
    func peripheralManagerDidUpdateState(_ p: CBPeripheralManager) { if ready(p.state) { p.publishL2CAPChannel(withEncryption: false) } }
    func peripheralManager(_ p: CBPeripheralManager, didPublishL2CAPChannel psm: CBL2CAPPSM, error: Error?) {
        guard error == nil else { listener?.onState(kind, .missing); return }
        let s = CBMutableService(type: Self.service, primary: true)
        s.characteristics = [CBMutableCharacteristic(type: Self.channel, properties: .read, value: Data([UInt8(psm & 255), UInt8(psm >> 8)]), permissions: .readable),
                             CBMutableCharacteristic(type: Self.question, properties: .read, value: nil, permissions: .readable),
                             CBMutableCharacteristic(type: Self.answer, properties: .write, value: nil, permissions: .writeable)]
        p.add(s)
        p.startAdvertising([CBAdvertisementDataServiceUUIDsKey: [Self.service]])
    }
    func peripheralManager(_ p: CBPeripheralManager, didOpen c: CBL2CAPChannel?, error: Error?) { if let c { add(c) } }

    func peripheralManager(_ p: CBPeripheralManager, didReceiveRead r: CBATTRequest) {
        guard r.characteristic.uuid == Self.question, r.offset <= asked.count else { p.respond(to: r, withResult: .invalidOffset); return }
        r.value = Data(asked.dropFirst(r.offset))
        p.respond(to: r, withResult: .success)
    }
    func peripheralManager(_ p: CBPeripheralManager, didReceiveWrite all: [CBATTRequest]) {
        guard let first = all.first else { return }
        p.respond(to: first, withResult: .success)
        for r in all where r.characteristic.uuid == Self.answer && r.offset == 0 {
            let from = r.central.identifier
            guard let v = r.value, pieces[from] != nil || pieces.count < 16 else { continue }
            let box = pieces[from] ?? NearbyPieces(); pieces[from] = box
            if let a = try? box.take(piece: v) { heard?(a) }
        }
    }

    // ---- pays: looks for it ----
    func centralManagerDidUpdateState(_ c: CBCentralManager) { if ready(c.state) { c.scanForPeripherals(withServices: [Self.service], options: [CBCentralManagerScanOptionAllowDuplicatesKey: true]) } }
    func centralManager(_ c: CBCentralManager, didDiscover p: CBPeripheral, advertisementData: [String: Any], rssi: NSNumber) {
        gate.lock(); let busy = !links.isEmpty; gate.unlock()
        if busy || known[p.identifier].map({ Date().timeIntervalSince($0.1) < 5 }) ?? false { return }
        known[p.identifier] = (p, Date()); p.delegate = self; c.connect(p)
    }
    func centralManager(_ c: CBCentralManager, didConnect p: CBPeripheral) { p.discoverServices([Self.service]) }
    func peripheral(_ p: CBPeripheral, didDiscoverServices e: Error?) { p.services?.first.map { p.discoverCharacteristics([Self.channel], for: $0) } }
    func peripheral(_ p: CBPeripheral, didDiscoverCharacteristicsFor s: CBService, error: Error?) { s.characteristics?.first.map(p.readValue) }
    func peripheral(_ p: CBPeripheral, didUpdateValueFor c: CBCharacteristic, error: Error?) {
        guard let v = c.value, v.count == 2 else { return }
        p.openL2CAPChannel(CBL2CAPPSM(v[v.startIndex]) | CBL2CAPPSM(v[v.startIndex + 1]) << 8)
    }
    func peripheral(_ p: CBPeripheral, didOpen c: CBL2CAPChannel?, error: Error?) { if let c { add(c) } }

    func free() -> Bool { gate.lock(); defer { gate.unlock() }; return links.contains { $0.free() } }
    func send(_ p: Data) { gate.lock(); let l = links; gate.unlock(); l.forEach { $0.send(p) } }
    func close() {
        gate.lock(); let l = links; gate.unlock(); l.forEach { $0.close() }
        line.async { self.central?.stopScan(); self.known.values.forEach { self.central?.cancelPeripheralConnection($0.0) }; self.own?.stopAdvertising(); self.own?.removeAllServices(); self.central = nil; self.own = nil; self.channels = [] }
    }
}

/// Listens while the wallet is open: somebody near here is being offered a
/// note and asks whether another phone holds it too. The core knows whether
/// that is this phone; usually it says nothing. Never asks for a permission:
/// it works once offline payments were allowed to use Bluetooth.
final class Ear: NSObject, CBCentralManagerDelegate, CBPeripheralDelegate {
    private let line = DispatchQueue(label: "ear"), reply: (Data) -> Data?
    /// Everything below belongs to `line`.
    private var central: CBCentralManager?, at: CBPeripheral?, visit = 0, reads = 0
    private var seen: [UUID: Date] = [:], left: [Data] = [], box: CBCharacteristic?

    init(_ reply: @escaping (Data) -> Data?) { self.reply = reply }
    func start() { line.async { if self.central == nil && CBManager.authorization == .allowedAlways { self.central = CBCentralManager(delegate: self, queue: self.line, options: [CBCentralManagerOptionShowPowerAlertKey: false]) } } }
    func stop() { line.async { self.end(); if self.central?.state == .poweredOn { self.central?.stopScan() }; self.central = nil } }
    /// One shop at a time: read its question until there is one, answer once.
    private func end() { if let p = at { central?.cancelPeripheralConnection(p) }; at = nil; left = []; box = nil; visit += 1 }
    private func later(_ s: Double, _ work: @escaping () -> Void) { let v = visit; line.asyncAfter(deadline: .now() + s) { if v == self.visit { work() } } }

    func centralManagerDidUpdateState(_ c: CBCentralManager) {
        if c.state == .poweredOn { c.scanForPeripherals(withServices: [BleRadio.service], options: [CBCentralManagerScanOptionAllowDuplicatesKey: true]) } else { end() }
    }
    func centralManager(_ c: CBCentralManager, didDiscover p: CBPeripheral, advertisementData: [String: Any], rssi: NSNumber) {
        if at != nil || seen[p.identifier].map({ Date().timeIntervalSince($0) < 5 }) ?? false { return }
        if seen.count > 200 { seen = [:] }
        seen[p.identifier] = Date(); at = p; reads = 0; p.delegate = self; c.connect(p); later(60) { self.end() }
    }
    func centralManager(_ c: CBCentralManager, didConnect p: CBPeripheral) { p.discoverServices([BleRadio.service]) }
    func centralManager(_ c: CBCentralManager, didFailToConnect p: CBPeripheral, error: Error?) { end() }
    func centralManager(_ c: CBCentralManager, didDisconnectPeripheral p: CBPeripheral, error: Error?) { if p === at { end() } }
    func peripheral(_ p: CBPeripheral, didDiscoverServices e: Error?) { if let s = p.services?.first { p.discoverCharacteristics([BleRadio.question, BleRadio.answer], for: s) } else { end() } }
    func peripheral(_ p: CBPeripheral, didDiscoverCharacteristicsFor s: CBService, error: Error?) {
        guard let q = s.characteristics?.first(where: { $0.uuid == BleRadio.question }), let a = s.characteristics?.first(where: { $0.uuid == BleRadio.answer }) else { end(); return }
        box = a; p.readValue(for: q)
    }
    func peripheral(_ p: CBPeripheral, didUpdateValueFor c: CBCharacteristic, error: Error?) {
        guard error == nil else { end(); return }
        guard let q = c.value, !q.isEmpty else {
            // Nothing is offered there yet.
            reads += 1; if reads < 30 { later(1.5) { p.readValue(for: c) } } else { end() }
            return
        }
        guard let a = reply(q), let cut = try? nearbyPieces(answer: a, size: UInt32(min(512, p.maximumWriteValueLength(for: .withResponse)))) else { end(); return }
        left = cut; next(p)
    }
    private func next(_ p: CBPeripheral) { guard let box, !left.isEmpty else { end(); return }; p.writeValue(left.removeFirst(), for: box, type: .withResponse) }
    func peripheral(_ p: CBPeripheral, didWriteValueFor c: CBCharacteristic, error: Error?) { if error == nil { next(p) } else { end() } }
}
