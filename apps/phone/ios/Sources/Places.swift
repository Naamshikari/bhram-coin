import SwiftUI

private let day: UInt64 = 86_400_000

/// Every part of the app that has no tab of its own, in the desktop's order.
struct MoreTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private func row(_ sign: String, _ name: String, _ under: String, _ figure: String = "", bad: Bool = false, to: Over) -> some View { Row(title: name, under: under, figure: figure, bad: bad, sign: AnyView(Emblem(name: sign, size: 28))) { nav.open(to) } }
    var body: some View {
        if let v = model.shown.view { let s = model.shown, alarm = v.vaults.contains { $0.alarm }, saved = v.vaults.reduce(UInt64(0)) { $0 + $1.amount }; Page {
            Title("More")
            VStack(spacing: 0) {
                row("send", "Send", "To an address, a link or a code", to: .send(nil, hidden: false))
                row("receive", "Receive", "Your address and its code", to: .receive(hidden: false))
                row("history", "Ledger", "Every payment of this wallet", to: .ledger)
                row("zones", "Zones", "Smaller networks for one place or purpose", to: .zones)
                row("budgets", "Limits", "Let a program or a person pay for you, up to a limit", v.budgets.isEmpty ? "" : "\(v.budgets.count)", to: .limits)
            }
            VStack(spacing: 0) {
                row("safe", "Vault", alarm ? "Coins are leaving" : "Savings with a day to say no", saved > 0 ? money(saved) : "", bad: alarm, to: .vault)
                row("programs", "Contracts", "Coins that follow rules", v.contracts.isEmpty ? "" : "\(v.contracts.count)", to: .contracts)
                row("earn", "Staking", "Set coins aside for the network", v.balance.staked > 0 ? money(v.balance.staked) : "", to: .staking)
                row("node", "Nodes", s.node.map { $0.components(separatedBy: "://").last ?? $0 } ?? "None chosen", s.height.map { "\($0)" } ?? "", to: .nodes)
                row("settings", "Settings", v.info.backedUp ? "Code, backup, recovery" : "Your 24 words are not checked yet", bad: !v.info.backedUp, to: .settings)
            }
            Buttons { Press("Lock now") { model.lock() } }
        } }
    }
}

struct ZonesView: View { var body: some View { Page {
    Head("Zones", "zones", "Smaller networks for one place or purpose, protected by the main network's bonds. Coins move between them; no new ones are made.")
    Notice("This part does not reach the network from this build.")
    Section_("How they work")
    Term("Backed", "Every coin in a zone is locked on the main network. A zone can never hand out more than its reserve.")
    Term("Moving", "A coin is destroyed where it leaves and made where it arrives, with a certificate in between. If one side is slow the move waits; it is never lost or counted twice.")
    Term("The risk", "A zone opens only with at least seven different validators. If they all stop, coins there cannot move until enough return.")
} } }

// ---- limits ----

