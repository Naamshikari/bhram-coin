package org.bhram.app

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.bhram.core.*
import org.bhram.logic.Gate
import org.bhram.logic.words

/** `sign`: the emblem, the same as on the desktop. */
enum class Tab(val label: String, val sign: String) { Money("Core", "home"), Private("Shielded", "private"), Offline("Offline", "offline"), More("More", "settings") }
/** What a page asks to be signed. */
sealed interface What { data class Act(val action: WalletAction) : What; data class Safe(val act: VaultAct) : What }
/** A page above the tabs. */
sealed interface Over {
    data class Send(val request: MoneyRequest? = null, val private: Boolean = false) : Over
    data class Receive(val private: Boolean = false) : Over
    /** `line`: as it was in the list, for one from further back. */
    data class Entry(val id: String, val line: PaymentLine? = null) : Over
    /** Something to be signed. What it does, the wallet itself says there. */
    data class Confirm(val what: What, val verb: String) : Over {
        constructor(action: WalletAction, verb: String) : this(What.Act(action), verb)
    }
    /** A payment on its way. */
    data class Way(val id: String, val to: String, val amount: ULong) : Over
    data class HandOver(val payment: String, val given: JointHandover? = null) : Over
    data class SignJoint(val text: String? = null) : Over
    data class Contract(val id: String) : Over
    data class NewContract(val code: ContractCode) : Over
    data class Call(val contract: ContractInfo, val action: ContractAction) : Over
    data class SendAsset(val asset: AssetItem) : Over
    data class IslandPlace(val island: IslandItem) : Over
    data class IslandTalk(val lead: String? = null, val show: String? = null) : Over
    data object Island : Over
    data class Hand(val amount: ULong?) : Over
    data object Limits : Over; data object Zones : Over; data object Vault : Over; data object Contracts : Over; data object Staking : Over; data object Validator : Over; data object Nodes : Over; data object Settings : Over; data object Backup : Over; data object Code : Over; data object Ledger : Over; data object Recovery : Over; data object About : Over
}

@Composable
fun Root(activity: MainActivity) {
    val app = activity.app; val s = app.state
    if (app.genesis == null) { Box(Modifier.fillMaxSize().background(C.void)) { Join(activity) }; return }
    // The words are shown before the wallet counts as ready.
    var starting by remember { mutableStateOf(false) }
    LaunchedEffect(s.gate) { if (s.gate == Gate.Empty) starting = true }
    Box(Modifier.fillMaxSize().background(C.void)) {
        when {
            s.gate == Gate.Starting -> {}
            s.gate == Gate.Locked -> Unlock(activity)
            s.gate == Gate.Empty || starting -> Start(activity) { starting = false }
            else -> Wallet(activity)
        }
    }
}

