import SwiftUI
import UniformTypeIdentifiers

struct SettingsView: View {
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var after = 5; @State private var telling = false
    var body: some View {
        let v = model.shown.view, safe = v?.info.backedUp ?? true, taken = v?.recoveries.count ?? 0
        Page {
            Head("Settings", "settings")
            VStack(alignment: .leading, spacing: 0) {
                Section_("Wallet")
                Row(title: "Code", under: "Opens the wallet on this phone") { nav.open(.code) }
                Row(title: "Backup", under: safe ? "24 words, split backup, encrypted copy" : "Your 24 words are not checked yet", bad: !safe) { nav.open(.backup) }
                Row(title: "Recovery", under: "Take a wallet over with its backup key if its main key is lost or stolen", figure: taken > 0 ? "\(taken)" : "") { nav.open(.recovery) }
            }
            Choice("Lock automatically", [(1, "After 1 minute"), (5, "After 5 minutes"), (15, "After 15 minutes"), (60, "After 1 hour")], $after)
            Tick("Tell me while the app is closed", Binding(get: { telling }, set: { home.notices.turn($0) { telling = $0; if $0 { model.refreshSoon() } } }))
            Small("Payments to you, coins leaving a vault, somebody taking the wallet over, and the last moment to settle offline cash. There is no server behind it: iOS itself decides when the app may ask your node, often a few times a day, and never after you swiped the app away. Only the dates come on time in any case. Private payments cannot be noticed while the wallet is locked. Your address is kept readable on this phone for it, no key.")
            if home.onion != nil { Small("Through Tor only the dates work: connecting takes longer than iOS gives an app in the background.") }
            VStack(alignment: .leading, spacing: 0) {
                Section_("This phone"); Fact("Passcode of the phone", Vault.phoneIsLocked ? "set" : "not set"); Fact("Security chip", model.chip != nil ? "signs offline cash" : "not used yet")
                Small("The size of the text follows the settings of this phone.")
                Section_("About"); Row(title: "BHRAM \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")", under: "What protects your coins, and what does not") { nav.open(.about) }
                Small("BHRAM does not look for updates by itself. Get new versions from where you got this one."); Small("Network: \(model.wallet.networkNumber())")
            }
            Buttons { Press("Lock now") { model.lock() } }
        }.onAppear { after = home.lockAfter; telling = home.notices.on }.onChange(of: after) { _, m in home.lockAfter = m }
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
    @State private var at = Step.menu; @State private var code = ""; @State private var phrase = ""; @State private var filePassword = ""; @State private var parts: [String] = []; @State private var kind = 3; @State private var problem: String?; @State private var news: String?
    @State private var file: Backup?; @State private var saving = false
    private func with<T>(_ work: @escaping (PhoneWallet) throws -> T, _ next: @escaping (T) -> Void) { problem = nil; model.run(work) { r in switch r { case .success(let v): code = ""; next(v); case .failure(let e): problem = words(e) } } }
    var body: some View {
        Page {
            switch at {
            case .menu:
                Title("Backup"); Soft("The 24 words restore your coins on any phone or computer. Offline cash is not in any backup: it lives on this phone alone.")
                Field("Your code", $code, secret: true); Problem(problem); let c = code
                Section_("On paper"); Press("Show my 24 words", .primary) { with({ try $0.reveal(passcode: c) }) { phrase = $0; at = .words } }
                Section_("Split backup"); Soft("The words cut into parts, so no single place holds them all. Keep them in different places or with people who do not meet."); Choice("How many", [(3, "3 parts, any 2 bring it back"), (5, "5 parts, any 3 bring it back")], $kind)
                Press("Make parts") { let total = UInt8(kind); with({ try $0.revealShares(passcode: c, needed: total / 2 + 1, total: total) }) { parts = $0; at = .parts } }
                Section_("A file"); Soft("Holds the words and your notes and payment list, locked by a password of its own."); Field("Password for the file", $filePassword, secret: true); let p = filePassword
                Press("Save the file") { news = nil; with({ try $0.exportBackup(passcode: c, backupPassword: p) }) { filePassword = ""; file = Backup($0); saving = true } }
                if let news { Plain(news) }
            case .words: WordList(phrase: phrase); Buttons { Press("Check my paper", .primary) { at = .check }; Press("Done", .quiet) { phrase = ""; nav.back() } }
            case .check: CheckWords(phrase: phrase, back: { at = .words }) { phrase = ""; model.refreshSoon(); nav.done("Checked. Keep the paper safe.") }
            case .parts: Title("Your parts"); Soft(parts.count == 3 ? "Write each part on its own paper. Any 2 of them bring the wallet back; one alone reveals nothing." : "Write each part on its own paper. Any 3 of them bring the wallet back; 2 together reveal nothing."); ForEach(Array(parts.enumerated()), id: \.offset) { i, p in Section_("Part \(i + 1)"); Plain(p) }; Buttons { Press("Done", .primary) { parts = []; nav.back() } }
            }
        }.fileExporter(isPresented: $saving, document: file, contentType: .data, defaultFilename: "bhram-backup.bhram") { r in if case .success = r { news = "Saved. The file is as safe as its password." } else { problem = "The file could not be saved." }; file = nil }
    }
}

struct CodeView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var old = ""; @State private var new = ""; @State private var again = ""; @State private var problem: String?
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
            Loud {
                if t.state == .inForce { Problem("This wallet has a new owner. Its rights passed to \(to). The keys here open nothing any more.") }
                else { Problem("Someone is taking this wallet over. On \(t.atMs.map(date) ?? "") everything in it passes to \(to). If this is not you, stop it now, then move your coins to a new wallet: whoever did this has your 24 words."); Press("Stop it", .primary, go: stop) }
            }
        }
    }
}
struct RecoveryPage: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var phrase = ""; @State private var from = ""; @State private var problem: String?; @State private var busy = false; @State private var p: PaymentPreview?
    private func under(_ r: Takeover) -> String { switch r.state { case .nothing: return "Not on the network yet, or stopped"; case .waiting: return "Yours on \(r.atMs.map(date) ?? "")"; case .inForce: return r.mine && r.left > 0 ? "Yours. Touch to bring the coins here" : "Yours" } }
    var body: some View { Page {
        Head("Recovery", "recovery", "Every set of 24 words also holds a backup key that rests on nothing but a hash function. If the normal keys of a wallet are lost or broken, it hands the whole wallet to a new one: this one.")
        ForEach(model.shown.view?.recoveries ?? [], id: \.address) { r in Row(title: short(r.address), under: under(r), figure: r.left > 0 ? money(r.left) : "", go: r.mine && r.left > 0 ? {
            nav.open(.confirm(Ask(what: .act(.collect(from: r.address)), verb: "Bring them here"))) } : nil) }
        Section_("Take a wallet over")
        if let d = p {
            Said(s: d.says); Problem(problem)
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
