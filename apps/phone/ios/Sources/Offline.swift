import LocalAuthentication
import SwiftUI

private func under(_ n: OfflineItem) -> String {
    if n.contested { return "The same note was given to someone else. The bond pays the people it was given to." }
    let to = "To \(n.with.map(short) ?? "")"
    switch n.state {
    case .draft: return n.usableUntilMs > nowMs() ? "Can be given for \(until(n.usableUntilMs))" : "Too old to give. Take it back."
    case .bonded: return n.role == .given ? to : "Be online within \(until(n.claimBeforeMs)) to keep it"
    case .settling: return n.settlesMs.map { "Final in \(until($0)) if no copy turns up" } ?? "Waiting for a copy to turn up"
    case .final: return n.role == .given ? to : "In your balance"
    default: return "Worth nothing"
    }
}
private func name(_ n: OfflineItem) -> String {
    let r = n.role == .ready ? "Ready to give" : n.role == .given ? "Given" : "Received"
    return n.state == .draft ? r : "\(r), \(word(n.state).lowercased())"
}

struct OfflineTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private enum Form { case accept, make, deposit, out }
    @State private var form: Form?; @State private var amount = ""; @State private var problem: String?; @State private var busy = false

    @ViewBuilder private func sum(_ verb: String, _ hint: String?, _ next: @escaping (UInt64) -> Over) -> some View {
        Amount(value: $amount, hint: hint); Problem(problem)
        Buttons { Press(verb, .primary) { do { nav.open(next(try parseAmount(text: amount))) } catch { problem = words(error) } }; Press("Close", .quiet) { form = nil } }
    }
    /// How much of its time is left. What nobody can say is drawn whole.
    private func left(_ n: OfflineItem) -> Float {
        let (end, whole): (UInt64, UInt64) = n.role == .ready && n.state == .draft ? (n.usableUntilMs, model.shown.account?.noteLifeMs ?? 86_400_000) : (n.settlesMs ?? 0, 21_600_000)
        if end == 0 || whole == 0 { return 1 }
        return end <= nowMs() ? 0 : min(1, Float(Double(end - nowMs()) / Double(whole)))
    }
    private func open(_ f: Form) { form = f; problem = nil }
    var body: some View {
        if let o = model.shown.offline { Page {
            let fresh = o.freshUntilMs > nowMs(), ready = o.notes.contains { $0.role == .ready && $0.state == .draft && $0.usableUntilMs > nowMs() }
            Head("Offline", "offline", "Pay when neither of you has internet. With internet, send normally: it is final at once.")
            Buttons { Press("Give", .primary) { nav.open(.hand(nil)) }.disabled(!ready); Press("Accept") { open(.accept) }.disabled(!fresh) }
            if !fresh { Small("Go online first. This phone has not been up to date for a day, so it could not recognise a known cheat.") }
            if form == .accept { sum("Ask for it", "They need a prepared note of exactly this amount.") { .hand($0) } }
            Section_("Notes")
            let w = model.shown.waiting
            if w > 0 { Plain(w == 1 ? "One received note waits to be settled." : "\(w) received notes wait to be settled."); Problem(problem); Press("Settle now", .primary) { model.settleNow { r in if case .failure(let e) = r { problem = words(e) } } } }
            if o.notes.isEmpty { Soft("None.") }
            VStack(spacing: 0) { ForEach(o.notes, id: \.id) { n in Banknote(amount: money(n.value), seed: n.id, left: left(n), bad: n.contested).padding(.top, 12); Row(title: name(n), under: under(n), bad: n.contested, go: n.role == .ready && n.state == .draft ? {
                nav.open(.confirm(Ask(title: "Take the note back", what: .act(.offlineClaim(note: n.id)), note: "The coins return after the six hours every note waits.", verb: "Take back"))) } : nil) } }
            Section_("To give"); give
            Section_("How safe it is")
            Term("The promise", "Every note is backed by a bond of several times its amount. If someone hands the same note to two people, the bond pays them and that wallet is marked for good.")
            Term("The limit", "A note can be copied; the bond makes it expensive. Someone who hands out enough copies could still gain. From strangers, take only what you can afford to lose.")
            Term("One hand", "A note you received cannot be passed on without internet. Go online, and it settles by itself: six hours, then it is final.")
            Term("What is seen", "Offline notes can be linked to the wallets they passed through. For privacy, use private payments.")
        } }
    }
    @ViewBuilder private var give: some View {
        if let a = model.shown.account {
            if a.flagged { Problem("This wallet handed out a copy of a note. It cannot make offline notes any more.") }
            else if !a.opened {
                Soft("First put down a deposit. It backs your notes, stays yours, and you can take it out. A new wallet waits seven days after that. Accepting works without a deposit.")
                if form == .deposit { sum("Review", nil) { .confirm(Ask(title: "Put down a deposit", what: .act(.offlineDeposit(amount: $0)), note: "Your seven days start when this is final.", verb: "Put down")) } } else { Press("Put down a deposit") { open(.deposit) } }
            } else if !a.deviceRegistered {
                Soft("Your deposit is in place. Allow this phone to make notes from it. If its security chip can prove itself, larger notes and a longer life are possible."); Problem(problem)
                Press(busy ? "One moment" : "Allow this phone") { busy = true; problem = nil
                    model.registerPhone(Vault.phoneIsLocked ? { try ChipKey.make(challenge: $0) } : nil) { r in busy = false; if case .failure(let e) = r { problem = words(e) } } }.disabled(busy)
            } else {
                let early = a.canMakeFromMs > nowMs()
                Fact("Deposit not in use", money(a.free)); Fact("Largest note", money(a.noteLimit)); Fact("A note lives for", span(a.noteLifeMs)); Fact("Security chip", a.chip ? "proven to the network" : "not used")
                if early { Small("You can prepare notes from \(date(a.canMakeFromMs)). New deposits wait seven days.") }
                switch form {
                case .make: sum("Review", "Up to \(money(a.noteLimit)). \(a.bondTimes) times as much of your deposit backs it until it is settled.") { .confirm(Ask(title: "Prepare a note", what: .act(.offlineMake(amount: $0)), note: "The note lives for \(span(a.noteLifeMs)) from now.", verb: "Prepare")) }
                case .deposit: sum("Review", nil) { .confirm(Ask(title: "Add to the deposit", what: .act(.offlineDeposit(amount: $0)), note: "It stays yours and can be taken out when it backs nothing.", verb: "Add")) }
                case .out: sum("Review", "Only what backs no note can leave.") { .confirm(Ask(title: "Take out deposit", what: .act(.offlineWithdraw(amount: $0)), verb: "Take out")) }
                default: Buttons { Press("Prepare a note") { open(.make) }.disabled(early); Press("Add to deposit", .quiet) { open(.deposit) }; Press("Take out", .quiet) { open(.out) } }
                }
            }
        } else { Soft("Go online once to prepare notes.") }
    }
}

