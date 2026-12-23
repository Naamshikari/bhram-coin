package org.bhram.app

import android.Manifest.permission.BLUETOOTH_CONNECT
import android.Manifest.permission.BLUETOOTH_SCAN
import android.annotation.SuppressLint
import android.bluetooth.*
import android.bluetooth.le.*
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelUuid
import org.bhram.core.PhoneException
import org.bhram.core.nearbyPieces

/**
 * Listens while the wallet is open: somebody near here is being offered a
 * note and asks whether another phone holds it too. The core knows whether
 * that is this phone; usually it says nothing.
 *
 * Never asks for a permission: it works once offline payments were allowed
 * to use Bluetooth.
 */
@SuppressLint("MissingPermission") // `start` looks first
class Ear(private val context: Context, private val reply: (ByteArray) -> ByteArray?) {
    private var line: HandlerThread? = null
    private var stop: (() -> Unit)? = null
    /** Everything below runs on `line`. */
    private val seen = HashMap<String, Long>()
    private var at: Visit? = null

    fun start() {
        if (line != null || listOf(BLUETOOTH_SCAN, BLUETOOTH_CONNECT).any { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }) return
        val s = context.getSystemService(BluetoothManager::class.java)?.adapter?.takeIf { it.isEnabled }?.bluetoothLeScanner ?: return
        val t = HandlerThread("ear").apply { start() }; val h = Handler(t.looper); line = t
        val found = object : ScanCallback() {
            override fun onScanResult(type: Int, r: ScanResult) { h.post {
                val now = System.currentTimeMillis()
                if (at != null || now - (seen[r.device.address] ?: 0) < REST_MS) return@post
                if (seen.size > 200) seen.clear()
                seen[r.device.address] = now
                at = Visit(h).also { it.go(r.device) }
            } }
        }
        s.startScan(listOf(ScanFilter.Builder().setServiceUuid(ParcelUuid(BleIds.service)).build()), ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_BALANCED).build(), found)
        stop = { try { s.stopScan(found) } catch (_: Exception) { }; h.post { at?.end(); t.quitSafely() } }
    }
    fun stop() { stop?.invoke(); stop = null; line = null }

    /** One shop: read its question until there is one, answer at most once. */
    private inner class Visit(private val h: Handler) : BluetoothGattCallback() {
        private var g: BluetoothGatt? = null
        private var size = 20
        private var reads = 0
        private var left = ArrayDeque<ByteArray>()
        fun go(d: BluetoothDevice) {
            g = d.connectGatt(context, false, this, BluetoothDevice.TRANSPORT_LE, BluetoothDevice.PHY_LE_1M_MASK, h)
            if (g == null) end() else h.postDelayed({ end() }, VISIT_MS)
        }
        fun end() { if (at === this) at = null; try { g?.close() } catch (_: Exception) { }; g = null }
        override fun onConnectionStateChange(g: BluetoothGatt, status: Int, state: Int) { if (state == BluetoothProfile.STATE_CONNECTED) { if (!g.requestMtu(517)) g.discoverServices() } else end() }
        override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) { if (status == BluetoothGatt.GATT_SUCCESS) size = (mtu - 3).coerceIn(20, 512); g.discoverServices() }
        override fun onServicesDiscovered(g: BluetoothGatt, status: Int) = read()
        private fun read() { val g = g ?: return; val c = g.getService(BleIds.service)?.getCharacteristic(BleIds.question); if (c == null || !g.readCharacteristic(c)) end() }
        @Deprecated("Before Android 13") @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
        override fun onCharacteristicRead(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) { if (Build.VERSION.SDK_INT < 33) got(c.value ?: ByteArray(0)) }
        override fun onCharacteristicRead(g: BluetoothGatt, c: BluetoothGattCharacteristic, v: ByteArray, status: Int) = got(v)
        private fun got(q: ByteArray) {
            // Nothing is offered there yet.
            if (q.isEmpty()) { if (++reads < 30) h.postDelayed(::read, 1_500) else end(); return }
            val a = try { reply(q)?.let { nearbyPieces(it, size.toUInt()) } } catch (_: PhoneException) { null } ?: return end()
            left = ArrayDeque(a); next()
        }
        private fun next() {
            val g = g ?: return; val p = left.removeFirstOrNull() ?: return end()
            val c = g.getService(BleIds.service)?.getCharacteristic(BleIds.answer) ?: return end()
            if (Build.VERSION.SDK_INT >= 33) g.writeCharacteristic(c, p, BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT)
            else { @Suppress("DEPRECATION") run { c.value = p; g.writeCharacteristic(c) } }
        }
        override fun onCharacteristicWrite(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) { if (status == BluetoothGatt.GATT_SUCCESS) next() else end() }
    }
    private companion object { const val REST_MS = 5_000L; const val VISIT_MS = 60_000L }
}