struct LimitsView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var making = false; @State private var to = ""; @State private var limit = ""; @State private var total = ""; @State private var ends = ""; @State private var only = ""; @State private var period = day; @State private var problem: String?
    var body: some View {
        if let v = model.shown.view { let me = v.info.address, given = v.budgets.filter { $0.from == me }, got = v.budgets.filter { $0.to == me }; Page {
            Head("Limits", "budgets", "Let an AI agent, another program or a person pay for you, up to a limit. The network enforces the limit, so a mistaken or stolen program cannot go past it.")
            if making { form } else { Buttons { Press("New limit", .primary) { making = true; problem = nil } } }
            Section_("Your limits"); if given.isEmpty { Soft("None yet.") }
            ForEach(given, id: \.note) { mine($0) }
            if !got.isEmpty { Section_("You may take"); ForEach(got, id: \.note) { b in Row(title: "From \(short(b.from))", under: b.availableNow > 0 ? "Available now" : "Next in \(until(b.nextPeriodMs))", figure: money(b.availableNow), sign: AnyView(SmallSeal(address: b.from)), go: b.availableNow > 0 ? {
                nav.open(.confirm(Ask(what: .act(.drawBudget(note: b.note, amount: b.availableNow, to: nil)), verb: "Take"))) } : nil) } }
            Section_("A limit for you"); Watch(label: "Address of the giver", hint: "Limits they set for you then appear here.")
            VStack(alignment: .leading, spacing: 8) {
                Section_("What a program can do")
                Term("It needs", "Its own BHRAM wallet, and your address to find the limit. Never give it your words or code.")
                Term("It can", "Pay up to the limit in each period, without asking you first. Unless you name who it may pay, it can pay anyone, itself included.")
                Term("It cannot", "Spend more, reach the rest of your balance, or keep going after you stop it. What it has already paid does not come back.")
            }
        } }
    }
    @ViewBuilder private func mine(_ b: BudgetView) -> some View {
        let ended = b.expiresAtMs.map { $0 <= nowMs() } ?? false, verb = ended ? "Take back" : "Stop"
        Row(title: short(b.to), under: ended ? "Ended. Take back what is left." : "\(money(b.availableNow)) of \(money(b.limit)) left, renews every \(span(b.periodMs))\(b.expiresAtMs.map { ", until " + date($0) } ?? "")", figure: money(b.left), sign: AnyView(SmallSeal(address: b.to)), go: b.revocable || ended ? {
            nav.open(.confirm(Ask(what: .act(.takeBack(note: b.note)), verb: verb))) } : nil)
        Meter(part: ended || b.limit == 0 ? 0 : Double(b.availableNow) / Double(b.limit))
    }
    @ViewBuilder private var form: some View {
        Section_("New limit"); Field("The program's address", $to, hint: "The program has its own BHRAM wallet. Your keys stay with you.", lines: 2)
        Amount(value: $limit, label: "May spend"); Choice("Renews", [(day, "Every day"), (day * 7, "Every week"), (day * 30, "Every 30 days")], $period)
        Amount(value: $total, label: "Set aside in all"); Field("Ends after days", $ends, hint: "Leave empty for no end.", keys: .numberPad)
        Field("May only pay", $only, hint: "Leave empty for anyone. To restrict it, enter one or more addresses with spaces between them.", lines: 2); Problem(problem)
        Buttons { Press("Review", .primary, go: review); Press("Close", .quiet) { making = false } }
    }
    private func review() {
        let (t, l, s, e, o, p) = (to, limit, total, ends, only, period)
        model.run({ w -> (Budget, UInt64) in
            let q = try w.readRequest(text: t); if q.private { throw Told("A limit needs a public address.") }
            let payees = try o.split { $0.isWhitespace || $0 == "," }.map { try w.readRequest(text: String($0)).to }
            var last: UInt64?; if !e.isEmpty { guard let d = UInt64(e), (1...3650).contains(d) else { throw Told("Choose 1 to 3650 days.") }; last = nowMs() + d * day }
            let (share, all) = (try parseAmount(text: l), try parseAmount(text: s)); if share > all { throw Told("The limit is larger than what you set aside.") }
            return (Budget(to: q.to, limit: share, periodMs: p, revocable: true, expiresAtMs: last, payees: payees), all)
        }) { r in
            switch r {
            case .failure(let e): problem = words(e)
            case .success(let (b, all)): problem = nil
                nav.open(.confirm(Ask(what: .act(.setBudget(budget: b, amount: all)), verb: "Set limit")))
            }
        }
    }
}
/// This wallet looks at one more address: what it set aside for this one.
struct Watch: View {
    let label: String, hint: String
    @EnvironmentObject var model: AppModel; @State private var address = ""; @State private var problem: String?; @State private var news: String?
    var body: some View {
        Field(label, $address, hint: hint, lines: 2); Problem(problem); if let news { Small(news) }
        Press("Look for it") { let a = address.trimmingCharacters(in: .whitespacesAndNewlines); model.run({ try $0.watch(address: a) }) { r in switch r { case .success: address = ""; problem = nil; news = "This wallet now looks at that address too."; model.refreshSoon(); case .failure(let e): problem = words(e) } } }.disabled(address.isEmpty)
    }
}

// ---- the vault ----

/// Above every page, until the coins are gone or stopped.
struct VaultAlarm: View {
    let all: [VaultItem], open: () -> Void
    var body: some View {
        if let v = all.filter(\.alarm).min(by: { ($0.leaving?.readyMs ?? 0) < ($1.leaving?.readyMs ?? 0) }), let t = vaultAlarm(v: v) { Loud { Problem(t); Press("Open the vault", .primary, go: open) } }
    }
}

