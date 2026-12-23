package org.bhram.app

import org.bhram.core.PacketStream
import org.bhram.core.PhoneException
import org.bhram.logic.RadioKind
import org.bhram.logic.RadioListener
import org.bhram.logic.RadioState
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Packets over byte streams: Bluetooth channels and Wi-Fi sockets. Several
 * phones may connect while it is not known which one is the right one; the
 * core tells them apart. */
class Links(private val kind: RadioKind, private val listener: RadioListener) {
    private class Link(val what: Closeable, val out: ArrayBlockingQueue<ByteArray> = ArrayBlockingQueue(4))
    private val all = CopyOnWriteArrayList<Link>()
    @Volatile private var closed = false

    fun add(what: Closeable, input: InputStream, output: OutputStream) {
        if (closed || all.size >= 4) { try { what.close() } catch (_: IOException) { }; return }
        val l = Link(what); all += l
        val cut = PacketStream()
        listener.onState(kind, RadioState.Ready)
        thread(name = "$kind in", isDaemon = true) {
            val buf = ByteArray(16_384)
            try { while (true) { val n = input.read(buf); if (n < 0) break; cut.take(buf.copyOf(n)).forEach { listener.onPacket(kind, it) } } }
            catch (_: IOException) { } catch (_: PhoneException) { } finally { drop(l) }
        }
        thread(name = "$kind out", isDaemon = true) {
            try { while (l in all) { val p = l.out.poll(200, TimeUnit.MILLISECONDS) ?: continue; output.write(cut.wrap(p)); output.flush() } }
            catch (_: IOException) { } catch (_: PhoneException) { } finally { drop(l) }
        }
    }
    private fun drop(l: Link) {
        try { l.what.close() } catch (_: IOException) { }
        if (all.remove(l) && all.isEmpty() && !closed) listener.onState(kind, RadioState.Searching)
    }
    val connected get() = all.isNotEmpty()
    fun free() = all.any { it.out.remainingCapacity() > 0 }
    fun send(packet: ByteArray) { for (l in all) l.out.offer(packet) }
    fun close() { closed = true; for (l in all) { all.remove(l); try { l.what.close() } catch (_: IOException) { } } }
}
