package dev.emassey0135.lumenna.wear

import dev.emassey0135.lumenna.value
import dev.emassey0135.lumenna.appWords
import dev.emassey0135.lumenna.app.offersUnasked
import dev.emassey0135.lumenna.app.completeWith
import androidx.compose.ui.semantics.semantics
import dev.emassey0135.lumenna.app.durationWords
import dev.emassey0135.lumenna.leveled
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.ShowingBlockForm
import dev.emassey0135.lumenna.option
import dev.emassey0135.lumenna.TextOffsets
import dev.emassey0135.lumenna.app.Typing
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.FieldKind
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.BlockEvent
import androidx.compose.runtime.collectAsState
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.RadioButton
import androidx.wear.compose.material3.SwitchButton
import androidx.wear.compose.material3.Text
import dev.emassey0135.lumenna.AppModel
import dev.emassey0135.lumenna.app.Candidate
import dev.emassey0135.lumenna.app.Choice
import dev.emassey0135.lumenna.app.Syntax
import androidx.wear.compose.foundation.lazy.ScalingLazyListScope
import androidx.wear.compose.material3.MaterialTheme
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.ShowingLine
import dev.emassey0135.lumenna.name

/**
 * A field the system's input screen fills: its name, then what it holds, one TalkBack stop.
 * Pressing it asks for a new value; on a watch there is no text field to type into. An [emoji]
 * field's input screen offers the watch's emoji. [to] names what it fills, kept if Wear OS closes the
 * screen meanwhile.
 */
@Composable
fun TextFieldButton(name: String, value: String, example: String = "", emoji: Boolean = false, to: AnswerTo? = null, ask: (String) -> Unit) {
    val entry = LocalTextEntry.current
    Button(
        onClick = { if (to != null) entry?.askFor(to, name, emoji) { ask(it) } else if (emoji) entry?.askEmoji(name, {}) { ask(it) } else entry?.ask(name) { ask(it) } },
        modifier = Modifier.fillMaxWidth(),
        label = { Text(name) },
        secondaryLabel = {
            Text(value.ifEmpty { example.takeIf { it.isNotEmpty() }?.let { dev.emassey0135.lumenna.app.forExample(it) } ?: appWords.emptyField })
        },
    )
}

/**
 * Quick add: the app's line, read back by the core before anything is saved, as on every app.
 * The input screen replaces a whole line, so the line is changed or added to; what could
 * finish its last word is offered beneath it, and put in where the app says.
 */
@Composable
fun AddTaskScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    val line = view?.line
    val lines by app.lines.collectAsState()
    val entry = LocalTextEntry.current
    // Added, the app lets the line go, and the screen goes back; leaving it lets the line go.
    val opened = ShowingLine(app, navigator::back)
    val text = line?.text.orEmpty()
    val set = { value: String -> app.send(ShellEvent.Typing(Typing.Text(value, TextOffsets.bytes(value.length, value)))) }
    // Straight to the input screen, as the phone's quick add opens with the keyboard up.
    LaunchedEffect(opened) {
        val line = AnswerTo(AnswerTo.What.LINE)
        if (opened && entry?.answeredAlready(line) == false && text.isBlank()) entry.askFor(line, appWords.quickAdd.title) { set(it) }
    }
    WearList {
        item { Heading(appWords.quickAdd.title) }
        item { TextFieldButton(appWords.quickAdd.label, text, appWords.quickAdd.example, to = AnswerTo(AnswerTo.What.LINE)) { set(it) } }
        if (text.isNotBlank()) {
            item {
                val more = appWords.addToLine
                Button(onClick = { entry?.askFor(AnswerTo(AnswerTo.What.LINE, text), more) { added -> set("${text.trimEnd()} ${added.trim()}") } }, modifier = Modifier.fillMaxWidth(), label = { Text(more) })
            }
        }
        line?.offer?.candidates.orEmpty().take(appWords.completionsShown.toInt()).forEachIndexed { index, candidate ->
            item { CompletionButton(candidate) { app.send(ShellEvent.Typing(Typing.Choose(index.toUInt()))) } }
        }
        // What will be saved, before anything is: a misheard date is caught here.
        line?.readback?.takeIf { it.isNotEmpty() }?.let { readback ->
            item { Text(readback.replaceFirstChar { it.uppercase() }) }
        }
        item {
            Button(
                onClick = { app.send(ShellEvent.QuickAdd(text)) },
                enabled = text.isNotBlank(),
                modifier = Modifier.fillMaxWidth(),
                label = { Text(appWords.quickAdd.add) },
            )
        }
    }
}

