import Foundation
import SwiftUI

enum Gate { case starting, empty, locked, open }

struct AppState {
    var gate = Gate.starting
    var view: Overview?
    var offline: OfflineView?
    var account: OfflineAccountView?
    var island: IslandSide?
    /// Approved islands, as the chain last had them.
    var islands: [IslandItem] = []
    var route = RouteState.direct
    var node: String?
    /// Nil until a node has answered since the wallet was opened.
    var height: UInt64?
    var trouble: String?
    /// What the node says about everyone; nothing of it touches this wallet's money.
    var network: NetworkView?
    /// Received notes whose settlement needs the chip, so the owner.
    var waiting: UInt32 = 0
}

/// What a person reads when something went wrong.
func words(_ e: Error) -> String {
    func up(_ t: String) -> String { t.prefix(1).uppercased() + t.dropFirst() }
    switch e {
    case PhoneError.Wallet(_, let t), PhoneError.WeakPasscode(let t): return t
    case PhoneError.Transfer(let t): return up(t)
    case DeviceError.Failed(let t): return up(t)
    case let t as Told: return t.text
    default: return "Something went wrong. Close the app and open it again."
    }
}

/// Where a phone keeps wallets that are not in use.
protocol Shelf: AnyObject {
    /// Puts the present wallet away. Nil: there was none.
    func setAside() throws -> String?
    /// Undoes that after a failure. Also changes the present wallet, if any,
    /// for this one.
    func bringBack(_ name: String) throws
}

/// Everything the screens need. All wallet calls run one after another on one
/// queue. What the lines say, and every rule, comes from the Rust core.
final class AppModel: ObservableObject, @unchecked Sendable {
    @Published private(set) var shown = AppState()
    let wallet: PhoneWallet
    private let node: HttpNode
    private let hasWallet: () -> Bool
    private let onLock: () -> Void
    private let shelf: Shelf?
    /// Called with the address of the open wallet, on the wallet's queue.
    var label: ((String) -> Void)?
    private let line = DispatchQueue(label: "wallet", qos: .userInitiated)
    private var timer: DispatchSourceTimer?
    /// Belongs to `line`.
    private var state = AppState() { didSet { let s = state; DispatchQueue.main.async { self.shown = s } } }
    private var accountAt = Date.distantPast, networkAt = Date.distantPast, islandsAt = Date.distantPast
    /// Called on the wallet's queue after every look at the network.
    var after: ((PhoneWallet) -> Void)?
    /// Seconds without a touch before the wallet locks itself.
    var idle: TimeInterval
    private var touched = Date()
    /// While two phones hand over a note, nothing else may hold the wallet up.
    var quiet = false
    var chip: SecurityChip?
    /// Each wallet of this phone has its own: asked for when one is opened.
    var findChip: (() -> SecurityChip?)?

    init(store: DeviceStore, node: HttpNode, genesis: String, idle: TimeInterval = 300, hasWallet: @escaping () -> Bool, shelf: Shelf? = nil, onLock: @escaping () -> Void = {}) throws {
        wallet = try PhoneWallet(store: store, node: node, genesis: genesis)
        self.node = node; self.hasWallet = hasWallet; self.idle = idle; self.shelf = shelf; self.onLock = onLock
    }
    /// `torDir`: Tor's folder. `onion`: the node's address there, while Tor is
    /// chosen. Without it nothing that was given to Tor leaves openly.
    func start(_ saved: String?, torDir: String? = nil, onion: String? = nil) {
        node.address = saved
        line.async { if let torDir { do { if let onion { try self.wallet.useTor(dir: torDir, onion: onion) } else { try self.wallet.useDirect(dir: torDir, sendOpenly: false) } } catch { self.state.trouble = words(error) } }; self.state.node = saved; self.state.gate = self.hasWallet() ? .locked : .empty }
        let t = DispatchSource.makeTimerSource(queue: line); t.schedule(deadline: .now() + 4, repeating: 4)
        t.setEventHandler { [weak self] in
            guard let self, self.state.gate == .open, !self.quiet else { return }
            if Date().timeIntervalSince(self.touched) > self.idle { self.lockNow() } else { self.refresh() }
        }
        t.resume(); timer = t
    }
    func touch() { touched = Date() }

