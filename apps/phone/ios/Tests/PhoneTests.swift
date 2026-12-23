import UIKit
import XCTest
@testable import BHRAM

private let env = ProcessInfo.processInfo.environment
private let genesis = env["BHRAM_GENESIS"] ?? String(repeating: "11", count: 32)
private let code = "4071958263", coin: UInt64 = 1_000_000

final class MemoryStore: DeviceStore, @unchecked Sendable {
    private let gate = NSLock(); private var data: [StoreSlot: Data] = [:]
    var hasWallet: Bool { gate.lock(); defer { gate.unlock() }; return data[.wallet] != nil }
    func load(slot: StoreSlot) throws -> Data? { gate.lock(); defer { gate.unlock() }; return data[slot] }
    func swap(slot: StoreSlot, expect: StoreExpect, new: Data) throws -> Bool {
        gate.lock(); defer { gate.unlock() }
        switch expect { case .anything: break; case .nothing: if data[slot] != nil { return false }; case .digest(let d): guard let n = data[slot], sha3256(bytes: n) == d else { return false } }
        data[slot] = new; return true
    }
}
/// Two ends of a bad radio: loses, doubles, damages and delays packets.
final class BadLink: Radio {
    let kind: RadioKind, mtu: UInt32, lose: Int
    weak var peer: BadLink?; private weak var listener: RadioListener?
    init(_ k: RadioKind, _ m: UInt32, _ l: Int) { kind = k; mtu = m; lose = l }
    static func pair(_ k: RadioKind, _ m: UInt32, _ l: Int) -> (BadLink, BadLink) { let a = BadLink(k, m, l), b = BadLink(k, m, l); a.peer = b; b.peer = a; return (a, b) }
    func open(asks: Bool, _ l: RadioListener) { listener = l; l.onState(kind, lose == 100 ? .missing : .ready) }
    func free() -> Bool { true }
    func send(_ p: Data) {
        XCTAssertLessThanOrEqual(p.count, Int(mtu)); if Int.random(in: 0..<100) < lose { return }
        var q = p; if Int.random(in: 0..<12) == 0 { q[q.indices.randomElement()!] ^= 4 }
        for _ in 0..<(Int.random(in: 0..<5) == 0 ? 2 : 1) { DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(.random(in: 0..<20))) { if let o = self.peer { o.listener?.onPacket(o.kind, q) } } }
    }
    func close() { listener = nil }
}

