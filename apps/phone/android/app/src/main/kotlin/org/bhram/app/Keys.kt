package org.bhram.app

import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import org.bhram.core.*
import org.bhram.logic.Shelf
import org.bhram.logic.Told
import java.io.File
import java.io.FileOutputStream
import java.security.GeneralSecurityException
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.SecureRandom
import java.security.Signature
import java.security.spec.ECGenParameterSpec
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

private const val KEYSTORE = "AndroidKeyStore"
private const val GCM = "AES/GCM/NoPadding"
private fun keys(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

/** StrongBox where the phone has it, else the trusted part of the processor. */
private fun <T> strongest(make: (Boolean) -> T): T = try { make(true) } catch (_: StrongBoxUnavailableException) { make(false) }

/**
 * The wallet's records on this phone. Each is encrypted with a file key; the
 * file key is locked by a key inside the chip, which opens it only after the
 * owner showed a finger, a face or the screen lock. The passcode inside the
 * wallet file is a second, separate lock.
 *
 * The present wallet lies in the folder `now`. Others of this phone lie beside
 * it, each in one folder, so that they change places in one step. All share the
 * file key.
 */
class Vault(private val context: Context) : DeviceStore, Shelf {
    private val dir = File(context.noBackupFilesDir, "bhram").apply { mkdirs() }
    private val now = File(dir, "now")
    private val lockFile = File(dir, "key")
    @Volatile private var fileKey: ByteArray? = null

    /** The chip has destroyed the key to every file here, for good. */
    private var keyGone = false
    private var label: String? = null

    fun hasWallet() = File(now, "wallet").exists()

    // ---- wallets of this phone that are not in use ----
    class Other(val name: String, val address: String, val atMs: ULong)
    fun others(): List<Other> = dir.listFiles().orEmpty().filter { it.name.startsWith(ASIDE) && File(it, "wallet").exists() }
        .map { Other(it.name, File(it, "address").takeIf(File::exists)?.readText() ?: "", it.name.removePrefix(ASIDE).toULongOrNull() ?: 0uL) }.sortedByDescending { it.atMs }
    /** The present wallet's own key in the chip, if it has one. */
    var chipName: String?
        get() = File(now, "chip").takeIf(File::exists)?.readText()
        set(v) { if (v != null) replace(File(now, "chip"), v.toByteArray()) }
    /** Of the present wallet, once it was open. */
    val address: String? get() = File(now, "address").takeIf(File::exists)?.readText()
    /** Public, and readable here, so that a person finds the right one. */
    @Synchronized fun label(address: String) { if (label != address) try { replace(File(now, "address"), address.toByteArray()); label = address } catch (_: java.io.IOException) { } }
    @Synchronized override fun setAside(): String? {
        if (!hasWallet()) return null
        val to = "$ASIDE${System.currentTimeMillis()}"; move(now, File(dir, to)); return to
    }
    @Synchronized override fun bringBack(name: String) {
        // Without a wallet in it this is what a failed attempt left.
        if (hasWallet()) setAside() else now.deleteRecursively()
        move(File(dir, name), now)
    }
    override fun use(name: String) = bringBack(name)
    private fun move(from: File, to: File) { label = null; if (!from.renameTo(to)) throw Told("The wallet could not be moved on this phone.") }
    /** Without a screen lock the chip cannot ask for the owner. */
    fun phoneIsLocked() = context.getSystemService(KeyguardManager::class.java).isDeviceSecure
    /** False: made while the phone had no screen lock. */
    val asksForOwner get() = lockFile.exists() && lockFile.readBytes().firstOrNull() == 1.toByte()

    /** Opens the file key. `done(null)` on success, else the reason. */
    fun open(activity: MainActivity, done: (String?) -> Unit) {
        if (fileKey != null) return done(null)
        try {
            if (!lockFile.exists()) {
                if (hasWallet() || others().isNotEmpty()) throw Told("The key to this wallet's file is missing on this phone. Restore the wallet with your 24 words.")
                return make(activity, done)
            }
            val b = lockFile.readBytes()
            val c = Cipher.getInstance(GCM).apply { init(Cipher.DECRYPT_MODE, wrapKey(), GCMParameterSpec(128, b, 1, 12)) }
            val finish = { open: Cipher -> fileKey = open.doFinal(b, 13, b.size - 13); done(null) }
            if (b[0] == 0.toByte()) finish(c)
            else activity.askOwner("Open your wallet", BiometricPrompt.CryptoObject(c)) { r ->
                r.fold({ try { finish(it!!.cipher!!) } catch (e: GeneralSecurityException) { done(LOST) } }, { done(it.message) })
            }
        } catch (_: KeyPermanentlyInvalidatedException) { keyGone = true; done(LOST) } catch (e: Told) { done(e.message) } catch (e: GeneralSecurityException) { done(LOST) }
    }
    fun close() { fileKey?.fill(0); fileKey = null }
    /** Before a wallet is made or brought back. If the chip has destroyed the
     * key, nobody can read the old files: they go out of the way. */
    fun openFor(activity: MainActivity, done: (String?) -> Unit) = open(activity) { no ->
        if (no == null || !keyGone) return@open done(no)
        val lost = File(dir, "lost-${System.currentTimeMillis()}").apply { mkdirs() }
        for (f in dir.listFiles().orEmpty()) if (f.name == "key" || f.name == "now" || f.name.startsWith(ASIDE)) f.renameTo(File(lost, f.name))
        keyGone = false; label = null
        open(activity, done)
    }

    /** The first time: a new file key, locked by a new key in the chip. */
    private fun make(activity: MainActivity, done: (String?) -> Unit) {
        val owner = phoneIsLocked()
        val key = ByteArray(32).also(SecureRandom()::nextBytes)
        val wrap = strongest { box ->
            KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).run {
                init(KeyGenParameterSpec.Builder(WRAP, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT).setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setIsStrongBoxBacked(box).apply {
                        if (owner) { setUserAuthenticationRequired(true); setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL); setUnlockedDeviceRequired(true) }
                    }.build())
                generateKey()
            }
        }
        val c = Cipher.getInstance(GCM).apply { init(Cipher.ENCRYPT_MODE, wrap) }
        fun finish(open: Cipher) { store(if (owner) 1 else 0, open, key); fileKey = key; done(null) }
        if (!owner) return finish(c)
        activity.askOwner("Lock the wallet to this phone", BiometricPrompt.CryptoObject(c)) { r ->
            r.fold({ try { finish(it!!.cipher!!) } catch (e: Exception) { done("This phone's security chip did not answer. Try again.") } }, { done(it.message) })
        }
    }
    private fun store(mode: Byte, c: Cipher, key: ByteArray) { val sealed = c.doFinal(key); replace(lockFile, byteArrayOf(mode) + c.iv + sealed) }
    private fun wrapKey() = keys().getKey(WRAP, null) as? SecretKey ?: run { keyGone = true; throw Told(LOST) }

    // ---- DeviceStore, called from the wallet thread ----
    private fun file(slot: StoreSlot) = File(now, slot.name.lowercase())
    private fun key() = SecretKeySpec(fileKey ?: throw DeviceException.Failed("the wallet's file is closed"), "AES")

    override fun load(slot: StoreSlot): ByteArray? {
        val f = file(slot); if (!f.exists()) return null
        return try {
            val b = f.readBytes()
            Cipher.getInstance(GCM).run { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12)); updateAAD(slot.name.toByteArray()); doFinal(b, 12, b.size - 12) }
        } catch (e: GeneralSecurityException) { throw DeviceException.Failed("a file of the wallet is damaged") } catch (e: java.io.IOException) { throw DeviceException.Failed(e.message ?: "cannot read") }
    }
    @Synchronized override fun swap(slot: StoreSlot, expect: StoreExpect, new: ByteArray): Boolean {
        val now = load(slot)
        val fits = when (expect) {
            is StoreExpect.Anything -> true
            is StoreExpect.Nothing -> now == null
            is StoreExpect.Digest -> now != null && sha3256(now).contentEquals(expect.sha3256)
        }
        if (!fits) return false
        try {
            val c = Cipher.getInstance(GCM).apply { init(Cipher.ENCRYPT_MODE, key()); updateAAD(slot.name.toByteArray()) }
            replace(file(slot), c.iv + c.doFinal(new))
        } catch (e: Exception) { throw if (e is DeviceException) e else DeviceException.Failed(e.message ?: "cannot write") }
        return true
    }
    /** Old or new content, never half of it, also after a power cut. */
    private fun replace(f: File, bytes: ByteArray) {
        val at = f.parentFile!!.apply { mkdirs() }; val tmp = File(at, f.name + ".new")
        FileOutputStream(tmp).use { it.write(bytes); it.fd.sync() }
        if (!tmp.renameTo(f)) throw java.io.IOException("cannot write")
        android.system.Os.open(at.path, android.system.OsConstants.O_RDONLY, 0).let { d -> try { android.system.Os.fsync(d) } finally { android.system.Os.close(d) } }
    }

    private companion object {
        const val WRAP = "bhram-file"
        const val ASIDE = "aside-"
        const val LOST = "This phone no longer has the key to the wallet's file. That happens when its screen lock is removed. Restore the wallet with your 24 words."
    }
}

