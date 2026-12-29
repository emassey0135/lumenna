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
        val key = KeystoreKey(file).key()!!
        // As one copied from another device is.
        file.writeBytes(file.readBytes().also { it[it.size - 1] = (it[it.size - 1] + 1).toByte() })
        val another = KeystoreKey(file).key()
        assertNotNull(another)
        assertFalse(key.contentEquals(another))
        assertArrayEquals(another, KeystoreKey(file).key())
    }
}
