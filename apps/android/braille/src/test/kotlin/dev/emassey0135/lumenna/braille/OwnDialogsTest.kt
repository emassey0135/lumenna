package dev.emassey0135.lumenna.braille

import dev.emassey0135.lumenna.ReminderAccess
import dev.emassey0135.lumenna.Ringing
import dev.emassey0135.lumenna.app.ControlSends
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.Due
import dev.emassey0135.lumenna.app.DueButton
import dev.emassey0135.lumenna.app.DueReminder
import dev.emassey0135.lumenna.app.NotificationWords
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.PairingWords
import dev.emassey0135.lumenna.app.ShellEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

    private fun asking(number: UInt, matching: String? = "They show red, tin, owl") = PairingView(
        name = "", theirs = "", mine = null, running = true, waiting = false, finding = true, words = matching?.let { listOf("red", "tin", "owl") }, number = number,
        problem = null, goingOn = null, mineLine = null, matching = matching, status = "", question = matching?.let { "Do they match? $it" },
    )

    private val pairingWords = PairingWords(
        title = "", intro = "", find = "Find", wait = "Wait", join = "", myCode = "", theirCode = "", looking = "", opening = "", connecting = "",
        switching = "", waiting = "", copied = "", needCode = "", matchTitle = "Do they match?", matchMessage = "", matchMessageFound = "",
        matchYes = "They match", matchNo = "They do not", finishing = "", refusing = "", stillLooking = "", stillWaiting = "", several = "",
        older = "", copyCode = "", heading = "", introSentence = "",
    )

    @Test fun theAnswerAboutTheWordsIsToTheQuestionItWasPressedOnAndANewNumberIsANewDialog() {
        val sent = mutableListOf<ShellEvent>()
        fun answer(number: UInt, matched: Boolean) = ShellEvent.Devices(DevicesEvent.Pair(PairEvent.Answer(number, matched)))
        val first = pairingQuestion(asking(3u), pairingWords, focus = 2)!!
        val dialog = DialogController(first, sent::add, events = { sends, _, _ -> (sends as ControlSends.Press).field0 })
        // It opens on the no, which Enter alone presses.
        dialog.press()
        // The same words again are another question: opened afresh, and answered as itself.
        val again = pairingQuestion(asking(4u), pairingWords, focus = 2)!!
        dialog.press(first.controls[1])
        assertFalse(dialog.update(again))
        dialog.press()
        assertEquals(listOf(answer(3u, false), answer(3u, true), answer(4u, false)), sent)
        assertFalse("closing it says neither yes nor no", dialog.cancel())
        assertNull("nothing asked", pairingQuestion(asking(4u, matching = null), pairingWords, focus = 2))
    }

    @Test fun theQuestionAboutTheWordsSaysThemOnceWhicheverItOpensOn() {
        assertEquals("Do they match? They show red, tin, owl", pairingQuestion(asking(1u), pairingWords, focus = 2)!!.prompt)
        assertEquals("Do they match?", pairingQuestion(asking(1u), pairingWords, focus = 0)!!.prompt)
    }

    @Test fun aPairingCodeIsReadAGroupAtATimeItsLettersApart() {
        assertEquals(listOf("b c d f", "g j k m"), codeGroups("bcdf-gjkm"))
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
}
