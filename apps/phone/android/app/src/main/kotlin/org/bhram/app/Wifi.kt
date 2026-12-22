package org.bhram.app

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.net.*
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.aware.*
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import org.bhram.logic.Radio
import org.bhram.logic.RadioKind
import org.bhram.logic.RadioListener
import org.bhram.logic.RadioState
import java.io.IOException
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/**
 * Wi-Fi, two ways at once:
 * - Wi-Fi Aware: two Androids side by side, without any network around.
 * - A shared Wi-Fi or one phone's hotspot, found by name. This one also
 *   reaches iPhones. The Wi-Fi needs no internet.
 */
@SuppressLint("MissingPermission") // `allowed` looks first
class WifiRadio(private val activity: MainActivity) : Radio {
    override val kind = RadioKind.Wifi
    override val mtu = 8 * 1024
    private val context = activity.applicationContext
    private val net = context.getSystemService(ConnectivityManager::class.java)
    private var links: Links? = null
    private val close = java.util.concurrent.CopyOnWriteArrayList<() -> Unit>()
    private val tried = ConcurrentHashMap<String, Long>()
    @Volatile private var open = false
    private val me = "bhram-" + java.util.UUID.randomUUID().toString().take(8)

    private fun allowed(): Boolean {
        val p = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.NEARBY_WIFI_DEVICES else Manifest.permission.ACCESS_FINE_LOCATION
        return activity.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED
    }

    override fun open(asks: Boolean, listener: RadioListener) {
        open = true
        listener.onState(kind, RadioState.Searching)
        val l = Links(kind, listener); links = l
        try {
            val server = if (asks) ServerSocket(0).also { s -> close += { s.close() }
                thread(name = "wifi accept", isDaemon = true) { try { while (open) s.accept().let { join(it, l) } } catch (_: IOException) { } } } else null
            shared(server?.localPort, l)
            if (allowed()) aware(server?.localPort, l)
        } catch (_: IOException) { listener.onState(kind, RadioState.Missing) }
    }
    private fun join(s: Socket, l: Links) { s.tcpNoDelay = true; l.add(s, s.getInputStream(), s.getOutputStream()) }
    private fun fresh(name: String): Boolean { val now = System.currentTimeMillis(); if (links?.connected == true || now - (tried[name] ?: 0) < 4_000) return false; tried[name] = now; return true }
    private fun dial(l: Links, make: () -> Socket) { thread(name = "wifi connect", isDaemon = true) { try { if (open) join(make(), l) } catch (_: IOException) { } catch (_: SecurityException) { } } }

    // ---- one Wi-Fi for both ----
    private fun shared(port: Int?, l: Links) {
        val nsd = context.getSystemService(NsdManager::class.java) ?: return
        if (port != null) {
            val r = object : NsdManager.RegistrationListener {
                override fun onServiceRegistered(i: NsdServiceInfo) {}
                override fun onServiceUnregistered(i: NsdServiceInfo) {}
                override fun onRegistrationFailed(i: NsdServiceInfo, e: Int) {}
                override fun onUnregistrationFailed(i: NsdServiceInfo, e: Int) {}
            }
            nsd.registerService(NsdServiceInfo().apply { serviceName = me; serviceType = TYPE; setPort(port) }, NsdManager.PROTOCOL_DNS_SD, r)
            close += { nsd.unregisterService(r) }
            return
        }
        val d = object : NsdManager.DiscoveryListener {
            override fun onServiceFound(i: NsdServiceInfo) {
                if (!i.serviceName.startsWith("bhram-") || !fresh(i.serviceName)) return
                @Suppress("DEPRECATION")
                nsd.resolveService(i, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(i: NsdServiceInfo, e: Int) { tried.remove(i.serviceName) }
                    override fun onServiceResolved(i: NsdServiceInfo) { val at = i.host ?: return; dial(l) { Socket().apply { connect(InetSocketAddress(at, i.port), 4_000) } } }
                })
            }
            override fun onServiceLost(i: NsdServiceInfo) {}
            override fun onDiscoveryStarted(t: String) {}
            override fun onDiscoveryStopped(t: String) {}
            override fun onStartDiscoveryFailed(t: String, e: Int) {}
            override fun onStopDiscoveryFailed(t: String, e: Int) {}
        }
        nsd.discoverServices(TYPE, NsdManager.PROTOCOL_DNS_SD, d)
        close += { nsd.stopServiceDiscovery(d) }
    }

    // ---- no network at all ----
    private fun aware(port: Int?, l: Links) {
        if (!context.packageManager.hasSystemFeature(PackageManager.FEATURE_WIFI_AWARE)) return
        val m = context.getSystemService(WifiAwareManager::class.java)?.takeIf { it.isAvailable } ?: return
        val line = HandlerThread("aware").apply { start() }; close += { line.quitSafely() }
        val h = Handler(line.looper)
        m.attach(object : AttachCallback() {
            override fun onAttached(s: WifiAwareSession) {
                close += { s.close() }
                if (port != null) s.publish(PublishConfig.Builder().setServiceName(NAME).build(), object : DiscoverySessionCallback() {
                    lateinit var at: PublishDiscoverySession
                    override fun onPublishStarted(p: PublishDiscoverySession) { at = p }
                    // Someone who wants to pay said hello: open a link for them.
                    override fun onMessageReceived(peer: PeerHandle, m: ByteArray) { path(at, peer, port, l) }
                }, h)
                else s.subscribe(SubscribeConfig.Builder().setServiceName(NAME).build(), object : DiscoverySessionCallback() {
                    lateinit var at: SubscribeDiscoverySession
                    override fun onSubscribeStarted(p: SubscribeDiscoverySession) { at = p }
                    override fun onServiceDiscovered(peer: PeerHandle, info: ByteArray?, filter: List<ByteArray>?) { if (fresh("aware")) { at.sendMessage(peer, 1, HI); path(at, peer, null, l) } }
                }, h)
            }
        }, h)
    }
    private fun path(at: DiscoverySession, peer: PeerHandle, port: Int?, l: Links) {
        // The link's own encryption needs a shared secret we do not have yet;
        // the core seals what matters.
        val spec = WifiAwareNetworkSpecifier.Builder(at, peer).setPskPassphrase(OPEN).apply { if (port != null) setPort(port) }.build()
        val r = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI_AWARE).setNetworkSpecifier(spec).build()
        val c = object : ConnectivityManager.NetworkCallback() {
            private var done = false
            override fun onCapabilitiesChanged(n: Network, k: NetworkCapabilities) {
                val i = k.transportInfo as? WifiAwareNetworkInfo ?: return
                if (port != null || done) return
                val to = i.peerIpv6Addr ?: return
                done = true
                dial(l) { n.socketFactory.createSocket(to, i.port) }
            }
        }
        net.requestNetwork(r, c, 15_000)
        close += { net.unregisterNetworkCallback(c) }
    }

    override fun free() = links?.free() == true
    override fun send(packet: ByteArray) { links?.send(packet) }
    override fun close() { open = false; for (c in close) try { c() } catch (_: Exception) { }; close.clear(); links?.close() }

    private companion object {
        const val TYPE = "_bhram._tcp"
        const val NAME = "org.bhram.pay"
        /** Public on purpose: it only makes the radio accept a port number. */
        const val OPEN = "bhram offline payment"
        val HI = byteArrayOf(1)
    }
}
