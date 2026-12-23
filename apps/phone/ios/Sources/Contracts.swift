import SwiftUI
import UniformTypeIdentifiers

/// Values come as BHRAM Script writes them; times and addresses read better
/// this way.
func readable(_ v: String) -> String {
    let p = v.split(separator: " ")
    if p.count == 2, p[1] == "ms", (12...14).contains(p[0].count), let ms = UInt64(p[0]) { return date(ms) }
    return plainValue(value: v)
}
private func changing(_ can: Bool) -> String { can ? "Its rules can be replaced after a public waiting time." : "Its rules can never change." }
private struct Rows: View { let title: String, rows: [NamedValue]
    var body: some View { if !rows.isEmpty { Section_(title); ForEach(rows, id: \.self) { Fact(plainName(name: $0.name), readable($0.value ?? "")) } } } }
private struct Promises: View { let list: [String]
    var body: some View { if !list.isEmpty { Section_("It promises"); Small("The network checks these at every use and refuses whatever breaks them."); ForEach(list, id: \.self) { Plain($0) } } } }

struct ContractsView: View {
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    private enum Form { case new, open, lock }
    @State private var form: Form?; @State private var number = "", ready = "escrow", to = "", amount = "", days = ""; @State private var problem: String?; @State private var busy = false; @State private var picking = false
    @State private var names: [String: ContractInfo] = [:]
    private func ask<T>(_ work: @escaping (PhoneWallet) throws -> T, _ then: @escaping (T) -> Void) { busy = true; problem = nil; model.run(work) { r in busy = false; switch r { case .success(let v): then(v); case .failure(let e): problem = words(e) } } }
    private func toggle(_ f: Form) { form = form == f ? nil : f; problem = nil; number = "" }
    var body: some View {
        if let v = model.shown.view { Page {
            Head("Contracts", "programs", "Coins that follow rules written in BHRAM Script. Every computer on the network enforces them; nobody can waive them, not even you.")
            Buttons { Press("New contract", .primary) { toggle(.new) }; Press("Open a contract") { toggle(.open) } }
            forms
            mine(v)
            Section_("Coins with a condition"); if v.locks.isEmpty { Soft("None.") }
            ForEach(v.locks, id: \.note) { lock($0) }
            if form != .lock { Press("Lock until a date") { toggle(.lock) } }
            Section_("Coins locked for you"); Watch(label: "Their address", hint: "Coins they locked or set aside for you then appear in the list.")
            VStack(alignment: .leading, spacing: 8) {
                Section_("What a contract can do")
                Term("It can", "Hold coins, pay by its rules, make its own tokens and remember its own data. Its rules are public and read the same for everyone.")
                Term("It cannot", "Create or copy BHRAM, reach your balance, or change its rules unless it said so from the start, with a waiting time you can see.")
                Term("Before you use one", "Read what it says about itself. The network enforces a bad rule as strictly as a good one.")
            }
        }
        // Named as soon as the node answers; the numbers are there at once.
        .task(id: v.contracts) { for c in v.contracts where names[c] == nil { model.run({ try $0.contractInfo(contract: c) }) { r in if case .success(let i) = r { names[c] = i } } } }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.data, .plainText]) { r in
            guard case .success(let u) = r else { return }
            let mine = u.startAccessingSecurityScopedResource(); defer { if mine { u.stopAccessingSecurityScopedResource() } }
            guard let d = try? Data(contentsOf: u) else { problem = "The file could not be read."; return }
            ask({ _ -> ContractCode in if let c = try? openCode(file: d, source: false) { return c }; return try openCode(file: d, source: true) }) { nav.open(.newContract($0)) }
        } }
    }
    @ViewBuilder private var forms: some View {
        switch form {
        case .new:
            Choice("Ready contracts", readyContracts().map { ($0.id, $0.name) }, $ready); Field("Or the number of published code", $number, hint: "64 letters and digits"); Problem(problem)
            // Published code is asked for first: then it can be started at once.
            Buttons { Press(busy ? "One moment" : "Continue", .primary) { let n = number.trimmingCharacters(in: .whitespacesAndNewlines), name = ready
                ask({ w -> ContractCode in if !n.isEmpty { return try w.contractCode(code: n) }; let c = try readyContract(name: name); return (try? w.contractCode(code: c.id)) ?? c }) { nav.open(.newContract($0)) } }.disabled(busy); Press("Open a file of your own", .quiet) { picking = true } }
        case .open:
            Field("Contract number", $number, hint: "Whoever made the contract can give it to you. It joins your list once you use it."); Problem(problem)
            Press(busy ? "Looking for it" : "Open", .primary) { let n = number.trimmingCharacters(in: .whitespacesAndNewlines); ask({ try $0.contractInfo(contract: n) }) { nav.open(.contract($0.id)) } }.disabled(busy || number.isEmpty)
        case .lock:
            Section_("Lock until a date"); Field("To", $to, hint: "Leave empty to lock coins for yourself.", lines: 2); Amount(value: $amount); Field("Days from now", $days, keys: .numberPad); Problem(problem)
            Buttons { Press("Review", .primary, go: reviewLock); Press("Close", .quiet) { form = nil } }
        case nil: Problem(problem)
        }
    }
    private func reviewLock() {
        let (t, a, n) = (to.trimmingCharacters(in: .whitespacesAndNewlines), amount, days)
        ask({ w -> (String?, UInt64, UInt64) in
            var who: String?; if !t.isEmpty { let q = try w.readRequest(text: t); if q.private { throw Told("Coins can be locked only for a public address.") }; who = q.to }
            guard let d = UInt64(n), (1...36500).contains(d) else { throw Told("Choose 1 to 36500 days.") }
            return (who, try parseAmount(text: a), nowMs() + d * 86_400_000)
        }) { who, sum, at in
            nav.open(.confirm(Ask(title: "Lock until a date", what: .act(.lockUntil(to: who, amount: sum, untilMs: at)), facts: [["For", who.map(short) ?? "yourself"], ["Until", date(at)]], note: "Nobody can move these coins before \(date(at)), not even you.", verb: "Lock")))
        }
    }
    @ViewBuilder private func mine(_ v: Overview) -> some View {
        Section_("Your contracts"); if v.contracts.isEmpty { Soft("None yet.") }
        ForEach(v.contracts, id: \.self) { c in let i = names[c]; Row(title: i?.name ?? "Contract", under: i?.next != nil ? "New rules are announced" : "Number \(short(c))", figure: i.map { $0.holds.map { readable($0.value ?? "") }.joined(separator: ", ") } ?? "", sign: AnyView(Emblem(name: "programs", size: 28))) { nav.open(.contract(c)) } }
        if !v.assets.isEmpty { Section_("Assets from contracts"); ForEach(v.assets, id: \.id) { a in Row(title: a.symbol.isEmpty ? "No name" : a.symbol, under: "Number \(short(a.id)). Names can be copied, numbers cannot.", figure: a.amount) { nav.open(.sendAsset(a)) } } }
        if !v.codes.isEmpty { Section_("Code you published"); ForEach(v.codes, id: \.id) { c in Row(title: c.name, under: "Code \(short(c.id)). Touch to start one") { ask({ try $0.contractCode(code: c.id) }) { nav.open(.newContract($0)) } } } }
    }
    private func lock(_ l: LockItem) -> some View {
        let name: String, under: String
        switch l.what {
        case .until(let to, let at): name = "Not before a date"; under = l.claimable ? "Yours now. Touch to take them" : "For \(short(to)), from \(date(at))"
        case .secret(let to, let back): name = "Against a secret"; under = "For \(short(to)), back after \(date(back))"
        case .several(let n, let m): name = "Several approvals"; under = "\(n) of \(m) must agree"
        }
        return Row(title: name, under: under, figure: money(l.value), go: l.claimable ? { nav.open(.confirm(Ask(title: "Claim", what: .act(.claim(note: l.note)), note: "The coins move to your balance.", verb: "Claim"))) } : nil)
    }
}

