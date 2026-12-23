package org.bhram.app

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import org.bhram.core.*
import org.bhram.logic.Follower

private const val W = 360f
private const val H = 470f
/** The gate stands here: beam, pillars, floor. */
private const val TOP = 198f
private const val FLOOR = 332f

/** A payment on its way, drawn from what the node really saw. The note leaves
 * your seal, other computers have it, it stands in a block before the
 * validators. One pillar is one validator: the lower half lights when it
 * accepts the block, the upper half when it signs for good. The beam above
 * fills with the share of the vote, a red notch shows how much is needed. A
 * pillar whose signature never arrived stays dark. */
@Composable fun Way(activity: MainActivity, nav: Nav, id: String, to: String, amount: ULong) {
    val app = activity.app
    val line = app.state.view?.lines?.find { it.id == id }
    val state by rememberUpdatedState(line?.state ?: PaymentState.PENDING)
    val passage = remember(id) { Passage(app.model.wallet, id, to) }
    var v by remember { mutableStateOf<PassageView?>(null) }; var round by remember { mutableIntStateOf(0) }
    DisposableEffect(id) { val f = Follower(passage); onDispose { f.stop() } }
    // Drawn from memory; the wallet itself is asked soon after the start.
    LaunchedEffect(id) { while (state == PaymentState.PENDING) { delay(1_500); app.model.refreshSoon() } }
    LaunchedEffect(id, round, state) { while (true) { val x = passage.look(now(), state); if (x != v) v = x; if (x.over) break; delay(40) } }
    val x = v ?: return
    Page {
        BasicText(when (x.scene) { WayPoint.FINAL -> "Paid"; WayPoint.REFUSED -> "Refused"; else -> "On its way" }, Modifier.fillMaxWidth().semantics { heading() }, type(30.sp, weight = 800, wide = true).copy(textAlign = TextAlign.Center))
        Picture(x, app.state.view?.info?.address ?: "", to, money(amount))
        val middle = type(17.sp, weight = 600).copy(textAlign = TextAlign.Center); val side = type(14.sp, C.soft).copy(textAlign = TextAlign.Center)
        BasicText(x.middle, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }, middle)
        BasicText(x.here, Modifier.fillMaxWidth().padding(top = 6.dp), side); BasicText("To ${x.there}", Modifier.fillMaxWidth(), side)
        if (x.marks.isNotEmpty()) { Gap(); Times(x.marks) }
        x.took?.let { BasicText(it, Modifier.fillMaxWidth().padding(top = 6.dp), side) }
        if (state == PaymentState.PENDING) { line?.nodeSaid?.let { Small("The node said: $it") } }
        if (state == PaymentState.REFUSED) Problem("Nothing left your wallet.")
        Buttons { Primary("Done") { nav.done(null) }; if (x.over && x.marks.size > 2) Quiet("Play slowly") { passage.again(now()); round++ } }
    }
}

