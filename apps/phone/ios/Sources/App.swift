import SwiftUI

struct Network: Decodable {
    /// Empty: the person joins a network with an invitation.
    let genesis: String, nodes: [String]
    /// What the app came with. It never asks a node which network it is.
    static let own: Network = {
        guard let u = Bundle.main.url(forResource: "network", withExtension: "json"), let d = try? Data(contentsOf: u), let n = try? JSONDecoder().decode(Network.self, from: d) else { fatalError("network.json is missing") }
        precondition(n.genesis.isEmpty || n.genesis.count == 64, "network.json: not a genesis hash")
        return n
    }()
}

@main struct BhramApp: App {
    @StateObject private var home = Home()
    @Environment(\.scenePhase) private var phase
    var body: some Scene {
        WindowGroup {
            Root().environmentObject(home).preferredColorScheme(.dark)
                // No picture of the wallet in the app switcher.
                .overlay { if phase != .active { C.void.ignoresSafeArea().overlay(Image("Coin").resizable().frame(width: 120, height: 120).accessibilityHidden(true)) } }
                .onChange(of: phase) { _, p in if p == .active && home.model?.shown.gate == .open { home.ear.start() } else if p == .background { home.ear.stop() } }
                .onOpenURL { home.link = $0.absoluteString }
        }
        .backgroundTask(.appRefresh(Notices.task)) { await home.notices.wake() }
    }
}

/// What lives as long as the app.
final class Home: ObservableObject {
    let vault = Vault()
    /// Nil until this app belongs to a network.
    @Published private(set) var model: AppModel?
    /// Counts how often wallets of this phone changed places.
    @Published var turned = 0
    let notices = Notices()
    /// Tor's own folder: its list of relays, and what was sent through it.
    static let torDir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("bhram/tor", isDirectory: true).path
    /// The node's onion address while Tor is chosen.
    var onion: String? { get { UserDefaults.standard.string(forKey: "onion") } set { UserDefaults.standard.set(newValue, forKey: "onion"); notices.plan() } }
    /// The network this app belongs to: the one it came with, or the one its
    /// person joined.
    static var genesis: String? { Network.own.genesis.isEmpty ? UserDefaults.standard.string(forKey: "genesis") : Network.own.genesis }
    static var node: String? { UserDefaults.standard.string(forKey: "node") ?? Network.own.nodes.first }
    /// "127.0.0.1:1080" while a proxy of one's own is chosen.
    static var proxy: String? { get { UserDefaults.standard.string(forKey: "proxy") } set { UserDefaults.standard.set(newValue, forKey: "proxy") } }
    /// The invitation it was joined with, to hand on.
    var invitation: String? { UserDefaults.standard.string(forKey: "invitation") }
    /// May still join another one: a wallet belongs to one network only.
    var mayLeave: Bool { Network.own.genesis.isEmpty && !vault.hasWallet && vault.others().isEmpty }
    /// A payment link another app opened.
    @Published var link: String?
    /// Answers the question of a shop near here, while the wallet is open.
    private(set) lazy var ear = Ear { [weak self] q in (try? self?.model?.wallet.nearbyReply(question: q)) ?? nil }
    init() {
        if let g = Home.genesis { begin(g) }
        notices.plan()
    }
    func join(_ n: NetworkLook) { let d = UserDefaults.standard; d.set(n.genesis, forKey: "genesis"); d.set(n.invitation, forKey: "invitation"); begin(n.genesis) }
    func leave() { model?.close(); model = nil; for k in ["genesis", "invitation", "node", "onion"] { UserDefaults.standard.removeObject(forKey: k) } }
    private func begin(_ genesis: String) {
        let v = vault, node = HttpNode(), m: AppModel; node.proxy = Home.proxy
        do { m = try AppModel(store: v, node: node, genesis: genesis, hasWallet: { v.hasWallet }, shelf: v, onLock: { v.close() }) } catch { fatalError("the wallet core did not start: \(error)") }
        m.after = { [notices] in notices.keep($0) }
        m.label = { v.label($0) }
        m.findChip = { ChipKey.existing() }; m.idle = Double(lockAfter) * 60
        m.start(Home.node, torDir: Home.torDir, onion: onion)
        model = m
    }
    /// Minutes without a touch before the wallet locks itself.
    var lockAfter: Int { get { let m = UserDefaults.standard.integer(forKey: "lock"); return m > 0 ? m : 5 } set { UserDefaults.standard.set(newValue, forKey: "lock"); model?.idle = Double(newValue) * 60 } }
    /// Opens the file key, away from the main thread: the system asks the owner.
    /// `fresh`: before a wallet is made or brought back.
    func open(fresh: Bool = false, _ done: @escaping (String?) -> Void) {
        let v = vault
        DispatchQueue.global(qos: .userInitiated).async { var no: String?; do { if fresh { try v.openFresh() } else { try v.open() } } catch { no = words(error) }; DispatchQueue.main.async { done(no) } }
    }
}

struct Root: View {
    @EnvironmentObject var home: Home
    var body: some View { ZStack { C.void.ignoresSafeArea(); if let m = home.model { Inside().environmentObject(m).id(ObjectIdentifier(m)) } else { Join() } } }
}
private struct Inside: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    /// The words are shown before the wallet counts as ready.
    @State private var starting = false
    var body: some View {
        ZStack {
            switch model.shown.gate {
            case .starting: EmptyView()
            case .locked: Unlock()
            case .empty, .open: if starting || model.shown.gate == .empty { Start { starting = false }.onAppear { starting = true } } else { WalletView() }
            }
        }.onChange(of: model.shown.gate == .open) { _, open in if open { home.ear.start() } else { home.ear.stop() } }
    }
}