struct VaultView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private enum Form { case start, putIn, take, both, rescue }
    @State private var at: String?; @State private var form: Form?; @State private var rules: Bool?; @State private var amount = ""; @State private var who = ""; @State private var sure = false; @State private var problem: String?
    private func move(_ verb: String, _ a: VaultAct) { nav.open(.confirm(Ask(what: .safe(a), verb: verb))) }
    private func start(_ f: Form) { form = f; amount = ""; who = ""; sure = false; problem = nil }
    var body: some View {
        if let v = model.shown.view { let s = v.vaults.first { $0.vault == at } ?? v.vaults.first; Page {
            Head("Vault", "safe", "For savings. They leave only after 24 hours, and until then you can say no, even if a thief has this phone.")
            if v.vaults.count > 1 { ForEach(v.vaults, id: \.vault) { x in Row(title: "\(money(x.amount)) BHRAM\(x.isOwner ? "" : ", as recovery")", under: x.leaving != nil ? "Leaving" : x.stage == .quiet ? "At rest" : x.stage == .closed ? "Closed" : "In dispute", figure: x.vault == s?.vault ? "Open" : "", bad: x.alarm) { at = x.vault; form = nil } } }
            Door(v: s).frame(maxWidth: .infinity)
            Small("In the vault"); Sum(micro: s?.amount ?? 0)
            if let s { about(s, v.balance.available == 0); buttons(s) }
            if let form { filling(form, s) }
            if rules == false && v.vaults.isEmpty { Soft("The vault is a contract, and it is not on this network yet. One person publishes it once, for everyone."); Press("Publish the vault") { move("Publish", .rules) } }
            else if form == nil && (rules == true || !v.vaults.isEmpty) && !v.vaults.contains(where: { $0.isOwner && $0.stage != .closed }) { Press("Fill a new vault", .primary) { start(.start) } }
            Press("Sign with this key", .quiet) { nav.open(.signJoint(nil)) }
            VStack(alignment: .leading, spacing: 8) {
                Section_("How it protects you")
                Term("Two keys", "This wallet and a recovery wallet that you keep somewhere else. No single key can take everything at once.")
                Term("The wait", "It helps only if you look: once a day here, once a week for the recovery key. BHRAM warns you on both whenever coins are leaving, and while the app is closed only if you allow it under Settings, and then often late.")
                Term("Main wallet lost", "The recovery wallet fetches everything. That takes 7 days, so that you can say no if it was not you.")
                Term("One key stolen", "Say no. After that only both keys together move the coins, so the thief gets nothing. If you have both, move them to a new vault.")
                Term("What it cannot do", "If both keys are stolen, or both are lost, nothing helps. Nor if one is lost and the other stolen.")
            }
        }.task(id: model.shown.height == nil) { model.run({ try $0.vaultRules() }) { r in if case .success(let yes) = r { rules = yes } } } }
    }
    @ViewBuilder private func about(_ s: VaultItem, _ poor: Bool) -> some View {
        Small((s.isOwner ? "Recovery wallet \(short(s.recovery))" : "You hold the recovery key. The owner is \(short(s.owner))") + (s.inherited.map { ". Through the wallet \(short($0)) that you recovered" } ?? ""))
        if s.stage != .closed && poor { Problem("This wallet has no BHRAM to spend, so it could not pay the small fee for saying no. Send it a little.") }
        if s.recoveryEmpty { Problem("The recovery wallet has no coins for a fee, so it can neither say no nor fetch.") }
        if let t = vaultAlarm(v: s) { if s.alarm { Problem(t) } else { Plain(t) } }
        if let l = s.leaving {
            if !(s.stage == .recovery && s.isOwner) { Small("They go to"); AddressText(l.to) }
            Small("\(date(l.readyMs)). \(l.askedHere ? "Asked for on this phone" : "Not asked for on this phone")")
        }
        if s.stage == .dispute { Plain("The two keys disagree. The coins are safe, but only both keys together can move them.") }
        if s.stage == .closed { Soft("The network knows this vault no more: it has paid everything out.") }
    }
    private func buttons(_ s: VaultItem) -> some View { VStack(alignment: .leading, spacing: 10) { ForEach(s.can, id: \.self) { button($0, s) } }.padding(.top, 10) }
    @ViewBuilder private func button(_ m: VaultMove, _ s: VaultItem) -> some View {
        switch m {
        case .takeBack: Press(s.leaving?.askedHere == true ? "Keep them in" : "No, keep them in", .primary) { move("Keep them in", .takeBack(vault: s.vault)) }
        case .refuseFetch: Press("No, this was not me", .primary) { move("Say no", .refuseFetch(vault: s.vault)) }
        case .refuse: Press("No, this was not the owner", .primary) { move("Say no", .refuse(vault: s.vault)) }
        case .finish: Press(s.leaving?.toMe == true ? "Take them now" : "Let them go") { move("Let them go", .finish(vault: s.vault)) }
        case .putIn: Press("Put coins in") { start(.putIn) }
        case .ask: Press("Take coins out") { start(.take) }
        case .fetch: Press("I lost my main wallet") { move("Fetch everything", .fetch(vault: s.vault)) }
        case .agree: Press("Move with both keys", .quiet) { start(.both) }
        case .feed: Press("Send it a few coins", .primary) { move("Send", .feed(vault: s.vault)) }
        case .rescue: Press("Send everything to the recovery wallet", .quiet) { start(.rescue) }
        }
    }
    @ViewBuilder private func filling(_ f: Form, _ s: VaultItem?) -> some View {
        switch f {
        case .start:
            Section_("Fill a new vault"); Soft("The coins stay yours. From now on they leave only after a day, and you can say no until then. Keep the recovery words away from this phone, and put a little BHRAM into the recovery wallet too: without it that wallet cannot pay the small fee for saying no.")
            Amount(value: $amount); Field("Recovery address", $who, hint: "A second wallet with its own 24 words, kept somewhere else. It cannot be changed later.", lines: 2)
        case .putIn: Section_("Put coins in"); Soft("They join the coins in the vault."); Amount(value: $amount)
        case .take: Section_("Take coins out"); Soft("They arrive after 24 hours. You can say no at any time before."); Amount(value: $amount); Field("To", $who, hint: "Leave empty for your own balance.", lines: 2)
        case .both: Section_("Move with both keys"); Soft("One key alone cannot do this. It is the way to a new vault, and out of a dispute. The other wallet of this vault has to sign as well, on its own device, within 24 hours."); Field("To", $who, hint: "Everything in the vault goes there after 24 hours.", lines: 2)
        case .rescue: Section_("Do you still have the recovery wallet, and only you?"); Soft("If its words were stolen or lost, do not do this: the coins would be gone. Say no instead."); AddressText(s?.recovery ?? ""); Tick("I can open that wallet, and nobody else can.", $sure)
        }
        Problem(problem)
        Buttons { Press("Review", .primary) { review(f, s) }.disabled(f == .rescue && !sure); Press("Close", .quiet) { form = nil } }
    }
    private func review(_ f: Form, _ s: VaultItem?) {
        let (a, w) = (amount, who.trimmingCharacters(in: .whitespacesAndNewlines)), id = s?.vault ?? ""
        model.run({ p -> Ask in
            func sum() throws -> UInt64 { try parseAmount(text: a) }
            func to() throws -> String { let q = try p.readRequest(text: w); if q.private { throw Told("A vault needs a public address.") }; return q.to }
            switch f {
            case .start: let r = try to(); return Ask(what: .safe(.start(amount: try sum(), recovery: r)), verb: "Put in")
            case .putIn: return Ask(what: .safe(.putIn(vault: id, amount: try sum())), verb: "Put in")
            case .take: let r = try w.isEmpty ? nil : to(); return Ask(what: .safe(.ask(vault: id, amount: try sum(), to: r)), verb: "Start the day")
            case .both: let r = try to(); return Ask(what: .safe(.agree(vault: id, to: r)), verb: "Sign")
            case .rescue: return Ask(what: .safe(.rescue(vault: id)), verb: "Send everything")
            }
        }) { r in switch r { case .success(let q): problem = nil; nav.open(.confirm(q)); case .failure(let e): problem = words(e) } }
    }
}
/// The round door. While coins are leaving, the red ring shows how much of
/// the wait is left.
private struct Door: View {
    let v: VaultItem?
    private var part: Double { guard let l = v?.leaving else { return 0 }; let whole = v?.stage == .recovery ? 7 * day : day; return Double(l.leftMs) / Double(max(whole, l.leftMs)) }
    var body: some View { ZStack {
        Medal(name: "safe", size: 168)
        if v?.leaving != nil { Circle().stroke(C.strong, lineWidth: 3).frame(width: 186, height: 186); Circle().trim(from: 0, to: part).stroke(C.red, lineWidth: 3).rotationEffect(.degrees(-90)).frame(width: 186, height: 186) }
    }.frame(height: 194).accessibilityHidden(true) }
}

