package org.bhram.app

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.bhram.core.*
import org.bhram.logic.words

private const val NEEDED = 5
private fun line(s: IslandSaleItem): String = when (s.state) {
    IslandSaleState.OPEN -> "Nobody has paid yet"
    IslandSaleState.WAITING -> "Not paid yet: ${s.votes} of $NEEDED keepers"
    IslandSaleState.CONFIRMED -> "Paid. Five keepers signed"
    IslandSaleState.BONDED -> "Taken on the payer's bond, not final"
    IslandSaleState.UNKNOWN -> "Not safe: five signed, but you never approved this island"
    IslandSaleState.COPIED -> "Copied note. Hand nothing over"
    IslandSaleState.SETTLING -> "Settling${s.settlesMs?.let { " until ${date(it)}" } ?: ""}"
    IslandSaleState.PAID -> "In your balance"
    IslandSaleState.CLOSED -> "Closed by the network. Your balance says what came"
} + if (s.claimBeforeMs != null && (s.state == IslandSaleState.CONFIRMED || s.state == IslandSaleState.BONDED)) ". Be online before ${date(s.claimBeforeMs!!)}" else ""
private fun bad(s: IslandSaleItem) = s.state == IslandSaleState.COPIED || s.state == IslandSaleState.UNKNOWN

