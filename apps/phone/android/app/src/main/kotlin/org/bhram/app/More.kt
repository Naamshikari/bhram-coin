package org.bhram.app

import androidx.compose.runtime.*
import org.bhram.core.*
import org.bhram.logic.words

@Composable fun Settings(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return; var after by remember { mutableStateOf(app.lockAfter) }; var telling by remember { mutableStateOf(app.notices.on && app.notices.allowed) }
    Page {
        Head("Settings", "settings")
        Section("Wallet")
        Line("Code", "Opens the wallet on this phone") { nav.open(Over.Code) }
        Line("Backup", if (v.info.backedUp) "24 words, split backup, encrypted copy" else "Your 24 words are not checked yet", bad = !v.info.backedUp) { nav.open(Over.Backup) }
        Line("Recovery", "Take a wallet over with its backup key if its main key is lost or stolen", v.recoveries.size.takeIf { it > 0 }?.toString() ?: "") { nav.open(Over.Recovery) }
        Choice("Lock automatically", listOf(1 to "After 1 minute", 5 to "After 5 minutes", 15 to "After 15 minutes", 60 to "After 1 hour"), after) { after = it; app.keepLockAfter(it) }
        Section("This phone")
        Fact("Wallet file", if (app.vault.asksForOwner) "opens only for you" else "not bound to a screen lock"); Fact("Security chip", if (app.model.chip != null) "signs offline cash" else "not used yet")
        Tick("Tell me while the app is closed", telling) { want ->
            if (want) activity.need(if (android.os.Build.VERSION.SDK_INT >= 33) listOf(android.Manifest.permission.POST_NOTIFICATIONS) else emptyList()) { yes -> telling = yes; app.notices.turn(yes); if (yes) app.model.refreshSoon() }
            else { telling = false; app.notices.turn(false) }
        }
        Small("Payments to you, coins leaving a vault, somebody taking the wallet over, and the last moment to settle offline cash. There is no server behind it: Android lets the app ask your node about every half hour, less often when the phone sleeps, and never after a forced stop. Private payments cannot be noticed while the wallet is locked. Your address is kept readable on this phone for it, no key.")
        if (app.onion != null) Small("Through Tor only the dates work: connecting takes longer than Android gives an app in the background.")
        Small("The size of the text follows the settings of this phone.")
        Section("About"); Line("BHRAM ${BuildConfig.VERSION_NAME}", "What protects your coins, and what does not") { nav.open(Over.About) }
        Small("BHRAM does not look for updates by itself. Get new versions from where you got this one.")
        Small("Network: ${app.model.wallet.networkNumber()}")
        Buttons { Plain("Lock now") { app.model.lock() }; Quiet("Back", onClick = nav.back) }
    }
}

