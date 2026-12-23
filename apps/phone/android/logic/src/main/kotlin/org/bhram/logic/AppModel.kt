package org.bhram.logic

import org.bhram.core.*
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

enum class Gate { Starting, Empty, Locked, Open }

data class AppState(
    val gate: Gate = Gate.Starting,
    val view: Overview? = null,
    val offline: OfflineView? = null,
    val account: OfflineAccountView? = null,
    val island: IslandSide? = null,
    /** Approved islands, as the chain last had them. */
    val islands: List<IslandItem> = emptyList(),
    val route: RouteState = RouteState.Direct,
    val node: String? = null,
    /** Null until a node has answered since the wallet was opened. */
    val height: ULong? = null,
    val trouble: String? = null,
    /** What the node says about everyone; nothing of it touches this wallet's money. */
    val network: NetworkView? = null,
    /** Received notes whose settlement needs the chip, so the owner. */
    val waiting: Int = 0,
)

/** What a person reads when something went wrong. */
fun words(e: Throwable): String = when (e) {
    is PhoneException.Wallet -> e.text
    is PhoneException.WeakPasscode -> e.text
    is PhoneException.Transfer -> e.text.replaceFirstChar(Char::uppercase)
    is DeviceException.Failed -> e.reason.replaceFirstChar(Char::uppercase)
    is Told -> e.message ?: ""
    else -> "Something went wrong. Close the app and open it again."
}
/** An error whose text is meant for the person. */
class Told(text: String) : Exception(text)

/** Where a phone keeps wallets that are not in use. */
interface Shelf {
    /** Puts the present wallet away. Null: there was none. */
    fun setAside(): String?
    /** Undoes that after a failure. */
    fun bringBack(name: String)
    /** The present wallet, if any, changes places with this one. */
    fun use(name: String)
}

/**
 * Everything the screens need. All wallet calls run one after another on one
 * thread; `show` is called from that thread with each new state. What the
 * lines say, and every rule, comes from the Rust core.
 */
