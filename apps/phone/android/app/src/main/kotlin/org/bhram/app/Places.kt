package org.bhram.app

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.bhram.core.*
import org.bhram.logic.Told
import org.bhram.logic.words

private const val DAY = 86_400_000uL

/** Every part of the app that has no tab of its own, in the desktop's order. */
@Composable fun MoreTab(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val v = s.view ?: return
    @Composable fun row(sign: String, name: String, under: String, figure: String = "", bad: Boolean = false, to: Over) = Line(name, under, figure, bad, { Emblem(sign, size = 28.dp) }) { nav.open(to) }
    Page {
        Title("More")
        row("send", "Send", "To an address, a link or a code", to = Over.Send())
        row("receive", "Receive", "Your address and its code", to = Over.Receive())
        row("history", "Ledger", "Every payment of this wallet", to = Over.Ledger)
        row("zones", "Zones", "Smaller networks for one place or purpose", to = Over.Zones)
        row("budgets", "Limits", "Let a program or a person pay for you, up to a limit", v.budgets.size.takeIf { it > 0 }?.toString() ?: "", to = Over.Limits)
        val alarm = v.vaults.any { it.alarm }
        row("safe", "Vault", if (alarm) "Coins are leaving" else "Savings with a day to say no", v.vaults.fold(0uL) { a, b -> a + b.amount }.takeIf { it > 0uL }?.let(::money) ?: "", alarm, Over.Vault)
        row("programs", "Contracts", "Coins that follow rules", v.contracts.size.takeIf { it > 0 }?.toString() ?: "", to = Over.Contracts)
        row("earn", "Staking", "Set coins aside for the network", v.balance.staked.takeIf { it > 0uL }?.let(::money) ?: "", to = Over.Staking)
        row("node", "Nodes", s.node?.substringAfter("://") ?: "None chosen", s.height?.let { "$it" } ?: "", to = Over.Nodes)
        row("settings", "Settings", if (v.info.backedUp) "Code, backup, recovery" else "Your 24 words are not checked yet", bad = !v.info.backedUp, to = Over.Settings)
        Buttons { Plain("Lock now") { app.model.lock() } }
    }
}

@Composable fun Zones(nav: Nav) = Page {
    Head("Zones", "zones", "Smaller networks for one place or purpose, protected by the main network's bonds. Coins move between them; no new ones are made.")
    Notice("This part does not reach the network from this build.")
    Section("How they work")
    Term("Backed", "Every coin in a zone is locked on the main network. A zone can never hand out more than its reserve.")
    Term("Moving", "A coin is destroyed where it leaves and made where it arrives, with a certificate in between. If one side is slow the move waits; it is never lost or counted twice.")
    Term("The risk", "A zone opens only with at least seven different validators. If they all stop, coins there cannot move until enough return.")
    Buttons { Quiet("Back", onClick = nav.back) }
}

// ---- limits ----

