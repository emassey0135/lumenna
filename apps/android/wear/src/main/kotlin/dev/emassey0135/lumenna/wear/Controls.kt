package dev.emassey0135.lumenna.wear

import android.app.PendingIntent
import android.content.Context
import android.graphics.drawable.Icon
import androidx.wear.watchface.complications.data.ComplicationData
import androidx.wear.watchface.complications.data.ComplicationType
import androidx.wear.watchface.complications.data.MonochromaticImage
import androidx.wear.watchface.complications.data.MonochromaticImageComplicationData
import androidx.wear.watchface.complications.data.PlainComplicationText
import androidx.wear.watchface.complications.data.ShortTextComplicationData
import androidx.wear.watchface.complications.data.SmallImage
import androidx.wear.watchface.complications.data.SmallImageComplicationData
import androidx.wear.watchface.complications.data.SmallImageType
import androidx.wear.watchface.complications.datasource.ComplicationRequest
import androidx.wear.watchface.complications.datasource.SuspendingComplicationDataSourceService
import dev.emassey0135.lumenna.Launching
import dev.emassey0135.lumenna.app.Control
import dev.emassey0135.lumenna.app.controls

// The core's controls on the watch (`controls()`): its launch shortcuts New Task and Energy today,
// each a complication, New Task the tile's button too. Each opens the app on its own, which the app
// does as it does from anywhere: quick add, the system's input screen straight away; Today with the
// day's energy check-in asked.

/** The core's control [id], in Android's sentence case. */
fun control(id: String): Control = controls().first { it.id == id }

/**
 * A launch shortcut of the core's ([launch]) for a watch face: an icon, alone or with the core's
 * words, named by them for TalkBack. Tapped, it opens the app there. It never changes, so it is
 * never asked for again.
 */
abstract class LaunchComplication(private val launch: String) : SuspendingComplicationDataSourceService() {
    override suspend fun onComplicationRequest(request: ComplicationRequest): ComplicationData? =
        data(this, launch, request.complicationType)

    override fun getPreviewData(type: ComplicationType): ComplicationData? = data(this, launch, type)

    companion object {
        /** The launch `id`s offered, each with its icon and a request code of its own. */
        private val offered = listOf(NEW_TASK to R.drawable.ic_new_task, ENERGY_TODAY to R.drawable.ic_energy)

        /**
         * What a tap does: opens the app on [launch]. Its own request code, for an intent differing
         * only in its extras is the same pending intent: the Now complication's (code 0) would open
         * on New Task, or this on Today.
         */
        fun tap(context: Context, launch: String): PendingIntent = PendingIntent.getActivity(
            context, 1 + offered.indexOfFirst { it.first == launch }, Launching.intent(context, MainActivity::class.java, launch),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        /** What [launch]'s shows as [type], or nothing for a type it does not offer. */
        fun data(context: Context, launch: String, type: ComplicationType): ComplicationData? {
            val said = PlainComplicationText.Builder(control(launch).sentence).build()
            val icon = Icon.createWithResource(context, offered.first { it.first == launch }.second)
            val monochrome = MonochromaticImage.Builder(icon).build()
            val tap = tap(context, launch)
            return when (type) {
                ComplicationType.SHORT_TEXT ->
                    ShortTextComplicationData.Builder(said, said).setMonochromaticImage(monochrome).setTapAction(tap).build()
                ComplicationType.MONOCHROMATIC_IMAGE ->
                    MonochromaticImageComplicationData.Builder(monochrome, said).setTapAction(tap).build()
                ComplicationType.SMALL_IMAGE ->
                    SmallImageComplicationData.Builder(SmallImage.Builder(icon, SmallImageType.ICON).build(), said).setTapAction(tap).build()
                else -> null
            }
        }
    }
}

/** New Task's launch `id`. */
const val NEW_TASK = "new-task"

/** Energy today's launch `id`. */
const val ENERGY_TODAY = "energy-today"

/** New Task for a watch face, opening quick add. */
class NewTaskComplication : LaunchComplication(NEW_TASK)

/** Energy today for a watch face, opening Today with the day's energy check-in asked. */
class EnergyTodayComplication : LaunchComplication(ENERGY_TODAY)
