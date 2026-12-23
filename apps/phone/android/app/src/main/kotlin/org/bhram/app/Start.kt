package org.bhram.app

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import org.bhram.core.NetworkLook
import org.bhram.core.PhoneException
import org.bhram.core.WordAnswer
import org.bhram.core.lookAtInvitation
import org.bhram.core.shortAddress
import org.bhram.logic.words
import java.security.SecureRandom

const val CODE_HINT = "At least 10 digits, or a few unrelated words. It opens the wallet on this phone. Nobody can reset it."

private enum class First { Hello, New, Words, Check, Old }

@Composable
fun Start(activity: MainActivity, instead: Boolean = false, back: () -> Unit = {}, onReady: () -> Unit) {
    val app = activity.app
    // `instead`: only bring another wallet back, in the place of a locked one.
    var at by remember { mutableStateOf(if (instead) First.Old else First.Hello) }
    fun home() { if (instead) back() else at = First.Hello }
    var phrase by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var code by remember { mutableStateOf("") }; var again by remember { mutableStateOf("") }
    BackHandler(at == First.New || at == First.Old) { problem = null; home() }
    fun safely(work: ((Result<*>) -> Unit) -> Unit, next: () -> Unit) {
        if (code != again) { problem = "The two codes are not the same."; return }
        busy = true; problem = null
        app.vault.openFor(activity) { no ->
            if (no != null) { busy = false; problem = no; return@openFor }
            work(app.onMain { r -> busy = false; r.fold({ code = ""; again = ""; next() }, { problem = words(it) }) })
        }
    }
    Page {
        when (at) {
            First.Hello -> {
                Image(painterResource(R.drawable.coin), null, Modifier.size(132.dp)); Gap(28.dp)
                Title("Money that is yours")
                Soft("No company holds it and nobody can take it back from you. That also means nobody can restore it for you: 24 words are the only way back in.")
                if (!app.vault.phoneIsLocked()) Problem("This phone has no screen lock. Set one first: without it, anyone who holds the phone gets one step closer to your coins.")
                Buttons { Primary("Create a wallet") { at = First.New }; Plain("I have 24 words") { at = First.Old } }
                Others(activity)
                if (app.invitation != null) { Gap(); Small("On the network ${app.model.wallet.networkNumber()}") }
                if (app.mayLeave) Quiet("Join another network") { app.leave() }
            }
            First.New -> {
                Title("Choose a code"); Soft(CODE_HINT)
                Field("Code", code, { code = it }, secret = true); Field("Code again", again, { again = it }, secret = true)
                Problem(problem)
                Buttons { Primary(if (busy) "One moment" else "Create", !busy) { safely({ d -> app.model.create(code) { r -> r.onSuccess { phrase = it }; d(r) } }) { at = First.Words } }; Quiet("Back") { at = First.Hello } }
            }
            First.Words -> { WordList(phrase); Buttons { Primary("I have written them down") { at = First.Check } }; Small("Never photograph them or type them into anything but a BHRAM wallet.") }
            First.Check -> CheckWords(activity, phrase, { at = First.Words }) { phrase = ""; onReady() }
            First.Old -> Restore(instead, busy, problem, code, { code = it }, again, { again = it }, { problem = null; home() }) { text, file, filePassword ->
                val m = app.model
                when {
                    file != null -> safely({ d -> m.import(file, filePassword, code, d) }, onReady)
                    // Parts of a split backup are longer lines, one below the other.
                    text.trim().lines().count { it.isNotBlank() } > 1 -> safely({ d -> m.restoreShares(code, text.trim().lines().filter { it.isNotBlank() }, d) }, onReady)
                    else -> safely({ d -> m.restore(code, text.trim().lowercase().split(Regex("\\s+")).joinToString(" "), d) }, onReady)
                }
            }
        }
    }
}

@Composable fun WordList(phrase: String) {
    Title("Your 24 words"); Soft("Write them on paper, in this order. Whoever has them has your coins.")
    Gap(8.dp)
    val w = phrase.split(" ")
    Row { for (half in w.withIndex().chunked(12)) Column(Modifier.weight(1f)) { for ((i, t) in half) Row(Modifier.padding(vertical = 5.dp)) { Small("${i + 1}", Modifier.width(30.dp)); Text(t) } } }
}

/** Three of the words, chosen by chance. */
@Composable fun CheckWords(activity: MainActivity, phrase: String, back: () -> Unit, done: () -> Unit) {
    val places = remember { val r = SecureRandom(); generateSequence { r.nextInt(24) }.distinct().take(3).sorted().toList() }
    val answers = remember { mutableStateListOf("", "", "") }
    var problem by remember { mutableStateOf<String?>(null) }
    val app = activity.app
    Title("Check your paper"); Soft("Type these three words from it.")
    places.forEachIndexed { i, p -> Field("Word ${p + 1}", answers[i], { answers[i] = it }) }
    Problem(problem)
    Buttons {
        Primary("Done") { app.model.run({ it.confirmBackup(places.mapIndexed { i, p -> WordAnswer((p + 1).toUInt(), answers[i].trim().lowercase()) }) }, app.onMain { r -> r.fold({ done() }, { problem = words(it) }) }) }
        Quiet("Show them again", onClick = back)
    }
}

