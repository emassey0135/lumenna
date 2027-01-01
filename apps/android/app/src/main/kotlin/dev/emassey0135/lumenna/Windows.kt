package dev.emassey0135.lumenna

import android.app.Activity
import android.content.Context
import android.content.Intent
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext

/**
 * Windows of the app beside this one, each on what the app said it shows (`Turn::windows`): another
 * [MainActivity], a task apart, which draws a screen of its own (`Core.window`). Android's own way to open a
 * second window of an app does the same.
 *
 * So the activity's launch mode is the standard one, and what opens the app as it is asks for `SINGLE_TOP`
 * itself (`Launching`): declared `singleTop`, a window asked for was only the one in front told so.
 */
object Windows {
    private const val SHOWS = "dev.emassey0135.lumenna.shows"

    /** What a window was opened to show, by its text, if [intent] opened it for something. */
    fun shows(intent: Intent?): String? = intent?.getStringExtra(SHOWS)

    /** The intent that opens a window on what it [shows], beside the one in front where the screen has the room. */
    fun intent(context: Context, shows: String): Intent = Intent(context, MainActivity::class.java)
        .putExtra(SHOWS, shows)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_MULTIPLE_TASK or Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT)
}

/** From this width a screen has room for two apps side by side. */
private const val ROOM = 600

/**
 * Whether there can be another window beside this one: on a tablet, a phone unfolded, a desktop, or in a
 * phone's split screen; not on a phone with one app on its screen, where a second would only be another
 * entry of its recent apps.
 */
@Composable
fun roomForWindows(): Boolean =
    LocalConfiguration.current.smallestScreenWidthDp >= ROOM || (LocalContext.current as? Activity)?.isInMultiWindowMode == true
