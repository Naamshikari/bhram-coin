package org.bhram.app

import androidx.compose.runtime.*
import org.bhram.core.*
import org.bhram.logic.words

private const val DAY = 86_400_000uL

@Composable fun MoreTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val v = s.view ?: return
    Page {
        Title("More")
        Line("Budgets", "Let someone take a fixed amount, again and again") { nav.open(Over.Budgets) }
        Line("Backup", if (v.info.backedUp) "Your 24 words, a split backup, a file" else "Your 24 words are not checked yet", bad = !v.info.backedUp) { nav.open(Over.Backup) }
        Line("Node", s.node?.substringAfter("://") ?: "None chosen", s.height?.let { "$it" } ?: "") { nav.open(Over.Node) }
        Line("Change code", "The code that opens the wallet on this phone") { nav.open(Over.Code) }
        Line("Coins from the network", "A small amount for everyone, limited per wallet") { nav.open(Over.Confirm("Coins from the network", WalletAction.Faucet(100_000_000uL), emptyList(), null, "Take them")) }
        Line("About", "What protects your coins, and what does not") { nav.open(Over.About) }
        Buttons { Plain("Lock now") { app.model.lock() } }
    }
}

@Composable fun Budgets(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return; val me = v.info.address
    var making by remember { mutableStateOf(false) }; var to by remember { mutableStateOf("") }; var limit by remember { mutableStateOf("") }; var total by remember { mutableStateOf("") }; var days by remember { mutableStateOf("30") }
    var watch by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        Title("Budgets"); Soft("You set coins aside. The other side can take up to a limit in each period; the network enforces it. Good for a subscription, a child or a program that pays for you.")
        val given = v.budgets.filter { it.from == me }; val got = v.budgets.filter { it.to == me }
        if (given.isNotEmpty()) { Section("You gave"); for (b in given) Line("To ${shortAddress(b.to)}", "Up to ${money(b.limit)} every ${span(b.periodMs)}", money(b.left), onClick = if (b.revocable) ({
            nav.open(Over.Confirm("Take the budget back", WalletAction.TakeBack(b.note), emptyList(), "What is left returns to your balance.", "Take back")) }) else null) }
        if (got.isNotEmpty()) { Section("You may take"); for (b in got) Line("From ${shortAddress(b.from)}", if (b.availableNow > 0uL) "Available now" else "Next in ${until(b.nextPeriodMs)}", money(b.availableNow), onClick = if (b.availableNow > 0uL) ({
            nav.open(Over.Confirm("Take from a budget", WalletAction.DrawBudget(b.note, b.availableNow, null), listOf("From" to shortAddress(b.from)), null, "Take")) }) else null) }
        if (making) {
            Section("New budget"); Field("For", to, { to = it }, lines = 2); Amount(limit, { limit = it }, "Limit in each period"); Field("Period in days", days, { days = it.filter(Char::isDigit) }, keyboard = androidx.compose.ui.text.input.KeyboardType.Number); Amount(total, { total = it }, "Set aside in total")
            Problem(problem)
            Buttons { Primary("Review") { app.model.run({ w -> val q = w.readRequest(to); if (q.`private`) throw org.bhram.logic.Told("A budget needs a public address."); Triple(q.to, parseAmount(limit), parseAmount(total)) }, app.onMain { r -> r.fold({ (a, l, t) ->
                val d = days.toULongOrNull()?.takeIf { it in 1uL..3_650uL }
                if (d == null) problem = "Choose 1 to 3650 days." else if (l > t) problem = "The limit is larger than what you set aside."
                else nav.open(Over.Confirm("New budget", WalletAction.SetBudget(Budget(a, l, d * DAY, true, null, emptyList()), t), listOf("For" to shortAddress(a), "Limit" to "${money(l)} every ${span(d * DAY)}"), "You can take back what is left at any time.", "Set budget"))
            }, { problem = words(it) }) }) }; Quiet("Close") { making = false } }
        } else Buttons { Primary("New budget") { making = true; problem = null } }
        Section("A budget for you"); Field("Address of the giver", watch, { watch = it }, "Budgets they set for you then appear here.", lines = 2)
        if (!making) Problem(problem)
        Buttons { Plain("Look for it") { app.model.run({ it.watch(watch.trim()) }, app.onMain { r -> r.fold({ watch = ""; problem = null; app.model.refreshSoon() }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
    }
}

private enum class Step { Menu, Words, Check, Parts }
@Composable fun Backup(activity: MainActivity, nav: Nav) {
    val app = activity.app
    var at by remember { mutableStateOf(Step.Menu) }; var code by remember { mutableStateOf("") }; var phrase by remember { mutableStateOf("") }; var parts by remember { mutableStateOf(emptyList<String>()) }
    var filePassword by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var news by remember { mutableStateOf<String?>(null) }
    val save = rememberSaveFile { ok -> news = if (ok) "Saved. The file is as safe as its password." else null; if (!ok) problem = "The file could not be saved." }
    fun <T> with(work: (PhoneWallet) -> T, next: (T) -> Unit) { problem = null; app.model.run(work, app.onMain { r -> r.fold({ code = ""; next(it) }, { problem = words(it) }) }) }
    Page {
        when (at) {
            Step.Menu -> {
                Title("Backup"); Soft("The 24 words restore your coins on any phone or computer. Offline cash is not in any backup: it lives on this phone alone.")
                Field("Your code", code, { code = it }, secret = true); Problem(problem)
                Section("On paper"); Buttons { Primary("Show my 24 words") { with({ it.reveal(code) }) { phrase = it; at = Step.Words } } }
                Section("Split in three"); Soft("Any two of three parts restore the wallet; one alone says nothing. Give them to people or places that do not meet."); Buttons { Plain("Show the parts") { with({ it.revealShares(code, 2u.toUByte(), 3u.toUByte()) }) { parts = it; at = Step.Parts } } }
                Section("A file"); Soft("Holds the words and your notes and payment list, locked by a password of its own."); Field("Password for the file", filePassword, { filePassword = it }, secret = true)
                Buttons { Plain("Save the file") { news = null; with({ it.exportBackup(code, filePassword) }) { filePassword = ""; save(it) } } }; news?.let { Text(it) }
                Buttons { Quiet("Back", onClick = nav.back) }
            }
            Step.Words -> { WordList(phrase); Buttons { Primary("Check my paper") { at = Step.Check }; Quiet("Done") { phrase = ""; nav.back() } } }
            Step.Check -> CheckWords(activity, phrase, { at = Step.Words }) { phrase = ""; app.model.refreshSoon(); nav.done("Checked. Keep the paper safe.") }
            Step.Parts -> { Title("Three parts"); parts.forEachIndexed { i, p -> Section("Part ${i + 1}"); Text(p) }; Buttons { Primary("Done") { parts = emptyList(); nav.back() } } }
        }
    }
}

@Composable fun NodePage(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state
    var to by remember { mutableStateOf(s.node ?: "") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    Page {
        Title("Node"); Soft("The computer that tells this phone about the network. This phone checks every block and every coin itself: a node can stay silent, it cannot lie to you about your money. It does learn your address and your internet address. Best is your own.")
        s.height?.let { Fact("Newest checked block", "$it") }; s.view?.info?.network?.let { Fact("Network", it) }
        Field("Address", to, { to = it }, "https://, or http:// for a computer in your home", keyboard = androidx.compose.ui.text.input.KeyboardType.Uri); Problem(problem ?: s.trouble)
        Buttons { Primary(if (busy) "One moment" else "Use this node", !busy) { busy = true; app.model.useNode(to, app.onMain { r -> busy = false; r.fold({ to = it; app.keepNode(it); problem = null }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
    }
}
@Composable fun ChangeCode(activity: MainActivity, nav: Nav) {
    val app = activity.app; var old by remember { mutableStateOf("") }; var new by remember { mutableStateOf("") }; var again by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page { Title("Change code"); Small(CODE_HINT); Field("Code now", old, { old = it }, secret = true); Field("New code", new, { new = it }, secret = true); Field("New code again", again, { again = it }, secret = true); Problem(problem)
        Buttons { Primary("Change") { if (new != again) problem = "The two codes are not the same." else app.model.run({ it.changePasscode(old, new) }, app.onMain { r -> r.fold({ nav.done("Code changed.") }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) } }
}
@Composable fun About(nav: Nav) = Page {
    Title("About"); Text("BHRAM ${BuildConfig.VERSION_NAME}")
    Term("Two locks", "The wallet's file is locked by your code and, separately, by a key in this phone's security chip that opens only for you. Someone who copies the file has neither.")
    Term("Two signatures", "Every payment is signed twice, by a classical key and by one built to withstand quantum computers. Both must be right.")
    Term("What it cannot stop", "Someone who has your 24 words, someone who watches you type the code and has your phone, or a phone that is already taken over.")
    Term("Checked by whom", "No outside expert has reviewed this app or the network yet.")
    Buttons { Quiet("Back", onClick = nav.back) }
}
