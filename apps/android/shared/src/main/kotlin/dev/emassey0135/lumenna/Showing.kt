package dev.emassey0135.lumenna

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import dev.emassey0135.lumenna.app.BlockEvent
import dev.emassey0135.lumenna.app.ProposalEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.Typing

/**
 * Whether a screen going away is only being laid out elsewhere, as when a phone turned on its side
 * shows it beside its list: what the app has open for it stays open.
 */
val LocalMoving = staticCompositionLocalOf<() -> Boolean> { { false } }

/**
 * A screen showing something the app has open — a proposal, a reminder list, the block form —
 * goes [back] once the app lets it go, having shown it; and leaving the screen gives it up in
 * the app ([close]) while [stillOpen]. The same on the phone and the watch.
 */
@Composable
fun ShowingApp(open: Boolean, stillOpen: () -> Boolean, back: () -> Unit, close: () -> Unit) {
    var shown by remember { mutableStateOf(false) }
    LaunchedEffect(open) { if (open) shown = true else if (shown) back() }
    val moving = LocalMoving.current
    DisposableEffect(Unit) { onDispose { if (stillOpen() && !moving()) close() } }
}

/** Replan from Now's or Plan the Day's screen, on the app's proposal. */
@Composable
fun ShowingProposal(app: AppModel, back: () -> Unit) {
    val view by app.view.collectAsState()
    ShowingApp(
        open = view?.proposal != null,
        stillOpen = { app.view.value?.proposal != null },
        back = back,
        close = { app.send(ShellEvent.Proposal(ProposalEvent.Close)) },
    )
}

/** A reminder list's screen, on the app's open list. */
@Composable
fun ShowingReminders(app: AppModel, back: () -> Unit) {
    val view by app.view.collectAsState()
    ShowingApp(
        open = view?.reminders != null,
        stillOpen = { app.view.value?.reminders != null },
        back = back,
        close = { app.send(ShellEvent.CloseReminders) },
    )
}

/**
 * Quick add's screen, on the app's line: opened with the screen, which goes [back] once the
 * line is added and let go, and leaving the screen lets it go. Whether the app has it open.
 */
@Composable
fun ShowingLine(app: AppModel, back: () -> Unit): Boolean {
    val view by app.view.collectAsState()
    // Unless it is open already: the app opened it, or this is the screen moved, its line kept.
    LaunchedEffect(Unit) { if (app.view.value?.line == null) app.send(ShellEvent.Typing(Typing.Open)) }
    ShowingApp(
        open = view?.line != null,
        stillOpen = { app.view.value?.line != null },
        back = back,
        close = { app.send(ShellEvent.Typing(Typing.Close)) },
    )
    return view?.line != null
}

/** The block form's screen, on the app's open form. */
@Composable
fun ShowingBlockForm(app: AppModel, back: () -> Unit) {
    val view by app.view.collectAsState()
    ShowingApp(
        open = view?.blockForm != null,
        stillOpen = { app.view.value?.blockForm != null },
        back = back,
        close = { app.send(ShellEvent.Block(BlockEvent.Cancel)) },
    )
}
