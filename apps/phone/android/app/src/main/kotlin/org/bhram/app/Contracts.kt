package org.bhram.app

import androidx.compose.runtime.*
import androidx.compose.ui.unit.dp
import org.bhram.core.*
import org.bhram.logic.Told
import org.bhram.logic.words

/** Values come as BHRAM Script writes them; times and addresses read better
 * this way. */
fun readable(v: String): String {
    val ms = Regex("(\\d{12,14}) ms").matchEntire(v)?.groupValues?.get(1)?.toULongOrNull()
    return if (ms != null) date(ms) else plainValue(v)
}
private fun changing(can: Boolean) = if (can) "Its rules can be replaced after a public waiting time." else "Its rules can never change."
@Composable private fun Rows(title: String, rows: List<NamedValue>) { if (rows.isNotEmpty()) { Section(title); rows.forEach { Fact(plainName(it.name), readable(it.value ?: "")) } } }
@Composable private fun Promises(list: List<String>) { if (list.isNotEmpty()) { Section("It promises"); Small("The network checks these at every use and refuses whatever breaks them."); list.forEach { Text(it) } } }

@Composable fun Contracts(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return
    var form by remember { mutableStateOf<String?>(null) }; var number by remember { mutableStateOf("") }; var ready by remember { mutableStateOf("escrow") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    var to by remember { mutableStateOf("") }; var amount by remember { mutableStateOf("") }; var days by remember { mutableStateOf("") }; var watch by remember { mutableStateOf("") }
    val names = remember { mutableStateMapOf<String, ContractInfo>() }
    // Named as soon as the node answers; the numbers are there at once.
    LaunchedEffect(v.contracts) { for (c in v.contracts) if (c !in names) app.model.run({ it.contractInfo(c) }, app.onMain { r -> r.onSuccess { names[c] = it } }) }
    fun <T> ask(work: (PhoneWallet) -> T, then: (T) -> Unit) { busy = true; problem = null; app.model.run(work, app.onMain { r -> busy = false; r.fold(then) { problem = words(it) } }) }
    val open = rememberOpenFile { f -> ask({ try { openCode(f, false) } catch (_: PhoneException) { openCode(f, true) } }) { nav.open(Over.NewContract(it)) } }
    fun toggle(f: String) { form = if (form == f) null else f; problem = null; number = "" }
    Page {
        Head("Contracts", "programs", "Coins that follow rules written in BHRAM Script. Every computer on the network enforces them; nobody can waive them, not even you.")
        Buttons { Primary("New contract") { toggle("new") }; Plain("Open a contract") { toggle("open") } }
        if (form == "new") { Choice("Ready contracts", remember { readyContracts().map { it.id to it.name } }, ready) { ready = it; number = "" }
            Field("Or the number of published code", number, { number = it }, "64 letters and digits"); Problem(problem)
            // Published code is asked for first: then it can be started at once.
            Buttons { Primary(if (busy) "One moment" else "Continue", !busy) { val n = number.trim(); val r = ready
                ask({ w -> if (n.isNotEmpty()) w.contractCode(n) else { val c = readyContract(r); try { w.contractCode(c.id) } catch (_: PhoneException) { c } } }) { nav.open(Over.NewContract(it)) } }; Quiet("Open a file of your own") { open() } } }
        if (form == "open") { Field("Contract number", number, { number = it }, "Whoever made the contract can give it to you. It joins your list once you use it."); Problem(problem)
            Buttons { Primary(if (busy) "Looking for it" else "Open", !busy && number.isNotBlank()) { val n = number.trim(); ask({ it.contractInfo(n) }) { nav.open(Over.Contract(it.id)) } } } }
        Section("Your contracts"); if (v.contracts.isEmpty()) Soft("None yet.")
        for (c in v.contracts) { val i = names[c]; Line(i?.name ?: "Contract", if (i?.next != null) "New rules are announced" else "Number ${shortAddress(c)}", i?.holds?.joinToString(", ") { readable(it.value ?: "") } ?: "", sign = { Emblem("programs", size = 28.dp) }) { nav.open(Over.Contract(c)) } }
        if (v.assets.isNotEmpty()) { Section("Assets from contracts"); for (a in v.assets) Line(a.symbol.ifEmpty { "No name" }, "Number ${shortAddress(a.id)}. Names can be copied, numbers cannot.", a.amount) { nav.open(Over.SendAsset(a)) } }
        if (v.codes.isNotEmpty()) { Section("Code you published"); for (c in v.codes) Line(c.name, "Code ${shortAddress(c.id)}. Touch to start one") { ask({ it.contractCode(c.id) }) { nav.open(Over.NewContract(it)) } }; if (form == null) Problem(problem) }

        Section("Coins with a condition"); if (v.locks.isEmpty()) Soft("None.")
        for (l in v.locks) { val w = l.what
            Line(when (w) { is LockKind.Until -> "Not before a date"; is LockKind.Secret -> "Against a secret"; is LockKind.Several -> "Several approvals" },
                when (w) { is LockKind.Until -> if (l.claimable) "Yours now. Touch to take them" else "For ${shortAddress(w.to)}, from ${date(w.atMs)}"; is LockKind.Secret -> "For ${shortAddress(w.to)}, back after ${date(w.backMs)}"; is LockKind.Several -> "${w.needed} of ${w.members} must agree" }, money(l.value),
                onClick = if (l.claimable) ({ nav.open(Over.Confirm("Claim", WalletAction.Claim(l.note), emptyList(), "The coins move to your balance.", "Claim")) }) else null) }
        if (form == "lock") { Field("To", to, { to = it }, "Leave empty to lock coins for yourself.", lines = 2); Amount(amount, { amount = it }); Field("Days from now", days, { days = it.filter(Char::isDigit) }, keyboard = androidx.compose.ui.text.input.KeyboardType.Number); Problem(problem)
            Buttons { Primary("Review") { ask({ w -> Triple(if (to.isBlank()) null else w.readRequest(to).also { if (it.`private`) throw Told("Coins can be locked only for a public address.") }.to, parseAmount(amount), days.toULongOrNull()?.takeIf { it in 1uL..36500uL } ?: throw Told("Choose 1 to 36500 days.")) }) { (who, sum, d) ->
                val at = now() + d * 86_400_000uL; nav.open(Over.Confirm("Lock until a date", WalletAction.LockUntil(who, sum, at), listOf("For" to (who?.let(::shortAddress) ?: "yourself"), "Until" to date(at)), "Nobody can move these coins before ${date(at)}, not even you.", "Lock")) } }; Quiet("Close") { form = null } } }
        else Buttons { Plain("Lock until a date") { toggle("lock") } }
        Section("Coins locked for you"); Watch(activity, "Their address", "Coins they locked or set aside for you then appear in the list.", watch) { watch = it }
        Section("What a contract can do")
        Term("It can", "Hold coins, pay by its rules, make its own tokens and remember its own data. Its rules are public and read the same for everyone.")
        Term("It cannot", "Create or copy BHRAM, reach your balance, or change its rules unless it said so from the start, with a waiting time you can see.")
        Term("Before you use one", "Read what it says about itself. The network enforces a bad rule as strictly as a good one.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}

@Composable fun ContractPage(activity: MainActivity, nav: Nav, id: String) {
    val app = activity.app; var c by remember { mutableStateOf<ContractInfo?>(null) }; var problem by remember { mutableStateOf<String?>(null) }; var next by remember { mutableStateOf("") }; var more by remember { mutableStateOf(false) }
    // Again with every new block: others use it too.
    LaunchedEffect(id, app.state.height) { app.model.run({ it.contractInfo(id) }, app.onMain { r -> r.fold({ c = it; problem = null }, { problem = words(it) }) }) }
    Page {
        val x = c; Head(x?.name ?: "Contract", "programs"); Small("Number ${shortAddress(id)}"); Problem(problem)
        if (x != null) {
            Soft(changing(x.canChange)); Rows("It holds", x.holds); Rows("Its terms", x.terms); Rows("Its data", x.state); Promises(x.promises)
            x.nextFromMs?.let { Notice("New rules are announced. They can take effect from ${date(it)}. Take your coins out before then if you do not agree.") }
            Section("What you can do"); for (a in x.actions) Line(plainName(a.name), if (a.needs.isEmpty()) null else "Needs ${a.needs.joinToString(", ") { plainName(it.name).lowercase() }}") { nav.open(Over.Call(x, a)) }
            if (more) {
                Buttons { Plain("Copy contract number") { copy(activity, x.id) }; Plain("Copy code number") { copy(activity, x.code) } }
                if (x.canChange) { Section("Change its rules"); Soft("Only whoever may change the contract can do this.")
                    fun change(title: String, a: ContractChange, note: String) = nav.open(Over.Confirm(title, WalletAction.ChangeContract(x.id, a), emptyList(), note, title))
                    val at = x.nextFromMs
                    if (at == null) { Field("Number of the new code", next, { next = it }); Buttons { Plain("Announce new rules", next.isNotBlank()) { change("Announce new rules", ContractChange.Announce(next.trim()), "The waiting time begins once it is final.") } } }
                    else Buttons { if (at <= now()) Plain("Use the new rules") { change("Use the new rules", ContractChange.Activate, "Everyone who uses this contract gets the new rules.") }; Plain("Take the announcement back") { change("Take the announcement back", ContractChange.Withdraw, "The rules stay as they are.") } } }
            } else Buttons { Quiet("More") { more = true } }
        }
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}

/** One entry for each value the code asks for. */
@Composable private fun Needs(all: List<NamedValue>, given: MutableList<String>) = all.forEachIndexed { i, n ->
    val of = Regex("(?:Coin|Amount)<(.+)>").matchEntire(n.kind)?.groupValues?.get(1)
    when {
        n.kind == "Bool" -> Tick(plainName(n.name), given[i] == "true") { given[i] = "$it" }
        n.kind == "Time" -> Field(plainName(n.name), given[i], { given[i] = it }, "Day and time, such as 2027-01-31 18:00.")
        of != null -> Amount(given[i], { given[i] = it }, plainName(n.name), "An amount of $of")
        n.kind == "Key" -> Field(plainName(n.name), given[i], { given[i] = it }, "An address, bhr1…", lines = 2)
        else -> Field(plainName(n.name), given[i], { given[i] = it }, "Written as in BHRAM Script: ${n.kind}")
    }
}
private fun filled(all: List<NamedValue>, given: List<String>): List<String> = all.mapIndexed { i, n ->
    val t = given[i].trim(); if (t.isEmpty()) throw Told("Fill in \"${plainName(n.name)}\".")
    if (n.kind != "Time") t else try { "${java.time.LocalDateTime.parse(t.replace(' ', 'T')).atZone(java.time.ZoneId.systemDefault()).toInstant().toEpochMilli()} ms" } catch (_: java.time.format.DateTimeParseException) { throw Told("Write \"${plainName(n.name)}\" as 2027-01-31 18:00.") }
}
private fun blank(all: List<NamedValue>) = all.map { if (it.kind == "Bool") "false" else "" }

@Composable fun NewContract(activity: MainActivity, nav: Nav, c: ContractCode) {
    val app = activity.app; val given = remember { mutableStateListOf(*blank(c.create.needs).toTypedArray()) }; val assets = remember { mutableStateListOf(*Array(c.openAssets.size) { "" }) }
    var budget by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    // The bytes are only here while the code is not on the network yet.
    val fresh = c.`package`.isNotEmpty()
    Page {
        if (fresh) {
            Head("Publish ${c.name}", "programs", "This contract is not on the network yet. Publish it once; then you and everyone else can start it. It cannot be taken back.")
            Fact("Size", "${c.bytes} bytes"); Fact("Fee for publishing", money(c.publishFee)); Fact("Actions", c.actions.joinToString(", ") { plainName(it.name) }); Fact("Code number", shortAddress(c.id))
            Promises(c.promises); Soft(changing(c.canChange))
            Buttons { Primary("Review") { nav.open(Over.Confirm("Publish ${c.name}", WalletAction.PublishCode(c.`package`), listOf("Code" to shortAddress(c.id)), "Once it is final, it appears under your published code, ready to start.", "Publish")) }; Plain("Copy code number") { copy(activity, c.id) }; Quiet("Back", onClick = nav.back) }
        } else {
            Head("Start ${c.name}", "programs", changing(c.canChange))
            c.openAssets.forEachIndexed { i, n -> Field("Asset $n", assets[i], { assets[i] = it }, "Empty for BHRAM, or the number of an asset.") }
            Needs(c.create.needs, given); Amount(budget, { budget = it }, "BHRAM it may use at most", "Leave empty to let BHRAM work it out. What is not used comes straight back.")
            Promises(c.promises); Problem(problem)
            Buttons { Primary(if (busy) "Trying it out" else "Review", !busy) { busy = true; problem = null
                app.model.run({ it.writeStart(c.id, assets.toList(), filled(c.create.needs, given), budget) }, app.onMain { r -> busy = false; r.fold({ nav.open(Over.Confirm("Start ${c.name}", it, emptyList(), changing(c.canChange), "Start")) }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
        }
    }
}

@Composable fun CallPage(activity: MainActivity, nav: Nav, c: ContractInfo, a: ContractAction) {
    val app = activity.app; val given = remember { mutableStateListOf(*blank(a.needs).toTypedArray()) }; var budget by remember { mutableStateOf("") }; var slip by remember { mutableStateOf(0) }; var more by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    Page {
        Head(plainName(a.name), "programs", "${c.name}, contract ${shortAddress(c.id)}. The next step shows what this would change for you; nothing happens before you confirm.")
        Needs(a.needs, given)
        if (more) { Amount(budget, { budget = it }, "BHRAM it may use at most", "Leave empty to let BHRAM work it out. What is not used comes straight back.")
            Choice("It may turn out worse than shown by", listOf(0 to "Not at all", 50 to "0.5%", 100 to "1%", 300 to "3%"), slip) { slip = it } } else Quiet("More") { more = true }
        Problem(problem)
        Buttons { Primary(if (busy) "Trying it out" else "Review", !busy) { busy = true; problem = null
            app.model.run({ it.writeCall(c.id, a.name, filled(a.needs, given), budget, slip.toUShort()) }, app.onMain { r -> busy = false; r.fold({ nav.open(Over.Confirm(plainName(a.name), it, listOf("Contract" to c.name), null, "Confirm")) }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
    }
}

@Composable fun SendAsset(activity: MainActivity, nav: Nav, a: AssetItem) {
    val app = activity.app; val name = a.symbol.ifEmpty { shortAddress(a.id) }; var to by remember { mutableStateOf("") }; var amount by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        Head("Send $name", "send", "Number ${shortAddress(a.id)}. Names can be copied, numbers cannot.")
        Field("To", to, { to = it }, lines = 2); Amount(amount, { amount = it }, hint = "You have ${a.amount}"); Problem(problem)
        Buttons { Primary("Review") { app.model.run({ it.writeAssetSend(a.id, amount, to) }, app.onMain { r -> r.fold({ nav.open(Over.Confirm("Send $name", it, listOf("To" to shortAddress(to.trim()), "Amount" to "${amount.trim()} $name"), "This cannot be taken back.", "Send")) }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
    }
}

/** What a call changes, at worst. The network refuses it if it would be worse. */
@Composable fun CallFacts(c: CallView) {
    if (c.changes.isNotEmpty()) Section("What it changes for you")
    for (x in c.changes) Fact(if (x.gives) "Leaves at most" else "Comes at least", "${x.amount} ${x.symbol.ifEmpty { "asset" }}${x.asset?.let { " (${shortAddress(it)})" } ?: ""}")
    if (c.signsInside) Problem("The contract sees your signature and may act on it, as its rules say.")
    if (c.with.isNotEmpty()) Small("Also has to sign: ${c.with.joinToString(", ") { shortAddress(it) }}${c.untilMs?.let { ", before ${date(it)}" } ?: ""}")
}
