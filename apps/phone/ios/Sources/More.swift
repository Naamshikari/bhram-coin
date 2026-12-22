import SwiftUI
import UniformTypeIdentifiers

private let day: UInt64 = 86_400_000

struct MoreTab: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    var body: some View {
        let s = model.shown, safe = s.view?.info.backedUp ?? true
        Page {
            Title("More")
            VStack(spacing: 0) {
                Row(title: "Budgets", under: "Let someone take a fixed amount, again and again") { nav.open(.budgets) }
                Row(title: "Backup", under: safe ? "Your 24 words, a split backup, a file" : "Your 24 words are not checked yet", bad: !safe) { nav.open(.backup) }
                Row(title: "Recovery", under: "Take a wallet over with its backup key", figure: s.view.map { $0.recoveries.isEmpty ? "" : "\($0.recoveries.count)" } ?? "") { nav.open(.recovery) }
                Row(title: "Node", under: s.node.map { $0.components(separatedBy: "://").last ?? $0 } ?? "None chosen", figure: s.height.map { "\($0)" } ?? "") { nav.open(.node) }
                Row(title: "Change code", under: "The code that opens the wallet on this phone") { nav.open(.code) }
                Row(title: "Coins from the network", under: "A small amount for everyone, limited per wallet") { nav.open(.confirm(Ask(title: "Coins from the network", action: .faucet(amount: 100_000_000), verb: "Take them"))) }
                Row(title: "About", under: "What protects your coins, and what does not") { nav.open(.about) }
            }
            Buttons { Press("Lock now") { model.lock() } }
        }
    }
}

struct BudgetsView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var making = false; @State private var to = "", limit = "", total = "", days = "30", watch = ""; @State private var problem: String?
    var body: some View {
        if let v = model.shown.view { let me = v.info.address, given = v.budgets.filter { $0.from == me }, got = v.budgets.filter { $0.to == me }; Page {
            Title("Budgets"); Soft("You set coins aside. The other side can take up to a limit in each period; the network enforces it. Good for a subscription, a child or a program that pays for you.")
            if !given.isEmpty { Section_("You gave"); ForEach(given, id: \.note) { b in Row(title: "To \(short(b.to))", under: "Up to \(money(b.limit)) every \(span(b.periodMs))", figure: money(b.left), go: b.revocable ? {
                nav.open(.confirm(Ask(title: "Take the budget back", action: .takeBack(note: b.note), note: "What is left returns to your balance.", verb: "Take back"))) } : nil) } }
            if !got.isEmpty { Section_("You may take"); ForEach(got, id: \.note) { b in Row(title: "From \(short(b.from))", under: b.availableNow > 0 ? "Available now" : "Next in \(until(b.nextPeriodMs))", figure: money(b.availableNow), go: b.availableNow > 0 ? {
                nav.open(.confirm(Ask(title: "Take from a budget", action: .drawBudget(note: b.note, amount: b.availableNow, to: nil), facts: [["From", short(b.from)]], verb: "Take"))) } : nil) } }
            if making {
                Section_("New budget"); Field("For", $to, lines: 2); Amount(value: $limit, label: "Limit in each period"); Field("Period in days", $days, keys: .numberPad); Amount(value: $total, label: "Set aside in total"); Problem(problem)
                Buttons { Press("Review", .primary, go: review); Press("Close", .quiet) { making = false } }
            } else { Buttons { Press("New budget", .primary) { making = true; problem = nil } } }
            Section_("A budget for you"); Field("Address of the giver", $watch, hint: "Budgets they set for you then appear here.", lines: 2); if !making { Problem(problem) }
            Press("Look for it") { let a = watch.trimmingCharacters(in: .whitespaces); model.run({ try $0.watch(address: a) }) { r in switch r { case .success: watch = ""; problem = nil; model.refreshSoon(); case .failure(let e): problem = words(e) } } }
        } }
    }
    private func review() {
        let (t, l, s) = (to, limit, total)
        model.run({ w -> (String, UInt64, UInt64) in let q = try w.readRequest(text: t); if q.private { throw Told("A budget needs a public address.") }; return (q.to, try parseAmount(text: l), try parseAmount(text: s)) }) { r in
            switch r {
            case .failure(let e): problem = words(e)
            case .success(let (a, l, s)):
                guard let d = UInt64(days), (1...3650).contains(d) else { problem = "Choose 1 to 3650 days."; return }
                guard l <= s else { problem = "The limit is larger than what you set aside."; return }
                nav.open(.confirm(Ask(title: "New budget", action: .setBudget(budget: Budget(to: a, limit: l, periodMs: d * day, revocable: true, expiresAtMs: nil, payees: []), amount: s), facts: [["For", short(a)], ["Limit", "\(money(l)) every \(span(d * day))"]], note: "You can take back what is left at any time.", verb: "Set budget")))
            }
        }
    }
}

