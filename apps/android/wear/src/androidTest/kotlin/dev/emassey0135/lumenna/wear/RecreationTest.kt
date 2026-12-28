package dev.emassey0135.lumenna.wear

import android.app.Activity
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.LocalSaveableStateRegistry
import androidx.compose.runtime.saveable.SaveableStateRegistry
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.core.app.ActivityOptionsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.app.Answer
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * What the watch keeps as Wear OS closes its screens behind the system's input screen and makes
 * them again, with what they saved: the activity alone, or the whole app.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class RecreationTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var directory: File
    private var core by mutableStateOf<Core?>(null)
    private val app get() = core!!.app

    /** The system's back, which a swipe does too. */
    private var back: OnBackPressedDispatcher? = null

    /** What the screens saved, given to the next made. */
    private var saved by mutableStateOf(SaveableStateRegistry(null) { true })

    /** The system's screens: what was asked of them, answered by the test. */
    private val system = object : ActivityResultRegistry(), ActivityResultRegistryOwner {
        val asked = mutableListOf<Pair<Int, Any?>>()
        override val activityResultRegistry: ActivityResultRegistry get() = this
        override fun <I, O> onLaunch(requestCode: Int, contract: ActivityResultContract<I, O>, input: I, options: ActivityOptionsCompat?) {
            asked += requestCode to input
        }
    }

    @Before
    fun open() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        directory = File(context.cacheDir, "test-${UUID.randomUUID()}")
        core = Core(directory)
        rule.registerIdlingResource(object : androidx.compose.ui.test.IdlingResource {
            override val isIdleNow: Boolean get() = core?.still != false
        })
        Clock.update(context)
        rule.setContent {
            back = LocalOnBackPressedDispatcherOwner.current!!.onBackPressedDispatcher
            core?.let { core ->
                CompositionLocalProvider(LocalSaveableStateRegistry provides saved, LocalActivityResultRegistryOwner provides system) {
                    androidx.wear.compose.material3.MaterialTheme { WearApp(core) }
                }
            }
        }
        rule.waitForIdle()
    }

    @After
    fun close() {
        directory.deleteRecursively()
    }

    /** The screens closed, [meanwhile] done, then made again as they were saved, over [made]. */
    private fun recreate(made: Core = core!!, meanwhile: () -> Unit = {}) {
        val kept = rule.runOnIdle { saved.performSave().also { core = null } }
        rule.waitForIdle()
        meanwhile()
        rule.runOnIdle {
            saved = SaveableStateRegistry(kept) { true }
            core = made
        }
        rule.waitForIdle()
    }

    /** The system's input screen answered with [text], as the person says or types it; null, backed out of. */
    private fun answer(text: String?) = rule.runOnIdle {
        val said = Intent()
        if (text != null) RemoteInput.addResultsToIntent(arrayOf(RemoteInput.Builder("lumenna-text").build()), said, Bundle().apply { putCharSequence("lumenna-text", text) })
        system.dispatchResult(system.asked.last().first, if (text == null) Activity.RESULT_CANCELED else Activity.RESULT_OK, said)
        Unit
    }

    /** What is on screen with [text], scrolled to first, pressed. */
    private fun press(text: String, substring: Boolean = false) {
        val matcher = hasText(text, substring = substring) and hasClickAction()
        runCatching { rule.onNode(hasScrollToNodeAction()).performScrollToNode(matcher) }
        rule.onAllNodes(matcher).onFirst().performClick()
        rule.waitForIdle()
    }

    @Test
    fun aQuestionsAnswerOutlivesTheScreensClosedBehindTheInputScreen() {
        press("New label")
        val asked = system.asked.size
        assertEquals(1, asked)
        recreate { answer("calls") }
        rule.waitUntil(5_000) { app.still && core!!.device.listLabels().rows.any { it.title == "calls" } }
        assertEquals("asked once", asked, system.asked.size)
    }

    @Test
    fun aQuestionBackedOutOfWhileTheScreensWereClosedIsGivenUp() {
        press("New label")
        recreate { answer(null) }
        rule.waitUntil(5_000) { app.still && app.view.value?.asking == null }
        assertEquals("not asked again", 1, system.asked.size)
    }

    @Test
    fun aTaskSaidWhileTheScreensWereClosedIsInTheLine() {
        press("New task")
        rule.waitUntil(5_000) { system.asked.isNotEmpty() }
        recreate { answer("call the bank tomorrow") }
        rule.waitUntil(5_000) { app.view.value?.line?.text == "call the bank tomorrow" }
        press("Add")
        rule.waitUntil(5_000) { app.still && core!!.device.listTasks("").rows.any { it.title == "call the bank" } }
        assertEquals("asked once", 1, system.asked.size)
        press("New task")
        rule.waitUntil(5_000) { system.asked.size == 2 }
    }

    /** Another process on the same store: the task's form, with what was said in it. */
    /** The code is too short to be one, so that it is refused and nothing looks on a network. */
    @Test
    fun aPairingCodeGivenWhileTheScreensWereClosedIsJoinedWith() {
        press("Settings")
        press("Devices and sync", substring = true)
        press(app.view.value!!.devices!!.words.theirCode)
        recreate { answer("bcdf") }
        rule.waitUntil(5_000) { app.view.value?.devices?.pairing?.problem != null }
        assertEquals("bcdf", app.view.value!!.devices!!.pairing!!.theirs)
        assertHeading("Devices and sync")
        // Kept where it was refused, to be given again.
        assertShown("bcdf", substring = true)
    }

    @Test
    fun aTasksFieldSaidWhileTheAppWasClosedIsInItsForm() {
        core!!.device.addTask("call the bank")
        rule.runOnIdle { core!!.changed() }
        press("Tasks", substring = true)
        press("call the bank", substring = true)
        press("Title")
        recreate(Core(directory)) { answer("call the bank back") }
        rule.waitUntil(5_000) { app.still }
        press("Save")
        rule.waitUntil(5_000) { app.still && core!!.device.listTasks("").rows.any { it.title == "call the bank back" } }
    }

    /** The Garden's task's form, over the Garden. */
    private fun openWeeding() {
        core!!.device.addProject("Garden", null)
        core!!.device.addTask("weed #Garden")
        rule.runOnIdle { core!!.changed() }
        press("Garden", substring = true)
        press("weed", substring = true)
        assertForm()
    }

    private fun assertForm() = assertShown("Save")

    /** Something to press named [text], scrolled to first. */
    private fun assertShown(text: String, substring: Boolean = false) {
        val matcher = hasText(text, substring = substring) and hasClickAction()
        runCatching { rule.onNode(hasScrollToNodeAction()).performScrollToNode(matcher) }
        rule.onAllNodes(matcher).onFirst().assertExists()
    }

    private fun assertHeading(title: String) {
        runCatching { rule.onNode(hasScrollToNodeAction()).performScrollToNode(hasText(title) and isHeading()) }
        rule.onAllNodes(hasText(title) and isHeading()).onFirst().assertExists()
    }

    private fun back() {
        rule.runOnIdle { back!!.onBackPressed() }
        rule.waitForIdle()
    }

    private fun assertPlaces() = assertShown("Settings")

    @Test
    fun theScreensOpenAreOpenAgainOnceTheAppWasClosed() {
        openWeeding()
        recreate(Core(directory))
        assertForm()
        back()
        assertHeading("Garden")
        assertShown("weed", substring = true)
        back()
        assertPlaces()
    }

    @Test
    fun theScreensOpenAreOpenAgainAsTheActivityIsMadeAgain() {
        openWeeding()
        recreate()
        assertForm()
        back()
        assertShown("weed", substring = true)
    }

    @Test
    fun aProjectRenamedWhileTheAppWasClosedIsOpenUnderItsNewName() {
        openWeeding()
        recreate(Core(directory)) { rule.elsewhere(directory, "Garden", "rename") { Answer.Text("Allotment") } }
        assertForm()
        back()
        assertHeading("Allotment")
        assertShown("weed", substring = true)
    }

    @Test
    fun aScreenWhoseProjectWasDeletedWhileTheAppWasClosedIsNotOpenedNorWhatWasOverIt() {
        openWeeding()
        recreate(Core(directory)) { rule.elsewhere(directory, "Garden", "delete", ::confirming) }
        assertPlaces()
        assertEquals(0, rule.onAllNodes(hasText("Save") or hasText("Garden", substring = true)).fetchSemanticsNodes().size)
    }

    @Test
    fun aScreenWhoseProjectWasDeletedWhileOnlyTheScreensWereClosedIsNotOpened() {
        openWeeding()
        recreate { rule.elsewhere(directory, "Garden", "delete", ::confirming) }
        assertPlaces()
    }

    /** Deleted on another device while its task is open, then gone back to. */
    @Test
    fun aListLeftForATaskClosesWhereItsProjectWentMeanwhile() {
        openWeeding()
        rule.elsewhere(directory, "Garden", "delete", ::confirming)
        rule.runOnIdle { core!!.changed() }
        rule.waitForIdle()
        assertPlaces()
    }

    @Test
    fun aSettingsPageIsOpenAgainOnceTheAppWasClosed() {
        press("Settings")
        press("Planning", substring = true)
        recreate(Core(directory))
        assertHeading("Planning")
        back()
        assertHeading("Settings")
    }

    @Test
    fun quickAddLeftOpenIsNotOpenedAgainOnceTheAppWasClosed() {
        press("New task")
        recreate(Core(directory))
        assertPlaces()
        assertEquals(null, app.view.value?.line)
        assertEquals("not asked again", 1, system.asked.size)
    }
}