@Composable private fun Picture(v: PassageView, from: String, to: String, sum: String) {
    val mine = remember(from) { SealPaths(from) }; val theirs = remember(to) { SealPaths(to) }
    val plate = remember(to) { notePlate(150f, 82f, to, .8f).let { drawn(it.field) to drawn(it.edge) } }
    val y by animateFloatAsState(when (v.scene) { WayPoint.SIGNED, WayPoint.REFUSED -> 112f; WayPoint.HANDED -> 124f; WayPoint.IN_BLOCK, WayPoint.AGAIN -> 146f; WayPoint.AGREED -> 265f; WayPoint.FINAL -> 404f }, tween(650), label = "note")
    val fill by animateFloatAsState(v.signed, tween(250), label = "vote"); val fade by animateFloatAsState(if (v.scene == WayPoint.FINAL) 0f else 1f, tween(900), label = "arrived")
    val text = rememberTextMeasurer(); val big = type(if (sum.length > 7) 13.sp else 19.sp, weight = 800, wide = true); val small = type(12.sp, C.bone, 600)
    Canvas(Modifier.fillMaxWidth().aspectRatio(W / H).clearAndSetSemantics { contentDescription = v.middle }) { scale(size.width / W, Offset.Zero) {
        val metal = gold(Offset.Zero, Offset(W, H)); val o = Offset.Zero
        val gone = when (v.scene) { WayPoint.SIGNED, WayPoint.REFUSED -> 0f; WayPoint.HANDED, WayPoint.IN_BLOCK, WayPoint.AGAIN -> .2f; WayPoint.AGREED -> .5f; WayPoint.FINAL -> 1f }
        drawLine(C.shade, Offset(W / 2, 90f), Offset(W / 2, 380f), 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(1f, 7f)))
        if (gone > 0f) drawLine(C.gold, Offset(W / 2, 90f), Offset(W / 2, 90f + 290f * gone), 1f)
        drawSeal(mine, Offset(W / 2, 46f), 42f); drawSeal(theirs, Offset(W / 2, 424f), 42f, if (v.scene == WayPoint.REFUSED) .4f else 1f)

        // Computers that have it.
        if (v.scene == WayPoint.HANDED) for (i in 0 until minOf(v.peers.toInt(), 24)) {
            val k = i / 2; val px = W / 2 + (if (i % 2 == 0) -1 else 1) * (96f + (k % 3) * 24); val py = 104f + (k / 3) * 22 + (k % 3) * 7
            val p = Path().apply { moveTo(px, py - 7); lineTo(px + 5, py); lineTo(px, py + 7); lineTo(px - 5, py); close() }
            drawPath(p, if (v.everywhere) C.gold else C.deep); drawPath(p, C.gold, style = Stroke(1.1f))
        }

        // The validators.
        val n = maxOf(1, v.pillars.size); val step = minOf(30f, 300f / n); val half = n * step / 2 + 14; val left = W / 2 - half
        val stone = if (v.scene == WayPoint.REFUSED) C.bad else C.shade; val mid = (TOP + FLOOR) / 2
        for ((i, p) in v.pillars.withIndex()) {
            val w = maxOf(1f, step * .56f * p.width); val at = W / 2 + (i - (n - 1) / 2f) * step - w / 2; val cap = minOf(4f, step * .16f)
            for ((up, lit) in listOf(false to p.accepts, true to p.signed)) {
                val d = if (up) -1f else 1f; val end = mid + d * 56
                val shape = Path().apply { moveTo(at, mid); lineTo(at, end); lineTo(at - cap, end); lineTo(at - cap, end + d * 6); lineTo(at + w + cap, end + d * 6); lineTo(at + w + cap, end); lineTo(at + w, end); lineTo(at + w, mid); close() }
                if (lit) drawPath(shape, bar(at, at + w)) else drawPath(shape, C.deep)
                drawPath(shape, if (lit) C.light else stone, style = Stroke(.8f))
                if (w > 9) for (q in listOf(.25f, .5f, .75f)) drawLine(if (lit) C.groove else C.shade, Offset(at + w * q, mid), Offset(at + w * q, end), .6f)
            }
        }
        for (edge in listOf(TOP - 9, FLOOR)) { drawRect(C.deep, Offset(left, edge), Size(half * 2, 9f)); drawRect(metal, Offset(left, edge), Size(half * 2, 9f), style = Stroke(1f)) }
        drawRect(Color(0xFFE6CA96), Offset(left, TOP - 9), Size(half * 2 * fill, 9f))
        v.needed?.let { val at = left + half * 2 * it; drawLine(C.red, Offset(at, TOP - 14), Offset(at, TOP + 4), 2f) }

        // The note, and the block around it.
        val top = y - 41
        if (v.scene == WayPoint.IN_BLOCK) {
            val r = Rect(W / 2 - 84, top - 7, W / 2 + 84, top + 89)
            drawRect(C.gold, r.topLeft, r.size, style = Stroke(1.1f))
            drawPath(Path().apply { moveTo(r.left, r.top); lineTo(r.left + 7, r.top - 7); lineTo(r.right + 7, r.top - 7); lineTo(r.right, r.top); moveTo(r.right + 7, r.top - 7); lineTo(r.right + 7, r.bottom - 7); lineTo(r.right, r.bottom) }, C.gold, style = Stroke(1.1f))
        }
        if (fade > 0f) translate(W / 2 - 75, top) {
            drawRect(C.deep, o, Size(150f, 82f), fade); drawPath(plate.first, C.gold, .45f * fade, Stroke(.4f)); drawPath(plate.second, C.gold, .9f * fade, Stroke(.5f))
            drawRect(metal, o, Size(150f, 82f), fade, Stroke(1f)); drawSeal(theirs, Offset(120f, 41f), 21f, fade)
        }
        // Letters are measured in the phone's own size, so outside the scale.
        val s = size.width / W
        scale(1 / s, o) {
            if (fade > 0f) { val t = text.measure(sum, big); drawText(t, C.bone, Offset((W / 2 - 60) * s, y * s - t.size.height / 2), fade) }
            if (v.scene == WayPoint.IN_BLOCK) v.height?.let { val t = text.measure("Block $it", small); drawText(t, topLeft = Offset(W / 2 * s - t.size.width / 2, (top - 14) * s - t.size.height)) }
        }
    } }
}

/** Every step at its real time; the short strokes are single votes. */
@Composable private fun Times(marks: List<Mark>) {
    val names = marks.mapNotNull { it.name }
    Canvas(Modifier.fillMaxWidth().height(26.dp).clearAndSetSemantics {}) {
        drawLine(C.strong, Offset(0f, center.y), Offset(size.width, center.y), 1.dp.toPx())
        for (m in marks) { val h = if (m.name == null) 5.dp.toPx() else 11.dp.toPx(); val x = m.at * (size.width - 2.dp.toPx()) + 1.dp.toPx()
            drawLine(if (m.name == null) C.shade else C.light, Offset(x, center.y - h), Offset(x, center.y + if (m.name == null) 0f else h), 1.dp.toPx()) }
    }
    BasicText(names.joinToString("  ·  "), Modifier.fillMaxWidth(), type(13.sp, C.quiet).copy(textAlign = TextAlign.Center))
}
