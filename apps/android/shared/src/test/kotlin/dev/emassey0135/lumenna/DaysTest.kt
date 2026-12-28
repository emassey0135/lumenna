package dev.emassey0135.lumenna

import java.time.LocalDate
import java.time.LocalTime
import java.util.Locale
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test

class DaysTest {
    private val was = Locale.getDefault()

    @After fun putBack() = Locale.setDefault(was)

    @Test fun aTimeChosenIsInTheCoresDigitsWhateverTheLanguage() {
        Locale.setDefault(Locale.forLanguageTag("ar-EG-u-nu-arab"))
        assertEquals("09:05", timeText(9, 5))
    }

    @Test fun aPickerOpensOnWhatTheLineHolds() {
        assertEquals(LocalDate.of(2026, 12, 28), dayOf(" 2026-12-28 "))
        assertEquals(LocalDate.of(2026, 12, 30), dayOf("next friday", from = "2026-12-30"))
        assertEquals(LocalTime.of(14, 30), timeOf("14:30"))
        assertEquals(LocalTime.of(9, 0), timeOf("half past two"))
        assertEquals(LocalTime.of(9, 0), timeOf("25:00"))
    }
}