struct Backup: FileDocument {
    static var readableContentTypes: [UTType] { [.data] }
    var bytes: Data
    init(_ b: Data) { bytes = b }
    init(configuration c: ReadConfiguration) throws { bytes = c.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: bytes) }
}
struct BackupView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private enum Step { case menu, words, check, parts }
    @State private var at = Step.menu; @State private var code = "", phrase = "", filePassword = ""; @State private var parts: [String] = []; @State private var problem: String?; @State private var news: String?
    @State private var file: Backup?; @State private var saving = false
    private func with<T>(_ work: @escaping (PhoneWallet) throws -> T, _ next: @escaping (T) -> Void) { problem = nil; model.run(work) { r in switch r { case .success(let v): code = ""; next(v); case .failure(let e): problem = words(e) } } }
    var body: some View {
        Page {
            switch at {
            case .menu:
                Title("Backup"); Soft("The 24 words restore your coins on any phone or computer. Offline cash is not in any backup: it lives on this phone alone.")
                Field("Your code", $code, secret: true); Problem(problem); let c = code
                Section_("On paper"); Press("Show my 24 words", .primary) { with({ try $0.reveal(passcode: c) }) { phrase = $0; at = .words } }
                Section_("Split in three"); Soft("Any two of three parts restore the wallet; one alone says nothing. Give them to people or places that do not meet."); Press("Show the parts") { with({ try $0.revealShares(passcode: c, needed: 2, total: 3) }) { parts = $0; at = .parts } }
                Section_("A file"); Soft("Holds the words and your notes and payment list, locked by a password of its own."); Field("Password for the file", $filePassword, secret: true); let p = filePassword
                Press("Save the file") { news = nil; with({ try $0.exportBackup(passcode: c, backupPassword: p) }) { filePassword = ""; file = Backup($0); saving = true } }
                if let news { Plain(news) }
            case .words: WordList(phrase: phrase); Buttons { Press("Check my paper", .primary) { at = .check }; Press("Done", .quiet) { phrase = ""; nav.back() } }
            case .check: CheckWords(phrase: phrase, back: { at = .words }) { phrase = ""; model.refreshSoon(); nav.done("Checked. Keep the paper safe.") }
            case .parts: Title("Three parts"); ForEach(Array(parts.enumerated()), id: \.offset) { i, p in Section_("Part \(i + 1)"); Plain(p) }; Buttons { Press("Done", .primary) { parts = []; nav.back() } }
            }
        }.fileExporter(isPresented: $saving, document: file, contentType: .data, defaultFilename: "bhram-backup.bhram") { r in if case .success = r { news = "Saved. The file is as safe as its password." } else { problem = "The file could not be saved." }; file = nil }
    }
}

struct NodeView: View {
    @EnvironmentObject var model: AppModel
    @State private var to = ""; @State private var problem: String?; @State private var busy = false
    var body: some View {
        let s = model.shown
        Page {
            Title("Node"); Soft("The computer that tells this phone about the network. This phone checks every block and every coin itself: a node can stay silent, it cannot lie to you about your money. It does learn your address and your internet address. Best is your own.")
            if let h = s.height { Fact("Newest checked block", "\(h)") }; if let n = s.view?.info.network { Fact("Network", n) }
            Field("Address", $to, hint: "https://, or http:// for a computer in your home", keys: .URL); Problem(problem ?? s.trouble)
            Buttons { Press(busy ? "One moment" : "Use this node", .primary) { busy = true; model.useNode(to) { r in busy = false; switch r { case .success(let a): to = a; problem = nil; UserDefaults.standard.set(a, forKey: "node"); case .failure(let e): problem = words(e) } } }.disabled(busy) }
        }.onAppear { to = s.node ?? "" }
    }
}
struct CodeView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var old = "", new = "", again = ""; @State private var problem: String?
    var body: some View { Page {
        Title("Change code"); Small(codeHint); Field("Code now", $old, secret: true); Field("New code", $new, secret: true); Field("New code again", $again, secret: true); Problem(problem)
        Buttons { Press("Change", .primary) { let (o, n) = (old, new); if n != again { problem = "The two codes are not the same."; return }
            model.run({ try $0.changePasscode(old: o, new: n) }) { r in switch r { case .success: nav.done("Code changed."); case .failure(let e): problem = words(e) } } } }
    } }
}
struct AboutView: View {
    var body: some View { Page {
        Title("About"); Plain("BHRAM \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")")
        Term("Two locks", "The wallet's file is locked by your code and, separately, by a key in this phone's security chip that opens only for you. Someone who copies the file has neither.")
        Term("Two signatures", "Every payment is signed twice, by a classical key and by one built to withstand quantum computers. Both must be right.")
        Term("What it cannot stop", "Someone who has your 24 words, someone who watches you type the code and has your phone, or a phone that is already taken over.")
        Term("Checked by whom", "No outside expert has reviewed this app or the network yet.")
    } }
}

