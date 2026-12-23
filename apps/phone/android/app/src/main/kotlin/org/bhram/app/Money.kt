package org.bhram.app

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.bhram.core.*
import org.bhram.logic.words

fun lineUnder(l: PaymentLine): String = when (l.state) {
    PaymentState.PENDING -> if (l.otherSignsUntilMs != null) "The other key has to sign" else "On its way"; PaymentState.REFUSED -> "Refused. Nothing left your wallet."
    else -> date(l.timeMs)
} + (l.with?.let { ", ${shortAddress(it)}" } ?: "")

/** The seal of the other side, or the emblem of what this was. */
@Composable private fun Sign(l: PaymentLine) { val w = l.with
    if (w != null && !l.`private` && w.startsWith("bhr1")) SmallSeal(w, l.state == PaymentState.REFUSED)
    else Emblem(when { l.`private` -> "private"; l.title.contains("take", true) -> "earn"; l.title.contains("ontract") || l.title.startsWith("Asset") -> "programs"; l.title.contains("ffline") || l.title.contains("eposit") -> "offline"; l.title.contains("imit") -> "budgets"; l.title.contains("ecover") -> "recovery"; else -> "home" }, size = 34.dp, modifier = Modifier.padding(4.dp)) }
@Composable private fun Payments(all: List<PaymentLine>, nav: Nav) { for (l in all) Line(l.title, lineUnder(l), grouped(l.amount), l.state == PaymentState.REFUSED, { Sign(l) }) { nav.open(Over.Entry(l.id, l)) } }

