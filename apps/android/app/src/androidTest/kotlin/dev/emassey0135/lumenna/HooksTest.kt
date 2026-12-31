package dev.emassey0135.lumenna

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.accessibility.enableAccessibilityChecks
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.core.content.ContextCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.AutomationGiven
import java.io.File
import java.util.UUID
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** What only Android does for this device's hooks (`Hooks`), and one set up on the Settings page and set off. */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class HooksTest {
    @get:Rule
    val rule = createComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val notifications = context.getSystemService(NotificationManager::class.java)
    private lateinit var directory: File
    private lateinit var core: Core

    @Before
    fun open() {
        allowNotifications()
        directory = File(context.cacheDir, "hooks-${UUID.randomUUID()}")
        core = Core(directory, hooks = Hooks(context))
        rule.registerIdlingResource(stillApp(core))
        Clock.update(context)
    }

    @After
    fun close() {
        notifications.cancelAll()
        core.stopSyncing()
        directory.deleteRecursively()
    }

    private fun shown() = notifications.activeNotifications.filter { it.notification.channelId == Hooks.CHANNEL }

    private fun alarm(): PendingIntent? = PendingIntent.getBroadcast(
        context, 0, Intent(context, ReminderReceiver::class.java).setAction(Hooks.LOOK),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
    )

    private fun choose(text: String) {
        val node = rule.onNode(hasText(text) and hasClickAction())
        rule.waitUntil(5_000) { rule.onAllNodes(hasText(text) and hasClickAction()).fetchSemanticsNodes().isNotEmpty() }
        runCatching { node.performScrollTo() }
        node.performClick()
        rule.waitForIdle()
    }

    private fun openHooks() {
        rule.onNode(hasText("Settings") and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).performClick()
        rule.waitForIdle()
        rule.rowInView(SemanticsMatcher("the Hooks page") { it.config.getOrNull(RowTitle) == "Hooks" }).performClick()
        rule.waitForIdle()
    }

    /** One of what the question [asked] offers, wherever it is in the list; a tap chooses it. */
    private fun pick(asked: String, text: String) {
        rule.waitUntil(5_000) { rule.onAllNodes(hasText(asked)).fetchSemanticsNodes().isNotEmpty() }
        rule.rowInView(hasText(text) and hasClickAction()).performClick()
        rule.waitForIdle()
    }

    @Test
    fun aHookAddedInSettingsShowsItsNotificationWhenATaskIsAdded() {
        rule.enableAccessibilityChecks()
        rule.setContent { PhoneWidth { LumennaTheme { LumennaApp(core) } } }
        openHooks()
        choose("Add a hook")
        // A question at a time.
        pick("What should the hook wait for?", "A task is added")
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Only for some tasks?")).fetchSemanticsNodes().isNotEmpty() }
        choose("Continue")
        pick("What should the hook do?", "Show a notification")
        val field = rule.onNode(hasSetTextAction() and hasText("Notification"))
        field.performTextClearance()
        field.performTextInput("New: {title}")
        choose("Add hook")
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("When a task is added, show “New: {title}”", substring = true)).fetchSemanticsNodes().isNotEmpty() }

        core.device.addTask("call the bank")
        Hooks.look(context, core)
        val one = shown().single().notification
        assertEquals("New: call the bank", one.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        // Once for one thing.
        Hooks.look(context, core)
        assertEquals(1, shown().size)
    }

    @Test
    fun aMessageGoesToTheAppChosenAloneWithWhatHappenedAsText() {
        val told = LinkedBlockingQueue<Intent>()
        val listening = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                told += intent
            }
        }
        val name = "dev.emassey0135.lumenna.HOOKTEST"
        ContextCompat.registerReceiver(context, listening, IntentFilter(name), ContextCompat.RECEIVER_NOT_EXPORTED)
        try {
            val given = listOf(AutomationGiven("event", "task-added"), AutomationGiven("title", "call the bank"))
            assertNull(core.hooks!!.message(context.packageName, name, given))
            val heard = told.poll(10, TimeUnit.SECONDS)
            assertNotNull("it was received", heard)
            assertEquals(context.packageName, heard!!.`package`)
            assertEquals(listOf("task-added", "call the bank"), listOf(heard.getStringExtra("event"), heard.getStringExtra("title")))
            // Another app's is not ours to hear.
            assertNull(core.hooks!!.message("com.android.settings", name, given))
            assertNull(told.poll(1, TimeUnit.SECONDS))
        } finally {
            context.unregisterReceiver(listening)
        }
        assertEquals(appWords.hooks.appGone, core.hooks!!.message("no.such.app", name, emptyList()))
    }

    @Test
    fun theAppsOfferedAreThoseWithAnIconAndNeverLumenna() {
        val apps = core.hooks!!.apps()
        assertTrue("$apps", apps.any { it.`package` == "com.android.settings" && it.name.isNotEmpty() })
        assertFalse(apps.any { it.`package` == context.packageName })
        assertEquals(apps.size, apps.distinctBy { it.`package` }.size)
    }

    @Test
    fun theClocksNextEventWakesTheApp() {
        rule.setContent { PhoneWidth { LumennaTheme { LumennaApp(core) } } }
        openHooks()
        choose("Add a hook")
        pick("What should the hook wait for?", "Your day ends")
        pick("What should the hook do?", "Show a notification")
        rule.onNode(hasSetTextAction() and hasText("Notification")).performTextInput("Goodnight")
        choose("Continue")
        // How late is late enough to leave it out.
        choose("Add hook")
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("show “Goodnight”", substring = true)).fetchSemanticsNodes().isNotEmpty() }
        rule.waitUntil(10_000) { alarm() != null }
    }
}
