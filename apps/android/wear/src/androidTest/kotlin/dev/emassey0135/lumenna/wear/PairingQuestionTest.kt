package dev.emassey0135.lumenna.wear

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.espresso.Espresso.onView
import androidx.test.espresso.action.ViewActions.pressBack
import androidx.test.espresso.assertion.ViewAssertions.matches
import androidx.test.espresso.matcher.RootMatchers.isDialog
import androidx.test.espresso.matcher.ViewMatchers.isDisplayed
import androidx.test.espresso.matcher.ViewMatchers.isRoot
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.PairingWords
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The question about the words two devices show, over pairings made by hand: nothing looks on a network. */
@RunWith(AndroidJUnit4::class)
class PairingQuestionTest {
    @get:Rule
    val rule = createComposeRule()

    private val words = PairingWords(
        title = "", intro = "", find = "Find", wait = "Wait", join = "", myCode = "", theirCode = "", looking = "", opening = "", connecting = "",
        switching = "", waiting = "", copied = "", needCode = "", matchTitle = "Do they match?", matchMessage = "", matchMessageFound = "",
        matchYes = "They match", matchNo = "They do not", finishing = "", refusing = "", stillLooking = "", stillWaiting = "", several = "",
        older = "", copyCode = "", heading = "", introSentence = "",
    )

    private fun asking(number: UInt, matching: String?) = PairingView(
        name = "", theirs = "", mine = null, running = true, waiting = false, finding = true, words = matching?.let { listOf(it) }, number = number,
        problem = null, goingOn = null, mineLine = null, matching = matching, status = "", question = matching,
    )

    private var pairing by mutableStateOf(asking(1u, null))
    private val answered = mutableListOf<Pair<UInt, Boolean>>()

    @Before
    fun open() = rule.setContent {
        androidx.wear.compose.material3.MaterialTheme { PairingQuestion(words, pairing) { number, matched -> answered += number to matched } }
    }

    private fun shows(number: UInt, matching: String?) {
        rule.runOnIdle { pairing = asking(number, matching) }
        rule.waitForIdle()
    }

    @Test
    fun anAnswerIsToTheQuestionItWasPressedOnThoughTheSameWordsAreAskedAboutAgain() {
        shows(3u, "red tin owl")
        rule.onNodeWithContentDescription(words.matchYes).performClick()
        rule.waitForIdle()
        shows(4u, "red tin owl")
        rule.onNodeWithContentDescription(words.matchNo).performClick()
        rule.waitForIdle()
        assertEquals(listOf(3u to true, 4u to false), answered)
    }

    @Test
    fun theQuestionClosesAnsweringNothingOnceTheOtherDeviceSaidNo() {
        shows(3u, "red tin owl")
        rule.onNodeWithText("red tin owl").assertIsDisplayed()
        shows(3u, null)
        rule.onNodeWithText("red tin owl").assertDoesNotExist()
        assertEquals(emptyList<Pair<UInt, Boolean>>(), answered)
    }

    @Test
    fun goingBackFromTheQuestionAnswersNothingAndLeavesItAsked() {
        shows(3u, "red tin owl")
        // Of the dialog's own window, which on a busy device may have no focus yet, nor in the ten
        // seconds Espresso waits for it.
        val dialog = onView(isRoot()).inRoot(isDialog())
        rule.waitUntil(60_000) { runCatching { dialog.check(matches(isDisplayed())) }.isSuccess }
        dialog.perform(pressBack())
        rule.waitForIdle()
        rule.onNodeWithText("red tin owl").assertIsDisplayed()
        rule.onNodeWithContentDescription(words.matchYes).performClick()
        rule.waitForIdle()
        assertEquals(listOf(3u to true), answered)
    }
}
