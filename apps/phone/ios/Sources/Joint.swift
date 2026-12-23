import SwiftUI

/// One transaction, two keys on two devices. This one signed; the other one
/// gets it as text or by filming this screen.
struct HandOverView: View {
    let payment: String, given: JointHandover?
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var h: JointHandover?; @State private var problem: String?; @State private var i = 0
    private let beat = Timer.publish(every: 0.7, on: .main, in: .common).autoconnect()
    var body: some View {
        Page {
            Title("The other key has to sign"); Soft("Nothing was sent yet. Take this to the device with the other wallet and sign it there.")
            if let h, !h.parts.isEmpty {
                let at = i % h.parts.count, about = "Picture \(at + 1) of \(h.parts.count)"
                Code(q: try? makeQr(text: h.parts[at]), about: about)
                Small(about + ". Hold the other phone in front until it has them all.")
                Small("It is not secret: nobody can change it or use it for anything else. After 24 hours it is void.")
            }
            Problem(problem)
            Buttons { Press("Copy text", .primary) { UIPasteboard.general.string = h?.text }.disabled(h == nil); Press("Done", .quiet) { nav.done() } }
        }
        .onReceive(beat) { _ in i += 1 }
        .onAppear { if let given { h = given } else if h == nil { model.run({ try $0.jointText(payment: payment) }) { r in switch r { case .success(let x): h = x; case .failure(let e): problem = words(e) } } } }
    }
}

/// Something the other device wants signed: seen first, all of it.
struct SignJointView: View {
    let start: String?
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var text = ""; @State private var j: JointItem?; @State private var problem: String?; @State private var busy = false
    @State private var scanning = false; @State private var part = 0; @State private var scanner: CodeScanner?
    private func look(_ t: String) { busy = true; problem = nil; model.run({ try $0.jointLook(text: t) }) { r in busy = false; switch r { case .success(let x): text = t; j = x; case .failure(let e): problem = words(e) } } }
    var body: some View {
        Page {
            if scanning {
                Title("Scan"); Camera(onText: read).aspectRatio(1, contentMode: .fit); if part > 0 { Soft("Hold still: \(part)%") }; Problem(problem); Press("Paste the text instead", .quiet) { scanning = false }
            } else if let j { Title("Sign with this key"); seen(j) } else {
                Title("Sign with this key"); Soft("Take in what the other device made. You see what it does before you sign.")
                Press("Film its screen") { problem = nil; part = 0; scanner = CodeScanner(wallet: model.wallet); scanning = true }
                Field("Text from the other device", $text, lines: 4); Problem(problem)
                Buttons { Press(busy ? "Checking" : "Look at it", .primary) { look(text) }.disabled(busy || text.isEmpty) }
            }
        }.onAppear { if let start, j == nil { look(start) } }
    }
    private func read(_ t: String) {
        guard let s = try? scanner?.read(text: t) else { return }
        switch s { case .joint(let x): scanning = false; look(x); case .part(let p): part = Int(p); default: problem = "This is not something to sign." }
    }
    @ViewBuilder private func seen(_ x: JointItem) -> some View {
        if let sum = x.vault {
            Plain("This empties a vault: all \(money(sum)) BHRAM leave it after 24 hours for"); AddressText(x.to ?? "")
            if x.toMe { Soft("That is this wallet.") } else { Problem("Compare this address letter by letter with the one you expect. Sign only if you asked for this yourself on the other device.") }
        } else { Plain("\(x.name): \(plainName(name: x.call))"); ForEach(x.values, id: \.self) { Fact(plainName(name: $0.name), readable($0.value ?? "")) } }
        if !x.gets.isEmpty { Section_("You get at least"); ForEach(x.gets, id: \.self) { Fact($0.symbol.isEmpty ? "Asset" : $0.symbol, $0.amount) } }
        Section_("Signatures"); ForEach(x.signers, id: \.self) { Fact($0.mine ? "This wallet" : "Other wallet", $0.signed ? "has signed" : "has not signed") }
        VStack(alignment: .leading, spacing: 0) {
            Fact("Fee", x.fee > 0 ? money(x.fee) : "paid by the other wallet"); Fact("Void after", date(x.untilMs))
            if let t = x.refusedNow { Small("The network would refuse it at this moment: \(t)") }
            if x.expired { Problem("It is void. Make a new one.") } else if !x.toSign { Problem("This wallet has nothing to sign here.") }
            Problem(problem)
        }
        if x.toSign { Press(busy ? "Signing" : "Sign it", .primary) { let t = text; busy = true; problem = nil; model.run({ try $0.jointSign(text: t) }) { r in busy = false
            switch r {
            case .success(.sent): model.refreshSoon(); nav.done("Both keys signed. It is on its way.")
            case .success(.handOn(let h)): nav.instead(.handOver(t, h))
            case .failure(let e): problem = words(e)
            } } }.disabled(busy) }
    }
}
