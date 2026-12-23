import SwiftUI

/// A page above the tabs.
enum Over: Hashable {
    case send(MoneyRequest?, hidden: Bool), receive(hidden: Bool), entry(PaymentLine), confirm(Ask), hand(UInt64?)
    /// A payment on its way.
    case way(String, to: String, amount: UInt64)
    case handOver(String, JointHandover?), signJoint(String?), contract(String), newContract(ContractCode), call(ContractInfo, ContractAction), sendAsset(AssetItem)
    case islandPlace(IslandItem), islandTalk(String?, String?), island
    case ledger, zones, limits, vault, contracts, staking, validator, nodes, settings, backup, code, recovery, about
}
/// Something to be signed. What it does, the wallet itself says there.
struct Ask: Hashable {
    enum What: Hashable { case act(WalletAction), safe(VaultAct) }
    let what: What, verb: String
}
final class Nav: ObservableObject {
    @Published var path: [Over] = []
    @Published var said: String?
    func open(_ o: Over) { path.append(o) }
    func back() { if !path.isEmpty { path.removeLast() } }
    /// Back to the tabs with one line of news.
    func done(_ t: String? = nil) { path = []; said = t }
    /// Back to the tabs and to this page, so that nothing already signed can be
    /// signed again.
    func instead(_ o: Over) { path = [o] }
}

struct WalletView: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    @StateObject private var nav = Nav()
    private var inVault: Bool { switch nav.path.last { case .vault?, .confirm?: return true; default: return false } }
    @ViewBuilder private func page(_ o: Over) -> some View {
        switch o {
        case .send(let r, let hidden): SendView(request: r, hidden: hidden)
        case .receive(let hidden): ReceiveView(hidden: hidden)
        case .entry(let l): EntryView(line: l)
        case .confirm(let a): ConfirmView(ask: a)
        case .hand(let amount): HandView(amount: amount).navigationBarBackButtonHidden()
        case .way(let id, let to, let amount): WayView(id: id, to: to, amount: amount).navigationBarBackButtonHidden()
        case .handOver(let id, let h): HandOverView(payment: id, given: h)
        case .signJoint(let t): SignJointView(start: t)
        case .contract(let id): ContractPage(id: id)
        case .newContract(let c): NewContractView(c: c)
        case .call(let c, let a): CallPage(c: c, a: a)
        case .sendAsset(let a): SendAssetView(a: a)
        case .island: IslandPage(); case .islandPlace(let i): IslandPlace(i: i); case .islandTalk(let l, let t): IslandTalk(lead: l, first: t)
        case .ledger: LedgerView(); case .zones: ZonesView(); case .limits: LimitsView(); case .vault: VaultView(); case .contracts: ContractsView(); case .staking: StakingView(); case .validator: ValidatorPage(); case .nodes: NodesView()
        case .settings: SettingsView(); case .backup: BackupView(); case .code: CodeView(); case .recovery: RecoveryPage(); case .about: AboutView()
        }
    }
    var body: some View {
        NavigationStack(path: $nav.path) {
            TabView {
                MoneyTab().tabItem { Label("Core", image: "Tab-core") }
                PrivateTab().tabItem { Label("Shielded", image: "Tab-shielded") }
                OfflineTab().tabItem { Label("Offline", image: "Tab-offline") }
                MoreTab().tabItem { Label("More", image: "Tab-more") }
            }
            .tint(C.light).toolbarBackground(C.void, for: .tabBar)
            .navigationDestination(for: Over.self) { o in
                page(o).toolbarBackground(C.void, for: .navigationBar)
            }
        }
        .tint(C.bone).environmentObject(nav)
        .safeAreaInset(edge: .top, spacing: 0) { VStack(spacing: 0) {
            if !inVault { VaultAlarm(all: model.shown.view?.vaults ?? []) { nav.instead(.vault) } }
            LockAlarm(n: model.shown.network)
            Alarm(t: model.shown.view?.info.takenOver) { nav.instead(.confirm(Ask(what: .act(.cancelRecovery), verb: "Stop it now"))) }
        } }
        .overlay(alignment: .bottom) { if let t = nav.said { Plain(t).padding(20).frame(maxWidth: .infinity, alignment: .leading).background(C.field).padding(.bottom, 50).task(id: t) { try? await Task.sleep(for: .seconds(5)); nav.said = nil } } }
        .simultaneousGesture(TapGesture().onEnded { model.touch() })
        .onChange(of: home.link, initial: true) { _, l in
            guard let l else { return }; home.link = nil
            model.run({ try $0.readRequest(text: l) }) { r in switch r { case .success(let q): nav.path = [.send(q, hidden: false)]; case .failure(let e): nav.said = words(e) } }
        }
    }
}

