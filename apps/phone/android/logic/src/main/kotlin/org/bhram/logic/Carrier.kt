package org.bhram.logic

import org.bhram.core.BundleReceiver
import org.bhram.core.BundleSender
import org.bhram.core.PhoneException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class CarrierException(message: String) : Exception(message)

/**
 * Sends one bundle over every radio at once and waits for the next one from
 * the other phone. No radio is needed for certain: any mix of packets that is
 * large enough rebuilds the bundle.
 *
 * There is no "received" message. The other phone can only send bundle n+1
 * after it has bundle n, so the first good packet of n+1 says that n arrived.
 */
class Carrier(private val radios: List<Radio>, private val onState: (Map<RadioKind, RadioState>) -> Unit = {}) : RadioListener {
    private val inbox = LinkedBlockingQueue<ByteArray>(4096)
    private val states = ConcurrentHashMap<RadioKind, RadioState>()
    @Volatile private var closed = false

    fun open(waits: Boolean) { for (r in radios) r.open(waits, this) }

    override fun onPacket(from: RadioKind, packet: ByteArray) { inbox.offer(packet) }
    override fun onState(of: RadioKind, state: RadioState) { states[of] = state; onState(HashMap(states)) }

    private fun push(out: BundleSender) {
        for (r in radios) if (states[r.kind] == RadioState.Ready) r.offer(out.packet(r.mtu.toUInt()))
    }

    /** `out` is repeated until the answer begins; returns the whole answer. */
    fun exchange(out: BundleSender?, into: BundleReceiver, timeoutMs: Long, onProgress: (Int) -> Unit = {}): ByteArray {
        val end = System.nanoTime() + timeoutMs * 1_000_000
        var answered = out == null
        while (System.nanoTime() < end) {
            if (closed) throw CarrierException("Stopped.")
            if (!answered) push(out!!)
            var packet = inbox.poll(if (answered) 200 else 15, TimeUnit.MILLISECONDS)
            while (packet != null) {
                try {
                    val done = into.packet(packet)
                    answered = true
                    if (done != null) return done
                    onProgress(into.progress().toInt())
                } catch (_: PhoneException) { /* damaged, or still the bundle before: not ours */ }
                packet = inbox.poll()
            }
        }
        throw CarrierException("The other phone did not answer. Hold the phones together and try again.")
    }

    /** The last bundle has no answer, so it is repeated for a while. */
    fun last(out: BundleSender, forMs: Long) {
        val end = System.nanoTime() + forMs * 1_000_000
        while (System.nanoTime() < end && !closed) { push(out); Thread.sleep(15) }
    }

    fun close() { closed = true; for (r in radios) r.close() }
}
