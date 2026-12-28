package dev.emassey0135.lumenna

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** What the phone's and the watch's forms and rows decide for themselves of what they hold. */
class FormFieldsTest {
    @Test
    fun anEmojiIsNotCorrectedAsItIsTyped() = assertFalse(isProse("emoji"))

    @Test
    fun anEmojiIsDrawnBeforeATitleThatHasOneAndNothingIsAddedToOneThatHasNone() {
        assertEquals("🧠 Deep work", withEmoji("🧠", "Deep work"))
        assertEquals("Deep work", withEmoji(null, "Deep work"))
        assertEquals("Deep work", withEmoji("", "Deep work"))
    }
}
