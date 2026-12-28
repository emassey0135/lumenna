package dev.emassey0135.lumenna

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.os.Build
import android.service.quicksettings.TileService

/**
 * One of the core's launch shortcuts ([launch]) in Quick Settings, one of its controls
 * (`controls()`): it opens the app there from wherever the person is, named as the core names it.
 * On a locked phone it asks for the unlock first, since the tasks and the day are behind it.
 */
abstract class LaunchTile(private val launch: String) : TileService() {
    override fun onStartListening() {
        super.onStartListening()
        val tile = qsTile ?: return
        Launches.shortcut(launch)?.let { tile.label = it.sentence }
        tile.updateTile()
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    override fun onClick() {
        val intent = Launches.intent(this, launch)
        val open = {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startActivityAndCollapse(
                    PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT),
                )
            } else {
                @Suppress("DEPRECATION")
                startActivityAndCollapse(intent)
            }
        }
        if (isLocked) unlockAndRun(open) else open()
    }
}

/** New Task in Quick Settings: the app opens on quick add. */
class NewTaskTile : LaunchTile(Launches.NEW_TASK)

/** Energy today in Quick Settings: the app opens on Today with the day's energy check-in asked. */
class EnergyTodayTile : LaunchTile(Launches.ENERGY_TODAY)
