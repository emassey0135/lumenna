package dev.emassey0135.lumenna

import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.LocalActivityResultRegistryOwner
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
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.core.app.ActivityOptionsCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ExportFormat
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
                    LumennaTheme { LumennaApp(core) }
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
}
