package org.bhram.app

import android.app.Application
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.SystemBarStyle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.bhram.core.PhoneException
import org.bhram.core.PhoneWallet
import org.bhram.logic.AppModel
import org.bhram.logic.AppState
import org.bhram.logic.Gate
import org.bhram.logic.HttpNode

class App : Application() {
    lateinit var vault: Vault private set
    lateinit var model: AppModel private set
    var state by mutableStateOf(AppState()); private set
    /** A payment link another app opened. */
    var link by mutableStateOf<String?>(null)
    private val main = Handler(Looper.getMainLooper())
    private val notes by lazy { getSharedPreferences("app", MODE_PRIVATE) }

    override fun onCreate() {
        super.onCreate()
        vault = Vault(this)
        val node = HttpNode()
        model = AppModel(PhoneWallet(vault, node, BuildConfig.GENESIS), node, vault::hasWallet) { s ->
            if (s.gate == Gate.Locked) vault.close()
            main.post { state = s }
        }
        model.chip = ChipKey.existing(); model.idleMs = lockAfter * 60_000L
        model.after = notices::keep
        model.start(nodeAddress, onion?.let { torDir to it })
        notices.plan()
    }
    /** Minutes without a touch before the wallet locks itself. */
    val lockAfter: Int get() = notes.getInt("lock", 5)
    fun keepLockAfter(minutes: Int) { notes.edit().putInt("lock", minutes).apply(); model.idleMs = minutes * 60_000L }
    fun keepNode(address: String) { notes.edit().putString("node", address).apply() }
    val nodeAddress: String? get() = notes.getString("node", null) ?: BuildConfig.NODE.ifEmpty { null }
    /** The node's onion address while Tor is chosen. */
    val onion: String? get() = notes.getString("onion", null)
    fun keepOnion(address: String?) { notes.edit().putString("onion", address).apply(); notices.plan() }
    /** Tor's own folder: its list of relays, and what was sent through it. */
    val torDir get() = java.io.File(noBackupFilesDir, "tor").path
    val notices by lazy { Notices(this) }
    fun <T> onMain(f: (T) -> Unit): (T) -> Unit = { x -> main.post { f(x) } }
}

class MainActivity : ComponentActivity() {
    val app get() = application as App
    private var asked: ((Boolean) -> Unit)? = null
    private val ask = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r -> asked?.invoke(r.values.all { it }); asked = null; if (app.state.gate == Gate.Open) ear.start() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // No picture of the wallet in the app switcher or a screenshot.
        if (!BuildConfig.DEBUG) window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        enableEdgeToEdge(SystemBarStyle.dark(0), SystemBarStyle.dark(0))
        take(intent)
        setContent { Root(this) }
    }
    override fun onNewIntent(intent: Intent) { super.onNewIntent(intent); take(intent) }
    private fun take(i: Intent?) { i?.data?.takeIf { it.scheme == "bhram" }?.let { app.link = it.toString() } }
    /** Answers the question of a shop near here, while the wallet is open. */
    val ear by lazy { Ear(applicationContext) { q -> try { app.model.wallet.nearbyReply(q) } catch (_: PhoneException) { null } } }
    override fun onStart() { super.onStart(); if (app.state.gate == Gate.Open) ear.start() }
    override fun onStop() { ear.stop(); super.onStop() }
    override fun onUserInteraction() { super.onUserInteraction(); app.model.touch() }

    fun need(permissions: List<String>, then: (Boolean) -> Unit) {
        val missing = permissions.filter { checkSelfPermission(it) != android.content.pm.PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) then(true) else { asked = then; ask.launch(missing.toTypedArray()) }
    }
}
