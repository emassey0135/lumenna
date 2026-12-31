package com.extra.han.lumenna

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.KeyEvent
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.RequiresApi
import androidx.lifecycle.lifecycleScope
import com.extra.han.lumenna.ui.Host
import com.extra.han.lumenna.ui.Shell
import dev.emassey0135.braillesense.edit.SystemClipboard
import dev.emassey0135.braillesense.files.FilePicker
import dev.emassey0135.braillesense.files.FileRequest
import dev.emassey0135.braillesense.files.PickKind
import dev.emassey0135.braillesense.session.Background
import dev.emassey0135.braillesense.session.Foreground
import dev.emassey0135.braillesense.files.PickedFile
import dev.emassey0135.braillesense.session.BrailleSenseSession
import dev.emassey0135.braillesense.ui.SettingsReadings
import dev.emassey0135.lumenna.Choosing
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.Front
import dev.emassey0135.lumenna.Launching
import dev.emassey0135.lumenna.Reminders
import dev.emassey0135.lumenna.SyncWorker
import dev.emassey0135.lumenna.app.SaveFile
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.storeUnopened
import dev.emassey0135.lumenna.Reminded
import dev.emassey0135.lumenna.Files
import dev.emassey0135.lumenna.braille.HeldBack
import dev.emassey0135.lumenna.event
import dev.emassey0135.lumenna.deviceName
import kotlinx.coroutines.launch

/**
 * The one activity: the device's braille keys and QWERTY keyboard in, speech and cells out, over
 * the Crux app, through the BrailleSense SDK's session. Everything shown on the screen is for a
 * sighted helper; the person reads the cells and listens. Taking the keys and the display is what
 * `resumed`/`paused` do, as HIMS' own apps take them.
 */
class MainActivity : ComponentActivity(), Host {
    private val application get() = super.getApplication() as BrailleSenseApplication
    private val core get() = application.core

    private val device by lazy { BrailleSenseSession(this, BuildConfig.VERSION_NAME, trace = BuildConfig.DEBUG, tag = "LumennaOutput") }
    private var shell: Shell? = null
    private val main = Handler(Looper.getMainLooper())
    private lateinit var screen: TextView

    /** Coming to the front and leaving it, as far as syncing and the store are concerned. */
    private val syncing by lazy { core.getOrNull()?.let { Front(this, it, PLATFORM) } }

