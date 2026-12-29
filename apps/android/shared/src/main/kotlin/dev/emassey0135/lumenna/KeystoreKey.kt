package dev.emassey0135.lumenna

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import dev.emassey0135.lumenna.app.AccountsKey
import java.io.File
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The key what this device signs in with is sealed with, kept in [file] wrapped by one of the Android
 * Keystore's, which never leaves it: the file alone, copied to another device, opens nothing.
 */
class KeystoreKey(private val file: File) : AccountsKey {
    override fun key(): ByteArray? = synchronized(KeystoreKey) {
        try {
            opened() ?: made()
        } catch (_: GeneralSecurityException) {
            null
        } catch (_: java.io.IOException) {
            null
        }
    }

    /** The key [file] holds; none where there is none, or what wrapped it is gone. */
    private fun opened(): ByteArray? {
        val wrapped = if (file.exists()) file.readBytes() else return null
        // Cut short, it is no key of ours, and the Keystore would refuse it as an error of its own.
        if (wrapped.size != NONCE_BYTES + KEY_BYTES + TAG_BITS / 8) return null
        val wrapper = store().getKey(ALIAS, null) as? SecretKey ?: return null
        val cipher = Cipher.getInstance(TRANSFORMATION)
        return try {
            cipher.init(Cipher.DECRYPT_MODE, wrapper, GCMParameterSpec(TAG_BITS, wrapped, 0, NONCE_BYTES))
            cipher.doFinal(wrapped, NONCE_BYTES, wrapped.size - NONCE_BYTES)
        } catch (_: javax.crypto.AEADBadTagException) {
            // Wrapped by a key since lost and made again, as clearing the device's credentials does.
            null
        } catch (_: android.security.keystore.KeyPermanentlyInvalidatedException) {
            store().deleteEntry(ALIAS)
            null
        }
    }

    private fun made(): ByteArray {
        val key = ByteArray(KEY_BYTES).also(SecureRandom()::nextBytes)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, store().getKey(ALIAS, null) as? SecretKey ?: wrapper())
        val wrapped = cipher.iv + cipher.doFinal(key)
        // Whole or not at all: half of one would be a key lost.
        val beside = File(file.path + ".new")
        beside.writeBytes(wrapped)
        if (!beside.renameTo(file)) throw java.io.IOException("$file cannot be written")
        return key
    }

    private fun wrapper(): SecretKey {
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val spec = KeyGenParameterSpec.Builder(ALIAS, purposes)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(KEY_BYTES * 8)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).apply { init(spec) }.generateKey()
    }

    private fun store(): KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    companion object {
        /** The Keystore's key that wraps every store's here. */
        const val ALIAS = "lumenna-accounts"
        private const val PROVIDER = "AndroidKeyStore"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val KEY_BYTES = 32
        private const val NONCE_BYTES = 12
        private const val TAG_BITS = 128
    }
}