@Composable
private fun Wallet(activity: MainActivity) {
    val app = activity.app
    DisposableEffect(Unit) { activity.ear.start(); onDispose { activity.ear.stop() } }
    var tab by remember { mutableStateOf(Tab.Money) }
    val over = remember { mutableStateListOf<Over>() }
    var said by remember { mutableStateOf<String?>(null) }
    val nav = remember { Nav({ over.add(it) }, { if (over.isNotEmpty()) over.removeAt(over.size - 1) }, { over.clear(); said = it }, { over.clear(); over.add(it) }) }
    BackHandler(over.isNotEmpty() && over.last() !is Over.Hand) { nav.back() }
    val link = app.link
    LaunchedEffect(link) {
        if (link != null) { app.link = null; app.model.run({ it.readRequest(link) }, app.onMain { r -> r.fold({ over.clear(); over.add(Over.Send(it)) }, { said = words(it) }) }) }
    }
    LaunchedEffect(said) { if (said != null) { kotlinx.coroutines.delay(5_000); said = null } }
    val top = over.lastOrNull()
    Column(Modifier.fillMaxSize()) {
        VaultAlarm(app.state.view?.vaults.orEmpty(), top is Over.Vault || top is Over.Confirm) { over.clear(); over.add(Over.Vault) }
        LockAlarm(app.state.network)
        Alarm(app.state.view?.info?.takenOver) { over.clear(); over.add(Over.Confirm(WalletAction.CancelRecovery, "Stop it now")) }
        Box(Modifier.weight(1f)) {
            key(top ?: tab) {
                when (top) {
                    null -> when (tab) { Tab.Money -> MoneyTab(activity, nav); Tab.Private -> PrivateTab(activity, nav); Tab.Offline -> OfflineTab(activity, nav); Tab.More -> MoreTab(activity, nav) }
                    is Over.Send -> Send(activity, nav, top)
                    is Over.Receive -> Receive(activity, nav, top.private)
                    is Over.Entry -> Entry(activity, nav, top.id, top.line)
                    is Over.Confirm -> Confirm(activity, nav, top)
                    is Over.Hand -> Hand(activity, nav, top.amount)
                    is Over.Way -> Way(activity, nav, top.id, top.to, top.amount)
                    is Over.HandOver -> HandOver(activity, nav, top.payment, top.given)
                    is Over.SignJoint -> SignJoint(activity, nav, top.text)
                    is Over.Contract -> ContractPage(activity, nav, top.id)
                    is Over.NewContract -> NewContract(activity, nav, top.code)
                    is Over.Call -> CallPage(activity, nav, top.contract, top.action)
                    is Over.SendAsset -> SendAsset(activity, nav, top.asset)
                    is Over.IslandPlace -> IslandPlace(activity, nav, top.island)
                    is Over.IslandTalk -> IslandTalk(activity, nav, top.lead, top.show)
                    Over.Island -> IslandPage(activity, nav)
                    Over.Limits -> Limits(activity, nav); Over.Zones -> Zones(nav); Over.Vault -> VaultPage(activity, nav); Over.Contracts -> Contracts(activity, nav)
                    Over.Staking -> Staking(activity, nav); Over.Validator -> ValidatorPage(activity, nav); Over.Nodes -> Nodes(activity, nav); Over.Settings -> Settings(activity, nav); Over.Backup -> Backup(activity, nav)
                    Over.Code -> ChangeCode(activity, nav); Over.Ledger -> Ledger(activity, nav); Over.Recovery -> RecoveryPage(activity, nav); Over.About -> About(nav)
                }
            }
            said?.let { Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(C.field).padding(20.dp, 8.dp)) { Text(it) } }
        }
        if (top == null) {
            Rule()
            Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars)) {
                for (t in Tab.entries) Box(Modifier.weight(1f).heightIn(min = 56.dp).clickable(role = Role.Tab) { tab = t; app.model.touch() }.semantics { selected = t == tab }, contentAlignment = Alignment.Center) {
                    Column(Modifier.padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Emblem(t.sign, t == tab)
                        BasicText(t.label, style = type(13.sp, if (t == tab) C.bone else C.quiet, if (t == tab) 600 else 500))
                    }
                }
            }
        } else Spacer(Modifier.windowInsetsPadding(WindowInsets.navigationBars))
    }
}
/** `done`: back to the tabs with one line of news. `instead`: back to them
 * and to this page, so that nothing already signed can be signed again. */
class Nav(val open: (Over) -> Unit, val back: () -> Unit, val done: (String?) -> Unit, val instead: (Over) -> Unit)

@Composable fun rememberOpenFile(got: (ByteArray) -> Unit): () -> Unit {
    val c = LocalContext.current
    val l = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { u: Uri? -> u?.let { c.contentResolver.openInputStream(it)?.use { i -> bounded(i, 20_000_000) } }?.let(got) }
    return { l.launch(arrayOf("*/*")) }
}
/** At most this many bytes; `readNBytes` came only with Android 13. */
private fun bounded(i: java.io.InputStream, most: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream(); val b = ByteArray(16_384)
    while (out.size() < most) { val n = i.read(b, 0, minOf(b.size, most - out.size())); if (n < 0) break; out.write(b, 0, n) }
    return out.toByteArray()
}
@Composable fun rememberSaveFile(done: (Boolean) -> Unit): (ByteArray) -> Unit {
    val c = LocalContext.current; var bytes by remember { mutableStateOf<ByteArray?>(null) }
    val l = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { u: Uri? ->
        if (u != null) done(try { c.contentResolver.openOutputStream(u)!!.use { it.write(bytes!!) }; true } catch (_: Exception) { false }); bytes = null }
    return { bytes = it; l.launch("bhram-backup.bhram") }
}