// ---- staking ----

struct StakingView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var asking = false; @State private var amount = ""; @State private var problem: String?
    var body: some View {
        if let v = model.shown.view { let n = model.shown.network, own = v.positions.filter { $0.of == nil }; Page {
            Head("Staking", "earn", "Set coins aside. A fifth of each round's new coins is shared among stakers whose computers can prove they hold the network's history.")
            Small("Staked"); Sum(micro: v.balance.staked)
            Notice("A phone cannot do that part: it keeps no history. Coins staked here earn only while a node on your own computer runs with this wallet.")
            if asking { Amount(value: $amount, hint: "You have \(money(v.balance.available))"); Problem(problem)
                Buttons { Press("Review", .primary) { do { nav.open(.confirm(Ask(what: .act(.stake(amount: try parseAmount(text: amount))), verb: "Stake"))) } catch { problem = words(error) } }; Press("Close", .quiet) { asking = false } }
            } else { Buttons { Press("Stake", .primary) { asking = true; problem = nil } } }
            if !own.isEmpty { Section_("Yours"); ForEach(own, id: \.id) { one($0) } }
            VStack(alignment: .leading, spacing: 8) {
                Section_("The present round"); Fact("Ends", n?.roundEndsMs.map(date) ?? "unknown"); Fact("Staked by everyone", n?.staked.map(money) ?? "unknown")
                Section_("Run a validator"); Soft("Validators approve payments. It pays more, needs a computer that is always on, and puts a bond at risk."); Press("Learn more") { nav.open(.validator) }
            }
        } }
    }
    @ViewBuilder private func one(_ p: StakePosition) -> some View {
        let ready = p.readyMs.map { $0 <= nowMs() } ?? false
        switch p.kind {
        case "stake": Row(title: "Staked", under: "Touch to unstake", figure: money(p.amount), sign: AnyView(Emblem(name: "earn"))) { nav.open(.confirm(Ask(what: .act(.unstake(position: p.id)), verb: "Unstake"))) }
        case "bond": Row(title: "Validator bond", under: "Touch to see what it does", figure: money(p.amount), sign: AnyView(Emblem(name: "validator"))) { nav.open(.validator) }
        default: Row(title: "Coming back", under: ready ? "Ready. Touch to take it" : p.readyMs.map { "Ready " + date($0) } ?? "Waiting", figure: money(p.amount), sign: AnyView(Emblem(name: "earn")), go: ready ? { nav.open(.confirm(Ask(what: .act(.withdraw(position: p.id)), verb: "Return"))) } : nil)
        }
    }
}

