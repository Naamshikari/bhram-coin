import SwiftUI
import UniformTypeIdentifiers

struct Start: View {
    /// Only bring another wallet back, in the place of a locked one.
    var instead = false
    var back: () -> Void = {}
    let onReady: () -> Void
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    private enum Step { case hello, new, words, check, old }
    @State private var at = Step.hello
    private func leave() { problem = nil; if instead { back() } else { at = .hello } }
    @State private var phrase = ""; @State private var code = ""; @State private var again = ""; @State private var text = ""; @State private var filePassword = ""
    @State private var file: Data?; @State private var picking = false
    @State private var problem: String?; @State private var busy = false

    private func safely<T>(_ work: @escaping (@escaping (Result<T, Error>) -> Void) -> Void, _ next: @escaping (T) -> Void) {
        guard code == again else { problem = "The two codes are not the same."; return }
        busy = true; problem = nil
        home.open(fresh: true) { no in
            if let no { busy = false; problem = no; return }
            work { r in busy = false; switch r { case .success(let v): code = ""; again = ""; next(v); case .failure(let e): problem = words(e) } }
        }
    }
    private var codes: some View { Group { Field("Code", $code, secret: true); Field("Code again", $again, secret: true) } }
    var body: some View {
        Page {
            switch at {
            case .hello:
                Image("Coin").resizable().frame(width: 132, height: 132).accessibilityHidden(true).padding(.bottom, 20)
                Title("Money that is yours")
                Soft("No company holds it and nobody can take it back from you. That also means nobody can restore it for you: 24 words are the only way back in.")
                if !Vault.phoneIsLocked { Problem("This phone has no passcode. Set one first: without it, anyone who holds the phone gets one step closer to your coins.") }
                Buttons { Press("Create a wallet", .primary) { at = .new }; Press("I have 24 words") { at = .old } }
                Others()
                if home.invitation != nil { Small("On the network \(model.wallet.networkNumber())") }
                if home.mayLeave { Press("Join another network", .quiet) { home.leave() } }
            case .new:
                Title("Choose a code"); Soft(codeHint); codes; Problem(problem)
                Buttons { Press(busy ? "One moment" : "Create", .primary) { let c = code; safely({ model.create(c, $0) }) { phrase = $0; at = .words } }.disabled(busy); Press("Back", .quiet) { at = .hello } }
            case .words:
                WordList(phrase: phrase); Buttons { Press("I have written them down", .primary) { at = .check } }
                Small("Never photograph them or type them into anything but a BHRAM wallet.")
            case .check: CheckWords(phrase: phrase, back: { at = .words }) { phrase = ""; onReady() }
            case .old:
                Title("Bring your wallet back")
                if file == nil { Field("Your 24 words", $text, hint: "Or the parts of a split backup, one per line.", lines: 4) } else { Soft("Backup file chosen."); Field("Password of the file", $filePassword, secret: true) }
                Press(file == nil ? "Use a backup file" : "Use the 24 words", .quiet) { if file == nil { picking = true } else { file = nil } }
                Section_("A code for this phone"); Small(codeHint); codes
                Small("Offline cash stays on the phone that holds it. A restored wallet starts without it.")
                if instead { Small("The locked wallet stays on this phone, set aside with today's date. You can go back to it from the first screen while BHRAM is locked.") }
                Problem(problem)
                Buttons { Press(busy ? "One moment" : "Restore", .primary, go: restore).disabled(busy); Press("Back", .quiet) { leave() } }
            }
        }
        .onAppear { if instead { at = .old } }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.data]) { r in
            guard case .success(let u) = r else { return }
            let ok = u.startAccessingSecurityScopedResource(); defer { if ok { u.stopAccessingSecurityScopedResource() } }
            file = try? Data(contentsOf: u)
        }
    }
    private func restore() {
        let c = code, parts = text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        if let f = file { let p = filePassword; safely({ model.importFile(f, p, c, $0) }) { _ in onReady() } }
        // Parts of a split backup are longer lines, one below the other.
        else if parts.count > 1 { safely({ model.restoreShares(c, parts, $0) }) { _ in onReady() } }
        else { let w = text.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " "); safely({ model.restore(c, w, $0) }) { _ in onReady() } }
    }
}

struct WordList: View {
    let phrase: String
    var body: some View {
        let w = Array(phrase.split(separator: " ").map(String.init).enumerated())
        Title("Your 24 words"); Soft("Write them on paper, in this order. Whoever has them has your coins.")
        HStack(alignment: .top) { ForEach([0, 12], id: \.self) { from in VStack(alignment: .leading, spacing: 10) { ForEach(w.dropFirst(from).prefix(12), id: \.offset) { i, t in HStack { Small("\(i + 1)").frame(width: 26, alignment: .leading); Text(t).font(mona(16)).foregroundStyle(C.bone) }.accessibilityElement(children: .combine) } }.frame(maxWidth: .infinity, alignment: .leading) } }.padding(.vertical, 8).privacySensitive()
    }
}
/// Three of the words, chosen by chance.
struct CheckWords: View {
    let phrase: String, back: () -> Void, done: () -> Void
    @EnvironmentObject var model: AppModel
    @State private var places = Array((1...24).shuffled().prefix(3)).sorted()
    @State private var answers = ["", "", ""]; @State private var problem: String?
    var body: some View {
        Title("Check your paper"); Soft("Type these three words from it.")
        ForEach(0..<3, id: \.self) { i in Field("Word \(places[i])", $answers[i]) }
        Problem(problem)
        Buttons {
            Press("Done", .primary) {
                let a = zip(places, answers).map { WordAnswer(place: UInt32($0), word: $1.trimmingCharacters(in: .whitespaces).lowercased()) }
                model.run({ try $0.confirmBackup(answers: a) }) { r in switch r { case .success: done(); case .failure(let e): problem = words(e) } }
            }
            Press("Show them again", .quiet, go: back)
        }
    }
}