@Composable private fun Restore(aside: Boolean, busy: Boolean, problem: String?, code: String, setCode: (String) -> Unit, again: String, setAgain: (String) -> Unit, back: () -> Unit, go: (String, ByteArray?, String) -> Unit) {
    var text by remember { mutableStateOf("") }; var file by remember { mutableStateOf<ByteArray?>(null) }; var filePassword by remember { mutableStateOf("") }
    val pick = rememberOpenFile { file = it }
    Title("Bring your wallet back")
    if (file == null) Field("Your 24 words", text, { text = it }, "Or the parts of a split backup, one per line.", lines = 4)
    else { Soft("Backup file chosen."); Field("Password of the file", filePassword, { filePassword = it }, secret = true) }
    Quiet(if (file == null) "Use a backup file" else "Use the 24 words") { if (file == null) pick() else file = null }
    Section("A code for this phone"); Small(CODE_HINT)
    Field("Code", code, setCode, secret = true); Field("Code again", again, setAgain, secret = true)
    Small("Offline cash stays on the phone that holds it. A restored wallet starts without it.")
    if (aside) Small("The locked wallet stays on this phone, set aside with today's date. You can go back to it from the first screen while BHRAM is locked.")
    Problem(problem)
    Buttons { Primary(if (busy) "One moment" else "Restore", !busy) { go(text, file, filePassword) }; Quiet("Back", onClick = back) }
}

@Composable fun Unlock(activity: MainActivity) {
    val app = activity.app
    var code by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }; var words by remember { mutableStateOf(false) }
    if (words) { Start(activity, true, { words = false }) { words = false }; return }
    Page {
        Image(painterResource(R.drawable.coin), null, Modifier.size(96.dp)); Gap(28.dp)
        Title("Open your wallet"); remember(app.turned) { app.vault.address }?.let { Small(shortAddress(it)) }
        Field("Code", code, { code = it }, secret = true)
        Problem(problem)
        Buttons { Primary(if (busy) "One moment" else "Open", !busy && code.isNotEmpty()) {
            busy = true; problem = null
            app.vault.open(activity) { no ->
                if (no != null) { busy = false; problem = no; return@open }
                app.model.unlock(code, app.onMain { r -> busy = false; code = ""; r.onFailure { problem = words(it); app.vault.close() } })
            }
        }; Quiet("Use my 24 words instead") { words = true } }
        Others(activity)
    }
}

/** Wallets that were set aside on this phone. */
@Composable fun Others(activity: MainActivity) {
    val app = activity.app; val all = remember(app.turned) { app.vault.others() }; if (all.isEmpty()) return
    var problem by remember { mutableStateOf<String?>(null) }
    Section("Set aside on this phone")
    for (o in all) Line(if (o.address.isEmpty()) "A wallet" else shortAddress(o.address), "Set aside ${date(o.atMs)}. Touch to use this one") { app.model.use(o.name, app.onMain { r -> r.fold({ app.turned++; problem = null }, { problem = words(it) }) }) }
    Small("What such a wallet was paid without internet runs out if it is not opened in time."); Problem(problem)
}

/** Before anything else: which network. Shown until this app belongs to one. */
@Composable fun Join(activity: MainActivity) {
    val app = activity.app
    var entering by remember { mutableStateOf(false) }; var text by remember { mutableStateOf("") }; var seen by remember { mutableStateOf<NetworkLook?>(null) }; var problem by remember { mutableStateOf<String?>(null) }
    fun look(b: ByteArray) { try { seen = lookAtInvitation(b); problem = null } catch (e: PhoneException) { problem = words(e) } }
    val open = rememberOpenFile { look(it) }
    fun back() { problem = null; if (seen != null) seen = null else entering = false }
    BackHandler(entering) { back() }
    val n = seen
    Page {
        if (!entering) {
            Image(painterResource(R.drawable.coin), null, Modifier.size(132.dp)); Gap(28.dp)
            Title("Choose your network."); Soft("Every BHRAM network grows from one first block. Join one with an invitation.")
            Buttons { Primary("I have an invitation") { entering = true } }
            Small("A new network begins on a computer: its first validator approves every payment and has to stay switched on. Start it in BHRAM there, then invite this phone.")
        } else if (n == null) {
            Title("Join a network."); Soft("Ask someone who is already in for an invitation. They find it in BHRAM under Nodes.")
            Field("Invitation", text, { text = it }, lines = 4); Problem(problem)
            Buttons { Primary("Look at it") { if (text.isBlank()) problem = "Paste the invitation first." else look(text.toByteArray()) }; Plain("Open invitation file") { problem = null; open() }; Quiet("Back", onClick = ::back) }
        } else {
            Title(if (n.official == true) "This is the official BHRAM network." else "Is this the network you mean?"); Soft("Coins of one network are worth nothing on another, and a wallet belongs to only one.")
            Small("Network number"); Text(n.number); Fact("Began", date(n.beganMs)); Fact("Founded by", if (n.founders == 1u) "one validator, who may own all of its first coins" else "${n.founders} validators")
            when (n.official) { true -> {}; false -> Problem("This is NOT the official BHRAM network. Join only if you know who runs it and why."); null -> Notice("There is no official network yet. Compare all of the number with the person who invited you, by voice or in person.") }
            Buttons { Primary("Join network") { app.join(n) }; Quiet("Back", onClick = ::back) }
        }
    }
}
