package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.offersUnasked
import dev.emassey0135.lumenna.app.Candidate
import dev.emassey0135.lumenna.app.FormField
import dev.emassey0135.lumenna.app.Syntax
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateMap
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp

/**
 * What is typed in a form's lines while it is on its way to the app, by field: each line shows its
 * own until then, and the app's again once nothing is, whatever the app has made of it since (a
 * line it emptied as it saved, another block's form in this one's place). [of] is what the form is of,
 * where the screen knows: another's begins with nothing typed.
 */
@Composable
fun typedLines(app: AppModel, of: String = ""): SnapshotStateMap<String, String> {
    val typed = remember(of) { mutableStateMapOf<String, String>() }
    val view by app.view.collectAsState()
    LaunchedEffect(view) {
        if (typed.isEmpty()) return@LaunchedEffect
        app.settle()
        if (app.still && app.view.value === view) typed.clear()
    }
    return typed
}

/**
 * A form's [field] written in a syntax that completes: a block's Tasks from, adding a field of one's
 * own. It keeps its own cursor, taking the app's text only when it differs.
 */
@Composable
fun CompletingFormField(core: Core, field: FormField, value: String, focus: FocusRequester = remember { FocusRequester() }, onSubmit: () -> Unit = {}, changed: (String) -> Unit) {
    val whole = TextFieldValue(value, TextRange(value.length))
    var typing by remember { mutableStateOf(whole) }
    if (typing.text != value) typing = whole
    CompletingField(
        core = core, syntax = field.syntax ?: Syntax.FILTER, label = field.label, example = field.example, value = typing,
        onValueChange = { typing = it; changed(it.text) }, onSubmit = onSubmit, focus = focus, hint = field.hint.ifEmpty { null },
    )
}

/**
 * A line in the quick-add or filter language, with what could go at the cursor offered two
 * ways: as buttons beneath it that change as one types — one TalkBack swipe past the field, quick
 * to check for whether anything completes, and named as the core names them: "project Work", not
 * "#Work", since the sigil is punctuation speech may skip — and as a list in a dialog, with clear
 * edges, for someone who knows they want one: the field's Show completions action, its button,
 * or Down (or Ctrl+Space) on a keyboard. Nothing opens by itself.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CompletingField(
    core: Core,
    syntax: Syntax,
    label: String,
    example: String,
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    onSubmit: () -> Unit,
    modifier: Modifier = Modifier,
    imeAction: ImeAction = ImeAction.Done,
    focused: Boolean = false,
    focus: FocusRequester = remember { FocusRequester() },
    /** Beneath the field, read by TalkBack with it: the question's hint. */
    hint: String? = null,
    /** Why an answer was refused, said as the field's error. */
    refusal: String? = null,
) {
    if (focused) LaunchedEffect(Unit) { focus.requestFocus() }
    // What could go at the cursor, and the span it would replace, in UTF-16 units: on an empty line
    // too, since the list is opened on purpose and the core offers the names in use there.
    val offered: Pair<List<Candidate>, IntRange>? = remember(value.text, value.selection) {
        runCatching {
            core.app.complete(value.text, TextOffsets.bytes(value.selection.end, value.text), syntax)
        }.getOrNull()?.let { found ->
            found.candidates to (TextOffsets.utf16(found.start, value.text) until TextOffsets.utf16(found.end, value.text))
        }
    }

    var listing by remember { mutableStateOf(false) }
    val (candidates, span) = offered ?: (emptyList<Candidate>() to IntRange.EMPTY)
    val choose = { candidate: Candidate ->
        val text = value.text.replaceRange(span.first, span.last + 1, candidate.text)
        onValueChange(TextFieldValue(text, TextRange(span.first + candidate.text.length)))
    }

    Column(modifier) {
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            label = { Text(label) },
            placeholder = { Text(example) },
            supportingText = hint?.let { { Text(it) } },
            isError = refusal != null,
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focus)
                .refused(refusal)
                .semantics { customActions = listOf(CustomAccessibilityAction(SHOW_COMPLETIONS) { listing = true; true }) }
                .onPreviewKeyEvent { event ->
                    // Down, or Ctrl+Space, opens the list on a keyboard, as on every desktop.
                    val asked = event.key == Key.DirectionDown || (event.key == Key.Spacebar && event.isCtrlPressed)
                    if (event.type == KeyEventType.KeyDown && asked) { listing = true; true } else false
                },
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = imeAction,
            ),
            keyboardActions = KeyboardActions(onDone = { onSubmit() }, onSearch = { onSubmit() }),
        )
        // Beneath a line with nothing in it, only what a field of one's own is begun with.
        if (candidates.isNotEmpty() && offersUnasked(value.text, syntax)) {
            FlowRow(Modifier.padding(top = 4.dp)) {
                candidates.take(appWords.completionsShown.toInt()).forEach { candidate ->
                    SuggestionChip(
                        onClick = { choose(candidate) },
                        label = { Text(candidate.text) },
                        modifier = Modifier
                            .padding(end = 8.dp)
                            .semantics { contentDescription = dev.emassey0135.lumenna.app.completeWith(candidate) },
                    )
                }
            }
            OutlinedButton(onClick = { listing = true }, modifier = Target) { Text(SHOW_COMPLETIONS) }
        }
    }
    if (listing) {
        AlertDialog(
            onDismissRequest = { listing = false },
            title = { Text(appWords.completions) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    if (candidates.isEmpty()) Text(appWords.quickAdd.nothingToComplete)
                    candidates.forEach { candidate ->
                        Text(
                            dev.emassey0135.lumenna.app.candidateLine(candidate),
                            Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clickable(role = androidx.compose.ui.semantics.Role.Button) { listing = false; choose(candidate) }
                                .padding(vertical = 12.dp),
                        )
                    }
                }
            },
            confirmButton = {},
            dismissButton = { TextButton(modifier = Target, onClick = { listing = false }) { Text(appWords.quickAdd.cancel) } },
        )
    }
}

/** The field's action and button that open the list, the core's words. */
val SHOW_COMPLETIONS: String get() = appWords.quickAdd.showCompletions
