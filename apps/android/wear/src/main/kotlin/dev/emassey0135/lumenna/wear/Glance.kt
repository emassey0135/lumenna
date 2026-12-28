package dev.emassey0135.lumenna.wear

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import androidx.wear.protolayout.ActionBuilders
import androidx.wear.protolayout.LayoutElementBuilders.LayoutElement
import androidx.wear.protolayout.ModifiersBuilders.Clickable
import androidx.wear.protolayout.ModifiersBuilders.SEMANTICS_ROLE_BUTTON
import androidx.wear.protolayout.TypeBuilders.StringLayoutConstraint
import androidx.wear.protolayout.expression.DynamicBuilders.DynamicInstant
import androidx.wear.protolayout.expression.DynamicBuilders.DynamicInt32
import androidx.wear.protolayout.expression.DynamicBuilders.DynamicString
import androidx.wear.protolayout.layout.column
import androidx.wear.protolayout.material3.MaterialScope
import androidx.wear.protolayout.material3.Typography
import androidx.wear.protolayout.material3.primaryLayout
import androidx.wear.protolayout.material3.text
import androidx.wear.protolayout.material3.textEdgeButton
import androidx.wear.protolayout.modifiers.LayoutModifier
import androidx.wear.protolayout.modifiers.clearSemantics
import androidx.wear.protolayout.modifiers.clickable
import androidx.wear.protolayout.modifiers.contentDescription
import androidx.wear.protolayout.modifiers.semanticsRole
import androidx.wear.protolayout.types.LayoutString
import androidx.wear.protolayout.types.layoutString
import androidx.wear.tiles.Material3TileService
import androidx.wear.tiles.RequestBuilders.TileRequest
import androidx.wear.tiles.TileBuilders.Tile
import androidx.wear.tiles.TileService
import androidx.wear.tiles.timeInterval
import androidx.wear.tiles.timeline
import androidx.wear.tiles.timelineEntry
import androidx.wear.tiles.tile
import androidx.wear.watchface.complications.data.ComplicationData
import androidx.wear.watchface.complications.data.ComplicationText
import androidx.wear.watchface.complications.data.ComplicationType
import androidx.wear.watchface.complications.data.CountDownTimeReference
import androidx.wear.watchface.complications.data.CountUpTimeReference
import androidx.wear.watchface.complications.data.NoDataComplicationData
import androidx.wear.watchface.complications.data.PlainComplicationText
import androidx.wear.watchface.complications.data.RangedValueComplicationData
import androidx.wear.watchface.complications.data.ShortTextComplicationData
import androidx.wear.watchface.complications.data.TimeDifferenceComplicationText
import androidx.wear.watchface.complications.data.TimeDifferenceStyle
import androidx.wear.watchface.complications.datasource.ComplicationDataSourceUpdateRequester
import androidx.wear.watchface.complications.datasource.ComplicationDataTimeline
import androidx.wear.watchface.complications.datasource.ComplicationRequest
import androidx.wear.watchface.complications.datasource.SuspendingTimelineComplicationDataSourceService
import androidx.wear.watchface.complications.datasource.TimeInterval
import androidx.wear.watchface.complications.datasource.TimelineEntry
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.CoreHolder
import dev.emassey0135.lumenna.Glances
import dev.emassey0135.lumenna.Launching
import dev.emassey0135.lumenna.withEmoji
import dev.emassey0135.lumenna.app.GlanceEntry
import dev.emassey0135.lumenna.app.GlanceTimer
import dev.emassey0135.lumenna.app.glanceTimerLine
import java.time.Duration
import java.time.Instant
import kotlin.time.toKotlinDuration
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

// The watch's tile and its complications for watch faces, Now and Timer, drawn from the core's glance
// (`Glances`): what it says and in its order, and nothing decided here. Each takes the glance's
// timeline whole, an entry for each moment, so the system switches between them by itself.

/**
 * The glance from now, read off the main thread; none when the store would not open. One that
 * cannot be worked out, or has no moment, is the core's empty day, as the phone's widgets show it.
 */
private suspend fun entries(context: Context): List<GlanceEntry> = withContext(Dispatchers.IO) {
    val core = (context.applicationContext as? CoreHolder)?.core?.getOrNull() ?: return@withContext emptyList()
    runCatching { Glances.entries(context, core) }.getOrNull()?.takeIf { it.isNotEmpty() }
        ?: listOf(dev.emassey0135.lumenna.app.glanceEmpty(Clock.locale))
}

/** When each entry stops being true: when the next starts, the last a day on. */
private fun until(entries: List<GlanceEntry>, index: Int, start: Instant): Instant =
    entries.getOrNull(index + 1)?.let(Glances::at)?.takeIf { it.isAfter(start) } ?: start.plus(Duration.ofDays(1))

/**
 * Today on a tile: what is happening now, the next block, and a running timer counted by the
 * watch itself from the core's `countingFrom`. TalkBack hears the glance's `spoken` sentence;
 * tapped, it opens the app on Today. Beneath it the core's New Task control, a button of its own
 * (`newTaskButton`), opens quick add.
 */
