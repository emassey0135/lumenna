package dev.emassey0135.lumenna.wear

import dev.emassey0135.lumenna.RowFocus
import dev.emassey0135.lumenna.rowKey
import androidx.compose.ui.focus.focusRequester
import android.app.RemoteInput
import android.content.Intent
import android.view.inputmethod.EditorInfo
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.wear.compose.material3.LocalContentColor
import dev.emassey0135.lumenna.EmojiMark
import dev.emassey0135.lumenna.app.Swatch
import dev.emassey0135.lumenna.colour
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.wear.compose.material3.Button
import androidx.wear.compose.material3.ListHeader
import androidx.wear.compose.material3.Text
import androidx.wear.input.RemoteInputIntentHelper
import androidx.wear.input.wearableExtender
import dev.emassey0135.lumenna.RowAction

/**
 * Asking for a line of text. On a watch there is no text field: the system's own input screen
 * takes it — voice, the keyboard, handwriting — and hands it back, or [cancelled] when the
 * person backs out of it. A test provides its own.
 */
fun interface TextEntry {
    fun ask(label: String, cancelled: () -> Unit, answered: (String) -> Unit)

    /** Asks with nothing to say when it is backed out of. */
    fun ask(label: String, answered: (String) -> Unit) = ask(label, {}, answered)

    /**
     * Asks for an emoji (a task's or block's Emoji field, a project's Emoji): the one line whose
     * input screen offers the watch's emoji, which every other line leaves out.
     */
    fun askEmoji(label: String, cancelled: () -> Unit, answered: (String) -> Unit) = ask(label, cancelled, answered)

    /**
     * Asks for what [to] names, which is kept while Wear OS has the app's screens closed behind the
     * input screen: the answer is then given there ([deliver]), with nothing left to call.
     */
    fun askFor(to: AnswerTo, label: String, emoji: Boolean = false, cancelled: () -> Unit = {}, answered: (String) -> Unit) =
        if (emoji) askEmoji(label, cancelled, answered) else ask(label, cancelled, answered)

    /** Whether what [to] names was answered as the screens came back, so it is not asked for again: true once. */
    fun answeredAlready(to: AnswerTo): Boolean = false
}

/** What a line from the input screen answers, by names alone, so it outlives the screen that asked. */
data class AnswerTo(val what: What, val of: String = "", val key: String = "") {
    /**
     * The app's open question, [of] its number; quick add's line, after what it held ([of]); a field
     * ([key]) of the task [of]; the setting [key]; or the code of the device to pair with.
     */
    enum class What { QUESTION, LINE, FIELD, SETTING, CODE }

    companion object {
        val Saver = androidx.compose.runtime.saveable.listSaver<androidx.compose.runtime.MutableState<AnswerTo?>, String>(
            save = { it.value?.let { to -> listOf(to.what.name, to.of, to.key) }.orEmpty() },
            restore = { kept -> mutableStateOf(kept.takeIf { it.size == 3 }?.let { (what, of, key) -> AnswerTo(What.valueOf(what), of, key) }) },
        )
    }
}

val LocalTextEntry = compositionLocalOf<TextEntry?> { null }

private const val KEY = "lumenna-text"

/**
 * The system's input screen, as the app asks for text: `null` in a test, which provides one.
 * [deliver] takes what was answered once the screens that asked are gone, null when backed out of.
 */
