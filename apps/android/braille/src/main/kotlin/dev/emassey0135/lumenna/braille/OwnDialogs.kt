package dev.emassey0135.lumenna.braille

import dev.emassey0135.lumenna.ReminderAccess
import dev.emassey0135.lumenna.app.ControlSends
import dev.emassey0135.lumenna.app.ControlShown
import dev.emassey0135.lumenna.app.ControlType
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.DialogShown
import dev.emassey0135.lumenna.app.Due
import dev.emassey0135.lumenna.app.NotificationWords
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.PairingWords
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.appWords

// The few dialogs the core does not describe, since what they are about is Android's or the
// device's, built here as the core's own records so that each app works them as every other dialog.

/** A control of a braille shell's own. A button's is the shell's to do, named by its [key]. */
fun ownControl(
    key: String,
    kind: ControlType,
    label: String = "",
    value: String = "",
    hint: String = "",
    letter: String = "",
    default: Boolean = false,
    cancel: Boolean = false,
    sends: ControlSends = if (kind == ControlType.TEXT) ControlSends.Nothing else ControlSends.Shell(key),
): ControlShown = ControlShown(
    key = key, kind = kind, label = label, value = value, hint = hint, example = "", options = emptyList(), selected = null,
    // Read in the device's roles, label and value apart: its line as a row is never asked for.
    checked = false, `field` = null, syntax = null, letter = letter, asks = false, default = default, cancel = cancel,
    sends = sends, line = "", optionLines = emptyList(),
)

/** A line to read. */
fun ownText(key: String, value: String): ControlShown = ownControl(key, ControlType.TEXT, value = value)

/** What Android holds reminders back by: background use restricted, not allowed to come to the front. */
data class HeldBack(val background: Boolean, val front: Boolean) {
    val any: Boolean get() = background || front
}

/** The buttons these dialogs leave to the shell, by their keys. */
object OwnButtons {
    const val ALLOW_NOTIFICATIONS = "allow-notifications"
    const val ALLOW_EXACT = "allow-exact"
    const val ALLOW_BACKGROUND = "allow-background"
    const val ALLOW_FRONT = "allow-front"
    const val NOT_NOW = "not-now"
}

/** What holds reminders back, in the core's words, each with its button to where it is allowed. */
private fun heldBackControls(held: HeldBack, words: NotificationWords): List<ControlShown> = buildList {
    if (held.background) {
        add(ownText("held-back", words.heldBack))
        add(ownControl(OwnButtons.ALLOW_BACKGROUND, ControlType.BUTTON, words.allowBackground))
    }
    if (held.front) {
        add(ownText("not-in-front", words.notInFront))
        add(ownControl(OwnButtons.ALLOW_FRONT, ControlType.BUTTON, words.allowFront))
    }
}

/**
 * Asked once as the app opens, over Home: what holds its reminders back, and Not Now. Reminders are
 * often added by themselves, so the Reminders page alone is not enough; after it only that page says
 * so. It opens on the control at [focus], as each device's own dialogs do.
 */
fun heldBackDialog(held: HeldBack, focus: Int, words: NotificationWords = appWords.notifications): DialogShown {
    val controls = heldBackControls(held, words)
    val first = controls.firstOrNull { it.kind == ControlType.BUTTON }?.key
    return DialogShown(
        id = "held-back", title = words.channel, prompt = words.channel,
        controls = controls.map { if (it.key == first) it.copy(default = true) else it } +
            ownControl(OwnButtons.NOT_NOW, ControlType.BUTTON, words.notNow, cancel = true),
        focus = focus.toUInt(), cancel = emptyList(),
    )
}

/**
 * Whether the words both devices show match, asked over whatever is shown: null while the app asks
 * nothing. Its [DialogShown.id] is of the question's number, so that a new one is a new dialog, and
 * its answers carry that number: one pressed as another question comes is not to that one. It opens
 * on the control at [focus], the words or the no, never the yes, which Enter alone would press;
 * what it says first is the whole question, unless it opens on the words themselves.
 */
fun pairingQuestion(pairing: PairingView?, words: PairingWords, focus: Int): DialogShown? {
    val matching = pairing?.matching ?: return null
    val answer = { key: String, label: String, matched: Boolean ->
        val event = ShellEvent.Devices(DevicesEvent.Pair(PairEvent.Answer(pairing.number, matched)))
        ownControl(key, ControlType.BUTTON, label, sends = ControlSends.Press(listOf(event)))
    }
    return DialogShown(
        id = "question:pairing:${pairing.number}", title = words.matchTitle,
        prompt = if (focus == 0) words.matchTitle else pairing.question ?: matching,
        controls = listOf(ownText("match", matching), answer("yes", words.matchYes, true), answer("no", words.matchNo, false)),
        focus = focus.toUInt(), cancel = emptyList(),
    )
}

/**
 * This device's pairing [code] a group to a line, its letters apart, so that speech says each letter
 * and a person gives it to the other device a group at a time.
 */
fun codeGroups(code: String): List<String> = code.split('-').map { it.toList().joinToString(" ") }

/** What Android allows reminders, after the Reminders page's own controls: Android's, so the shell's to add. */
fun reminderControls(access: ReminderAccess, front: Boolean, words: NotificationWords = appWords.notifications): List<ControlShown> = buildList {
    if (!access.notifications) {
        add(ownText("notifications-off", words.off))
        add(ownControl(OwnButtons.ALLOW_NOTIFICATIONS, ControlType.BUTTON, words.allow))
    }
    if (!access.exact) {
        add(ownText("exact-late", words.late))
        if (access.grantExact != null) add(ownControl(OwnButtons.ALLOW_EXACT, ControlType.BUTTON, words.allowExact))
    }
    addAll(heldBackControls(HeldBack(!access.background, !front), words))
}

/**
 * A reminder that has just gone off, as each device's own alarm is said: a dialog named by the
 * reminder, its message to read, then its buttons in the core's order and words with their letters,
 * each handed back by its id. It opens on the control at [focus], the message or the first button.
 */
fun ringingDialog(due: Due, focus: Int): DialogShown {
    val buttons = due.buttons.map { ownControl(it.id, ControlType.BUTTON, it.title, letter = it.letter) }
    return DialogShown(
        id = "ringing:${due.id}", title = due.title, prompt = due.title,
        controls = listOf(ownText("message", due.text)) + buttons,
        focus = focus.coerceAtMost(buttons.size).toUInt(), cancel = emptyList(),
    )
}
