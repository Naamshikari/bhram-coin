import SwiftUI

/// A page above the tabs.
enum Over: Hashable {
    case send(MoneyRequest?, hidden: Bool), receive(hidden: Bool), entry(String), confirm(Ask), hand(UInt64?)
    case budgets, backup, node, code, history, recovery, about
}
/// Something to be signed, with what the person should know before.
struct Ask: Hashable {
    let title: String, action: WalletAction; var facts: [[String]] = []; var note: String?; let verb: String
}
final class Nav: ObservableObject {
    @Published var path: [Over] = []
    @Published var said: String?
    func open(_ o: Over) { path.append(o) }
    func back() { if !path.isEmpty { path.removeLast() } }
    /// Back to the tabs with one line of news.
    func done(_ t: String? = nil) { path = []; said = t }
}

struct WalletView: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    @StateObject private var nav = Nav()
    var body: some View {
        NavigationStack(path: $nav.path) {
            TabView {
                MoneyTab().tabItem { Label("Money", systemImage: "circle.circle") }
                PrivateTab().tabItem { Label("Private", systemImage: "circle.fill") }
                OfflineTab().tabItem { Label("Offline", systemImage: "circle.lefthalf.filled") }
                MoreTab().tabItem { Label("More", systemImage: "ellipsis") }
            }
            .tint(C.bone).toolbarBackground(C.void, for: .tabBar)
            .navigationDestination(for: Over.self) { o in
                Group {
                    switch o {
                    case .send(let r, let hidden): SendView(request: r, hidden: hidden)
                    case .receive(let hidden): ReceiveView(hidden: hidden)
                    case .entry(let id): EntryView(id: id)
                    case .confirm(let a): ConfirmView(ask: a)
                    case .hand(let amount): HandView(amount: amount).navigationBarBackButtonHidden()
                    case .budgets: BudgetsView(); case .backup: BackupView(); case .node: NodeView(); case .code: CodeView(); case .history: HistoryView(); case .recovery: RecoveryPage(); case .about: AboutView()
                    }
                }.toolbarBackground(C.void, for: .navigationBar)
            }
        }
        .tint(C.bone).environmentObject(nav)
        .safeAreaInset(edge: .top, spacing: 0) { Alarm(t: model.shown.view?.info.takenOver) { nav.path = [.confirm(Ask(title: "Stop the recovery", action: .cancelRecovery, note: "The recovery ends at once. Whoever started it has your 24 words and can start again, so move your coins to a new wallet afterwards.", verb: "Stop it now"))] } }
        .overlay(alignment: .bottom) { if let t = nav.said { Plain(t).padding(20).frame(maxWidth: .infinity, alignment: .leading).background(C.field).padding(.bottom, 50).task(id: t) { try? await Task.sleep(for: .seconds(5)); nav.said = nil } } }
        .simultaneousGesture(TapGesture().onEnded { model.touch() })
        .onChange(of: home.link, initial: true) { _, l in
            guard let l else { return }; home.link = nil
            model.run({ try $0.readRequest(text: l) }) { r in switch r { case .success(let q): nav.path = [.send(q, hidden: false)]; case .failure(let e): nav.said = words(e) } }
        }
    }
}

func lineUnder(_ l: PaymentLine) -> String {
    let s = l.state == .pending ? "Pending" : l.state == .refused ? "Refused. Nothing left your wallet." : date(l.timeMs)
    return s + (l.with.map { ", " + short($0) } ?? "")
}
struct Lines: View { let lines: [PaymentLine]; @EnvironmentObject var nav: Nav
    var body: some View { VStack(spacing: 0) { ForEach(lines, id: \.id) { l in Row(title: l.title, under: lineUnder(l), figure: grouped(l.amount), bad: l.state == .refused) { nav.open(.entry(l.id)) } } } } }

