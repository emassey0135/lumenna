package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.DetailsLine
import dev.emassey0135.lumenna.app.ActingOn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.collectAsState
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.FieldKind
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * One task, its fields edited and saved together: the app's details (`ViewModel.details`) of
 * the task this screen asks it to show.
 *
 * Which fields saving sends is the app's: only what changed, since a field sent unchanged would
 * win a last-write-wins race and revert another device's edit to it; and typing not yet saved
 * is kept when a change arrives from elsewhere. Each field keeps its own text while typing is
 * on its way, and takes the app's once none is.
 */
@Composable
fun TaskDetailScreen(core: Core, navigator: Navigator, screen: Screen.Task) {
    val app = core.app
    val view by app.view.collectAsState()
    // Its task erased while the screen was beneath another, there is nothing to show.
    LaunchedEffect(screen.id) {
        app.send(ShellEvent.Details(DetailsEvent.Show(screen.id)))
        if (app.isGone(Route.Task(screen.id))) navigator.back()
    }
    val details = view?.details?.takeIf { it.task.id == screen.id }
    var shown by remember(screen.id) { mutableStateOf(false) }
    // Gone from under it — deleted here or elsewhere — the screen goes back.
    LaunchedEffect(details == null) {
        if (details != null) shown = true else if (shown) navigator.back()
    }
    val typed = typedLines(app, screen.id)
    val set = { key: String, value: String ->
        // The section is the app's even while something is typed: a new project empties it there,
        // which a copy kept here would otherwise hide.
        if (key != "section") typed[key] = value
        app.send(ShellEvent.Details(DetailsEvent.Field(key, value)))
    }
    val save = { app.send(ShellEvent.Details(DetailsEvent.Save)) }
    // A field of one's own taken off by Enter in its line goes as it is saved, and focus, which was
    // in it, goes on to the line that adds one; not where the person has gone on from it themselves.
    val another = remember { FocusRequester() }
    var entered by remember(screen.id) { mutableStateOf<String?>(null) }
    LaunchedEffect(details?.form) {
        if (entered == null || details == null || details.form.any { it.key == entered }) return@LaunchedEffect
        entered = null
        another.requestFocus()
    }
    FollowReminders(core, navigator)

    Offer(Command.SAVE) { save() }
    // A row's commands, with no row focused, are this task's while focus is in its details; else
    // whose they are is the app's (the row in hand's, or this task's where there is none).
    val inDetails = LocalInDetails.current
    for (command in listOf(Command.MARK_DONE, Command.PUT_IN_BLOCK, Command.MOVE_TO_PROJECT, Command.DELETE)) {
        key(command) {
            Offer(command) { command.runs?.let { app.send(if (inDetails()) ShellEvent.KeyOn(ActingOn.Details, it) else ShellEvent.Key(it)) } }
        }
    }

    ScreenFrame(details?.task?.title ?: appWords.details.title, core, navigator, actions = {
        if (details != null) {
            IconButton(onClick = { save() }) { Icon(Icons.Filled.Check, contentDescription = appWords.details.save) }
        }
    }) {
        if (details == null) {
            Text(if (shown) appWords.details.gone else "", Modifier.padding(16.dp), color = quiet())
            return@ScreenFrame
        }
        val current = details.task
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            // The app's fields, in the core's order: the priority a choice among the core's
            // options, the project one of the projects, the rest text.
            // By key, so what a line holds of its own (its cursor, the keyboard) stays with its field
            // as others come and go around it.
            details.form.forEach { field -> key(field.key) {
                val value = typed[field.key] ?: details.value(field.key)
                when {
                    field.key == "project" -> ProjectField(field.label, value, details.projects.map(::option)) { set(field.key, it) }
                    field.syntax != null -> CompletingFormField(core, field, value, focus = another, onSubmit = { save() }) { set(field.key, it) }
                    field.kind != FieldKind.CHOICE -> {
                        // Prose is corrected as it is typed; a date, a duration or a name is not.
                        val prose = isProse(field.key)
                        // A field of one line saves on Enter, as a form's line does.
                        val line = field.kind != FieldKind.LINES
                        val enter = {
                            entered = field.key.takeIf { value.isBlank() }
                            save()
                        }
                        // Focus goes from one taken off too, which is no going on from it.
                        val left = { if (entered == field.key && app.view.value?.details?.form.orEmpty().any { it.key == field.key }) entered = null }
                        Field(field.label, value, field.example, field.hint.ifEmpty { null }, prose, lines = if (line) 1 else 3, onEnter = if (line) enter else null, left = left) {
                            set(field.key, it)
                        }
                    }
                    else -> {
                        // A choice (the priority, the energy, the section): its options, the one it
                        // holds now chosen. The section is there only while the project has sections.
                        Heading(field.label)
                        RadioChoices(field.options, value) { set(field.key, it) }
                        if (field.hint.isNotEmpty()) Text(field.hint, color = quiet())
                    }
                }
            } }

            // What it is, the core's lines: its state, the rule it repeats by, what it waits for,
            // and what the records hold of it. On its own screen only, never a list.
            Heading(appWords.details.about)
            details.lines.forEach { line -> DetailsLineText(line) }

            // The core's, in its order: this screen is the task's form, so no Edit Details.
            Heading(appWords.details.actions)
            current.offered.forEach { action ->
                TextButton(modifier = Target, onClick = { app.send(ShellEvent.ActOn(ActingOn.Details, action)) }) {
                    Text(action.name, color = if (action.destructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified)
                }
            }
        }
    }
}