/// Why a phone is none, what it means, and the one thing a phone can do.
struct ValidatorPage: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private var bond: UInt64 { (model.shown.view?.positions ?? []).filter { $0.of == nil && $0.kind == "bond" }.reduce(UInt64(0)) { $0 + $1.amount } }
    var body: some View { Page {
        Head("Run a validator", "validator", "Validators take turns proposing blocks and approve every payment together.")
        Notice("A phone cannot be one. It sleeps, changes networks and keeps no copy of the chain, and a validator that is off helps to stop everybody's payments. Set it up in BHRAM on a computer, under Staking, with the same 24 words.")
        if bond > 0 {
            Plain("You have a bond of \(money(bond)) BHRAM. The computer that holds its voting key votes for it; this phone never does.")
            Buttons { Press("Stop validating") { nav.open(.confirm(Ask(what: .act(.unbond(amount: bond)), verb: "Stop"))) } }
            Small("This works from here too, for example if that computer is lost.")
        }
        Term("The bond", "You lock coins as a promise to follow the rules. You cannot spend them while you validate, and they come back only after a waiting time.")
        Term("The risk", "If your validator approves two different versions of the same block, the network destroys the bond. This happens by accident when the same wallet runs on two computers. The rest of your balance is never touched.")
        Term("Being online", "The computer must stay on, awake and connected. While it is off you earn nothing, and if a third of all validators are off, nobody's payments are approved.")
        Term("The reward", "Validators share 80% of each round's new coins and 40% of fees, by how many approvals they signed.")
        Term("Emergency lock", "If signatures can be forged, validators can lock the network, so that only backup keys move money. They vote for it on their computers. This phone warns you as soon as your node hears of it.")
    } }
}

