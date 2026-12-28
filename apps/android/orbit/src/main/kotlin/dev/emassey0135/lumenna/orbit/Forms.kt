package dev.emassey0135.lumenna.orbit

import dev.emassey0135.lumenna.braille.OwnButtons
import dev.emassey0135.lumenna.braille.codeGroups
import dev.emassey0135.lumenna.braille.pairingQuestion
import dev.emassey0135.lumenna.braille.reminderControls
import dev.emassey0135.lumenna.takesCode
import dev.emassey0135.lumenna.rowKeys
import dev.emassey0135.lumenna.SettingsPages
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.BlockEvent
import dev.emassey0135.lumenna.app.ControlSends
import dev.emassey0135.lumenna.app.ControlShown
import dev.emassey0135.lumenna.app.DialogShown
import dev.emassey0135.lumenna.app.Offered
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.SettingsPage
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.Side
import dev.emassey0135.lumenna.app.ViewModel
import dev.emassey0135.lumenna.app.buttonLetter
import dev.emassey0135.lumenna.app.pageLetter
import dev.emassey0135.lumenna.appWords

/**
 * The details of a task, as the core's task form (`App::task_form_on`): its fields, the lines of
 * its details, its own actions, Save and Cancel; the task's other actions a menu away. Opened from
 * a reminder's notification, where no question asks for it; a task's Edit (Enter on a task) is the
 * question's own dialog ([QuestionScreen]), the app showing the task as it asks.
 */
class DetailsScreen(private val id: String) : CoreDialog() {
    override fun shown(): DialogShown? = host.app.taskForm()?.takeIf { host.view.details?.task?.id == id }

    override val toldAsDialog: Boolean get() = false

    override val page: Boolean get() = true

    override fun resumed() {
        host.send(ShellEvent.Details(DetailsEvent.Show(id)))
    }

    override val offered: List<Offered> get() = host.view.details?.task?.offered.orEmpty()
    override val on: ActingOn get() = ActingOn.Details

    private var saving = false

    override fun stands(view: ViewModel): Boolean {
        val details = view.details ?: return true
        if (details.task.id != id) return false
        if (saving) {
            // A save refused keeps the details open with what was typed, the app's sentence said.
            if (details.dirty) saving = false else return false
        }
        return true
    }

    /** Back is Cancel, on both: what was typed is thrown away, never saved. */
    override fun beforeBack(): Boolean {
        cancelDialog()
        return true
    }

    /** Saving closes the form once the app has it; Cancel (Discard) closes it at once. */
    override fun sending(event: ShellEvent) {
        val details = (event as? ShellEvent.Details)?.field0 ?: return
        if (details is DetailsEvent.Save) saving = true
        if (details is DetailsEvent.Discard) host.later(0) { host.remove(this) }
    }

    override fun cancelDialog() {
        dialog?.cancel()
        host.remove(this)
    }
}

/** The block form, the core's while it is open: its fields, Save (or Add) and Cancel. */
class BlockFormScreen : CoreDialog() {
    override fun shown(): DialogShown? = host.screenView.dialog?.takeIf { it.id == "block" }

    override val toldAsDialog: Boolean get() = false

    override fun stands(view: ViewModel): Boolean = view.blockForm != null

    override fun leaving() {
        if (host.view.blockForm != null) host.send(ShellEvent.Block(BlockEvent.Cancel))
    }

    override fun cancelDialog() {
        dialog?.cancel()
    }
}

/** The core's settings pages. */
class SettingsScreen : AppList() {
    override val page: Boolean get() = true

    override val title: String get() = titleOf("settings")

    override fun loaded(view: ViewModel): Boolean = view.settings?.settings?.isNotEmpty() == true

    // Opened by the core (Settings on Home, its letter) or here: opened once either way.
    override fun resumed() {
        if (host.view.settings == null) host.send(ShellEvent.Settings(SettingsEvent.Open))
    }

    override fun leaving() {
        host.settingsClosed = true
        host.send(ShellEvent.Settings(SettingsEvent.Close))
    }

    // The core lists only the pages with something on them here.
    override fun rows(): List<Row> {
        val view = host.view.settings ?: return emptyList()
        return view.pages.map { page ->
                Row(page.id, page.line, {
                    host.push(if (page.devices) DevicesScreen() else PageScreen(page))
                }, letter = pageLetter(page.id))
            }
    }
}

/**
 * One of the core's settings pages (`App::settings_page_on`): each setting as its control, applied
 * as it changes, the page's caption, its buttons and the store's own actions. A page has nothing to
 * cancel: Escape leaves it.
 */
class PageScreen(private val settings: SettingsPage) : CoreDialog() {
    override val page: Boolean get() = true

    override fun shown(): DialogShown? {
        val core = host.app.settingsPage(settings.id) ?: return null
        // Coming to the front is by root here, which nothing in Android's settings allows.
        return if (settings.id == "reminders") core.copy(controls = core.controls + reminderControls(host.reminderAccess(), front = true)) else core
    }

    override val title: String get() = shown()?.title?.ifEmpty { null } ?: settings.title

    override val toldAsDialog: Boolean get() = false

    override fun cancelDialog() {
        dialog?.commit()
        host.remove(this)
    }

    override fun beforeBack(): Boolean {
        dialog?.commit()
        return false
    }

