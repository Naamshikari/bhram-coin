package org.bhram.app

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.os.Build
import android.ranging.*
import android.ranging.raw.RawInitiatorRangingConfig
import android.ranging.raw.RawRangingDevice
import android.ranging.raw.RawResponderRangingConfig
import android.ranging.uwb.UwbAddress
import android.ranging.uwb.UwbComplexChannel
import android.ranging.uwb.UwbRangingParams
import androidx.annotation.RequiresApi
import org.bhram.core.RangingKey
import org.bhram.core.RangingReport
import org.bhram.logic.Ranger
import java.util.Collections
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Asked for on every phone; null before Android 16, which has no such permission. */
val rangingPermission: String? = if (Build.VERSION.SDK_INT >= 36) Manifest.permission.RANGING else null
/** Null: this phone cannot measure, or may not. */
fun uwbRanger(activity: MainActivity): Ranger? = if (Build.VERSION.SDK_INT >= 36 && activity.packageManager.hasSystemFeature(PackageManager.FEATURE_UWB)
    && activity.checkSelfPermission(Manifest.permission.RANGING) == PackageManager.PERMISSION_GRANTED) UwbRanger(activity) else null

/**
 * Measures the distance by the travel time of radio pulses. Android 16 and a
 * phone with ultra-wideband are needed; every other phone says "not checked".
 *
 * The key of the pulses is the key of the encrypted session, so only the phone
 * at the other end of this payment can answer them. Android and iPhone cannot
 * measure each other: an iPhone lets no app set that key.
 */
@RequiresApi(36)
@SuppressLint("MissingPermission")
class UwbRanger(private val activity: MainActivity) : Ranger {
    private val mine = UwbAddress.createRandomShortAddress()

    /** Kind of phone, then this phone's radio address. */
    override fun token() = byteArrayOf(ANDROID) + mine.addressBytes

    override fun measure(theirs: ByteArray, key: ByteArray, iStart: Boolean): RangingReport? {
        if (theirs.size != 3 || theirs[0] != ANDROID || key.size != 16) return null
        val manager = activity.getSystemService(RangingManager::class.java) ?: return null
        val peer = UwbAddress.fromBytes(theirs.copyOfRange(1, 3))
        // Both phones derive the same session number from the shared key.
        val id = org.bhram.core.sha3256(key).let { (it[0].toInt() and 127 shl 24) or (it[1].toInt() and 255 shl 16) or (it[2].toInt() and 255 shl 8) or (it[3].toInt() and 255) }
        val samples = Collections.synchronizedList(ArrayList<UInt>())
        val enough = CountDownLatch(WANT)
        val over = CountDownLatch(1)
        val session = manager.createRangingSession(activity.mainExecutor, object : RangingSession.Callback {
            override fun onOpened() {}
            override fun onOpenFailed(reason: Int) { over.countDown(); repeat(WANT) { enough.countDown() } }
            override fun onStarted(peer: RangingDevice, technology: Int) {}
            override fun onResults(peer: RangingDevice, data: RangingData) {
                // Every distance counts, also one that looks wrong.
                val m = data.distance?.measurement ?: return
                samples += (m * 100).coerceAtLeast(0.0).toUInt(); enough.countDown()
            }
            override fun onStopped(peer: RangingDevice, technology: Int) {}
            override fun onClosed(reason: Int) { over.countDown(); repeat(WANT) { enough.countDown() } }
        }) ?: return null
        val params = UwbRangingParams.Builder(id, UwbRangingParams.CONFIG_PROVISIONED_UNICAST_DS_TWR, mine, peer).setSessionKeyInfo(key)
            .setComplexChannel(UwbComplexChannel.Builder().setChannel(UwbComplexChannel.UWB_CHANNEL_9).setPreambleIndex(UwbComplexChannel.UWB_PREAMBLE_CODE_INDEX_11).build())
            .setRangingUpdateRate(android.ranging.raw.RawRangingDevice.UPDATE_RATE_FREQUENT).build()
        val device = RawRangingDevice.Builder().setRangingDevice(RangingDevice.Builder().setUuid(UUID(0, id.toLong())).build()).setUwbRangingParams(params).build()
        val preference = if (iStart) RangingPreference.Builder(RangingPreference.DEVICE_ROLE_INITIATOR, RawInitiatorRangingConfig.Builder().addRawRangingDevice(device).build()).build()
            else RangingPreference.Builder(RangingPreference.DEVICE_ROLE_RESPONDER, RawResponderRangingConfig.Builder().setRawRangingDevice(device).build()).build()
        val from = System.currentTimeMillis()
        session.start(preference)
        enough.await(10, TimeUnit.SECONDS)
        val until = System.currentTimeMillis()
        session.stop()
        return RangingReport(RangingKey.OURS, true, from.toULong(), until.toULong(), synchronized(samples) { samples.toList() })
    }

    companion object {
        private const val ANDROID: Byte = 1
        private const val WANT = 20
    }
}
