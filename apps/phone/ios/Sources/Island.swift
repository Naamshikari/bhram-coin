import SwiftUI

private let needed: UInt32 = 5
private func line(_ s: IslandSaleItem) -> String {
    let t: String
    switch s.state {
    case .open: t = "Nobody has paid yet"
    case .waiting: t = "Not paid yet: \(s.votes) of \(needed) keepers"
    case .confirmed: t = "Paid. Five keepers signed"
    case .bonded: t = "Taken on the payer's bond, not final"
    case .unknown: t = "Not safe: five signed, but you never approved this island"
    case .copied: t = "Copied note. Hand nothing over"
    case .settling: t = "Settling" + (s.settlesMs.map { " until " + date($0) } ?? "")
    case .paid: t = "In your balance"
    case .closed: t = "Closed by the network. Your balance says what came"
    }
    if let c = s.claimBeforeMs, s.state == .confirmed || s.state == .bonded { return t + ". Be online before " + date(c) }
    return t
}

struct IslandPage: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private enum Form { case sell, find }
    @State private var form: Form?; @State private var text = ""; @State private var problem: String?; @State private var busy = false
    private func ask<T>(_ work: @escaping (PhoneWallet) throws -> T, _ then: @escaping (T) -> Void) { busy = true; problem = nil; model.run(work) { r in busy = false; switch r { case .success(let v): then(v); case .failure(let e): problem = words(e) } } }
    private func toggle(_ f: Form) { form = form == f ? nil : f; text = ""; problem = nil }
    var body: some View {
        Page {
            Head("Island", "offline", "Seven keepers on the spot confirm each payment. No internet, and no copy gets through.")
            Buttons { Press("Ask to be paid", .primary) { toggle(.sell) }; Press("Read a message") { nav.open(.islandTalk(nil, nil)) } }
            if form == .sell { Amount(value: $text); Problem(problem); Press(busy ? "One moment" : "Make a request", .primary) { let t = text; ask({ try $0.islandSell(amount: parseAmount(text: t)) }) { form = nil; model.refreshSoon(); nav.open(.islandTalk("Show this to the payer, then take their answer.", $0)) } }.disabled(busy) } else { Problem(problem) }
            let sales = model.shown.island?.sales ?? []
            if !sales.isEmpty { Section_("Payments to you"); ForEach(sales, id: \.id) { sale($0) } }
            notes
            places
            VStack(alignment: .leading, spacing: 8) {
                Section_("How it works")
                Term("Keepers", "Seven known computers at one place, such as a market or a ship. Each puts up a bond, signs a note once and never again.")
                Term("Five of seven", "Five signatures make a payment final on the island. Up to two keepers may fail or cheat without harm. Three who sign two payments of one note lose their bonds.")
                Term("Your part", "You decide which islands you trust. Five signatures from an island you never approved are shown as not safe, because one person could hold every seat.")
                Term("Back online", "BHRAM shows what you received to the network by itself. Be online before the time next to it is over.")
                Term("A phone is no keeper", "A keeper counts its signatures where no backup can turn the count back, and phones give apps no such place. Islands are opened and kept on computers.")
            }
        }
    }
    @ViewBuilder private func sale(_ x: IslandSaleItem) -> some View {
        Row(title: "You asked for \(money(x.amount))", under: line(x), bad: x.state == .copied || x.state == .unknown)
        if x.state == .open { Small("Number of this request: \(x.digits). The payer's screen has to show the same.") }
        if x.state == .waiting { Buttons {
            Press("Ask the keepers") { ask({ try $0.islandRound(sale: x.id) }) { r in nav.open(.islandTalk("Show this to the keepers that have not answered, until \(needed) have: seats \(r.missing.map { "\($0.seat + 1)" }.joined(separator: ", ")). It is paid only then.", r.message)) } }
            if (x.bondUntilMs ?? 0) > nowMs() { Press("Take the bond instead", .quiet) { ask({ try $0.islandAccept(sale: x.id) }) { _ in model.refreshSoon() } } }
        } }
        if x.copyProof { Press("Report the copy") { nav.open(.confirm(Ask(what: .act(.islandReport(sale: x.id)), verb: "Report"))) } }
    }
    @ViewBuilder private var notes: some View {
        let all = model.shown.island?.notes ?? []
        Section_("Notes to pay with"); if all.isEmpty { Soft("None. Open an island you approved to prepare one.") }
        ForEach(all, id: \.id) { n in
            Row(title: n.state == .ready ? "Ready to pay with" : n.state == .given ? "Paid with" : "Over",
                under: n.state == .ready ? "Until \(date(n.usableUntilMs)). What nobody claims is back on \(date(n.backMs)). Touch to show it to the keepers beforehand" : n.state == .given ? "Signed away. If nobody claims it, it is back on \(date(n.backMs))" : "Taken, or back in your balance",
                figure: money(n.value), go: n.state == .ready ? { ask({ try $0.islandMeet(note: n.id) }) { nav.open(.islandTalk("Once the keepers know this note, paying with it needs only a short message.", $0)) } } : nil)
        }
    }
    @ViewBuilder private var places: some View {
        let all = model.shown.islands
        Section_("Islands you trust"); if all.isEmpty { Soft(model.shown.height == nil ? "Go online to see them." : "None yet.") }
        ForEach(all, id: \.id) { i in Row(title: "Island \(short(i.id))", under: i.open ? "Open" : "Waiting for keepers, \(i.seats.filter(\.taken).count) of \(i.seats.count) are there", figure: money(i.cap)) { nav.open(.islandPlace(i)) } }
        if form == .find { Field("Island number", $text, hint: "64 letters and digits. Any keeper can tell you."); Press(busy ? "Looking for it" : "Look", .primary) { let t = text; ask({ try $0.islandLook(number: t) }) { form = nil; nav.open(.islandPlace($0)) } }.disabled(busy || text.isEmpty) }
        else { Press("Find an island") { toggle(.find) } }
    }
}

