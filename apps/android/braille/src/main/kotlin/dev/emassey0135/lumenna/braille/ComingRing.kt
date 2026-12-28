package dev.emassey0135.lumenna.braille

import android.os.SystemClock
import dev.emassey0135.lumenna.Ringing
import dev.emassey0135.lumenna.app.Due
import dev.emassey0135.lumenna.app.DueEvent
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * A reminder that went off and brought the app to the front, until the app holds it among its
 * reminders due and it can be said as its dialog ([ringingDialog]). One not found within a while
 * (dealt with on another device meanwhile) is let go, the while counted on a clock that runs on as
 * the device sleeps, so a ring is never said when the device next wakes.
 */
class ComingRing(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** One that has come: the reminder due, and whether the app came to the front over another for it. */
    data class Come(val id: String, val fromBackground: Boolean)

    private class Waiting(val firing: Ringing, val since: Long, val fromBackground: Boolean)

    private var waiting: Waiting? = null

    /**
     * [firing] went off: the app looks over the moments its alarm found it between, not by its own
     * clock, which does not tick in the background and has not reached it.
     */
    fun ring(firing: Ringing, fromBackground: Boolean, send: (ShellEvent) -> Unit) {
        waiting = Waiting(firing, clock(), fromBackground)
        send(ShellEvent.Due(DueEvent.Look(firing.since, firing.now)))
    }

    /** The one waited for, once, when [due], the app's reminders due, holds it. */
    fun come(due: List<Due>): Come? {
        val ring = waiting ?: return null
        if (clock() - ring.since > WAIT_MS) {
            waiting = null
            return null
        }
        val held = due.firstOrNull { it.firings.any { firing -> firing.key == ring.firing.key && firing.occurrence == ring.firing.occurrence } } ?: return null
        waiting = null
        return Come(held.id, ring.fromBackground)
    }

    private companion object {
        const val WAIT_MS = 15_000L
    }
}