private enum class Step { Menu, Words, Check, Parts }
@Composable fun Backup(activity: MainActivity, nav: Nav) {
    val app = activity.app
    var at by remember { mutableStateOf(Step.Menu) }; var code by remember { mutableStateOf("") }; var phrase by remember { mutableStateOf("") }; var parts by remember { mutableStateOf(emptyList<String>()) }; var kind by remember { mutableStateOf(3) }
    var filePassword by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var news by remember { mutableStateOf<String?>(null) }
    val save = rememberSaveFile { ok -> news = if (ok) "Saved. The file is as safe as its password." else null; if (!ok) problem = "The file could not be saved." }
    fun <T> with(work: (PhoneWallet) -> T, next: (T) -> Unit) { problem = null; app.model.run(work, app.onMain { r -> r.fold({ code = ""; next(it) }, { problem = words(it) }) }) }
    Page {
        when (at) {
            Step.Menu -> {
                Title("Backup"); Soft("The 24 words restore your coins on any phone or computer. Offline cash is not in any backup: it lives on this phone alone.")
                Field("Your code", code, { code = it }, secret = true); Problem(problem)
                Section("On paper"); Buttons { Primary("Show my 24 words") { with({ it.reveal(code) }) { phrase = it; at = Step.Words } } }
                Section("Split backup"); Soft("The words cut into parts, so no single place holds them all. Keep them in different places or with people who do not meet."); Choice("How many", listOf(3 to "3 parts, any 2 bring it back", 5 to "5 parts, any 3 bring it back"), kind) { kind = it }
                Buttons { Plain("Make parts") { val total = kind; with({ it.revealShares(code, (total / 2 + 1).toUByte(), total.toUByte()) }) { parts = it; at = Step.Parts } } }
                Section("A file"); Soft("Holds the words and your notes and payment list, locked by a password of its own."); Field("Password for the file", filePassword, { filePassword = it }, secret = true)
                Buttons { Plain("Save the file") { news = null; with({ it.exportBackup(code, filePassword) }) { filePassword = ""; save(it) } } }; news?.let { Text(it) }
                Buttons { Quiet("Back", onClick = nav.back) }
            }
            Step.Words -> { WordList(phrase); Buttons { Primary("Check my paper") { at = Step.Check }; Quiet("Done") { phrase = ""; nav.back() } } }
            Step.Check -> CheckWords(activity, phrase, { at = Step.Words }) { phrase = ""; app.model.refreshSoon(); nav.done("Checked. Keep the paper safe.") }
            Step.Parts -> { Title("Your parts"); Soft(if (parts.size == 3) "Write each part on its own paper. Any 2 of them bring the wallet back; one alone reveals nothing." else "Write each part on its own paper. Any 3 of them bring the wallet back; 2 together reveal nothing."); parts.forEachIndexed { i, p -> Section("Part ${i + 1}"); Text(p) }; Buttons { Primary("Done") { parts = emptyList(); nav.back() } } }
        }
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

/** Somebody uses the backup key of this wallet. Loud, above every page. */
@Composable fun Alarm(t: Takeover?, stop: () -> Unit) {
    if (t == null || t.state == TakeoverState.NOTHING) return
    val to = t.newOwner?.let(::shortAddress) ?: ""
    androidx.compose.foundation.layout.Column(androidx.compose.ui.Modifier.alarm()) {
        if (t.state == TakeoverState.IN_FORCE) Problem("This wallet has a new owner. Its rights passed to $to. The keys here open nothing any more.")
        else { Problem("Someone is taking this wallet over. On ${t.atMs?.let(::date)} everything in it passes to $to. If this is not you, stop it now, then move your coins to a new wallet: whoever did this has your 24 words."); Primary("Stop it", onClick = stop) }
    }
}
@Composable fun RecoveryPage(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return
    var phrase by remember { mutableStateOf("") }; var from by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }; var p by remember { mutableStateOf<PaymentPreview?>(null) }
    Page {
        Head("Recovery", "recovery", "Every set of 24 words also holds a backup key that rests on nothing but a hash function. If the normal keys of a wallet are lost or broken, it hands the whole wallet to a new one: this one.")
        for (r in v.recoveries) Line(shortAddress(r.address), when (r.state) { TakeoverState.NOTHING -> "Not on the network yet, or stopped"; TakeoverState.WAITING -> "Yours on ${r.atMs?.let(::date)}"; TakeoverState.IN_FORCE -> if (r.mine && r.left > 0uL) "Yours. Touch to bring the coins here" else "Yours" }, if (r.left > 0uL) money(r.left) else "",
            onClick = if (r.mine && r.left > 0uL) ({ nav.open(Over.Confirm(WalletAction.Collect(r.address), "Bring them here")) }) else null)
        Section("Take a wallet over")
        val d = p
        if (d == null) {
            Field("The 24 words of the other wallet", phrase, { phrase = it }, "They are never stored here. That wallet needs a little public money for the fee.", lines = 4); Problem(problem)
            Buttons { Primary(if (busy) "One moment" else "Review", !busy) { busy = true; problem = null; val t = phrase.trim().lowercase().split(Regex("\\s+")).joinToString(" ")
                app.model.run({ it.prepareRecovery(t) }, app.onMain { r -> busy = false; r.fold({ phrase = ""; p = it }, { problem = words(it) }) }) } }
        } else {
            Said(d.says); Problem(problem)
            Buttons { Primary(if (busy) "One moment" else "Start the recovery", !busy) { busy = true; app.model.run({ it.confirm(d.draft) }, app.onMain { r -> busy = false; r.fold({ app.model.refreshSoon(); nav.done("The seven days start when it is final.") }, { problem = words(it); p = null }) }) }; Quiet("Not now") { p = null } }
        }
        Section("Started somewhere else"); Field("Address of the other wallet", from, { from = it }, lines = 2)
        Buttons { Plain("Look for it") { app.model.run({ it.adopt(from.trim()) }, app.onMain { r -> r.fold({ from = ""; app.model.refreshSoon() }, { problem = words(it) }) }) }; Quiet("Back", onClick = nav.back) }
        Section("How it works"); Small("It takes seven days, and the normal keys can stop it in that time, so a stolen backup key alone takes nothing in silence. If your 24 words are stolen, a recovery does not help: the thief has the same keys. Move your coins to a new wallet at once.")
    }
}
