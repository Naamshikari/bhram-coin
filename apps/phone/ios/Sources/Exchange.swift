import Combine
import Foundation

/// Everything that can carry a packet to the phone next to this one.
enum RadioKind: CaseIterable { case nfc, bluetooth, wifi, qr }
enum RadioState { case missing, off, noPermission, searching, ready, lost }

protocol RadioListener: AnyObject {
    func onPacket(_ from: RadioKind, _ packet: Data)
    func onState(_ of: RadioKind, _ state: RadioState)
}
/// One radio or screen. Packets may be lost, doubled, damaged or arrive in any
/// order: the core deals with all of that.
protocol Radio: AnyObject {
    var kind: RadioKind { get }
    /// Largest packet, at least `smallestPacket()` of the core.
    var mtu: UInt32 { get }
    /// The phone that asks for money waits, the other one looks for it.
    func open(asks: Bool, _ listener: RadioListener)
    /// Can take a packet right now without waiting.
    func free() -> Bool
    func send(_ packet: Data)
    func close()
}
/// A radio that can also put a question to every phone near here.
protocol Room: AnyObject {
    /// `heard` is called with each complete answer, from any thread.
    func ask(_ question: Data, heard: @escaping (Data) -> Void)
}
/// Measures the distance with this phone's own radio.
protocol Ranger: AnyObject {
    /// What the other phone needs to find our pulses. Empty: cannot measure.
    func token() -> Data
    /// Blocks until there is a report. Nil: no measurement.
    func measure(_ theirs: Data, key: Data, iStart: Bool) -> RangingReport?
}

enum Stage {
    case looking
    /// Both screens show the number; this person decides.
    case compare
    /// This person said yes; the other phone is next.
    case waiting
    /// Giver: they want it, the last question to this person.
    case handOver
    case received, delivered, refused, failed
}
struct ExchangeState {
    var stage = Stage.looking
    var radios: [RadioKind: RadioState] = [:]
    var progress = 0
    var meeting: Meeting?
    /// Nil while it is being measured.
    var distance: HowFar?
    var claimBeforeMs: UInt64?
    /// Another phone near here holds the same note.
    var copyNear = false
    var problem: String?
}

/// One offline payment: pumps packets between the core and the radios.
/// Everything here happens on one queue.
final class Exchange: ObservableObject, RadioListener, @unchecked Sendable {
    @Published private(set) var shown = ExchangeState()
    private var state = ExchangeState() { didSet { let s = state; DispatchQueue.main.async { self.shown = s } } }
    private let talk: Talk, radios: [Radio], ranger: Ranger?
    private let line = DispatchQueue(label: "exchange", qos: .userInitiated)
    private var timer: DispatchSourceTimer?
    private var confirmed = false, agreed = false

    init(_ talk: Talk, _ radios: [Radio], _ ranger: Ranger?) { self.talk = talk; self.radios = radios; self.ranger = ranger }
    func start() {
        for r in radios { r.open(asks: !talk.isGiver(), self) }
        let t = DispatchSource.makeTimerSource(queue: line); t.schedule(deadline: .now(), repeating: .milliseconds(10))
        t.setEventHandler { [weak self] in self?.push() }
        t.resume(); timer = t
    }
    func onPacket(_ from: RadioKind, _ packet: Data) {
        line.async {
            self.guarded {
                for e in try self.talk.packet(bytes: packet) { self.event(e) }
                let n = Int(try self.talk.progress()); if n != self.state.progress { self.state.progress = n }
            }
        }
    }
    func onState(_ of: RadioKind, _ s: RadioState) { line.async { self.state.radios[of] = s } }

    /// Receiver: the numbers match, or not.
    func decide(_ yes: Bool) { line.async { self.guarded { try self.talk.decide(yes: yes); self.state.stage = yes ? .waiting : .refused } } }
    /// Giver: the numbers match; wait for their yes.
    func confirm() { line.async { self.confirmed = true; if self.state.stage == .compare { self.state.stage = self.agreed ? .handOver : .waiting } } }
    /// Giver: hand it over. Cannot be undone.
    func give() { line.async { if self.state.stage == .handOver { self.guarded { try self.talk.give(); self.state.stage = .waiting } } } }
    /// Ends it. What was given stays given.
    func stop() { timer?.cancel(); timer = nil; for r in radios { r.close() }; line.async { try? self.talk.stop() } }

    private func guarded(_ work: () throws -> Void) { do { try work() } catch { state.problem = words(error); state.stage = .failed } }
    private func push() {
        guard state.stage != .failed else { return }
        guarded { for r in radios where state.radios[r.kind] == .ready && r.free() { if let p = try talk.nextPacket(mtu: r.mtu) { r.send(p) } } }
    }
    /// Receiver: is there a second phone with this note?
    private func askAround() {
        guard let q = try? talk.nearbyQuestion() else { return }
        for case let r as Room in radios {
            r.ask(q) { a in self.line.async { self.guarded { if try self.talk.nearbyIsCopy(answer: a) { self.state.copyNear = true; self.state.meeting = try self.talk.meeting() } } } }
        }
    }
    private func event(_ e: TalkEvent) {
        switch e {
        case .met(let m): state.meeting = m; state.stage = .compare; askAround()
        case .measure(let key, let token, let iStart):
            guard let ranger, !token.isEmpty else { state.distance = .notChecked; return }
            DispatchQueue.global().async {
                let r = ranger.measure(token, key: key, iStart: iStart)
                self.line.async { self.state.distance = (try? self.talk.howFar(report: r)) ?? .notChecked }
            }
        case .agreed: agreed = true; if confirmed { state.stage = .handOver }
        case .refused: state.stage = .refused
        case .received(_, let before, _): state.claimBeforeMs = before; state.stage = .received
        case .delivered: state.stage = .delivered
        }
    }
}
