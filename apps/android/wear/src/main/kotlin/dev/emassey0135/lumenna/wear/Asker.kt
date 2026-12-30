package dev.emassey0135.lumenna.wear

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.Option
import dev.emassey0135.lumenna.dayOf
import dev.emassey0135.lumenna.app.ActionKind
import dev.emassey0135.lumenna.app.promptOf
import dev.emassey0135.lumenna.app.Answer
import dev.emassey0135.lumenna.app.Question
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.Typing
import dev.emassey0135.lumenna.TextOffsets
import dev.emassey0135.lumenna.option
import dev.emassey0135.lumenna.pairing
import kotlinx.coroutines.flow.first
import dev.emassey0135.lumenna.appWords

/**
 * The question the app has open (`ViewModel.asking`), asked the watch's way: Wear's AlertDialog
 * for a confirmation, a list to choose from for a pick or a choice of answers, and the system's
 * input screen for a line of text. A length is chosen from the lengths a sitting usually takes,
 * as typing one on a watch is slow, or said or typed when none of them is it. Each question is asked once as it opens, and again when an
 * answer was refused, the app saying why; giving one up tells the app. A task's form is its own
 * screen.
 */
@Composable
fun WearQuestions(core: Core, navigator: Navigator, entry: TextEntry?) {
    val app = core.app
    val view by app.view.collectAsState()
    val asking = view?.asking
    // A question that asks for a day, answered from the watch's calendar: the day it opens on.
    var calendar by remember { mutableStateOf<String?>(null) }
    calendar?.let { from ->
        DayDialog(true, dayOf("", from), dismissed = {
            calendar = null
            app.send(ShellEvent.Cancel)
        }) { day ->
            calendar = null
            app.send(ShellEvent.Answer(Answer.Text(day)))
        }
    }
    val secret = asking?.question as? Question.Text
    if (asking?.secret == true && secret != null) {
        SecretDialog(core, asking, secret, dismissed = { app.send(ShellEvent.Cancel) }) { app.send(ShellEvent.Answer(Answer.Text(it))) }
        return
    }
    // Refused again for the same reason, it is asked again all the same.
    val refusals = if (asking == null) 0u else view?.refusals ?: 0u
    LaunchedEffect(asking?.number, asking?.action?.kind, asking?.action?.target, asking?.question, asking?.choices, asking?.refusal, refusals) {
        val asked = asking ?: return@LaunchedEffect
        val to = AnswerTo(AnswerTo.What.QUESTION, asked.number.toString())
        // Answered while the screens were closed behind the input screen, and not refused since.
        if (asked.refusal == null && entry?.answeredAlready(to) == true) return@LaunchedEffect
        val action = asked.action
        val cancel = { app.send(ShellEvent.Cancel) }
        // Asked again after a refusal, the input screen's label says why first: on the
        // watch's own screen behind it, the reason was never seen.
        val label = { title: String -> promptOf(listOfNotNull(asked.refusal, title)) }
        val answer = { given: Answer -> app.send(ShellEvent.Answer(given)) }
        when (val question = asked.question) {
            Question.Immediate -> {}
            Question.Form -> {
                // Only a task's is the shell's to open (Edit, and a sitting's Edit task).
                if (action != null) navigator.open(Screen.Task(action.target))
                cancel()
            }
            is Question.Confirm -> navigator.confirm(
                question.title, question.message, question.yes, dismissed = cancel,
            ) { answer(Answer.Yes) }
            is Question.Text -> {
                // How long, chosen from the usual lengths the app offers with the question: a
                // sitting's planned length, minutes logged, the length a pick asks once
                // something is picked. Each answers in the core's own words for it.
                if (asked.lengths.isNotEmpty()) {
                    // Any other is said or typed, after the usual ones.
                    val lengths = asked.lengths.map(::option) + Option("line", question.label)
                    navigator.choose(label(question.title), lengths, cancelled = cancel) { picked ->
                        if (picked.key == "line") entry?.askFor(to, label(question.title), cancelled = cancel) { answer(Answer.Text(it)) } else answer(Answer.Text(picked.key))
                    }
                } else if (asked.day != null) {
                    // A day: the line first, said or typed, then the watch's own calendar.
                    val from = asked.day
                    navigator.choose(question.title, listOf(Option("line", question.label), Option("calendar", appWords.picker.day)), cancelled = cancel) { way ->
                        if (way.key == "calendar") calendar = from else entry?.askFor(to, label(question.title), cancelled = cancel) { answer(Answer.Text(it)) }
                    }
                } else if (action?.kind == ActionKind.EMOJI) {
                    // A project's emoji, from the input screen that offers the watch's emoji.
                    entry?.askFor(to, label(question.title), emoji = true, cancelled = cancel) { answer(Answer.Text(it)) }
                } else {
                    // Backing out of the input screen gives the question up, as Cancel would.
                    entry?.askFor(to, label(question.title), cancelled = cancel) { answer(Answer.Text(it)) }
                }
            }
            is Question.Pick -> asked.choices?.let { offered ->
                val worded = app.lines.value?.choices.orEmpty()
                val options = offered.choices.mapIndexed { index, choice -> worded.getOrNull(index)?.let { option(choice, it) } ?: option(choice) }
                navigator.choose(question.title, options, cancelled = cancel) { picked ->
                    answer(Answer.Picked(picked.key, null))
                }
            }
            is Question.Choose -> navigator.choose(
                question.title,
                question.answers.map(::option),
                question.message,
                cancelled = cancel,
            ) { picked -> answer(Answer.Picked(picked.key, null)) }
        }
    }
}

