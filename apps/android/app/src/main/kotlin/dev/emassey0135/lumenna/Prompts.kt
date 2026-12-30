package dev.emassey0135.lumenna

import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.material3.RadioButton
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.selectable
import dev.emassey0135.lumenna.app.Choice
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp

/**
 * One question with a line for the answer: a name, a query, a number of minutes.
 *
 * [hint] is shown beneath the field, where TalkBack reads it with the field and a sighted
 * person sees it too; and why the last answer was refused, which the field says as its error. The
 * field takes focus when the dialog opens, so typing can start at once.
 */
@Composable
fun AskText(
    title: String,
    label: String,
    action: String,
    initial: String = "",
    /** Which question it is, so a new one starts afresh and the same one keeps what was typed, the screens closed meanwhile too. */
    question: UInt = 0u,
    example: String = "",
    hint: String? = null,
    number: Boolean = false,
    /** When it asks for a day, the day a calendar beside the line opens on. */
    day: String? = null,
    /** Whether it asks for a time of day, so a clock beside the line fills it. */
    time: Boolean = false,
    /** When the answer is in the filter language, the core that completes it. */
    completing: Pair<Core, dev.emassey0135.lumenna.app.Syntax>? = null,
    /** Why the last answer was refused, and how many refusals there have been, so each is said. */
    refusal: String? = null,
    refusals: UInt = 1u,
    /** Whether it is a secret: hidden as it is typed, and never saved with the screens. */
    secret: Boolean = false,
    dismiss: () -> Unit,
    done: (String) -> Unit,
) {
    val starting = { mutableStateOf(TextFieldValue(initial, TextRange(initial.length))) }
    var text by if (secret) remember(question) { starting() } else rememberSaveable(question.toInt(), stateSaver = TextFieldValue.Saver) { starting() }
    val focus = remember { FocusRequester() }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = {
          Column {
            if (completing != null) {
                CompletingField(
                    core = completing.first,
                    syntax = completing.second,
                    label = label,
                    example = example,
                    value = text,
                    onValueChange = { text = it },
                    onSubmit = { done(text.text) },
                    focus = focus,
                    hint = hint,
                    refusal = refusal,
                )
            } else OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                label = { Text(label) },
                placeholder = { if (example.isNotEmpty()) Text(example) },
                supportingText = hint?.let { { Text(it) } },
                isError = refusal != null,
                keyboardOptions = KeyboardOptions(
                    keyboardType = when {
                        secret -> KeyboardType.Password
                        number -> KeyboardType.Number
                        else -> KeyboardType.Text
                    },
                    imeAction = ImeAction.Done,
                ),
                visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardActions = KeyboardActions(onDone = { done(text.text) }),
                modifier = Modifier.fillMaxWidth().focusRequester(focus).refused(refusal),
            )
            refusal?.let { Refusal(it, refusals) }
            // A question that asks for a day or a time has a calendar or a clock beside its line,
            // filling it.
            val fill = { picked: String -> text = TextFieldValue(picked, TextRange(picked.length)) }
            if (day != null) ChooseDay(text.text, from = day, picked = fill)
            if (time) ChooseTime(text.text, picked = fill)
          }
        },
        confirmButton = { TextButton(modifier = Target, onClick = { done(text.text) }) { Text(action) } },
        dismissButton = { TextButton(modifier = Target, onClick = dismiss) { Text(appWords.quickAdd.cancel) } },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}


/** A field whose line was refused for [reason], which TalkBack says as its error. */
fun Modifier.refused(reason: String?): Modifier = if (reason == null) this else semantics { error(reason) }

/**
 * Why what was typed was refused, said politely as it appears, and again each time it is refused
 * again ([count], the view's `refusals`): TalkBack says a live region only when its words change,
 * so every other refusal ends in a character that says nothing.
 */
@Composable
fun Refusal(reason: String, count: UInt, modifier: Modifier = Modifier) {
    Text(
        if (count % 2u == 0u) "$reason\u200B" else reason,
        color = MaterialTheme.colorScheme.error,
        modifier = modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
    )
}

