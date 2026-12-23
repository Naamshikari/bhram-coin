package org.bhram.app

import android.content.ComponentName
import android.nfc.NfcAdapter
import android.nfc.cardemulation.CardEmulation
import android.nfc.cardemulation.HostApduService
import android.nfc.tech.IsoDep
import android.os.Bundle
import org.bhram.logic.Radio
import org.bhram.logic.RadioKind
import org.bhram.logic.RadioListener
import org.bhram.logic.RadioState
import java.io.IOException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * Two phones back to back. The phone that asks behaves like a card, the one
 * that pays reads it, also when the reader is an iPhone. Every command brings
 * one packet there and one back; an empty one means "nothing right now".
 */
private val SELECT = byteArrayOf(0x00, 0xA4.toByte(), 0x04, 0x00, 0x08, 0xF0.toByte(), 0x42, 0x48, 0x52, 0x41, 0x4D, 0x30, 0x31, 0x00)
private val OK = byteArrayOf(0x90.toByte(), 0x00)
private val NO = byteArrayOf(0x6A, 0x82.toByte())
private const val PACKET = 240

/** Shared by the radio and the system's card service, which are two objects. */
private object Card {
    @Volatile var listener: RadioListener? = null
    val out = ArrayBlockingQueue<ByteArray>(2)
}

class CardService : HostApduService() {
    override fun processCommandApdu(c: ByteArray, extras: Bundle?): ByteArray {
        val l = Card.listener ?: return NO
        if (c.size >= 13 && c.copyOf(13).contentEquals(SELECT.copyOf(13))) { l.onState(RadioKind.Nfc, RadioState.Ready); return OK }
        if (c.size < 5 || c[0] != 0x80.toByte() || c[1] != 0x10.toByte()) return NO
        val n = c[4].toInt() and 255
        if (n > 0 && c.size >= 5 + n) l.onPacket(RadioKind.Nfc, c.copyOfRange(5, 5 + n))
        return (Card.out.poll() ?: ByteArray(0)) + OK
    }
    override fun onDeactivated(reason: Int) { Card.listener?.onState(RadioKind.Nfc, RadioState.Searching) }
}

class NfcRadio(private val activity: MainActivity) : Radio {
    override val kind = RadioKind.Nfc
    override val mtu = PACKET
    private val nfc: NfcAdapter? = NfcAdapter.getDefaultAdapter(activity)
    private val out = ArrayBlockingQueue<ByteArray>(2)
    @Volatile private var open = false
    private var asks = false

    override fun open(asks: Boolean, listener: RadioListener) {
        this.asks = asks
        val a = nfc
        if (a == null) return listener.onState(kind, RadioState.Missing)
        if (!a.isEnabled) return listener.onState(kind, RadioState.Off)
        open = true
        listener.onState(kind, RadioState.Searching)
        activity.runOnUiThread {
            if (asks) {
                Card.out.clear(); Card.listener = listener
                try { CardEmulation.getInstance(a).setPreferredService(activity, ComponentName(activity, CardService::class.java)) }
                catch (_: Exception) { listener.onState(kind, RadioState.Missing) }
            } else {
                a.enableReaderMode(activity, { tag -> IsoDep.get(tag)?.let { thread(name = "nfc") { read(it, listener) } } },
                    NfcAdapter.FLAG_READER_NFC_A or NfcAdapter.FLAG_READER_NFC_B or NfcAdapter.FLAG_READER_SKIP_NDEF_CHECK or NfcAdapter.FLAG_READER_NO_PLATFORM_SOUNDS, null)
            }
        }
    }
    private fun read(card: IsoDep, l: RadioListener) {
        try {
            card.use {
                it.connect(); it.timeout = 2_000
                if (!it.transceive(SELECT).contentEquals(OK)) return
                l.onState(kind, RadioState.Ready)
                while (open) {
                    val p = out.poll(5, TimeUnit.MILLISECONDS) ?: ByteArray(0)
                    val head = byteArrayOf(0x80.toByte(), 0x10, 0, 0)
                    // With data: length, data, "up to 256 back". Without: only the last.
                    val r = it.transceive(if (p.isEmpty()) head + 0 else head + p.size.toByte() + p + 0)
                    if (r.size < 2 || r[r.size - 2] != OK[0] || r[r.size - 1] != OK[1]) return
                    if (r.size > 2) l.onPacket(kind, r.copyOf(r.size - 2)) else if (p.isEmpty()) Thread.sleep(15)
                }
            }
        } catch (_: IOException) { } catch (_: SecurityException) { } finally { if (open) l.onState(kind, RadioState.Searching) }
    }
    private val queue get() = if (asks) Card.out else out
    override fun free() = queue.remainingCapacity() > 0
    override fun send(packet: ByteArray) { queue.offer(packet) }
    override fun close() {
        if (!open) return
        open = false; Card.listener = null
        activity.runOnUiThread { try { if (asks) CardEmulation.getInstance(nfc).unsetPreferredService(activity) else nfc?.disableReaderMode(activity) } catch (_: Exception) { } }
    }
}
