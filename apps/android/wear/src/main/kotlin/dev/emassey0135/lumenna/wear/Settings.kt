package dev.emassey0135.lumenna.wear

import dev.emassey0135.lumenna.offers
import dev.emassey0135.lumenna.pairing
import dev.emassey0135.lumenna.takesCode
import dev.emassey0135.lumenna.appWords
import dev.emassey0135.lumenna.on
import dev.emassey0135.lumenna.SettingsPages
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.Side
import dev.emassey0135.lumenna.name
import dev.emassey0135.lumenna.deviceName
import dev.emassey0135.lumenna.rowActions
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.SettingView
import dev.emassey0135.lumenna.app.SettingKind
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.PairingWords
import dev.emassey0135.lumenna.app.DevicesEvent
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.collectAsState
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.ButtonDefaults
import androidx.wear.compose.material3.MaterialTheme
import androidx.wear.compose.material3.SwitchButton
import androidx.wear.compose.material3.Text
import dev.emassey0135.lumenna.Clock
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.commandTitle
import androidx.wear.compose.foundation.lazy.ScalingLazyListScope
import androidx.wear.compose.material3.RadioButton

/** Settings, as the phone groups them: what syncs, the devices, backups. */
@Composable
fun SettingsScreen(core: Core, navigator: Navigator) {
    // Asks the app for its settings, whose view lists the pages this watch has something on.
    appSettings(core)
    val view by core.app.view.collectAsState()
    WearList {
        item { Heading(commandTitle("settings")) }
        // The core's pages, as many as this watch has something on: no Export and Import, since
        // it said it saves and picks no file (`Abilities`), and About, since it has none of its own.
        view?.settings?.pages.orEmpty().forEach { page ->
            item {
                Button(
                    onClick = {
                        navigator.open(
                            when (page.id) {
                                "devices" -> Screen.Devices
                                "reminders" -> Screen.ReminderSettings
                                else -> Screen.SettingsPage(page.id)
                            },
                        )
                    },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(page.title) },
                    secondaryLabel = { Text(page.description) },
                )
            }
        }
    }
}

/** The app's settings, open while a page showing them is. */
@Composable
fun appSettings(core: Core): List<SettingView> {
    val app = core.app
    val view by app.view.collectAsState()
    LaunchedEffect(Unit) { app.send(ShellEvent.Settings(SettingsEvent.Open)) }
    return view?.settings?.settings.orEmpty()
}

/**
 * One of the core's pages of settings (Planning, Backups, General, About), as the phone shows it:
 * each setting's name, options and what it does are the core's; applying it is the app's.
 * Backups' Back Up Now is into this watch's backups, beside the others; restoring one is the
 * phone's, which can pick a file.
 */
@Composable
fun SettingsPageScreen(core: Core, id: String) {
    val page = SettingsPages.of(id)
    val all = appSettings(core)
    val view by core.app.view.collectAsState()
    WearList {
        item { Heading(page?.title.orEmpty()) }
        all.on(page).filter { it.setting.kind != SettingKind.FOLDER }.forEach { setting(core, it) }
        page?.buttons.orEmpty().filter { it.id == "back-up" }.forEach { button ->
            item { Button(onClick = { core.backUpNow() }, modifier = Modifier.fillMaxWidth(), label = { Text(button.title) }) }
        }
        // What the page has to read (About's name, version, website…), the core's words, a line each.
        page?.lines.orEmpty().forEach { line -> item { Text(line, modifier = Modifier.fillMaxWidth()) } }
        page?.caption?.takeIf { it.isNotEmpty() }?.let { item { Text(it) } }
        if (id != "backups") return@WearList
        // What is done to the store as a whole, the core's (Erase everything deleted), beside the
        // backups it takes with it: a watch is a peer, its store whole. The app asks its question.
        view?.settings?.offered.orEmpty().forEach { action ->
            item {
                Button(
                    onClick = { core.app.send(ShellEvent.ActOn(ActingOn.Settings, action)) },
                    modifier = Modifier.fillMaxWidth(),
                    colors = if (action.destructive) {
                        ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.errorContainer, contentColor = MaterialTheme.colorScheme.onErrorContainer)
                    } else {
                        ButtonDefaults.buttonColors()
                    },
                    label = { Text(action.name) },
                )
            }
        }
        // What they take, the core's words, as every app says it.
        view?.settings?.offeredCaption?.takeIf { it.isNotEmpty() }?.let { caption -> item { Text(caption) } }
    }
}

/**
 * The paired devices, the app's, how syncing with each last went, Sync Now, and pairing
 * another — a Wear OS watch is a peer of its own. Each device's actions are the app's.
 */