struct ContractPage: View {
    let id: String
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var c: ContractInfo?; @State private var problem: String?; @State private var next = ""; @State private var more = false
    var body: some View { Page {
        Head(c?.name ?? "Contract", "programs"); Small("Number \(short(id))"); Problem(problem)
        if let x = c {
            Soft(changing(x.canChange)); Rows(title: "It holds", rows: x.holds); Rows(title: "Its terms", rows: x.terms); Rows(title: "Its data", rows: x.state); Promises(list: x.promises)
            if let at = x.nextFromMs { Notice("New rules are announced. They can take effect from \(date(at)). Take your coins out before then if you do not agree.") }
            Section_("What you can do"); ForEach(x.actions, id: \.self) { a in Row(title: plainName(name: a.name), under: a.needs.isEmpty ? nil : "Needs " + a.needs.map { plainName(name: $0.name).lowercased() }.joined(separator: ", ")) { nav.open(.call(x, a)) } }
            if more { rest(x) } else { Press("More", .quiet) { more = true } }
        }
    // Again with every new block: others use it too.
    }.task(id: model.shown.height) { model.run({ try $0.contractInfo(contract: id) }) { r in switch r { case .success(let x): c = x; problem = nil; case .failure(let e): problem = words(e) } } } }
    @ViewBuilder private func rest(_ x: ContractInfo) -> some View {
        Buttons { Press("Copy contract number") { UIPasteboard.general.string = x.id }; Press("Copy code number") { UIPasteboard.general.string = x.code } }
        if x.canChange {
            Section_("Change its rules"); Soft("Only whoever may change the contract can do this.")
            if let at = x.nextFromMs { Buttons { if at <= nowMs() { Press("Use the new rules") { change("Use the new rules", .activate, "Everyone who uses this contract gets the new rules.") } }; Press("Take the announcement back") { change("Take the announcement back", .withdraw, "The rules stay as they are.") } } }
            else { Field("Number of the new code", $next); Press("Announce new rules") { change("Announce new rules", .announce(code: next.trimmingCharacters(in: .whitespacesAndNewlines)), "The waiting time begins once it is final.") }.disabled(next.isEmpty) }
        }
    }
    private func change(_ title: String, _ to: ContractChange, _ note: String) { nav.open(.confirm(Ask(title: title, what: .act(.changeContract(contract: id, change: to)), note: note, verb: title))) }
}

