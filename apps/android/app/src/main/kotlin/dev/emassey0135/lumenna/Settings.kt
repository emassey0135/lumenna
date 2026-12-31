package dev.emassey0135.lumenna

import androidx.compose.material3.HorizontalDivider
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.Icons
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.key
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.Side
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.FilePurpose
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.PairingWords
import dev.emassey0135.lumenna.app.Setting
import dev.emassey0135.lumenna.app.SettingKind
import dev.emassey0135.lumenna.app.SettingView
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.SettingsPage
import dev.emassey0135.lumenna.app.ShellEvent
import android.content.Context
import android.net.Uri
import kotlinx.coroutines.launch
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.staticCompositionLocalOf
import dev.emassey0135.lumenna.app.Choice
import dev.emassey0135.lumenna.app.keyRunsOn
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp

/**
 * Settings: a short list of pages — what syncs, what is this device's alone, and getting
 * data in and out — so backups are reached without swiping past every weekday. The settings
 * and the devices are the app's (`ViewModel.settings`, `devices`), open while their pages are.
 */
@Composable
fun SettingsScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    LaunchedEffect(Unit) { app.send(ShellEvent.Devices(DevicesEvent.Show)) }
    // Asks the app for its settings, whose view lists the pages this phone has something on.
    appSettings(core)
    val status = view?.devices?.status.orEmpty()
    // The core's pages, only those with something on them here, each with what is on it; the
    // devices' with how syncing is going.
    val items = view?.settings?.pages.orEmpty().map { page ->
        Item(page.id, page.title, if (page.id == "devices") status.ifEmpty { page.description } else page.description)
    }
    MenuScreen(
        Command.SETTINGS.title, core, navigator, items,
        open = { item ->
            navigator.push(
                when (item.key) {
                    "devices" -> Screen.Devices
                    "reminders" -> Screen.ReminderSettings
                    "backups" -> Screen.Backups
                    "export" -> Screen.Export
                    else -> Screen.SettingsPage(item.key)
                },
            )
        },
    )
}

/** The app's settings, open while a page showing them is: each as the store has it, or as typed. */
@Composable
private fun appSettings(core: Core): List<SettingView> {
    val app = core.app
    val view by app.view.collectAsState()
    LaunchedEffect(Unit) { app.send(ShellEvent.Settings(SettingsEvent.Open)) }
    return view?.settings?.settings.orEmpty()
}

/** A setting's name and its value, opening whatever changes it; what it does beneath. */
@Composable
private fun SettingRow(name: String, value: String, hint: String, change: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = change)
            .semantics(mergeDescendants = true) {}
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Text(name, style = MaterialTheme.typography.bodyLarge)
        Text(value, style = MaterialTheme.typography.bodyMedium, color = quiet())
        if (hint.isNotEmpty()) Text(hint, style = MaterialTheme.typography.bodySmall, color = quiet())
    }
}

/**
 * A choice among a few: Material's simple dialog, the current one selected, and choosing one
 * sets it and closes. As a list of plain buttons, nothing said which was set.
 */
@Composable
private fun ChooseOne(
    title: String,
    choices: List<Choice>,
    current: String,
    dismiss: () -> Unit,
    chosen: (String) -> Unit,
) {
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = {
            RadioChoices(choices, current, chosen)
        },
        confirmButton = {},
        dismissButton = { TextButton(modifier = Target, onClick = dismiss) { Text(appWords.cancel) } },
    )
}

/** A setting's value as it is said: its option's name, a time in this device's clock. */
private val Setting.said: String
    get() = when (kind) {
        SettingKind.TIME -> Clock.time(value)
        SettingKind.TOGGLE, SettingKind.CHOICE -> options.firstOrNull { it.id == value }?.title ?: value
        else -> value
    }

/**
 * One setting, by the control its kind asks for: a switch, a choice among its options, a time
 * or a number typed. Its name, options and what it does are the core's; applying it, and why a
 * line was refused, are the app's: a refused line stays in its dialog, beside why.
 */
