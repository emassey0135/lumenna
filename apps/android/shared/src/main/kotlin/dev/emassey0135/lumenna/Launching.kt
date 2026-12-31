package dev.emassey0135.lumenna

import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * Opening an app on one of the core's launch shortcuts (`launch_shortcuts()`): the phone's icon
 * shortcuts, its Quick Settings tile and widgets, the watch's tile and complications. The app is
 * sent the shortcut's `id` as `ShellEvent.Launch` and does it.
 */
object Launching {
    /** Opens the app on a launch shortcut, its `id` in [ID]. */
    const val ACTION = "dev.emassey0135.lumenna.LAUNCH"

    /** The launch shortcut's `id`. */
    const val ID = "dev.emassey0135.lumenna.launch"

    /** Today's `id`, which a glance opens when tapped. */
    const val TODAY = "today"

    /** The intent that opens [activity] on the launch shortcut [id]. */
    fun intent(context: Context, activity: Class<out Activity>, id: String): Intent = intent(ComponentName(context, activity), id)

    /** The same, of the activity called [app]. */
    fun intent(app: ComponentName, id: String): Intent = Intent(ACTION)
        .setComponent(app)
        .putExtra(ID, id)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)

    /**
     * The intent that brings the app to the front as it is, a window of it already there: without `SINGLE_TOP`
     * Android may put another over that one.
     */
    fun app(context: Context): Intent? =
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)

    /**
     * The launch shortcut an intent asks for, if it asks for one: by its extra, whatever the
     * action, since a tile's launch names no action of its own.
     */
    fun id(intent: Intent?): String? = intent?.getStringExtra(ID)

    /**
     * What an activity was opened with ([intent]), the first time it is created with it. One the
     * system makes again after closing it ([saved]) or opens again from Recents still carries the
     * last intent, already answered: a launch shortcut done again, a reminder's button pressed again.
     */
    fun unanswered(intent: Intent?, saved: android.os.Bundle?): Intent? =
        intent?.takeIf { saved == null && it.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 }
}
