package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.Place
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OpeningTest {
    private val opening = Opening()
    private val calls = Place.Label("l1", "calls")

    @Test fun thePlaceOpenedComesWithItsFirstTurnAlone() {
        opening.of(Place.Tasks)
        assertFalse(opening.turned(Place.Today))
        assertTrue(opening.turned(Place.Tasks))
        assertFalse(opening.turned(Place.Tasks))
    }

    /** The first task added to an empty place lands focus, though opening the place landed nothing. */
    @Test fun anEmptyPlaceOpenedLeavesTheNextLandingToAChange() {
        opening.of(calls)
        assertTrue(opening.turned(calls))
        assertFalse(opening.turned(calls))
    }

    /** Back from a task's details its list opens again, which changes nothing and so makes no turn. */
    @Test fun aPlaceOpenedAgainWhileItIsShownLeavesTheNextLandingToAChange() {
        opening.of(Place.Upcoming)
        assertTrue(opening.turned(Place.Upcoming))
        opening.of(Place.Upcoming)
        assertFalse(opening.turned(Place.Upcoming))
    }

    @Test fun aPlaceGoneBackToBeforeTheOtherIsDrawnIsOpenedYet() {
        opening.of(Place.Upcoming)
        assertTrue(opening.turned(Place.Upcoming))
        opening.of(Place.Tasks)
        opening.of(Place.Upcoming)
        assertFalse(opening.turned(Place.Tasks))
        assertTrue(opening.turned(Place.Upcoming))
    }

    @Test fun aPlaceOpenedBeforeTheStoreIsReadWaitsForIt() {
        opening.of(Place.Today)
        assertFalse(opening.turned(null))
        assertTrue(opening.turned(Place.Today))
    }

    /** A place kept while its record was renamed opens by its identifier, under the name it has now. */
    @Test fun aPlaceOpenedByItsOldNameIsTheOneShownUnderItsNew() {
        opening.of(calls)
        assertTrue(opening.turned(Place.Label("l1", "phone calls")))
        opening.of(calls)
        assertFalse(opening.turned(Place.Label("l1", "phone calls")))
    }

    @Test fun twoPlacesOfOneNameAreTwoAndOneRenamedIsTheSame() {
        assertFalse(calls isPlace Place.Label("l2", "calls"))
        assertFalse(calls isPlace Place.Project("l1", "calls"))
        assertTrue(calls isPlace Place.Label("l1", "phone calls"))
        assertTrue(Place.Filter("f1", "Soon", "p1") isPlace Place.Filter("f1", "Soon", "p2"))
        assertTrue(Place.Today isPlace Place.Today)
        assertFalse(calls isPlace null)
    }
}
