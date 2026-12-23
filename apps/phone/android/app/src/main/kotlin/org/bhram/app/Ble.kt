package org.bhram.app

import android.Manifest.permission.BLUETOOTH_ADVERTISE
import android.Manifest.permission.BLUETOOTH_CONNECT
import android.Manifest.permission.BLUETOOTH_SCAN
import android.annotation.SuppressLint
import android.bluetooth.*
import android.bluetooth.le.*
import android.content.pm.PackageManager
import android.os.ParcelUuid
import org.bhram.core.NearbyPieces
import org.bhram.core.PhoneException
import org.bhram.logic.Radio
import org.bhram.logic.RadioKind
import org.bhram.logic.RadioListener
import org.bhram.logic.RadioState
import org.bhram.logic.Room
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/**
 * Bluetooth LE. The phone that asks announces itself and opens a channel; the
 * one that pays looks for it, reads the channel's number and connects. The
 * same on iPhone, so the two can talk. The link itself is not encrypted: the
 * core seals what matters.
 */
object BleIds {
    val service: UUID = UUID.fromString("6d2b7a10-4b48-5241-4d00-0b4852414d31")
    /** Two bytes, little endian: the number of the channel. */
    val channel: UUID = UUID.fromString("6d2b7a11-4b48-5241-4d00-0b4852414d31")
    /** Read by every phone near: does anyone else hold this note? Empty
     * while there is no offer. Whoever does writes the answer in pieces. */
    val question: UUID = UUID.fromString("6d2b7a12-4b48-5241-4d00-0b4852414d31")
    val answer: UUID = UUID.fromString("6d2b7a13-4b48-5241-4d00-0b4852414d31")
}

@SuppressLint("MissingPermission") // `allowed` looks first
class BleRadio(private val activity: MainActivity) : Radio, Room {
    override val kind = RadioKind.Bluetooth
    override val mtu = 1724
    private val manager = activity.getSystemService(BluetoothManager::class.java)
    private var links: Links? = null
    private var close: MutableList<() -> Unit> = mutableListOf()
    private val tried = ConcurrentHashMap<String, Long>()
    @Volatile private var open = false
    @Volatile private var question = ByteArray(0)
    @Volatile private var heard: ((ByteArray) -> Unit)? = null
    private val pieces = ConcurrentHashMap<String, NearbyPieces>()

    override fun ask(question: ByteArray, heard: (ByteArray) -> Unit) { this.heard = heard; this.question = question }

    private fun allowed() = listOf(BLUETOOTH_SCAN, BLUETOOTH_CONNECT, BLUETOOTH_ADVERTISE).all { activity.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    override fun open(asks: Boolean, listener: RadioListener) {
        val a = manager?.adapter
        val state = when {
            a == null || !activity.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE) -> RadioState.Missing
            !allowed() -> RadioState.NoPermission
            !a.isEnabled -> RadioState.Off
            else -> RadioState.Searching
        }
        listener.onState(kind, state)
        if (state != RadioState.Searching) return
        open = true
        val l = Links(kind, listener); links = l
        try { if (asks) announce(a!!, l, listener) else look(a!!, l) } catch (_: IOException) { listener.onState(kind, RadioState.Missing) }
    }

