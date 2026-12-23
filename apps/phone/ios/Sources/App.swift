import SwiftUI

struct Network: Decodable {
    let genesis: String, nodes: [String]
    /// Which network this app belongs to. It never asks a node.
    static let own: Network = {
        guard let u = Bundle.main.url(forResource: "network", withExtension: "json"), let d = try? Data(contentsOf: u), let n = try? JSONDecoder().decode(Network.self, from: d) else { fatalError("network.json is missing") }
        #if DEBUG
        if n.genesis.isEmpty { return Network(genesis: String(repeating: "11", count: 32), nodes: []) }
        #endif
        precondition(n.genesis.count == 64, "network.json has no genesis hash")
        return n
    }()
}

@main struct BhramApp: App {
    @StateObject private var home = Home()
    @Environment(\.scenePhase) private var phase
    var body: some Scene {
        WindowGroup {
            Root().environmentObject(home).environmentObject(home.model).preferredColorScheme(.dark)
                // No picture of the wallet in the app switcher.
                .overlay { if phase != .active { C.void.ignoresSafeArea().overlay(Image("Coin").resizable().frame(width: 120, height: 120).accessibilityHidden(true)) } }
                .onChange(of: phase) { _, p in if p == .active && home.model.shown.gate == .open { home.ear.start() } else if p == .background { home.ear.stop() } }
                .onReceive(home.model.$shown.map { $0.gate == .open }.removeDuplicates()) { open in if open { home.ear.start() } else { home.ear.stop() } }
                .onOpenURL { home.link = $0.absoluteString }
        }
        .backgroundTask(.appRefresh(Notices.task)) { await home.notices.wake() }
    }
}

/// What lives as long as the app.
final class Home: ObservableObject {
    let vault = Vault()
    let model: AppModel
    let notices = Notices()
    /// Tor's own folder: its list of relays, and what was sent through it.
    static let torDir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("bhram/tor", isDirectory: true).path
    /// The node's onion address while Tor is chosen.
    var onion: String? { get { UserDefaults.standard.string(forKey: "onion") } set { UserDefaults.standard.set(newValue, forKey: "onion"); notices.plan() } }
    /// A payment link another app opened.
    @Published var link: String?
    /// Answers the question of a shop near here, while the wallet is open.
    private(set) lazy var ear = Ear { [weak self] q in (try? self?.model.wallet.nearbyReply(question: q)) ?? nil }
    init() {
        let v = vault
        do { model = try AppModel(store: v, node: HttpNode(), genesis: Network.own.genesis, hasWallet: { v.hasWallet }, onLock: { v.close() }) } catch { fatalError("the wallet core did not start: \(error)") }
        model.after = { [notices] in notices.keep($0) }
        model.chip = ChipKey.existing(); model.idle = Double(lockAfter) * 60
        model.start(UserDefaults.standard.string(forKey: "node") ?? Network.own.nodes.first, onion.map { (Home.torDir, $0) })
        notices.plan()
    }
    /// Minutes without a touch before the wallet locks itself.
    var lockAfter: Int { get { let m = UserDefaults.standard.integer(forKey: "lock"); return m > 0 ? m : 5 } set { UserDefaults.standard.set(newValue, forKey: "lock"); model.idle = Double(newValue) * 60 } }
    /// Opens the file key, away from the main thread: the system asks the owner.
    func open(_ done: @escaping (String?) -> Void) {
        let v = vault
        DispatchQueue.global(qos: .userInitiated).async { var no: String?; do { try v.open() } catch { no = words(error) }; DispatchQueue.main.async { done(no) } }
    }
}

struct Root: View {
    @EnvironmentObject var model: AppModel
    /// The words are shown before the wallet counts as ready.
    @State private var starting = false
    var body: some View {
        ZStack {
            C.void.ignoresSafeArea()
            switch model.shown.gate {
            case .starting: EmptyView()
            case .locked: Unlock()
            case .empty, .open: if starting || model.shown.gate == .empty { Start { starting = false }.onAppear { starting = true } } else { WalletView() }
            }
        }
    }
}
