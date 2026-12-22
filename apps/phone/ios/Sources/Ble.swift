import CoreBluetooth
import Foundation

/// Bluetooth LE. The phone that asks announces itself and opens a channel; the
/// one that pays looks for it, reads the channel's number and connects. The
/// same on Android, so the two can talk. The link itself is not encrypted: the
/// core seals what matters.
final class BleRadio: NSObject, Radio, CBCentralManagerDelegate, CBPeripheralManagerDelegate, CBPeripheralDelegate {
    static let service = CBUUID(string: "6D2B7A10-4B48-5241-4D00-0B4852414D31")
    /// Two bytes, little endian: the number of the channel.
    static let channel = CBUUID(string: "6D2B7A11-4B48-5241-4D00-0B4852414D31")
    let kind = RadioKind.bluetooth
    let mtu: UInt32 = 1724
    private let line = DispatchQueue(label: "ble")
    private weak var listener: RadioListener?
    private var central: CBCentralManager?, own: CBPeripheralManager?
    private var known: [UUID: (CBPeripheral, Date)] = [:]
    private var channels: [CBL2CAPChannel] = []
    private let gate = NSLock()
    private var links: [StreamLink] = []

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
        s.characteristics = [CBMutableCharacteristic(type: Self.channel, properties: .read, value: Data([UInt8(psm & 255), UInt8(psm >> 8)]), permissions: .readable)]
        p.add(s)
        p.startAdvertising([CBAdvertisementDataServiceUUIDsKey: [Self.service]])
    }
    func peripheralManager(_ p: CBPeripheralManager, didOpen c: CBL2CAPChannel?, error: Error?) { if let c { add(c) } }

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
