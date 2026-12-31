package dev.emassey0135.lumenna

import android.Manifest
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import dev.emassey0135.lumenna.app.AutomationGiven
import dev.emassey0135.lumenna.app.Device
import dev.emassey0135.lumenna.app.HookAbilities
import dev.emassey0135.lumenna.app.HookApp
import dev.emassey0135.lumenna.app.HookHands
import dev.emassey0135.lumenna.app.HookPrograms
import dev.emassey0135.lumenna.app.LumennaError
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.launch

/**
 * This device's hooks, on the phone, the Orbits and the BrailleSense (not a watch). What each waits for
 * and does, and whether it is still to be done, are the core's (`lookForHooks`); Android lets no app
 * stay running for them, so it is woken to look: after a change to the store, after a background
 * sync, and by an alarm at the next moment of the clock one waits for.
 *
 * What only Android can do for one is here ([HookHands]): a notification, and a message to an app the
 * person chose, whichever automates their phone.
 */
class Hooks(private val context: Context) : HookHands {
    /** Set by the store these are for ([Core]). */
    internal var core: Core? = null

    override fun abilities() = HookAbilities(runs = true, programs = HookPrograms.NONE, shortcuts = false, apps = true)

    /**
     * The apps a message can go to: all the launcher lists but this one. Those that answer plug-ins of
     * Locale's kind, as Tasker and MacroDroid do, are taken to be the ones that automate.
     */
    override fun apps(): List<HookApp> {
        val manager = context.packageManager
        val automating = manager.queryBroadcastReceivers(Intent(PLUGIN_HOST), 0).mapTo(mutableSetOf()) { it.activityInfo.packageName }
        return manager.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
            .filter { it.activityInfo.packageName != context.packageName }
            .distinctBy { it.activityInfo.packageName }
            .map { app ->
                val name = app.activityInfo.packageName
                HookApp(name, names.getOrPut(name) { app.loadLabel(manager).toString() }, name in automating)
            }
    }

    /** What each app is called, read out of it the first time alone. */
    private val names = ConcurrentHashMap<String, String>()

    override fun changed() {
        core?.let { core -> work.execute { look(context, core) } }
    }

    override fun notify(text: String): String? {
        // From Android 13 the person is asked, once, as for a reminder: where they are here to say.
        if (core?.isInFront == true && Reminders.shouldAsk(context)) {
            Reminders.asked(context)
            Asking.wait(context, Manifest.permission.POST_NOTIFICATIONS)
        }
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, appWords.hooks.channel, NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = appWords.hooks.channelDescription
            },
        )
        val shown = manager.areNotificationsEnabled() && manager.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE
        if (!shown) return appWords.hooks.notificationsOff
        val open = Launching.app(context)
        val notification = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(dev.emassey0135.lumenna.shared.R.drawable.ic_reminder)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setTicker(text)
            .setAutoCancel(true)
            .apply { open?.let { setContentIntent(PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE)) } }
            .build()
        // One of its own each time: two that say the same are two things that happened.
        return try {
            manager.notify("hook ${System.currentTimeMillis()} ${count.incrementAndGet()}", 1, notification)
            null
        } catch (_: SecurityException) {
            // Refused after the check.
            appWords.hooks.notificationsOff
        }
    }

    /** An intent to the one app chosen, called what it listens for, with what happened as its extras. */
    override fun message(`package`: String, message: String, told: List<AutomationGiven>): String? {
        try {
            context.packageManager.getPackageInfo(`package`, 0)
        } catch (_: PackageManager.NameNotFoundException) {
            return appWords.hooks.appGone
        }
        val intent = Intent(message).setPackage(`package`).addFlags(Intent.FLAG_RECEIVER_FOREGROUND)
        told.forEach { intent.putExtra(it.name, it.text) }
        context.sendBroadcast(intent)
        return null
    }

    // Never asked of a device that runs no programs and has no Shortcuts.
    override fun script(line: List<String>, input: String): String? = null

    override fun shortcut(name: String, input: String): String? = null

    companion object {
        /** The notification channel, which the person can change in the system's settings. */
        const val CHANNEL = "hooks"

        /** The alarm at the next moment a hook waits for. */
        const val LOOK = "dev.emassey0135.lumenna.hooks.LOOK"

        /** What a plug-in asks an app that runs plug-ins with, by the convention Locale began. */
        private const val PLUGIN_HOST = "com.twofortyfouram.locale.intent.action.REQUEST_QUERY"

        private val count = AtomicInteger()

        /** Where hooks are run: never the main thread, nor reminders', which one slow to answer would hold up. */
        private val work = Executors.newSingleThreadExecutor { Thread(it, "lumenna-hooks") }

        /** Looks now, and a moment after the last of each run of changes to the store. */
        @OptIn(FlowPreview::class)
        fun follow(context: Context, core: Core) {
            if (core.hooks == null) return
            val app = context.applicationContext
            CoroutineScope(SupervisorJob() + Dispatchers.Main).launch {
                core.changes.debounce(1_000).collect { work.execute { look(app, core) } }
            }
        }

        /** Looks on hooks' own thread, then calls [done]: a broadcast is held open until then. */
        internal fun lookAsync(context: Context, done: () -> Unit) {
            val app = context.applicationContext
            work.execute {
                try {
                    (app as? CoreHolder)?.core?.getOrNull()?.let { look(app, it) }
                } finally {
                    done()
                }
            }
        }

        /** Runs the hooks for what has happened; what one did to the store, everything following it is told. */
        fun look(context: Context, core: Core) {
            if (core.hooks == null) return
            val before = runCatching { core.device.heads() }.getOrNull()
            look(context, core.device)
            if (runCatching { core.device.heads() }.getOrNull() != before) core.changed()
        }

        @Synchronized
        private fun look(context: Context, device: Device) {
            val next = try {
                device.lookForHooks()
            } catch (_: LumennaError) {
                // The store could not say; the next change or start tries again.
                return
            }
            val manager = context.getSystemService(AlarmManager::class.java)
            val alarm = PendingIntent.getBroadcast(
                context, 0, Intent(context, ReminderReceiver::class.java).setAction(LOOK),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            if (next == null) return manager.cancel(alarm)
            // Allowed while idle, as a reminder's: a hook that silences the phone is for the moment itself.
            if (Reminders.exactAllowed(context)) {
                try {
                    return manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next, alarm)
                } catch (_: SecurityException) {
                    // Taken back between the check and the call: inexact, below.
                }
            }
            manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next, alarm)
        }
    }
}
