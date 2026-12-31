package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.YearlyDay
import org.junit.Assert.assertEquals
import org.junit.Test

class DeviceDataTest {
    @Test
    fun aDayIsReadAsContactsWriteIt() {
        val day = YearlyDay(year = 1990, month = 5, day = 12)
        assertEquals(listOf(day, day, day), listOf("1990-05-12", "19900512", "1990-05-12T00:00:00Z").map(DeviceData::yearly))
        assertEquals(YearlyDay(year = null, month = 5, day = 12), DeviceData.yearly("--05-12"))
        assertEquals(null, DeviceData.yearly("May 12"))
    }
}