struct Unlock: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    @State private var code = ""; @State private var problem: String?; @State private var busy = false; @State private var byWords = false
    var body: some View { if byWords { Start(instead: true, back: { byWords = false }) { byWords = false } } else { ask } }
    private var ask: some View {
        Page {
            Image("Coin").resizable().frame(width: 96, height: 96).accessibilityHidden(true).padding(.bottom, 20)
            Title("Open your wallet"); if let a = home.vault.address { Small(short(a)).id(home.turned) }; Field("Code", $code, secret: true); Problem(problem)
            Buttons { Press(busy ? "One moment" : "Open", .primary) {
                busy = true; problem = nil
                home.open { no in
                    if let no { busy = false; problem = no; return }
                    model.unlock(code) { r in busy = false; code = ""; if case .failure(let e) = r { problem = words(e); home.vault.close() } }
                }
            }.disabled(busy || code.isEmpty); Press("Use my 24 words instead", .quiet) { byWords = true } }
            Others()
        }
    }
}

/// Wallets that were set aside on this phone.
struct Others: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    @State private var problem: String?
    var body: some View {
        let all = home.vault.others()
        if !all.isEmpty {
            Section_("Set aside on this phone")
            VStack(spacing: 0) { ForEach(all) { o in Row(title: o.address.isEmpty ? "A wallet" : short(o.address), under: "Set aside \(date(o.atMs)). Touch to use this one") { model.use(o.id) { r in switch r { case .success: home.turned += 1; problem = nil; case .failure(let e): problem = words(e) } } } } }
            Small("What such a wallet was paid without internet runs out if it is not opened in time."); Problem(problem)
        }
    }
}

/// Before anything else: which network. Shown until this app belongs to one.
struct Join: View {
    @EnvironmentObject var home: Home
    @State private var entering = false; @State private var text = ""; @State private var seen: NetworkLook?; @State private var problem: String?; @State private var picking = false
    private func look(_ d: Data) { do { seen = try lookAtInvitation(given: d); problem = nil } catch { problem = words(error) } }
    private func back() { problem = nil; if seen != nil { seen = nil } else { entering = false } }
    var body: some View {
        Page { if let n = seen { found(n) } else if entering { enter } else { first } }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.data, .plainText]) { r in
                guard case .success(let u) = r else { return }
                let ok = u.startAccessingSecurityScopedResource(); defer { if ok { u.stopAccessingSecurityScopedResource() } }
                if let d = try? Data(contentsOf: u) { look(d) } else { problem = "The file could not be read." }
            }
    }
    @ViewBuilder private var first: some View {
        Image("Coin").resizable().frame(width: 132, height: 132).accessibilityHidden(true).padding(.bottom, 20)
        Title("Choose your network."); Soft("Every BHRAM network grows from one first block. Join one with an invitation.")
        Buttons { Press("I have an invitation", .primary) { entering = true } }
        Small("A new network begins on a computer: its first validator approves every payment and has to stay switched on. Start it in BHRAM there, then invite this phone.")
    }
    @ViewBuilder private var enter: some View {
        Title("Join a network."); Soft("Ask someone who is already in for an invitation. They find it in BHRAM under Nodes.")
        Field("Invitation", $text, lines: 4); Problem(problem)
        Buttons {
            Press("Look at it", .primary) { if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { problem = "Paste the invitation first." } else { look(Data(text.utf8)) } }
            Press("Open invitation file") { problem = nil; picking = true }; Press("Back", .quiet, go: back)
        }
    }
    @ViewBuilder private func found(_ n: NetworkLook) -> some View {
        Title(n.official == true ? "This is the official BHRAM network." : "Is this the network you mean?"); Soft("Coins of one network are worth nothing on another, and a wallet belongs to only one.")
        VStack(alignment: .leading, spacing: 8) { Small("Network number"); Plain(n.number); Fact("Began", date(n.beganMs)); Fact("Founded by", n.founders == 1 ? "one validator, who may own all of its first coins" : "\(n.founders) validators") }
        if n.official == false { Problem("This is NOT the official BHRAM network. Join only if you know who runs it and why.") }
        if n.official == nil { Notice("There is no official network yet. Compare all of the number with the person who invited you, by voice or in person.") }
        Buttons { Press("Join network", .primary) { home.join(n) }; Press("Back", .quiet, go: back) }
    }
}