@Composable fun IslandPage(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val side = s.island
    var form by remember { mutableStateOf<String?>(null) }; var text by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    fun <T> ask(work: (PhoneWallet) -> T, then: (T) -> Unit) { busy = true; problem = null; app.model.run(work, app.onMain { r -> busy = false; r.fold(then) { problem = words(it) } }) }
    fun toggle(f: String) { form = if (form == f) null else f; text = ""; problem = null }
    Page {
        Head("Island", "offline", "Seven keepers on the spot confirm each payment. No internet, and no copy gets through.")
        Buttons { Primary("Ask to be paid") { toggle("sell") }; Plain("Read a message") { nav.open(Over.IslandTalk()) } }
        if (form == "sell") { Amount(text, { text = it }); Problem(problem); Buttons { Primary(if (busy) "One moment" else "Make a request", !busy) { val t = text; ask({ it.islandSell(parseAmount(t)) }) { form = null; app.model.refreshSoon(); nav.open(Over.IslandTalk("Show this to the payer, then take their answer.", it)) } } } }
        val sales = side?.sales.orEmpty(); val notes = side?.notes.orEmpty()
        if (sales.isNotEmpty()) Section("Payments to you")
        for (x in sales) {
            Line("You asked for ${money(x.amount)}", line(x), "", bad(x)); if (x.state == IslandSaleState.OPEN) Small("Number of this request: ${x.digits}. The payer's screen has to show the same.")
            Buttons {
                if (x.state == IslandSaleState.WAITING) Plain("Ask the keepers") { ask({ it.islandRound(x.id) }) { r -> nav.open(Over.IslandTalk("Show this to the keepers that have not answered, until $NEEDED have: seats ${r.missing.joinToString(", ") { "${it.seat.toInt() + 1}" }}. It is paid only then.", r.message)) } }
                if (x.state == IslandSaleState.WAITING && (x.bondUntilMs ?: 0uL) > now()) Quiet("Take the bond instead") { ask({ it.islandAccept(x.id) }) { app.model.refreshSoon() } }
                if (x.copyProof) Plain("Report the copy") { nav.open(Over.Confirm(WalletAction.IslandReport(x.id), "Report")) }
            }
        }
        if (form != "sell") Problem(problem)
        Section("Notes to pay with"); if (notes.isEmpty()) Soft("None. Open an island you approved to prepare one.")
        for (n in notes) Line(when (n.state) { IslandNoteState.READY -> "Ready to pay with"; IslandNoteState.GIVEN -> "Paid with"; IslandNoteState.CLOSED -> "Over" },
            when (n.state) { IslandNoteState.READY -> "Until ${date(n.usableUntilMs)}. What nobody claims is back on ${date(n.backMs)}. Touch to show it to the keepers beforehand"; IslandNoteState.GIVEN -> "Signed away. If nobody claims it, it is back on ${date(n.backMs)}"; IslandNoteState.CLOSED -> "Taken, or back in your balance" }, money(n.value),
            onClick = if (n.state == IslandNoteState.READY) ({ ask({ it.islandMeet(n.id) }) { nav.open(Over.IslandTalk("Once the keepers know this note, paying with it needs only a short message.", it)) } }) else null)
        Section("Islands you trust"); val places = s.islands; if (places.isEmpty()) Soft(if (s.height == null) "Go online to see them." else "None yet.")
        for (i in places) Line("Island ${shortAddress(i.id)}", if (i.open) "Open" else "Waiting for keepers, ${i.seats.count { it.taken }} of ${i.seats.size} are there", money(i.cap)) { nav.open(Over.IslandPlace(i)) }
        if (form == "find") { Field("Island number", text, { text = it }, "64 letters and digits. Any keeper can tell you."); Buttons { Primary(if (busy) "Looking for it" else "Look", !busy && text.isNotBlank()) { val t = text; ask({ it.islandLook(t) }) { form = null; nav.open(Over.IslandPlace(it)) } } } }
        else Buttons { Plain("Find an island") { toggle("find") } }
        Section("How it works")
        Term("Keepers", "Seven known computers at one place, such as a market or a ship. Each puts up a bond, signs a note once and never again.")
        Term("Five of seven", "Five signatures make a payment final on the island. Up to two keepers may fail or cheat without harm. Three who sign two payments of one note lose their bonds.")
        Term("Your part", "You decide which islands you trust. Five signatures from an island you never approved are shown as not safe, because one person could hold every seat.")
        Term("Back online", "BHRAM shows what you received to the network by itself. Be online before the time next to it is over.")
        Term("A phone is no keeper", "A keeper counts its signatures where no backup can turn the count back, and phones give apps no such place. Islands are opened and kept on computers.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}

@Composable fun IslandPlace(activity: MainActivity, nav: Nav, i: IslandItem) {
    val app = activity.app; var amount by remember { mutableStateOf("") }; var life by remember { mutableStateOf(720) }; var fallback by remember { mutableStateOf(false) }; var making by remember { mutableStateOf(false) }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        Head(if (i.approved) "Island" else "Do you know these seven?", "offline", if (i.approved) "You approved this island. A payment here is final for you when five keepers have signed." else "One person can hold all seven seats and then sign anything. Approve an island only if you know who the keepers are.")
        Fact("Keepers in place", "${i.seats.count { it.taken }} of ${i.seats.size}"); Fact("Bond of each keeper", money(i.bond)); Fact("Notes on it now", "${money(i.locked)} of ${money(i.cap)}"); Fact("For the keepers", if (i.feePpm == 0u) "nothing" else "${i.feePpm.toDouble() / 10_000}% of a note")
        Small("Number"); Text(i.id)
        Section("Keepers"); for (s in i.seats) Line("Seat ${s.seat.toInt() + 1}${if (s.taken) "" else ", empty"}", s.keeper, sign = { SmallSeal(s.keeper) })
        if (making) { Section("Prepare a note for it"); Amount(amount, { amount = it }); Choice("Can be paid for", listOf(60 to "1 hour", 360 to "6 hours", 720 to "12 hours", 1440 to "1 day", 4320 to "3 days"), life) { life = it }
            Tick("Also with fewer keepers. Puts up five times the amount as a bond.", fallback) { fallback = it }; Problem(problem)
            Buttons { Primary("Review") { app.model.run({ it.writeIslandNote(i.id, amount, fallback, life.toUInt()) }, app.onMain { r -> r.fold({ nav.open(Over.Confirm(it, "Prepare")) }, { problem = words(it) }) }) }; Quiet("Close") { making = false } } }
        else { Problem(problem); Buttons {
            if (i.approved && i.open) Primary("Prepare a note for it") { making = true; problem = null }
            val yes = !i.approved
            if (yes) Primary("I know them, approve") { app.model.run({ it.islandApprove(i.id, true) }, app.onMain { r -> r.fold({ app.model.islandsChanged(); nav.done("Island approved.") }, { problem = words(it) }) }) }
            else Quiet("Take approval back") { app.model.run({ it.islandApprove(i.id, false) }, app.onMain { r -> r.fold({ app.model.islandsChanged(); nav.done("No longer approved.") }, { problem = words(it) }) }) }
            Plain("Copy number") { copy(activity, i.id) }; Quiet("Back", onClick = nav.back)
        } }
    }
}

/** Messages to and from another device on the island, one after another:
 * shown as pictures or copied, filmed or pasted. */
@Composable fun IslandTalk(activity: MainActivity, nav: Nav, lead: String?, first: String?) {
    val app = activity.app
    var show by remember { mutableStateOf(first) }; var said by remember { mutableStateOf(lead) }; var asked by remember { mutableStateOf<Pair<String, IslandHeard.Asked>?>(null) }
    var text by remember { mutableStateOf("") }; var scanning by remember { mutableStateOf(false) }; var part by remember { mutableIntStateOf(0) }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    fun hear(t: String) { busy = true; problem = null; scanning = false; app.model.run({ it.islandMessage(t) }, app.onMain { r -> busy = false; text = ""; r.fold({ h ->
        when (h) {
            is IslandHeard.Asked -> { asked = t to h; show = null; said = null }
            is IslandHeard.Sale -> { said = "${money(h.sale.amount)} BHRAM. ${line(h.sale)}."; show = h.answer }
            is IslandHeard.Noted -> { said = if (h.answer == null) "Read. Nothing more to do for it." else "Show them this answer."; show = h.answer }
        }
        app.model.refreshSoon() }, { problem = words(it) }) }) }
    if (scanning) {
        val scanner = remember { CodeScanner(app.model.wallet) }
        Page {
            Title("Film their screen"); Camera(activity, false, Modifier.fillMaxWidth().aspectRatio(1f)) { t ->
                when (val x = try { scanner.read(t) } catch (_: PhoneException) { return@Camera }) { is Scan.Island -> hear(x.text); is Scan.Part -> part = x.percent.toInt(); else -> problem = "This is not a message of an island payment." }
            }
            if (part > 0) Soft("Hold still: $part%"); Problem(problem); Buttons { Quiet("Paste it instead") { scanning = false } }
        }
        return
    }
    Page {
        Title("Island payment"); said?.let { Text(it) }
        val a = asked; val out = show
        if (a != null) {
            Sum(a.second.amount); Small("They ask for this amount. It goes to"); Address(a.second.to); Text("Number of the request: ${a.second.digits}. Pay only if their screen shows the same.")
            Problem("Signing is paying: it cannot be undone, and paying two people with one note costs you your bond."); Problem(problem)
            Buttons { Primary(if (busy) "Signing" else "Pay", !busy) { busy = true; problem = null; app.model.run({ it.islandPay(a.first) }, app.onMain { r -> busy = false; r.fold({ asked = null; said = "Show them this. It is the money."; show = it; app.model.refreshSoon() }, { problem = words(it) }) }) }; Quiet("Do not pay") { nav.done(null) } }
            return@Page
        }
        if (out != null) {
            // Too long for one picture: a moving one.
            val moving = remember(out) { MovingCode(out) }; var q by remember(out) { mutableStateOf(moving.next()) }
            LaunchedEffect(out) { while (true) { delay(125); q = moving.next() } }
            Code(q, "Moving code for the other device"); Buttons { Plain("Copy text") { copy(activity, out) } }
        }
        Section(if (out == null) "Their message" else "Their next message")
        Buttons { Primary("Film their screen") { part = 0; problem = null; scanning = true } }
        Field("Or paste the text", text, { text = it }, lines = 3); Problem(problem)
        Buttons { Plain(if (busy) "Checking" else "Read it", !busy && text.isNotBlank()) { hear(text) }; Quiet("Done") { nav.done(null) } }
    }
}