    /** What the core leaves to this app: a file to pick, a backup into the folder, pairing, a folder. */
    override fun shell(control: ControlShown) {
        when (control.key) {
            "back-up" -> host.core.backUpNow()
            "restore-backup" -> host.chooseFile(appWords.backupExtensions)
            "import" -> host.chooseFile(appWords.importableExtensions)
            "pair" -> host.push(DevicesScreen())
            OwnButtons.ALLOW_NOTIFICATIONS -> host.allowNotifications()
            OwnButtons.ALLOW_BACKGROUND -> host.allowBackground()
            // A folder setting (`backup-dir`): chosen in Orbit's File Manager, starting where it is.
            else -> (control.sends as? ControlSends.Shell)?.takeIf { control.key.startsWith("setting:") }
                ?.let { host.chooseFolder(it.field0, control.value) }
                ?: host.refuse()
        }
    }
}

/** The paired devices, how syncing goes, and pairing another. */
class DevicesScreen : AppList() {
    override val lands: Lands get() = Lands.SIDE

    override val page: Boolean get() = true

    override val title: String get() = SettingsPages.all.firstOrNull { it.devices }?.title.orEmpty()

    override fun loaded(view: ViewModel): Boolean = view.devices != null

    override fun resumed() {
        host.send(ShellEvent.Devices(DevicesEvent.Show))
    }

    override fun inHand(): String? = host.view.devicesHeld.focus

    override fun moved(row: Row) {
        if (row.on != null) host.send(ShellEvent.Hold(Side.DEVICES, row.key))
    }

    override fun rows(): List<Row> {
        val view = host.view.devices ?: return emptyList()
        val lines = host.lines?.devices.orEmpty()
        return buildList {
            view.status.takeIf { it.isNotEmpty() }?.let { add(Row("status", it)) }
            view.list?.devices?.forEachIndexed { index, device ->
                add(Row(device.nodeId, lines.getOrNull(index)?.text ?: device.name, { host.app.rowKeys(device.nodeId, Side.DEVICES).key("open") },
                    device.offered, ActingOn.Held(Side.DEVICES, device.nodeId)))
            }
            add(Row("sync", titleOf("sync-now"), { host.send(ShellEvent.Key("sync-now")) }, letter = buttonLetter("sync-now")))
            view.words.find?.let { find -> add(Row("find", find, { pair { host.pair(PairEvent.Find) } }, letter = buttonLetter("find"))) }
            add(Row("wait", view.words.wait, { pair { host.pair(PairEvent.Wait) } }, letter = buttonLetter("wait")))
            add(Row("join", view.words.join, { host.askCode { code -> pair { host.join(code) } } }))
        }
    }

    /** A pairing of its own, whatever is left of the last, begun by [start]. */
    private fun pair(start: () -> Unit) {
        host.pair(PairEvent.Open(host.deviceName))
        start()
        host.push(PairingScreen())
    }
}

private fun Ui.pair(event: PairEvent) = send(ShellEvent.Devices(DevicesEvent.Pair(event)))

/** Asks for the other device's code, and hands on what was typed, as typed, spaces and all: the core reads the code. */
private fun Ui.askCode(then: (String) -> Unit) {
    val words = view.devices?.words ?: return
    stack.askLine(words.theirCode, "", words.intro) { code ->
        if (code != null) if (code.isEmpty()) say(words.needCode) else then(code)
    }
}

/** Joins the device showing [code]. */
private fun Ui.join(code: String) {
    pair(PairEvent.Code(code))
    pair(PairEvent.Join)
}

/**
 * Pairing under way: where it stands, the code to give (Select reads it a group at a time, its
 * letters apart), and the other way to pair, gone over to. The words are asked about over it
 * ([PairingQuestionScreen]). Leaving it gives the pairing up.
 */
class PairingScreen : AppList() {
    private var began = false

    override val page: Boolean get() = true

    override val title: String get() = host.view.devices?.words?.title.orEmpty()

    override fun stands(view: ViewModel): Boolean = view.devices == null || view.devices?.pairing != null || !began

    override fun leaving() {
        if (host.view.devices?.pairing != null) host.pair(PairEvent.Cancel)
    }

    override fun rows(): List<Row> {
        val view = host.view.devices ?: return emptyList()
        val pairing = view.pairing ?: return listOf(Row("status", view.pairingStatus))
        began = true
        val words = view.words
        // Where pairing stands is the core's line.
        return buildList {
            pairing.status.takeIf { it.isNotEmpty() }?.let { add(Row("status", it)) }
            val mine = pairing.mine
            if (mine != null) add(Row("code", pairing.mineLine ?: mine, { host.stack.choose(words.myCode, codeGroups(mine)) {} }))
            // The way under way stays a row and does nothing, so that Select pressed twice on one does not go over to the other in its place.
            if (pairing.takesCode) {
                words.find?.let { find -> add(Row("find", find, { host.pair(PairEvent.Find) }, letter = buttonLetter("find"))) }
                add(Row("wait", words.wait, { host.pair(PairEvent.Wait) }, letter = buttonLetter("wait")))
                add(Row("join", words.join, { host.askCode(host::join) }))
            }
            add(Row("cancel", appWords.cancel, { host.pop() }))
        }
    }
}

/**
 * Whether the words both devices show match ([pairingQuestion]), over whatever is shown as they come
 * ([Ui]'s `follow`), the words themselves first: they are what is compared. It goes by itself once
 * the app asks no more of question [number]. Back gives the pairing up, which answers nothing.
 */
class PairingQuestionScreen(val number: UInt) : CoreDialog() {
    private val devices get() = host.view.devices?.takeIf { it.pairing?.number == number }

    override fun shown(): DialogShown? = devices?.let { pairingQuestion(it.pairing, it.words, focus = 0) }

    override fun stands(view: ViewModel): Boolean = shown() != null

    // Unanswered, that is: answered or let go, the app asks it no more.
    override fun leaving() {
        if (stands()) host.pair(PairEvent.Cancel)
    }
}