// ---- nodes ----

struct NodesView: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    private enum Path { case normal, tor, proxy }
    @State private var way = Path.normal; @State private var proxy = ""; @State private var onion = ""; @State private var openly = false
    @State private var to = ""; @State private var problem: String?; @State private var busy = false
    var body: some View {
        let s = model.shown, n = s.network
        Page {
            Head("Nodes", "node", "BHRAM has no central server. This phone asks one computer about the network and checks every block and every coin itself: a node can stay silent, it cannot lie to you about your money.")
            if let n { Plain(n.message ?? "Your node does not answer.") }
            Fact("Newest checked block", s.height.map { "\($0)" } ?? "none yet"); if let n, n.peers > 0 { Fact("Computers it is connected to", "\(n.peers)") }
            Section_("Connection"); Choice("How this phone reaches the node", [(Path.normal, "Normal"), (.tor, "Tor"), (.proxy, "Own proxy")], $way)
            if way == .tor { byTor(s) } else { normal(s) }
            own
            VStack(alignment: .leading, spacing: 8) {
                Section_("The whole network")
                Plain(official == true ? "This is the official BHRAM network." : official == false ? "This is NOT the official BHRAM network." : "There is no official network yet. Compare the number with a source you trust.")
                Small("Number of this network"); Plain(model.wallet.networkNumber()); Small("It is made from the network's first block. A name says nothing: anybody can start a network and call it BHRAM.")
                if let n { Fact("Validators", n.validators == 0 ? "unknown" : "\(n.validators), more than two thirds approve each block"); Fact("Coins in existence", n.issued.map { i in money(i) + (n.cap.map { " of " + money($0) } ?? "") } ?? "unknown"); Fact("Destroyed with fees", n.burned.map(money) ?? "unknown") }
                Small("The figures about the whole network are the node's word. Your own coins are proven.")
            }
        }.onAppear { if to.isEmpty { to = s.node ?? "" }; if onion.isEmpty, let o = home.onion { onion = o; way = .tor } else if proxy.isEmpty, let p = Home.proxy { proxy = p; way = .proxy } }
    }
    private var official: Bool? { model.wallet.networkIsOfficial() }
    @ViewBuilder private func byTor(_ s: AppState) -> some View {
        Field("Onion address of the node", $onion, hint: "56 letters and digits and .onion. A node shows its own under Nodes, once it lets others in by Tor.", lines: 2)
        switch s.route { case .connecting(let p, _): Plain("Connecting to Tor: \(p)%"); case .failed(let why): Problem(why); case .ready: Plain("Connected through Tor."); case .direct: EmptyView() }
        Problem(problem ?? (s.route == .ready ? s.trouble : nil))
        Press(busy ? "One moment" : "Use Tor", .primary) { busy = true; let o = onion.trimmingCharacters(in: .whitespacesAndNewlines); model.useTor(Home.torDir, o) { r in busy = false; switch r { case .success: home.onion = o; problem = nil; case .failure(let e): problem = words(e) } } }.disabled(busy || !canUseTor())
        Small(canUseTor() ? "Tor is part of BHRAM. The node does not see your internet address, and your internet provider sees Tor but not BHRAM. Someone who watches both ends can match them by time. Each payment takes a way of its own. If Tor fails, nothing is sent any other way." : "This build cannot reach Tor.")
    }
    @ViewBuilder private func normal(_ s: AppState) -> some View {
        if way == .proxy { Field("Proxy address", $proxy, hint: "A SOCKS5 proxy, such as 127.0.0.1:1080 of another app on this phone. If it stops, BHRAM stops too and never connects around it.", keys: .URL) }
        Field("Address of the node", $to, hint: "https://, or http:// for a computer in your home", keys: .URL)
        if home.onion != nil { if way == .normal { Problem("Without Tor the node and your internet provider see your internet address again.") }; Tick("Also send openly what was given to Tor and is not final yet", $openly) }
        Problem(problem ?? s.trouble)
        Press(busy ? "One moment" : "Use this node", .primary) { busy = true; model.useNode(Home.torDir, to, openly: openly, proxy: way == .proxy ? proxy : nil) { r in busy = false; switch r { case .success(let (a, p)): to = a; proxy = p ?? proxy; problem = nil; UserDefaults.standard.set(a, forKey: "node"); Home.proxy = p; home.onion = nil; case .failure(let e): problem = words(e) } } }.disabled(busy)
        Small(way == .proxy ? "The node learns your address and when you pay. What it learns of your internet address, and what your internet provider sees, depends on the proxy." : "The node learns your address and your internet address, and when you pay. Best is a node of your own.")
    }
    @ViewBuilder private var own: some View {
        Term("A node of your own", "It runs in BHRAM on a computer. A phone runs none: the system stops programs in the background, and the whole chain does not belong on a phone. Which computers it talks to is set there too.")
        if let i = home.invitation { Section_("Invite someone"); Small("With this invitation their BHRAM joins this network and finds the computer that yours came from. It says nothing about your wallet."); Press("Copy invitation") { UIPasteboard.general.string = i } }
    }
}
/// The emergency lock: from its time on only backup keys count.
struct LockAlarm: View { let n: NetworkView?
    var body: some View { if let n, n.lockAsked { Loud { Problem(n.locksAtMs.map { "Your node says the network locks on \(date($0)), because signatures can be forged. From then on only backup keys move money. Settle offline cash before then, or it is lost." } ?? "Your node says validators are voting for the emergency lock. Settle the offline cash you received now, in case it comes.") } } } }

