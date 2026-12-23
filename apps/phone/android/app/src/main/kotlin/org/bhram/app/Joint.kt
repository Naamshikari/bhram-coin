package org.bhram.app

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import kotlinx.coroutines.delay
import org.bhram.core.*
import org.bhram.logic.words

/** One transaction, two keys on two devices. This one signed; the other one
 * gets it as text or by filming this screen. */
@Composable fun HandOver(activity: MainActivity, nav: Nav, payment: String, given: JointHandover?) {
    val app = activity.app
    var h by remember { mutableStateOf(given) }; var problem by remember { mutableStateOf<String?>(null) }; var i by remember { mutableIntStateOf(0) }
    LaunchedEffect(payment) { if (h == null) app.model.run({ it.jointText(payment) }, app.onMain { r -> r.fold({ h = it }, { problem = words(it) }) }) }
    LaunchedEffect(h) { while (h != null) { delay(700); i++ } }
    Page {
        Title("The other key has to sign"); Soft("Nothing was sent yet. Take this to the device with the other wallet and sign it there.")
        h?.let { x ->
            val at = i % x.parts.size
            Code(remember(at, x) { makeQr(x.parts[at]) }, "Picture ${at + 1} of ${x.parts.size}")
            Small("Picture ${at + 1} of ${x.parts.size}. Hold the other phone in front until it has them all.")
            Small("It is not secret: nobody can change it or use it for anything else. After 24 hours it is void.")
        }
        Problem(problem)
        Buttons { Primary("Copy text", h != null) { copy(activity, h!!.text) }; Quiet("Done") { nav.done(null) } }
    }
}

/** Something the other device wants signed: seen first, all of it. */
@Composable fun SignJoint(activity: MainActivity, nav: Nav, start: String?) {
    val app = activity.app
    var text by remember { mutableStateOf(start ?: "") }; var j by remember { mutableStateOf<JointItem?>(null) }; var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }; var scanning by remember { mutableStateOf(false) }; var part by remember { mutableIntStateOf(0) }
    fun look(t: String) { busy = true; problem = null; app.model.run({ it.jointLook(t) }, app.onMain { r -> busy = false; r.fold({ text = t; j = it }, { problem = words(it) }) }) }
    LaunchedEffect(Unit) { if (start != null) look(start) }
    if (scanning) {
        val scanner = remember { CodeScanner(app.model.wallet) }
        Page {
            Title("Scan"); Camera(activity, false, Modifier.fillMaxWidth().aspectRatio(1f)) { t ->
                when (val x = try { scanner.read(t) } catch (_: PhoneException) { return@Camera }) {
                    is Scan.Joint -> { scanning = false; look(x.text) }
                    is Scan.Part -> part = x.percent.toInt()
                    else -> problem = "This is not something to sign."
                }
            }
            if (part > 0) Soft("Hold still: $part%"); Problem(problem); Buttons { Quiet("Paste the text instead") { scanning = false } }
        }
        return
    }
    Page {
        Title("Sign with this key")
        val x = j
        if (x == null) {
            Soft("Take in what the other device made. You see what it does before you sign.")
            Buttons { Plain("Film its screen") { problem = null; part = 0; scanning = true } }
            Field("Text from the other device", text, { text = it }, lines = 4); Problem(problem)
            Buttons { Primary(if (busy) "Checking" else "Look at it", !busy && text.isNotBlank()) { look(text) }; Quiet("Back", onClick = nav.back) }
            return@Page
        }
        val empties = x.vault
        if (empties != null) {
            Text("This empties a vault: all ${money(empties)} BHRAM leave it after 24 hours for"); Address(x.to ?: "")
            if (x.toMe) Soft("That is this wallet.") else Problem("Compare this address letter by letter with the one you expect. Sign only if you asked for this yourself on the other device.")
        } else { Text("${x.name}: ${plainName(x.call)}"); x.values.forEach { Fact(plainName(it.name), readable(it.value ?: "")) } }
        if (x.gets.isNotEmpty()) { Section("You get at least"); x.gets.forEach { Fact(it.symbol.ifEmpty { "Asset" }, it.amount) } }
        Section("Signatures"); x.signers.forEach { Fact(if (it.mine) "This wallet" else "Other wallet", if (it.signed) "has signed" else "has not signed") }
        Fact("Fee", if (x.fee > 0uL) money(x.fee) else "paid by the other wallet"); Fact("Void after", date(x.untilMs))
        x.refusedNow?.let { Small("The network would refuse it at this moment: $it") }
        if (x.expired) Problem("It is void. Make a new one.") else if (!x.toSign) Problem("This wallet has nothing to sign here.")
        Problem(problem)
        Buttons {
            if (x.toSign) Primary(if (busy) "Signing" else "Sign it", !busy) { busy = true; problem = null; app.model.run({ it.jointSign(text) }, app.onMain { r -> busy = false; r.fold({ s ->
                when (s) { is JointSigned.Sent -> { app.model.refreshSoon(); nav.done("Both keys signed. It is on its way.") }; is JointSigned.HandOn -> nav.instead(Over.HandOver(text, s.handover)) } }, { problem = words(it) }) }) }
            Quiet("Back", onClick = nav.back)
        }
    }
}
