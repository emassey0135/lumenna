package dev.emassey0135.lumenna

import android.content.ComponentName
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Bundle
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.Place
import java.io.File
import java.util.UUID
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The screens following the app where it goes itself (`ViewModel.went`) and what it opens there,
 * and keeping what is open and half typed as the window turns or is resized.
 */
@OptIn(androidx.compose.ui.test.ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class FollowTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var directory: File
    private lateinit var core: Core
    private val launched = MutableStateFlow<Pair<Long, String>?>(null)
    private val width = mutableStateOf(400.dp)

    @Before
    fun open() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        directory = File(context.cacheDir, "test-${UUID.randomUUID()}")
        core = Core(directory)
        rule.registerIdlingResource(stillApp(core))
        Clock.update(context)
        rule.setContent {
            BoxWithConstraints {
                DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(DpSize(width.value, maxHeight))) {
                    LumennaTheme { LumennaApp(core, launched) }
                }
            }
        }
    }

    @After
    fun close() {
        directory.deleteRecursively()
    }

    private fun seed(operation: (dev.emassey0135.lumenna.app.Device) -> Unit) {
        operation(core.device)
        rule.runOnIdle { core.changed() }
        rule.waitForIdle()
    }

    private fun launch(id: String) {
        rule.runOnIdle { launched.value = (launched.value?.first ?: 0L) + 1 to id }
        rule.waitForIdle()
    }

    private fun tab(name: String) {
        rule.onNode(hasText(name) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).performClick()
        rule.waitForIdle()
    }

    private fun row(title: String, substring: Boolean = false): SemanticsNodeInteraction = rule.onNode(
        SemanticsMatcher("row titled $title") { node ->
            node.config.getOrNull(RowTitle)?.let { if (substring) title in it else it == title } == true
        },
    )

    private fun act(title: String, action: String, substring: Boolean = false) {
        row(title, substring).performCustomAccessibilityActionWithLabel(action)
        rule.waitForIdle()
    }

    private fun field(label: String) = rule.onNode(hasSetTextAction() and hasText(label))

    private fun resize(to: Int) {
        rule.runOnIdle { width.value = to.dp }
        rule.waitForIdle()
    }

    @Test
    fun energyTodayStaysAskedOnTheDayItOpens() {
        tab("Tasks")
        launch("energy-today")
        val asking = rule.runOnIdle { core.app.view.value?.asking }
        assertNotNull("the check-in is still asked", asking)
        val question = asking!!.question as dev.emassey0135.lumenna.app.Question.Choose
        rule.onNode(hasText(question.title)).assertExists()
        rule.runOnIdle { assertEquals(Place.Today, core.app.view.value?.place) }
    }

    @Test
    fun whatShouldIWorkOnLaunchedStaysAsked() {
        seed { it.addTask("call the bank") }
        tab("Tasks")
        launch("what-now")
        rule.runOnIdle { assertNotNull(core.app.view.value?.asking) }
    }

    @Test
    fun aRowsEditDetailsOpensTheTasksDetails() {
        seed { it.addTask("call the bank") }
        tab("Tasks")
        act("call the bank", "Edit details")
        field("Title").assertExists()
        rule.runOnIdle { assertNull("its question is closed", core.app.view.value?.asking) }
    }

    @Test
    fun aSearchResultsTaskOpensOverThePlaceThatListsIt() {
        seed { it.addTask("call the bank") }
        launch("task:${core.device.listTasks("").rows.single().id}")
        field("Title").assertExists()
    }

    @Test
    fun aCommandToTheTasksOpensTheListAndNotTheFirstTask() {
        seed { it.addTask("call the bank") }
        rule.runOnIdle { core.app.send(dev.emassey0135.lumenna.app.ShellEvent.Key("go-tasks")) }
        rule.waitForIdle()
        row("call the bank").assertIsFocused()
        field("Title").assertDoesNotExist()
    }

    @Test
    fun theFirstTaskAddedToAnEmptyPlaceTakesFocus() {
        seed { it.addProject("Home", null) }
        // One empty place, then another, neither with a row to land on.
        tab("Tasks")
        tab("Browse")
        row("Projects").performClick()
        rule.waitForIdle()
        row("Home").performClick()
        rule.waitForIdle()
        rule.runOnIdle { core.app.send(dev.emassey0135.lumenna.app.ShellEvent.QuickAdd("call the bank #Home")) }
        rule.waitForIdle()
        row("call the bank").assertIsFocused()
    }

    @Test
    fun aHalfTypedTaskStaysAsThePhoneTurnsToAWideWindowAndBack() {
        launch("new-task")
        field("Task").performTextInput("call the ba")
        rule.waitForIdle()
        resize(1000)
        field("Task").assertExists()
        rule.onNode(hasSetTextAction() and hasText("call the ba", substring = true)).assertExists()
        resize(400)
        rule.onNode(hasSetTextAction() and hasText("call the ba", substring = true)).assertExists()
        rule.runOnIdle { assertEquals("call the ba", core.app.view.value?.line?.text?.trim()) }
    }

    @Test
    fun aBlockHalfWrittenStaysAsThePhoneTurns() {
        tab("Today")
        rule.runOnIdle { core.app.send(dev.emassey0135.lumenna.app.ShellEvent.Key("new-block")) }
        rule.waitForIdle()
        field("Title").performTextInput("Deep work")
        rule.waitForIdle()
        resize(1000)
        rule.onNode(hasSetTextAction() and hasText("Deep work")).assertExists()
        rule.runOnIdle { assertEquals("Deep work", core.app.view.value?.blockForm?.values?.title) }
    }

    @Test
    fun aPlaceOpenedFromBrowseIsTheSidebarsWhenTheWindowIsWide() {
        tab("Browse")
        row("Trash").performClick()
        rule.waitForIdle()
        resize(1000)
        rule.onNode(isHeading() and hasText("Trash")).assertExists()
        resize(400)
        rule.onNode(isHeading() and hasText("Trash")).assertExists()
    }

    @Test
    fun turningThePhoneMakesNoNewActivity() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val handled = context.packageManager.getActivityInfo(ComponentName(context, MainActivity::class.java), 0).configChanges
        val turned = ActivityInfo.CONFIG_ORIENTATION or ActivityInfo.CONFIG_SCREEN_SIZE or ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE or
            ActivityInfo.CONFIG_SCREEN_LAYOUT or ActivityInfo.CONFIG_UI_MODE or ActivityInfo.CONFIG_KEYBOARD or ActivityInfo.CONFIG_FONT_SCALE
        assertEquals(turned, handled and turned)
    }

    @Test
    fun anActivityMadeAgainDoesNotAnswerItsLastIntentAgain() {
        val intent = Intent(Launching.ACTION).putExtra(Launching.ID, "energy-today")
        assertEquals(intent, Launching.unanswered(intent, null))
        assertNull("closed and made again", Launching.unanswered(intent, Bundle()))
        assertNull("from Recents", Launching.unanswered(Intent(intent).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY), null))
    }
}
