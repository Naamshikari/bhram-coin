package org.bhram.app

import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** docs/DESIGN.md: the void is the only background, structure comes from
 * hairlines and space, colour is only ever light on metal. */
object C {
    val void = Color.Black; val field = Color(0xFF0B0A09)
    val bone = Color(0xFFF2EEE6); val soft = Color(0xFFBAB4A9); val quiet = Color(0xFF969085)
    val line = Color(0x1FF2EEE6); val strong = Color(0x42F2EEE6); val bad = Color(0xFFEE8F86)
    /** The painted coin's aged gold, in shade and in light. */
    val gold = Color(0xFFD8B981); val light = Color(0xFFF6E6C2)
    /** Enamel, the dark inside a medal, and a burning edge. */
    val red = Color(0xFFC0393B); val wine = Color(0xFF741A1E); val deep = Color(0xFF0D0906); val shade = Color(0xFF7A664C); val groove = Color(0xFF5A4229); val ember = Color(0xFFFFB45E)
}
@OptIn(ExperimentalTextApi::class)
private fun mona(weight: Int, width: Float) = Font(R.font.mona, FontWeight(weight), variationSettings = FontVariation.Settings(FontVariation.weight(weight), FontVariation.width(width)))
private val text = FontFamily(mona(400, 100f), mona(500, 100f), mona(600, 100f))
private val display = FontFamily(mona(800, 125f), mona(700, 112f))
private const val TABULAR = "tnum"
fun type(size: TextUnit, color: Color = C.bone, weight: Int = 400, line: Float = 1.45f, wide: Boolean = false) = TextStyle(color = color, fontSize = size, lineHeight = size * line,
    fontFamily = if (wide) display else text, fontWeight = FontWeight(weight), letterSpacing = if (wide) (-.02).em else 0.em, fontFeatureSettings = TABULAR, lineBreak = LineBreak.Paragraph)

@Composable fun Title(t: String) = BasicText(t, Modifier.semantics { heading() }.padding(bottom = 12.dp), type(32.sp, weight = 800, line = 1.08f, wide = true))
@Composable fun Section(t: String) = BasicText(t, Modifier.semantics { heading() }.padding(top = 36.dp, bottom = 8.dp), type(16.sp, weight = 700, wide = true))
@Composable fun Text(t: String, modifier: Modifier = Modifier, color: Color = C.bone) = BasicText(t, modifier.padding(vertical = 4.dp), type(16.sp, color))
@Composable fun Soft(t: String, modifier: Modifier = Modifier) = Text(t, modifier, C.soft)
@Composable fun Small(t: String, modifier: Modifier = Modifier, color: Color = C.quiet) = BasicText(t, modifier.padding(vertical = 4.dp), type(14.sp, color))
@Composable fun Problem(t: String?) { if (t != null) BasicText(t, Modifier.padding(vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Assertive }, type(15.sp, C.bad)) }
@Composable fun Rule(modifier: Modifier = Modifier) = Box(modifier.fillMaxWidth().height(1.dp).background(C.line))
@Composable fun Gap(h: Dp = 16.dp) = Spacer(Modifier.height(h))

/** "1,204" large and ".5 BHRAM" beside it. */
@Composable fun Sum(micro: ULong?, size: TextUnit = 56.sp) {
    val t = micro?.let(::money)
    val whole = t?.substringBefore('.') ?: "—"; val part = t?.substringAfter('.', "")?.let { if (it.isEmpty()) "" else ".$it" } ?: ""
    // A long balance becomes smaller, never cut.
    val s = if (whole.length + part.length / 2 > 9) size * .62f else size
    Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.clearAndSetSemantics { contentDescription = "${t ?: "unknown"} BHRAM" }) {
        BasicText(whole, Modifier.alignByBaseline(), type(s, weight = 800, line = 1.05f, wide = true))
        BasicText(part, Modifier.alignByBaseline(), type(s * .5f, C.soft, 700, 1.05f, true))
        BasicText("  BHRAM", Modifier.alignByBaseline(), type(15.sp, C.quiet, 500))
    }
}