@Composable
private fun SettingControl(core: Core, shown: SettingView, turnedOn: () -> Unit = {}) {
    val app = core.app
    val setting = shown.setting
    val set = { value: String -> app.send(ShellEvent.Settings(SettingsEvent.Set(setting.key, value))) }
    val words = remember { appWords.settings }
    var asking by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    when (setting.kind) {
        SettingKind.TOGGLE -> Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
            val on = setting.value == "true"
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .toggleable(on, role = Role.Switch) {
                        set(if (it) "true" else "false")
                        if (it) turnedOn()
                    },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(setting.title, Modifier.weight(1f))
                Switch(checked = on, onCheckedChange = null)
            }
            if (setting.hint.isNotEmpty()) Text(setting.hint, style = MaterialTheme.typography.bodySmall, color = quiet())
        }
        SettingKind.CHOICE -> {
            SettingRow(setting.title, setting.said, setting.hint) { asking = true }
            if (asking) {
                ChooseOne(setting.title, setting.options, setting.value, { asking = false }) {
                    asking = false
                    set(it)
                }
            }
        }
        SettingKind.TIME, SettingKind.NUMBER, SettingKind.FOLDER, SettingKind.LINE -> {
            SettingRow(setting.title, setting.said, setting.hint) { asking = true }
            if (asking) {
                val time = setting.kind == SettingKind.TIME
                AskText(
                    // What a time or a number takes, and the button, in the core's words.
                    setting.title, setting.title, words.set,
                    initial = setting.value,
                    example = if (time) words.timeExample else "",
                    refusal = shown.problem,
                    hint = when (setting.kind) {
                        SettingKind.TIME -> words.timeHint
                        SettingKind.NUMBER -> words.numberHint
                        else -> null
                    },
                    number = setting.kind == SettingKind.NUMBER,
                    time = time,
                    dismiss = { asking = false },
                ) { typed ->
                    set(typed.trim())
                    // Applied, the dialog closes, whatever the app reads the line as ("9am" is
                    // 09:00, and the value it had already changes nothing); refused, it stays,
                    // with the app's reason.
                    scope.launch {
                        app.settle()
                        val now = app.view.value?.settings?.settings.orEmpty().firstOrNull { it.setting.key == setting.key }
                        if (now?.problem == null) asking = false
                    }
                }
            }
        }
    }
}

/**
 * One of the core's pages of settings (Planning, Accounts), as the app has it now: its settings in its
 * order, its lines, what is done from it, then what it says of them.
 */
@Composable
fun SettingsPageScreen(core: Core, navigator: Navigator, id: String) {
    val shown = appSettings(core)
    val view by core.app.view.collectAsState()
    val page = view?.settings?.pages.orEmpty().firstOrNull { it.id == id } ?: SettingsPages.of(id)
    ScreenFrame(page?.title.orEmpty(), core, navigator) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            shown.on(page).forEach { key(it.setting.key) { SettingControl(core, it) } }
            page?.lines.orEmpty().forEach { PageLine(it) }
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { PageActions(core, page) }
            Caption(page?.caption.orEmpty())
        }
    }
}

/**
 * One of a page's lines to read (About's name, version, website…), the core's words, a line of
 * text each. One holding an address is a link, opened in the browser: the address is found by
 * where it starts, never by the words before it.
 */
@Composable
private fun PageLine(line: String) {
    val at = line.indexOf("https://")
    if (at < 0) {
        Text(line, modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp))
        return
    }
    val address = line.substring(at).substringBefore(' ')
    val uri = LocalUriHandler.current
    val text = buildAnnotatedString {
        append(line.substring(0, at))
        withStyle(SpanStyle(color = MaterialTheme.colorScheme.primary, textDecoration = TextDecoration.Underline)) { append(address) }
        append(line.substring(at + address.length))
    }
    // The whole line is what is pressed, 48dp tall: a link inside the text is its own target,
    // as small as a line of it.
    Text(
        text,
        modifier = Target
            .fillMaxWidth()
            .clickable { uri.openUri(address) }
            .padding(horizontal = 16.dp, vertical = 12.dp),
    )
}

/** What a page says under its settings, the core's words. */
@Composable
private fun Caption(text: String) {
    if (text.isEmpty()) return
    Text(text, style = MaterialTheme.typography.bodySmall, color = quiet(), modifier = Modifier.padding(16.dp))
}

/**
 * Reminders on this device: the core's setting for whether it gives them, then what Android
 * allows — notifications, and alarms at an exact time — each with the system's page that
 * grants it. When each reminder comes is set in Planning and on a task or block, and syncs.
 */