func lineUnder(_ l: PaymentLine) -> String {
    let s = l.otherSignsUntilMs != nil && l.state == .pending ? "The other key has to sign" : l.state == .pending ? "On its way" : l.state == .refused ? "Refused. Nothing left your wallet." : date(l.timeMs)
    return s + (l.with.map { ", " + short($0) } ?? "")
}
private func emblemName(_ l: PaymentLine) -> String {
    if l.private { return "private" }
    let t = l.title.lowercased(), signs = [("take", "earn"), ("contract", "programs"), ("asset", "programs"), ("offline", "offline"), ("deposit", "offline"), ("limit", "budgets"), ("recover", "recovery")]
    return signs.first { t.contains($0.0) }?.1 ?? "home"
}
struct Lines: View { let lines: [PaymentLine]; @EnvironmentObject var nav: Nav
    /// The seal of the other side, or the emblem of what this was.
    @ViewBuilder private func sign(_ l: PaymentLine) -> some View {
        if let w = l.with, !l.private, w.hasPrefix("bhr1") { SmallSeal(address: w, bad: l.state == .refused) } else {
            Emblem(name: emblemName(l)).frame(width: 34)
        }
    }
    var body: some View { VStack(spacing: 0) { ForEach(lines, id: \.id) { l in Row(title: l.title, under: lineUnder(l), figure: grouped(l.amount), bad: l.state == .refused, sign: AnyView(sign(l))) { nav.open(.entry(l)) } } } } }

