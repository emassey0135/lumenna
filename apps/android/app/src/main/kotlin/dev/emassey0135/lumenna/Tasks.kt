package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.completeWith
import dev.emassey0135.lumenna.app.Typing
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.TextRange
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import dev.emassey0135.lumenna.app.Swatch
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.collectAsState
import dev.emassey0135.lumenna.app.Drawing
import dev.emassey0135.lumenna.app.Item
import dev.emassey0135.lumenna.app.keyRunsOn
import dev.emassey0135.lumenna.app.Line
import dev.emassey0135.lumenna.app.placeTitle
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.RowView
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.ActionKind
import dev.emassey0135.lumenna.app.Syntax


/**
 * A place's tasks, with a filter field above them: the app's list (`ViewModel.list`) while this
 * screen shows its place, which it opens as it comes to the front. Its own actions are the
 * core's, in the top bar: New task, which the app opens quick add for, the filter, which is the
 * field's, and Undo and Redo.
 *
 * The filter is the app's too, applied as it is typed and read back: how it was understood and
 * how many tasks it found. A misread filter shows wrong results silently, and wrong results are
 * invisible.
 */
@Composable
fun TaskListScreen(core: Core, navigator: Navigator, screen: Screen.Tasks) {
    val app = core.app
    val view by app.view.collectAsState()
    // This screen's place is the app's while it is in front; back on it, the place again, unless
    // it went meanwhile: the app says so, and the screen closes.
    LaunchedEffect(screen.place) {
        app.open(screen.place)
        if (app.isGone(Route.Place(screen.place))) navigator.back()
    }
    val here = view?.takeIf { it.place isPlace screen.place }
    val list = here?.list
    val worded by app.lines.collectAsState()
    val lines = worded?.takeIf { here != null }
    val trash = screen.place == Place.Trash
    FollowReminders(core, navigator)
    FollowLine(core, navigator)
    var filter by rememberSaveable(screen, stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    // The app's filter, once nothing typed is on its way: coming back to a place, the app puts
    // back the filter it was left with, and the field shows it. While typing, the field's own.
    // One kept while Android had the app closed went with the app, so it is not shown as applied.
    val query = here?.query
    LaunchedEffect(query) {
        if (query == null || query == filter.text) return@LaunchedEffect
        app.settle()
        if (app.still && query != filter.text) filter = TextFieldValue(query, TextRange(query.length))
    }

    val field = remember { FocusRequester() }
    // Where the place offers the filter (`screen_actions`), it is the field above its list.
    val shortcuts = LocalShortcuts.current
    // Collected, not a key: clearing the request would change the key, and cancel the
    // effect before the field had focus.
    LaunchedEffect(shortcuts) {
        shortcuts.filterAsked.collect { asked ->
            if (!asked) return@collect
            // The tab was only just chosen: the field takes focus once it is laid out.
            for (frame in 1..10) {
                withFrameNanos {}
                if (runCatching { field.requestFocus(FocusDirection.Enter) }.getOrDefault(false)) break
            }
            shortcuts.filterAsked.value = false
        }
    }
    Offer(Command.FILTER) { runCatching { field.requestFocus() } }
    // Where the place moves through time as the day does, its keys move it: another month, this one.
    for (command in listOf(Command.PREVIOUS_DAY, Command.NEXT_DAY, Command.GO_TO_NOW, Command.GO_TO_DAY)) {
        if (here?.screenActions?.any { it.id == command.id } == true) {
            androidx.compose.runtime.key(command) { Offer(command) { command.id?.let { app.send(ShellEvent.Key(it)) } } }
        }
    }

    // The place's own actions, the core's; the filter is this screen's field, which it focuses.
    val screenActions = ScreenButtons(here?.screenActions.orEmpty(), mapOf<String, () -> Unit>("filter" to { runCatching { field.requestFocus() } }))
    // The field is there where the core offers the filter: not in the trash, the history, the
    // days ahead, the weeks and months or the time report, whose listings take none.
    val filters = here?.screenActions?.any { it.id == "filter" } != false
    ScreenFrame(here?.title ?: placeTitle(screen.place), core, navigator, screen = screenActions) {
        if (filters) CompletingField(
            core = core,
            syntax = Syntax.FILTER,
            label = appWords.quickAdd.filter,
            example = appWords.quickAdd.filterHint,
            value = filter,
            onValueChange = {
                if (it.text != filter.text) app.send(ShellEvent.Filter(it.text))
                filter = it
            },
            onSubmit = {},
            imeAction = ImeAction.Search,
            modifier = Modifier.padding(horizontal = 16.dp),
            focus = field,
        )
        Text(
            lines?.readback.orEmpty(),
            style = MaterialTheme.typography.bodySmall,
            color = quiet(),
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )
        AppTaskRows(
            core,
            shownRows(list?.items.orEmpty(), lines?.list.orEmpty()),
            list,
            drawing = here?.drawing,
            open = { item ->
                val row = item.row
                if (row.role == "task" && !trash) {
                    app.send(ShellEvent.Focus(item.key))
                    navigator.push(Screen.Task(row.id))
                } else {
                    // Its Enter, the core's: a day or a block of the days ahead shown, a task in
                    // the trash restored.
                    app.rowKeys(item.key).key("open")
                }
            },
            openLabelOf = { item ->
                if (item.row.role == "task" && !trash) null else list?.let { keyRunsOn("open", it.offeredOf(item))?.name }
            },
        )
    }
}

/**
 * The app's task rows: one TalkBack stop each, its title the description and everything else
 * its state; its actions, the app's, are custom accessibility actions, and the same ones on a
 * long press. Expand and Collapse are among them where something is under a row.
 */
@Composable
fun AppTaskRows(
    core: Core,
    items: List<Pair<Item, Line?>>,
    list: dev.emassey0135.lumenna.app.ListView?,
    /** What the core drew of the same rows, with them. */
    drawing: Drawing? = null,
    open: (Item) -> Unit,
    openLabel: String = appWords.showDetails,
    local: (dev.emassey0135.lumenna.app.Offered) -> Boolean = { false },
    openLabelOf: (Item) -> String? = { null },
) {
    val state = rememberLazyListState()
    val keys = items.map { it.first.key }
    val focus = rememberLanding(core, keys, state)
    val scope = rememberCoroutineScope()
    WithTimeline(
        core.app, drawing,
        actions = { key -> items.firstOrNull { it.first.key == key }?.let { (item, _) -> core.app.rowActions(key, list?.offeredOf(item).orEmpty(), local) }.orEmpty() },
        show = { key -> scope.launch { keys.indexOf(key).takeIf { it >= 0 }?.let { state.scrollToItem(it) } } },
    ) {
        LazyColumn(
            Modifier
                .fillMaxSize()
                .semantics { collectionInfo = CollectionInfo(rowCount = items.size, columnCount = 1) },
            state = state,
        ) {
            itemsIndexed(items, key = { _, (item, _) -> item.key }) { index, (item, line) ->
                val row = item.row
                // A row the core offers nothing on (the time report's totals and its headings) is
                // no task and opens nothing: it is a line to read.
                val offered = list?.offeredOf(item).orEmpty()
                ListRow(
                    // The line's first part, as the core words it: a task's title, a day as this
                    // device says one, a block with its times (Upcoming's).
                    title = line?.title?.ifEmpty { null } ?: row.title,
                    detail = line?.detail.orEmpty(),
                    speech = spoken(item, line),
                    // A day or a block has no checkbox (`checked` null).
                    done = row.checked,
                    heading = item.heading,
                    depth = row.depth.toInt(),
                    index = index,
                    actions = core.app.rowActions(item.key, offered, local),
                    keys = core.app.rowKeys(item.key),
                    open = { open(item) }.takeIf { offered.isNotEmpty() },
                    openLabel = openLabelOf(item) ?: openLabel,
                    focus = focus.requester(item.key),
                    key = item.key,
                    say = core::say,
                    swatch = row.swatch,
                    emoji = row.emoji,
                )
                HorizontalDivider()
            }
        }
    }
}

/**
 * One row of any list: a title, a quieter line beneath it, indented by depth for the eye.
 * TalkBack hears [title], then [speech]; the indentation says nothing to it, which is why
 * [speech] carries the level where it changes.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ListRow(
    title: String,
    detail: String,
    speech: String,
    index: Int,
    actions: List<RowAction>,
    open: (() -> Unit)?,
    openLabel: String,
    done: Boolean? = null,
    depth: Int = 0,
    focus: FocusRequester? = null,
    key: String? = null,
    heading: Boolean = false,
    selected: Boolean = false,
    say: (String) -> Unit = {},
    keys: RowKeys? = null,
    swatch: Swatch? = null,
    /** Its emoji, the core's, drawn before the title and never said ([EmojiMark]). */
    emoji: String? = null,
) {
    var menu by remember { mutableStateOf(false) }
    val pane = LocalPane.current
    // A row with nothing to do — now, a free hour with no block to add — is text, not a button.
    val acts = open != null || actions.isNotEmpty()
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                // Focusable even under touch, so focus — and TalkBack with it — can be put
                // back on the row after a change (`RowFocus`).
                .then(
                    if (focus == null) Modifier
                    else Modifier.focusRequester(focus).focusProperties { canFocus = true }
                        .then(if (acts) Modifier else Modifier.focusable()),
                )
                .onFocusChanged { if (it.isFocused && focus != null) pane?.row = focus }
                // A row command runs this row's action of that kind; a key the row has no
                // action for goes on to the list, which may move focus with it.
                .onKeyEvent { key ->
                    val command = Command.of(key.nativeKeyEvent) ?: return@onKeyEvent false
                    if (command == Command.ACTIONS) {
                        if (actions.isNotEmpty()) menu = true
                        return@onKeyEvent actions.isNotEmpty()
                    }
                    if (command.place != dev.emassey0135.lumenna.Place.ROW) return@onKeyEvent false
                    // The folding arrows go on to the list where the row does not fold, so they
                    // can move focus as arrows do.
                    if (command == Command.EXPAND && actions.none { it.kind == ActionKind.EXPAND }) return@onKeyEvent false
                    if (command == Command.COLLAPSE && actions.none { it.kind == ActionKind.COLLAPSE }) return@onKeyEvent false
                    // A heading's actions add one more of what is under it, so a row key says
                    // nothing of the rest there.
                    val heading = actions.none { it.kind != ActionKind.NEW }
                    // What the key does to the row is the core's (`keys::what_runs`): the row's
                    // action of that kind, Delete's never Erase Permanently, or why it has none.
                    val keying = keys?.takeIf { !heading } ?: return@onKeyEvent false
                    keying.key(command.runs ?: return@onKeyEvent false)
                    true
                }
                .then(
                    if (!acts) Modifier
                    else Modifier.combinedClickable(
                        onClick = { if (open != null) open() else menu = true },
                        onClickLabel = if (open != null) openLabel else appWords.details.actions,
                        onLongClick = if (actions.isEmpty()) null else ({ menu = true }),
                        onLongClickLabel = appWords.details.actions,
                    ),
                )
                .clearAndSetSemantics {
                    if (key != null) rowKey = key
                    rowTitle = title
                    // One description, the title first. As a separate state description the
                    // rest was said before the title.
                    contentDescription = listOf(title, speech).filter { it.isNotEmpty() }.joinToString(", ")
                    collectionItemInfo = CollectionItemInfo(index, 1, 0, 1)
                    if (heading) heading()
                    // The sidebar's row for the place shown.
                    if (selected) this.selected = true
                    customActions = actions.map { action -> CustomAccessibilityAction(action.name) { action.run(); true } }
                    if (acts) {
                        onClick(label = if (open != null) openLabel else appWords.details.actions) {
                            if (open != null) open() else menu = true
                            true
                        }
                    }
                }
                .then(if (selected) Modifier.background(MaterialTheme.colorScheme.secondaryContainer) else Modifier)
                .padding(start = (16 + 24 * depth).dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (done != null) {
                Icon(
                    if (done) Icons.Filled.CheckCircle else Glyphs.circle,
                    contentDescription = null,
                    tint = if (done) MaterialTheme.colorScheme.primary else quiet(),
                    modifier = Modifier.padding(end = 12.dp).size(24.dp),
                )
            }
            if (swatch != null) SwatchDot(swatch, Modifier.padding(end = 12.dp))
            if (emoji != null) EmojiMark(emoji, Modifier.padding(end = 12.dp), color = LocalContentColor.current)
            Column(Modifier.weight(1f)) {
                Text(
                    title,
                    style = if (heading) MaterialTheme.typography.titleMedium else MaterialTheme.typography.bodyLarge,
                    textDecoration = if (done == true) TextDecoration.LineThrough else null,
                )
                if (detail.isNotEmpty()) {
                    Text(detail, style = MaterialTheme.typography.bodyMedium, color = quiet())
                }
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            actions.forEach { action ->
                DropdownMenuItem(text = {
                    Text(action.name, color = if (action.destructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified)
                }, onClick = {
                    menu = false
                    action.run()
                })
            }
        }
    }
}

/**
 * A colour's mark beside a name ([Swatch]): a dot in the core's value for the theme's
 * background. It adds nothing to what TalkBack says, which a row clears and sets itself.
 */
@Composable
fun SwatchDot(swatch: Swatch, modifier: Modifier = Modifier) {
    Box(modifier.size(14.dp).clip(CircleShape).background(swatch.colour(isSystemInDarkTheme())))
}

/**
 * Adding a task in a line, the way it would be said: the app's line (`ViewModel.line`). The
 * readback beneath the field says how the line is understood as it is typed — the date,
 * priority, project and labels — since there is no highlighting under the text to show it; an
 * unknown project is an error, and nothing is added until it is fixed. What fits at the cursor
 * is offered beneath, named as the core names it ("project Work", not "#Work"), and put in
 * where the app says. The line starts with what the place adds.
 */
/**
 * Quick add, shown over [navigator]'s screen once the app opens its line (New task, the core's
 * screen action): only as it opens, so a line still closing as the person comes back from quick
 * add does not open it again.
 */
@Composable
fun FollowLine(core: Core, navigator: Navigator) {
    val view by core.app.view.collectAsState()
    val open = view?.line != null
    var was by remember { mutableStateOf(open) }
    LaunchedEffect(open) {
        if (open && !was && navigator.top != Screen.QuickAdd) navigator.push(Screen.QuickAdd)
        was = open
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun QuickAddScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    val line = view?.line
    val lines by app.lines.collectAsState()
    // Added, the app lets the line go, and the screen goes back; leaving it lets the line go.
    ShowingLine(app, navigator::back)
    // The field's own text while typing is on its way, so the caret stays put; the app's once none is.
    var typed by remember { mutableStateOf<TextFieldValue?>(null) }
    var pending by remember { mutableIntStateOf(0) }
    val shown = typed ?: line?.let { TextFieldValue(it.text, TextRange(TextOffsets.utf16(it.cursor, it.text))) } ?: TextFieldValue("")
    LaunchedEffect(line?.text, line?.cursor) { if (pending == 0) typed = null }
    val tell = { value: TextFieldValue ->
        typed = value
        pending++
        app.send(ShellEvent.Typing(Typing.Text(value.text, TextOffsets.bytes(value.selection.end, value.text))))
    }
    LaunchedEffect(view?.line) { if (pending > 0) pending-- }
    val add = { app.send(ShellEvent.QuickAdd(shown.text)) }

    ScreenFrame(appWords.quickAdd.title, core, navigator, actions = {
        IconButton(onClick = { add() }) { Icon(Icons.Filled.Check, contentDescription = appWords.quickAdd.add) }
    }) {
        val focus = remember { FocusRequester() }
        // Typing starts at once, as it does on the iPhone.
        LaunchedEffect(Unit) { focus.requestFocus() }
        Column(Modifier.padding(horizontal = 16.dp)) {
            OutlinedTextField(
                value = shown,
                onValueChange = { if (it.text != shown.text || it.selection != shown.selection) tell(it) },
                label = { Text(appWords.quickAdd.label) },
                placeholder = { Text(appWords.quickAdd.example) },
                supportingText = { Text(appWords.quickAdd.hint) },
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { add() }),
            )
            val candidates = line?.offer?.candidates.orEmpty()
            if (candidates.isNotEmpty()) {
                FlowRow(Modifier.padding(top = 4.dp)) {
                    candidates.take(appWords.completionsShown.toInt()).forEachIndexed { index, candidate ->
                        SuggestionChip(
                            onClick = {
                                typed = null
                                app.send(ShellEvent.Typing(Typing.Choose(index.toUInt())))
                            },
                            label = { Text(candidate.text) },
                            modifier = Modifier
                                .padding(end = 8.dp)
                                .semantics { contentDescription = completeWith(candidate) },
                        )
                    }
                }
            }
        }
        val said = line?.readback.orEmpty()
        Text(
            said,
            style = MaterialTheme.typography.bodyMedium,
            color = quiet(),
            modifier = Modifier
                .padding(16.dp)
                .semantics { contentDescription = if (said.isEmpty()) "" else "${appWords.quickAdd.willAdd}: $said" },
        )
    }
}
