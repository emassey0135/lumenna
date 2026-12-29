package dev.emassey0135.lumenna

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.Side
import dev.emassey0135.lumenna.app.TaskEdit
import dev.emassey0135.lumenna.app.ViewModel
import dev.emassey0135.lumenna.app.brailleMenuBar
import java.io.File
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * What the Orbit's and the BrailleSense's apps share over the app itself ([AppModel]), which neither
 * device nor an emulator of one can run a test of: run here, on a phone, with the same code.
 */
@RunWith(AndroidJUnit4::class)
class BrailleDeviceTest {
    private val directory = File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "braille-${UUID.randomUUID()}")
    private val core by lazy { Core(directory) }
    private val app get() = core.app

    @After
    fun close() {
        directory.deleteRecursively()
    }

    private fun until(what: String, check: (ViewModel) -> Boolean): ViewModel {
        repeat(200) {
            app.view.value?.takeIf { core.still && check(it) }?.let { return it }
            Thread.sleep(50)
        }
        error("never came: $what")
    }

    private fun offered(on: ActingOn?, home: Boolean): Set<String> =
        app.offeredNow(brailleMenuBar(app.view.value!!.place.takeIf { !home }, home, true), on).flatMap { it.items }.map { it.id }.toSet()

    @Test
    fun theMenuOnOneOfHomesOwnActionsOffersNothingOfThePlaceLastInHand() {
        core.device.addProject("Garden", null)
        core.changed()
        app.send(ShellEvent.Home)
        val garden = until("Home with its project") { view -> view.home != null && view.sidebar.any { it.title == "Garden" } }.sidebar.first { it.title == "Garden" }.key
        app.send(ShellEvent.Hold(Side.SIDEBAR, garden))
        until("the project in hand") { it.sidebarHeld.focus == garden }
        val done = setOf("trash-task", "rename", "mark-done", "expand")
        assertTrue("on the project, it can be deleted", "trash-task" in offered(ActingOn.Held(Side.SIDEBAR, garden), home = true))
        val own = offered(ActingOn.ScreenAction, home = true)
        assertEquals("done to a row", emptySet<String>(), own intersect done)
        // What it does offer runs, sent as what the cursor is on; what it does not is refused, the project left.
        app.send(ShellEvent.KeyOn(ActingOn.ScreenAction, "trash-task"))
        app.send(ShellEvent.KeyOn(ActingOn.ScreenAction, "new-task"))
        until("quick add open") { it.line != null }
        assertTrue(app.view.value!!.asking == null && app.view.value!!.sidebar.any { it.title == "Garden" })
        assertTrue("$own", own.containsAll(listOf("new-task", "settings", "go-today")))
    }

    @Test
    fun aListLeftEmptyHasNoCommandForTheTaskWhoseFormWasOpenLast() {
        core.device.addProject("Garden", null)
        core.device.addTask("Dig #Garden")
        core.changed()
        val project = until("the project") { view -> view.sidebar.any { it.title == "Garden" } }.sidebar.first { it.title == "Garden" }.key
        app.rowKeys(project, Side.SIDEBAR).key("open")
        val task = until("its task") { view -> view.place is Place.Project && view.list?.items?.size == 1 }.list!!.items.single().row.id
        app.send(ShellEvent.Details(DetailsEvent.Show(task)))
        core.device.editTask(task, TaskEdit(null, null, null, null, null, null, null, "Inbox", null, null, null, null, null, null, null, null))
        core.changed()
        until("the list empty, the form still open") { it.focus == null && it.details?.task?.id == task }
        app.putDetailsAway(formOpen = true)
        assertNotNull("kept while its form is open", until("the same") { true }.details)
        assertTrue("the test means something: with the form gone, it is the task's", "mark-done" in offered(null, home = false))
        app.putDetailsAway(formOpen = false)
        until("the details put away") { it.details == null }
        assertTrue("mark-done" !in offered(null, home = false))
    }
}