/**
 * Gives the app what the input screen answered ([text], null when backed out of) once Wear OS has
 * closed the screen that asked: the question still open, quick add's line, a task's field, whose
 * form opens on it, a setting, or a pairing code, joined with as this device called [name]. A question goes with the app itself, when that was closed too.
 */
suspend fun deliver(core: Core, navigator: Navigator, name: String, to: AnswerTo, text: String?) {
    val app = core.app
    if (to.what == AnswerTo.What.QUESTION) {
        if (app.view.value?.asking?.number?.toString() == to.of) app.send(text?.let { ShellEvent.Answer(Answer.Text(it)) } ?: ShellEvent.Cancel)
        return
    }
    if (text == null) return
    // The app may be starting: what follows needs its store read.
    app.view.first { it?.sidebar?.isNotEmpty() == true }
    when (to.what) {
        AnswerTo.What.LINE -> {
            if (app.view.value?.line == null) app.send(ShellEvent.Typing(Typing.Open))
            val line = if (to.of.isEmpty()) text else "${to.of.trimEnd()} ${text.trim()}"
            app.send(ShellEvent.Typing(Typing.Text(line, TextOffsets.bytes(line.length, line))))
        }
        AnswerTo.What.FIELD -> {
            app.send(ShellEvent.Details(DetailsEvent.Show(to.of)))
            app.send(ShellEvent.Details(DetailsEvent.Field(to.key, text)))
            // Its form is there already, opened again with the rest of the screens.
            if (navigator.current() != Screen.Task(to.of)) navigator.open(Screen.Task(to.of))
        }
        AnswerTo.What.SETTING -> {
            app.send(ShellEvent.Settings(SettingsEvent.Open))
            app.send(ShellEvent.Settings(SettingsEvent.Set(to.key, text.trim())))
        }
        AnswerTo.What.CODE -> {
            app.send(ShellEvent.PairingAs(appWords.thisDevice, true))
            app.send(ShellEvent.Devices(DevicesEvent.Show))
            // Always one of its own: what was open went with the screen that asked.
            pairing(null, name, PairEvent.Code(text), PairEvent.Join).forEach(app::send)
            if (navigator.current() != Screen.Devices) navigator.open(Screen.Devices)
        }
        AnswerTo.What.QUESTION -> {}
    }
}