struct MoneyTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    var body: some View {
        if let v = model.shown.view { let b = v.balance; Page {
            Small("You have"); Sum(micro: b.available)
            if b.pending > 0 { Small("\(money(b.pending)) more is in payments that are not final yet") }
            let staked = b.staked + b.bonded + b.unbonding
            let rest = [b.private > 0 ? "\(money(b.private)) private" : nil, staked > 0 ? "\(money(staked)) staked" : nil, b.locked > 0 ? "\(money(b.locked)) in budgets and locks" : nil].compactMap { $0 }
            if !rest.isEmpty { Small("Besides that: " + rest.joined(separator: ", ")) }
            Problem(model.shown.trouble)
            if !v.info.backedUp { Row(title: "Your 24 words are not checked yet", under: "Without them a lost phone is lost money") { nav.open(.backup) } }
            Buttons { Press("Send", .primary) { nav.open(.send(nil, hidden: false)) }; Press("Receive") { nav.open(.receive(hidden: false)) } }
            Section_("Payments")
            if v.lines.isEmpty { Soft("Nothing yet. Receive coins, or take some from the network under More.") }
            Lines(lines: Array(v.lines.prefix(8)))
            if v.lines.count > 8 { Press("All payments", .quiet) { nav.open(.history) } }
        } }
    }
}
struct HistoryView: View { @EnvironmentObject var model: AppModel; var body: some View { Page { Title("Payments"); Lines(lines: model.shown.view?.lines ?? []) } } }
struct EntryView: View {
    let id: String
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    var body: some View {
        if let l = model.shown.view?.lines.first(where: { $0.id == id }) { Page {
            Title(l.title); if !l.amount.isEmpty { Plain("\(grouped(l.amount)) BHRAM") }
            Fact("State", word(l.state)); Fact(l.state == .final ? "Final since" : "Made", date(l.timeMs))
            if let w = l.with { Fact("With", short(w)) }; if let f = l.fee { Fact("Fee", money(f)) }; if let h = l.height { Fact("Block", "\(h)") }
            Fact("Number", short(l.id))
            if l.state == .pending {
                Soft("The same payment is sent again and again until the network decides. It can never be paid twice.")
                if let t = l.nodeSaid { Small("The node said: \(t)") }
                Press("Cancel it") { nav.open(.confirm(Ask(title: "Cancel this payment", action: .cancel(payment: l.id), note: "The same coins are sent back to yourself. Only one of the two can become final, so it may be too late.", verb: "Cancel payment"))) }
            }
            if let w = l.with { Press("Copy address") { UIPasteboard.general.string = w } }
        } }
    }
}

struct SendView: View {
    let request: MoneyRequest?, hidden: Bool
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var to = "", amount = "", note = ""; @State private var scanning = false; @State private var problem: String?; @State private var part = 0
    @State private var scanner: CodeScanner?
    private var isPrivate: Bool { hidden || to.trimmingCharacters(in: .whitespaces).hasPrefix("bhrp1") }
    var body: some View {
        Page {
            if scanning {
                Title("Scan"); Camera(onText: read).aspectRatio(1, contentMode: .fit)
                if part > 0 { Soft("Hold still: \(part)%") }; Problem(problem); Press("Type it instead", .quiet) { scanning = false }
            } else {
                Title(isPrivate ? "Send privately" : "Send")
                Field(isPrivate ? "Private address" : "To", $to, lines: 2); Press("Scan a code", .quiet) { problem = nil; scanner = CodeScanner(wallet: model.wallet); scanning = true }
                Amount(value: $amount, hint: model.shown.view.map { "You have \(money(isPrivate ? $0.balance.private : $0.balance.available))" })
                Press("Everything", .quiet) { let p = isPrivate; model.run({ try p ? $0.maxPrivate() : $0.maxSendable() }) { r in switch r { case .success(let v): amount = formatAmount(micro: v); case .failure(let e): problem = words(e) } } }
                Field("Note for yourself", $note, hint: "Stays on this phone."); Problem(problem)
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
                nav.open(.confirm(Ask(title: q.private ? "Send privately" : "Send", action: q.private ? .privateSend(to: q.to, amount: sum, note: n) : .send(to: q.to, amount: sum, note: n), facts: [["To", short(q.to)]],
                    note: q.private ? "This phone makes the proof when you confirm. Keep the app open until it is done." : nil, verb: "Send")))
            }
        }
    }
}

