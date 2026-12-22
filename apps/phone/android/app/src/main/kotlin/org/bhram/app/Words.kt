package org.bhram.app

import org.bhram.core.PaymentState
import org.bhram.core.formatAmount
import java.text.DateFormat
import java.util.Date

/** "1,234.5" */
fun money(micro: ULong): String { val t = formatAmount(micro); return grouped(t) }
/** Groups thousands in what the core wrote, sign included. */
fun grouped(t: String): String {
    if (t.isEmpty()) return t
    val sign = t.takeWhile { !it.isDigit() }; val n = t.drop(sign.length)
    val whole = n.substringBefore('.'); val part = n.substringAfter('.', "")
    return sign + whole.reversed().chunked(3).joinToString(",").reversed() + if (part.isEmpty()) "" else ".$part"
}
fun date(ms: ULong): String = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms.toLong()))
fun now(): ULong = System.currentTimeMillis().toULong()
/** "2 hours", "25 minutes": rounded down, at least a minute. */
fun span(ms: ULong): String {
    val m = maxOf(1L, ms.toLong() / 60_000)
    fun n(v: Long, w: String) = "$v $w${if (v == 1L) "" else "s"}"
    return if (m < 60) n(m, "minute") else if (m < 48 * 60) n(m / 60, "hour") else n(m / 1440, "day")
}
fun until(ms: ULong): String = span(if (ms > now()) ms - now() else 0uL)
fun word(s: PaymentState): String = when (s) {
    PaymentState.DRAFT -> "Ready"; PaymentState.PENDING -> "Pending"; PaymentState.BONDED -> "Bonded"
    PaymentState.SETTLING -> "Settling"; PaymentState.FINAL -> "Final"; PaymentState.REFUSED -> "Refused"
}
