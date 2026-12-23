import Foundation
import NearbyInteraction

/// Measures the distance between two iPhones by the travel time of radio
/// pulses. The token of the other phone comes through the encrypted session.
///
/// Apple does not say whether two iPhones measure in both directions (double
/// sided), which is what makes the result hard to fake. Until it does, this
/// reports "no", and the core answers "not checked": the only honest answer.
final class UwbRanger: NSObject, Ranger, NISessionDelegate {
    private static let apple: UInt8 = 2
    private static let bothWays = false
    private let session = NISession()
    private let gate = NSLock()
    private var samples: [UInt32] = [], over = false
    private let enough = DispatchSemaphore(value: 0)

    static func make() -> UwbRanger? { NISession.deviceCapabilities.supportsPreciseDistanceMeasurement ? UwbRanger() : nil }
    override init() { super.init(); session.delegate = self; session.delegateQueue = DispatchQueue(label: "uwb") }

    func token() -> Data {
        guard let t = session.discoveryToken, let d = try? NSKeyedArchiver.archivedData(withRootObject: t, requiringSecureCoding: true) else { return Data() }
        return Data([Self.apple]) + d
    }
    func measure(_ theirs: Data, key: Data, iStart: Bool) -> RangingReport? {
        guard theirs.first == Self.apple, let t = try? NSKeyedUnarchiver.unarchivedObject(ofClass: NIDiscoveryToken.self, from: Data(theirs.dropFirst())) else { return nil }
        let from = UInt64(Date().timeIntervalSince1970 * 1000)
        session.run(NINearbyPeerConfiguration(peerToken: t))
        _ = enough.wait(timeout: .now() + 10)
        session.invalidate()
        gate.lock(); defer { gate.unlock() }
        return RangingReport(key: .tokens, doubleSided: Self.bothWays, startedMs: from, endedMs: UInt64(Date().timeIntervalSince1970 * 1000), samplesCm: samples)
    }
    func session(_ s: NISession, didUpdate near: [NINearbyObject]) {
        gate.lock(); defer { gate.unlock() }
        for n in near { if let d = n.distance { samples.append(UInt32(clamping: Int(d * 100))) } }
        if samples.count >= 20, !over { over = true; enough.signal() }
    }
    func session(_ s: NISession, didInvalidateWith error: Error) { gate.lock(); if !over { over = true; enough.signal() }; gate.unlock() }
}