class AppModel(
    val wallet: PhoneWallet, private val node: HttpNode, private val hasWallet: () -> Boolean, private val shelf: Shelf? = null,
    @Volatile var idleMs: Long = 300_000, private val show: (AppState) -> Unit,
) {
    private val line = Executors.newSingleThreadScheduledExecutor { Thread(it, "wallet").apply { isDaemon = true } }
    @Volatile var state = AppState(); private set
    @Volatile private var touched = System.nanoTime()
    /** While two phones hand over a note, nothing else may hold the wallet up. */
    @Volatile var quiet = false
    /** The phone's chip key, once this phone was allowed to use one. */
    @Volatile var chip: SecurityChip? = null
    /** Each wallet of this phone has its own: asked for when one is opened. */
    @Volatile var findChip: (() -> SecurityChip?)? = null
    private var accountAt = 0L
    private var networkAt = 0L
    private var islandsAt = 0L
    /** Called on the wallet's thread after every look at the network. */
    @Volatile var after: ((PhoneWallet) -> Unit)? = null

    private fun set(s: AppState) { state = s; show(s) }

    /** `torDir`: Tor's folder. `onion`: the node's address there, while Tor is
     * chosen. Without it nothing that was given to Tor leaves openly. */
    fun start(savedNode: String?, torDir: String? = null, onion: String? = null) {
        node.address = savedNode
        line.execute { if (torDir != null) try { if (onion != null) wallet.useTor(torDir, onion) else wallet.useDirect(torDir, false) } catch (e: PhoneException) { set(state.copy(trouble = words(e))) }
            set(state.copy(gate = if (hasWallet()) Gate.Locked else Gate.Empty, node = savedNode)) }
        line.scheduleWithFixedDelay({ if (state.gate == Gate.Open && !quiet) { if (System.nanoTime() - touched > idleMs * 1_000_000) lockNow() else refresh() } }, 4, 4, TimeUnit.SECONDS)
    }
    fun touch() { touched = System.nanoTime() }

    /** Runs `work` on the wallet thread and hands back the result or the reason. */
    fun <T> run(work: (PhoneWallet) -> T, done: (Result<T>) -> Unit) { line.execute { done(runCatching { work(wallet) }) } }

    fun create(code: String, done: (Result<String>) -> Unit) = run({ w -> w.create(code); val phrase = w.reveal(code); opened(); phrase }, done)
    fun restore(code: String, phrase: String, done: (Result<Unit>) -> Unit) = run({ w -> instead { w.restore(code, phrase) } }, done)
    fun restoreShares(code: String, parts: List<String>, done: (Result<Unit>) -> Unit) = run({ w -> instead { w.restoreShares(code, parts) } }, done)
    fun import(file: ByteArray, filePassword: String, code: String, done: (Result<Unit>) -> Unit) = run({ w -> instead { w.importBackup(file, filePassword, code) } }, done)
    fun unlock(code: String, done: (Result<Unit>) -> Unit) = run({ it.unlock(code); opened() }, done)
    /** A wallet in the place of the locked one, which stays on this phone. */
    private fun instead(make: () -> Unit) {
        val old = if (hasWallet()) shelf?.setAside() else null
        try { make() } catch (e: Exception) { if (old != null) shelf?.bringBack(old); throw e }
        opened()
    }
    /** Another wallet of this phone; it is locked then. */
    fun use(name: String, done: (Result<Unit>) -> Unit) = run({ shelf?.use(name); lockNow() }, done)
    private fun opened() {
        touch()
        // Without this a phone that never paid offline could not accept.
        findChip?.let { chip = it() }
        wallet.offline(); wallet.useChip(chip)
        accountAt = 0; networkAt = 0; islandsAt = 0
        set(state.copy(gate = Gate.Open, height = null, trouble = null)); read(); line.execute(::refresh)
    }

    fun lock() { line.execute(::lockNow) }
    private fun lockNow() { wallet.lock(); set(AppState(gate = if (hasWallet()) Gate.Locked else Gate.Empty, node = state.node)) }

    /** The open way, or a SOCKS5 proxy. What was given to Tor is not sent there
     * unless `openly`. */
    fun useNode(torDir: String, text: String, openly: Boolean, proxy: String?, done: (Result<Pair<String, String?>>) -> Unit) = run({ val a = nodeAddress(text); val p = proxy?.let(::proxyAddress); wallet.useDirect(torDir, openly); node.proxy = p; node.address = a; networkAt = 0; set(state.copy(node = a, height = null, network = null)); refresh(); a to p }, done)
    fun useTor(dir: String, onion: String, done: (Result<Unit>) -> Unit) = run({ wallet.useTor(dir, onion); networkAt = 0; set(state.copy(height = null, network = null)); refresh() }, done)
    fun islandsChanged() { line.execute { islandsAt = 0 }; refreshSoon() }
    fun refreshSoon() { line.execute { if (state.gate == Gate.Open && !quiet) refresh() } }

    /** Prepares, signs and sends in one step, for things that were just shown. */
    fun act(action: WalletAction, done: (Result<WalletPayment>) -> Unit) = run({ it.confirm(it.prepare(action).draft).also { read() } }, done)

    /** Lets this phone pay offline. `key` makes the chip key and its evidence
     * for a challenge; null, or a phone without one, registers without. */
    fun registerPhone(key: ((ByteArray) -> Pair<SecurityChip, ByteArray>?)?, done: (Result<WalletPayment>) -> Unit) = run({ w ->
        val made = try { key?.invoke(w.chipChallenge()) } catch (_: Exception) { null }
        val sent = try { w.confirm(w.prepare(WalletAction.OfflineRegister(made?.second)).draft).also { if (it.nodeSaid != null) throw Told(it.nodeSaid!!) } }
            catch (e: Exception) {
                if (made == null) throw e
                // The network does not take this family of chips: smaller notes.
                w.payments().firstOrNull { it.kind == "offline_register" && it.state == PaymentState.PENDING }?.let { p -> w.cancelAndWait(p.id) }
                return@run w.confirm(w.prepare(WalletAction.OfflineRegister(null)).draft)
            }
        if (made != null) { chip = made.first; w.useChip(chip) }
        sent
    }, done)

    /** After the owner showed himself: the chip signs what is waiting. */
    fun settleNow(done: (Result<Unit>) -> Unit) = run({ it.settleOffline(true); set(state.copy(waiting = 0)); read() }, done)

    private fun refresh() {
        val way = try { wallet.routeState() } catch (_: PhoneException) { RouteState.Direct }; if (way != state.route) set(state.copy(route = way))
        val trouble = if (way is RouteState.Connecting) "Connecting to Tor: ${way.percent}%" else if (way is RouteState.Failed) way.why else if (way is RouteState.Direct && node.address == null) "Choose a node to see your coins." else try {
            val r = wallet.sync(); wallet.resend(false)
            set(state.copy(height = r.height))
            wallet.settleIslands()
            if (System.nanoTime() - islandsAt > NETWORK_NS || islandsAt == 0L) { set(state.copy(islands = wallet.islandList())); islandsAt = System.nanoTime() }
            if (r.offlineError == null) set(state.copy(waiting = wallet.settleOffline(false).waiting.toInt()))
            if (System.nanoTime() - accountAt > ACCOUNT_NS || accountAt == 0L) { set(state.copy(account = wallet.offlineAccount())); accountAt = System.nanoTime() }
            if (System.nanoTime() - networkAt > NETWORK_NS || networkAt == 0L) { set(state.copy(network = wallet.lookAtNetwork())); networkAt = System.nanoTime() }
            r.recoveryError?.let { "Nobody could say whether a recovery of this wallet is running: $it" } ?: r.privateError ?: r.offlineError ?: r.contractError
        } catch (e: Exception) { words(e) }
        if (trouble == null) after?.invoke(wallet)
        try { read(); set(state.copy(trouble = trouble)) } catch (e: Exception) { set(state.copy(trouble = words(e))) }
    }
    private fun read() { set(state.copy(view = wallet.overview(), offline = wallet.offline(), island = wallet.islandSide())) }
    fun close() { line.shutdownNow() }
    private companion object { const val ACCOUNT_NS = 15_000_000_000L; const val NETWORK_NS = 20_000_000_000L }
}

/** Asks the node about one payment on a thread of its own, until it is over
 * or nobody looks any more. */
class Follower(private val passage: Passage) {
    @Volatile private var on = true
    private val line = Thread({
        while (on) {
            val t = System.nanoTime()
            if (try { !passage.listen() } catch (_: PhoneException) { true }) break
            // A node that answers at once is not asked without a pause.
            val rest = 400 - (System.nanoTime() - t) / 1_000_000
            if (rest > 0) try { Thread.sleep(rest) } catch (_: InterruptedException) { break }
        }
    }, "passage").apply { isDaemon = true; start() }
    fun stop() { on = false; line.interrupt() }
}
