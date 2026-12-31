package dev.emassey0135.lumenna

import android.app.Activity
import android.content.Context
import android.content.Intent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.routeId

/**
 * Windows of the app beside this one, each on a place of its own: another [MainActivity], a task apart, which
 * draws a screen of its own (`Core.window`). Android's own way to open a second window of an app does the same.
 *
 * So the activity's launch mode is the standard one, and what opens the app as it is asks for `SINGLE_TOP`
 * itself (`Launching`): declared `singleTop`, a window asked for was only the one in front told so.
 */
object Windows {
    private const val PLACE = "dev.emassey0135.lumenna.place"

    /** The place a window was opened to show, by its text, if [intent] opened it for one. */
    fun place(intent: Intent?): String? = intent?.getStringExtra(PLACE)

    /** The intent that opens a window on [place], beside the one in front where the screen has the room. */
    fun intent(context: Context, place: Place): Intent = Intent(context, MainActivity::class.java)
        .putExtra(PLACE, routeId(Route.Place(place)))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_MULTIPLE_TASK or Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT)
}

/** From this width a screen has room for two apps side by side. */
private const val ROOM = 600

/**
 * Opens a place in a window of its own, where there can be another beside this one: on a tablet, a phone
 * unfolded, a desktop, or in a phone's split screen; null on a phone with one app on its screen, where a
 * second would only be another entry of its recent apps.
 */
@Composable
fun rememberNewWindow(): ((Place) -> Unit)? {
    val context = LocalContext.current
    val wide = LocalConfiguration.current.smallestScreenWidthDp >= ROOM
    val beside = wide || (context as? Activity)?.isInMultiWindowMode == true
    return remember(context, beside) { if (beside) { place -> context.startActivity(Windows.intent(context, place)) } else null }
}