@Composable
fun DevicesScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    val context = LocalContext.current
    val entry = LocalTextEntry.current
    val pair = { event: PairEvent -> app.send(ShellEvent.Devices(DevicesEvent.Pair(event))) }
    LaunchedEffect(Unit) {
        // What pairing's sentences call this watch, which finds others on its network.
        app.send(ShellEvent.PairingAs(appWords.thisDevice, true))
        app.send(ShellEvent.Devices(DevicesEvent.Show))
        // Not over one begun with a code given while the screens were closed ([deliver]).
        if (entry?.answeredAlready(PAIRING_CODE) != true) pair(PairEvent.Open(deviceName(context)))
    }
    // Leaving the screen gives up, wherever on it the person was.
    DisposableEffect(Unit) { onDispose { pair(PairEvent.Cancel) } }
    val devices = view?.devices
    devices?.let { PairingQuestion(it.words, it.pairing) { number, matched -> pair(PairEvent.Answer(number, matched)) } }
    val lines by app.lines.collectAsState()
    WearList {
        item { Heading(SettingsPages.of("devices")?.title.orEmpty()) }
        devices?.status?.takeIf { it.isNotEmpty() }?.let { item { Text(it) } }
        val syncing = SettingsPages.of("devices")?.buttons?.firstOrNull { it.id == "sync-now" }?.title ?: commandTitle("sync-now")
        item { Button(onClick = { app.syncNow() }, modifier = Modifier.fillMaxWidth(), label = { Text(syncing) }) }
        devices?.list?.devices.orEmpty().forEachIndexed { index, device ->
            item {
                // The core's: Rename, and Unpair on every row but this watch's own. Sync Now is
                // with every device at once, so it is the screen's button above.
                val actions = app.rowActions(device.nodeId, device.offered, side = Side.DEVICES)
                // How syncing with it is going, as the core words it for every app.
                val line = lines?.devices?.getOrNull(index)
                RowButton(
                    line?.title ?: device.name,
                    detail = line?.detail.orEmpty(),
                    actions = actions,
                    onLongClick = { navigator.actions(device.name, actions) },
                ) { navigator.actions(device.name, actions) }
            }
        }
        item { PairingButtons(core) }
    }
}

/** The other device's code, as the input screen answers for it. */
internal val PAIRING_CODE = AnswerTo(AnswerTo.What.CODE)

/**
 * Whether the words both devices show match, over the devices wherever the list is, once for each
 * [PairingView.number]: an answer is to the question it was pressed on, whatever is asked by then;
 * a swipe answers nothing, and neither does its closing once the app asks no more.
 */
@Composable
internal fun PairingQuestion(words: PairingWords, pairing: PairingView?, answer: (UInt, Boolean) -> Unit) {
    val number = pairing?.number ?: return
    key(number) {
        AskDialog(
            pairing.matching != null, words.matchTitle, pairing.matching, words.matchYes, words.matchNo,
            closed = {}, no = { answer(number, false) },
        ) { answer(number, true) }
    }
}

/**
 * Pairing, as the app runs it: look on this network, wait with a code, or join with one.
 * Every sentence and button is the core's (`pairingWords`), buttons in sentence case. The code
 * is asked for as a field is, by the system's input screen, and joined with once given.
 */
@Composable
private fun PairingButtons(core: Core) {
    val app = core.app
    val view by app.view.collectAsState()
    val pairing = view?.devices?.pairing
    val context = LocalContext.current
    // This screen stays open once a device is paired, which closes the app's pairing.
    val start = { events: Array<PairEvent> ->
        pairing(app.view.value?.devices?.pairing, deviceName(context), *events).forEach(app::send)
    }
    // Pairing's words come with the Devices page, in the watch's capitals.
    val words = view?.devices?.words ?: return
    androidx.compose.foundation.layout.Column {
        Heading(words.title)
        Text(view?.devices?.pairingStatus.orEmpty(), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
        pairing?.mineLine?.let { Text(it) }
        words.find?.let { find ->
            Button(onClick = { start(arrayOf(PairEvent.Find)) }, enabled = pairing.offers(finding = true), modifier = Modifier.fillMaxWidth(), label = { Text(find) })
        }
        Button(onClick = { start(arrayOf(PairEvent.Wait)) }, enabled = pairing.offers(finding = false), modifier = Modifier.fillMaxWidth(), label = { Text(words.wait) })
        if (pairing.takesCode) {
            // As it was given, where one was refused.
            TextFieldButton(words.theirCode, pairing?.theirs.orEmpty(), to = PAIRING_CODE) { code ->
                start(arrayOf(PairEvent.Code(code), PairEvent.Join))
            }
        }
    }
}

/** A time setting's example, the core's. */
private val timeExample by lazy { appWords.settings.timeExample }

/** One setting, by the control its kind asks for; applied through the app. */
internal fun ScalingLazyListScope.setting(core: Core, shown: SettingView) {
    val setting = shown.setting
    val set = { value: String -> core.app.send(ShellEvent.Settings(SettingsEvent.Set(setting.key, value))) }
    when (setting.kind) {
        SettingKind.TOGGLE -> item {
            SwitchButton(
                checked = setting.value == "true",
                onCheckedChange = { set(if (it) "true" else "false") },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(setting.title) },
            )
        }
        SettingKind.CHOICE -> {
            item { Heading(setting.title) }
            setting.options.forEach { option ->
                item {
                    RadioButton(
                        selected = setting.value == option.id,
                        onSelect = { set(option.id) },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(option.title) },
                    )
                }
            }
        }
        SettingKind.TIME, SettingKind.NUMBER, SettingKind.FOLDER, SettingKind.LINE -> {
            item {
                val said = if (setting.kind == SettingKind.TIME) Clock.time(setting.value) else setting.value
                TextFieldButton(setting.title, said, if (setting.kind == SettingKind.TIME) timeExample else "", to = AnswerTo(AnswerTo.What.SETTING, key = setting.key)) { set(it.trim()) }
            }
            // A time has the watch's own clock beside its line, named for the setting beneath, as
            // there are several.
            if (setting.kind == SettingKind.TIME) item { ChooseTime(setting.value, of = setting.title) { set(it) } }
        }
    }
    // A refused line, beside why, as the app keeps it.
    shown.problem?.let { problem -> item { Text(problem) } }
    if (setting.hint.isNotEmpty()) item { Text(setting.hint) }
}