class LumennaTile : Material3TileService() {
    override suspend fun MaterialScope.tileResponse(requestParams: TileRequest): Tile {
        val entries = entries(this@LumennaTile)
        val open = launching(this@LumennaTile, Launching.TODAY)
        // No store: the core's sentence for it, as the watch app says it.
        if (entries.isEmpty()) {
            val unopened = dev.emassey0135.lumenna.app.storeUnopened("")
            return tile(timeline(timelineEntry(primaryLayout(mainSlot = { text(unopened.layoutString) }, onClick = open))))
        }
        val now = Instant.now()
        val layouts = entries.mapIndexed { index, entry ->
            val start = Glances.at(entry) ?: now
            val end = until(entries, index, start)
            timelineEntry(
                glanceLayout(entry, open, launching(this@LumennaTile, NEW_TASK)),
                timeInterval(Duration.between(Instant.EPOCH, start).toKotlinDuration(), Duration.between(Instant.EPOCH, end).toKotlinDuration()),
            )
        }
        return tile(timeline(*layouts.toTypedArray()))
    }

    companion object {
        /** Asks the system to draw the tile again. */
        fun refresh(context: Context) = TileService.getUpdater(context).requestUpdate(LumennaTile::class.java)
    }
}

/**
 * One entry of the tile: the glance, opening the app on Today ([open]), one TalkBack stop named by
 * its `spoken`; beneath it New Task's button ([newTask]), a stop of its own named by the core.
 */
internal fun MaterialScope.glanceLayout(entry: GlanceEntry, open: Clickable, newTask: Clickable): LayoutElement =
    primaryLayout(
        // An emoji before what it names is drawn only, as every line here is: TalkBack hears `spoken`.
        titleSlot = { text(withEmoji(entry.headlineEmoji, entry.headline.title).layoutString, modifier = LayoutModifier.clearSemantics()) },
        mainSlot = {
            val lines = buildList {
                if (entry.headline.detail.isNotEmpty()) add(entry.headline.detail)
                entry.next?.let { add(withEmoji(entry.moment.next?.emoji, it.text)) }
            }
            val parts = lines.map { text(it.layoutString, typography = Typography.BODY_MEDIUM, maxLines = 2, modifier = LayoutModifier.clearSemantics()) }.toMutableList()
            entry.moment.timer?.let { timer -> parts.add(timerText(timer)) }
            column(*parts.toTypedArray(), modifier = LayoutModifier.contentDescription(entry.spoken))
        },
        bottomSlot = { newTaskButton(newTask) },
        onClick = open,
    )

/** New Task beneath the glance, in the core's words, which TalkBack hears as a button of its own. */
internal fun MaterialScope.newTaskButton(newTask: Clickable): LayoutElement {
    val words = control(NEW_TASK).sentence
    return textEdgeButton(
        onClick = newTask,
        modifier = LayoutModifier.contentDescription(words).semanticsRole(SEMANTICS_ROLE_BUTTON),
    ) { text(words.layoutString) }
}

/**
 * What is left of a running timer's planned length, or, with none or once it is gone, the time
 * since it began: hours, minutes and seconds, counted by the watch.
 */
private fun MaterialScope.timerText(timer: GlanceTimer): LayoutElement {
    val now = Instant.now()
    val left = Glances.counting(timer)?.first?.takeIf { it.isAfter(now) }
    val from = left ?: Glances.instant(timer.countingFrom) ?: now
    val (at, today) = DynamicInstant.withSecondsPrecision(from) to DynamicInstant.platformTimeWithSecondsPrecision()
    val elapsed = if (left != null) today.durationUntil(at) else at.durationUntil(today)
    val two = DynamicInt32.IntFormatter.Builder().setMinIntegerDigits(2).build()
    val shown: DynamicString = elapsed.toIntHours().format()
        .concat(DynamicString.constant(":")).concat(elapsed.minutesPart.format(two))
        .concat(DynamicString.constant(":")).concat(elapsed.secondsPart.format(two))
    val seconds = Duration.between(from, now).abs().seconds
    val static = "%d:%02d:%02d".format(java.util.Locale.ROOT, seconds / 3600, seconds / 60 % 60, seconds % 60)
    return text(
        LayoutString(static, shown, StringLayoutConstraint.Builder("00:00:00").build()),
        typography = Typography.NUMERAL_MEDIUM,
    )
}

/** What opens the watch app on the launch shortcut [id], from the tile. */
internal fun launching(context: Context, id: String): Clickable = clickable(
    ActionBuilders.launchAction(
        ComponentName(context, MainActivity::class.java),
        mapOf(Launching.ID to ActionBuilders.stringExtra(id)),
    ),
    id,
)

/**
 * A complication of the core's glance (`watch_complications`): its timeline whole, an entry for each
 * moment, each opening the app on Today.
 */
