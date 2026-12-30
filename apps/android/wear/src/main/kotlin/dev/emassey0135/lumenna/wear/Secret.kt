package dev.emassey0135.lumenna.wear

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.Dialog
import androidx.wear.compose.material3.LocalContentColor
import androidx.wear.compose.material3.LocalTextStyle
import androidx.wear.compose.material3.MaterialTheme
import androidx.wear.compose.material3.Text
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.app.Asking
import dev.emassey0135.lumenna.app.Question

/**
 * A question whose answer is a secret ([Asking.secret]), over everything: a field of the watch's own,
 * hidden as it is typed, since the system's input screen shows what is entered, offers to hear it and
 * learns from it. A refusal is said in it, and what was typed is kept until it closes and nowhere else.
 */
@Composable
fun SecretDialog(core: Core, asking: Asking, question: Question.Text, dismissed: () -> Unit, answered: (String) -> Unit) {
    val view by core.app.view.collectAsState()
    // Why it was refused, said each time: focus is on the button that sent it, or gone with the keyboard.
    val refusals = view?.refusals ?: 0u
    var refused by remember(asking.number) { mutableStateOf(refusals) }
    LaunchedEffect(refusals) {
        if (refusals != refused) asking.refusal?.let(core::say)
        refused = refusals
    }
    val typed = remember(asking.number) { TextFieldState() }
    val answer = { answered(typed.text.toString()) }
    Dialog(visible = true, onDismissRequest = dismissed) {
        WearList {
            item { Heading(question.title) }
            asking.refusal?.let { refusal -> item { Text(refusal, color = MaterialTheme.colorScheme.error) } }
            item {
                BasicSecureTextField(
                    state = typed,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
                        .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(24.dp))
                        .padding(horizontal = 16.dp, vertical = 12.dp)
                        .semantics {
                            contentDescription = question.label
                            asking.refusal?.let { error(it) }
                        },
                    textStyle = LocalTextStyle.current.copy(color = LocalContentColor.current),
                    cursorBrush = SolidColor(LocalContentColor.current),
                    onKeyboardAction = { answer() },
                )
            }
            if (question.hint.isNotEmpty()) item { Text(question.hint) }
            item { Button(onClick = answer, modifier = Modifier.fillMaxWidth(), label = { Text(question.yes) }) }
        }
    }
}