@Composable
fun ReminderSettingsScreen(core: Core, navigator: Navigator, changes: Long) {
    val context = LocalContext.current
    val page = SettingsPages.of("reminders")
    val shown = appSettings(core).on(page)
    val words = appWords.notifications
    // Read again whenever the app comes back, as from the system's settings (`changes` moves).
    val access = LocalReminderAccess.current
    val (allowed, exact, grant, background) = remember(changes) { access(context) }
    val ask = rememberNotificationAsk()
    ScreenFrame(page?.title.orEmpty(), core, navigator) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            shown.forEach { key(it.setting.key) { SettingControl(core, it, turnedOn = if (it.setting.key == "reminders") ask else ({})) } }
            if (!allowed) {
                Text(words.off, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                OutlinedButton(
                    modifier = Target.padding(horizontal = 16.dp),
                    onClick = { if (Reminders.shouldAsk(context)) ask() else context.startActivity(Reminders.notificationSettings(context)) },
                ) { Text(words.allow) }
            }
            if (!exact) {
                Text(words.late, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                grant?.let { intent ->
                    OutlinedButton(modifier = Target.padding(horizontal = 16.dp), onClick = { context.startActivity(intent) }) {
                        Text(words.allowExact)
                    }
                }
            }
            if (!background) {
                Text(words.heldBack, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                OutlinedButton(modifier = Target.padding(horizontal = 16.dp), onClick = { Reminders.openBackgroundSettings(context) }) {
                    Text(words.allowBackground)
                }
            }
            Caption(page?.caption.orEmpty())
        }
    }
}

/**
 * Backups, which are this device's alone: its own backup settings, but for where they go,
 * which on Android is the app's own storage and not a folder to choose.
 */
@Composable
fun BackupsScreen(core: Core, navigator: Navigator) {
    val page = SettingsPages.of("backups")
    val shown = appSettings(core).on(page).filter { it.setting.kind != SettingKind.FOLDER }
    val restore = LocalImport.current
    ScreenFrame(page?.title.orEmpty(), core, navigator) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            shown.forEach { key(it.setting.key) { SettingControl(core, it) } }
            page?.buttons.orEmpty().forEach { button ->
                OutlinedButton(
                    modifier = Target.padding(horizontal = 16.dp, vertical = 4.dp),
                    onClick = {
                        when (button.id) {
                            // Into this device's backups, beside the others: the app's backup is a file to keep elsewhere.
                            "back-up" -> core.backUpNow()
                            // A backup is restored as an import is, from a file chosen.
                            else -> restore()
                        }
                    },
                ) { Text(if (button.asks) "${button.title}…" else button.title) }
            }
            Caption(page?.caption.orEmpty())
        }
    }
}

/** Asks for a file to import or restore, which [FilePicking] reads in. */
val LocalImport = staticCompositionLocalOf<() -> Unit> { {} }

/**
 * Gives the file kept as [kept] to somebody else through Android's own share sheet: an event, which
 * an email or a message carries and every calendar opens. It is kept until the next day, since the app
 * chosen reads it once it likes.
 */
private fun shareFile(context: android.content.Context, core: Core, kept: String, kind: String) {
    val file = Files.stagedFile(context, kept) ?: return
    val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = android.content.Intent(android.content.Intent.ACTION_SEND)
        .setType(kind.substringBefore(';'))
        .putExtra(android.content.Intent.EXTRA_STREAM, uri)
        .putExtra(android.content.Intent.EXTRA_SUBJECT, file.nameWithoutExtension)
        .addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // Named, so that the sheet shows it, and may read it.
    send.clipData = android.content.ClipData.newUri(context.contentResolver, file.name, uri)
    context.startActivity(android.content.Intent.createChooser(send, null))
}

/**
 * Android's own file picker, for what the app makes and what is read in, so either can be in Drive
 * or anywhere else a provider offers. Asked for from the root, around every screen ([content]):
 * the system may close the app while its picker is in front, and only what is there again at once
 * is given the answer.
 */
@Composable
fun FilePicking(core: Core, content: @Composable () -> Unit) {
    val context = LocalContext.current
    // The file being saved, by the name it is kept by: the app itself may be closed meanwhile.
    var saving by rememberSaveable { mutableStateOf<String?>(null) }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        val kept = saving ?: return@rememberLauncherForActivityResult
        saving = null
        if (uri != null) Files.saveStaged(context, core, kept, uri) else Files.unstage(context, kept)
    }
    // Each file the app makes is saved where the person chooses.
    LaunchedEffect(core) {
        core.app.files.collect { file ->
            if (file.purpose == FilePurpose.PRINT && printPage(context, file)) return@collect
            val kept = Files.stage(context, core, file) ?: return@collect
            if (file.purpose == FilePurpose.SHARE) return@collect shareFile(context, core, kept, file.kind)
            saving = kept
            save.launch(file.name)
        }
    }
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) Files.import(context, core, uri)
    }
    CompositionLocalProvider(LocalImport provides { open.launch(arrayOf("*/*")) }, content = content)
}