struct IslandPlace: View {
    let i: IslandItem
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var making = false; @State private var amount = ""; @State private var life: UInt32 = 720; @State private var fallback = false; @State private var problem: String?
    private func approve(_ yes: Bool) { let id = i.id; model.run({ try $0.islandApprove(number: id, yes: yes) }) { r in switch r { case .success: model.islandsChanged(); nav.done(yes ? "Island approved." : "No longer approved."); case .failure(let e): problem = words(e) } } }
    var body: some View { Page {
        Head(i.approved ? "Island" : "Do you know these seven?", "offline", i.approved ? "You approved this island. A payment here is final for you when five keepers have signed." : "One person can hold all seven seats and then sign anything. Approve an island only if you know who the keepers are.")
        VStack(alignment: .leading, spacing: 0) {
            Fact("Keepers in place", "\(i.seats.filter(\.taken).count) of \(i.seats.count)"); Fact("Bond of each keeper", money(i.bond)); Fact("Notes on it now", "\(money(i.locked)) of \(money(i.cap))"); Fact("For the keepers", i.feePpm == 0 ? "nothing" : "\(Double(i.feePpm) / 10_000)% of a note")
        }
        Small("Number"); Plain(i.id)
        Section_("Keepers"); ForEach(i.seats, id: \.seat) { s in Row(title: "Seat \(s.seat + 1)\(s.taken ? "" : ", empty")", under: s.keeper, sign: AnyView(SmallSeal(address: s.keeper))) }
        if making {
            Section_("Prepare a note for it"); Amount(value: $amount); Choice("Can be paid for", [(UInt32(60), "1 hour"), (360, "6 hours"), (720, "12 hours"), (1440, "1 day"), (4320, "3 days")], $life)
            Tick("Also with fewer keepers. Puts up five times the amount as a bond.", $fallback); Problem(problem)
            Buttons { Press("Review", .primary) { let (id, a, f, l) = (i.id, amount, fallback, life); model.run({ try $0.writeIslandNote(island: id, amount: a, fallback: f, minutes: l) }) { r in switch r { case .success(let x): nav.open(.confirm(Ask(what: .act(x), verb: "Prepare"))); case .failure(let e): problem = words(e) } } }; Press("Close", .quiet) { making = false } }
        } else {
            Problem(problem)
            Buttons {
                if i.approved && i.open { Press("Prepare a note for it", .primary) { making = true; problem = nil } }
                if i.approved { Press("Take approval back", .quiet) { approve(false) } } else { Press("I know them, approve", .primary) { approve(true) } }
                Press("Copy number") { UIPasteboard.general.string = i.id }
            }
        }
    } }
}

