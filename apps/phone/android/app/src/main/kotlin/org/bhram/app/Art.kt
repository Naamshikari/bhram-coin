package org.bhram.app

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.bhram.core.*

/** Lines from the core as one path. The same drawings as on the desktop. */
fun drawn(o: List<PenLine>, evenOdd: Boolean = false): Path = Path().apply {
    if (evenOdd) fillType = PathFillType.EvenOdd
    for (l in o) {
        val q = l.xy; moveTo(q[0], q[1])
        var i = 2; while (i + 1 < q.size) { lineTo(q[i], q[i + 1]); i += 2 }
        if (l.closed) close()
    }
}
fun gold(from: Offset, to: Offset) = Brush.linearGradient(0f to Color(0xFFF8E9C8), .3f to Color(0xFFD8B981), .55f to Color(0xFFA58353), .75f to Color(0xFFDCBF89), 1f to Color(0xFF86683F), start = from, end = to)
fun patina(from: Offset, to: Offset) = Brush.linearGradient(0f to Color(0xFF6B5236), .5f to Color(0xFF38291B), 1f to Color(0xFF1C140D), start = from, end = to)
fun bar(left: Float, right: Float) = Brush.horizontalGradient(0f to Color(0xFF8A6A43), .35f to Color(0xFFF6E6C2), 1f to Color(0xFF8D6C43), startX = left, endX = right)

private class Struck(e: EmblemArt) { val turn = e.turn; val line = drawn(e.line); val body = drawn(e.body, true); val fine = drawn(e.fine) }
private val struck = HashMap<String, Struck>()
private fun struck(name: String) = struck.getOrPut(name) { Struck(emblem(name)!!) }
private val ground by lazy { medal().let { Triple(drawn(it.ground), drawn(it.mill), drawn(it.band)) } }
private fun pen(w: Float) = Stroke(w, cap = StrokeCap.Round, join = StrokeJoin.Round)

/** For lists and tabs. `lit`: the place where the person is. */
@Composable fun Emblem(name: String, lit: Boolean = false, size: Dp = 24.dp, modifier: Modifier = Modifier) {
    val e = remember(name) { struck(name) }
    Canvas(modifier.size(size)) {
        scale(this.size.width / 24, Offset.Zero) { rotate(e.turn, Offset(12f, 12f)) {
            drawPath(e.body, if (lit) C.red else C.gold, alpha = if (lit) .75f else .2f)
            drawPath(e.line, if (lit) C.light else C.gold, style = pen(1.35f))
        } }
    }
}

/** The same emblem struck as a medal. */
@Composable fun Medal(name: String, size: Dp = 72.dp, modifier: Modifier = Modifier) {
    val e = remember(name) { struck(name) }
    Canvas(modifier.size(size)) {
        val (rays, mill, band) = ground
        translate(this.size.width / 2, this.size.height / 2) { scale(this.size.width / 120, Offset.Zero) {
            val metal = gold(Offset(-60f, -60f), Offset(60f, 60f)); val o = Offset.Zero
            drawCircle(Brush.radialGradient(0f to Color(0xFFA32B2D), .5f to Color(0xFF741A1E), 1f to Color(0xFF360C10), center = Offset(-14f, -19f), radius = 86f), 47.5f, o)
            drawCircle(C.deep, 40.5f, o)
            drawPath(rays, Color(0xFF8A6A43), .5f, Stroke(.35f)); drawPath(mill, metal, style = Stroke(1.1f)); drawPath(band, Color(0xFFEACB94), .9f, Stroke(.42f))
            drawCircle(metal, 59f, o, style = Stroke(1.7f)); for (r in listOf(55.2f, 47.8f, 40.5f)) drawCircle(metal, r, o, style = Stroke(.9f))
            rotate(e.turn, o) { scale(2.85f, o) { translate(-12f, -12f) {
                drawPath(e.body, patina(o, Offset(24f, 24f))); drawPath(e.line, gold(o, Offset(24f, 24f)), style = pen(.85f)); drawPath(e.fine, Color(0xFFE2C58F), .75f, pen(.26f))
            } } }
        } }
    }
}
/** The top of a page: medal, name and one sentence. */
@Composable fun Head(title: String, sign: String, lead: String? = null) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(bottom = if (lead == null) 12.dp else 4.dp)) {
        Medal(sign, 64.dp); Spacer(Modifier.width(16.dp))
        BasicText(title, Modifier.weight(1f).semantics { heading() }, type(30.sp, weight = 800, line = 1.08f, wide = true))
    }
    if (lead != null) Soft(lead, Modifier.padding(bottom = 8.dp))
}

