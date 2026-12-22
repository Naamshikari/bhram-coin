package org.bhram.logic

import org.bhram.core.DeviceException
import org.bhram.core.NodeLink
import org.bhram.core.NodeReply
import java.net.HttpURLConnection
import java.net.URI

/** https anywhere; plain http only to this device or a home network address typed by the owner. */
fun nodeAddress(text: String): String {
    val raw = text.trim().trimEnd('/')
    val u = try { URI(if ("://" in raw) raw else "https://$raw") } catch (_: Exception) { null }
    val bad = IllegalArgumentException("This is not a web address.")
    val host = u?.host ?: throw bad
    if (u.userInfo != null || !u.path.isNullOrEmpty() || u.query != null || u.fragment != null) throw bad
    val near = host == "localhost" || host == "127.0.0.1" || Regex("""(10\.\d+|192\.168|172\.(1[6-9]|2\d|3[01]))\.\d+\.\d+""").matches(host)
    if (u.scheme != "https" && !(u.scheme == "http" && near)) throw IllegalArgumentException("The address must start with https://")
    return "${u.scheme}://$host${if (u.port > 0) ":${u.port}" else ""}"
}

/** The chosen node. Anything but a complete answer is "no answer". */
class HttpNode : NodeLink {
    @Volatile var address: String? = null

    private fun ask(path: String, json: String?): NodeReply {
        val base = address ?: throw DeviceException.Failed("no node chosen")
        try {
            val c = URI(base + path).toURL().openConnection() as HttpURLConnection
            try {
                c.connectTimeout = 10_000; c.readTimeout = 20_000; c.instanceFollowRedirects = false; c.useCaches = false
                if (json != null) { c.requestMethod = "POST"; c.doOutput = true; c.setRequestProperty("Content-Type", "application/json"); c.outputStream.use { it.write(json.toByteArray()) } }
                val status = c.responseCode
                val body = (if (status < 400) c.inputStream else c.errorStream)?.use { it.readUpTo(MAX) } ?: ByteArray(0)
                return NodeReply(status.toUShort(), body)
            } finally { c.disconnect() }
        } catch (e: java.io.IOException) { throw DeviceException.Failed(e.message ?: "no answer") }
    }
    override fun `get`(path: String): NodeReply = ask(path, null)
    override fun post(path: String, json: String): NodeReply = ask(path, json)

    private fun java.io.InputStream.readUpTo(max: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream(); val buf = ByteArray(16_384)
        while (true) { val n = read(buf); if (n < 0) return out.toByteArray(); if (out.size() + n > max) throw java.io.IOException("answer too long"); out.write(buf, 0, n) }
    }
    private companion object { const val MAX = 32_000_000 }
}