@Composable fun MoneyTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val v = s.view ?: return
    Page {
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { Image(painterResource(R.drawable.coin), null, Modifier.size(196.dp)) }
        Small(s.network?.let { n -> n.message?.let { if (n.peers > 0u) "Up to date, ${n.peers} computers" else it } } ?: "Looking for your node", Modifier.fillMaxWidth())
        Gap(8.dp); Small("Balance"); Sum(v.balance.available)
        if (v.balance.pending > 0uL) Small("${money(v.balance.pending)} more is in payments that are not final yet")
        val rest = listOfNotNull(v.balance.`private`.takeIf { it > 0uL }?.let { "${money(it)} private" }, (v.balance.staked + v.balance.bonded + v.balance.unbonding).takeIf { it > 0uL }?.let { "${money(it)} staked" }, v.balance.locked.takeIf { it > 0uL }?.let { "${money(it)} in limits and locks" })
        if (rest.isNotEmpty()) Small("Besides that: ${rest.joinToString(", ")}")
        Problem(s.trouble); if (s.node == null && app.onion == null) Buttons { Primary("Choose a node") { nav.open(Over.Nodes) } }; v.info.restoreWait?.let { Notice(it.why) }
        if (!v.info.backedUp) Line("Your 24 words are not checked yet", "Without them a lost phone is lost money", onClick = { nav.open(Over.Backup) })
        Buttons { Primary("Send") { nav.open(Over.Send()) }; Plain("Receive") { nav.open(Over.Receive()) } }
        Section("Recent payments")
        if (v.lines.isEmpty()) {
            Soft("Nothing here yet. Share your address to be paid.")
            // Only once the wallet is up to date, so that nobody asks in vain.
            if (s.height != null && s.trouble == null) Buttons { Plain("Get first coins") { nav.open(Over.Confirm(WalletAction.Faucet(100_000_000uL), "Take them")) } }
        }
        Payments(v.lines.take(6), nav)
        if (v.lines.size > 6) Quiet("See all") { nav.open(Over.Ledger) }
    }
}
@Composable fun Ledger(activity: MainActivity, nav: Nav) { val app = activity.app; val v = app.state.view ?: return
    // Read again from the start when something new moves the list.
    val newest = v.lines.firstOrNull { it.height != null }?.id
    var older by remember(newest) { mutableStateOf(emptyList<PaymentLine>()) }; var problem by remember { mutableStateOf<String?>(null) }; val recent = v.lines.map { it.id }.toSet(); val booked = v.lines.count { it.height != null }
    // The overview goes back this far; the rest is read when asked for.
    var more by remember(newest) { mutableStateOf(booked >= 200) }
    Page {
        Head("Ledger", "history", "Every payment of this wallet, newest first."); if (v.lines.isEmpty()) Soft("Payments you send and receive are listed here.")
        Payments(v.lines, nav); Payments(older.filter { it.id !in recent }, nav); Problem(problem)
        Buttons {
            if (more) Plain("Show older") { val skip = booked + older.count { it.id !in recent }; app.model.run({ it.olderLines(skip.toUInt()) }, app.onMain { r -> r.fold({ older = older + it; more = it.size == 50; problem = null }, { problem = words(it) }) }) }
            Quiet("Back", onClick = nav.back)
        }
    }
}
@Composable fun Entry(activity: MainActivity, nav: Nav, id: String, older: PaymentLine?) {
    val app = activity.app; val l = app.state.view?.lines?.find { it.id == id } ?: older ?: return
    Page {
        Title(l.title); if (l.amount.isNotEmpty()) { Text("${grouped(l.amount)} BHRAM"); Gap() }
        Fact("State", word(l.state)); Fact(if (l.state == PaymentState.FINAL) "Final since" else "Made", date(l.timeMs))
        l.with?.let { Fact("With", shortAddress(it)) }; l.fee?.let { Fact("Fee", money(it)) }; l.height?.let { Fact("Block", "$it") }
        Fact("Number", shortAddress(l.id))
        if (l.otherSignsUntilMs != null) { Gap(); Soft("Nothing was sent yet. The other key has to sign before ${date(l.otherSignsUntilMs!!)}."); Buttons { Primary("Show it to the other device") { nav.open(Over.HandOver(l.id)) } } }
        else if (l.state == PaymentState.PENDING) {
            Gap(); Soft("The same payment is sent again and again until the network decides. It can never be paid twice.")
            l.nodeSaid?.let { Small("The node said: $it") }
            Buttons { Primary("See where it is") { nav.open(Over.Way(l.id, l.with ?: activity.app.state.view!!.info.address, try { parseAmount(l.amount) } catch (_: PhoneException) { 0uL })) }; Plain("Cancel it") { nav.open(Over.Confirm(WalletAction.Cancel(l.id), "Cancel payment")) } }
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
                    is Scan.Joint -> { nav.back(); nav.open(Over.SignJoint(x.text)) }
                    is Scan.Island -> { nav.back(); nav.open(Over.IslandTalk()); problem = null }
                    is Scan.Other -> problem = x.why
                }
            }
            if (part > 0) Soft("Hold still: $part%"); Problem(problem); Buttons { Quiet("Type it instead") { scanning = false } }
        }
        return
    }
    val hidden = start.`private` || to.trim().startsWith("bhrp2")
    Page {
        Head(if (hidden) "Send privately" else "Send", if (hidden) "private" else "send")
        Field(if (hidden) "Private address" else "To", to, { to = it }, lines = 2, tag = "to"); Quiet("Scan a code") { problem = null; scanning = true }
        remember(to) { privateCheckNumber(to) }?.let { Small("Check number: $it. Compare it with the one on the receiver's screen, by phone or in person. If they differ, someone changed the address.") }
        Amount(amount, { amount = it }, hint = app.state.view?.balance?.let { "You have ${money(if (hidden) it.`private` else it.available)}" })
        Quiet("Everything") { app.model.run({ if (hidden) it.maxPrivate() else it.maxSendable() }, app.onMain { r -> r.fold({ amount = formatAmount(it) }, { problem = words(it) }) }) }
        Field("Note for yourself", note, { note = it }, "Stays on this phone.")
        val sum = try { money(parseAmount(amount)) } catch (_: PhoneException) { null }
        if (sum != null && !hidden && to.trim().length > 20) { Gap(8.dp); Banknote(sum, to.trim()) }
        Problem(problem)
        Buttons {
            Primary("Review") {
                app.model.run({ w -> val r = w.readRequest(to); r to parseAmount(amount) }, app.onMain { r -> r.fold({ (q, sum) ->
                    val n = note.trim().ifEmpty { null }
                    if (start.`private` && !q.`private`) problem = "This is a public address. To pay it from private money, make the amount public first."
                    else nav.open(Over.Confirm(if (q.`private`) WalletAction.PrivateSend(q.to, sum, n) else WalletAction.Send(q.to, sum, n), "Send"))
                }, { problem = words(it) }) })
            }
            Quiet("Back", onClick = nav.back)
        }
    }
}

/** The wallet's own words about what is to be signed: all of them, whole, and
 * none of the app's. */
@Composable fun Said(s: Says) {
    for (l in s.lines) when (l.kind) {
        SaysKind.ADDRESS -> { Small(l.label); Address(l.value) }
        SaysKind.NUMBER -> { Small(l.label); Text(l.value) }
        SaysKind.DATE -> Fact(l.label, l.value.toULongOrNull()?.let(::date) ?: l.value)
        SaysKind.TEXT, SaysKind.AMOUNT -> Fact(l.label, l.value)
    }
    for (w in s.warnings) Problem(w)
}

