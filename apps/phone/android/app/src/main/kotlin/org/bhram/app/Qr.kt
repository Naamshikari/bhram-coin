package org.bhram.app

import android.Manifest
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import org.bhram.core.QrCode
import org.bhram.core.packetQr
import org.bhram.core.pictureBytes
import org.bhram.logic.Radio
import org.bhram.logic.RadioKind
import org.bhram.logic.RadioListener
import org.bhram.logic.RadioState
import java.util.concurrent.Executors

/** Dark squares on white, with the white border readers need. */
@Composable
fun Code(q: QrCode?, about: String, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().aspectRatio(1f).background(Color.White).semantics { contentDescription = about }) {
        if (q != null) Canvas(Modifier.fillMaxSize()) {
            val n = q.size.toInt(); val cell = size.width / (n + 8)
            for (y in 0 until n) {
                var x = 0
                while (x < n) {
                    if (!q.dark[y * n + x]) { x++; continue }
                    val from = x
                    while (x < n && q.dark[y * n + x]) x++
                    // Runs in one piece, a hair larger, so that no light shows between.
                    drawRect(Color.Black, Offset((from + 4) * cell, (y + 4) * cell), Size((x - from) * cell + .4f, cell + .4f))
                }
            }
        }
    }
}

/** What the camera reads, one text after another. */
@Composable
fun Camera(activity: MainActivity, front: Boolean, modifier: Modifier = Modifier, onText: (String) -> Unit) {
    var allowed by remember { mutableStateOf<Boolean?>(null) }
    val read by rememberUpdatedState(onText)
    LaunchedEffect(Unit) { activity.need(listOf(Manifest.permission.CAMERA)) { allowed = it } }
    when (allowed) {
        null -> Box(modifier)
        false -> Box(modifier, contentAlignment = Alignment.Center) { Small("The camera is not allowed for BHRAM. You can allow it in the settings of this phone.") }
        true -> {
            val view = remember { PreviewView(activity).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } }
            DisposableEffect(front) {
                val worker = Executors.newSingleThreadExecutor()
                var on: ProcessCameraProvider? = null
                var gone = false
                val f = ProcessCameraProvider.getInstance(activity)
                f.addListener({
                    if (gone) return@addListener
                    val c = f.get(); on = c
                    val preview = Preview.Builder().build().apply { surfaceProvider = view.surfaceProvider }
                    val look = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .setResolutionSelector(androidx.camera.core.resolutionselector.ResolutionSelector.Builder().setResolutionStrategy(
                            androidx.camera.core.resolutionselector.ResolutionStrategy(android.util.Size(1280, 720), androidx.camera.core.resolutionselector.ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)).build()).build()
                    look.setAnalyzer(worker) { image -> image.use { text(it)?.let { t -> activity.runOnUiThread { read(t) } } } }
                    try { c.unbindAll(); c.bindToLifecycle(activity, if (front) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA, preview, look) } catch (_: IllegalArgumentException) { }
                }, activity.mainExecutor)
                onDispose { gone = true; on?.unbindAll(); worker.shutdown() }
            }
            AndroidView({ view }, modifier.clipToBounds())
        }
    }
}
private val hints = mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.CHARACTER_SET to "UTF-8")
private fun text(i: ImageProxy): String? {
    val p = i.planes[0]
    val b = ByteArray(p.buffer.remaining()).also(p.buffer::get)
    if (b.size < p.rowStride * (i.height - 1) + i.width) return null
    val s = PlanarYUVLuminanceSource(b, p.rowStride, b.size / p.rowStride, 0, 0, i.width, minOf(i.height, b.size / p.rowStride), false)
    return try { QRCodeReader().decode(BinaryBitmap(HybridBinarizer(s)), hints).text } catch (_: com.google.zxing.ReaderException) { null }
}

/** The screen as a radio: shows packets as pictures and reads theirs. */
class QrRadio : Radio {
    override val kind = RadioKind.Qr
    override val mtu = pictureBytes().toInt()
    var picture by mutableStateOf<QrCode?>(null); private set
    private var listener: RadioListener? = null
    @Volatile private var last = 0L
    override fun open(asks: Boolean, listener: RadioListener) { this.listener = listener; listener.onState(kind, RadioState.Ready) }
    /** Eight pictures a second: a camera has to catch each one still. */
    override fun free() = System.nanoTime() - last > 125_000_000
    override fun send(packet: ByteArray) { last = System.nanoTime(); picture = packetQr(packet) }
    fun seen(packet: ByteArray) { listener?.onPacket(kind, packet) }
    override fun close() { listener = null }
}
@Composable
fun Switcher(front: Boolean, set: (Boolean) -> Unit) { Quiet(if (front) "Use the back camera" else "Use the front camera") { set(!front) }; Spacer(Modifier.height(4.dp)) }