private func word(_ k: RadioKind) -> String { switch k { case .nfc: return "Tap (NFC)"; case .bluetooth: return "Bluetooth"; case .wifi: return "Wi-Fi"; case .qr: return "Screen and camera" } }
private func word(_ s: RadioState?) -> String { switch s { case .missing: return "not possible here"; case .off: return "switched off"; case .noPermission: return "not allowed"; case .searching: return "looking"; case .ready: return "connected"; case .lost: return "lost"; case nil: return "starting" } }

/// Two phones, one note. `amount`: this phone asks; nil: this phone gives.
struct HandView: View {
    let amount: UInt64?
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var going: Exchange?; @State private var problem: String?
    @StateObject private var screen = QrRadio(); @State private var tap = NfcRadio()
    var body: some View {
        Group {
            if let going { HandStages(x: going, screen: screen, tap: tap, scanner: CodeScanner(wallet: model.wallet), amount: amount) }
            else { Page { Title(amount.map { "Ask for \(money($0))" } ?? "Give a note"); Problem(problem); Press("Stop", .quiet) { nav.done() } } }
        }
        .onAppear {
            guard going == nil else { return }
            model.quiet = true; UIApplication.shared.isIdleTimerDisabled = true
            let ranger = UwbRanger.make(), token = ranger?.token() ?? Data(), a = amount
            model.run({ w in try a.map { try Talk.ask(wallet: w, micro: $0, rangingToken: token) } ?? Talk.pay(wallet: w, rangingToken: token) }) { r in
                switch r { case .success(let t): let x = Exchange(t, [tap, BleRadio(), WifiRadio(), screen], ranger); going = x; x.start(); case .failure(let e): problem = words(e) }
            }
        }
        .onDisappear { going?.stop(); model.quiet = false; model.refreshSoon(); UIApplication.shared.isIdleTimerDisabled = false }
    }
}
private struct HandStages: View {
    @ObservedObject var x: Exchange; @ObservedObject var screen: QrRadio
    let tap: NfcRadio, scanner: CodeScanner, amount: UInt64?
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var front = false; @State private var problem: String?
    private var asks: Bool { amount != nil }

