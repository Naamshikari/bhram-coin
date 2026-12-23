package org.bhram.app

import androidx.activity.compose.setContent
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.bhram.core.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** On an emulator or a phone without a screen lock: the Rust core on Android,
 * the Keystore, and the first screens. */
@RunWith(AndroidJUnit4::class)
class PhoneTest {
    @get:Rule val screen = createAndroidComposeRule<MainActivity>()

    /** Every drawing of the app on a real canvas. */
    @Test fun drawings_appear() {
        screen.activityRule.scenario.onActivity { it.setContent { Page {
            for (n in listOf("home", "send", "receive", "history", "private", "offline", "zones", "budgets", "safe", "programs", "earn", "node", "recovery", "validator", "settings")) { Medal(n); Emblem(n, true) }
            SealOf("bhr1a"); SmallSeal("bhr1b"); Banknote("20", "note", .6f); Banknote("5", "other", 0f, true); Meter(.4f)
        } } }
        screen.onNodeWithText("20").assertExists()
    }

    @Test fun create_a_wallet_and_find_it_again() {
        val app = screen.activity.app; val network = "11".repeat(32)
        // Which network comes first, and rubbish leads to none.
        screen.waitUntil(10_000) { screen.onAllNodesWithText("I have an invitation").fetchSemanticsNodes().isNotEmpty() }
        screen.onNodeWithText("I have an invitation").performScrollTo().performClick()
        screen.onNodeWithTag("Invitation").performTextInput("bhram-join:AAAA.AAAA"); screen.onNodeWithText("Look at it").performScrollTo().performClick()
        screen.onNodeWithText("This is not an invitation", substring = true).assertExists()
        screen.activityRule.scenario.onActivity { app.join(NetworkLook("", null, 0uL, 1u, network, "bhram-join:")) }
        screen.waitUntil(10_000) { screen.onAllNodesWithText("Create a wallet").fetchSemanticsNodes().isNotEmpty() }
        screen.onNodeWithText("Create a wallet").performScrollTo().performClick()
        screen.onNodeWithTag("Code").performTextInput("123456"); screen.onNodeWithTag("Code again").performTextInput("123456")
        screen.onNodeWithText("Create").performScrollTo().performClick()
        screen.waitUntil(20_000) { screen.onAllNodesWithText("10 digits", substring = true).fetchSemanticsNodes().size > 1 }
        for (f in listOf("Code", "Code again")) screen.onNodeWithTag(f).performTextReplacement("4071958263")
        screen.onNodeWithText("Create").performScrollTo().performClick()
        screen.waitUntil(60_000) { screen.onAllNodesWithText("Your 24 words").fetchSemanticsNodes().isNotEmpty() }
        val address = app.model.wallet.info().address
        assertTrue(address.startsWith("bhr1"))

        // The file on disk shows nothing of the wallet, and is not in a backup.
        val dir = java.io.File(app.noBackupFilesDir, "bhram/now"); val raw = java.io.File(dir, "wallet").readBytes()
        assertFalse(String(raw, Charsets.ISO_8859_1).contains("argon2id")); assertFalse(String(raw, Charsets.ISO_8859_1).contains(address))

        // A second start of the storage reads the same wallet with the chip's key.
        val again = Vault(app); var said: String? = "nothing"
        screen.activityRule.scenario.onActivity { again.open(it) { r -> said = r } }
        assertNull(said)
        val node = object : NodeLink { override fun get(path: String): NodeReply = throw DeviceException.Failed("no signal"); override fun post(path: String, json: String): NodeReply = throw DeviceException.Failed("no signal") }
        assertEquals(address, PhoneWallet(again, node, network).unlock("4071958263").address)
        app.model.lock(); screen.waitUntil(10_000) { app.state.gate == org.bhram.logic.Gate.Locked }
        val whole = java.io.File(dir, "wallet").readBytes()
        // Set aside, it is found by its address, and comes back whole.
        val name = again.setAside()!!; assertFalse(again.hasWallet()); assertEquals(listOf(name to address), again.others().map { it.name to it.address })
        again.bringBack(name); assertTrue(again.hasWallet() && again.others().isEmpty()); assertArrayEquals(whole, java.io.File(dir, "wallet").readBytes())
        val b = java.io.File(dir, "wallet"); b.writeBytes(whole.also { it[20] = (it[20] + 1).toByte() })
        assertThrows(DeviceException.Failed::class.java) { again.load(StoreSlot.WALLET) }
        assertEquals("BHRAM", InstrumentationRegistry.getInstrumentation().targetContext.applicationInfo.loadLabel(app.packageManager).toString())
    }
}