    private fun announce(a: BluetoothAdapter, links: Links, listener: RadioListener) {
        val server = a.listenUsingInsecureL2capChannel(); close += { server.close() }
        val number = server.psm
        thread(name = "ble accept", isDaemon = true) { try { while (open) server.accept().let { links.add(it, it.inputStream, it.outputStream) } } catch (_: IOException) { } }
        var gatt: BluetoothGattServer? = null
        gatt = manager.openGattServer(activity, object : BluetoothGattServerCallback() {
            override fun onCharacteristicReadRequest(d: BluetoothDevice, id: Int, offset: Int, c: BluetoothGattCharacteristic) {
                val v = if (c.uuid == BleIds.question) question else byteArrayOf(number.toByte(), (number shr 8).toByte())
                gatt?.sendResponse(d, id, BluetoothGatt.GATT_SUCCESS, offset, if (offset < v.size) v.copyOfRange(offset, v.size) else ByteArray(0))
            }
            override fun onCharacteristicWriteRequest(d: BluetoothDevice, id: Int, c: BluetoothGattCharacteristic, prepared: Boolean, reply: Boolean, offset: Int, v: ByteArray?) {
                val ok = c.uuid == BleIds.answer && !prepared && offset == 0 && v != null
                if (reply) gatt?.sendResponse(d, id, if (ok) BluetoothGatt.GATT_SUCCESS else BluetoothGatt.GATT_REQUEST_NOT_SUPPORTED, 0, null)
                if (!ok || pieces.size >= 16 && !pieces.containsKey(d.address)) return
                try { pieces.getOrPut(d.address) { NearbyPieces() }.take(v!!)?.let { heard?.invoke(it) } } catch (_: PhoneException) { }
            }
        })
        gatt?.addService(BluetoothGattService(BleIds.service, BluetoothGattService.SERVICE_TYPE_PRIMARY).apply {
            addCharacteristic(BluetoothGattCharacteristic(BleIds.channel, BluetoothGattCharacteristic.PROPERTY_READ, BluetoothGattCharacteristic.PERMISSION_READ))
            addCharacteristic(BluetoothGattCharacteristic(BleIds.question, BluetoothGattCharacteristic.PROPERTY_READ, BluetoothGattCharacteristic.PERMISSION_READ))
            addCharacteristic(BluetoothGattCharacteristic(BleIds.answer, BluetoothGattCharacteristic.PROPERTY_WRITE, BluetoothGattCharacteristic.PERMISSION_WRITE))
        })
        close += { gatt?.close() }
        val ad = a.bluetoothLeAdvertiser ?: return listener.onState(kind, RadioState.Missing)
        val answer = object : AdvertiseCallback() { override fun onStartFailure(code: Int) = listener.onState(kind, RadioState.Missing) }
        ad.startAdvertising(AdvertiseSettings.Builder().setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_LOW_LATENCY).setConnectable(true)
            .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_LOW).build(),
            AdvertiseData.Builder().addServiceUuid(ParcelUuid(BleIds.service)).build(), answer)
        close += { ad.stopAdvertising(answer) }
    }

    private fun look(a: BluetoothAdapter, links: Links) {
        val s = a.bluetoothLeScanner ?: return
        val found = object : ScanCallback() {
            override fun onScanResult(type: Int, r: ScanResult) {
                val now = System.currentTimeMillis()
                if (links.connected || now - (tried[r.device.address] ?: 0) < 5_000) return
                tried[r.device.address] = now
                connect(r.device, links)
            }
        }
        s.startScan(listOf(ScanFilter.Builder().setServiceUuid(ParcelUuid(BleIds.service)).build()), ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build(), found)
        close += { s.stopScan(found) }
    }
    private fun connect(d: BluetoothDevice, links: Links) {
        val g = d.connectGatt(activity, false, object : BluetoothGattCallback() {
            override fun onConnectionStateChange(g: BluetoothGatt, status: Int, state: Int) {
                if (state == BluetoothProfile.STATE_CONNECTED) { g.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH); g.discoverServices() } else g.close()
            }
            override fun onServicesDiscovered(g: BluetoothGatt, status: Int) { g.getService(BleIds.service)?.getCharacteristic(BleIds.channel)?.let(g::readCharacteristic) ?: g.disconnect() }
            // Before Android 13 the system calls this one.
            @Deprecated("Before Android 13") @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
            override fun onCharacteristicRead(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) { if (android.os.Build.VERSION.SDK_INT < 33) channel(d, c.value, links) }
            override fun onCharacteristicRead(g: BluetoothGatt, c: BluetoothGattCharacteristic, v: ByteArray, status: Int) = channel(d, v, links)
        }, BluetoothDevice.TRANSPORT_LE) ?: return
        close += { g.close() }
    }
    private fun channel(d: BluetoothDevice, v: ByteArray?, links: Links) {
        if (v == null || v.size != 2) return
        val number = (v[0].toInt() and 255) or (v[1].toInt() and 255 shl 8)
        thread(name = "ble connect", isDaemon = true) {
            try { d.createInsecureL2capChannel(number).let { it.connect(); links.add(it, it.inputStream, it.outputStream) } } catch (_: IOException) { } catch (_: IllegalArgumentException) { }
        }
    }

    override fun free() = links?.free() == true
    override fun send(packet: ByteArray) { links?.send(packet) }
    override fun close() { open = false; for (c in close) try { c() } catch (_: Exception) { }; close.clear(); links?.close() }
}