/**
 * One task, the app's details, edited as the phone edits it: every field, through the system's
 * input screen, saved by the app as only what changed, then what can be done to it.
 */
@Composable
fun TaskScreen(core: Core, navigator: Navigator, screen: Screen.Task) {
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
    LaunchedEffect(details == null) { if (details != null) shown = true else if (shown) navigator.back() }
    val set = { key: String, value: String -> app.send(ShellEvent.Details(DetailsEvent.Field(key, value))) }
    WearList {
        if (details == null) {
            if (shown) item { Text(appWords.details.gone) }
            return@WearList
        }
        val current = details.task
        item { Heading(current.title) }
        // The core's fields, in its order, as the phone has them: the priority a choice among
        // the core's options, the project one of the projects, the rest lines from the
        // system's input screen.
        details.form.forEach { field ->
            if (field.key == "project") {
                // A list to choose from, as the watch's other picks are: the projects in tree
                // order, each saying its level where it changes.
                item {
                    Button(
                        onClick = { navigator.choose(field.label, details.projects.map(::option).leveled()) { set("project", it.key) } },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(field.label) },
                        secondaryLabel = { Text(details.value(field.key)) },
                    )
                }
                return@forEach
            }
            if (field.kind != FieldKind.CHOICE) {
                item { TextFieldButton(field.label, details.value(field.key), field.example, emoji = field.key == "emoji", to = AnswerTo(AnswerTo.What.FIELD, screen.id, field.key)) { set(field.key, it) } }
                field.syntax?.let { syntax -> completions(finishing(app, details.value(field.key), syntax)) { set(field.key, it) } }
                // What the field takes, the core's words beneath it, as the phone shows them.
                if (field.hint.isNotEmpty()) item { Text(field.hint) }
                return@forEach
            }
            // A choice (the priority, the energy, the section): its options, the one it holds now
            // chosen. The section is there only while the project has sections, and empties as the
            // project changes: both the app's, drawn from the view alone.
            item { Heading(field.label) }
            choices(field.options, details.value(field.key)) { set(field.key, it) }
            if (field.hint.isNotEmpty()) item { Text(field.hint) }
        }
        item { Button(onClick = { app.send(ShellEvent.Details(DetailsEvent.Save)) }, modifier = Modifier.fillMaxWidth(), label = { Text(appWords.details.save) }) }

        // What it is, the core's lines: its state, the rule it repeats by, what it waits for, and
        // what the records hold of it. On its own screen only, never a list.
        item { Heading(appWords.details.about) }
        details.lines.forEach { line ->
            item {
                androidx.compose.foundation.layout.Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) {
                    Text(line.label, style = androidx.wear.compose.material3.MaterialTheme.typography.labelSmall)
                    Text(line.value)
                }
            }
        }

        // The app's, in the core's order: this screen is the task's form, so no Edit Details.
        item { Heading(appWords.details.actions) }
        current.offered.forEach { action ->
            item { Button(onClick = { app.send(ShellEvent.ActOn(ActingOn.Details, action)) }, modifier = Modifier.fillMaxWidth(), label = { Text(action.name) }) }
        }
    }
}