/**
 * Getting data out and back in, through Android's own file picker, so an export can go to
 * Drive or anywhere else a provider offers. The app makes the file; the person chooses where
 * it goes. An export is the present state, nothing from the trash; importing one
 * changes what differs here to match it, restoring a backup adds what this device lacks, and
 * neither removes anything. Beneath, what the core does to the
 * store as a whole (`SettingsPage.offered`): erasing for good what was deleted, from history and
 * backups too, beside where the trash and backups are spoken of.
 */
@Composable
fun ExportScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    LaunchedEffect(Unit) { app.send(ShellEvent.Settings(SettingsEvent.Open)) }
    val import = LocalImport.current
    val page = SettingsPages.of("export")
    ScreenFrame(page?.title.orEmpty(), core, navigator) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            view?.settings?.exports.orEmpty().forEach { export ->
                OutlinedButton(modifier = Target, onClick = { app.send(ShellEvent.Settings(SettingsEvent.Export(export.format))) }) {
                    Text("${export.label}…")
                }
            }
            // The page's own buttons, the core's: Import or restore, which asks for a file.
            page?.buttons.orEmpty().forEach { button ->
                OutlinedButton(modifier = Target, onClick = import) { Text(if (button.asks) "${button.title}…" else button.title) }
            }
            page?.caption?.takeIf { it.isNotEmpty() }?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet()) }
            PageActions(core, page)
        }
    }
}

/**
 * What is done from [page], the core's (Erase everything deleted, what each account offers), a button
 * each, the app asking its question as any row's, at the root; and what it says of them.
 */
@Composable
private fun PageActions(core: Core, page: SettingsPage?) {
    page?.offered.orEmpty().forEach { action ->
        OutlinedButton(modifier = Target, onClick = { core.app.send(ShellEvent.ActOn(ActingOn.Settings, action)) }) {
            Text(action.name, color = if (action.destructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified)
        }
    }
    page?.offeredCaption?.takeIf { it.isNotEmpty() }?.let { caption ->
        Text(caption, style = MaterialTheme.typography.bodySmall, color = quiet())
    }
}

/** The paired devices, how syncing with each last went, and pairing another: the app's. */
@Composable
fun DevicesScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    LaunchedEffect(Unit) { app.send(ShellEvent.Devices(DevicesEvent.Show)) }
    val devices = view?.devices
    // The page's buttons, the core's: Pair a device in the bar, Sync now beneath the status.
    val page = SettingsPages.of("devices")
    val pair = page?.buttons?.firstOrNull { it.id == "pair" }
    val syncing = page?.buttons?.firstOrNull { it.id == "sync-now" }
    ScreenFrame(page?.title.orEmpty(), core, navigator, actions = {
        IconButton(onClick = { navigator.push(Screen.Pairing) }) { Icon(Icons.Filled.Add, contentDescription = pair?.title) }
    }) {
        Text(
            devices?.status.orEmpty(),
            style = MaterialTheme.typography.bodyMedium,
            color = quiet(),
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )
        // Syncing is with every device at once, so it is the screen's, not a row's.
        OutlinedButton(modifier = Target.padding(horizontal = 16.dp), onClick = { core.app.syncNow() }) { Text(syncing?.title ?: Command.SYNC_NOW.title) }
        val list = devices?.list
        val rows = list?.devices.orEmpty()
        val state = rememberLazyListState()
        val focus = rememberSideLanding(core, Side.DEVICES, rows.map { it.nodeId }, state)
        val lines by app.lines.collectAsState()
        if (rows.isEmpty() && list != null) {
            Text(list.empty, Modifier.padding(16.dp), color = quiet())
        }
        LazyColumn(Modifier.fillMaxSize().semantics { collectionInfo = CollectionInfo(rows.size, 1) }, state = state) {
            itemsIndexed(rows, key = { _, device -> device.nodeId }) { index, device ->
                // How syncing with it is going, as the core words it for every app.
                val line = lines?.devices?.getOrNull(index)
                val detail = line?.detail.orEmpty()
                val keys = app.rowKeys(device.nodeId, Side.DEVICES)
                ListRow(
                    title = line?.title ?: device.name,
                    detail = detail,
                    speech = detail,
                    index = index,
                    // The core's: Rename, and Unpair on every row but this device's own.
                    actions = app.rowActions(device.nodeId, device.offered, side = Side.DEVICES),
                    keys = keys,
                    // Its Enter, the core's: Rename.
                    open = { keys.key("open") },
                    openLabel = keyRunsOn("open", device.offered)?.name ?: appWords.open,
                    focus = focus.requester(device.nodeId),
                    key = device.nodeId,
                    say = core::say,
                )
                HorizontalDivider()
            }
        }
    }
}