@Composable fun Primary(t: String, enabled: Boolean = true, modifier: Modifier = Modifier, onClick: () -> Unit) = Press(t, modifier, enabled, C.bone, C.void, null, onClick)
@Composable fun Plain(t: String, enabled: Boolean = true, modifier: Modifier = Modifier, onClick: () -> Unit) = Press(t, modifier, enabled, null, C.bone, C.strong, onClick)
@Composable fun Quiet(t: String, modifier: Modifier = Modifier, onClick: () -> Unit) = Press(t, modifier, true, null, C.soft, null, onClick)
@Composable private fun Press(t: String, modifier: Modifier, enabled: Boolean, fill: Color?, ink: Color, edge: Color?, onClick: () -> Unit) {
    val i = remember { MutableInteractionSource() }; val down by i.collectIsPressedAsState()
    val a = if (!enabled) .4f else if (down) .75f else 1f
    Box(modifier.heightIn(min = 52.dp).then(if (fill != null) Modifier.background(fill.copy(alpha = a)) else Modifier).then(if (edge != null) Modifier.border(1.dp, edge) else Modifier)
        .clickable(i, null, enabled, role = Role.Button, onClick = onClick).padding(horizontal = if (fill == null && edge == null) 4.dp else 22.dp), contentAlignment = Alignment.Center) {
        BasicText(t, style = type(16.sp, ink.copy(alpha = ink.alpha * a), 600).copy(textAlign = TextAlign.Center))
    }
}

@Composable fun Field(label: String, value: String, set: (String) -> Unit, hint: String? = null, secret: Boolean = false, keyboard: KeyboardType = KeyboardType.Text, lines: Int = 1, tag: String = label) {
    Column(Modifier.padding(vertical = 10.dp)) {
        BasicText(label, style = type(14.sp, C.soft, 500))
        BasicTextField(value, set, Modifier.fillMaxWidth().padding(top = 6.dp).background(C.field).border(1.dp, C.strong).padding(16.dp).semantics { contentDescription = label; testTag = tag },
            textStyle = type(17.sp), singleLine = lines == 1, minLines = lines, cursorBrush = SolidColor(C.bone),
            visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
            // Never into a keyboard's dictionary.
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = if (secret && keyboard == KeyboardType.Text) KeyboardType.Password else keyboard))
        if (hint != null) Small(hint)
    }
}
@Composable fun Amount(value: String, set: (String) -> Unit, label: String = "Amount", hint: String? = null) = Field(label, value, { set(it.replace(',', '.')) }, hint, keyboard = KeyboardType.Decimal)

/** One row of a list: two lines on the left, a figure on the right. */
@Composable fun Line(title: String, under: String?, figure: String = "", bad: Boolean = false, sign: (@Composable () -> Unit)? = null, onClick: (() -> Unit)? = null) {
    Column(if (onClick != null) Modifier.clickable(onClick = onClick, role = Role.Button) else Modifier) {
        Row(Modifier.fillMaxWidth().padding(vertical = 14.dp).semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically) {
            if (sign != null) { sign(); Spacer(Modifier.width(14.dp)) }
            Column(Modifier.weight(1f)) {
                BasicText(title, style = type(16.sp, weight = 500))
                if (under != null) BasicText(under, style = type(14.sp, if (bad) C.bad else C.quiet))
            }
            if (figure.isNotEmpty()) BasicText(figure, Modifier.padding(start = 12.dp), type(17.sp, weight = 600), maxLines = 1, overflow = TextOverflow.Visible)
        }
        Rule()
    }
}
@Composable fun Fact(name: String, value: String) = Row(Modifier.fillMaxWidth().padding(vertical = 7.dp).semantics(mergeDescendants = true) {}) {
    BasicText(name, Modifier.weight(1f), type(15.sp, C.quiet)); BasicText(value, Modifier.weight(1.4f), type(15.sp).copy(textAlign = TextAlign.End))
}
/** What a word means, in the words of the person. */
@Composable fun Term(name: String, meaning: String) = Column(Modifier.padding(vertical = 8.dp)) { BasicText(name, style = type(15.sp, weight = 600)); BasicText(meaning, style = type(15.sp, C.soft)) }

/** A page that scrolls, clear of the system's bars and the keyboard. */
@Composable fun Page(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(
    modifier.fillMaxSize().verticalScroll(rememberScrollState()).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top)).imePadding()
        .padding(horizontal = 20.dp).padding(top = 24.dp, bottom = 32.dp).widthIn(max = 560.dp), content = content)
@Composable fun Buttons(content: @Composable FlowRowScope.() -> Unit) = FlowRow(Modifier.padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp), content = content)
/** The strip above every page that must not be overlooked. */
@Composable fun Modifier.alarm() = this.fillMaxWidth().background(C.field).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top)).padding(20.dp, 8.dp)
