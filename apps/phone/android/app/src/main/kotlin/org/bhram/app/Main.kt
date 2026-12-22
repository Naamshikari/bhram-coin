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
import androidx.compose.foundation.Image
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import org.bhram.core.*
import org.bhram.logic.Gate
import org.bhram.logic.words

enum class Tab(val label: String, val sign: Int) { Money("Core", R.drawable.tab_core), Private("Shielded", R.drawable.tab_shielded), Offline("Offline", R.drawable.tab_offline), More("More", R.drawable.tab_more) }
/** A page above the tabs. */
sealed interface Over {
    data class Send(val request: MoneyRequest? = null, val private: Boolean = false) : Over
    data class Receive(val private: Boolean = false) : Over
    data class Entry(val id: String) : Over
    data class Confirm(val title: String, val action: WalletAction, val facts: List<Pair<String, String>>, val note: String?, val verb: String) : Over
    data class Hand(val amount: ULong?) : Over
    data object Budgets : Over; data object Backup : Over; data object Node : Over; data object Code : Over; data object History : Over; data object Recovery : Over; data object About : Over
}

@Composable
fun Root(activity: MainActivity) {
    val app = activity.app; val s = app.state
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
    val nav = remember { Nav({ over.add(it) }, { if (over.isNotEmpty()) over.removeAt(over.size - 1) }, { over.clear(); said = it }) }
    BackHandler(over.isNotEmpty() && over.last() !is Over.Hand) { nav.back() }
    val link = app.link
    LaunchedEffect(link) {
        if (link != null) { app.link = null; app.model.run({ it.readRequest(link) }, app.onMain { r -> r.fold({ over.clear(); over.add(Over.Send(it)) }, { said = words(it) }) }) }
    }
    LaunchedEffect(said) { if (said != null) { kotlinx.coroutines.delay(5_000); said = null } }
    val top = over.lastOrNull()
    Column(Modifier.fillMaxSize()) {
        Alarm(app.state.view?.info?.takenOver) { over.clear(); over.add(Over.Confirm("Stop the recovery", WalletAction.CancelRecovery, emptyList(), "The recovery ends at once. Whoever started it has your 24 words and can start again, so move your coins to a new wallet afterwards.", "Stop it now")) }
        Box(Modifier.weight(1f)) {
            key(top ?: tab) {
                when (top) {
                    null -> when (tab) { Tab.Money -> MoneyTab(activity, nav); Tab.Private -> PrivateTab(activity, nav); Tab.Offline -> OfflineTab(activity, nav); Tab.More -> MoreTab(activity, nav) }
                    is Over.Send -> Send(activity, nav, top)
                    is Over.Receive -> Receive(activity, nav, top.private)
                    is Over.Entry -> Entry(activity, nav, top.id)
                    is Over.Confirm -> Confirm(activity, nav, top)
                    is Over.Hand -> Hand(activity, nav, top.amount)
                    Over.Budgets -> Budgets(activity, nav); Over.Backup -> Backup(activity, nav); Over.Node -> NodePage(activity, nav)
                    Over.Code -> ChangeCode(activity, nav); Over.History -> History(activity, nav); Over.Recovery -> RecoveryPage(activity, nav); Over.About -> About(nav)
                }
            }
            said?.let { Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(C.field).padding(20.dp, 8.dp)) { Text(it) } }
        }
        if (top == null) {
            Rule()
            Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.navigationBars)) {
                for (t in Tab.entries) Box(Modifier.weight(1f).heightIn(min = 56.dp).clickable(role = Role.Tab) { tab = t; app.model.touch() }.semantics { selected = t == tab }, contentAlignment = Alignment.Center) {
                    Column(Modifier.padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Image(painterResource(t.sign), null, Modifier.size(24.dp), colorFilter = ColorFilter.tint(if (t == tab) C.light else C.gold))
                        BasicText(t.label, style = type(13.sp, if (t == tab) C.bone else C.quiet, if (t == tab) 600 else 500))
                    }
                }
            }
        } else Spacer(Modifier.windowInsetsPadding(WindowInsets.navigationBars))
    }
}
/** `done`: back to the tabs with one line of news. */
class Nav(val open: (Over) -> Unit, val back: () -> Unit, val done: (String?) -> Unit)

@Composable fun rememberOpenFile(got: (ByteArray) -> Unit): () -> Unit {
    val c = LocalContext.current
    val l = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { u: Uri? -> u?.let { c.contentResolver.openInputStream(it)?.use { i -> i.readNBytes(20_000_000) } }?.let(got) }
    return { l.launch(arrayOf("*/*")) }
}
@Composable fun rememberSaveFile(done: (Boolean) -> Unit): (ByteArray) -> Unit {
    val c = LocalContext.current; var bytes by remember { mutableStateOf<ByteArray?>(null) }
    val l = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { u: Uri? ->
        if (u != null) done(try { c.contentResolver.openOutputStream(u)!!.use { it.write(bytes!!) }; true } catch (_: Exception) { false }); bytes = null }
    return { bytes = it; l.launch("bhram-backup.bhram") }
}