/**
 * Pairing this phone with another of the person's devices, as the app runs it. On one network
 * both look and find each other; anywhere else, one waits with a code and the other enters it.
 * Either way both show the same three words, and nothing is paired unless the person says they
 * match on both. Every sentence and button is the core's (`pairingWords`), the buttons in sentence case.
 */
@Composable
fun PairingScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val context = LocalContext.current
    val view by app.view.collectAsState()
    val name = remember { deviceName(context) }
    var begun by rememberSaveable { mutableStateOf(false) }
    var entered by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(Unit) {
        // What pairing's sentences call this phone ("this phone"), which finds others on its network.
        app.send(ShellEvent.PairingAs(appWords.thisDevice, true))
        app.send(ShellEvent.Devices(DevicesEvent.Show))
        // Opened anew, it starts afresh, whatever is left of one given up; only laid out elsewhere,
        // it goes on with the one it has.
        if (!begun || app.view.value?.devices?.pairing == null) {
            app.send(ShellEvent.Devices(DevicesEvent.Pair(PairEvent.Open(name))))
            if (entered.isNotEmpty()) app.send(ShellEvent.Devices(DevicesEvent.Pair(PairEvent.Code(entered))))
        }
        begun = true
    }
    val pairing = view?.devices?.pairing
    var opened by remember { mutableStateOf(false) }
    // Paired, the app closes the pairing, and the screen goes back.
    LaunchedEffect(pairing == null) { if (pairing != null) opened = true else if (opened) navigator.back() }
    // Leaving the screen gives up, which ends the wait for the other device.
    val moving = LocalMoving.current
    DisposableEffect(Unit) { onDispose { if (!moving()) app.send(ShellEvent.Devices(DevicesEvent.Pair(PairEvent.Cancel))) } }
    val pair = { event: PairEvent -> app.send(ShellEvent.Devices(DevicesEvent.Pair(event))) }
    // Pairing's words come with the Devices page, in this phone's capitals.
    val words = view?.devices?.words ?: return

    ScreenFrame(words.title, core, navigator) {
        if (pairing == null) return@ScreenFrame
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Text(pairing.status, Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            words.find?.let { find -> Button(modifier = Target, onClick = { pair(PairEvent.Find) }, enabled = pairing.offers(finding = true)) { Text(find) } }
            Button(modifier = Target, onClick = { pair(PairEvent.Wait) }, enabled = pairing.offers(finding = false)) { Text(words.wait) }
            pairing.mine?.let { code ->
                // The core's line for it: "This device's code: 1234-5678".
                Text(pairing.mineLine ?: code, fontFamily = FontFamily.Monospace)
                OutlinedButton(modifier = Target, onClick = {
                    val clipboard = context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                    // Marked sensitive, so the system's copied preview and keyboard suggestions do
                    // not show it: whoever has the code can pair while it waits.
                    val clip = android.content.ClipData.newPlainText(words.myCode, code).apply {
                        description.extras = android.os.PersistableBundle().apply {
                            putBoolean(if (Build.VERSION.SDK_INT >= 33) android.content.ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE", true)
                        }
                    }
                    clipboard.setPrimaryClip(clip)
                    core.say(words.copied)
                }) { Text(words.copyCode) }
            }
            OutlinedTextField(
                value = entered,
                onValueChange = {
                    entered = it
                    pair(PairEvent.Code(it))
                },
                enabled = pairing.takesCode,
                label = { Text(words.theirCode) },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                modifier = Modifier.fillMaxWidth(),
            )
            Button(modifier = Target, onClick = { pair(PairEvent.Join) }, enabled = pairing.takesCode) { Text(words.join) }
        }
        PairingQuestion(words, pairing) { number, matched -> pair(PairEvent.Answer(number, matched)) }
    }
}

/**
 * Whether the words both devices show match, asked for as long as the app asks it, once for each
 * [PairingView.number]: an answer is to the question it was pressed on, whatever is asked by then,
 * and one closed by the app, the other device having said no or gone, answers nothing.
 */
@Composable
internal fun PairingQuestion(words: PairingWords, pairing: PairingView, answer: (UInt, Boolean) -> Unit) {
    val matching = pairing.matching ?: return
    val number = pairing.number
    key(number) {
        AlertDialog(
            onDismissRequest = {},
            title = { Text(words.matchTitle) },
            text = { Text(matching) },
            confirmButton = { TextButton(modifier = Target, onClick = { answer(number, true) }) { Text(words.matchYes) } },
            dismissButton = { TextButton(modifier = Target, onClick = { answer(number, false) }) { Text(words.matchNo) } },
        )
    }
}