struct MoneyTab: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    var body: some View {
        if let v = model.shown.view { let b = v.balance; Page {
            Image("Coin").resizable().frame(width: 196, height: 196).frame(maxWidth: .infinity).accessibilityHidden(true)
            Small(model.shown.network.flatMap { n in n.message.map { n.peers > 0 ? "Up to date, \(n.peers) computers" : $0 } } ?? "Looking for your node")
            Small("Balance"); Sum(micro: b.available)
            if b.pending > 0 { Small("\(money(b.pending)) more is in payments that are not final yet") }
            let staked = b.staked + b.bonded + b.unbonding
            let parts: [String?] = [b.private > 0 ? "\(money(b.private)) private" : nil, staked > 0 ? "\(money(staked)) staked" : nil, b.locked > 0 ? "\(money(b.locked)) in limits and locks" : nil], rest = parts.compactMap { $0 }
            if !rest.isEmpty { Small("Besides that: " + rest.joined(separator: ", ")) }
            Problem(model.shown.trouble); if model.shown.node == nil && home.onion == nil { Buttons { Press("Choose a node", .primary) { nav.open(.nodes) } } }
            if let w = v.info.restoreWait { Notice(w.why) }
            if !v.info.backedUp { Row(title: "Your 24 words are not checked yet", under: "Without them a lost phone is lost money") { nav.open(.backup) } }
            Buttons { Press("Send", .primary) { nav.open(.send(nil, hidden: false)) }; Press("Receive") { nav.open(.receive(hidden: false)) } }
            Section_("Recent payments")
            if v.lines.isEmpty { empty }
            Lines(lines: Array(v.lines.prefix(6)))
            if v.lines.count > 6 { Press("See all", .quiet) { nav.open(.ledger) } }
        } }
    }
    @ViewBuilder private var empty: some View {
        Soft("Nothing here yet. Share your address to be paid.")
        // Only once the wallet is up to date, so that nobody asks in vain.
        if model.shown.height != nil && model.shown.trouble == nil { Buttons { Press("Get first coins") { nav.open(.confirm(Ask(what: .act(.faucet(amount: 100_000_000)), verb: "Take them"))) } } }
    }
}
struct LedgerView: View {
    @EnvironmentObject var model: AppModel
    @State private var older: [PaymentLine] = []; @State private var end = false; @State private var problem: String?
    var body: some View {
        let recent = model.shown.view?.lines ?? [], ids = Set(recent.map(\.id)), booked = recent.filter { $0.height != nil }, rest = older.filter { !ids.contains($0.id) }
        Page {
            Head("Ledger", "history", "Every payment of this wallet, newest first."); if recent.isEmpty { Soft("Payments you send and receive are listed here.") }
            Lines(lines: recent + rest); Problem(problem)
            // The overview goes back this far; the rest is read when asked for.
            if booked.count >= 200 && !end { Press("Show older") { more(UInt32(booked.count + rest.count)) } }
        }
        // Read again from the start when something new moves the list.
        .onChange(of: booked.first?.id) { older = []; end = false }
    }
    private func more(_ skip: UInt32) { model.run({ try $0.olderLines(skip: skip) }) { r in switch r { case .success(let l): older += l; end = l.count < 50; problem = nil; case .failure(let e): problem = words(e) } } }
}
struct EntryView: View {
    /// As it was in the list; the newest state of it is shown.
    let line: PaymentLine
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    var body: some View {
        let l = model.shown.view?.lines.first { $0.id == line.id } ?? line
        Page {
            Title(l.title); if !l.amount.isEmpty { Plain("\(grouped(l.amount)) BHRAM") }
            Fact("State", word(l.state)); Fact(l.state == .final ? "Final since" : "Made", date(l.timeMs))
            if let w = l.with { Fact("With", short(w)) }; if let f = l.fee { Fact("Fee", money(f)) }; if let h = l.height { Fact("Block", "\(h)") }
            Fact("Number", short(l.id))
            if let u = l.otherSignsUntilMs, l.state == .pending { Soft("Nothing was sent yet. The other key has to sign before \(date(u))."); Press("Show it to the other device", .primary) { nav.open(.handOver(l.id, nil)) } }
            else if l.state == .pending {
                Press("See where it is", .primary) { nav.open(.way(l.id, to: l.with ?? model.shown.view?.info.address ?? "", amount: (try? parseAmount(text: l.amount)) ?? 0)) }
                Soft("The same payment is sent again and again until the network decides. It can never be paid twice.")
                if let t = l.nodeSaid { Small("The node said: \(t)") }
                Press("Cancel it") { nav.open(.confirm(Ask(what: .act(.cancel(payment: l.id)), verb: "Cancel payment"))) }
            }
            if let w = l.with { Press("Copy address") { UIPasteboard.general.string = w } }
        }
    }
}

