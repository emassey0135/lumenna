package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.Place
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OpeningTest {
    private val opening = Opening()

    @Test fun thePlaceOpenedComesWithItsFirstTurnAlone() {
        opening.of(Place.Tasks)
        assertFalse(opening.turned(Place.Today))
        assertTrue(opening.turned(Place.Tasks))
        assertFalse(opening.turned(Place.Tasks))
    }

    /** The first task added to an empty place lands focus, though opening the place landed nothing. */
    @Test fun anEmptyPlaceOpenedLeavesTheNextLandingToAChange() {
        opening.of(Place.Label("calls"))
        assertTrue(opening.turned(Place.Label("calls")))
        assertFalse(opening.turned(Place.Label("calls")))
    }

    @Test fun aPlaceOpenedBeforeTheStoreIsReadWaitsForIt() {
        opening.of(Place.Today)
        assertFalse(opening.turned(null))
        assertTrue(opening.turned(Place.Today))
    }
}