/// One entry for each value the code asks for. Times are kept as BHRAM Script
/// writes them: "1767225600000 ms".
private struct Needs: View {
    let all: [NamedValue]; @Binding var given: [String]
    static func blank(_ all: [NamedValue]) -> [String] { all.map { $0.kind == "Bool" ? "false" : $0.kind == "Time" ? "\(nowMs() + 86_400_000) ms" : "" } }
    static func filled(_ all: [NamedValue], _ given: [String]) throws -> [String] { try zip(all, given).map { n, t in let t = t.trimmingCharacters(in: .whitespacesAndNewlines); if t.isEmpty { throw Told("Fill in \"\(plainName(name: n.name))\".") }; return t } }
    var body: some View { ForEach(Array(all.enumerated()), id: \.offset) { i, n in if i < given.count { one(n, $given[i]) } } }
    @ViewBuilder private func one(_ n: NamedValue, _ v: Binding<String>) -> some View {
        let name = plainName(name: n.name)
        if n.kind == "Bool" { Tick(name, Binding(get: { v.wrappedValue == "true" }, set: { v.wrappedValue = $0 ? "true" : "false" })) }
        else if n.kind == "Time" { DatePicker(name, selection: Binding(get: { Date(timeIntervalSince1970: (Double(v.wrappedValue.dropLast(3)) ?? 0) / 1000) }, set: { v.wrappedValue = "\(UInt64(max(0, $0.timeIntervalSince1970 * 1000))) ms" })).font(mona(15)).foregroundStyle(C.soft).tint(C.gold).padding(.vertical, 6) }
        else if (n.kind.hasPrefix("Coin<") || n.kind.hasPrefix("Amount<")), n.kind.hasSuffix(">") { Amount(value: v, label: name, hint: "An amount of \(n.kind.dropLast().split(separator: "<").last ?? "")") }
        else if n.kind == "Key" { Field(name, v, hint: "An address, bhr1…", lines: 2) }
        else { Field(name, v, hint: "Written as in BHRAM Script: \(n.kind)") }
    }
}

struct NewContractView: View {
    let c: ContractCode
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var given: [String]; @State private var assets: [String]; @State private var budget = ""; @State private var problem: String?; @State private var busy = false
    init(c: ContractCode) { self.c = c; _given = State(initialValue: Needs.blank(c.create.needs)); _assets = State(initialValue: c.openAssets.map { _ in "" }) }
    var body: some View { Page {
        // The bytes are only here while the code is not on the network yet.
        if !c.package.isEmpty {
            Head("Publish \(c.name)", "programs", "This contract is not on the network yet. Publish it once; then you and everyone else can start it. It cannot be taken back.")
            Fact("Size", "\(c.bytes) bytes"); Fact("Fee for publishing", money(c.publishFee)); Fact("Actions", c.actions.map { plainName(name: $0.name) }.joined(separator: ", ")); Fact("Code number", short(c.id))
            Promises(list: c.promises); Soft(changing(c.canChange))
            Buttons { Press("Review", .primary) { nav.open(.confirm(Ask(title: "Publish \(c.name)", what: .act(.publishCode(package: c.package)), facts: [["Code", short(c.id)]], note: "Once it is final, it appears under your published code, ready to start.", verb: "Publish"))) }; Press("Copy code number") { UIPasteboard.general.string = c.id } }
        } else {
            Head("Start \(c.name)", "programs", changing(c.canChange))
            ForEach(Array(c.openAssets.enumerated()), id: \.offset) { i, n in Field("Asset \(n)", $assets[i], hint: "Empty for BHRAM, or the number of an asset.") }
            Needs(all: c.create.needs, given: $given); Amount(value: $budget, label: "BHRAM it may use at most", hint: "Leave empty to let BHRAM work it out. What is not used comes straight back.")
            Promises(list: c.promises); Problem(problem)
            Press(busy ? "Trying it out" : "Review", .primary) { busy = true; problem = nil; let (g, a, b) = (given, assets, budget)
                model.run({ try $0.writeStart(code: c.id, assets: a, values: Needs.filled(c.create.needs, g), budget: b) }) { r in busy = false; switch r { case .success(let x): nav.open(.confirm(Ask(title: "Start \(c.name)", what: .act(x), note: changing(c.canChange), verb: "Start"))); case .failure(let e): problem = words(e) } } }.disabled(busy)
        }
    } }
}

