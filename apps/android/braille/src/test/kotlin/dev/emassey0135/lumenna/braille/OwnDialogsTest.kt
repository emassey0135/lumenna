package dev.emassey0135.lumenna.braille

import dev.emassey0135.lumenna.ReminderAccess
import dev.emassey0135.lumenna.Ringing
import dev.emassey0135.lumenna.app.CommandState
import dev.emassey0135.lumenna.app.Due
import dev.emassey0135.lumenna.app.DueButton
import dev.emassey0135.lumenna.app.DueReminder
import dev.emassey0135.lumenna.app.LetteredItem
import dev.emassey0135.lumenna.app.LetteredMenu
import dev.emassey0135.lumenna.app.NotificationWords
import dev.emassey0135.lumenna.app.ShellEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the braille apps build and follow themselves, with the core's records built by hand. */
class OwnDialogsTest {
    private val words = NotificationWords(
        off = "Off", allow = "Allow", late = "Late", allowExact = "Allow exact", heldBack = "Held back", allowBackground = "Allow background",
        notInFront = "Not in front", allowFront = "Allow front", notNow = "Not now", channel = "Reminders", channelDescription = "",
    )

    @Test fun everythingAndroidHoldsBackIsSaidWithItsButton() {
        val controls = reminderControls(ReminderAccess(notifications = false, exact = true, grantExact = null, background = false), front = false, words = words)
        assertEquals(
            listOf("notifications-off", "allow-notifications", "held-back", "allow-background", "not-in-front", "allow-front"),
            controls.map { it.key },
        )
        assertEquals(emptyList<String>(), reminderControls(ReminderAccess(true, true, null), front = true, words = words).map { it.key })
    }

    @Test fun whatHoldsRemindersBackIsAskedWithNotNowLastAndItsFirstAnswerTheDefault() {
        val dialog = heldBackDialog(HeldBack(background = false, front = true), focus = 1, words = words)
        assertEquals(listOf("not-in-front", "allow-front", "not-now"), dialog.controls.map { it.key })
        assertEquals(listOf("allow-front"), dialog.controls.filter { it.default }.map { it.key })
    }

    private fun due(id: String, key: String) = Due(
        id, "Call Ada", "Call Ada, due now", "Dismiss", null, null, null, null, null, null, null,
        listOf(firing(key)), listOf(DueButton("dismiss", "Dismiss", "", ""), DueButton("carry", "Carry forward", "c", "")),
    )

    private fun firing(key: String) = DueReminder(
        key = key, occurrence = "2026-11-27", kind = "task", target = "", title = "Call Ada", at = "", text = "", missed = "",
        dismiss = "Dismiss", snooze = "", carry = "", replan = "", stop = "", sitting = "", low = "",
    )

    @Test fun aRingingRemindersButtonsAreTheCoresInOrderWithTheirLetters() {
        val dialog = ringingDialog(due("1", "a"), focus = 1)
        assertEquals(listOf("message", "dismiss", "carry"), dialog.controls.map { it.key })
        assertEquals(listOf("", "", "c"), dialog.controls.map { it.letter })
        assertEquals(1u, dialog.focus)
    }

    @Test fun aRingComesOnceTheAppHoldsItAndIsLetGoAfterAWhile() {
        var now = 0L
        val ring = ComingRing { now }
        val sent = mutableListOf<ShellEvent>()
        ring.ring(Ringing("a", "2026-11-27", "since", "now"), fromBackground = true, sent::add)
        assertEquals(1, sent.size)
        assertNull(ring.come(listOf(due("1", "b"))))
        assertEquals(ComingRing.Come("2", true), ring.come(listOf(due("1", "b"), due("2", "a"))))
        assertNull("once", ring.come(listOf(due("2", "a"))))

        ring.ring(Ringing("a", "2026-11-27", "since", "now"), fromBackground = false, sent::add)
        now = 20_000
        assertNull("dealt with elsewhere meanwhile", ring.come(listOf(due("2", "a"))))
    }

    @Test fun theMenuBarLeavesOutWhatDoesNotApplyAndAMenuLeftEmpty() {
        fun item(id: String) = LetteredItem(id, id, id.take(1), false, false, null)
        val bar = listOf(LetteredMenu("edit", "Edit", "e", listOf(item("undo"), item("redo"))), LetteredMenu("task", "Task", "t", listOf(item("mark-done"))))
        val now = menuBarNow(bar, listOf(CommandState("undo", "Undo add", true), CommandState("redo", "", false), CommandState("mark-done", "", false)), emptyList())
        assertEquals(listOf("Edit"), now.map { it.title })
        assertEquals(listOf("Undo add"), now.single().items.map { it.title })
    }
}