@Composable
fun rememberSystemTextEntry(deliver: (AnswerTo, String?) -> Unit): TextEntry {
    val asked = rememberSaveable(saver = AnswerTo.Saver) { mutableStateOf(null) }
    val delivered = remember { mutableStateOf<AnswerTo?>(null) }
    val waiting = remember { mutableStateOf<Pair<() -> Unit, (String) -> Unit>?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val text = result.data?.let { RemoteInput.getResultsFromIntent(it) }?.getCharSequence(KEY)?.toString()
        val to = asked.value
        asked.value = null
        val (cancelled, answered) = waiting.value ?: return@rememberLauncherForActivityResult to?.let {
            delivered.value = it
            deliver(it, text)
        } ?: Unit
        waiting.value = null
        if (text != null) answered(text) else cancelled()
    }
    return remember {
        fun launch(label: String, emoji: Boolean, cancelled: () -> Unit, answered: (String) -> Unit, to: AnswerTo? = null) {
            waiting.value = cancelled to answered
            asked.value = to
            val input = RemoteInput.Builder(KEY).setLabel(label).wearableExtender {
                setEmojisAllowed(emoji)
                setInputActionType(EditorInfo.IME_ACTION_DONE)
            }.build()
            val intent: Intent = RemoteInputIntentHelper.createActionRemoteInputIntent()
            RemoteInputIntentHelper.putRemoteInputsExtra(intent, listOf(input))
            launcher.launch(intent)
        }
        object : TextEntry {
            override fun ask(label: String, cancelled: () -> Unit, answered: (String) -> Unit) = launch(label, false, cancelled, answered)
            override fun askEmoji(label: String, cancelled: () -> Unit, answered: (String) -> Unit) = launch(label, true, cancelled, answered)
            override fun askFor(to: AnswerTo, label: String, emoji: Boolean, cancelled: () -> Unit, answered: (String) -> Unit) =
                launch(label, emoji, cancelled, answered, to)
            override fun answeredAlready(to: AnswerTo): Boolean {
                val same = delivered.value?.let { it.what == to.what && (it.what == AnswerTo.What.LINE || it == to) } == true
                if (same) delivered.value = null
                return same
            }
        }
    }
}

/**
 * A row: its title, then what is said of it, one stop for TalkBack, with its actions as the
 * row's custom actions and, for touch, on a long press. As on the phone, the title comes
 * first and is never abbreviated: one description, title then [state] (else [detail]). As a
 * state description of its own, TalkBack said the state before the title.
 */
@Composable
fun RowButton(
    title: String,
    detail: String? = null,
    state: String? = null,
    actions: List<RowAction> = emptyList(),
    onLongClick: (() -> Unit)? = null,
    /** The row's key, and its list's landing (`rememberLanding`), for focus put back on it. */
    key: String? = null,
    focus: RowFocus? = null,
    /** A project's, label's or block's colour, drawn as the button's icon beside its name. */
    swatch: Swatch? = null,
    /** Its emoji, the core's, drawn before the title and never said ([EmojiMark]). */
    emoji: String? = null,
    /** Whether it heads the rows beneath it (a list's group, as the time report's weeks). */
    heading: Boolean = false,
    onClick: () -> Unit,
) {
    Button(
        onClick = onClick,
        onLongClick = onLongClick,
        icon = swatch?.let { { SwatchDot(it) } },
        modifier = Modifier.fillMaxWidth()
            .then(if (key != null && focus != null) Modifier.focusRequester(focus.requester(key)) else Modifier)
            .semantics {
                if (key != null) rowKey = key
                if (heading) heading()
                contentDescription = listOfNotNull(title, state ?: detail).filter { it.isNotEmpty() }.joinToString(", ")
                if (actions.isNotEmpty()) customActions = actions.map { action -> CustomAccessibilityAction(action.name) { action.run(); true } }
            },
        label = {
            if (emoji == null) Text(title)
            else Row(verticalAlignment = Alignment.CenterVertically) {
                EmojiMark(emoji, Modifier.padding(end = 6.dp), size = 18.sp, color = LocalContentColor.current)
                Text(title)
            }
        },
        secondaryLabel = detail?.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
    )
}

/**
 * A colour's mark beside a name ([Swatch]): a dot in the core's value for a dark background,
 * which a watch always has. Nothing for TalkBack, which the name and its line already tell.
 */
@Composable
fun SwatchDot(swatch: Swatch) {
    Box(Modifier.size(14.dp).clip(CircleShape).background(swatch.colour(dark = true)))
}

/**
 * A section's title, which TalkBack can move between by heading; [actions] are what is done to
 * what it heads, as its custom actions — the day's, on the day's heading.
 */
@Composable
fun Heading(text: String, actions: List<RowAction> = emptyList()) {
    ListHeader(modifier = Modifier.semantics {
        heading()
        if (actions.isNotEmpty()) customActions = actions.map { action -> CustomAccessibilityAction(action.name) { action.run(); true } }
    }) { Text(text) }
}
