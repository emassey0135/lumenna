package dev.emassey0135.lumenna.orbit

import android.graphics.Color
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import dev.emassey0135.lumenna.Files
import dev.emassey0135.lumenna.Launching
import dev.emassey0135.orbit.files.FilePicker
import dev.emassey0135.orbit.files.FileRequest
import dev.emassey0135.orbit.files.PickKind
import dev.emassey0135.orbit.files.PickedFile
import androidx.lifecycle.lifecycleScope
import dev.emassey0135.lumenna.Choosing
import dev.emassey0135.lumenna.CoreHolder
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.Front
import dev.emassey0135.lumenna.Reminders
import dev.emassey0135.lumenna.app.SaveFile
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.ThisDevice
import dev.emassey0135.lumenna.appWords
import dev.emassey0135.lumenna.thisDevice
import dev.emassey0135.orbit.session.OrbitSession
import kotlinx.coroutines.launch

/**
 * The one activity: a text view showing the current line, for a sighted helper, while Orbit's
 * screen reader voices the screens described to it and the keypad comes in through the SDK's
 * [OrbitSession]. Everything the person does goes to the app ([Ui]).
 */
class OrbitActivity : ComponentActivity() {
    private lateinit var session: OrbitSession
    private lateinit var view: TextView
    private var ui: Ui? = null
    private var front: Front? = null
    private var core: Core? = null