/// Messages to and from another device on the island, one after another:
/// shown as pictures or copied, filmed or pasted.
struct IslandTalk: View {
    let lead: String?, first: String?
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private struct Asked { let text: String, amount: UInt64, to: String, digits: String }
    @State private var said: String?; @State private var show: String?; @State private var moving: MovingCode?; @State private var picture: QrCode?; @State private var asked: Asked?
    @State private var text = ""; @State private var scanning = false; @State private var part = 0; @State private var scanner: CodeScanner?; @State private var problem: String?; @State private var busy = false; @State private var begun = false
    private let beat = Timer.publish(every: 0.125, on: .main, in: .common).autoconnect()
    // Too long for one picture: a moving one.
    private func put(_ t: String?) { show = t; moving = t.flatMap { try? MovingCode(text: $0) } }
    private func hear(_ t: String) {
        busy = true; problem = nil; scanning = false
        model.run({ try $0.islandMessage(text: t) }) { r in
            busy = false; text = ""
            switch r {
            case .failure(let e): problem = words(e)
            case .success(.asked(let a, let to, let d)): asked = Asked(text: t, amount: a, to: to, digits: d); said = nil; put(nil)
            case .success(.sale(let s, let answer)): said = "\(money(s.amount)) BHRAM. \(line(s))."; put(answer)
            case .success(.noted(let answer)): said = answer == nil ? "Read. Nothing more to do for it." : "Show them this answer."; put(answer)
            }
            model.refreshSoon()
        }
    }
    private func read(_ t: String) {
        guard let s = try? scanner?.read(text: t) else { return }
        switch s { case .island(let x): hear(x); case .part(let p): part = Int(p); default: problem = "This is not a message of an island payment." }
    }
    var body: some View {
        Page {
            if scanning { Title("Film their screen"); Camera(onText: read).aspectRatio(1, contentMode: .fit); if part > 0 { Soft("Hold still: \(part)%") }; Problem(problem); Press("Paste it instead", .quiet) { scanning = false } }
            else {
                Title("Island payment"); if let said { Plain(said) }
                if let a = asked { pay(a) } else { talk }
            }
        }
        .onReceive(beat) { _ in if let moving { picture = try? moving.next() } }
        .onAppear { if !begun { begun = true; said = lead; put(first) } }
    }
    @ViewBuilder private func pay(_ a: Asked) -> some View {
        Sum(micro: a.amount); Small("They ask for this amount. It goes to"); AddressText(a.to); Plain("Number of the request: \(a.digits). Pay only if their screen shows the same.")
        Problem("Signing is paying: it cannot be undone, and paying two people with one note costs you your bond."); Problem(problem)
        Buttons { Press(busy ? "Signing" : "Pay", .primary) { busy = true; problem = nil; model.run({ try $0.islandPay(request: a.text) }) { r in busy = false; switch r { case .success(let m): asked = nil; said = "Show them this. It is the money."; put(m); model.refreshSoon(); case .failure(let e): problem = words(e) } } }.disabled(busy); Press("Do not pay", .quiet) { nav.done() } }
    }
    @ViewBuilder private var talk: some View {
        if let show { Code(q: picture, about: "Moving code for the other device"); Press("Copy text") { UIPasteboard.general.string = show } }
        Section_(show == nil ? "Their message" : "Their next message")
        Press("Film their screen", .primary) { part = 0; problem = nil; scanner = CodeScanner(wallet: model.wallet); scanning = true }
        Field("Or paste the text", $text, lines: 3); Problem(problem)
        Buttons { Press(busy ? "Checking" : "Read it") { hear(text) }.disabled(busy || text.isEmpty); Press("Done", .quiet) { nav.done() } }
    }
}
