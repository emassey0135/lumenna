package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.ShellEvent
import org.junit.Assert.assertEquals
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
}