    // What is being chosen in Orbit's File Manager, and the folder the last one was in: both in the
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

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        choosing = Choosing.from(state)
        folder = state?.getString(FOLDER)
        thisDevice = ThisDevice.DEVICE
        // Debug builds take keys over adb too (the SDK's `DebugKeys`): `am broadcast -a <DEBUG_KEY>
        // --es name DOWN --ei action 0 --ez long false --ez phone false`.
        session = OrbitSession(this, appWords.metadata.name, debugKeys = DEBUG_KEY)
        if (session.takesDebugKeys) BuildConfigDebug.on = true
        view = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.BLACK)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 26f)
            setPadding(32, 32, 32, 32)
        }
        setContentView(view)
        val core = (application as CoreHolder).core.getOrNull()
        if (core == null) {
            view.text = appWords.storeNotOpen
            session.created()
            return
        }
        this.core = core
        val app = core.app
        val ui = Ui(app, core, session, view, ::finish)
        ui.chooseFile = { extensions -> pick(Choosing(Choosing.What.IMPORT, extensions = extensions)) }
        ui.chooseFolder = { key, current -> chooseFolder(key, current) }
        ui.reminderAccess = { Reminders.access(this).copy(background = !dev.emassey0135.orbit.Background.restricted(this)) }
        ui.allowNotifications = {
            startActivity(android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, packageName))
        }
        ui.allowBackground = { dev.emassey0135.orbit.Background.openSettings(this) }
        ui.returnToPrevious = { dev.emassey0135.orbit.Foreground.returnToPrevious(this) }
        this.ui = ui
        front = Front(this, core, "android").also { it.created() }
        app.send(ShellEvent.PairingAs(appWords.thisDevice, true))
        session.created()
        ui.push(HomeScreen())
        // Held back in the background, no reminder goes off: asked once, over Home.
        if (dev.emassey0135.orbit.Background.restricted(this) && Reminders.shouldAskHeldBack(this, HELD_BACKGROUND)) {
            Reminders.askedHeldBack(this, HELD_BACKGROUND)
            ui.push(HeldBackScreen())
        }
        openedFrom(Launching.unanswered(intent, state))
        app.described = ui::turned
        lifecycleScope.launch { core.announcements.collect { ui.announce(it) } }
        lifecycleScope.launch { app.files.collect { saveFile(it) } }
        lifecycleScope.launch { app.openings.collect { dev.emassey0135.lumenna.Outside.open(this@OrbitActivity, core, it) } }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        choosing?.into(outState)
        outState.putString(FOLDER, folder)
    }

    private var resumedOnce = false

    override fun onResume() {
        super.onResume()
        // Back in front: what came due meanwhile is offered on Home. The first time, Home looks itself.
        if (resumedOnce) ui?.lookBack()
        resumedOnce = true
        Clock.update(this)
        front?.resumed()
        session.resumed()
    }

    override fun onPause() {
        session.paused()
        front?.paused()
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        session.windowFocus(hasFocus)
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openedFrom(intent)
    }

    /**
     * Opened from a reminder's notification: its task, its block's day, or a replan; from the running
     * timer's, or another way in: the core's launch, which the screens follow; or brought to
     * the front by a reminder going off, which is said as its dialog. The ring is taken out of the
     * intent once heard, so the activity made again keeps no ringing of the past.
     */
    private fun openedFrom(intent: android.content.Intent?) {
        Reminders.opened(this, intent)?.reminded?.let { ui?.reminded(it) }
        Launching.id(intent)?.let { id -> core?.let { core -> ui?.let { dev.emassey0135.lumenna.Opened.launch(this, core, id, it::send) } } }
        dev.emassey0135.lumenna.Ringing.of(intent)?.let { ringing ->
            dev.emassey0135.lumenna.Ringing.heard(intent)
            // Come to the front over another app for it: back to that app once it is dealt with.
            val fromBackground = dev.emassey0135.orbit.Foreground.openedFromBackground(intent)
            dev.emassey0135.orbit.Foreground.heard(intent)
            ui?.ring(ringing, fromBackground)
        }
    }

    override fun onDestroy() {
        core?.app?.described = null
        session.destroyed()
        super.onDestroy()
    }

    @Deprecated("Orbit's keys are the keypad's; the back key arrives there")
    override fun onBackPressed() {
        ui?.back() ?: super.onBackPressed()
    }

    private companion object {
        const val DEBUG_KEY = "dev.emassey0135.lumenna.orbit.DEBUG_KEY"

        /** What [Reminders.shouldAskHeldBack] asks about here: background use. */
        const val HELD_BACKGROUND = "background"

        /** What [folder] is kept as in the saved state. */
        const val FOLDER = "folder"

        // Where it is kept that the person was sent to allow all-files access once.
        const val FILES = "files"
        const val ASKED_ACCESS = "asked-all-files-access"
    }

    // ---- files ----------------------------------------------------------------------------
    //
    // Chosen in Orbit's own File Manager (the SDK's `FilePicker`), which the keypad works and which
    // reads itself: Android's own picker is one Orbit's screen reader clicks through by itself. The
    // File Manager grants the file it answers with, for reading and for writing it in place.

    /** Asks the File Manager for [asked]; refused where it cannot be asked. */
    private fun pick(asked: Choosing) {
        choosing = asked
        val request = when (asked.what) {
            Choosing.What.SAVE -> FileRequest(PickKind.SAVE_FILE, suggestedName = Files.stagedName(this, asked.of), startIn = folder)
            Choosing.What.IMPORT -> FileRequest(PickKind.OPEN_FILE, extensions = asked.extensions, startIn = folder)
            Choosing.What.FOLDER -> FileRequest(PickKind.OPEN_FOLDER, startIn = asked.current.ifEmpty { folder })
        }
        if (runCatching { FilePicker.launch(request) { picker.launch(it) } }.getOrDefault(false)) return
        choosing = null
        if (asked.what == Choosing.What.SAVE) Files.unstage(this, asked.of)
        ui?.refuse()
    }

    /** [file], chosen for [asked]. */
    private fun chosen(asked: Choosing, file: PickedFile) {
        val context = applicationContext
        val core = core ?: return
        when (asked.what) {
            // By its path the core writes it whole or not at all, which only all-files access allows
            // beside any file; without it, through what the File Manager granted, for this file alone.
            Choosing.What.SAVE -> Files.saveStaged(context, core, asked.of) { bytes ->
                if (android.os.Environment.isExternalStorageManager()) dev.emassey0135.lumenna.app.saveFile(file.path, bytes)
                else file.openOutput(context).use { it.write(bytes) }
            }
            Choosing.What.IMPORT -> Files.import(core, file.name) { file.openInput(context).use { it.readBytes() } }
            Choosing.What.FOLDER -> core.app.send(ShellEvent.Settings(SettingsEvent.Set(asked.of, file.path)))
        }
    }

    /** Each file the app makes is saved where the person chooses, written off the main thread. */
    private suspend fun saveFile(file: SaveFile) {
        val core = core ?: return
        Files.stage(this, core, file)?.let { withFileAccess(Choosing(Choosing.What.SAVE, it)) }
    }

    /** A folder setting set to the folder chosen, starting where it is now. */
    private fun chooseFolder(key: String, current: String) = withFileAccess(Choosing(Choosing.What.FOLDER, key, current))

    // Back from Android's all-files access screen, whatever was chosen there: on with the pick.
    private val access = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { choosing?.let(::pick) }

    /**
     * Asks the File Manager for [asked], where the core is to write by its path, first sending the
     * person to allow all-files access if they never were, as the BrailleSense app does. A folder's
     * backups Android lets an app without it write only in folders such as Documents and Download,
     * and an exported file it cannot write whole or not at all. A file to read needs none, the File
     * Manager granting it.
     */
    private fun withFileAccess(asked: Choosing) {
        val sent = getSharedPreferences(FILES, MODE_PRIVATE)
        if (android.os.Environment.isExternalStorageManager() || sent.getBoolean(ASKED_ACCESS, false)) return pick(asked)
        choosing = asked
        sent.edit().putBoolean(ASKED_ACCESS, true).apply()
        val shown = runCatching {
            access.launch(android.content.Intent(android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, android.net.Uri.parse("package:$packageName")))
        }.isSuccess
        if (!shown) pick(asked)
    }
}
