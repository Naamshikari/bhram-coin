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
 */
class Vault(private val context: Context) : DeviceStore {
    private val dir = File(context.noBackupFilesDir, "bhram").apply { mkdirs() }
    private val lockFile = File(dir, "key")
    @Volatile private var fileKey: ByteArray? = null

    fun hasWallet() = File(dir, "wallet").exists()
    /** Without a screen lock the chip cannot ask for the owner. */
    fun phoneIsLocked() = context.getSystemService(KeyguardManager::class.java).isDeviceSecure
    /** False: made while the phone had no screen lock. */
    val asksForOwner get() = lockFile.exists() && lockFile.readBytes().firstOrNull() == 1.toByte()

    /** Opens the file key. `done(null)` on success, else the reason. */
    fun open(activity: MainActivity, done: (String?) -> Unit) {
        if (fileKey != null) return done(null)
        try {
            if (!lockFile.exists()) {
                if (hasWallet()) throw Told("The key to this wallet's file is missing on this phone. Restore the wallet with your 24 words.")
                return make(activity, done)
            }
            val b = lockFile.readBytes()
            val c = Cipher.getInstance(GCM).apply { init(Cipher.DECRYPT_MODE, wrapKey(), GCMParameterSpec(128, b, 1, 12)) }
            val finish = { open: Cipher -> fileKey = open.doFinal(b, 13, b.size - 13); done(null) }
            if (b[0] == 0.toByte()) finish(c)
            else activity.askOwner("Open your wallet", BiometricPrompt.CryptoObject(c)) { r ->
                r.fold({ try { finish(it!!.cipher!!) } catch (e: GeneralSecurityException) { done(LOST) } }, { done(it.message) })
            }
        } catch (_: KeyPermanentlyInvalidatedException) { done(LOST) } catch (e: Told) { done(e.message) } catch (e: GeneralSecurityException) { done(LOST) }
    }
    fun close() { fileKey?.fill(0); fileKey = null }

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
    private fun wrapKey() = keys().getKey(WRAP, null) as? SecretKey ?: throw Told(LOST)

    // ---- DeviceStore, called from the wallet thread ----
    private fun file(slot: StoreSlot) = File(dir, slot.name.lowercase())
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
        val tmp = File(dir, f.name + ".new")
        FileOutputStream(tmp).use { it.write(bytes); it.fd.sync() }
        if (!tmp.renameTo(f)) throw java.io.IOException("cannot write")
        android.system.Os.open(dir.path, android.system.OsConstants.O_RDONLY, 0).let { d -> try { android.system.Os.fsync(d) } finally { android.system.Os.close(d) } }
    }

    private companion object {
        const val WRAP = "bhram-file"
        const val LOST = "This phone no longer has the key to the wallet's file. That happens when its screen lock is removed. Restore the wallet with your 24 words."
    }
}

/** A key made in the chip and unable to leave it. It signs hand-overs of
 * offline cash, each time after the owner agreed. */
class ChipKey : SecurityChip {
    override fun sign(message: ByteArray): ByteArray = try {
        Signature.getInstance("SHA256withECDSA").run { initSign(keys().getKey(NAME, null) as PrivateKey); update(message); sign() }
    } catch (e: GeneralSecurityException) { throw DeviceException.Failed("the security chip did not sign") }

    companion object {
        private const val NAME = "bhram-chip"
        fun existing(): ChipKey? = if (keys().containsAlias(NAME)) ChipKey() else null
        fun forget() { keys().deleteEntry(NAME) }
        /** A new key and the maker's certificates for it, naming `challenge`. */
        fun make(challenge: ByteArray): Pair<SecurityChip, ByteArray> {
            strongest { box ->
                KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, KEYSTORE).run {
                    initialize(KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_SIGN).setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
                        .setDigests(KeyProperties.DIGEST_SHA256).setAttestationChallenge(challenge).setIsStrongBoxBacked(box)
                        .setUserAuthenticationRequired(true).setUserAuthenticationParameters(30, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL).build())
                    generateKeyPair()
                }
            }
            return ChipKey() to androidEvidence(keys().getCertificateChain(NAME).map { it.encoded })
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