struct SendView: View {
    let request: MoneyRequest?, hidden: Bool
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var to = ""; @State private var amount = ""; @State private var note = ""; @State private var scanning = false; @State private var problem: String?; @State private var part = 0
    @State private var scanner: CodeScanner?
    private var isPrivate: Bool { hidden || to.trimmingCharacters(in: .whitespaces).hasPrefix("bhrp2") }
    var body: some View {
        Page {
            if scanning {
                Title("Scan"); Camera(onText: read).aspectRatio(1, contentMode: .fit)
                if part > 0 { Soft("Hold still: \(part)%") }; Problem(problem); Press("Type it instead", .quiet) { scanning = false }
            } else {
                Head(isPrivate ? "Send privately" : "Send", isPrivate ? "private" : "send")
                Field(isPrivate ? "Private address" : "To", $to, lines: 2); Press("Scan a code", .quiet) { problem = nil; scanner = CodeScanner(wallet: model.wallet); scanning = true }
                if let n = privateCheckNumber(address: to) { Small("Check number: \(n). Compare it with the one on the receiver's screen, by phone or in person. If they differ, someone changed the address.") }
                Amount(value: $amount, hint: model.shown.view.map { "You have \(money(isPrivate ? $0.balance.private : $0.balance.available))" })
                Press("Everything", .quiet) { let p = isPrivate; model.run({ try p ? $0.maxPrivate() : $0.maxSendable() }) { r in switch r { case .success(let v): amount = formatAmount(micro: v); case .failure(let e): problem = words(e) } } }
                Field("Note for yourself", $note, hint: "Stays on this phone.")
                if !isPrivate, to.count > 20, let sum = try? parseAmount(text: amount) { Banknote(amount: money(sum), seed: to.trimmingCharacters(in: .whitespacesAndNewlines)) }
                Problem(problem)
                Buttons { Press("Review", .primary, go: review) }
            }
        }.onAppear { if let r = request, to.isEmpty { fill(r) } }
    }
    private func fill(_ r: MoneyRequest) { to = r.to; if let a = r.amount { amount = formatAmount(micro: a) }; note = r.note ?? note }
    private func read(_ t: String) {
        guard let s = try? scanner?.read(text: t) else { return }
        switch s {
        case .pay(let r): fill(r); problem = nil; scanning = false
        case .part(let p): part = Int(p)
        case .offline: nav.back(); nav.open(.hand(nil))
        case .joint(let t): nav.back(); nav.open(.signJoint(t))
        case .island: nav.back(); nav.open(.islandTalk(nil, nil))
        case .other(let why): problem = why
        }
    }
    private func review() {
        let (t, a) = (to, amount)
        model.run({ (try $0.readRequest(text: t), try parseAmount(text: a)) }) { r in
            switch r {
            case .failure(let e): problem = words(e)
            case .success(let (q, sum)):
                if hidden && !q.private { problem = "This is a public address. To pay it from private money, make the amount public first."; return }
                let n = note.trimmingCharacters(in: .whitespaces).isEmpty ? nil : note
                nav.open(.confirm(Ask(what: .act(q.private ? .privateSend(to: q.to, amount: sum, note: n) : .send(to: q.to, amount: sum, note: n)), verb: "Send")))
            }
        }
    }
}

/// The wallet's own words about what is to be signed: all of them, whole, and
/// none of the app's.
struct Said: View {
    let s: Says
    var body: some View {
        ForEach(Array(s.lines.enumerated()), id: \.offset) { _, l in
            switch l.kind {
            case .address: Small(l.label); AddressText(l.value)
            case .number: Small(l.label); Plain(l.value)
            case .date: Fact(l.label, UInt64(l.value).map(date) ?? l.value)
            case .text, .amount: Fact(l.label, l.value)
            }
        }
        ForEach(Array(s.warnings.enumerated()), id: \.offset) { _, w in Problem(w) }
    }
}
/// After a restore: was it one of these?
private struct Before: View { let all: [EarlierPayment]
    var body: some View { if !all.isEmpty { Problem("Before this wallet was restored it already made a payment of this amount. Was it one of these?"); ForEach(all, id: \.id) { Fact(date($0.timeMs), $0.private ? "private, to whom is not known" : short($0.id)) } } } }

/// The one place where anything is signed: exact cost first, then a yes.
struct ConfirmView: View {
    let ask: Ask
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var p: PaymentPreview?; @State private var problem: String?; @State private var busy = false
    private var proof: Bool { if case .act(let a) = ask.what { switch a { case .privateSend, .privateOut, .privateCombine: return true; default: return false } }; return false }
    var body: some View {
        Page {
            if let d = p { Title(d.says.title); Said(s: d.says); Before(all: d.paidBefore); if proof { Small("This phone makes the proof when you confirm. Keep the app open until it is done.") } } else { Title("One moment") }
            Problem(problem)
            Buttons { Press(busy ? "One moment" : ask.verb, .primary) {
                guard let d = p?.draft else { return }; busy = true; problem = nil
                model.run({ try $0.confirm(draft: d) }) { r in busy = false; switch r { case .success(let x): model.refreshSoon(); nav.instead(x.otherSignsUntilMs != nil ? .handOver(x.id, nil) : .way(x.id, to: x.to ?? model.shown.view?.info.address ?? "", amount: x.amount)); case .failure(let e): problem = words(e); p = nil } }
            }.disabled(p == nil || busy) }
        }.onAppear { let a = ask.what; if p == nil { model.run({ w -> PaymentPreview in switch a { case .act(let x): return try w.prepare(action: x); case .safe(let x): return try w.prepareVault(a: x) } }) { r in switch r { case .success(let d): p = d; case .failure(let e): problem = words(e) } } } }
    }
}