    // What is being chosen in the File Manager, and the folder the last one was in: both in the
    // saved state, since Android may close this activity behind it.
    private var choosing: Choosing? = null
    private var folder: String? = null
    private val picker = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val asked = choosing
        choosing = null
        val file = FilePicker.picked(result.resultCode, result.data)
        if (file == null) {
            if (asked?.what == Choosing.What.SAVE) Files.unstage(this, asked.of)
            return@registerForActivityResult
        }
        folder = file.parent
        asked?.let { chosen(it, file) }
    }

    // Android's own picker, only where the File Manager cannot be started.
    private val save = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        val kept = choosing?.of ?: return@registerForActivityResult
        choosing = null
        if (uri == null) return@registerForActivityResult Files.unstage(this, kept)
        core.getOrNull()?.let { Files.saveStaged(this, it, kept, uri) }
    }

    private val open = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) core.getOrNull()?.let { Files.import(this, it, uri) }
    }

    // Refused twice, Android asks no more, and it never asks about a channel turned off: its own page is then the place left.
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        val asksAgain = !allowed && shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
        if (!asksAgain && !Reminders.notificationsAllowed(this)) openNotificationSettings()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        choosing = Choosing.from(savedInstanceState)
        folder = savedInstanceState?.getString(FOLDER)
        screen = TextView(this).apply {
            textSize = 28f
            setPadding(32, 32, 32, 32)
        }
        setContentView(screen)
        device.onKey = { shell?.press(it) }
        device.onTaken = {
            shell?.front()
            main.post(looking)
        }
        device.onReleased = { main.removeCallbacks(looking) }
        // A box's text is read in the table it was typed in before the table can change (the G
        // chord, or Global Options while away), and written again in the new one after.
        device.beforeSettings = { shell?.settle() }
        device.onTableChanged = { shell?.retable() }
        device.onSettingsChanged = { shell?.redraw() }
        device.onMeasured = { shell?.redraw() }
        device.created()
        val opened = core.getOrElse { error ->
            device.display.say(storeUnopened(error.message.orEmpty()))
            screen.text = storeUnopened(error.message.orEmpty())
            return
        }
        Clock.update(this)
        val settings = device.settings
        val shown = Shell(
            opened, device.display, device.translator, this, SettingsReadings(settings),
            SystemClipboard(this, applicationInfo.loadLabel(packageManager)),
            messageMillis = { settings.messageMillis }, opensOnLetter = { settings.opensOnLetter }, echoSetting = { settings.echo },
        ).apply {
            reminderAccess = { Reminders.access(this@MainActivity).copy(background = !Background.restricted(this@MainActivity)) }
            ownOptions = { settings.takeUnless { it.fromDevice } }
        }
        shell = shown
        // What holds reminders back, asked once each, over Home.
        val background = Background.restricted(this) && Reminders.shouldAskHeldBack(this, HELD_BACKGROUND)
        val front = !Foreground.allowed(this) && Reminders.shouldAskHeldBack(this, HELD_FRONT)
        if (background) Reminders.askedHeldBack(this, HELD_BACKGROUND)
        if (front) Reminders.askedHeldBack(this, HELD_FRONT)
        shown.askHeldBack(HeldBack(background, front))
        syncing?.created()
        shown.drawn = { screen.text = it }
        lifecycleScope.launch { opened.announcements.collect { shown.announce(it) } }
        lifecycleScope.launch { opened.app.files.collect(::saveFile) }
        lifecycleScope.launch { opened.app.openings.collect { dev.emassey0135.lumenna.Outside.open(this@MainActivity, opened, it) } }
        handle(Launching.unanswered(intent, savedInstanceState))
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        choosing?.into(outState)
        outState.putString(FOLDER, folder)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent?) {
        val core = core.getOrNull() ?: return
        val app = core.app
        when (val reminded = Reminders.opened(this, intent)?.reminded) {
            is Reminded.Task -> shell?.openTask(reminded.id)
            is Reminded.Block -> reminded.on?.let { shell?.openDay(ShellEvent.ShowBlock(it.series, it.date)) }
            is Reminded.Replan -> shell?.openDay(reminded.event)
            // The day's energy check-in: the app's launch, which the shell follows from any page.
            is Reminded.Launch -> app.send(ShellEvent.Launch(reminded.id))
            null -> {}
        }
        Launching.id(intent)?.let { dev.emassey0135.lumenna.Opened.launch(this, core, it) }
        // Brought to the front by a reminder going off: said as its dialog once the app holds it.
        dev.emassey0135.lumenna.Ringing.of(intent)?.let { ringing ->
            dev.emassey0135.lumenna.Ringing.heard(intent)
            // Come to the front over another app for it: back to that app once it is dealt with.
            val fromBackground = Foreground.openedFromBackground(intent)
            Foreground.heard(intent)
            shell?.ring(ringing, fromBackground)
        }
    }

    override fun onResume() {
        super.onResume()
        device.resumed()
        Clock.update(this)
        syncing?.resumed()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        device.windowFocus(hasFocus)
    }

    /** What is due is looked for while in front; a reminder away from it comes as a notification. */
    private val looking = object : Runnable {
        override fun run() {
            shell?.look()
            main.postDelayed(this, 15_000)
        }
    }

    override fun onPause() {
        // First of all: whatever else leaving does, the device is the next app's.
        device.paused()
        syncing?.paused() ?: SyncWorker.syncOnLeaving(this)
        super.onPause()
    }

    override fun onDestroy() {
        shell?.gone()
        device.destroyed()
        super.onDestroy()
    }

    // AndroidX keeps its own override to itself, but what is called is `Activity`'s, which is anyone's.
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean = device.keyEvent(event) || super.dispatchKeyEvent(event)

    override fun exit() = finishAffinity()

    // ---- files: chosen in the device's own File Manager (the SDK's `FilePicker`), which reads itself
    // on the cells and in speech; Android's picker only where it cannot be started.

    /**
     * Asks the File Manager for [asked], or Android's own picker where it cannot be asked. The File
     * Manager answers with a path alone, so the first time a file is chosen without all-files
     * access, Android's screen for it comes first; the pick goes on once the person is back,
     * whatever they chose there.
     */
    private fun pick(asked: Choosing) {
        choosing = asked
        withFileAccess(::askFileManager)
    }

    private fun askFileManager() {
        val asked = choosing ?: return
        val request = when (asked.what) {
            Choosing.What.SAVE -> FileRequest(PickKind.SAVE_FILE, suggestedName = Files.stagedName(this, asked.of), startIn = folder)
            Choosing.What.IMPORT -> FileRequest(PickKind.OPEN_FILE, extensions = asked.extensions, startIn = folder)
            Choosing.What.FOLDER -> FileRequest(PickKind.OPEN_FOLDER, startIn = asked.current.ifEmpty { folder })
        }
        if (runCatching { FilePicker.launch(request) { picker.launch(it) } }.getOrDefault(false)) return
        when (asked.what) {
            Choosing.What.SAVE -> save.launch(request.suggestedName.orEmpty())
            Choosing.What.IMPORT -> {
                choosing = null
                open.launch(arrayOf("*/*"))
            }
            Choosing.What.FOLDER -> choosing = null
        }
    }

    /** [file], chosen for [asked]. */
    private fun chosen(asked: Choosing, file: PickedFile) {
        val core = core.getOrNull() ?: return
        when (asked.what) {
            // The File Manager answers with a path, which the core writes whole or not at all.
            Choosing.What.SAVE -> Files.saveStaged(this, core, asked.of) { dev.emassey0135.lumenna.app.saveFile(file.path, it) }
            Choosing.What.IMPORT -> Files.import(applicationContext, core, file.name) { file.openInput() }
            Choosing.What.FOLDER -> core.app.send(ShellEvent.Settings(SettingsEvent.Set(asked.of, file.path)))
        }
    }

    // Back from Android's all-files access screen, whatever was chosen there: on with the pick.
    private val access = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { askFileManager() }

    /** Runs [then], first sending the person to allow all-files access if they never were. */
    private fun withFileAccess(then: () -> Unit) {
        // Before Android 11 there is no such access to give: a BrailleSense 6 its owner has not updated.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return then()
        askAccess(then)
    }

    @RequiresApi(Build.VERSION_CODES.R)
    private fun askAccess(then: () -> Unit) {
        val asked = getSharedPreferences(FILES, MODE_PRIVATE)
        if (Environment.isExternalStorageManager() || asked.getBoolean(ASKED_ACCESS, false)) return then()
        asked.edit().putBoolean(ASKED_ACCESS, true).apply()
        val shown = runCatching {
            access.launch(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")))
        }.isSuccess
        if (!shown) then()
    }

    /** Each file the app makes is saved where the person chooses, written off the main thread. */
    private suspend fun saveFile(file: SaveFile) {
        val core = core.getOrNull() ?: return
        Files.stage(this, core, file)?.let { pick(Choosing(Choosing.What.SAVE, it)) }
    }

    override fun importFile(extensions: List<String>) = pick(Choosing(Choosing.What.IMPORT, extensions = extensions))

    override fun chooseFolder(key: String, current: String) = pick(Choosing(Choosing.What.FOLDER, key, current))

    override fun requestNotifications() {
        if (Build.VERSION.SDK_INT >= 33) {
            permission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            openNotificationSettings()
        }
    }

    override fun allowExact() {
        Reminders.access(this).grantExact?.let(::startActivity)
    }

    private fun openNotificationSettings() {
        startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
    }

    override fun deviceName(): String = deviceName(this)

    override fun comesToFront(): Boolean = Foreground.allowed(this)

    override fun returnToPrevious() = Foreground.returnToPrevious(this)

    override fun allowFront() {
        Foreground.openSettings(this)
    }

    override fun allowBackground() {
        Background.openSettings(this)
    }

    companion object {
        const val PLATFORM = "android"

        /** What [folder] is kept as in the saved state. */
        private const val FOLDER = "folder"

        // Where it is kept that the person was sent to allow all-files access once.
        private const val FILES = "files"
        private const val ASKED_ACCESS = "asked-all-files-access"

        // What [Reminders.shouldAskHeldBack] asks about here: background use, and coming to the front.
        private const val HELD_BACKGROUND = "background"
        private const val HELD_FRONT = "front"
    }
}