/** The one place where anything is signed: exact cost first, then a yes. */
@Composable fun Confirm(activity: MainActivity, nav: Nav, c: Over.Confirm) {
    val app = activity.app
    var p by remember { mutableStateOf<PaymentPreview?>(null) }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    LaunchedEffect(c) { app.model.run({ when (val a = c.what) { is What.Act -> it.prepare(a.action); is What.Safe -> it.prepareVault(a.act) } }, app.onMain { r -> r.fold({ p = it }, { problem = words(it) }) }) }
    Page {
        val d = p
        if (d == null) Title("One moment") else {
            Title(d.says.title); Said(d.says)
            if (d.paidBefore.isNotEmpty()) { Problem("Before this wallet was restored it already made a payment of this amount. Was it one of these?"); d.paidBefore.forEach { Fact(date(it.timeMs), if (it.`private`) "private, to whom is not known" else shortAddress(it.id)) } }
            val a = (c.what as? What.Act)?.action
            if (a is WalletAction.PrivateSend || a is WalletAction.PrivateOut || a is WalletAction.PrivateCombine) Small("This phone makes the proof when you confirm. Keep the app open until it is done.")
        }
        Problem(problem)
        Buttons {
            Primary(if (busy) "One moment" else c.verb, p != null && !busy) {
                busy = true; problem = null
                app.model.run({ it.confirm(p!!.draft) }, app.onMain { r -> busy = false; r.fold({ x -> app.model.refreshSoon()
                    nav.instead(if (x.otherSignsUntilMs != null) Over.HandOver(x.id) else Over.Way(x.id, x.to ?: app.state.view!!.info.address, x.amount)) }, { problem = words(it); p = null }) })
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
        Head(if (hidden) "Receive privately" else "Receive", if (hidden) "private" else "receive")
        if (hidden) {
            // Too long for one picture: a moving one.
            val moving = remember { MovingCode(address) }; var q by remember { mutableStateOf(moving.next()) }
            LaunchedEffect(Unit) { while (true) { delay(125); q = moving.next() } }
            Code(q, "Moving code of your private address")
            privateCheckNumber(address)?.let { Fact("Check number", it); Small("Tell it to the payer another way than the address, so nobody can swap the address unseen.") }
            Small("The picture moves because the address is long: it carries a key built to withstand quantum computers. The other person holds the camera still for a few seconds.")
        } else { Code(remember(text) { makeQr(text) }, "Code of your address"); Row(verticalAlignment = Alignment.CenterVertically) { Box(Modifier.weight(1f)) { Address(address) }; SealOf(address, 84.dp, Modifier.padding(start = 12.dp)) }; Amount(amount, { amount = it }, "Ask for an amount (optional)") }
        Buttons {
            Primary("Share") { activity.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null)) }
            Plain("Copy address") { copy(activity, address) }; if (!hidden) Plain("Copy payment link") { copy(activity, text) }; Quiet("Back", onClick = nav.back)
        }
        if (app.model.wallet.networkIsOfficial() == false) Problem("This copy is NOT on the official BHRAM network. Coins you receive here are worth nothing there.")
        Small("On the network ${app.model.wallet.networkNumber()}")
        if (!hidden) Small("Payments to this address are public. For a payment nobody else can see, use your private address.")
    }
}

@Composable fun PrivateTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return
    var asking by remember { mutableStateOf<Boolean?>(null) }; var amount by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        if (v.info.privateAddress == null) { Head("Shielded", "private"); Soft("This network has no shielded pool."); return@Page }
        Head("Shielded", "private", "Coins you move here can be paid without showing who paid, who was paid or how much.")
        if (app.state.network?.poolStopped == true) Problem("The private pool is stopped. Its two independent checks disagreed about a proof, so the network accepts no private payment for now, on any computer. Nothing you hold inside is spent. Public payments go on as always.")
        Small("Shielded balance"); Sum(v.balance.`private`)
        Buttons { Primary("Send privately", v.balance.`private` > 0uL) { nav.open(Over.Send(`private` = true)) }; Plain("Receive") { nav.open(Over.Receive(true)) } }
        Section("Move")
        Buttons { Plain("Make coins private") { asking = true; problem = null }; Quiet("Make public") { asking = false; problem = null } }
        asking?.let { into ->
            Amount(amount, { amount = it }); Problem(problem)
            Buttons { Primary("Review") {
                try { val sum = parseAmount(amount); nav.open(if (into) Over.Confirm(WalletAction.PrivateIn(sum), "Make private")
                    else Over.Confirm(WalletAction.PrivateOut(sum, null), "Make public")) } catch (e: PhoneException) { problem = words(e) }
            } }
        }
        Section("What it hides")
        Term("Hidden", "Sender, receiver and amount of every payment inside.")
        Term("Visible", "What goes in and what comes out. If you put in 137.5 and take out 137.5 a minute later, anyone can connect the two. Wait, and use round amounts.")
        Term("Always checked", "The total inside is public. The pool can never pay out more than was paid in, whatever happens inside it.")
    }
}
