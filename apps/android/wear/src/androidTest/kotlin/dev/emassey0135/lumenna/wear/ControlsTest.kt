package dev.emassey0135.lumenna.wear

import android.app.PendingIntent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.wear.protolayout.ActionBuilders
import androidx.wear.protolayout.DeviceParametersBuilders
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.protolayout.LayoutElementBuilders.LayoutElement
import androidx.wear.protolayout.ModifiersBuilders
import androidx.wear.protolayout.material3.materialScope
import androidx.wear.watchface.complications.data.ComplicationText
import androidx.wear.watchface.complications.data.ComplicationType
import androidx.wear.watchface.complications.data.RangedValueComplicationData
import androidx.wear.watchface.complications.data.ShortTextComplicationData
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.Launching
import dev.emassey0135.lumenna.app.GlanceEntry
import dev.emassey0135.lumenna.app.GlanceTimer
import dev.emassey0135.lumenna.app.controls
import dev.emassey0135.lumenna.app.glanceEmpty
import dev.emassey0135.lumenna.app.glanceTimerLine
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** New Task on the watch, the core's control: a complication for a watch face, and the tile's button. */
@RunWith(AndroidJUnit4::class)
class ControlsTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val words = controls().first { it.id == "new-task" }.sentence

    @Test
    fun theComplicationSaysNewTaskInTheCoresWordsAndOpensQuickAdd() {
        val data = LaunchComplication.data(context, NEW_TASK, ComplicationType.SHORT_TEXT) as ShortTextComplicationData
        assertEquals(words, data.text.getTextAt(context.resources, Instant.now()).toString())
        assertEquals(words, data.contentDescription?.getTextAt(context.resources, Instant.now()).toString())
        assertNotNull("drawn with its icon", data.monochromaticImage)
    }

    @Test
    fun energyTodayHasAComplicationInTheCoresWords() {
        val data = LaunchComplication.data(context, ENERGY_TODAY, ComplicationType.SHORT_TEXT) as ShortTextComplicationData
        assertEquals(control("energy-today").sentence, data.text.getTextAt(context.resources, Instant.now()).toString())
        assertNotNull("drawn with its icon", data.monochromaticImage)
    }

    @Test
    fun theComplicationIsAnIconOrWordsAndNothingElse() {
        assertNotNull(LaunchComplication.data(context, NEW_TASK, ComplicationType.MONOCHROMATIC_IMAGE))
        assertNotNull(LaunchComplication.data(context, NEW_TASK, ComplicationType.SMALL_IMAGE))
        assertNull(LaunchComplication.data(context, NEW_TASK, ComplicationType.RANGED_VALUE))
    }

    @Test
    fun theComplicationsTapIsNotTheNowComplicationsOpeningToday() {
        // Intents differing only in their extras are one pending intent unless their codes differ.
        val today = PendingIntent.getActivity(
            context, 0, Launching.intent(context, MainActivity::class.java, Launching.TODAY),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val taps = listOf(today, LaunchComplication.tap(context, NEW_TASK), LaunchComplication.tap(context, ENERGY_TODAY))
        assertEquals(3, taps.toSet().size)
    }

    private fun ComplicationText?.at(instant: Instant) = this?.getTextAt(context.resources, instant).toString()

    /** The glance with a timer on Essay running since [since], its planned length over at [end]. */
    private fun timed(since: Instant, end: Instant?): GlanceEntry {
        Clock.update(context)
        val empty = glanceEmpty(Clock.locale)
        val timer = GlanceTimer("s", "Essay", "b", since.toString(), end?.let { 60u }, end?.toString(), "\uD83D\uDCDD")
        return empty.copy(moment = empty.moment.copy(timer = timer))
    }

    @Test
    fun theTimerComplicationCountsDownWhatIsLeftOverItsTaskAndSaysTheCoresLine() {
        val now = Instant.now()
        val entry = timed(now.minusSeconds(48 * 60), now.plusSeconds(12 * 60))
        val short = TimerComplication().data(context, entry, ComplicationType.SHORT_TEXT, now) as ShortTextComplicationData
        assertEquals(glanceTimerLine(entry, now.toString()).text, short.contentDescription.at(now))
        assertTrue(short.contentDescription.at(now), "Essay" in short.contentDescription.at(now) && "12" in short.contentDescription.at(now))
        assertTrue(short.title.at(now), short.title.at(now).endsWith("Essay"))
        assertTrue("counts down by itself", short.text.at(now) != short.text.at(now.plusSeconds(60)))
        val ranged = TimerComplication().data(context, entry, ComplicationType.RANGED_VALUE, now) as RangedValueComplicationData
        assertEquals(0.8f, ranged.value / ranged.max, 0.01f)
    }

    @Test
    fun theTimerComplicationCountsUpWithNoPlannedLengthOrOnceItIsGone() {
        val now = Instant.now()
        val since = now.minusSeconds(3 * 60)
        for (entry in listOf(timed(since, null), timed(since, now.minusSeconds(60)))) {
            val short = TimerComplication().data(context, entry, ComplicationType.SHORT_TEXT, now) as ShortTextComplicationData
            assertTrue(short.text.at(now), "3" in short.text.at(now))
            assertTrue(short.text.at(now), "4" in short.text.at(now.plusSeconds(60)))
        }
    }

    @Test
    fun theTimerComplicationSaysThatNoneRuns() {
        Clock.update(context)
        val now = Instant.now()
        val entry = glanceEmpty(Clock.locale)
        val line = glanceTimerLine(entry, now.toString()).text
        for (type in listOf(ComplicationType.SHORT_TEXT, ComplicationType.RANGED_VALUE)) {
            val said = when (val data = TimerComplication().data(context, entry, type, now)) {
                is ShortTextComplicationData -> data.text to data.contentDescription
                else -> (data as RangedValueComplicationData).text to data.contentDescription
            }
            assertEquals(line, said.first.at(now))
            assertEquals(line, said.second.at(now))
        }
    }

    @Test
    fun theTilesNewTaskButtonIsAStopOfItsOwnBeneathTheGlanceOpeningQuickAdd() {
        Clock.update(context)
        val device = DeviceParametersBuilders.DeviceParameters.Builder()
            .setScreenWidthDp(192).setScreenHeightDp(192).setScreenDensity(2f)
            .setScreenShape(DeviceParametersBuilders.SCREEN_SHAPE_ROUND)
            .setDevicePlatform(DeviceParametersBuilders.DEVICE_PLATFORM_WEAR_OS)
            .build()
        val layout = materialScope(context, device) {
            glanceLayout(glanceEmpty(Clock.locale), launching(context, Launching.TODAY), launching(context, "new-task"))
        }
        val clickables = clickables(layout)
        val opened = clickables.associate { (clickable, _) -> launched(clickable) to clickable }
        assertTrue("the glance still opens Today: ${opened.keys}", Launching.TODAY in opened.keys)
        val button = clickables.single { (clickable, _) -> launched(clickable) == "new-task" }
        assertTrue("named by the core: ${button.second}", words in button.second)
    }

    /** The launch `id` a clickable opens the app on. */
    private fun launched(clickable: ModifiersBuilders.Clickable): String? {
        val action = clickable.onClick as? ActionBuilders.LaunchAction ?: return null
        assertEquals(MainActivity::class.java.name, action.androidActivity?.className)
        return (action.androidActivity?.keyToExtraMapping?.get(Launching.ID) as? ActionBuilders.AndroidStringExtra)?.value
    }

    /** Every clickable in [element], with what TalkBack is told of it and what it holds. */
    private fun clickables(element: LayoutElement): List<Pair<ModifiersBuilders.Clickable, List<String>>> {
        val found = mutableListOf<Pair<ModifiersBuilders.Clickable, List<String>>>()
        fun walk(element: LayoutElement) {
            val (modifiers, contents) = when (element) {
                is LayoutElementBuilders.Box -> element.modifiers to element.contents
                is LayoutElementBuilders.Column -> element.modifiers to element.contents
                is LayoutElementBuilders.Row -> element.modifiers to element.contents
                is LayoutElementBuilders.Text -> element.modifiers to emptyList()
                is LayoutElementBuilders.Spacer -> element.modifiers to emptyList()
                is LayoutElementBuilders.Image -> element.modifiers to emptyList()
                else -> null to emptyList()
            }
            modifiers?.clickable?.let { found += it to descriptions(element) }
            contents.forEach(::walk)
        }
        walk(element)
        return found
    }

    /** The content descriptions in [element] and beneath it. */
    private fun descriptions(element: LayoutElement): List<String> {
        val (modifiers, contents) = when (element) {
            is LayoutElementBuilders.Box -> element.modifiers to element.contents
            is LayoutElementBuilders.Column -> element.modifiers to element.contents
            is LayoutElementBuilders.Row -> element.modifiers to element.contents
            is LayoutElementBuilders.Text -> element.modifiers to emptyList()
            else -> null to emptyList()
        }
        return listOfNotNull(modifiers?.semantics?.contentDescription?.value) + contents.flatMap(::descriptions)
    }
}
