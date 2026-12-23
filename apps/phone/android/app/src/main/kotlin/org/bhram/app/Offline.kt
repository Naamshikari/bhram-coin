package org.bhram.app

import android.Manifest
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.bhram.core.*
import org.bhram.logic.*

private fun under(n: OfflineItem): String = if (n.contested) "The same note was given to someone else. The bond pays the people it was given to." else when (n.state) {
    PaymentState.DRAFT -> if (n.usableUntilMs > now()) "Can be given for ${until(n.usableUntilMs)}" else "Too old to give. Take it back."
    PaymentState.BONDED -> if (n.role == NoteRole.GIVEN) "To ${n.with?.let(::shortAddress)}" else "Be online within ${until(n.claimBeforeMs)} to keep it"
    PaymentState.SETTLING -> n.settlesMs?.let { "Final in ${until(it)} if no copy turns up" } ?: "Waiting for a copy to turn up"
    PaymentState.FINAL -> if (n.role == NoteRole.GIVEN) "To ${n.with?.let(::shortAddress)}" else "In your balance"
    else -> "Worth nothing"
}
private fun name(n: OfflineItem) = when (n.role) { NoteRole.READY -> "Ready to give"; NoteRole.GIVEN -> "Given"; NoteRole.RECEIVED -> "Received" } + if (n.state == PaymentState.DRAFT) "" else ", ${word(n.state).lowercase()}"

@Composable fun OfflineTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val o = s.offline ?: return; val a = s.account
    var ask by remember { mutableStateOf<String?>(null) }; var amount by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    val fresh = o.freshUntilMs > now(); val ready = o.notes.any { it.role == NoteRole.READY && it.state == PaymentState.DRAFT && it.usableUntilMs > now() }
    @Composable fun sum(verb: String, hint: String?, make: (ULong) -> Over) { Amount(amount, { amount = it }, hint = hint); Problem(problem)
        Buttons { Primary(verb) { try { nav.open(make(parseAmount(amount))) } catch (e: PhoneException) { problem = words(e) } }; Quiet("Close") { ask = null } } }
    Page {
        Head("Offline", "offline", "Pay when neither of you has internet. With internet, send normally: it is final at once.")
        Buttons { Primary("Give", ready) { nav.open(Over.Hand(null)) }; Plain("Accept", fresh) { ask = "accept"; problem = null } }
        if (!fresh) Small("Go online first. This phone has not been up to date for a day, so it could not recognise a known cheat.")
        if (ask == "accept") sum("Ask for it", "They need a prepared note of exactly this amount.") { Over.Hand(it) }

        Section("Notes")
        if (s.waiting > 0) { Text(if (s.waiting == 1) "One received note waits to be settled." else "${s.waiting} received notes wait to be settled."); Problem(problem)
            Buttons { Primary("Settle now") { activity.askOwner("Settle what you received", null) { r -> r.fold({ app.model.settleNow(app.onMain { x -> x.onFailure { problem = words(it) } }) }, { problem = it.message }) } } } }
        if (o.notes.isEmpty()) Soft("None.")
        for (n in o.notes) {
            // How much of its time is left. What nobody can say is drawn whole.
            val life = when { n.role == NoteRole.READY && n.state == PaymentState.DRAFT -> n.usableUntilMs to (a?.noteLifeMs ?: 86_400_000uL); n.settlesMs != null -> n.settlesMs!! to 21_600_000uL; else -> null }
            val left = life?.let { (end, whole) -> if (whole == 0uL || end <= now()) 0f else ((end - now()).toDouble() / whole.toDouble()).toFloat().coerceAtMost(1f) } ?: 1f
            Gap(12.dp); Banknote(money(n.value), n.id, left, n.contested)
            Line(name(n), under(n), "", n.contested, onClick = if (n.role == NoteRole.READY && n.state == PaymentState.DRAFT) ({
                nav.open(Over.Confirm("Take the note back", WalletAction.OfflineClaim(n.id), emptyList(), "The coins return after the six hours every note waits.", "Take back")) }) else null)
        }

        Section("To give")
        when {
            a == null -> Soft("Go online once to prepare notes.")
            a.flagged -> Problem("This wallet handed out a copy of a note. It cannot make offline notes any more.")
            !a.opened -> { Soft("First put down a deposit. It backs your notes, stays yours, and you can take it out. A new wallet waits seven days after that. Accepting works without a deposit.")
                if (ask == "deposit") sum("Review", null) { Over.Confirm("Put down a deposit", WalletAction.OfflineDeposit(it), emptyList(), "Your seven days start when this is final.", "Put down") } else Buttons { Plain("Put down a deposit") { ask = "deposit"; problem = null } } }
            !a.deviceRegistered -> { Soft("Your deposit is in place. Allow this phone to make notes from it. If its security chip can prove itself, larger notes and a longer life are possible.")
                Problem(problem); Buttons { Plain(if (busy) "One moment" else "Allow this phone", !busy) { busy = true; problem = null
                    app.model.registerPhone(if (app.vault.phoneIsLocked()) ChipKey.Companion::make else null, app.onMain { r -> busy = false; r.onFailure { problem = words(it) } }) } } }
            else -> {
                val early = a.canMakeFromMs > now()
                Fact("Deposit not in use", money(a.free)); Fact("Largest note", money(a.noteLimit)); Fact("A note lives for", span(a.noteLifeMs)); Fact("Security chip", if (a.chip) "proven to the network" else "not used")
                if (early) Small("You can prepare notes from ${date(a.canMakeFromMs)}. New deposits wait seven days.")
                when (ask) {
                    "make" -> sum("Review", "Up to ${money(a.noteLimit)}. ${a.bondTimes} times as much of your deposit backs it until it is settled.") { Over.Confirm("Prepare a note", WalletAction.OfflineMake(it), emptyList(), "The note lives for ${span(a.noteLifeMs)} from now.", "Prepare") }
                    "deposit" -> sum("Review", null) { Over.Confirm("Add to the deposit", WalletAction.OfflineDeposit(it), emptyList(), "It stays yours and can be taken out when it backs nothing.", "Add") }
                    "out" -> sum("Review", "Only what backs no note can leave.") { Over.Confirm("Take out deposit", WalletAction.OfflineWithdraw(it), emptyList(), null, "Take out") }
                    else -> Buttons { Plain("Prepare a note", !early) { ask = "make"; problem = null }; Quiet("Add to deposit") { ask = "deposit"; problem = null }; Quiet("Take out") { ask = "out"; problem = null } }
                }
            }
        }
        Section("How safe it is")
        Term("The promise", "Every note is backed by a bond of several times its amount. If someone hands the same note to two people, the bond pays them and that wallet is marked for good.")
        Term("The limit", "A note can be copied; the bond makes it expensive. Someone who hands out enough copies could still gain. From strangers, take only what you can afford to lose.")
        Term("One hand", "A note you received cannot be passed on without internet. Go online, and it settles by itself: six hours, then it is final.")
        Term("What is seen", "Offline notes can be linked to the wallets they passed through. For privacy, use private payments.")
    }
}