    /// Runs `work` on the wallet's queue and hands back the result on the main one.
    func run<T>(_ work: @escaping (PhoneWallet) throws -> T, _ done: @escaping (Result<T, Error>) -> Void) {
        line.async { let r = Result { try work(self.wallet) }; DispatchQueue.main.async { done(r) } }
    }
    func create(_ code: String, _ done: @escaping (Result<String, Error>) -> Void) { run({ w in _ = try w.create(passcode: code); let p = try w.reveal(passcode: code); try self.opened(); return p }, done) }
    func restore(_ code: String, _ phrase: String, _ done: @escaping (Result<Void, Error>) -> Void) { run({ w in try self.instead { _ = try w.restore(passcode: code, words: phrase) } }, done) }
    func restoreShares(_ code: String, _ parts: [String], _ done: @escaping (Result<Void, Error>) -> Void) { run({ w in try self.instead { _ = try w.restoreShares(passcode: code, shares: parts) } }, done) }
    func importFile(_ file: Data, _ password: String, _ code: String, _ done: @escaping (Result<Void, Error>) -> Void) { run({ w in try self.instead { _ = try w.importBackup(file: file, backupPassword: password, newPasscode: code) } }, done) }
    func unlock(_ code: String, _ done: @escaping (Result<Void, Error>) -> Void) { run({ _ = try $0.unlock(passcode: code); try self.opened() }, done) }
    /// A wallet in the place of the locked one, which stays on this phone.
    private func instead(_ make: () throws -> Void) throws {
        let old = try hasWallet() ? shelf?.setAside() : nil
        do { try make() } catch { if let old { try? shelf?.bringBack(old) }; throw error }
        try opened()
    }
    /// Another wallet of this phone; it is locked then.
    func use(_ name: String, _ done: @escaping (Result<Void, Error>) -> Void) { run({ _ in try self.shelf?.bringBack(name); self.lockNow() }, done) }
    private func opened() throws {
        touch()
        // Without this a phone that never paid offline could not accept.
        if let findChip { chip = findChip() }
        _ = try wallet.offline(); try wallet.useChip(chip: chip)
        accountAt = .distantPast; networkAt = .distantPast; islandsAt = .distantPast
        state.gate = .open; state.height = nil; state.trouble = nil; try read()
        line.async { self.refresh() }
    }
    func lock() { line.async { self.lockNow() } }
    private func lockNow() { try? wallet.lock(); onLock(); state = AppState(gate: hasWallet() ? .locked : .empty, node: state.node) }

    /// The open way, or a SOCKS5 proxy. What was given to Tor is not sent there
    /// unless `openly`.
    func useNode(_ torDir: String, _ text: String, openly: Bool, proxy: String?, _ done: @escaping (Result<(String, String?), Error>) -> Void) {
        run({ w -> (String, String?) in let a = try nodeAddress(text: text), p = try proxy.map { try proxyAddress(text: $0) }; try w.useDirect(dir: torDir, sendOpenly: openly); self.node.proxy = p; self.node.address = a; self.state.node = a; self.anew(); return (a, p) }, done)
    }
    func useTor(_ dir: String, _ onion: String, _ done: @escaping (Result<Void, Error>) -> Void) { run({ w in try w.useTor(dir: dir, onion: onion); self.anew() }, done) }
    private func anew() { state.height = nil; state.network = nil; networkAt = .distantPast; refresh() }
    func islandsChanged() { line.async { self.islandsAt = .distantPast }; refreshSoon() }
    func refreshSoon() { line.async { if self.state.gate == .open && !self.quiet { self.refresh() } } }
    /// Prepares, signs and sends in one step, for things that were just shown.
    func act(_ a: WalletAction, _ done: @escaping (Result<WalletPayment, Error>) -> Void) { run({ w in let p = try w.confirm(draft: w.prepare(action: a).draft); try self.read(); return p }, done) }

    /// Lets this phone pay offline. `key` makes the chip key and its evidence
    /// for a challenge; nil, or a phone without one, registers without.
    func registerPhone(_ key: ((Data) throws -> (SecurityChip, Data))?, _ done: @escaping (Result<WalletPayment, Error>) -> Void) {
        run({ w in
            let made = try? key.map { try $0(w.chipChallenge()) }
            func send(_ e: Data?) throws -> WalletPayment { try w.confirm(draft: w.prepare(action: .offlineRegister(evidence: e)).draft) }
            guard let made else { return try send(nil) }
            do {
                let p = try send(made.1)
                if let t = p.nodeSaid { throw Told(t) }
                self.chip = made.0; try w.useChip(chip: made.0)
                return p
            } catch {
                // The network does not take this family of chips: smaller notes.
                if let p = try w.payments().first(where: { $0.kind == "offline_register" && $0.state == .pending }) { try w.cancelAndWait(payment: p.id) }
                return try send(nil)
            }
        }, done)
    }

    /// The chip asks for its owner and signs what is waiting.
    func settleNow(_ done: @escaping (Result<Void, Error>) -> Void) { run({ _ = try $0.settleOffline(ownerPresent: true); self.state.waiting = 0; try self.read() }, done) }

    private func refresh() {
        var trouble: String?
        let way = (try? wallet.routeState()) ?? .direct; if way != state.route { state.route = way }
        if case .connecting(let p, _) = way { trouble = "Connecting to Tor: \(p)%" } else if case .failed(let why) = way { trouble = why }
        else if way == .direct && node.address == nil { trouble = "Choose a node to see your coins." } else {
            do {
                let r = try wallet.sync(); _ = try wallet.resend(all: false)
                state.height = r.height
                _ = try wallet.settleIslands()
                if Date().timeIntervalSince(islandsAt) > 20 { state.islands = try wallet.islandList(); islandsAt = Date() }
                if r.offlineError == nil { state.waiting = try wallet.settleOffline(ownerPresent: false).waiting }
                if Date().timeIntervalSince(accountAt) > 15 { state.account = try wallet.offlineAccount(); accountAt = Date() }
                if Date().timeIntervalSince(networkAt) > 20 { state.network = try wallet.lookAtNetwork(); networkAt = Date() }
                trouble = r.recoveryError.map { "Nobody could say whether a recovery of this wallet is running: \($0)" } ?? r.privateError ?? r.offlineError ?? r.contractError
            } catch { trouble = words(error) }
        }
        if trouble == nil { after?(wallet) }
        do { try read(); state.trouble = trouble } catch { state.trouble = words(error) }
    }
    private func read() throws { let v = try wallet.overview(), o = try wallet.offline(), i = try wallet.islandSide(); state.view = v; state.offline = o; state.island = i; label?(v.info.address) }
    func close() { timer?.cancel() }
}
