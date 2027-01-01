package dev.emassey0135.lumenna

import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.res.Configuration
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.DeviceConfigurationOverride
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.ForcedSize
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import dev.emassey0135.lumenna.app.DayMove
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.routeId
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** More than one window: each with a place, a question and what it says of its own, over the one app. */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class WindowsTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var directory: File
    private lateinit var first: Core
    private var second by mutableStateOf<Core?>(null)

    /** The windows asked for, which open nowhere here. */
    private val asked = mutableListOf<Intent>()

    @Before
    fun open() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        directory = File(context.cacheDir, "test-${UUID.randomUUID()}")
        first = Core(directory).window()
        rule.registerIdlingResource(stillApp(first))
        Clock.update(context)
        first.device.addProject("Garden", null)
        first.device.addTask("Weed the beds #Garden")
        rule.setContent {
            val here = LocalContext.current
            val quiet = object : ContextWrapper(here) {
                override fun startActivity(intent: Intent) {
                    asked += intent
                }
            }
            // A tablet's screen, where there is room for another window.
            val tablet = Configuration(LocalConfiguration.current).apply { smallestScreenWidthDp = 800 }
            CompositionLocalProvider(LocalContext provides quiet, LocalConfiguration provides tablet) {
                Column {
                    for ((tag, core) in listOf("first" to first, "second" to second)) {
                        if (core != null) {
                            Box(Modifier.weight(1f).fillMaxWidth().testTag(tag)) {
                                DeviceConfigurationOverride(DeviceConfigurationOverride.ForcedSize(DpSize(1000.dp, 700.dp))) {
                                    LumennaTheme { LumennaApp(core) }
                                }
                            }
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

    private fun titled(title: String) = SemanticsMatcher("row titled $title") { it.config.getOrNull(RowTitle) == title }

    private fun shown(window: String, title: String) =
        rule.onAllNodes(titled(title) and hasAnyAncestor(hasTestTag(window)), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** Opens the window last asked for, as Android would. */
    private fun openAsked(): Core {
        rule.waitUntil(5_000) { asked.isNotEmpty() }
        rule.runOnIdle { second = first.window(Windows.shows(asked.last())) }
        rule.waitForIdle()
        return second!!
    }

    @Test
    fun aPlaceOpensInAWindowOfItsOwnAndEachGoesItsOwnWay() {
        rule.onNode(titled("Garden")).performCustomAccessibilityActionWithLabel("Open in new window")
        val beside = openAsked()
        rule.waitUntil(5_000) { shown("second", "Weed the beds") }
        assertEquals("Garden", (beside.app.view.value!!.place as Place.Project).name)
        assertEquals(Place.Today, first.app.view.value!!.place)
        // A question asked in one is over it alone, and what is done in one is said there and drawn in both.
        rule.runOnIdle { first.app.send(ShellEvent.Key("go-to-day")) }
        rule.waitForIdle()
        assertNull(beside.app.view.value!!.asking)
        rule.runOnIdle { beside.app.send(ShellEvent.Key("mark-done")) }
        rule.waitUntil(5_000) { !shown("second", "Weed the beds") }
        val said = hasText("Weed the beds", substring = true)
        rule.waitUntil(5_000) { rule.onAllNodes(said and hasAnyAncestor(hasTestTag("second"))).fetchSemanticsNodes().isNotEmpty() }
        assertEquals(0, rule.onAllNodes(said and hasAnyAncestor(hasTestTag("first"))).fetchSemanticsNodes().size)
        assertFalse(first.app.view.value!!.asking == null)
    }

    @Test
    fun aNewWindowKeepsTheTaskInHandWithItsDetailsBesideIt() {
        rule.runOnIdle {
            first.device.addTask("Mow the lawn #Garden")
            first.changed()
        }
        rule.waitForIdle()
        rule.onNode(titled("Garden")).performSemanticsAction(SemanticsActions.OnClick)
        rule.waitUntil(5_000) { shown("first", "Mow the lawn") }
        val mow = first.app.view.value!!.list!!.items.first { it.row.title == "Mow the lawn" }.key
        rule.runOnIdle {
            first.app.send(ShellEvent.Focus(mow))
            first.app.send(ShellEvent.Key("new-window"))
        }
        val beside = openAsked()
        rule.waitUntil(5_000) { shown("second", "Mow the lawn") }
        assertEquals(mow, beside.app.view.value!!.focus)
        val title = hasSetTextAction() and hasText("Mow the lawn") and hasAnyAncestor(hasTestTag("second"))
        rule.waitUntil(5_000) { rule.onAllNodes(title).fetchSemanticsNodes().isNotEmpty() }
    }

    @Test
    fun aNewWindowOnAnotherDayStaysOnIt() {
        rule.runOnIdle { first.app.send(ShellEvent.Day(DayMove.NEXT)) }
        rule.waitForIdle()
        val day = first.app.view.value!!.day!!.date
        rule.runOnIdle { first.app.send(ShellEvent.Key("new-window")) }
        val beside = openAsked()
        rule.waitForIdle()
        assertEquals(day, beside.app.view.value!!.day!!.date)
    }

    @Test
    fun whetherThereIsRoomForAnotherIsTheWindowInFrontsToSay() {
        fun offered() = first.app.view.value!!.sidebar.any { entry -> entry.offered.any { it.name == "Open in new window" } }
        fun say(core: Core, windows: Boolean, inFront: Boolean) {
            rule.runOnIdle { core.app.able(files = true, ownAbout = false, links = true, windows = windows, inFront = inFront) }
            rule.waitForIdle()
        }
        val beside = rule.runOnIdle { first.window() }
        say(first, windows = true, inFront = true)
        say(beside, windows = false, inFront = false)
        assertTrue("one behind it does not say", offered())
        say(beside, windows = false, inFront = true)
        assertFalse(offered())
    }

    @Test
    fun aWindowThatClosesLeavesTheOtherAndTheFirstsScreenIsTheNextOnes() {
        rule.runOnIdle { second = first.window() }
        rule.waitForIdle()
        val beside = second!!
        assertNotSame(first, beside)
        rule.runOnIdle {
            second = null
            beside.windowClosed()
            // What a screen sends as it goes opens nothing again.
            beside.app.send(ShellEvent.Open(Place.Tasks))
        }
        rule.waitForIdle()
        assertEquals(Place.Today, first.app.view.value!!.place)
        rule.runOnIdle { first.windowClosed() }
        assertSame(first, rule.runOnIdle { first.window() })
    }

    @Test
    fun aWindowAndroidMakesAgainHasItsScreenBackAndAnotherTakingTheFirstsStartsWithNothingOpen() {
        val beside = rule.runOnIdle { first.window() }
        rule.runOnIdle { beside.app.send(ShellEvent.Key("go-to-day")) }
        rule.waitUntil(5_000) { beside.app.view.value?.asking != null }
        // Turned, or its size changed: closed to be made again.
        rule.runOnIdle { beside.windowClosed(again = true) }
        val again = rule.runOnIdle { first.window(again = beside.window) }
        assertSame(beside, again)
        assertFalse("its question is open still", again.app.view.value!!.asking == null)
        rule.runOnIdle { first.app.send(ShellEvent.Key("go-to-day")) }
        rule.waitUntil(5_000) { first.app.view.value?.asking != null }
        rule.runOnIdle { first.windowClosed(again = true) }
        assertNotSame("kept for the window made again", first, rule.runOnIdle { first.window() })
        assertFalse(rule.runOnIdle { first.window(again = first.window) }.app.view.value!!.asking == null)
        rule.runOnIdle { first.windowClosed() }
        assertNull("another window's question is not this one's", rule.runOnIdle { first.window() }.app.view.value!!.asking)
    }
}

/** The app's own activity, with no test's clock over its screens. */
@RunWith(AndroidJUnit4::class)
class WindowActivitiesTest {
    /** The app's own activity, twice: each a task apart, drawing a screen of its own. */
    @Test
    fun androidOpensASecondWindowOfTheApp() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context: Context = instrumentation.targetContext
        val opens = { place: Place, but: MainActivity? ->
            context.startActivity(Windows.intent(context, routeId(Route.Place(place))))
            var opened: MainActivity? = null
            val until = System.currentTimeMillis() + 20_000
            while (opened == null && System.currentTimeMillis() < until) {
                Thread.sleep(50)
                instrumentation.runOnMainSync {
                    opened = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED)
                        .filterIsInstance<MainActivity>().firstOrNull { it !== but }
                }
            }
            // Come to its place before another goes over it.
            while (opened!!.core.getOrThrow().app.view.value?.place != place && System.currentTimeMillis() < until) Thread.sleep(50)
            opened!!
        }
        val one = opens(Place.Today, null)
        val two = opens(Place.Tasks, one)
        try {
            assertFalse(one.taskId == two.taskId)
            val (first, second) = one.core.getOrThrow() to two.core.getOrThrow()
            assertNotSame(first, second)
            assertSame(first.device, second.device)
            assertEquals(Place.Tasks, second.app.view.value?.place)
            assertEquals(Place.Today, first.app.view.value?.place)
        } finally {
            instrumentation.runOnMainSync {
                one.finishAndRemoveTask()
                two.finishAndRemoveTask()
            }
        }
    }
}