private fun word(k: RadioKind) = when (k) { RadioKind.Nfc -> "Tap (NFC)"; RadioKind.Bluetooth -> "Bluetooth"; RadioKind.Wifi -> "Wi-Fi"; RadioKind.Qr -> "Screen and camera" }
private fun word(s: RadioState) = when (s) { RadioState.Missing -> "not on this phone"; RadioState.Off -> "switched off"; RadioState.NoPermission -> "not allowed"; RadioState.Searching -> "looking"; RadioState.Ready -> "connected"; RadioState.Lost -> "lost" }

/** Two phones, one note. `amount`: this phone asks; null: this phone gives. */
@Composable fun Hand(activity: MainActivity, nav: Nav, amount: ULong?) {
    val app = activity.app; val asks = amount != null
    var s by remember { mutableStateOf(ExchangeState()) }; var x by remember { mutableStateOf<Exchange?>(null) }; var problem by remember { mutableStateOf<String?>(null) }
    var front by remember { mutableStateOf(false) }; val screen = remember { QrRadio() }; val scanner = remember { CodeScanner(app.model.wallet) }
    DisposableEffect(Unit) {
        var gone = false; app.model.quiet = true
        activity.window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val want = listOfNotNull(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_ADVERTISE,
            if (android.os.Build.VERSION.SDK_INT >= 33) Manifest.permission.NEARBY_WIFI_DEVICES else Manifest.permission.ACCESS_FINE_LOCATION, UwbRanger.permission, Manifest.permission.CAMERA)
        // Whatever is refused is one way fewer; the rest still works.
        activity.need(want) { _ ->
            if (gone) return@need
            val ranger = UwbRanger.orNull(activity); val token = try { ranger?.token() } catch (_: Exception) { null } ?: ByteArray(0)
            app.model.run({ w -> if (amount != null) Talk.ask(w, amount, token) else Talk.pay(w, token) }, app.onMain { r -> r.fold({ t ->
                if (gone) t.stop() else x = Exchange(t, listOf(NfcRadio(activity), BleRadio(activity), WifiRadio(activity), screen), ranger) { n -> activity.runOnUiThread { s = n } }.also(Exchange::start)
            }, { problem = words(it) }) })
        }
        onDispose { gone = true; x?.stop(); app.model.quiet = false; app.model.refreshSoon(); activity.window.clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
    BackHandler { nav.done(null) }
    val m = s.meeting
    @Composable fun pictures(camera: Boolean) {
        if (screen.picture != null) Code(screen.picture, "Moving code for the other phone")
        if (camera) { Gap(8.dp); Camera(activity, front, Modifier.fillMaxWidth().height(200.dp)) { t -> try { (scanner.read(t) as? Scan.Offline)?.let { screen.seen(it.packet) } } catch (_: PhoneException) { } }; Switcher(front) { front = it } }
    }
    Page {
        when (s.stage) {
            Stage.Looking -> {
                Title(if (asks) "Ask for ${money(amount!!)}" else "Give a note"); Soft(if (asks) "Hold the phones together. If nothing happens, let them film this screen." else "Hold the phones together, or film the code on their screen.")
                // The camera asks for its permission only after the question above.
                if (s.progress > 0) Text("${s.progress}%"); if (x != null) pictures(true)
                Section("Ways across"); RadioKind.entries.forEach { k -> Fact(word(k), s.radios[k]?.let(::word) ?: "starting") }
            }
            Stage.Compare, Stage.Waiting, Stage.HandOver -> if (m != null) {
                Small(if (asks) "From ${shortAddress(m.with)}" else "To ${shortAddress(m.with)}"); Sum(m.amount)
                Gap(); Soft("Both screens must show the same number:")
                BasicText(m.number.chunked(3).joinToString(" "), Modifier.semantics { contentDescription = m.number.toList().joinToString(" ") }, type(44.sp, weight = 800, wide = true))
                Gap(8.dp)
                Fact("Distance", when (s.distance) { HowFar.NEAR -> "near"; HowFar.FAR -> "far away"; HowFar.NOT_CHECKED -> "not checked"; null -> "measuring" })
                if (s.distance == HowFar.FAR) Problem("The phone at the other end is not next to you. Do not go on unless you know why.")
                if (asks) { Fact("Security chip", if (m.chip) "proven" else "none"); m.claimBeforeMs?.let { Fact("Be online before", date(it)) } }
                if (s.copyNear) Problem("Another phone near you holds the same note. Do not take it.")
                else if (m.warned) Problem("This note has already been found twice. Do not take it.")
                when {
                    s.stage == Stage.Waiting -> { Soft(if (asks) "Waiting for them to hand it over." else "Waiting for the other phone."); pictures(true) }
                    s.stage == Stage.HandOver -> { Soft("They are ready to take it. This cannot be undone. Give a note to one person only: a second copy costs you the bond and marks this wallet for good.")
                        Problem(problem)
                        Buttons { Primary("Hand it over") {
                            // The chip signs only after the owner showed himself.
                            if (app.model.chip != null) activity.askOwner("Hand over ${money(m.amount)} BHRAM", null) { r -> r.fold({ x?.give() }, { problem = it.message }) } else x?.give()
                        }; Quiet("Stop") { nav.done("Stopped. The note is still yours.") } } }
                    asks -> Buttons { if (!m.warned) Primary("Same number, accept") { x?.decide(true) }; Plain("Refuse") { x?.decide(false) } }
                    else -> Buttons { Primary("Same number, go on") { x?.confirm() }; Quiet("Stop") { nav.done("Stopped. The note is still yours.") } }
                }
                if (s.stage == Stage.Compare) pictures(false)
            }
            Stage.Received -> { Title("It is yours, bonded"); m?.let { Sum(it.amount) }; Gap(); Soft("Keep the phones together a moment longer, so that they see it arrived.")
                s.claimBeforeMs?.let { Text("Be online before ${date(it)}, or it is worth nothing. It then settles by itself.") }; pictures(false); Buttons { Primary("Done") { nav.done(null) } } }
            Stage.Delivered -> { Title("They have it"); m?.let { Sum(it.amount) }; Buttons { Primary("Done") { nav.done(null) } } }
            Stage.Refused -> { Title(if (asks) "Refused" else "They did not take it"); Soft(if (asks) "Nothing was taken." else "The note is still yours."); pictures(false); Buttons { Primary("Done") { nav.done(null) } } }
            Stage.Failed -> { Title("It did not work"); Problem(s.problem); Buttons { Primary("Close") { nav.done(null) } } }
        }
        if (s.stage == Stage.Looking) { Problem(problem); Buttons { Quiet("Stop") { nav.done(null) } } }
    }
}
