package org.bhram.logic

/** Everything that can carry a packet to the phone next to this one. */
enum class RadioKind { Nfc, Bluetooth, Wifi, Uwb, Qr }

enum class RadioState { Missing, Off, NoPermission, Searching, Ready, Lost }

interface RadioListener {
    fun onPacket(from: RadioKind, packet: ByteArray)
    fun onState(of: RadioKind, state: RadioState)
}

/**
 * One radio or screen. Packets may be lost, doubled, damaged or arrive in any
 * order: the bundle layer in Rust deals with all of that.
 */
interface Radio {
    val kind: RadioKind
    /** Largest packet, at least `smallestPacket()` of the core. */
    val mtu: Int
    /** The phone that asks for money waits, the other one looks for it. */
    fun open(waits: Boolean, listener: RadioListener)
    /** False: busy or not connected. The caller comes back with a new packet. */
    fun offer(packet: ByteArray): Boolean
    fun close()
}

/** Cuts packets out of a byte stream: two bytes of length, then the packet. */
class PacketStream(private val limit: Int = 8192) {
    private var kept = ByteArray(0)

    fun wrap(packet: ByteArray): ByteArray {
        require(packet.size in 1..limit) { "packet size" }
        return byteArrayOf((packet.size shr 8).toByte(), packet.size.toByte()) + packet
    }

    /** Throws if the other side does not follow the format; close the link then. */
    fun take(bytes: ByteArray, count: Int = bytes.size): List<ByteArray> {
        kept += bytes.copyOf(count)
        val out = ArrayList<ByteArray>()
        var at = 0
        while (kept.size - at >= 2) {
            val size = (kept[at].toInt() and 255 shl 8) or (kept[at + 1].toInt() and 255)
            require(size in 1..limit) { "not our stream" }
            if (kept.size - at - 2 < size) break
            out += kept.copyOfRange(at + 2, at + 2 + size)
            at += 2 + size
        }
        kept = kept.copyOfRange(at, kept.size)
        return out
    }
}

/** Packets as QR text. Only characters of the dense QR alphabet are used. */
object QrText {
    private const val HEAD = "BHRAM1:"
    private const val ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:"

    fun write(packet: ByteArray): String = buildString {
        append(HEAD)
        for (i in packet.indices step 2) {
            val two = i + 1 < packet.size
            var v = packet[i].toInt() and 255
            if (two) v = v * 256 + (packet[i + 1].toInt() and 255)
            repeat(if (two) 3 else 2) { append(ALPHABET[v % 45]); v /= 45 }
        }
    }

    /** Null: a QR code of something else, or damaged. */
    fun read(text: String): ByteArray? {
        if (!text.startsWith(HEAD)) return null
        val t = text.substring(HEAD.length)
        if (t.isEmpty() || t.length % 3 == 1) return null
        val out = java.io.ByteArrayOutputStream()
        for (i in t.indices step 3) {
            val part = t.substring(i, minOf(i + 3, t.length))
            var v = 0
            for (c in part.reversed()) { val d = ALPHABET.indexOf(c); if (d < 0) return null; v = v * 45 + d }
            if (part.length == 3) { if (v > 0xFFFF) return null; out.write(v shr 8); out.write(v and 255) }
            else { if (v > 0xFF) return null; out.write(v) }
        }
        return out.toByteArray()
    }
}
