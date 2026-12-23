package org.bhram.logic

import org.bhram.core.DeviceException
import org.bhram.core.NodeLink
import org.bhram.core.NodeReply
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URI

/** The chosen node. Anything but a complete answer is "no answer". */
class HttpNode : NodeLink {
    /** Cleaned by `nodeAddress` of the core. */
    @Volatile var address: String? = null
    /** A SOCKS5 proxy, cleaned by `proxyAddress`. If it stops, so does this:
     * nothing goes around it, also not the question where the node is. */
    @Volatile var proxy: String? = null

    private fun ask(path: String, json: String?): NodeReply {
        val base = address ?: throw DeviceException.Failed("no node chosen")
        try {
            val c = URI(base + path).toURL().openConnection(proxy?.let { Proxy(Proxy.Type.SOCKS, InetSocketAddress(it.substringBeforeLast(':'), it.substringAfterLast(':').toInt())) } ?: Proxy.NO_PROXY) as HttpURLConnection
            try {
                c.connectTimeout = 8_000; c.readTimeout = 20_000; c.instanceFollowRedirects = false; c.useCaches = false
                if (json != null) {
                    c.requestMethod = "POST"; c.doOutput = true; c.setRequestProperty("Content-Type", "application/json")
                    c.outputStream.use { it.write(json.toByteArray()) }
                }
                val status = c.responseCode
                val body = (if (status < 400) c.inputStream else c.errorStream)?.use(::all) ?: ByteArray(0)
                return NodeReply(status.toUShort(), body)
            } finally { c.disconnect() }
        } catch (e: IOException) { throw DeviceException.Failed(e.message ?: "no answer") }
    }
    override fun get(path: String): NodeReply = ask(path, null)
    override fun post(path: String, json: String): NodeReply = ask(path, json)

    private fun all(i: InputStream): ByteArray {
        val out = ByteArrayOutputStream(); val buf = ByteArray(16_384)
        while (true) {
            val n = i.read(buf)
            if (n < 0) return out.toByteArray()
            if (out.size() + n > MAX) throw IOException("answer too long")
            out.write(buf, 0, n)
        }
    }
    private companion object { const val MAX = 32_000_000 }
}