/// Somebody uses the backup key of this wallet. Loud, above every page.
struct Alarm: View {
    let t: Takeover?, stop: () -> Void
    var body: some View {
        if let t, t.state != .nothing {
            let to = t.newOwner.map(short) ?? ""
            VStack(alignment: .leading, spacing: 8) {
                if t.state == .inForce { Problem("This wallet has a new owner. Its rights passed to \(to). The keys here open nothing any more.") }
                else { Problem("Someone is taking this wallet over. On \(t.atMs.map(date) ?? "") everything in it passes to \(to). If this is not you, stop it now, then move your coins to a new wallet: whoever did this has your 24 words."); Press("Stop it", .primary, go: stop) }
            }.padding(.horizontal, 20).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(C.field)
        }
    }
}
struct RecoveryPage: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var phrase = "", from = ""; @State private var problem: String?; @State private var busy = false; @State private var p: PaymentPreview?
    private func under(_ r: Takeover) -> String { switch r.state { case .nothing: return "Not on the network yet, or stopped"; case .waiting: return "Yours on \(r.atMs.map(date) ?? "")"; case .inForce: return r.mine && r.left > 0 ? "Yours. Touch to bring the coins here" : "Yours" } }
    var body: some View { Page {
        Title("Recovery"); Soft("Every set of 24 words also holds a backup key that rests on nothing but a hash function. If the normal keys of a wallet are lost or broken, it hands the whole wallet to a new one: this one.")
        ForEach(model.shown.view?.recoveries ?? [], id: \.address) { r in Row(title: short(r.address), under: under(r), figure: r.left > 0 ? money(r.left) : "", go: r.mine && r.left > 0 ? {
            nav.open(.confirm(Ask(title: "Bring the coins here", action: .collect(from: r.address), facts: [["From", short(r.address)]], verb: "Bring them here"))) } : nil) }
        Section_("Take a wallet over")
        if let d = p {
            Soft("In seven days every right of that wallet passes to this one: its coins, stakes, budgets and locks. Until then its own keys still work, and whoever has them can stop this."); Fact("Network fee", money(d.fee)); Problem(problem)
            Buttons { Press(busy ? "One moment" : "Start the recovery", .primary) { busy = true; model.run({ try $0.confirm(draft: d.draft) }) { r in busy = false; switch r { case .success: model.refreshSoon(); nav.done("The seven days start when it is final."); case .failure(let e): problem = words(e); p = nil } } }.disabled(busy); Press("Not now", .quiet) { p = nil } }
        } else {
            Field("The 24 words of the other wallet", $phrase, hint: "They are never stored here. That wallet needs a little public money for the fee.", lines: 4); Problem(problem)
            Buttons { Press(busy ? "One moment" : "Review", .primary) { busy = true; problem = nil; let t = phrase.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ")
                model.run({ try $0.prepareRecovery(words: t) }) { r in busy = false; switch r { case .success(let d): phrase = ""; p = d; case .failure(let e): problem = words(e) } } }.disabled(busy) }
        }
        Section_("Started somewhere else"); Field("Address of the other wallet", $from, lines: 2)
        Press("Look for it") { let a = from.trimmingCharacters(in: .whitespaces); model.run({ try $0.adopt(address: a) }) { r in switch r { case .success: from = ""; model.refreshSoon(); case .failure(let e): problem = words(e) } } }
        Section_("How it works"); Small("It takes seven days, and the normal keys can stop it in that time, so a stolen backup key alone takes nothing in silence. If your 24 words are stolen, a recovery does not help: the thief has the same keys. Move your coins to a new wallet at once.")
    } }
}