abstract class GlanceComplication : SuspendingTimelineComplicationDataSourceService() {
    /** What [entry] shows from [from] on, as [type]. */
    internal abstract fun data(context: Context, entry: GlanceEntry, type: ComplicationType, from: Instant): ComplicationData

    override suspend fun onComplicationRequest(request: ComplicationRequest): ComplicationDataTimeline? {
        val entries = entries(this)
        if (entries.isEmpty()) return null
        val now = Instant.now()
        val data = entries.mapIndexed { index, entry ->
            val start = Glances.at(entry)?.takeIf { it.isAfter(now) } ?: now
            TimeInterval(start, until(entries, index, start)) to data(this, entry, request.complicationType, start)
        }
        return ComplicationDataTimeline(data.first().second, data.drop(1).map { (validity, shown) -> TimelineEntry(validity, shown) })
    }

    override fun getPreviewData(type: ComplicationType): ComplicationData? = null

    companion object {
        /** Asks every watch face showing one to take it again. */
        fun refresh(context: Context) = listOf(LumennaComplication::class.java, TimerComplication::class.java).forEach {
            ComplicationDataSourceUpdateRequester.create(context, ComponentName(context, it)).requestUpdateAll()
        }
    }
}

private fun plain(text: String) = PlainComplicationText.Builder(text).build()

private fun opensToday(context: Context) = PendingIntent.getActivity(
    context, 0, Launching.intent(context, MainActivity::class.java, Launching.TODAY),
    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
)

/**
 * How far from [start] to [end] the moment [from] is, as a ranged value, counted by the watch
 * itself where it can (Wear OS 4 and later).
 */
private fun passed(start: Instant, end: Instant, from: Instant, said: ComplicationText): RangedValueComplicationData.Builder {
    val length = Duration.between(start, end).seconds.toFloat().coerceAtLeast(1f)
    val gone = Duration.between(start, from).seconds.toFloat().coerceIn(0f, length)
    if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.TIRAMISU) return RangedValueComplicationData.Builder(gone, 0f, length, said)
    val passed = DynamicInstant.withSecondsPrecision(start).durationUntil(DynamicInstant.platformTimeWithSecondsPrecision()).toIntSeconds().asFloat()
    return RangedValueComplicationData.Builder(passed, gone, 0f, length, said)
}

/**
 * What is happening now, for a watch face: as short text, the glance's headline; as a ranged
 * value, how far through the block under way it is, from its start and end. Its description is the
 * glance's `spoken`.
 */
class LumennaComplication : GlanceComplication() {
    override fun data(context: Context, entry: GlanceEntry, type: ComplicationType, from: Instant): ComplicationData {
        val said = plain(entry.spoken)
        if (type == ComplicationType.RANGED_VALUE) {
            val block = entry.moment.current ?: return NoDataComplicationData()
            val start = Glances.instant(block.startsAt) ?: return NoDataComplicationData()
            val end = Glances.instant(block.endsAt) ?: return NoDataComplicationData()
            return passed(start, end, from, said).setText(plain(withEmoji(block.emoji, block.title))).setTapAction(opensToday(context)).build()
        }
        // The emoji before the headline is drawn; the description, `spoken`, never holds it.
        return ShortTextComplicationData.Builder(plain(withEmoji(entry.headlineEmoji, entry.headline.title)), said).setTapAction(opensToday(context)).build()
    }
}

/**
 * The running timer, for a watch face that keeps it in one place: what is left of its planned
 * length, else how long so far, counted by the watch, over the task it runs on; as a ranged value,
 * how much of the planned length is gone. With none running it says so. Its description is the
 * core's line (`glance_timer_line`), taken again each minute (`Glances.next`).
 */
class TimerComplication : GlanceComplication() {
    override fun data(context: Context, entry: GlanceEntry, type: ComplicationType, from: Instant): ComplicationData {
        val line = glanceTimerLine(entry, from.toString())
        val said = plain(line.text)
        val timer = entry.moment.timer
        val end = timer?.runsOutAt?.let(Glances::instant)?.takeIf { it.isAfter(from) }
        val since = timer?.countingFrom?.let(Glances::instant)
        val counted = end?.let(::CountDownTimeReference)?.let { TimeDifferenceComplicationText.Builder(TimeDifferenceStyle.STOPWATCH, it).build() }
            ?: since?.let(::CountUpTimeReference)?.let { TimeDifferenceComplicationText.Builder(TimeDifferenceStyle.STOPWATCH, it).build() }
        // The emoji before the task is drawn only, as every line here is.
        val name = plain(withEmoji(timer?.emoji, line.title))
        val title = name.takeIf { counted != null }
        if (type == ComplicationType.RANGED_VALUE) {
            val shown = if (end != null && since != null) passed(since, end, from, said) else RangedValueComplicationData.Builder(0f, 0f, 1f, said)
            return shown.setText(counted ?: name).setTitle(title).setTapAction(opensToday(context)).build()
        }
        return ShortTextComplicationData.Builder(counted ?: name, said).setTitle(title).setTapAction(opensToday(context)).build()
    }
}