    @ViewBuilder private func pictures(camera: Bool) -> some View {
        if screen.picture != nil { Code(q: screen.picture, about: "Moving code for the other phone") }
        if camera {
            Camera(front: front) { t in if case .offline(let p)? = try? scanner.read(text: t) { screen.seen(p) } }.frame(height: 200)
            Press(front ? "Use the back camera" : "Use the front camera", .quiet) { front.toggle() }
        }
    }
    var body: some View {
        let s = x.shown
        Page {
            switch s.stage {
            case .looking:
                Title(amount.map { "Ask for \(money($0))" } ?? "Give a note"); Soft(asks ? "Hold the phones together. If nothing happens, let them film this screen." : "Hold the phones together, or film the code on their screen.")
                if s.progress > 0 { Plain("\(s.progress)%") }
                pictures(camera: true)
                if tap.canRead { Press("Tap an Android phone") { tap.tap() } }
                Section_("Ways across"); ForEach(RadioKind.allCases, id: \.self) { Fact(word($0), word(s.radios[$0])) }
                Press("Stop", .quiet) { nav.done() }
            case .compare, .waiting, .handOver:
                if let m = s.meeting {
                    Small((asks ? "From " : "To ") + short(m.with)); Sum(micro: m.amount)
                    Soft("Both screens must show the same number:")
                    Text(m.number.prefix(3) + " " + m.number.suffix(3)).font(mona(44, 800, 125, .largeTitle)).foregroundStyle(C.bone).accessibilityLabel(m.number.map(String.init).joined(separator: " "))
                    Fact("Distance", s.distance == .near ? "near" : s.distance == .far ? "far away" : s.distance == nil ? "measuring" : "not checked")
                    if s.distance == .far { Problem("The phone at the other end is not next to you. Do not go on unless you know why.") }
                    if asks { Fact("Security chip", m.chip ? "proven" : "none"); if let c = m.claimBeforeMs { Fact("Be online before", date(c)) } }
                    if s.copyNear { Problem("Another phone near you holds the same note. Do not take it.") }
                    else if m.warned { Problem("This note has already been found twice. Do not take it.") }
                    if s.stage == .waiting { Soft(asks ? "Waiting for them to hand it over." : "Waiting for the other phone."); pictures(camera: true) }
                    else if s.stage == .handOver {
                        Soft("They are ready to take it. This cannot be undone. Give a note to one person only: a second copy costs you the bond and marks this wallet for good."); Problem(problem)
                        // With a chip key the phone asks for its owner by itself.
                        Buttons { Press("Hand it over", .primary) { x.give() }; Press("Stop", .quiet) { nav.done("Stopped. The note is still yours.") } }
                    } else {
                        if asks { Buttons { if !m.warned { Press("Same number, accept", .primary) { x.decide(true) } }; Press("Refuse") { x.decide(false) } } }
                        else { Buttons { Press("Same number, go on", .primary) { x.confirm() }; Press("Stop", .quiet) { nav.done("Stopped. The note is still yours.") } } }
                        pictures(camera: false)
                    }
                }
            case .received:
                Title("It is yours, bonded"); if let m = s.meeting { Sum(micro: m.amount) }; Soft("Keep the phones together a moment longer, so that they see it arrived.")
                if let c = s.claimBeforeMs { Plain("Be online before \(date(c)), or it is worth nothing. It then settles by itself.") }; pictures(camera: false); Buttons { Press("Done", .primary) { nav.done() } }
            case .delivered: Title("They have it"); if let m = s.meeting { Sum(micro: m.amount) }; Buttons { Press("Done", .primary) { nav.done() } }
            case .refused: Title(asks ? "Refused" : "They did not take it"); Soft(asks ? "Nothing was taken." : "The note is still yours."); pictures(camera: false); Buttons { Press("Done", .primary) { nav.done() } }
            case .failed: Title("It did not work"); Problem(s.problem); Buttons { Press("Close", .primary) { nav.done() } }
            }
        }
    }
}
