package dev.emassey0135.lumenna

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.Looper
import dev.emassey0135.lumenna.app.Change
import dev.emassey0135.lumenna.app.Device
import dev.emassey0135.lumenna.app.LumennaError
import dev.emassey0135.lumenna.app.SyncReport
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * The open store, for the whole app.
 *
 * The screens draw the app itself ([app], the Crux app through BoltFFI); what runs without them
 * — reminders' alarms and receivers, a background round, the watch's link — asks [device], the
 * same store. This class adds only what is about running on Android: where the profile lives,
 * syncing while the app is in front, and saying what happened.
 *
 * The time zone is Android's own: with `TZ` unset, the core reads `persist.sys.timezone`, the
 * zone the app's own clock reads too, and follows a change as the person travels. Setting `TZ`
 * from here raced the core's threads reading it, and took effect no sooner.
 *
 * The app may have more than one window open (`window`): each is given a `Core` of its own, over the one
 * store and the one app, whose screen it draws and which says what is done there.
 */
class Core private constructor(
    /** Where the store lives: also what tells its notifications from another store's. */
    val directory: File,
    /** What this device says it runs, in pairing: "android", or "wearos" on a watch. */
    val platform: String,
    /** What this device's own apps hold, where it is one that has them (`DeviceData`): not a watch. */
    val apps: DeviceData?,
    /** What this device does for its hooks, where it has any: not a watch. */
    val hooks: Hooks?,
    /** The app's own, which holds what every window shares, where this is that of a window beside its first. */
    private val first: Core?,
) {
    constructor(directory: File, platform: String = "android", apps: DeviceData? = null, hooks: Hooks? = null) :
        this(directory, platform, apps, hooks, null)

    val device: Device = first?.device ?: opened()

    private fun opened(): Device {
        directory.mkdirs()
        val device = Device(directory.absolutePath)
        device.keepAccountsWith(KeystoreKey(File(directory, "accounts.key")))
        apps?.let {
            it.changed = device::appsChanged
            device.readAppsWith(it)
        }
        hooks?.let {
            it.core = this
            device.runHooksWith(it)
        }
        return device
    }

    /** What every window shares: this, where it is the app's own. */
    private val all: Core get() = first ?: this

    /**
     * The windows open beside the first, whether the first is open, and those in front: the app's own keeps
     * them. They change on the main thread, and the first two are read from any ([say]).
     */
    @Volatile
    private var beside = listOf<Core>()

    @Volatile
    private var firstOpen = false

    /** Its window is gone for Android to make again: the screen is that one's still. */
    @Volatile
    private var firstKept = false
    private val inFront = mutableSetOf<Core>()

    /** Whether a window of the app is in front, where the person can be asked something. From any thread. */
    @Volatile
    var isInFront = false
        private set

    /** What its window was opened to show, by its text (`Turn::windows`), where it was opened for something. */
    var opensOn: String? = null
        private set

    /** What a window made again asks for its screen back by ([window]), for as long as the app runs. */
    val window: String = java.util.UUID.randomUUID().toString()

    /**
     * What a window that opens draws, on the main thread: the app's first screen while no window has it, else a
     * screen of its own. [shows] is what it was opened to show, and [again] the screen it had
     * ([Core.window]) where Android made it again: the same one, with whatever was open there.
     */
    fun window(shows: String? = null, again: String? = null): Core {
        beside.firstOrNull { it.window == again }?.let { return it }
        if (firstKept && again == window) {
            firstKept = false
            return this
        }
        if (!firstOpen) {
            firstOpen = true
            opensOn = shows
            // Another window's question or line may still be open there, which are not this one's.
            if (appOpened) {
                app.startOver()
                shows?.let(app::show)
            }
            return this
        }
        return Core(directory, platform, apps, hooks, this).also {
            it.opensOn = shows
            beside += it
        }
    }

    /**
     * Its window has gone: its screen with it, but the first, which is the app's as long as it runs. Where
     * Android is to make the window [again], its screen is kept for it.
     */
    fun windowClosed(again: Boolean = false) {
        stopSyncing()
        if (first == null) {
            firstKept = again
            firstOpen = again
        } else if (!again) {
            first.beside -= this
            if (appOpened) app.close()
        }
    }

    /**
     * The app itself over this store (`AppModel`), opened on first use, on the main thread: the
     * screens draw its view and send it what the person does.
     */
    val app: AppModel by lazy { AppModel(this, platform, first?.app).also { appOpened = true } }
    private var appOpened = false

    /**
     * What a widget, tile or complication shows for the next [hours] (`Glances`): the app's
     * glance while it runs, else the device's, both worded in this device's clock.
     */
    fun glance(hours: UInt): List<dev.emassey0135.lumenna.app.GlanceEntry> =
        if (all.appOpened) all.app.glance(hours) else device.glance(hours, Clock.locale)

    /** Whether the app is still, or not yet opened: what the tests wait on. */
    val still: Boolean get() = !all.appOpened || all.app.still

    private val generation: MutableStateFlow<Long> = first?.generation ?: MutableStateFlow(0L)

    /**
     * Moves whenever the store changed, so what follows it — reminders' alarms, the widgets, the
     * search index, the watch's link — looks again. Not for every turn of the app's: a keystroke
     * or a new minute changes nothing in the store, and each look reads all of it.
     */
    val changes: StateFlow<Long> = generation.asStateFlow()

    private val spoken: kotlinx.coroutines.flow.MutableSharedFlow<String> = announcementFlow()

    /** What to say: a change's announcement, or why something failed. The app shows each. */
    val announcements: SharedFlow<String> = spoken.asSharedFlow()

    /** A write made outside the app — a receiver's, a test's — which the app takes in. From any thread. */
    fun changed() {
        moved()
        if (all.appOpened) all.app.tick()
    }

    /** The store may have moved: what follows it (reminders' alarms) looks again. From any thread. */
    fun moved() {
        generation.update { it + 1 }
    }

    private val headsThread: java.util.concurrent.ExecutorService = first?.headsThread ?: Executors.newSingleThreadExecutor { Thread(it, "lumenna-heads") }
    private val heads: Heads = first?.heads ?: Heads(read = { runCatching { device.heads() }.getOrNull() }, run = headsThread::execute, moved = ::moved)

    /**
     * The app left a turn: [changes] moves only if the store's heads did, which a write here or
     * one taken in from elsewhere moves, and a keystroke or a new minute does not.
     */
    fun turned() = heads.look()

    /**
     * Says [text], politely, after whatever is being said now, in its own window. From any thread. What is done
     * outside the screens (a notification's button) is the app's own to say, in another window once its first
     * has gone.
     */
    fun say(text: String) {
        if (text.isBlank()) return
        val shown = if (first == null && (!firstOpen || firstKept)) beside.lastOrNull() ?: this else this
        shown.spoken.tryEmit(text)
    }

    private val main = Handler(Looper.getMainLooper())
    private var held: MutableList<String>? = null

    /**
     * Holds what changes say until [release]: a list is about to put focus on a row, and the
     * announcement should follow it rather than be cut off by it, as on the iPhone. Failures
     * are never held — nothing will move focus for them.
     */
    fun hold() {
        if (held == null) held = mutableListOf()
    }

    /** Says what was held. */
    fun release() {
        val texts = held ?: return
        held = null
        texts.forEach(::say)
    }

    /** Says what a change did, now or once focus has moved. From any thread: what is held is the main thread's. */
    fun report(text: String) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            main.post { report(text) }
            return
        }
        held?.add(text) ?: say(text)
    }

    /** Says what a change did: the core's sentence, then each notice. */
    fun say(change: Change) = report(sentence(change.announcement, change.notices))

    /** Runs [operation], saying why if it fails. */
    fun <T> attempt(operation: () -> T): T? = try {
        operation()
    } catch (error: LumennaError) {
        say(error.sentence)
        null
    }

    private val syncThread: java.util.concurrent.ExecutorService = first?.syncThread ?: Executors.newSingleThreadExecutor { Thread(it, "lumenna-sync") }

    private var multicast: WifiManager.MulticastLock? = null

    /**
     * Starts keeping this device in sync, for as long as the app is in front: the app's own
     * network, told it is in front.
     *
     * Holds a multicast lock meanwhile, so local discovery hears the other devices: Android
     * drops multicast addressed to the phone unless some app holds one. It is not exclusive —
     * every app's mDNS keeps working, and the discovery socket shares port 5353 — and it is let
     * go when the app leaves the front, so it costs battery only while Lumenna is open. Pairing
     * happens only while the app is in front, so it holds the lock too.
     *
     * The app is in front while any window of it is: two can be, side by side.
     */
    fun startSyncing(context: Context) = all.windowInFront(this, context)

    private fun windowInFront(window: Core, context: Context) {
        inFront += window
        isInFront = true
        if (multicast == null) {
            val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            multicast = wifi.createMulticastLock("lumenna-sync").apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        app.inFront(true)
    }

    /** Its window left the front: with none left there, stops syncing and lets go of the endpoint and the multicast lock. */
    fun stopSyncing() = all.windowAway(this)

    private fun windowAway(window: Core) {
        inFront -= window
        if (inFront.isNotEmpty()) return
        isInFront = false
        multicast?.release()
        multicast = null
        if (appOpened) app.inFront(false)
    }

    /**
     * One round with every paired device, waiting for it: through the running service while the
     * app is in front, else on an endpoint opened for the round.
     */
    fun syncRound(): SyncReport = syncThread.submit(java.util.concurrent.Callable { device.syncNow() }).get()

    /** Takes a backup now, into this device's backups, off the main thread: says what it did, or why not. */
    fun backUpNow() {
        syncThread.execute { attempt { device.backup() }?.let { say(sentence(it.announcement, it.notices)) } }
    }

    /** Takes a backup if one is due, off the main thread. */
    fun backUpIfDue() {
        syncThread.execute {
            try {
                device.backUpIfDue()
            } catch (error: LumennaError) {
                main.post { say(dev.emassey0135.lumenna.app.backupFailed(error.sentence)) }
            }
        }
    }

    companion object {
        /**
         * Where the store lives: no-backup storage, the app's own and never copied to Google
         * by Android's backup — the store reaches another device by pairing.
         */
        fun profileDirectory(context: Context): File = File(context.noBackupFilesDir, "lumenna")
    }
}

/** The sentence the core wrote, which is already phrased to be read aloud. */
val LumennaError.sentence: String
    get() = when (this) {
        is LumennaError.Failed -> reason
        is LumennaError.SyncElsewhere -> reason
    }.replaceFirstChar { it.uppercase() }

/** An announcement, then each notice. */
fun sentence(announcement: String, notices: List<String>): String =
    dev.emassey0135.lumenna.app.saidTogether(listOf(announcement) + notices).replaceFirstChar { it.uppercase() }