/** A key made in the chip and unable to leave it. It signs hand-overs of
 * offline cash, each time after the owner agreed. Each wallet has its own. */
class ChipKey private constructor(private val name: String) : SecurityChip {
    override fun sign(message: ByteArray): ByteArray = try {
        Signature.getInstance("SHA256withECDSA").run { initSign(keys().getKey(name, null) as PrivateKey); update(message); sign() }
    } catch (e: GeneralSecurityException) { throw DeviceException.Failed("the security chip did not sign") }

    companion object {
        fun of(vault: Vault): ChipKey? = vault.chipName?.takeIf(keys()::containsAlias)?.let(::ChipKey)
        /** A new key and the maker's certificates for it, naming `challenge`. */
        fun make(vault: Vault, challenge: ByteArray): Pair<SecurityChip, ByteArray> {
            val name = "bhram-chip-${System.currentTimeMillis()}"
            strongest { box ->
                KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, KEYSTORE).run {
                    initialize(KeyGenParameterSpec.Builder(name, KeyProperties.PURPOSE_SIGN).setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                        .setDigests(KeyProperties.DIGEST_SHA256).setAttestationChallenge(challenge).setIsStrongBoxBacked(box)
                        .setUserAuthenticationRequired(true).setUserAuthenticationParameters(30, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL).build())
                    generateKeyPair()
                }
            }
            vault.chipName = name
            return ChipKey(name) to androidEvidence(keys().getCertificateChain(name).map { it.encoded })
        }
    }
}

/** The system's own sheet: finger, face or screen lock. */
fun MainActivity.askOwner(why: String, crypto: BiometricPrompt.CryptoObject?, done: (Result<BiometricPrompt.CryptoObject?>) -> Unit) {
    val p = BiometricPrompt.Builder(this).setTitle(why).setAllowedAuthenticators(BIOMETRIC_STRONG or DEVICE_CREDENTIAL).build()
    val answer = object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(r: BiometricPrompt.AuthenticationResult) = done(Result.success(r.cryptoObject))
        override fun onAuthenticationError(code: Int, text: CharSequence) = done(Result.failure(Told(text.toString())))
    }
    if (crypto != null) p.authenticate(crypto, CancellationSignal(), mainExecutor, answer) else p.authenticate(CancellationSignal(), mainExecutor, answer)
}
