package org.bhram.app

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.bhram.core.*
import org.bhram.logic.words

fun lineUnder(l: PaymentLine): String = when (l.state) {
    PaymentState.PENDING -> "Pending"; PaymentState.REFUSED -> "Refused. Nothing left your wallet."
    else -> date(l.timeMs)
} + (l.with?.let { ", ${shortAddress(it)}" } ?: "")

@Composable fun MoneyTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val v = s.view ?: return
    Page {
        Small("You have"); Sum(v.balance.available)
        if (v.balance.pending > 0uL) Small("${money(v.balance.pending)} more is in payments that are not final yet")
        val rest = listOfNotNull(v.balance.`private`.takeIf { it > 0uL }?.let { "${money(it)} private" }, (v.balance.staked + v.balance.bonded + v.balance.unbonding).takeIf { it > 0uL }?.let { "${money(it)} staked" }, v.balance.locked.takeIf { it > 0uL }?.let { "${money(it)} in budgets and locks" })
        if (rest.isNotEmpty()) Small("Besides that: ${rest.joinToString(", ")}")
        Problem(s.trouble)
        if (!v.info.backedUp) Line("Your 24 words are not checked yet", "Without them a lost phone is lost money", onClick = { nav.open(Over.Backup) })
        Buttons { Primary("Send") { nav.open(Over.Send()) }; Plain("Receive") { nav.open(Over.Receive()) } }
        Section("Payments")
        if (v.lines.isEmpty()) Soft("Nothing yet. Receive coins, or take some from the network under More.")
        v.lines.take(8).forEach { l -> Line(l.title, lineUnder(l), grouped(l.amount), l.state == PaymentState.REFUSED) { nav.open(Over.Entry(l.id)) } }
        if (v.lines.size > 8) Quiet("All payments") { nav.open(Over.History) }
    }
}
@Composable fun History(activity: MainActivity, nav: Nav) { val v = activity.app.state.view ?: return
    Page { Title("Payments"); v.lines.forEach { l -> Line(l.title, lineUnder(l), grouped(l.amount), l.state == PaymentState.REFUSED) { nav.open(Over.Entry(l.id)) } }; Buttons { Quiet("Back", onClick = nav.back) } }
}
@Composable fun Entry(activity: MainActivity, nav: Nav, id: String) {
    val l = activity.app.state.view?.lines?.find { it.id == id } ?: return
    Page {
        Title(l.title); if (l.amount.isNotEmpty()) { Text("${grouped(l.amount)} BHRAM"); Gap() }
        Fact("State", word(l.state)); Fact(if (l.state == PaymentState.FINAL) "Final since" else "Made", date(l.timeMs))
        l.with?.let { Fact("With", shortAddress(it)) }; l.fee?.let { Fact("Fee", money(it)) }; l.height?.let { Fact("Block", "$it") }
        Fact("Number", shortAddress(l.id))
        if (l.state == PaymentState.PENDING) {
            Gap(); Soft("The same payment is sent again and again until the network decides. It can never be paid twice.")
            l.nodeSaid?.let { Small("The node said: $it") }
            Buttons { Plain("Cancel it") { nav.open(Over.Confirm("Cancel this payment", WalletAction.Cancel(l.id), emptyList(), "The same coins are sent back to yourself. Only one of the two can become final, so it may be too late.", "Cancel payment")) } }
        }
        Buttons { l.with?.let { a -> Plain("Copy address") { copy(activity, a) } }; Quiet("Back", onClick = nav.back) }
    }
}
fun copy(a: MainActivity, text: String) { a.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("BHRAM", text)) }

@Composable fun Send(activity: MainActivity, nav: Nav, start: Over.Send) {
    val app = activity.app
    var to by remember { mutableStateOf(start.request?.to ?: "") }
    var amount by remember { mutableStateOf(start.request?.amount?.let(::formatAmount) ?: "") }
    var note by remember { mutableStateOf(start.request?.note ?: "") }
    var scanning by remember { mutableStateOf(false) }; var problem by remember { mutableStateOf<String?>(null) }; var part by remember { mutableIntStateOf(0) }
    if (scanning) {
        val scanner = remember { CodeScanner(app.model.wallet) }
        Page {
            Title("Scan"); Camera(activity, false, Modifier.fillMaxWidth().aspectRatio(1f)) { t ->
                when (val x = try { scanner.read(t) } catch (_: PhoneException) { return@Camera }) {
                    is Scan.Pay -> { to = x.request.to; x.request.amount?.let { amount = formatAmount(it) }; note = x.request.note ?: note; problem = null; scanning = false }
                    is Scan.Part -> part = x.percent.toInt()
                    is Scan.Offline -> { nav.back(); nav.open(Over.Hand(null)) }
                    is Scan.Other -> problem = x.why
                }
            }
            if (part > 0) Soft("Hold still: $part%"); Problem(problem); Buttons { Quiet("Type it instead") { scanning = false } }
        }
        return
    }
    val hidden = start.`private` || to.trim().startsWith("bhrp1")
    Page {
        Title(if (hidden) "Send privately" else "Send")
        Field(if (hidden) "Private address" else "To", to, { to = it }, lines = 2, tag = "to"); Quiet("Scan a code") { problem = null; scanning = true }
        Amount(amount, { amount = it }, hint = app.state.view?.balance?.let { "You have ${money(if (hidden) it.`private` else it.available)}" })
        Quiet("Everything") { app.model.run({ if (hidden) it.maxPrivate() else it.maxSendable() }, app.onMain { r -> r.fold({ amount = formatAmount(it) }, { problem = words(it) }) }) }
        Field("Note for yourself", note, { note = it }, "Stays on this phone.")
        Problem(problem)
        Buttons {
            Primary("Review") {
                app.model.run({ w -> val r = w.readRequest(to); r to parseAmount(amount) }, app.onMain { r -> r.fold({ (q, sum) ->
                    val n = note.trim().ifEmpty { null }
                    if (start.`private` && !q.`private`) problem = "This is a public address. To pay it from private money, make the amount public first."
                    else nav.open(Over.Confirm(if (q.`private`) "Send privately" else "Send", if (q.`private`) WalletAction.PrivateSend(q.to, sum, n) else WalletAction.Send(q.to, sum, n), listOf("To" to shortAddress(q.to)),
                        if (q.`private`) "This phone makes the proof when you confirm. Keep the app open until it is done." else null, "Send"))
                }, { problem = words(it) }) })
            }
            Quiet("Back", onClick = nav.back)
        }
    }
}

