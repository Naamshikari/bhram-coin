package org.bhram.logic

import org.bhram.core.BundleReceiver
import org.bhram.core.BundleSender
import org.bhram.core.DeviceKey
import org.bhram.core.Handover
import org.bhram.core.HandoverMessage
import org.bhram.core.HowFar
import org.bhram.core.RangingReport

/** Measures the distance with this phone's own radio. */
interface Ranger {
    /** What the other phone needs to answer our pulses. Empty: cannot measure. */
    fun token(): ByteArray
    /** Blocks until there is a report. Null: no measurement. */
    fun measure(theirs: ByteArray, key: ByteArray, iStart: Boolean): RangingReport?
}

data class Meeting(val handover: Handover, val value: ULong, val number: String, val distance: HowFar)

/**
 * Two phones meet: request, answer, both ranging tokens, distance. After this
 * both screens show the same number and what is known about the distance.
 */
class Nearby(
    private val device: DeviceKey, private val genesis: String, private val carrier: Carrier,
    private val ranger: Ranger?, private val now: () -> ULong = { System.currentTimeMillis().toULong() },
    private val timeoutMs: Long = 60_000,
) {
    /** This phone asks for `micro`. */
    fun ask(micro: ULong, onProgress: (Int) -> Unit = {}): Meeting {
        val h = Handover.receive(device, genesis, micro, now())
        carrier.open(waits = true)
        val hello = carrier.exchange(BundleSender.opening(genesis, 0uL, h.opening()), BundleReceiver.opening(genesis, 1uL), timeoutMs, onProgress)
        h.answered(hello)
        val theirs = tokenOf(h, carrier.exchange(h.sender(2uL, h.seal(HandoverMessage.RangingToken(ranger?.token() ?: NONE))), h.receiver(3uL), timeoutMs))
        return meet(h, theirs)
    }

    /** This phone pays whoever asks. */
    fun answer(onProgress: (Int) -> Unit = {}): Meeting {
        carrier.open(waits = false)
        val invitation = carrier.exchange(null, BundleReceiver.opening(genesis, 0uL), timeoutMs, onProgress)
        val h = Handover.give(device, genesis, invitation, now())
        val theirs = tokenOf(h, carrier.exchange(BundleSender.opening(genesis, 1uL, h.opening()), h.receiver(2uL), timeoutMs))
        carrier.last(h.sender(3uL, h.seal(HandoverMessage.RangingToken(ranger?.token() ?: NONE))), 1_500)
        return meet(h, theirs)
    }

    private fun tokenOf(h: Handover, sealed: ByteArray): ByteArray =
        (h.open(sealed) as? HandoverMessage.RangingToken)?.token ?: throw CarrierException("The other phone does not follow the rules.")

    private fun meet(h: Handover, theirs: ByteArray): Meeting {
        val report = if (theirs.isEmpty()) null else try { ranger?.measure(theirs, h.rangingKey(), h.isGiver()) } catch (_: Exception) { null }
        return Meeting(h, h.value(), h.number(), h.howFar(report, now()))
    }
    private companion object { val NONE = ByteArray(0) }
}