class SealPaths private constructor(s: SealArt) {
    constructor(address: String, small: Boolean = false) : this(seal(address, small))
    val code = drawn(s.code); val ink = drawn(s.ink); val star = drawn(s.star); val sign = drawn(s.sign)
}
/** The seal that belongs to one address: in the middle its sign. */
fun DrawScope.drawSeal(s: SealPaths, middle: Offset, radius: Float, tint: Float = 1f) = translate(middle.x, middle.y) { scale(radius / 102, Offset.Zero) {
    val o = Offset.Zero; val metal = gold(Offset(-100f, -100f), Offset(100f, 100f))
    drawCircle(C.void, 100f, o); drawCircle(metal, 100f, o, tint, Stroke(1f)); drawPath(s.code, metal, tint, Stroke(1.4f))
    drawPath(s.ink, metal, .8f * tint, Stroke(.8f)); drawPath(s.star, C.light, .7f * tint, Stroke(.7f))
    drawCircle(C.wine, 27f, o, tint); drawCircle(metal, 27f, o, tint, Stroke(1f)); drawPath(s.sign, C.light, tint, pen(1.6f))
} }
@Composable fun SealOf(address: String, size: Dp = 96.dp, modifier: Modifier = Modifier) {
    val s = remember(address) { SealPaths(address) }
    Canvas(modifier.size(size)) { drawSeal(s, center, this.size.width / 2) }
}
/** In lists only the outline and the sign can be told apart. */
@Composable fun SmallSeal(address: String, bad: Boolean = false, size: Dp = 34.dp) {
    val s = remember(address) { SealPaths(address, true) }
    Canvas(Modifier.size(size)) { translate(center.x, center.y) { scale(this.size.width / 200, Offset.Zero) {
        drawPath(s.ink, if (bad) C.red else C.gold, style = Stroke(4.5f)); drawPath(s.sign, if (bad) C.bad else C.light, style = pen(6f))
    } } }
}

/** One offline note as paper. `left`: how much of its time is left; it burns
 * from the right. `bad`: the same note was given twice. */
@Composable fun Banknote(amount: String, seed: String, left: Float = 1f, bad: Boolean = false, modifier: Modifier = Modifier) {
    val plate = remember(seed) { notePlate(320f, 132f, seed, .78f).let { drawn(it.field) to drawn(it.edge) } }
    val s = remember(seed) { SealPaths(seed) }; val edge = remember(left, seed) { burntEdge(left, seed) }
    Box(modifier.fillMaxWidth().aspectRatio(320f / 132f), contentAlignment = Alignment.CenterStart) {
        Canvas(Modifier.fillMaxSize()) { scale(size.width / 320, Offset.Zero) {
            val metal: Brush = if (bad) SolidColor(C.red) else gold(Offset.Zero, Offset(320f, 132f))
            fun paper(a: Float) {
                drawRect(C.deep, Offset.Zero, Size(320f, 132f), a); drawPath(plate.first, metal, .45f * a, Stroke(.5f)); drawPath(plate.second, metal, .9f * a, Stroke(.6f))
                drawRect(metal, Offset(.5f, .5f), Size(319f, 131f), a, Stroke(1f)); drawSeal(s, Offset(250f, 66f), 42f, a)
            }
            paper(.22f)
            val keep = Path().apply { moveTo(0f, 0f); var i = 0; while (i + 1 < edge.size) { lineTo(edge[i] * 320, edge[i + 1] * 132); i += 2 }; lineTo(0f, 132f); close() }
            clipPath(keep) { paper(1f) }
            if (left > 0f && left < 1f) drawPath(Path().apply { moveTo(edge[0] * 320, 0f); var i = 2; while (i + 1 < edge.size) { lineTo(edge[i] * 320, edge[i + 1] * 132); i += 2 } }, C.ember, style = Stroke(1.4f))
        } }
        BasicText(amount, Modifier.padding(start = 26.dp).fillMaxWidth(.52f), type(if (amount.length > 6) 24.sp else 36.sp, weight = 800, wide = true), maxLines = 1)
    }
}
/** How much of something is left. Only a drawing; the sum stands beside it. */
@Composable fun Meter(part: Float) = Canvas(Modifier.fillMaxWidth().height(3.dp).clearAndSetSemantics {}) {
    drawRect(C.strong); drawRect(bar(0f, size.width), size = Size(size.width * part.coerceIn(0f, 1f), size.height))
}