struct ReceiveView: View {
    let hidden: Bool
    @EnvironmentObject var model: AppModel
    @State private var amount = ""; @State private var moving: MovingCode?; @State private var picture: QrCode?
    private let beat = Timer.publish(every: 0.125, on: .main, in: .common).autoconnect()
    var body: some View {
        if let i = model.shown.view?.info, let address = hidden ? i.privateAddress : i.address { Page {
            let text = hidden ? address : (try? model.wallet.writeRequest(r: MoneyRequest(to: address, private: false, amount: amount.isEmpty ? nil : try? parseAmount(text: amount), note: nil))) ?? address
            Head(hidden ? "Receive privately" : "Receive", hidden ? "private" : "receive")
            if hidden {
                // Too long for one picture: a moving one.
                Code(q: picture, about: "Moving code of your private address").onReceive(beat) { _ in if moving == nil { moving = try? MovingCode(text: address) }; picture = try? moving?.next() }
                if let n = privateCheckNumber(address: address) { Fact("Check number", n); Small("Tell it to the payer another way than the address, so nobody can swap the address unseen.") }
                Small("The picture moves because the address is long: it carries a key built to withstand quantum computers. The other person holds the camera still for a few seconds.")
            } else { Code(q: try? makeQr(text: text), about: "Code of your address"); HStack(spacing: 12) { AddressText(address); SealOf(address: address, size: 84) }; Amount(value: $amount, label: "Ask for an amount (optional)") }
            Buttons { ShareLink(item: text) { Text("Share").font(mona(16, 600)).padding(.horizontal, 22).frame(minHeight: 52).foregroundStyle(C.void).background(C.bone) }; Press("Copy address") { UIPasteboard.general.string = address }; if !hidden { Press("Copy payment link") { UIPasteboard.general.string = text } } }
            if model.wallet.networkIsOfficial() == false { Problem("This copy is NOT on the official BHRAM network. Coins you receive here are worth nothing there.") }
            Small("On the network \(model.wallet.networkNumber())")
            if !hidden { Small("Payments to this address are public. For a payment nobody else can see, use your private address.") }
        } }
    }
}

struct PrivateTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var into: Bool?; @State private var amount = ""; @State private var problem: String?
    var body: some View {
        if let v = model.shown.view { Page {
            if v.info.privateAddress == nil { Head("Shielded", "private"); Soft("This network has no shielded pool.") } else {
                Head("Shielded", "private", "Coins you move here can be paid without showing who paid, who was paid or how much.")
                if model.shown.network?.poolStopped == true { Problem("The private pool is stopped. Its two independent checks disagreed about a proof, so the network accepts no private payment for now, on any computer. Nothing you hold inside is spent. Public payments go on as always.") }
                Small("Shielded balance"); Sum(micro: v.balance.private)
                Buttons { Press("Send privately", .primary) { nav.open(.send(nil, hidden: true)) }.disabled(v.balance.private == 0); Press("Receive") { nav.open(.receive(hidden: true)) } }
                Section_("Move"); Buttons { Press("Make coins private") { into = true; problem = nil }; Press("Make public", .quiet) { into = false; problem = nil } }
                if let into {
                    Amount(value: $amount); Problem(problem)
                    Buttons { Press("Review", .primary) { do { let sum = try parseAmount(text: amount)
                        nav.open(.confirm(into ? Ask(what: .act(.privateIn(amount: sum)), verb: "Make private")
                            : Ask(what: .act(.privateOut(amount: sum, to: nil)), verb: "Make public"))) } catch { problem = words(error) } } }
                }
                Section_("What it hides")
                Term("Hidden", "Sender, receiver and amount of every payment inside.")
                Term("Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts.")
                Term("Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it.")
            }
        } }
    }
}