/** A block, added or changed: the app's block form, as the phone has it. */
@Composable
fun BlockFormScreen(core: Core, navigator: Navigator) {
    val app = core.app
    val view by app.view.collectAsState()
    val form = view?.blockForm
    ShowingBlockForm(app, navigator::back)
    // Why it was refused, said wherever its line is by now, each time.
    val refusals = view?.refusals ?: 0u
    var refused by remember { mutableStateOf(refusals) }
    LaunchedEffect(refusals) {
        if (refusals != refused) form?.refusal?.let(core::say)
        refused = refusals
    }
    val set = { key: String, value: String -> app.send(ShellEvent.Block(BlockEvent.Field(key, value))) }
    WearList {
        if (form == null) return@WearList
        item { Heading(form.heading) }
        form.refusal?.let { item { Text(it, color = MaterialTheme.colorScheme.error) } }
        form.comesFrom?.let { item { Text(it) } }
        // The app's fields, in the core's order, as the phone has them.
        form.fields.forEach { field ->
            when (field.kind) {
                FieldKind.CHOICE -> {
                    item { Heading(field.label) }
                    // The kind's options, or the colours, each with its swatch.
                    choices(field.options, form.value(field.key)) { set(field.key, it) }
                    field.hint.ifEmpty { null }?.let { item { Text(it) } }
                }
                FieldKind.TOGGLE -> {
                    item { Flag(field.label, form.value(field.key) == "true") { set(field.key, it.toString()) } }
                    if (field.hint.isNotEmpty()) item { Text(field.hint) }
                }
                else -> {
                    val value = form.value(field.key)
                    item {
                        // A length is said in words beside it.
                        val shown = value.trim().takeIf { field.kind == FieldKind.MINUTES }?.toUIntOrNull()?.let { "$value, ${durationWords(it)}" } ?: value
                        TextFieldButton(field.label, shown, field.example, emoji = field.key == "emoji") { set(field.key, if (field.kind == FieldKind.MINUTES || field.kind == FieldKind.NUMBER) it.trim() else it) }
                    }
                    // A day or a time has the watch's own picker beside its line, filling it.
                    when (field.kind) {
                        FieldKind.DATE -> item { ChooseDay(value) { set(field.key, it) } }
                        FieldKind.TIME -> item { ChooseTime(value) { set(field.key, it) } }
                        else -> {}
                    }
                    field.syntax?.let { syntax -> completions(finishing(app, value, syntax)) { set(field.key, it) } }
                    // What the field takes, the core's words beneath it, as the phone shows them.
                    if (field.hint.isNotEmpty()) item { Text(field.hint) }
                }
            }
        }
        item { Button(onClick = { app.send(ShellEvent.Block(BlockEvent.Save)) }, modifier = Modifier.fillMaxWidth(), label = { Text(form.yes) }) }
    }
}

/** A choice's options, a radio button each, a colour's with its swatch. */
private fun ScalingLazyListScope.choices(options: List<Choice>, chosen: String, choose: (String) -> Unit) = options.forEach { option ->
    item {
        RadioButton(
            selected = chosen == option.id,
            onSelect = { choose(option.id) },
            modifier = Modifier.fillMaxWidth(),
            icon = option.swatch?.let { { SwatchDot(it) } },
            label = { Text(option.title) },
        )
    }
}

/**
 * What could finish the last word of [text], a line of [syntax] outside the app's quick add, each
 * with the line it makes: the app's, as many as it shows. Nothing in the line yet, only what a
 * field of one's own is begun with: the rest is a list nobody asked for.
 */
internal fun finishing(app: AppModel, text: String, syntax: Syntax): List<Pair<Candidate, String>> {
    if (!offersUnasked(text, syntax)) return emptyList()
    val offer = app.complete(text, TextOffsets.bytes(text.length, text), syntax)
    val span = TextOffsets.utf16(offer.start, text) until TextOffsets.utf16(offer.end, text)
    return offer.candidates.take(appWords.completionsShown.toInt()).map { it to text.replaceRange(span, it.text) }
}

/** Those, a button each beneath the line, as quick add's: pressing one puts it there ([set]). */
internal fun ScalingLazyListScope.completions(offered: List<Pair<Candidate, String>>, set: (String) -> Unit) =
    offered.forEach { (candidate, line) -> item { CompletionButton(candidate) { set(line) } } }

/** One completion, named as the core says it, name first: "Work, project", not "#Work". */
@Composable
private fun CompletionButton(candidate: Candidate, choose: () -> Unit) {
    Button(
        onClick = choose,
        modifier = Modifier.fillMaxWidth().semantics { contentDescription = completeWith(candidate) },
        label = { Text(candidate.text) },
    )
}

/** A flag of the block, as a switch: one TalkBack stop that says it and whether it is on. */
@Composable
private fun Flag(name: String, on: Boolean, changed: (Boolean) -> Unit) {
    SwitchButton(checked = on, onCheckedChange = changed, modifier = Modifier.fillMaxWidth(), label = { Text(name) })
}