/** The one place where anything is signed: exact cost first, then a yes. */
@Composable fun Confirm(activity: MainActivity, nav: Nav, c: Over.Confirm) {
    val app = activity.app
    var p by remember { mutableStateOf<PaymentPreview?>(null) }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    LaunchedEffect(c) { app.model.run({ it.prepare(c.action) }, app.onMain { r -> r.fold({ p = it }, { problem = words(it) }) }) }
    Page {
        Title(c.title)
        p?.let { d ->
            if (d.amount > 0uL) { Sum(d.amount, androidx.compose.ui.unit.TextUnit(44f, androidx.compose.ui.unit.TextUnitType.Sp)); Gap() }
            c.facts.forEach { Fact(it.first, it.second) }
            Fact("Network fee", money(d.fee)); if (d.total > 0uL) Fact("Leaves your balance", money(d.total)); if (d.receives > 0uL) Fact("You receive", money(d.receives))
            if (d.sameAsPending != null) Problem("You already have an unfinished payment of the same amount to the same place. This would pay a second time.")
            c.note?.let { Gap(8.dp); Soft(it) }
        }
        Problem(problem)
        Buttons {
            Primary(if (busy) "One moment" else c.verb, p != null && !busy) {
                busy = true; problem = null
                app.model.run({ it.confirm(p!!.draft) }, app.onMain { r -> busy = false; r.fold({ app.model.refreshSoon(); nav.done("Sent. It is final in a moment.") }, { problem = words(it); p = null }) })
            }
            Quiet("Back", onClick = nav.back)
        }
    }
}

@Composable fun Receive(activity: MainActivity, nav: Nav, hidden: Boolean) {
    val app = activity.app; val info = app.state.view?.info ?: return
    var amount by remember { mutableStateOf("") }
    val address = if (hidden) info.privateAddress ?: return else info.address
    val text = remember(amount, hidden) {
        if (hidden) address else { val sum = try { if (amount.isBlank()) null else parseAmount(amount) } catch (_: PhoneException) { null }
            try { app.model.wallet.writeRequest(MoneyRequest(address, false, sum, null)) } catch (_: PhoneException) { address } }
    }
    Page {
        Title(if (hidden) "Receive privately" else "Receive")
        if (hidden) {
            // Too long for one picture: a moving one.
            val moving = remember { MovingCode(address) }; var q by remember { mutableStateOf(moving.next()) }
            LaunchedEffect(Unit) { while (true) { delay(125); q = moving.next() } }
            Code(q, "Moving code of your private address")
            Small("The picture moves because the address is long: it carries a key built to withstand quantum computers. The other person holds the camera still for a few seconds.")
        } else { Code(remember(text) { makeQr(text) }, "Code of your address"); Text(address); Amount(amount, { amount = it }, "Ask for an amount") }
        Buttons {
            Primary("Share") { activity.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null)) }
            Plain("Copy") { copy(activity, text) }; Quiet("Back", onClick = nav.back)
        }
        if (!hidden) Small("Payments to this address are public. For a payment nobody else can see, use your private address.")
    }
}

@Composable fun PrivateTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return
    var asking by remember { mutableStateOf<Boolean?>(null) }; var amount by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        if (v.info.privateAddress == null) { Title("Private"); Soft("This network has no private pool."); return@Page }
        Small("Private balance"); Sum(v.balance.`private`)
        Buttons { Primary("Send", v.balance.`private` > 0uL) { nav.open(Over.Send(`private` = true)) }; Plain("Receive") { nav.open(Over.Receive(true)) } }
        Section("Move")
        Buttons { Plain("Make coins private") { asking = true; problem = null }; Quiet("Make public") { asking = false; problem = null } }
        asking?.let { into ->
            Amount(amount, { amount = it }); Problem(problem)
            Buttons { Primary("Review") {
                try { val sum = parseAmount(amount); nav.open(if (into) Over.Confirm("Make coins private", WalletAction.PrivateIn(sum), emptyList(), "The amount you move in is visible to everyone. What happens to it afterwards is not.", "Make private")
                    else Over.Confirm("Make public", WalletAction.PrivateOut(sum, null), emptyList(), "The amount becomes visible to everyone. This phone makes the proof when you confirm.", "Make public")) } catch (e: PhoneException) { problem = words(e) }
            } }
        }
        Section("What it hides")
        Term("Hidden", "Sender, receiver and amount of every payment inside.")
        Term("Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts.")
        Term("Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it.")
    }
}
