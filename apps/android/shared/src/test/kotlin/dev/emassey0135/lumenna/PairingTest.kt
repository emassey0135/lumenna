package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.ShellEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pairing begun from a screen that stays open past one. */
class PairingTest {
    private fun sent(vararg events: PairEvent) = events.map { ShellEvent.Devices(DevicesEvent.Pair(it)) }

    @Test
    fun aSecondDeviceIsPairedWithoutLeavingTheDevices() {
        // The first paired, the app holds no pairing, and would take neither a wait nor a code.
        assertEquals(sent(PairEvent.Open("Pixel"), PairEvent.Wait), pairing(null, "Pixel", PairEvent.Wait).toList())
        assertEquals(sent(PairEvent.Open("Pixel"), PairEvent.Code("1234"), PairEvent.Join), pairing(null, "Pixel", PairEvent.Code("1234"), PairEvent.Join).toList())
    }

    private fun under(running: Boolean = true, waiting: Boolean = true, finding: Boolean = false) = PairingView(
        name = "Pixel", theirs = "", mine = null, running = running, waiting = waiting, finding = finding, words = null, number = 0u,
        problem = null, goingOn = null, mineLine = null, matching = null, status = "", question = null,
    )

    @Test
    fun whileOneWayToPairIsUnderWayTheOtherAndACodeMayBeChosenInstead() {
        for (none in listOf(null, under(running = false, waiting = false))) {
            assertTrue(none.offers(finding = true) && none.offers(finding = false) && none.takesCode)
        }
        val looks = under(finding = true)
        assertTrue(looks.offers(finding = false) && looks.takesCode)
        assertFalse(looks.offers(finding = true))
        val waits = under()
        assertTrue(waits.offers(finding = true) && waits.takesCode)
        assertFalse(waits.offers(finding = false))
        // The words asked about or agreed to, or a code being joined with.
        val busy = under(waiting = false)
        assertFalse(busy.offers(finding = true) || busy.offers(finding = false) || busy.takesCode)
    }
}
