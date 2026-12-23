import SwiftUI
import UniformTypeIdentifiers

struct Start: View {
    let onReady: () -> Void
    @EnvironmentObject var home: Home; @EnvironmentObject var model: AppModel
    private enum Step { case hello, new, words, check, old }
    @State private var at = Step.hello
    @State private var phrase = ""; @State private var code = ""; @State private var again = ""; @State private var text = ""; @State private var filePassword = ""
    @State private var file: Data?; @State private var picking = false
    @State private var problem: String?; @State private var busy = false

    private func safely<T>(_ work: @escaping (@escaping (Result<T, Error>) -> Void) -> Void, _ next: @escaping (T) -> Void) {
        guard code == again else { problem = "The two codes are not the same."; return }
        busy = true; problem = nil
        home.open { no in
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
                Problem(problem)
                Buttons { Press(busy ? "One moment" : "Restore", .primary, go: restore).disabled(busy); Press("Back", .quiet) { at = .hello; problem = nil } }
            }
        }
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
    @State private var code = ""; @State private var problem: String?; @State private var busy = false
    var body: some View {
        Page {
            Image("Coin").resizable().frame(width: 96, height: 96).accessibilityHidden(true).padding(.bottom, 20)
            Title("Open your wallet"); Field("Code", $code, secret: true); Problem(problem)
            Buttons { Press(busy ? "One moment" : "Open", .primary) {
                busy = true; problem = nil
                home.open { no in
                    if let no { busy = false; problem = no; return }
                    model.unlock(code) { r in busy = false; code = ""; if case .failure(let e) = r { problem = words(e); home.vault.close() } }
                }
            }.disabled(busy || code.isEmpty) }
        }
    }
}
