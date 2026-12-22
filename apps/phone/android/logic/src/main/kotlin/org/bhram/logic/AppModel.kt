package org.bhram.logic

import org.bhram.core.*
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

enum class Gate { Starting, Empty, Locked, Open }

/** One line of the payment list. */
data class Line(val id: String, val title: String, val signed: String, val state: PaymentState, val whenMs: ULong, val who: String?)

data class AppState(
    val gate: Gate = Gate.Starting,
    val info: WalletInfo? = null,
    val balance: WalletBalance? = null,
    val lines: List<Line> = emptyList(),
    val positions: List<StakePosition> = emptyList(),
    val budgets: List<BudgetView> = emptyList(),
    val node: String? = null,
    /** Null until a node has answered since the wallet was opened. */
    val height: ULong? = null,
    val trouble: String? = null,
)

/** What a person reads when something went wrong. */
fun words(e: Throwable): String = when (e) {
    is PhoneException.Wallet -> e.text
    is PhoneException.WeakPasscode -> e.text
    is PhoneException.Transfer -> e.text.replaceFirstChar(Char::uppercase)
    is DeviceException.Failed -> e.reason
    is CarrierException, is IllegalArgumentException -> e.message ?: "Something went wrong."
    else -> "Something went wrong. Close the app and open it again."
}

fun short(address: String): String = if (address.length < 20) address else "${address.take(10)}…${address.takeLast(6)}"

fun titleOf(kind: String, gained: Boolean): String = when (kind) {
    "send", "transfer" -> if (gained) "Received" else "Sent"
    "stake" -> "Staked"; "unstake" -> "Unstaked"; "withdraw" -> "Taken back"; "bond" -> "Bond posted"; "unbond" -> "Bond returning"
    "budget" -> "Budget set"; "release" -> "From a budget"; "combine" -> "Notes combined"; "cancel" -> "Cancelled"
    "faucet" -> "Coins from the network"; "duty_answer" -> "Node check"; "lock_up" -> "Locked"
    else -> "Entry"
}

/** Unfinished payments first, then what is in blocks, newest first. */
fun linesOf(payments: List<WalletPayment>, history: List<HistoryEntry>): List<Line> {
    val own = payments.associateBy { it.id }
    val open = payments.filter { it.state != PaymentState.FINAL }.map { Line(it.id, titleOf(it.kind, false), if (it.amount > 0uL) formatAmount(it.amount) else "", it.state, it.timeMs, it.to) }
    val done = history.map { h ->
        val p = own[h.id]; val gained = h.gained > 0uL
        // The fee is shown on the payment itself, not added to the amount.
        val net = if (gained) h.gained else if (h.lost > h.fee) h.lost - h.fee else 0uL
        val sum = if (p != null && p.kind != "send" && p.amount > 0uL) p.amount else net
        val plain = h.kind == "transfer" && (p == null || p.kind == "send" || p.kind == "release")
        Line(h.id, titleOf(p?.kind ?: h.kind, gained), if (sum == 0uL) "" else (if (plain) (if (gained) "+" else "−") else "") + formatAmount(sum), PaymentState.FINAL, h.timeMs, h.with.firstOrNull())
    }
    return open.sortedByDescending { it.whenMs } + done
}

/**
 * Everything the screens need. All wallet calls run one after another on one
 * thread; `show` is called from that thread with each new state.
 */
class AppModel(private val wallet: PhoneWallet, private val node: HttpNode, private val hasWallet: () -> Boolean, private val show: (AppState) -> Unit) {
    private val line = Executors.newSingleThreadScheduledExecutor { Thread(it, "wallet").apply { isDaemon = true } }
    @Volatile var state = AppState(); private set
    @Volatile private var touched = System.nanoTime()

    private fun set(s: AppState) { state = s; show(s) }

    fun start(savedNode: String?) {
        node.address = savedNode
        line.execute { set(state.copy(gate = if (hasWallet()) Gate.Locked else Gate.Empty, node = savedNode)) }
        line.scheduleWithFixedDelay({ if (state.gate == Gate.Open) { if (idle()) lockNow() else refresh() } }, 4, 4, TimeUnit.SECONDS)
    }
    fun touch() { touched = System.nanoTime() }
    private fun idle() = System.nanoTime() - touched > IDLE_NS

    /** Runs `work` on the wallet thread and hands back the result or the reason. */
    fun <T> run(work: (PhoneWallet) -> T, done: (Result<T>) -> Unit) { line.execute { done(runCatching { work(wallet) }) } }

    fun create(code: String, done: (Result<String>) -> Unit) = run({ w -> val i = w.create(code); val words = w.reveal(code); opened(i); words }, done)
    fun restore(code: String, words: String, done: (Result<Unit>) -> Unit) = run({ opened(it.restore(code, words)) }, done)
    fun import(file: ByteArray, filePassword: String, code: String, done: (Result<Unit>) -> Unit) = run({ it.importBackup(file, filePassword, code); opened(it.info()) }, done)
    fun unlock(code: String, done: (Result<Unit>) -> Unit) = run({ opened(it.unlock(code)) }, done)
    private fun opened(i: WalletInfo) { touch(); set(state.copy(gate = Gate.Open, info = i, height = null, trouble = null)); read(); line.execute { refresh() } }

    fun lock() { line.execute { lockNow() } }
    private fun lockNow() { wallet.lock(); set(AppState(gate = Gate.Locked, node = state.node)) }

    fun useNode(text: String, done: (Result<String>) -> Unit) = run({ val a = nodeAddress(text); node.address = a; set(state.copy(node = a, height = null)); refresh(); a }, done)
    fun refreshSoon() { line.execute { if (state.gate == Gate.Open) refresh() } }

    private fun refresh() {
        val trouble = if (node.address == null) "Choose a node to see your coins." else try {
            val h = wallet.sync(); wallet.resend(false); set(state.copy(height = h)); null
        } catch (e: Exception) { words(e) }
        try { set(state.copy(trouble = trouble)); read() } catch (e: Exception) { set(state.copy(trouble = words(e))) }
    }
    private fun read() {
        set(state.copy(info = wallet.info(), balance = wallet.balance(), lines = linesOf(wallet.payments(), wallet.history(0u, 200u)), positions = wallet.positions(), budgets = wallet.budgets()))
    }
    fun close() { line.shutdownNow() }
    private companion object { const val IDLE_NS = 300_000_000_000L }
}