/**
 * A labelled field; [hint] beneath it says what it takes, to TalkBack and on screen. Given
 * [onEnter], it is one line, and Enter runs it.
 */
@Composable
private fun Field(
    label: String,
    value: String,
    example: String,
    hint: String? = null,
    prose: Boolean = false,
    lines: Int = 1,
    onEnter: (() -> Unit)? = null,
    left: () -> Unit = {},
    changed: (String) -> Unit,
) {
    OutlinedTextField(
        value = value,
        onValueChange = changed,
        label = { Text(label) },
        placeholder = example.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
        supportingText = hint?.let { { Text(it) } },
        singleLine = onEnter != null,
        minLines = lines,
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = prose,
            imeAction = if (onEnter != null) ImeAction.Done else ImeAction.Default,
        ),
        keyboardActions = KeyboardActions(onDone = { onEnter?.invoke() }),
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp).onFocusChanged { if (!it.isFocused) left() },
    )
}

/**
 * The task's project, chosen from the projects (`projectOptions`) in Material's exposed
 * dropdown. Typing narrows the list and Enter takes the first that fits; nothing typed is
 * kept that is not a project, so leaving the field shows the project it still has. Each item
 * says its level where it changes, as a tree's rows do, beside the indent.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ProjectField(label: String, value: String, options: List<Option>, chosen: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    var typed by remember(value) { mutableStateOf(value) }
    val narrowing = typed != value
    val shown = remember(options, typed, narrowing) {
        (if (narrowing) options.filter { it.title.contains(typed.trim(), ignoreCase = true) } else options).leveled()
    }
    val take = { option: Option ->
        chosen(option.key)
        typed = option.key
        expanded = false
    }
    ExposedDropdownMenuBox(expanded = expanded, onExpandedChange = { expanded = it }, modifier = Modifier.padding(top = 8.dp)) {
        OutlinedTextField(
            value = typed,
            onValueChange = {
                typed = it
                expanded = true
            },
            label = { Text(label) },
            singleLine = true,
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { shown.firstOrNull()?.let(take) }),
            modifier = Modifier
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryEditable)
                .fillMaxWidth()
                .onFocusChanged { if (!it.isFocused) typed = value },
        )
        ExposedDropdownMenu(expanded = expanded, onDismissRequest = {
            expanded = false
            typed = value
        }) {
            if (shown.isEmpty()) {
                DropdownMenuItem(text = { Text(appWords.nothingToChoose) }, onClick = {}, enabled = false)
            }
            shown.forEach { option ->
                val level = option.level
                DropdownMenuItem(
                    text = { Text(option.title) },
                    onClick = { take(option) },
                    contentPadding = PaddingValues(start = (12 + 16 * option.depth).dp, end = 12.dp),
                    modifier = Modifier.semantics {
                        contentDescription = listOfNotNull(option.title, level).joinToString(", ")
                        if (option.key == value) selected = true
                    },
                )
            }
        }
    }
}

/** A section's name, as a heading TalkBack can jump between. */
@Composable
fun Heading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleMedium,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(top = 24.dp, bottom = 4.dp).semantics { heading() },
    )
}

/** One of the details' lines: its label, then what it says, one stop for TalkBack. */
@Composable
private fun DetailsLineText(line: DetailsLine) {
    Column(Modifier.padding(vertical = 4.dp).semantics(mergeDescendants = true) {}) {
        Text(line.label, style = MaterialTheme.typography.labelLarge, color = quiet())
        Text(line.value)
    }
}
