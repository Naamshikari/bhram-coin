package org.bhram.logic

import org.bhram.core.*
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Everything that can carry a packet to the phone next to this one. */
enum class RadioKind { Nfc, Bluetooth, Wifi, Qr }
enum class RadioState { Missing, Off, NoPermission, Searching, Ready, Lost }

interface RadioListener {
    fun onPacket(from: RadioKind, packet: ByteArray)
    fun onState(of: RadioKind, state: RadioState)
}

/**
 * One radio or screen. Packets may be lost, doubled, damaged or arrive in any
 * order: the core deals with all of that.
 */
interface Radio {
    val kind: RadioKind
    /** Largest packet, at least `smallestPacket()` of the core. */
    val mtu: Int
    /** The phone that asks for money waits, the other one looks for it. */
    fun open(asks: Boolean, listener: RadioListener)
    /** Can take a packet right now without waiting. */
    fun free(): Boolean
    fun send(packet: ByteArray)
    fun close()
}

/** A radio that can also put a question to every phone near here. */
interface Room {
    /** `heard` is called with each complete answer, from any thread. */
    fun ask(question: ByteArray, heard: (ByteArray) -> Unit)
}

/** Measures the distance with this phone's own radio. */
interface Ranger {
    /** What the other phone needs to find our pulses. Empty: cannot measure. */
    fun token(): ByteArray
    /** Blocks until there is a report. Null: no measurement. */
    fun measure(theirs: ByteArray, key: ByteArray, iStart: Boolean): RangingReport?
}

enum class Stage {
    Looking,
    /** Both screens show the number; this person decides. */
    Compare,
    /** This person said yes; the other phone is next. */
    Waiting,
    /** Giver: they want it, the last question to this person. */
    HandOver,
    Received, Delivered, Refused, Failed,
}

data class ExchangeState(
    val stage: Stage = Stage.Looking,
    val radios: Map<RadioKind, RadioState> = emptyMap(),
    val progress: Int = 0,
    val meeting: Meeting? = null,
    /** Null while it is being measured. */
    val distance: HowFar? = null,
    val claimBeforeMs: ULong? = null,
    /** Another phone near here holds the same note. */
    val copyNear: Boolean = false,
    val problem: String? = null,
)

/** One offline payment: pumps packets between the core and the radios. */
class Exchange(private val talk: Talk, private val radios: List<Radio>, private val ranger: Ranger?, private val show: (ExchangeState) -> Unit) : RadioListener {
    private val inbox = LinkedBlockingQueue<ByteArray>(4096)
    private val states = ConcurrentHashMap<RadioKind, RadioState>()
    private val tasks = LinkedBlockingQueue<() -> Unit>()
    @Volatile private var over = false
    @Volatile var state = ExchangeState(); private set
    private lateinit var pump: Thread

    fun start() {
        for (r in radios) r.open(!talk.isGiver(), this)
        pump = thread(name = "exchange", isDaemon = true) { try { loop() } catch (_: InterruptedException) { } finally { for (r in radios) r.close() } }
    }

    override fun onPacket(from: RadioKind, packet: ByteArray) { inbox.offer(packet) }
    override fun onState(of: RadioKind, state: RadioState) { states[of] = state; tasks.offer { set(this.state.copy(radios = HashMap(states))) } }

    /** Receiver: the numbers match, or not. */
    fun decide(yes: Boolean) { tasks.offer { guard { talk.decide(yes); set(state.copy(stage = if (yes) Stage.Waiting else Stage.Refused)) } } }
    /** Giver: the numbers match; wait for their yes. */
    fun confirm() { tasks.offer { confirmed = true; if (state.stage == Stage.Compare) set(state.copy(stage = if (agreed) Stage.HandOver else Stage.Waiting)) } }
    /** Giver: hand it over. Cannot be undone. */
    fun give() { tasks.offer { if (state.stage == Stage.HandOver) guard { talk.give(); set(state.copy(stage = Stage.Waiting)) } } }
    /** Ends it. What was given stays given. */
    fun stop() { over = true; if (::pump.isInitialized) pump.interrupt(); try { talk.stop() } catch (_: Exception) { } }

    private var confirmed = false
    private var agreed = false
    private fun set(s: ExchangeState) { state = s; show(s) }
    private fun guard(work: () -> Unit) { try { work() } catch (e: PhoneException) { set(state.copy(stage = Stage.Failed, problem = words(e))) } }

    private fun loop() {
        while (!over) {
            generateSequence { tasks.poll() }.forEach { it() }
            if (state.stage != Stage.Failed) guard {
                for (r in radios) if (states[r.kind] == RadioState.Ready && r.free()) talk.nextPacket(r.mtu.toUInt())?.let(r::send)
            }
            var p = inbox.poll(10, TimeUnit.MILLISECONDS)
            if (p != null) guard {
                while (p != null) { talk.packet(p!!).forEach(::event); p = inbox.poll() }
                val n = talk.progress().toInt()
                if (n != state.progress) set(state.copy(progress = n))
            }
        }
    }

    private fun event(e: TalkEvent) {
        when (e) {
            is TalkEvent.Met -> { set(state.copy(stage = Stage.Compare, meeting = e.meeting)); askAround() }
            is TalkEvent.Measure -> measure(e)
            is TalkEvent.Agreed -> { agreed = true; if (confirmed) set(state.copy(stage = Stage.HandOver)) }
            is TalkEvent.Refused -> set(state.copy(stage = Stage.Refused))
            is TalkEvent.Received -> set(state.copy(stage = Stage.Received, claimBeforeMs = e.claimBeforeMs))
            is TalkEvent.Delivered -> set(state.copy(stage = Stage.Delivered))
        }
    }
    /** Receiver: is there a second phone with this note? */
    private fun askAround() {
        val q = talk.nearbyQuestion() ?: return
        for (r in radios) (r as? Room)?.ask(q) { a -> tasks.offer { guard { if (talk.nearbyIsCopy(a)) set(state.copy(copyNear = true, meeting = talk.meeting())) } } }
    }
    private fun measure(e: TalkEvent.Measure) {
        val r = ranger
        if (r == null || e.token.isEmpty()) { set(state.copy(distance = HowFar.NOT_CHECKED)); return }
        thread(name = "ranging", isDaemon = true) {
            val report = try { r.measure(e.token, e.key, e.iStart) } catch (_: Exception) { null }
            tasks.offer { set(state.copy(distance = try { talk.howFar(report) } catch (_: PhoneException) { HowFar.NOT_CHECKED })) }
        }
    }
}
