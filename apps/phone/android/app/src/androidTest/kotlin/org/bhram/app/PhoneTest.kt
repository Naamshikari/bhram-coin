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
        val app = screen.activity.app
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
        val dir = java.io.File(app.noBackupFilesDir, "bhram"); val raw = java.io.File(dir, "wallet").readBytes()
        assertFalse(String(raw, Charsets.ISO_8859_1).contains("argon2id")); assertFalse(String(raw, Charsets.ISO_8859_1).contains(address))

        // A second start of the storage reads the same wallet with the chip's key.
        val again = Vault(app); var said: String? = "nothing"
        screen.activityRule.scenario.onActivity { again.open(it) { r -> said = r } }
        assertNull(said)
        val node = object : NodeLink { override fun get(path: String): NodeReply = throw DeviceException.Failed("no signal"); override fun post(path: String, json: String): NodeReply = throw DeviceException.Failed("no signal") }
        assertEquals(address, PhoneWallet(again, node, BuildConfig.GENESIS).unlock("4071958263").address)
        val b = java.io.File(dir, "wallet"); b.writeBytes(raw.also { it[20] = (it[20] + 1).toByte() })
        assertThrows(DeviceException.Failed::class.java) { again.load(StoreSlot.WALLET) }
        assertEquals("BHRAM", InstrumentationRegistry.getInstrumentation().targetContext.applicationInfo.loadLabel(app.packageManager).toString())
    }
}
