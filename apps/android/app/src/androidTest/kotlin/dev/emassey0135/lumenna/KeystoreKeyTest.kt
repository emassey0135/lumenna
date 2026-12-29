package dev.emassey0135.lumenna

import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Test

class KeystoreKeyTest {
    private val file = File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "key-${UUID.randomUUID()}")

    @After
    fun forget() {
        file.delete()
    }

    @Test
    fun theKeyIsTheSameEachTimeAndNotInItsFile() {
        val key = KeystoreKey(file).key()
        assertNotNull(key)
        assertArrayEquals(key, KeystoreKey(file).key())
        assertFalse(file.readBytes().toList().windowed(32).any { it == key!!.toList() })
    }

    @Test
    fun aFileNothingOpensIsAKeyMadeAnew() {
        // As one copied from another device is, or one cut short.
        val spoilt = listOf<(ByteArray) -> ByteArray>(
            { it.also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() } },
            { it.copyOf(20) },
            { it.copyOf(5) },
            { ByteArray(0) },
        )
        for (spoil in spoilt) {
            val key = KeystoreKey(file).key()!!
            file.writeBytes(spoil(file.readBytes()))
            val another = KeystoreKey(file).key()
            assertNotNull(another)
            assertFalse(key.contentEquals(another))
            assertArrayEquals(another, KeystoreKey(file).key())
        }
    }
}