// ---- small parts ----

/// The strip above every page that must not be overlooked.
struct Loud<Inside: View>: View { @ViewBuilder let inside: Inside
    var body: some View { VStack(alignment: .leading, spacing: 8) { inside }.padding(.horizontal, 20).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(C.field) } }
struct Notice: View { let t: String; init(_ t: String) { self.t = t }
    var body: some View { Text(t).font(mona(15, 400, 100, .callout)).foregroundStyle(C.soft).lineSpacing(2).padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading).background(C.field) } }
/// An address in groups of four, so that it can be compared.
struct AddressText: View { let a: String; init(_ a: String) { self.a = a }
    private var groups: String { var out = ""; for (i, c) in a.enumerated() { if i > 0, i % 4 == 0 { out.append(" ") }; out.append(c) }; return out }
    var body: some View { Text(groups).font(mona(16, 500)).foregroundStyle(C.bone).lineSpacing(4).fixedSize(horizontal: false, vertical: true).accessibilityLabel(a) } }
struct Choice<T: Hashable>: View {
    let label: String, all: [(T, String)]; @Binding var value: T
    init(_ label: String, _ all: [(T, String)], _ value: Binding<T>) { self.label = label; self.all = all; _value = value }
    var body: some View { VStack(alignment: .leading, spacing: 0) {
        Text(label).font(mona(14, 500, 100, .footnote)).foregroundStyle(C.soft)
        ForEach(all.indices, id: \.self) { i in let (v, t) = all[i]; Button { value = v } label: { HStack(spacing: 12) { ZStack { Circle().stroke(v == value ? C.gold : C.strong, lineWidth: 1.5); if v == value { Circle().fill(C.gold).padding(5) } }.frame(width: 18, height: 18); Text(t).font(mona(16)).foregroundStyle(v == value ? C.bone : C.soft); Spacer(minLength: 0) }.frame(minHeight: 44).contentShape(Rectangle()) }.buttonStyle(.plain).accessibilityAddTraits(v == value ? .isSelected : []) }
    }.padding(.vertical, 6) }
}
struct Tick: View { let t: String; @Binding var on: Bool; init(_ t: String, _ on: Binding<Bool>) { self.t = t; _on = on }
    var body: some View { Button { on.toggle() } label: { HStack(spacing: 12) { ZStack { Rectangle().stroke(on ? C.gold : C.strong, lineWidth: 1.5); if on { Rectangle().fill(C.gold).padding(5) } }.frame(width: 20, height: 20); Text(t).font(mona(15, 400, 100, .callout)).foregroundStyle(C.bone).multilineTextAlignment(.leading) }.frame(minHeight: 48).contentShape(Rectangle()) }.buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : []) } }
