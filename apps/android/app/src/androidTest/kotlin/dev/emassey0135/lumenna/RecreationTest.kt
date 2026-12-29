package dev.emassey0135.lumenna

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.LocalSaveableStateRegistry
import androidx.compose.runtime.saveable.SaveableStateRegistry
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityOptionsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.Answer
import dev.emassey0135.lumenna.app.ExportFormat
import dev.emassey0135.lumenna.app.Question
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * What the screens keep as Android closes them and makes them again, with what they saved: the
 * activity recreated while the app runs on, or the whole app closed behind a file picker.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class RecreationTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var directory: File
    private var core by mutableStateOf<Core?>(null)
    private val app get() = core!!.app

    /** The phone's width, its places as tabs, whatever the device's screen. */
    private var width by mutableStateOf(400.dp)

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
            core?.let { core ->
                CompositionLocalProvider(LocalSaveableStateRegistry provides saved, LocalActivityResultRegistryOwner provides system) {
                    BoxWithConstraints {
                        DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(DpSize(width, maxHeight))) {
                            LumennaTheme { LumennaApp(core) }
                        }
                    }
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

    private val field get() = rule.onNode(hasSetTextAction() and hasText("next monday", substring = true))

    private fun askForADay() {
        rule.runOnIdle { app.send(ShellEvent.Key("go-to-day")) }
        rule.waitForIdle()
    }

    @Test
    fun anUnfinishedAnswerAndItsSelectionSurviveRecreation() {
        askForADay()
        val label = app.view.value!!.asking!!.question.let { (it as dev.emassey0135.lumenna.app.Question.Text).label }
        rule.onNode(hasSetTextAction() and hasText(label)).performTextInput("next monday")
        field.performTextInputSelection(androidx.compose.ui.text.TextRange(0, 4))
        recreate()
        field.performTextInput("this")
        rule.onNode(hasSetTextAction() and hasText("this monday")).assertExists()
    }

    @Test
    fun aRefusedAnswerSurvivesRecreation() {
        askForADay()
        val question = app.view.value!!.asking!!.question as dev.emassey0135.lumenna.app.Question.Text
        rule.onNode(hasSetTextAction() and hasText(question.label)).performTextInput("next mondayish")
        rule.onNodeWithText(question.yes).performClick()
        rule.waitForIdle()
        assertTrue("refused", app.view.value!!.asking?.refusal != null)
        recreate()
        rule.onNode(hasSetTextAction() and hasText("next mondayish")).assertExists()
    }

    private fun export() {
        rule.runOnIdle { app.send(ShellEvent.Settings(SettingsEvent.Export(ExportFormat.JSON))) }
        rule.waitForIdle()
    }

    /** Answers the last screen asked for with [file], as Android's picker does. */
    private fun choose(file: File) = rule.runOnIdle {
        system.dispatchResult(system.asked.last().first, Activity.RESULT_OK, Intent().setData(Uri.fromFile(file)))
        Unit
    }

    private fun assertExported(file: File) {
        rule.waitUntil(5_000) { file.exists() && file.readText().trimEnd().endsWith("}") }
        assertTrue(file.readText(), "call the bank" in file.readText())
    }

    @Test
    fun anExportWhoseScreensAreClosedBehindThePickerIsWrittenWhereItWasChosen() {
        core!!.device.addTask("call the bank")
        export()
        rule.waitUntil(5_000) { system.asked.isNotEmpty() }
        val file = File(directory, "chosen.json")
        recreate { choose(file) }
        assertExported(file)
    }

    @Test
    fun anExportWhoseAppIsClosedBehindThePickerIsWrittenWhereItWasChosen() {
        core!!.device.addTask("call the bank")
        export()
        rule.waitUntil(5_000) { system.asked.isNotEmpty() }
        val file = File(directory, "chosen.json")
        // Another process, on the same store: nothing the app held is there.
        recreate(Core(directory)) { choose(file) }
        assertExported(file)
    }

    /** A braille device's activity, closed behind its File Manager, says in its state what was being chosen. */
    @Test
    fun whatAFileManagerWasAskedForIsKeptInAnActivitysState() {
        for (asked in listOf(
            Choosing(Choosing.What.SAVE, "kept"),
            Choosing(Choosing.What.IMPORT, extensions = listOf("json", "ics")),
            Choosing(Choosing.What.FOLDER, "backup-folder", "/storage/emulated/0/Documents"),
        )) assertEquals(asked, Choosing.from(android.os.Bundle().apply(asked::into)))
        assertEquals(null, Choosing.from(android.os.Bundle()))
    }

    @Test
    fun anExportMadeWhileTheScreensAreClosedIsAskedForOnceTheyAreBack() {
        val running = core!!
        recreate {
            rule.runOnIdle { running.app.send(ShellEvent.Settings(SettingsEvent.Export(ExportFormat.JSON))) }
            rule.waitUntil(5_000) { running.still }
        }
        rule.waitUntil(5_000) { system.asked.isNotEmpty() }
        assertEquals(1, system.asked.size)
    }

    private fun row(title: String) = rule.onNode(SemanticsMatcher("row titled $title") { it.config.getOrNull(RowTitle) == title })

    private fun open(title: String) {
        row(title).performClick()
        rule.waitForIdle()
    }

    private fun tab(name: String) {
        rule.onNode(hasText(name) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).performClick()
        rule.waitForIdle()
    }

    private fun back() {
        rule.onNode(hasContentDescription("Back")).performClick()
        rule.waitForIdle()
    }

    private fun heading(title: String) = rule.onNode(hasText(title) and isHeading())

    /** The Garden's task's details, over the Garden, over the projects, in Browse. */
    private fun openWeeding() {
        core!!.device.addProject("Garden", null)
        core!!.device.addTask("weed #Garden")
        rule.runOnIdle { core!!.changed() }
        tab("Browse")
        open("Projects")
        open("Garden")
        open("weed")
        rule.onNode(hasSetTextAction() and hasText("weed")).assertExists()
    }

    private fun elsewhere(project: String, key: String, answer: (Question) -> Answer) = rule.elsewhere(directory, project, key, answer)

    @Test
    fun theScreensOpenAreOpenAgainOnceTheAppWasClosed() {
        openWeeding()
        recreate(Core(directory))
        rule.onNode(hasSetTextAction() and hasText("weed")).assertExists()
        back()
        heading("Garden").assertExists()
        row("weed").assertExists()
        back()
        heading("Projects").assertExists()
        back()
        heading("Browse").assertExists()
    }

    /** Beside the places, on a wide screen: the project opened there, and its task beside its list. */
    @Test
    fun aWideScreensPlaceAndTaskAreOpenAgainOnceTheAppWasClosed() {
        width = 1300.dp
        core!!.device.addProject("Garden", null)
        core!!.device.addTask("weed #Garden")
        rule.runOnIdle { core!!.changed() }
        open("Garden")
        open("weed")
        recreate(Core(directory))
        rule.onNode(hasSetTextAction() and hasText("weed")).assertExists()
        row("weed").assertExists()
        heading("Garden").assertExists()
    }

    @Test
    fun theScreensOpenAreOpenAgainAsTheActivityIsMadeAgain() {
        openWeeding()
        recreate()
        rule.onNode(hasSetTextAction() and hasText("weed")).assertExists()
        back()
        row("weed").assertExists()
    }

    @Test
    fun aProjectRenamedWhileTheAppWasClosedIsOpenUnderItsNewName() {
        openWeeding()
        recreate(Core(directory)) { elsewhere("Garden", "rename") { Answer.Text("Allotment") } }
        back()
        heading("Allotment").assertExists()
        row("weed").assertExists()
    }

    @Test
    fun aScreenWhoseProjectWasDeletedWhileTheAppWasClosedIsNotOpenedNorWhatWasOverIt() {
        openWeeding()
        recreate(Core(directory)) { elsewhere("Garden", "delete", ::confirming) }
        heading("Projects").assertExists()
        row("Garden").assertDoesNotExist()
    }

    @Test
    fun aScreenWhoseProjectWasDeletedWhileOnlyTheScreensWereClosedIsNotOpened() {
        openWeeding()
        recreate { elsewhere("Garden", "delete", ::confirming) }
        heading("Projects").assertExists()
        back()
        heading("Browse").assertExists()
    }

    @Test
    fun aSettingsPageIsOpenAgainOnceTheAppWasClosed() {
        tab("Settings")
        open("Planning")
        rule.waitForIdle()
        heading("Planning").assertExists()
        recreate(Core(directory))
        heading("Planning").assertExists()
        back()
        heading("Settings").assertExists()
    }

    @Test
    fun quickAddLeftOpenIsNotOpenedAgainOnceTheAppWasClosed() {
        tab("Tasks")
        rule.onNode(hasContentDescription("New task")).performClick()
        rule.waitForIdle()
        assertTrue(app.view.value!!.line != null)
        recreate(Core(directory))
        heading("Tasks").assertExists()
        assertEquals(null, app.view.value!!.line)
    }

    /** The app's filter goes with it, so the field does not show one that is not applied. */
    @Test
    fun aFilterTypedIsNotShownOnceTheAppThatAppliedItWasClosed() {
        core!!.device.addTask("weed")
        core!!.device.addTask("mow")
        rule.runOnIdle { core!!.changed() }
        tab("Tasks")
        rule.onNode(hasSetTextAction()).performTextInput("search weed")
        rule.waitForIdle()
        row("mow").assertDoesNotExist()
        recreate(Core(directory))
        row("mow").assertExists()
        rule.waitUntil(5_000) { rule.onAllNodes(hasSetTextAction() and hasText("search weed")).fetchSemanticsNodes().isEmpty() }
    }

    /** The day shown is not kept: a day reopened days later would be taken for today. */
    @Test
    fun theDayReopensOnToday() {
        rule.runOnIdle { app.send(ShellEvent.Key("next-day")) }
        rule.waitForIdle()
        val today = java.time.LocalDate.now().toString()
        assertTrue(app.view.value!!.day!!.date != today)
        recreate(Core(directory))
        assertEquals(today, app.view.value!!.day!!.date)
    }
}