@Composable fun Limits(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return; val me = v.info.address
    var making by remember { mutableStateOf(false) }; var to by remember { mutableStateOf("") }; var limit by remember { mutableStateOf("") }; var total by remember { mutableStateOf("") }
    var period by remember { mutableStateOf(DAY) }; var ends by remember { mutableStateOf("") }; var only by remember { mutableStateOf("") }
    var watch by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    Page {
        Head("Limits", "budgets", "Let an AI agent, another program or a person pay for you, up to a limit. The network enforces the limit, so a mistaken or stolen program cannot go past it.")
        if (!making) Buttons { Primary("New limit") { making = true; problem = null } }
        else {
            Section("New limit"); Field("The program's address", to, { to = it }, "The program has its own BHRAM wallet. Your keys stay with you.", lines = 2)
            Amount(limit, { limit = it }, "May spend"); Choice("Renews", listOf(DAY to "Every day", DAY * 7uL to "Every week", DAY * 30uL to "Every 30 days"), period) { period = it }
            Amount(total, { total = it }, "Set aside in all"); Field("Ends after days", ends, { ends = it.filter(Char::isDigit) }, "Leave empty for no end.", keyboard = androidx.compose.ui.text.input.KeyboardType.Number)
            Field("May only pay", only, { only = it }, "Leave empty for anyone. To restrict it, enter one or more addresses with spaces between them.", lines = 2); Problem(problem)
            Buttons { Primary("Review") { app.model.run({ w ->
                val q = w.readRequest(to); if (q.`private`) throw Told("A limit needs a public address.")
                val payees = only.trim().split(Regex("[\\s,]+")).filter { it.isNotEmpty() }.map { w.readRequest(it).to }
                val days = ends.ifEmpty { null }?.let { it.toULongOrNull()?.takeIf { d -> d in 1uL..3650uL } ?: throw Told("Choose 1 to 3650 days.") }
                val l = parseAmount(limit); val t = parseAmount(total); if (l > t) throw Told("The limit is larger than what you set aside.")
                Budget(q.to, l, period, true, days?.let { now() + it * DAY }, payees) to t
            }, app.onMain { r -> r.fold({ (b, t) -> problem = null
                nav.open(Over.Confirm(WalletAction.SetBudget(b, t), "Set limit"))
            }, { problem = words(it) }) }) }; Quiet("Close") { making = false } }
        }
        val given = v.budgets.filter { it.from == me }; val got = v.budgets.filter { it.to == me }
        Section("Your limits")
        if (given.isEmpty()) Soft("None yet.")
        for (b in given) { val ended = b.expiresAtMs?.let { it <= now() } == true
            Line(shortAddress(b.to), if (ended) "Ended. Take back what is left." else "${money(b.availableNow)} of ${money(b.limit)} left, renews every ${span(b.periodMs)}${b.expiresAtMs?.let { ", until ${date(it)}" } ?: ""}", money(b.left), sign = { SmallSeal(b.to) },
                onClick = if (b.revocable || ended) ({ nav.open(Over.Confirm(WalletAction.TakeBack(b.note), if (ended) "Take back" else "Stop")) }) else null)
            Meter(if (ended || b.limit == 0uL) 0f else (b.availableNow.toDouble() / b.limit.toDouble()).toFloat()) }
        if (got.isNotEmpty()) { Section("You may take"); for (b in got) Line("From ${shortAddress(b.from)}", if (b.availableNow > 0uL) "Available now" else "Next in ${until(b.nextPeriodMs)}", money(b.availableNow), sign = { SmallSeal(b.from) },
            onClick = if (b.availableNow > 0uL) ({ nav.open(Over.Confirm(WalletAction.DrawBudget(b.note, b.availableNow, null), "Take")) }) else null) }
        Section("A limit for you"); Watch(activity, "Address of the giver", "Limits they set for you then appear here.", watch) { watch = it }
        Section("What a program can do")
        Term("It needs", "Its own BHRAM wallet, and your address to find the limit. Never give it your words or code.")
        Term("It can", "Pay up to the limit in each period, without asking you first. Unless you name who it may pay, it can pay anyone, itself included.")
        Term("It cannot", "Spend more, reach the rest of your balance, or keep going after you stop it. What it has already paid does not come back.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}
/** This wallet looks at one more address: what it set aside for this one. */
@Composable fun Watch(activity: MainActivity, label: String, hint: String, value: String, set: (String) -> Unit) {
    val app = activity.app; var problem by remember { mutableStateOf<String?>(null) }; var news by remember { mutableStateOf<String?>(null) }
    Field(label, value, set, hint, lines = 2); Problem(problem); news?.let { Small(it) }
    Buttons { Plain("Look for it", value.isNotBlank()) { app.model.run({ it.watch(value.trim()) }, app.onMain { r -> r.fold({ set(""); problem = null; news = "This wallet now looks at that address too."; app.model.refreshSoon() }, { problem = words(it) }) }) } }
}

// ---- the vault ----

/** Above every page, until the coins are gone or stopped. */
@Composable fun VaultAlarm(all: List<VaultItem>, here: Boolean, open: () -> Unit) {
    val v = all.filter { it.alarm }.minByOrNull { it.leaving?.readyMs ?: 0uL } ?: return; val t = vaultAlarm(v) ?: return
    if (here) return
    Column(Modifier.alarm()) { Problem(t); Primary("Open the vault", onClick = open) }
}

private class Asking(val title: String, val lead: String, val who: Pair<String, String>?, val verb: String, val act: (ULong, String) -> VaultAct)

@Composable fun VaultPage(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return
    var at by remember { mutableStateOf<String?>(null) }; val s = v.vaults.find { it.vault == at } ?: v.vaults.firstOrNull()
    var rules by remember { mutableStateOf<Boolean?>(if (v.vaults.isNotEmpty()) true else null) }; var ask by remember { mutableStateOf<Asking?>(null) }
    var amount by remember { mutableStateOf("") }; var who by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }; var sure by remember { mutableStateOf(false) }; var rescuing by remember { mutableStateOf(false) }; var agreeing by remember { mutableStateOf(false) }
    LaunchedEffect(app.state.height == null) { if (rules != true) app.model.run({ it.vaultRules() }, app.onMain { r -> r.onSuccess { rules = it } }) }
    fun start(a: Asking) { ask = a; amount = ""; who = ""; problem = null; rescuing = false; agreeing = false }
    fun move(verb: String, a: VaultAct) = nav.open(Over.Confirm(What.Safe(a), verb))
    Page {
        Head("Vault", "safe", "For savings. They leave only after 24 hours, and until then you can say no, even if a thief has this phone.")
        if (v.vaults.size > 1) for (x in v.vaults) Line("${money(x.amount)} BHRAM${if (x.isOwner) "" else ", as recovery"}", if (x.leaving != null) "Leaving" else when (x.stage) { VaultStage.QUIET -> "At rest"; VaultStage.CLOSED -> "Closed"; else -> "In dispute" }, if (x == s) "Open" else "", x.alarm) { at = x.vault; ask = null; rescuing = false; agreeing = false }
        val l = s?.leaving
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { Door(s) }
        Small("In the vault"); Sum(s?.amount ?: 0uL)
        if (s != null) {
            Small((if (s.isOwner) "Recovery wallet ${shortAddress(s.recovery)}" else "You hold the recovery key. The owner is ${shortAddress(s.owner)}") + (s.inherited?.let { ". Through the wallet ${shortAddress(it)} that you recovered" } ?: ""))
            if (s.stage != VaultStage.CLOSED && v.balance.available == 0uL) Problem("This wallet has no BHRAM to spend, so it could not pay the small fee for saying no. Send it a little.")
            if (s.recoveryEmpty) Problem("The recovery wallet has no coins for a fee, so it can neither say no nor fetch.")
            vaultAlarm(s)?.let { if (s.alarm) Problem(it) else Text(it) }
            if (l != null) { if (!(s.stage == VaultStage.RECOVERY && s.isOwner)) { Small("They go to"); Address(l.to) }; Small("${date(l.readyMs)}. ${if (l.askedHere) "Asked for on this phone" else "Not asked for on this phone"}") }
            if (s.stage == VaultStage.DISPUTE) Text("The two keys disagree. The coins are safe, but only both keys together can move them.")
            if (s.stage == VaultStage.CLOSED) Soft("The network knows this vault no more: it has paid everything out.")
            Buttons { for (m in s.can) when (m) {
                VaultMove.TAKE_BACK -> Primary(if (l?.askedHere == true) "Keep them in" else "No, keep them in") { move("Keep them in", VaultAct.TakeBack(s.vault)) }
                VaultMove.REFUSE_FETCH -> Primary("No, this was not me") { move("Say no", VaultAct.RefuseFetch(s.vault)) }
                VaultMove.REFUSE -> Primary("No, this was not the owner") { move("Say no", VaultAct.Refuse(s.vault)) }
                VaultMove.FINISH -> Plain(if (l?.toMe == true) "Take them now" else "Let them go") { move("Let them go", VaultAct.Finish(s.vault)) }
                VaultMove.PUT_IN -> Plain("Put coins in") { start(Asking("Put coins in", "They join the coins in the vault.", null, "Put in") { a, _ -> VaultAct.PutIn(s.vault, a) }) }
                VaultMove.ASK -> Plain("Take coins out") { start(Asking("Take coins out", "They arrive after 24 hours. You can say no at any time before.", "To" to "Leave empty for your own balance.", "Start the day") { a, w -> VaultAct.Ask(s.vault, a, w.ifEmpty { null }) }) }
                VaultMove.FETCH -> Plain("I lost my main wallet") { move("Fetch everything", VaultAct.Fetch(s.vault)) }
                VaultMove.AGREE -> Quiet("Move with both keys") { ask = null; rescuing = false; agreeing = true; who = ""; problem = null }
                VaultMove.FEED -> Primary("Send it a few coins") { move("Send", VaultAct.Feed(s.vault)) }
                VaultMove.RESCUE -> Quiet("Send everything to the recovery wallet") { ask = null; agreeing = false; rescuing = true; sure = false }
            } }
            if (rescuing) { Section("Do you still have the recovery wallet, and only you?"); Soft("If its words were stolen or lost, do not do this: the coins would be gone. Say no instead."); Address(s.recovery)
                Tick("I can open that wallet, and nobody else can.", sure) { sure = it }
                Buttons { Plain("Review", sure) { move("Send everything", VaultAct.Rescue(s.vault)) }; Quiet("Cancel") { rescuing = false } } }
            if (agreeing) { Section("Move with both keys"); Soft("One key alone cannot do this. It is the way to a new vault, and out of a dispute. The other wallet of this vault has to sign as well, on its own device, within 24 hours."); Field("To", who, { who = it }, "Everything in the vault goes there after 24 hours.", lines = 2); Problem(problem)
                Buttons { Primary("Review") { app.model.run({ it.readRequest(who) }, app.onMain { r -> r.fold({ q -> if (q.`private`) problem = "A vault pays only public addresses." else nav.open(Over.Confirm(What.Safe(VaultAct.Agree(s.vault, q.to)), "Sign")) }, { problem = words(it) }) }) }; Quiet("Cancel") { agreeing = false } } }
        }
        ask?.let { a -> Section(a.title); Soft(a.lead); Amount(amount, { amount = it }); a.who?.let { (label, hint) -> Field(label, who, { who = it }, hint, lines = 2) }; Problem(problem)
            Buttons { Primary("Review") { app.model.run({ w -> parseAmount(amount) to (if (a.who == null || (who.isBlank() && a.title == "Take coins out")) "" else w.readRequest(who).also { if (it.`private`) throw Told("A vault needs a public address.") }.to) },
                app.onMain { r -> r.fold({ (sum, to) -> nav.open(Over.Confirm(What.Safe(a.act(sum, to)), a.verb)) }, { problem = words(it) }) }) }; Quiet("Close") { ask = null } } }
        when {
            rules == false -> { Soft("The vault is a contract, and it is not on this network yet. One person publishes it once, for everyone."); Buttons { Plain("Publish the vault") { move("Publish", VaultAct.Rules) } } }
            rules == true && ask == null && v.vaults.none { it.isOwner && it.stage != VaultStage.CLOSED } -> Buttons { Primary("Fill a new vault") { start(Asking("Fill a new vault", "The coins stay yours. From now on they leave only after a day, and you can say no until then. Keep the recovery words away from this phone, and put a little BHRAM into the recovery wallet too: without it that wallet cannot pay the small fee for saying no.",
                "Recovery address" to "A second wallet with its own 24 words, kept somewhere else. It cannot be changed later.", "Put in") { a, w -> VaultAct.Start(a, w) }) } }
        }
        Buttons { Quiet("Sign with this key") { nav.open(Over.SignJoint()) } }
        Section("How it protects you")
        Term("Two keys", "This wallet and a recovery wallet that you keep somewhere else. No single key can take everything at once.")
        Term("The wait", "It helps only if you look: once a day here, once a week for the recovery key. BHRAM warns you on both whenever coins are leaving, and while the app is closed only if you allow it under Settings, and then often late.")
        Term("Main wallet lost", "The recovery wallet fetches everything. That takes 7 days, so that you can say no if it was not you.")
        Term("One key stolen", "Say no. After that only both keys together move the coins, so the thief gets nothing. If you have both, move them to a new vault.")
        Term("What it cannot do", "If both keys are stolen, or both are lost, nothing helps. Nor if one is lost and the other stolen.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}
/** The round door. While coins are leaving, the red ring shows how much of
 * the wait is left. */
@Composable private fun Door(v: VaultItem?) {
    val l = v?.leaving; val whole = when (v?.stage) { VaultStage.RECOVERY -> 7uL * DAY; else -> DAY }
    val part by animateFloatAsState(if (l == null) 0f else (l.leftMs.toDouble() / maxOf(whole, l.leftMs).toDouble()).toFloat(), label = "wait")
    Box(contentAlignment = Alignment.Center) {
        Medal("safe", 168.dp)
        Canvas(Modifier.size(190.dp).clearAndSetSemantics {}) { val w = 3.dp.toPx(); if (l != null) { drawCircle(C.strong, size.width / 2 - w, style = Stroke(w)); drawArc(C.red, -90f, 360 * part, false, Offset(w, w), Size(size.width - 2 * w, size.height - 2 * w), style = Stroke(w)) } }
    }
}

// ---- staking ----

@Composable fun Staking(activity: MainActivity, nav: Nav) {
    val app = activity.app; val v = app.state.view ?: return; val n = app.state.network
    var asking by remember { mutableStateOf(false) }; var amount by remember { mutableStateOf("") }; var problem by remember { mutableStateOf<String?>(null) }
    val own = v.positions.filter { it.of == null }
    Page {
        Head("Staking", "earn", "Set coins aside. A fifth of each round's new coins is shared among stakers whose computers can prove they hold the network's history.")
        Small("Staked"); Sum(v.balance.staked)
        Notice("A phone cannot do that part: it keeps no history. Coins staked here earn only while a node on your own computer runs with this wallet.")
        if (asking) { Amount(amount, { amount = it }, hint = "You have ${money(v.balance.available)}"); Problem(problem)
            Buttons { Primary("Review") { try { nav.open(Over.Confirm(WalletAction.Stake(parseAmount(amount)), "Stake")) } catch (e: PhoneException) { problem = words(e) } }; Quiet("Close") { asking = false } } }
        else Buttons { Primary("Stake") { asking = true; problem = null } }
        if (own.isNotEmpty()) Section("Yours")
        for (p in own) { val ready = p.readyMs?.let { it <= now() } == true
            when (p.kind) {
                "stake" -> Line("Staked", "Touch to unstake", money(p.amount), sign = { Emblem("earn") }) { nav.open(Over.Confirm(WalletAction.Unstake(p.id), "Unstake")) }
                "bond" -> Line("Validator bond", "Touch to see what it does", money(p.amount), sign = { Emblem("validator") }) { nav.open(Over.Validator) }
                else -> Line("Coming back", if (ready) "Ready. Touch to take it" else p.readyMs?.let { "Ready ${date(it)}" } ?: "Waiting", money(p.amount), sign = { Emblem("earn") }, onClick = if (ready) ({ nav.open(Over.Confirm(WalletAction.Withdraw(p.id), "Return")) }) else null)
            } }
        Section("The present round"); Fact("Ends", n?.roundEndsMs?.let(::date) ?: "unknown"); Fact("Staked by everyone", n?.staked?.let(::money) ?: "unknown")
        Section("Run a validator"); Soft("Validators approve payments. It pays more, needs a computer that is always on, and puts a bond at risk.")
        Buttons { Plain("Learn more") { nav.open(Over.Validator) }; Quiet("Back", onClick = nav.back) }
    }
}

/** Why a phone is none, what it means, and the one thing a phone can do. */
@Composable fun ValidatorPage(activity: MainActivity, nav: Nav) {
    val v = activity.app.state.view ?: return; val bond = v.positions.filter { it.of == null && it.kind == "bond" }.fold(0uL) { a, p -> a + p.amount }
    Page {
        Head("Run a validator", "validator", "Validators take turns proposing blocks and approve every payment together.")
        Notice("A phone cannot be one. It sleeps, changes networks and keeps no copy of the chain, and a validator that is off helps to stop everybody's payments. Set it up in BHRAM on a computer, under Staking, with the same 24 words.")
        if (bond > 0uL) {
            Text("You have a bond of ${money(bond)} BHRAM. The computer that holds its voting key votes for it; this phone never does.")
            Buttons { Plain("Stop validating") { nav.open(Over.Confirm(WalletAction.Unbond(bond), "Stop")) } }
            Small("This works from here too, for example if that computer is lost.")
        }
        Term("The bond", "You lock coins as a promise to follow the rules. You cannot spend them while you validate, and they come back only after a waiting time.")
        Term("The risk", "If your validator approves two different versions of the same block, the network destroys the bond. This happens by accident when the same wallet runs on two computers. The rest of your balance is never touched.")
        Term("Being online", "The computer must stay on, awake and connected. While it is off you earn nothing, and if a third of all validators are off, nobody's payments are approved.")
        Term("The reward", "Validators share 80% of each round's new coins and 40% of fees, by how many approvals they signed.")
        Term("Emergency lock", "If signatures can be forged, validators can lock the network, so that only backup keys move money. They vote for it on their computers. This phone warns you as soon as your node hears of it.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}

// ---- nodes ----

private enum class Path { Normal, Tor, Proxy }

@Composable fun Nodes(activity: MainActivity, nav: Nav) {
    val app = activity.app; val s = app.state; val n = s.network
    var way by remember { mutableStateOf(if (app.onion != null) Path.Tor else if (app.proxy != null) Path.Proxy else Path.Normal) }; var proxy by remember { mutableStateOf(app.proxy ?: "") }; var onion by remember { mutableStateOf(app.onion ?: "") }; var openly by remember { mutableStateOf(false) }
    val number = remember { app.model.wallet.networkNumber() }; val official = remember { app.model.wallet.networkIsOfficial() }
    var to by remember { mutableStateOf(s.node ?: "") }; var problem by remember { mutableStateOf<String?>(null) }; var busy by remember { mutableStateOf(false) }
    Page {
        Head("Nodes", "node", "BHRAM has no central server. This phone asks one computer about the network and checks every block and every coin itself: a node can stay silent, it cannot lie to you about your money.")
        if (n != null) Text(n.message ?: "Your node does not answer.")
        Fact("Newest checked block", s.height?.let { "$it" } ?: "none yet"); if (n != null && n.peers > 0u) Fact("Computers it is connected to", "${n.peers}")
        Section("Connection")
        Choice("How this phone reaches the node", listOf(Path.Normal to "Normal", Path.Tor to "Tor", Path.Proxy to "Own proxy"), way) { way = it; problem = null }
        if (way == Path.Tor) {
            Field("Onion address of the node", onion, { onion = it }, "56 letters and digits and .onion. A node shows its own under Nodes, once it lets others in by Tor.", lines = 2)
            when (val r = s.route) { is RouteState.Connecting -> Text("Connecting to Tor: ${r.percent}%"); is RouteState.Failed -> Problem(r.why); is RouteState.Ready -> Text("Connected through Tor."); is RouteState.Direct -> {} }
            Problem(problem ?: s.trouble.takeIf { s.route is RouteState.Ready })
            Buttons { Primary(if (busy) "One moment" else "Use Tor", !busy && canUseTor()) { busy = true; app.model.useTor(app.torDir, onion, app.onMain { r -> busy = false; r.fold({ app.keepOnion(onion.trim()); problem = null }, { problem = words(it) }) }) } }
            Small(if (canUseTor()) "Tor is part of BHRAM. The node does not see your internet address, and your internet provider sees Tor but not BHRAM. Someone who watches both ends can match them by time. Each payment takes a way of its own. If Tor fails, nothing is sent any other way." else "This build cannot reach Tor.")
        } else {
            if (way == Path.Proxy) Field("Proxy address", proxy, { proxy = it }, "A SOCKS5 proxy, such as 127.0.0.1:1080 of another app on this phone. If it stops, BHRAM stops too and never connects around it.", keyboard = androidx.compose.ui.text.input.KeyboardType.Uri)
            Field("Address of the node", to, { to = it }, "https://, or http:// for a computer in your home", keyboard = androidx.compose.ui.text.input.KeyboardType.Uri)
            if (app.onion != null) { if (way == Path.Normal) Problem("Without Tor the node and your internet provider see your internet address again."); Tick("Also send openly what was given to Tor and is not final yet", openly) { openly = it } }
            Problem(problem ?: s.trouble)
            Buttons { Primary(if (busy) "One moment" else "Use this node", !busy) { busy = true; app.model.useNode(app.torDir, to, openly, if (way == Path.Proxy) proxy else null, app.onMain { r -> busy = false; r.fold({ (node, through) -> to = node; proxy = through ?: proxy; app.keepNode(node); app.keepProxy(through); app.keepOnion(null); problem = null }, { problem = words(it) }) }) } }
            Small(if (way == Path.Proxy) "The node learns your address and when you pay. What it learns of your internet address, and what your internet provider sees, depends on the proxy." else "The node learns your address and your internet address, and when you pay. Best is a node of your own.")
        }
        Term("A node of your own", "It runs in BHRAM on a computer. A phone runs none: the system stops programs in the background, and the whole chain does not belong on a phone. Which computers it talks to is set there too.")
        app.invitation?.let { i -> Section("Invite someone"); Small("With this invitation their BHRAM joins this network and finds the computer that yours came from. It says nothing about your wallet."); Buttons { Plain("Copy invitation") { copy(activity, i) } } }
        Section("The whole network")
        Text(when (official) { true -> "This is the official BHRAM network."; false -> "This is NOT the official BHRAM network."; null -> "There is no official network yet. Compare the number with a source you trust." })
        Small("Number of this network"); Text(number); Small("It is made from the network's first block. A name says nothing: anybody can start a network and call it BHRAM.")
        if (n != null) { Fact("Validators", if (n.validators == 0u) "unknown" else "${n.validators}, more than two thirds approve each block"); Fact("Coins in existence", n.issued?.let { i -> money(i) + (n.cap?.let { " of ${money(it)}" } ?: "") } ?: "unknown"); Fact("Destroyed with fees", n.burned?.let(::money) ?: "unknown") }
        Small("The figures about the whole network are the node's word. Your own coins are proven.")
        Buttons { Quiet("Back", onClick = nav.back) }
    }
}
/** The emergency lock: from its time on only backup keys count. */
@Composable fun LockAlarm(n: NetworkView?) {
    if (n == null || !n.lockAsked) return
    Column(Modifier.alarm()) { val at = n.locksAtMs
        Problem(if (at != null) "Your node says the network locks on ${date(at)}, because signatures can be forged. From then on only backup keys move money. Settle offline cash before then, or it is lost." else "Your node says validators are voting for the emergency lock. Settle the offline cash you received now, in case it comes.") }
}

// ---- small parts ----

@Composable fun Notice(t: String) = Box(Modifier.padding(vertical = 10.dp).fillMaxWidth().background(C.field).padding(16.dp, 12.dp)) { BasicText(t, style = type(15.sp, C.soft)) }
/** An address in groups of four, so that it can be compared. */
@Composable fun Address(a: String) = BasicText(a.chunked(4).joinToString(" "), Modifier.padding(vertical = 6.dp).clearAndSetSemantics { contentDescription = a }, type(16.sp, C.bone, 500))
@Composable fun <T> Choice(label: String, all: List<Pair<T, String>>, value: T, set: (T) -> Unit) = Column(Modifier.padding(vertical = 8.dp)) {
    BasicText(label, style = type(14.sp, C.soft, 500))
    for ((v, t) in all) Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(role = Role.RadioButton) { set(v) }, verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(18.dp)) { drawCircle(if (v == value) C.gold else C.strong, style = Stroke(1.5.dp.toPx())); if (v == value) drawCircle(C.gold, size.width * .24f) }
        BasicText(t, Modifier.padding(start = 12.dp), type(16.sp, if (v == value) C.bone else C.soft))
    }
}
@Composable fun Tick(t: String, on: Boolean, set: (Boolean) -> Unit) = Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(on, role = Role.Checkbox, onValueChange = set), verticalAlignment = Alignment.CenterVertically) {
    Canvas(Modifier.size(20.dp)) { drawRect(if (on) C.gold else C.strong, style = Stroke(1.5.dp.toPx())); if (on) drawRect(C.gold, Offset(size.width * .25f, size.height * .25f), Size(size.width * .5f, size.height * .5f)) }
    BasicText(t, Modifier.padding(start = 12.dp), type(15.sp))
}
