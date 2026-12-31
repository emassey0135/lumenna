package dev.emassey0135.lumenna

import android.Manifest
import android.os.Build
import androidx.compose.ui.test.IdlingResource
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.performScrollToNode
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.Answer
import dev.emassey0135.lumenna.app.NewBlock
import dev.emassey0135.lumenna.app.Question
import dev.emassey0135.lumenna.app.ReplanPins
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.Side

// What the tests seed with and wait on.

/** A block as the tests add one, the rest as a new block's form leaves it: BoltFFI's records have no defaults. */
fun newBlock(title: String, at: String, minutes: UInt, date: String?, kind: String, repeat: String?) =
    NewBlock(
        title = title, at = at, minutes = minutes, date = date, kind = kind, repeat = repeat,
        days = null, dayMinutes = null, location = null, travelMinutes = null, link = null,
        notes = null, acceptsTasks = null, countsCapacity = null, anchored = null, minMinutes = null,
        taskFilter = null, until = null, colour = null, hours = null, emoji = null, fields = null,
    )

/** No pins: the day proposed as it stands. */
val noPins = ReplanPins(emptyList(), emptyList(), emptyList(), emptyList())

/**
 * The app as Compose's test rule waits on it: busy while the store works or a turn is on its
 * way to the screen, so no test looks at the screen between what it did and the app's answer.
 */
fun stillApp(core: Core) = object : IdlingResource {
    override val isIdleNow: Boolean get() = core.still
}

/** The answer that does what [question] asks before doing: its first choice, else Yes. */
internal fun confirming(question: Question): Answer = when (question) {
    is Question.Choose -> Answer.Picked(question.answers.first().id, null)
    else -> Answer.Yes
}

/** What another app or process does to [project] in [directory]'s store: [key] on its row in the sidebar, and the [answer] to what it asks. */
internal fun ComposeTestRule.elsewhere(directory: java.io.File, project: String, key: String, answer: (Question) -> Answer) {
    val other = Core(directory)
    waitUntil(5_000) { other.still && other.app.view.value?.sidebar?.isNotEmpty() == true }
    runOnIdle {
        val held = other.app.view.value!!.sidebar.first { it.title == project }
        other.app.send(ShellEvent.KeyOn(ActingOn.Held(Side.SIDEBAR, held.key), key))
    }
    waitUntil(5_000) { other.still && other.app.view.value!!.asking != null }
    runOnIdle { other.app.send(ShellEvent.Answer(answer(other.app.view.value!!.asking!!.question))) }
    waitUntil(5_000) { other.still && other.app.view.value!!.sidebar.none { it.title == project } }
}

/** Notifications allowed, which nothing had to be asked for before Android 13. */
internal fun allowNotifications() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val instrumentation = InstrumentationRegistry.getInstrumentation()
    instrumentation.uiAutomation.grantRuntimePermission(instrumentation.targetContext.packageName, Manifest.permission.POST_NOTIFICATIONS)
}

/** The one row [matching], a list brought to it first where it is further down: a list draws only the rows on the screen. */
internal fun ComposeTestRule.rowInView(matching: SemanticsMatcher): SemanticsNodeInteraction {
    if (onAllNodes(matching).fetchSemanticsNodes().isEmpty()) {
        onAllNodes(hasScrollToNodeAction()).fetchSemanticsNodes().indices.firstOrNull { at ->
            runCatching { onAllNodes(hasScrollToNodeAction())[at].performScrollToNode(matching) }.isSuccess
        }
        waitForIdle()
    }
    return onNode(matching)
}