struct CallPage: View {
    let c: ContractInfo, a: ContractAction
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var given: [String]; @State private var budget = ""; @State private var slip: UInt16 = 0; @State private var more = false; @State private var problem: String?; @State private var busy = false
    init(c: ContractInfo, a: ContractAction) { self.c = c; self.a = a; _given = State(initialValue: Needs.blank(a.needs)) }
    var body: some View { Page {
        Head(plainName(name: a.name), "programs", "\(c.name), contract \(short(c.id)). The next step shows what this would change for you; nothing happens before you confirm.")
        Needs(all: a.needs, given: $given)
        if more { Amount(value: $budget, label: "BHRAM it may use at most", hint: "Leave empty to let BHRAM work it out. What is not used comes straight back."); Choice("It may turn out worse than shown by", [(UInt16(0), "Not at all"), (50, "0.5%"), (100, "1%"), (300, "3%")], $slip) }
        else { Press("More", .quiet) { more = true } }
        Problem(problem)
        Press(busy ? "Trying it out" : "Review", .primary) { busy = true; problem = nil; let (g, b, s) = (given, budget, slip)
            model.run({ try $0.writeCall(contract: c.id, call: a.name, values: Needs.filled(a.needs, g), budget: b, slipBps: s) }) { r in busy = false; switch r { case .success(let x): nav.open(.confirm(Ask(title: plainName(name: a.name), what: .act(x), facts: [["Contract", c.name]], verb: "Confirm"))); case .failure(let e): problem = words(e) } } }.disabled(busy)
    } }
}

struct SendAssetView: View {
    let a: AssetItem
    @EnvironmentObject var model: AppModel; @EnvironmentObject var nav: Nav
    @State private var to = "", amount = ""; @State private var problem: String?
    var body: some View { let name = a.symbol.isEmpty ? short(a.id) : a.symbol; Page {
        Head("Send \(name)", "send", "Number \(short(a.id)). Names can be copied, numbers cannot.")
        Field("To", $to, lines: 2); Amount(value: $amount, hint: "You have \(a.amount)"); Problem(problem)
        Press("Review", .primary) { let (t, n) = (to.trimmingCharacters(in: .whitespacesAndNewlines), amount.trimmingCharacters(in: .whitespaces))
            model.run({ try $0.writeAssetSend(asset: a.id, amount: n, to: t) }) { r in switch r { case .success(let x): nav.open(.confirm(Ask(title: "Send \(name)", what: .act(x), facts: [["To", short(t)], ["Amount", "\(n) \(name)"]], note: "This cannot be taken back.", verb: "Send"))); case .failure(let e): problem = words(e) } } }
    } }
}

/// What a call changes, at worst. The network refuses it if it would be worse.
struct CallFacts: View {
    let c: CallView
    var body: some View {
        if !c.changes.isEmpty { Section_("What it changes for you") }
        ForEach(c.changes, id: \.self) { x in Fact(x.gives ? "Leaves at most" : "Comes at least", "\(x.amount) \(x.symbol.isEmpty ? "asset" : x.symbol)\(x.asset.map { " (\(short($0)))" } ?? "")") }
        if c.signsInside { Problem("The contract sees your signature and may act on it, as its rules say.") }
        if !c.with.isEmpty { Small("Also has to sign: \(c.with.map(short).joined(separator: ", "))\(c.untilMs.map { ", before " + date($0) } ?? "")") }
    }
}
