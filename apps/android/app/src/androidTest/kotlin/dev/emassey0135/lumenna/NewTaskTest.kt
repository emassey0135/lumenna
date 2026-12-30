package dev.emassey0135.lumenna

import android.content.Intent
import android.content.pm.PackageManager
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.net.toUri
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.launchShortcuts
import java.io.File
import java.util.UUID
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The ways in from outside the app: the launcher's shortcuts, the Quick Settings tile, a widget. */
@RunWith(AndroidJUnit4::class)
class NewTaskTest {
    @get:Rule
    val rule = createComposeRule()

    @Test
    fun aNewTaskRequestOpensQuickAddOverTheTaskList() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val core = Core(File(context.cacheDir, "test-${UUID.randomUUID()}"))
        rule.registerIdlingResource(stillApp(core))
        val requests = MutableStateFlow<Pair<Long, String>?>(null)
        rule.setContent { PhoneWidth { LumennaTheme { LumennaApp(core, requests) } } }
        requests.value = 1L to Launches.NEW_TASK
        rule.waitUntil(5_000) {
            rule.onAllNodes(hasSetTextAction() and hasText("Task")).fetchSemanticsNodes().isNotEmpty()
        }
        rule.onNode(hasText("New task")).assertExists()
    }

    @Test
    fun theLaunchersShortcutsAreTheCoresInItsOrderAndWords() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        Launches.publish(context)
        val given = ShortcutManagerCompat.getDynamicShortcuts(context).sortedBy { it.rank }
        assertEquals(launchShortcuts().map { it.id to it.sentence }, given.map { it.id to it.shortLabel.toString() })
        for (shortcut in given) assertEquals(shortcut.id, Launches.id(shortcut.intent))
    }

    /** The system's own resolving of what another app sends, and the quick add it opens. */
    @Test
    fun whatAnotherAppSharesOrLinksToOpensQuickAddOnIt() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val link = Intent(Intent.ACTION_VIEW, "lumenna://open/new-task?text=Call%20mum".toUri()).addCategory(Intent.CATEGORY_BROWSABLE)
        val page = Intent(Intent.ACTION_SEND).setType("text/plain")
            .putExtra(Intent.EXTRA_SUBJECT, "A page").putExtra(Intent.EXTRA_TEXT, "https://example.com/a")
        val chosen = Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain").putExtra(Intent.EXTRA_PROCESS_TEXT, "Read this")
        for (intent in listOf(link, page, chosen)) {
            val found = context.packageManager.queryIntentActivities(intent.setPackage(context.packageName), PackageManager.MATCH_DEFAULT_ONLY)
            assertEquals(intent.action, listOf(FromOutsideActivity::class.java.name), found.map { it.activityInfo.name })
        }
        assertEquals("lumenna://open/new-task?text=Call%20mum", FromOutsideActivity.link(link))
        assertEquals("lumenna://open/new-task?text=Read%20this", FromOutsideActivity.link(chosen))

        val core = Core(File(context.cacheDir, "test-${UUID.randomUUID()}"))
        rule.registerIdlingResource(stillApp(core))
        val requests = MutableStateFlow<Pair<Long, String>?>(1L to FromOutsideActivity.link(page)!!)
        rule.setContent { PhoneWidth { LumennaTheme { LumennaApp(core, requests) } } }
        rule.waitUntil(5_000) {
            rule.onAllNodes(hasSetTextAction() and hasText("A page https://example.com/a")).fetchSemanticsNodes().isNotEmpty()
        }
    }

    /** A calendar file another app has, the app asking before it is taken in, then showing its day. */
    @Test
    fun aCalendarFileAnotherAppOpensIsReadBackThenShownOnItsDay() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File(context.noBackupFilesDir, "to-save/test/invite.ics").apply { parentFile!!.mkdirs() }
        file.writeText("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a@b\r\nSUMMARY:Review\r\nDTSTART:20990108T150000\r\nDURATION:PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
        val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        val opened = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "text/calendar")
        val shared = Intent(Intent.ACTION_SEND).setType("text/calendar").putExtra(Intent.EXTRA_STREAM, uri)
        for (intent in listOf(opened, shared)) {
            val found = context.packageManager.queryIntentActivities(intent.setPackage(context.packageName), PackageManager.MATCH_DEFAULT_ONLY)
            assertEquals(intent.action, listOf(FromOutsideActivity::class.java.name), found.map { it.activityInfo.name })
            assertEquals(uri, FromOutsideActivity.file(intent))
        }

        val core = Core(File(context.cacheDir, "test-${UUID.randomUUID()}"))
        rule.registerIdlingResource(stillApp(core))
        val requests = MutableStateFlow<Pair<Long, String>?>(1L to Opened.keep(context, uri))
        rule.setContent { PhoneWidth { LumennaTheme { LumennaApp(core, requests) } } }
        fun shows(text: String) = rule.waitUntil(5_000) { rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }
        shows("Add Review?")
        rule.onNode(hasText("Add block")).performClick()
        shows("January 8, 2099")
        shows("Review")
    }

    @Test
    fun aNewTaskShortcutPinnedBeforeTheCoreListedThemStillOpensQuickAdd() {
        assertEquals(Launches.NEW_TASK, Launches.id(Intent(MainActivity.NEW_TASK)))
    }
}