/**
 * A choice among a few, the one chosen selected: a row each, one TalkBack stop saying "radio
 * button" and whether it is chosen. A colour's is marked with its [Swatch], which its name says.
 */
@Composable
fun RadioChoices(options: List<Choice>, chosen: String, choose: (String) -> Unit) {
    Column(Modifier.selectableGroup()) {
        options.forEach { option ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .selectable(chosen == option.id, role = Role.RadioButton) { choose(option.id) }
                    .padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = chosen == option.id, onClick = null)
                option.swatch?.let { SwatchDot(it, Modifier.padding(start = 12.dp)) }
                Text(option.title, Modifier.padding(start = 12.dp))
            }
        }
    }
}

/**
 * Choosing one of many, narrowed by typing: a task to wait for or to go under, a block to put
 * a task in. What is offered is the core's, and never empty: when there is nothing, the core
 * says why instead. Each choice is one TalkBack stop, said as "Deep work, 9:00 AM to 11:00 AM".
 */
@Composable
fun Choose(title: String, choices: List<Option>, yes: String, dismiss: () -> Unit, chosen: (Option) -> Unit) {
    var narrow by remember { mutableStateOf("") }
    // Narrowed, a level is said where it changes among what is left: the core's against the
    // whole list no longer follows the choice before.
    val shown = remember(choices, narrow) {
        if (narrow.isBlank()) choices
        else choices.filter { it.title.contains(narrow, ignoreCase = true) || it.detail.contains(narrow, ignoreCase = true) }.leveled()
    }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = {
            Column {
                if (choices.size > 6) {
                    OutlinedTextField(
                        value = narrow,
                        onValueChange = { narrow = it },
                        label = { Text(appWords.quickAdd.filter) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                if (shown.isEmpty()) {
                    Text(appWords.nothingToChoose, Modifier.padding(vertical = 12.dp))
                }
                LazyColumn(
                    Modifier
                        .heightIn(max = 360.dp)
                        .semantics { collectionInfo = CollectionInfo(shown.size, 1) },
                ) {
                    itemsIndexed(shown, key = { _, choice -> choice.key }) { index, choice ->
                        Column(
                            Modifier
                                .fillMaxWidth()
                                // TalkBack says what choosing it does: "double-tap to move".
                                .clickable(role = Role.Button, onClickLabel = yes) { chosen(choice) }
                                .semantics(mergeDescendants = true) {
                                    collectionItemInfo = CollectionItemInfo(index, 1, 0, 1)
                                }
                                .padding(start = (16 * choice.depth).dp, top = 12.dp, bottom = 12.dp),
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                // A colour's mark beside its name, which says it.
                                choice.swatch?.let { SwatchDot(it, Modifier.padding(end = 12.dp)) }
                                Text(choice.title, style = MaterialTheme.typography.bodyLarge)
                            }
                            // The level where it changes, as a tree's rows say it: the indent says nothing aloud.
                            val detail = detailOf(choice)
                            if (detail.isNotEmpty()) {
                                Text(detail, style = MaterialTheme.typography.bodyMedium, color = quiet())
                            }
                            // Why it is offered, as its description: a line of its own, never its name.
                            if (choice.reason.isNotEmpty()) {
                                Text(choice.reason, style = MaterialTheme.typography.bodyMedium, color = quiet())
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(modifier = Target, onClick = dismiss) { Text(appWords.quickAdd.cancel) } },
    )
}

/** A yes-or-no question before something that cannot be taken back. */
@Composable
fun Confirm(
    title: String,
    message: String,
    action: String,
    dismiss: () -> Unit,
    destructive: Boolean = false,
    confirmed: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = { Text(message) },
        confirmButton = {
            TextButton(modifier = Target, onClick = confirmed) {
                Text(action, color = if (destructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified)
            }
        },
        dismissButton = { TextButton(modifier = Target, onClick = dismiss) { Text(appWords.quickAdd.cancel) } },
    )
}