final class PhoneTests: XCTestCase {
    private func wait(_ what: String, _ seconds: TimeInterval = 90, _ ok: () -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while !ok() { if Date() > end { return XCTFail("waited too long: \(what)") }; RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    }
    private func ask<T>(_ f: (@escaping (Result<T, Error>) -> Void) -> Void) throws -> T { var r: Result<T, Error>?; f { r = $0 }; wait("an answer") { r != nil }; return try XCTUnwrap(r).get() }

    func testTheVaultKeepsAndHidesRecords() throws {
        let name = "test-" + UUID().uuidString, v = Vault(name: name)
        XCTAssertThrowsError(try v.load(slot: .wallet)) // closed
        try v.open()
        XCTAssertNil(try v.load(slot: .wallet)); XCTAssertFalse(v.hasWallet)
        let one = Data("the first content".utf8), two = Data("the second".utf8)
        XCTAssertTrue(try v.swap(slot: .wallet, expect: .nothing, new: one)); XCTAssertFalse(try v.swap(slot: .wallet, expect: .nothing, new: two))
        XCTAssertFalse(try v.swap(slot: .wallet, expect: .digest(sha3256: sha3256(bytes: two)), new: two)); XCTAssertTrue(try v.swap(slot: .wallet, expect: .digest(sha3256: sha3256(bytes: one)), new: two))
        v.close(); XCTAssertThrowsError(try v.load(slot: .wallet))
        let again = Vault(name: name); XCTAssertTrue(again.hasWallet); try again.open(); XCTAssertEqual(try again.load(slot: .wallet), two)
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent(name), at = dir.appendingPathComponent("now/wallet")
        // Set aside, it is found by its address, and comes back whole.
        again.label("bhr1a"); let aside = try XCTUnwrap(try again.setAside()); XCTAssertFalse(again.hasWallet); XCTAssertNil(try again.load(slot: .wallet))
        XCTAssertEqual(again.others().map(\.id), [aside]); XCTAssertEqual(again.others().first?.address, "bhr1a")
        XCTAssertTrue(try again.swap(slot: .wallet, expect: .nothing, new: one)); try again.bringBack(aside)
        XCTAssertEqual(try again.load(slot: .wallet), two); XCTAssertEqual(again.others().count, 1)
        var raw = try Data(contentsOf: at); XCTAssertNil(raw.range(of: two)); raw[20] ^= 1; try raw.write(to: at)
        XCTAssertThrowsError(try again.load(slot: .wallet))
        XCTAssertEqual(try dir.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
    }
    func testRubbishIsNoInvitation() {
        for t in ["", "hello", "bhram-join:AAAA.AAAA"] { XCTAssertThrowsError(try lookAtInvitation(given: Data(t.utf8))) { XCTAssertTrue(words($0).hasPrefix("This is not an invitation")) } }
    }
    func testFiguresAndTimes() {
        XCTAssertEqual(money(1_234_567_500_000), "1,234,567.5"); XCTAssertEqual(grouped("−1000"), "−1,000"); XCTAssertEqual(grouped("+999.25"), "+999.25")
        XCTAssertEqual(span(0), "1 minute"); XCTAssertEqual(span(7_200_000), "2 hours"); XCTAssertEqual(span(7 * 86_400_000), "7 days")
        XCTAssertNotNil(UIFont(name: "MonaSans-ExtraLight", size: 12), "the font is in the app")
    }

    func testDrawingsAndReadyContracts() throws {
        for n in ["home", "send", "receive", "history", "private", "offline", "zones", "budgets", "safe", "programs", "earn", "node", "recovery", "validator", "settings"] { XCTAssertFalse(drawn(try XCTUnwrap(emblem(name: n), n).line).isEmpty, n) }
        XCTAssertNotEqual(seal(address: "bhr1a", small: false), seal(address: "bhr1b", small: false))
        let c = try readyContract(name: XCTUnwrap(readyContracts().first).id); XCTAssertFalse(c.actions.isEmpty); XCTAssertFalse(c.package.isEmpty)
        XCTAssertThrowsError(try openCode(file: Data([1, 2]), source: false))
        XCTAssertEqual(readable("10.500000 BHRAM"), "10.5 BHRAM"); XCTAssertNotEqual(readable("1767225600000 ms"), "1767225600000 ms")
    }

    /// The whole app logic on the real ledger of apps/web/devnet.
    func testTwoPeoplePayAndHandOverANoteOffline() throws {
        guard let url = env["BHRAM_DEVNET_URL"], !url.isEmpty else { throw XCTSkip("BHRAM_DEVNET_URL is not set") }
        func person() throws -> (AppModel, HttpNode) { let s = MemoryStore(), n = HttpNode(), m = try AppModel(store: s, node: n, genesis: genesis, hasWallet: { s.hasWallet }); m.start(url); return (m, n) }
        let (a, an) = try person(), (b, bn) = try person()
        XCTAssertEqual(try ask { a.create(code, $0) }.split(separator: " ").count, 24); _ = try ask { b.create(code, $0) }
        func act(_ m: AppModel, _ w: WalletAction) throws { let p = try ask { m.act(w, $0) }; wait("final: \(w)") { m.shown.view?.lines.contains { $0.id == p.id && $0.state == .final } ?? false } }
        try act(a, .faucet(amount: 100 * coin)); try act(a, .faucet(amount: 100 * coin)); try act(a, .offlineDeposit(amount: 100 * coin))
        _ = try ask { a.registerPhone(nil, $0) }; wait("registered") { a.shown.account?.deviceRegistered == true }
        try act(a, .send(to: XCTUnwrap(b.shown.view).info.address, amount: 7 * coin, note: nil)); wait("paid") { b.shown.view?.balance.available == 7 * coin }
        let sent = try XCTUnwrap(a.shown.view?.lines.first { $0.title == "Sent" }), passage = Passage(wallet: a.wallet, payment: sent.id, to: sent.with ?? ""), follower = Follower(passage)
        var clock: UInt64 = 0; wait("the way ends") { clock += 2_000; return (try? passage.look(nowMs: clock, state: .final))?.over == true }
        follower.stop(); XCTAssertEqual(try passage.look(nowMs: clock, state: .final).scene, .final); wait("network") { (a.shown.network?.height ?? 0) > 0 }
        a.lock(); wait("locked") { a.shown.gate == .locked && a.shown.view == nil }
        XCTAssertThrowsError(try ask { a.unlock("0000000001", $0) }) { XCTAssertEqual(words($0), "Wrong password.") }
        try ask { a.unlock(code, $0) }; wait("open") { a.shown.height != nil }

        // Seven days later.
        var r = URLRequest(url: URL(string: url + "/test/today")!); r.httpMethod = "POST"; r.httpBody = Data("{}".utf8); var done = false
        URLSession.shared.dataTask(with: r) { _, _, _ in done = true }.resume(); wait("today") { done }
        try act(a, .offlineMake(amount: 20 * coin)); wait("fresh") { (b.shown.offline?.freshUntilMs ?? 0) > nowMs() && a.shown.offline?.notes.first?.role == .ready }
        for (m, n) in [(a, an), (b, bn)] { m.quiet = true; n.address = nil }
        let links = [BadLink.pair(.nfc, 240, 50), BadLink.pair(.bluetooth, 1724, 60), BadLink.pair(.wifi, 8192, 100), BadLink.pair(.qr, pictureBytes(), 40)]
        let taker = Exchange(try Talk.ask(wallet: b.wallet, micro: 20 * coin, rangingToken: Data()), links.map { $0.0 }, nil), giver = Exchange(Talk.pay(wallet: a.wallet, rangingToken: Data()), links.map { $0.1 }, nil)
        taker.start(); giver.start()
        wait("met") { taker.shown.stage == .compare && giver.shown.stage == .compare && taker.shown.distance != nil && giver.shown.distance != nil }
        XCTAssertEqual(taker.shown.meeting?.number, giver.shown.meeting?.number); XCTAssertEqual(taker.shown.distance, .notChecked)
        taker.decide(true); giver.confirm(); wait("agreed") { giver.shown.stage == .handOver }
        giver.give(); wait("handed over") { giver.shown.stage == .delivered && taker.shown.stage == .received }
        taker.stop(); giver.stop()
        bn.address = url; b.quiet = false; wait("settles by itself") { b.shown.offline?.notes.first?.state == .settling }
    }
}
