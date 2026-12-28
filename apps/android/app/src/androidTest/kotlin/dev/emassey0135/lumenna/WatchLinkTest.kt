package dev.emassey0135.lumenna

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The watch's own link, with two stores joined by pipes where the Data Layer's channel would
 * be: the streams, the callbacks into the core, and pairing without words, on a device. The
 * Data Layer itself needs a phone and a watch paired through Google's Wear OS app.
 */
@RunWith(AndroidJUnit4::class)
class WatchLinkTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val directories = mutableListOf<File>()

    private fun store(): Core = Core(File(context.cacheDir, "link-${UUID.randomUUID()}").also { directories += it })

    @After
    fun close() {
        directories.forEach { it.deleteRecursively() }
    }

    @Test
    fun theFirstLinkPairsThePhoneAndTheWatchWithoutWordsAndSyncsATask() {
        val (phone, watch) = store() to store()
        watch.device.addTask("written on the watch")
        val (phoneResult, watchResult) = link(phone, watch)

        assertTrue("the first link paired them", phoneResult.paired)
        assertTrue(watchResult.paired)
        assertEquals(listOf("written on the watch"), phone.device.listTasks("").rows.map { it.title })
        assertEquals(setOf("Phone", "Watch"), phone.device.devices().devices.map { it.name }.toSet())
        assertEquals("wearos", phone.device.devices().devices.first { it.name == "Watch" }.platform)
    }
}