/// The one place where anything is signed: exact cost first, then a yes.
struct ConfirmView: View {
    let ask: Ask
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var p: PaymentPreview?; @State private var problem: String?; @State private var busy = false
    var body: some View {
        Page {
            Title(ask.title)
            if let d = p {
                if d.amount > 0 { Sum(micro: d.amount, size: 44) }
                ForEach(ask.facts, id: \.self) { Fact($0[0], $0[1]) }
                Fact("Network fee", money(d.fee)); if d.total > 0 { Fact("Leaves your balance", money(d.total)) }; if d.receives > 0 { Fact("You receive", money(d.receives)) }
                if d.sameAsPending != nil { Problem("You already have an unfinished payment of the same amount to the same place. This would pay a second time.") }
                if let n = ask.note { Soft(n) }
            }
            Problem(problem)
            Buttons { Press(busy ? "One moment" : ask.verb, .primary) {
                guard let d = p?.draft else { return }; busy = true; problem = nil
                model.run({ try $0.confirm(draft: d) }) { r in busy = false; switch r { case .success: model.refreshSoon(); nav.done("Sent. It is final in a moment."); case .failure(let e): problem = words(e); p = nil } }
            }.disabled(p == nil || busy) }
        }.onAppear { let a = ask.action; if p == nil { model.run({ try $0.prepare(action: a) }) { r in switch r { case .success(let d): p = d; case .failure(let e): problem = words(e) } } } }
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
            Title(hidden ? "Receive privately" : "Receive")
            if hidden {
                // Too long for one picture: a moving one.
                Code(q: picture, about: "Moving code of your private address").onReceive(beat) { _ in if moving == nil { moving = try? MovingCode(text: address) }; picture = try? moving?.next() }
                Small("The picture moves because the address is long: it carries a key built to withstand quantum computers. The other person holds the camera still for a few seconds.")
            } else { Code(q: try? makeQr(text: text), about: "Code of your address"); Plain(address); Amount(value: $amount, label: "Ask for an amount") }
            Buttons { ShareLink(item: text) { Text("Share").font(mona(16, 600)).padding(.horizontal, 22).frame(minHeight: 52).foregroundStyle(C.void).background(C.bone) }; Press("Copy") { UIPasteboard.general.string = text } }
            if !hidden { Small("Payments to this address are public. For a payment nobody else can see, use your private address.") }
        } }
    }
}

struct PrivateTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var into: Bool?; @State private var amount = ""; @State private var problem: String?
    var body: some View {
        if let v = model.shown.view { Page {
            if v.info.privateAddress == nil { Title("Private"); Soft("This network has no private pool.") } else {
                Small("Private balance"); Sum(micro: v.balance.private)
                Buttons { Press("Send", .primary) { nav.open(.send(nil, hidden: true)) }.disabled(v.balance.private == 0); Press("Receive") { nav.open(.receive(hidden: true)) } }
                Section_("Move"); Buttons { Press("Make coins private") { into = true; problem = nil }; Press("Make public", .quiet) { into = false; problem = nil } }
                if let into {
                    Amount(value: $amount); Problem(problem)
                    Buttons { Press("Review", .primary) { do { let sum = try parseAmount(text: amount)
                        nav.open(.confirm(into ? Ask(title: "Make coins private", action: .privateIn(amount: sum), note: "The amount you move in is visible to everyone. What happens to it afterwards is not.", verb: "Make private")
                            : Ask(title: "Make public", action: .privateOut(amount: sum, to: nil), note: "The amount becomes visible to everyone. This phone makes the proof when you confirm.", verb: "Make public"))) } catch { problem = words(error) } } }
                }
                Section_("What it hides")
                Term("Hidden", "Sender, receiver and amount of every payment inside.")
                Term("Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts.")
                Term("Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it.")
            }
        } }
    }
}
