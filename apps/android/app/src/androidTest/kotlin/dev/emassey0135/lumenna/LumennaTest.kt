package dev.emassey0135.lumenna

import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.accessibility.enableAccessibilityChecks
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.core.content.IntentCompat
import android.app.UiAutomation
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.ActionKind
import dev.emassey0135.lumenna.app.Argument
import dev.emassey0135.lumenna.app.ArgumentValue
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.TaskEdit
import java.io.File
import java.time.LocalDate
import java.util.UUID
import dev.emassey0135.lumenna.app.MoveTarget
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import androidx.compose.ui.unit.sp
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.click

/**
 * The app driven as TalkBack reaches it: rows by what they say, actions by their names, fields
 * by their labels — never by position. Each test has a store of its own, and Google's
 * accessibility checks run on every interaction, as Apple's audit does in the iPhone's tests.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class LumennaTest {
    @get:Rule
    val rule = createComposeRule()

    private lateinit var directory: File
    private lateinit var core: Core

    /** The moment a proposal is made against: now, unless a test fixes one. */
    private val plannerNow = androidx.compose.runtime.mutableStateOf<String?>(null)

    /** What a reminder's notification opened the app to, as the activity hands it over. */
    private val opened = kotlinx.coroutines.flow.MutableStateFlow<Pair<Long, ReminderOpened>?>(null)

    @Before
    fun open() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        directory = File(context.cacheDir, "test-${UUID.randomUUID()}")
        core = Core(directory)
        rule.registerIdlingResource(stillApp(core))
        Clock.update(context)
        rule.enableAccessibilityChecks()
        rule.setContent {
            androidx.compose.runtime.CompositionLocalProvider(LocalPlannerNow provides plannerNow.value) {
                PhoneWidth { LumennaTheme { LumennaApp(core, opened = opened) } }
            }
        }
    }

    @After
    fun close() {
        core.stopSyncing()
        directory.deleteRecursively()
    }

    // MARK: - Moving about

    private fun tab(name: String) {
        rule.onNode(hasText(name) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).performClick()
        rule.waitForIdle()
    }

    /** A row, by its title. */
    private fun row(title: String, substring: Boolean = false): SemanticsNodeInteraction =
        rule.rowInView(titled(title, substring))

    private fun titled(title: String, substring: Boolean = false) = SemanticsMatcher("row titled $title") { node ->
        node.config.getOrNull(RowTitle)?.let { if (substring) title in it else it == title } == true
    }

    private fun act(title: String, action: String, substring: Boolean = false) {
        row(title, substring).performCustomAccessibilityActionWithLabel(action)
        rule.waitForIdle()
    }

    /** A button named by its icon's description: the top bar's, its overflow menu's included. */
    private fun press(name: String) = rule.pressInBar(name)

    /** A button by its text, scrolled into view first, as TalkBack would bring it. */
    private fun button(text: String) {
        val node = rule.onNode(hasText(text) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Role))
        runCatching { node.performScrollTo() }
        node.performClick()
        rule.waitForIdle()
    }

    private fun field(label: String): SemanticsNodeInteraction = rule.onNode(hasSetTextAction() and hasText(label))

    private fun type(label: String, text: String) {
        field(label).performTextInput(text)
        rule.waitForIdle()
    }

    private fun replace(label: String, text: String) {
        field(label).performTextClearance()
        field(label).performTextInput(text)
        rule.waitForIdle()
    }

    private fun shows(text: String, substring: Boolean = true) {
        rule.waitUntil(5_000) {
            rule.onAllNodes(hasText(text, substring = substring, ignoreCase = true)).fetchSemanticsNodes().isNotEmpty()
        }
    }

    private fun says(row: String, state: String) {
        rule.waitUntil(5_000) {
            rule.onAllNodes(titled(row, substring = true)).fetchSemanticsNodes().any { node ->
                node.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString()?.contains(state) == true
            }
        }
    }

    private fun gone(title: String) {
        rule.waitUntil(5_000) { rule.onAllNodes(titled(title)).fetchSemanticsNodes().isEmpty() }
    }

    private fun seed(operation: (dev.emassey0135.lumenna.app.Device) -> Unit) {
        operation(core.device)
        rule.runOnIdle { core.changed() }
        rule.waitForIdle()
    }

    private fun titles(query: String = ""): List<String> = core.device.listTasks(query).rows.map { it.title }

    // MARK: - Tasks

    @Test
    fun addingATaskReadsItBackAndListsIt() {
        tab("Tasks")
        press("New task")
        type("Task", "call the bank tomorrow p1")
        shows("call the bank, due tomorrow")
        shows("priority 1")
        press("Add")
        row("call the bank").assertExists()
        assertEquals(listOf("call the bank"), titles())
    }

    @Test
    fun aTaskDueAtATimeSaysItInThePhonesClockThenItsPriority() {
        seed { it.addTask("call the bank tomorrow at 3pm p1") }
        tab("Tasks")
        says("call the bank", "due tomorrow at ${Clock.time("15:00")}, priority 1")
    }

    /** The day to scale is over the list: kept from TalkBack, so it is touched by where its block is. */
    @Test
    fun aBlockDraggedInTheDrawnDayIsMovedAndPressedThereIsOpened() {
        seed { it.addBlock(newBlock("Deep work", "09:00", 60u, "tomorrow", "work", null)) }
        tab("Today")
        press("Next day")
        val drawn = { rule.runOnIdle { core.app.view.value!!.drawing!!.boxes.first { it.block != null } } }
        val timeline = rule.onNode(androidx.compose.ui.test.hasTestTag("timeline"))
        // It opens an hour before the block, an hour being four lines of its text.
        val line = with(rule.density) { 16.sp.toPx() }
        val at = { hours: Float -> androidx.compose.ui.geometry.Offset(timeline.fetchSemanticsNode().size.width / 2f, hours * 4 * line) }
        timeline.performTouchInput { click(at(1.5f)) }
        rule.waitUntil(5_000) { drawn().held }
        timeline.performTouchInput { swipe(at(1.4f), at(2.4f), 500) }
        rule.waitUntil(5_000) { drawn().start in 590u..610u }
        val (start, end) = drawn().let { it.start to it.end }
        // Its end, dragged alone.
        timeline.performTouchInput { swipe(at(2.95f), at(2.55f), 500) }
        rule.waitUntil(5_000) { drawn().end < end }
        assertEquals(start, drawn().start)
        timeline.performTouchInput { click(at(2.2f)) }
        shows("Change Deep work")
    }

    @Test
    fun aTaskOnTwoDaysOfUpcomingIsARowOnEachAndTheOneActedOnIsTheOneInHand() {
        seed { device ->
            device.addTask("Essay in 3 days")
            device.addTask("Email in 3 days")
            val essay = device.listTasks("").rows.first { it.title == "Essay" }.id
            device.editTask(essay, TaskEdit(null, null, null, null, null, null, null, null, null, null, null, "tomorrow", null, null, null, null))
        }
        tab("Browse")
        row("Upcoming").performClick()
        rule.waitForIdle()
        val essays = rule.onAllNodes(titled("Essay"))
        essays.assertCountEquals(2)
        val keys = rule.runOnIdle { core.app.view.value!!.list!!.items.filter { it.row.title == "Essay" }.map { it.key } }
        // Opened from its due day, that row is the one in hand, and still is on coming back.
        essays[1].performClick()
        rule.waitForIdle()
        field("Title").assertExists()
        rule.runOnIdle { assertEquals(keys[1], core.app.view.value!!.focus) }
        press("Back")
        essays[1].performCustomAccessibilityActionWithLabel("Mark done")
        rule.waitForIdle()
        gone("Essay")
        // Focus is where the app landed, which is no longer the task's.
        val landed = rule.runOnIdle { core.app.view.value!!.focus!! }
        assertTrue("$landed is another row's", landed !in keys)
        rule.onNode(SemanticsMatcher.expectValue(RowKey, landed)).assertIsFocused()
    }

    @Test
    fun weeksAndMonthsGoFromAYearToAMonthToADay() {
        val year = java.time.LocalDate.now().year
        tab("Browse")
        row("Weeks and months").performClick()
        rule.waitForIdle()
        rule.runOnIdle { core.app.send(ShellEvent.Key("show-year")) }
        rule.waitForIdle()
        press("Next year")
        rule.onNodeWithText("${year + 1}, nothing planned").assertExists()
        row("January").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("January ${year + 1}, nothing planned").assertExists()
        press("Next month")
        press("Previous month")
        val first = rule.runOnIdle { core.app.view.value!!.focus!! }
        assertEquals("${year + 1}-01-01", first)
        rule.onNode(SemanticsMatcher.expectValue(RowKey, first)).performClick()
        rule.waitForIdle()
        rule.runOnIdle { assertEquals(first, core.app.view.value!!.day!!.date) }
    }

    @Test
    fun completingATaskPutsFocusOnTheOneNowInItsPlaceThenSaysWhatHappened() {
        seed {
            it.addTask("first")
            it.addTask("second")
            it.addTask("third")
        }
        tab("Tasks")
        act("second", "Mark done")
        gone("second")
        row("third").assertIsFocused()
        shows("Completed second")
    }

    @Test
    fun aTaskWithSubtasksCollapsesAndExpandsAndSaysWhichItIs() {
        seed {
            it.addTask("essay")
            it.addTask("outline")
            val rows = it.listTasks("").rows
            it.moveTask(rows.first { r -> r.title == "outline" }.id, MoveTarget.Parent(rows.first { r -> r.title == "essay" }.id))
        }
        tab("Tasks")
        says("essay", "expanded")
        act("essay", "Collapse")
        gone("outline")
        says("essay", "collapsed")
        act("essay", "Expand")
        row("outline").assertExists()
    }

    /**
     * With TalkBack running, its own focus — not only input focus — lands on the row now in
     * the completed one's place. Skipped without TalkBack: turn it on in the emulator first.
     */
    @Test
    fun talkBackFollowsFocusToTheRowNowInTheCompletedOnesPlace() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = context.getSystemService(AccessibilityManager::class.java)
        assumeTrue("TalkBack is not running", manager.isTouchExplorationEnabled)
        val automation = InstrumentationRegistry.getInstrumentation()
            .getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        seed {
            it.addTask("first")
            it.addTask("second")
            it.addTask("third")
        }
        tab("Tasks")
        act("second", "Mark done")
        gone("second")
        val focused = {
            val root = automation.rootInActiveWindow
            val a11y = root?.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)
            val input = root?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
            "root=${root != null} a11y=${a11y?.contentDescription ?: a11y?.text} input=${input?.contentDescription ?: input?.text}"
        }
        runCatching {
            rule.waitUntil(5_000) {
                automation.rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)
                    ?.contentDescription?.toString() == "third"
            }
        }.onFailure { throw AssertionError("TalkBack's focus is not on third: ${focused()}") }
    }

    @Test
    fun movingAProjectKeepsFocusOnIt() {
        seed {
            it.addProject("Home", null)
            it.addProject("Work", null)
        }
        tab("Browse")
        row("Projects").performClick()
        rule.waitForIdle()
        act("Home", "Move down")
        assertEquals(listOf("Work", "Home"), core.device.listProjects().rows.map { it.title }.filter { it != "Inbox" })
        row("Home").assertIsFocused()
    }

    @Test
    fun aWeightThatIsNotOneIsRefusedAndAskedAgain() {
        seed { it.addProject("Home", null) }
        tab("Browse")
        row("Projects").performClick()
        rule.waitForIdle()
        act("Home", "Weight")
        type("Weight", "1,5")
        button("Save")
        shows("is not a weight")
        val home = { core.device.listProjects().rows.first { it.title == "Home" }.value.orEmpty() }
        assertFalse("a typo is not taken as inherit", "weight" in home())
        replace("Weight", "1.5")
        button("Save")
        rule.waitUntil(5_000) { "weight 1.5" in home() }
    }

    private fun actionsOf(title: String): List<String> =
        row(title).fetchSemanticsNode().config.getOrNull(SemanticsActions.CustomActions).orEmpty().map { it.label }

    @Test
    fun aTaskRowOffersTheCoresActionsInTheCoresOrder() {
        seed { it.addTask("write report") }
        tab("Tasks")
        // In sentence case, as Material writes them: `Action.sentence`.
        val offered = core.device.listTasks("").rows.single().actions.map { it.sentence }
        assertEquals(offered, actionsOf("write report"))
        assertEquals("Move to trash", offered.last())
    }

    @Test
    fun aPickWithNothingToOfferSaysWhyAndAsksNothing() {
        seed { it.addTask("write report") }
        tab("Tasks")
        act("write report", "Put in a block")
        shows("There are no work blocks this week")
        assertTrue("no chooser opened", rule.onAllNodes(hasText("Cancel")).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun deletingTheLastTaskPutsFocusOnTheNewLastOne() {
        seed {
            it.addTask("keep")
            it.addTask("lose")
        }
        tab("Tasks")
        act("lose", "Move to trash")
        gone("lose")
        row("keep").assertIsFocused()
    }

    @Test
    fun quickAddRefusesAnUnknownProjectAndSaysWhy() {
        tab("Tasks")
        press("New task")
        type("Task", "water the plants #Nowhere")
        shows("Nowhere")
        press("Add")
        assertEquals(emptyList<String>(), titles())
    }

    @Test
    fun todayMeansTodayWhereThePhoneIs() {
        assertEquals(LocalDate.now().toString(), core.device.plan(null).date)
        rule.onNode(hasText("Today") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)).assertExists()
    }

    @Test
    fun completingRemovesTheTaskAndUndoBringsItBack() {
        seed { it.addTask("buy milk") }
        tab("Tasks")
        act("buy milk", "Mark done")
        gone("buy milk")
        press("Undo")
        row("buy milk").assertExists()
        assertEquals(listOf("buy milk"), titles())
    }

    @Test
    fun theFiltersCompletionsAreAStripAndAListItsActionOpens() {
        seed { it.addLabel("calls") }
        tab("Tasks")
        type("Filter", "@ca")
        // The strip, which changes as one types.
        rule.onNode(hasContentDescription("Complete with", substring = true)).assertExists()
        // The list, which the field's action opens, with clear edges.
        field("Filter").performCustomAccessibilityActionWithLabel(SHOW_COMPLETIONS)
        rule.waitForIdle()
        rule.onNode(hasText("Completions")).assertExists()
        rule.onNode(hasText("calls, label") and hasClickAction()).performClick()
        rule.waitForIdle()
        assertEquals("@calls", valueOf("Filter").trim())
    }

    @Test
    fun aFilterSaysHowItWasUnderstood() {
        seed {
            it.addProject("Work", null)
            it.addTask("ring the client #Work")
            it.addTask("water the plants")
        }
        tab("Tasks")
        type("Filter", "#Work")
        shows("1 task")
        row("ring the client").assertExists()
        gone("water the plants")
    }

    @Test
    fun editingATaskSavesOnlyWhatChanged() {
        seed { it.addTask("draft report") }
        val id = core.device.listTasks("").rows.single().id
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        replace("Title", "draft the report")
        // Another device moves the date while the title is being typed.
        seed { it.editTask(id, TaskEdit(null, "friday", null, null, null, null, null, null, null, null, null, null, null, null, null, null)) }
        press("Save")
        val task = core.device.showTask(id).task
        assertEquals("draft the report", task.title)
        assertTrue("the other device's date stands: ${task.due}", task.due != null)
    }

    @Test
    fun taskDetailLabelsAreSavedByName() {
        seed { it.addTask("call mum") }
        tab("Tasks")
        row("call mum").performClick()
        rule.waitForIdle()
        type("Labels", "calls, @errands")
        press("Save")
        assertEquals(listOf("calls", "errands"), core.device.listTasks("").rows.single().let { core.device.showTask(it.id).task.labels })
    }

    @Test
    fun aFieldOfOnesOwnIsALineOfTheTasksForm() {
        seed { it.addTask("send the bill") }
        tab("Tasks")
        row("send the bill").performClick()
        rule.waitForIdle()
        type("Another field", "Client=Acme")
        press("Save")
        type("Client", " Corp")
        press("Save")
        val id = core.device.listTasks("").rows.single().id
        assertEquals("Client", core.device.showTask(id).task.fields.single().name)
        assertTrue(core.device.showTask(id).task.fields.single().text.contains("Corp"))
    }

    /** Opens the form of a task titled `send the bill`, in a store where a task has the field Client. */
    private fun billWithClientInUse(vararg fields: String): String {
        seed { device ->
            val other = device.addTask("call Acme").task!!.id
            device.editTask(other, TaskEdit(null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, listOf("Client=Acme")))
            val bill = device.addTask("send the bill").task!!.id
            if (fields.isNotEmpty()) device.editTask(bill, TaskEdit(null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, fields.toList()))
        }
        tab("Tasks")
        row("send the bill").performClick()
        rule.waitForIdle()
        return core.device.listTasks("").rows.single { it.title == "send the bill" }.id
    }

    @Test
    fun anEmptyAnotherFieldOffersTheNamesInUse() {
        billWithClientInUse()
        field("Another field").performCustomAccessibilityActionWithLabel(SHOW_COMPLETIONS)
        rule.waitForIdle()
        rule.onNode(hasText("Client, field") and hasClickAction()).performClick()
        rule.waitForIdle()
        assertEquals("Client=", valueOf("Another field"))
    }

    @Test
    fun aFieldTakenOffWithEnterLeavesFocusOnTheLineThatAddsOne() {
        billWithClientInUse("Client=Acme")
        field("Client").performTextClearance()
        field("Client").performImeAction()
        rule.waitForIdle()
        field("Client").assertDoesNotExist()
        field("Another field").assertIsFocused()
    }

    @Test
    fun aFieldTakenOffLaterLeavesFocusWhereThePersonWentOnTo() {
        billWithClientInUse("Client=Acme")
        // Refused for another line, which the person puts right before saving another way.
        type("Due", "someday soonish")
        field("Client").performTextClearance()
        field("Client").performImeAction()
        rule.waitForIdle()
        field("Client").assertExists()
        replace("Due", "tomorrow")
        field("Title").performScrollTo().performClick()
        rule.runOnIdle { core.app.send(ShellEvent.Details(DetailsEvent.Save)) }
        rule.waitForIdle()
        field("Client").assertDoesNotExist()
        field("Title").assertIsFocused()
    }

    @Test
    fun aLineKeepsFocusAsAFieldAboveItGoes() {
        val bill = billWithClientInUse("Client=Acme", "Budget=500")
        field("Client").performScrollTo().performClick()
        field("Client").assertIsFocused()
        seed { it.editTask(bill, TaskEdit(null, null, null, null, null, null, null, null, null, null, null, null, null, null, null, listOf("Budget="))) }
        field("Budget").assertDoesNotExist()
        field("Client").assertIsFocused()
    }

    @Test
    fun aFieldAddedLeavesItsLineEmptyThoughAnotherIsTypedInAsItIsSaved() {
        billWithClientInUse()
        type("Another field", "Client=Acme")
        rule.runOnIdle {
            core.app.send(ShellEvent.Details(DetailsEvent.Save))
            core.app.send(ShellEvent.Details(DetailsEvent.Field("title", "send the bill again")))
        }
        rule.waitForIdle()
        assertEquals("Acme", valueOf("Client"))
        assertEquals("", valueOf("Another field"))
        assertEquals("send the bill again", valueOf("Title"))
    }

    @Test
    fun aTasksTitleIsOneLineAndEnterSavesIt() {
        seed { it.addTask("draft report") }
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        field("Title").assert(SemanticsMatcher.keyIsDefined(SemanticsActions.OnImeAction))
        replace("Title", "draft the report")
        field("Title").performImeAction()
        rule.waitForIdle()
        assertEquals(listOf("draft the report"), titles())
    }

    @Test
    fun aTasksProjectIsChosenFromTheProjectsEachSayingItsLevel() {
        seed {
            it.addProject("Work", null)
            it.addProject("Reports", "Work")
            it.addTask("draft report")
        }
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        // Typing narrows the list to the projects that fit; one under another says its level.
        replace("Project", "rep")
        rule.onNode(hasContentDescription("Reports, level 2")).performClick()
        rule.waitForIdle()
        press("Save")
        val task = core.device.showTask(core.device.listTasks("").rows.single().id).task
        assertEquals("Reports", task.project)
    }

    @Test
    fun aTaskInAnArchivedProjectKeepsItAmongTheChoices() {
        seed {
            it.addProject("Old", null)
            it.addTask("draft report #Old")
            it.archiveProject("Old")
        }
        tab("Tasks")
        type("Filter", "#Old")
        row("draft report").performClick()
        rule.waitForIdle()
        // Below the fold at a phone's width since Sitting length joined the form: a click on a
        // field off the screen lands on nothing, so it is scrolled to first, as a person would.
        field("Project").performScrollTo()
        field("Project").performClick()
        rule.waitForIdle()
        rule.onNode(hasContentDescription("Old")).assertExists()
    }

    @Test
    fun aProjectTypedThatIsNoProjectIsNotKept() {
        seed { it.addTask("draft report") }
        val before = core.device.showTask(core.device.listTasks("").rows.single().id).task.project
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        replace("Project", "Nowhere")
        // Nothing the core would offer, in its words.
        rule.onNode(hasText(appWords.nothingToChoose)).assertExists()
        field("Project").performImeAction()
        press("Save")
        assertEquals(before, core.device.showTask(core.device.listTasks("").rows.single().id).task.project)
    }

    /** A section of [project] named [name], as an assistant adds one: the device has no call of its own for it. */
    private fun addSection(project: String, name: String) =
        seed { it.assist("add_section", listOf(Argument("project", ArgumentValue.Text(project)), Argument("name", ArgumentValue.Text(name)))) }

    private val sectionField = hasText("Section") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)

    private fun sectionOption(name: String) = rule.onNode(hasText(name) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton))

    @Test
    fun aTasksSectionIsChosenAmongItsProjectsSections() {
        seed { it.addProject("Work", null) }
        addSection("Work", "Drafts")
        seed { it.addTask("draft report #Work") }
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        sectionOption("Drafts").performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(true, sectionOption("Drafts").fetchSemanticsNode().config.getOrNull(SemanticsProperties.Selected))
        press("Save")
        assertEquals("Drafts", core.device.showTask(core.device.listTasks("").rows.single().id).task.section)
    }

    @Test
    fun anotherProjectWithoutSectionsTakesTheSectionFieldAway() {
        seed { it.addProject("Work", null) }
        addSection("Work", "Drafts")
        seed { it.addTask("draft report #Work /Drafts") }
        tab("Tasks")
        row("draft report").performClick()
        rule.waitForIdle()
        rule.onNode(sectionField).assertExists()
        // The app empties the section and drops the field for a project with none; the screen
        // only follows it.
        replace("Project", "Inbox")
        rule.onNode(hasContentDescription("Inbox") and hasAnyAncestor(isPopup())).performClick()
        rule.waitUntil(5_000) { rule.onAllNodes(sectionField).fetchSemanticsNodes().isEmpty() }
        press("Save")
        val task = core.device.showTask(core.device.listTasks("").rows.single().id).task
        assertEquals("Inbox", task.project)
        assertEquals(null, task.section)
    }

    @Test
    fun aRepetitionIsShownInWordsAndKeptThroughANewDate() {
        seed { it.addTask("water plants every monday") }
        tab("Tasks")
        row("water plants").performClick()
        rule.waitForIdle()
        field("Repeats").assert(SemanticsMatcher("shows every monday") {
            it.config.getOrNull(SemanticsProperties.EditableText)?.text == "every monday"
        })
        replace("Due", "2026-12-14")
        press("Save")
        val task = core.device.showTask(core.device.listTasks("").rows.single().id).task
        assertEquals("2026-12-14", task.due)
        assertEquals("every monday", task.repetition)
    }

    @Test
    fun aTrashedTaskCanBeRestoredFromTheTrash() {
        seed {
            it.addTask("keep me")
            it.trashTask(it.listTasks("").rows.single().id)
        }
        tab("Browse")
        row("Trash").performClick()
        rule.waitForIdle()
        act("keep me", "Restore")
        gone("keep me")
        assertEquals(listOf("keep me"), titles())
    }

    @Test
    fun aTrashedTaskIsErasedPermanentlyFromItsMenuOnlyAfterSayingWhatThatTakes() {
        seed {
            it.addTask("say nothing of this")
            it.trashTask(it.listTasks("").rows.single().id)
        }
        tab("Browse")
        row("Trash").performClick()
        rule.waitForIdle()
        // The core's, in its order, all of them TalkBack's custom actions: erasing last, never primary.
        val offered = core.device.listTasks("deleted").rows.single().actions
        val erase = offered.single { it.kind == dev.emassey0135.lumenna.app.ActionKind.ERASE_PERMANENTLY }
        assertFalse(erase.primary)
        assertEquals(offered.map { it.sentence }, actionsOf("say nothing of this"))
        assertEquals("Erase permanently", offered.last().sentence)
        // And the long-press menu, where a touch finds it.
        row("say nothing of this").performTouchInput { longClick() }
        rule.waitForIdle()
        rule.onNode(hasText("Erase permanently") and hasClickAction()).performClick()
        rule.waitForIdle()
        shows("Permanently erase — rebuilds your database and re-syncs all devices.")
        rule.onNode(hasText("Erase permanently") and hasAnyAncestor(isDialog())).performClick()
        rule.waitForIdle()
        gone("say nothing of this")
        rule.waitUntil(5_000) { core.device.listTasks("deleted").rows.isEmpty() }
    }

    // MARK: - The day

    @Test
    fun theDaySaysWhatItHoldsAndShowsFreeTime() {
        seed { it.addBlock(newBlock(title = "Focus", at = "9:00", minutes = 90u, date = "today", kind = "work", repeat = null)) }
        tab("Today")
        says("Focus", "work block")
        // Before the block and after it.
        assertEquals(2, rule.onAllNodes(titled("Free", substring = true)).fetchSemanticsNodes().size)
        shows("1 block", substring = true)
    }

    @Test
    fun aBlocksMeetingAndItsPlaceOpenInWhateverThePhoneHasForThem() {
        seed {
            it.addBlock(
                newBlock(title = "Review", at = "00:00", minutes = 1440u, date = "today", kind = "event", repeat = null)
                    .copy(location = "Smith Hall", link = "https://example.com/join"),
            )
        }
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        // Every view asked for, answered here, so no browser or map opens over the test.
        val asked = java.util.Collections.synchronizedList(mutableListOf<String>())
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: android.content.Intent): android.app.Instrumentation.ActivityResult? {
                if (intent.action != android.content.Intent.ACTION_VIEW) return null
                asked += intent.dataString.orEmpty()
                return android.app.Instrumentation.ActivityResult(android.app.Activity.RESULT_OK, null)
            }
        }
        instrumentation.addMonitor(monitor)
        try {
            tab("Today")
            act("Review", "Join meeting", substring = true)
            rule.waitUntil(5_000) { asked.size == 1 }
            act("Review", "Open in maps", substring = true)
            rule.waitUntil(5_000) { asked.size == 2 }
        } finally {
            instrumentation.removeMonitor(monitor)
        }
        assertEquals(listOf("https://example.com/join", "geo:0,0?q=Smith%20Hall"), asked.toList())
    }

    @Test
    fun anEventIsGivenToTheShareSheetAsAFileOtherAppsCanRead() {
        seed { it.addBlock(newBlock(title = "Dinner", at = "00:00", minutes = 1440u, date = "today", kind = "event", repeat = null)) }
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val asked = java.util.Collections.synchronizedList(mutableListOf<android.content.Intent>())
        // The sheet itself is Android's: what it is given is read here as the app chosen would.
        val monitor = object : android.app.Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: android.content.Intent): android.app.Instrumentation.ActivityResult? {
                if (intent.action != android.content.Intent.ACTION_CHOOSER) return null
                asked += intent
                return android.app.Instrumentation.ActivityResult(android.app.Activity.RESULT_OK, null)
            }
        }
        instrumentation.addMonitor(monitor)
        try {
            tab("Today")
            act("Dinner", "Share event", substring = true)
            rule.waitUntil(5_000) { asked.size == 1 }
        } finally {
            instrumentation.removeMonitor(monitor)
        }
        val send = requireNotNull(IntentCompat.getParcelableExtra(asked.single(), android.content.Intent.EXTRA_INTENT, android.content.Intent::class.java))
        assertEquals("text/calendar", send.type)
        val file = requireNotNull(IntentCompat.getParcelableExtra(send, android.content.Intent.EXTRA_STREAM, android.net.Uri::class.java))
        val text = instrumentation.targetContext.contentResolver.openInputStream(file)!!.use { it.readBytes().decodeToString() }
        assertTrue(text, "SUMMARY:Dinner" in text)
    }

    @Test
    fun printAsksWhatAndGivesThePageToAndroidsOwnPrinting() {
        val printing = InstrumentationRegistry.getInstrumentation().targetContext.getSystemService(android.print.PrintManager::class.java)
        val before = printing.printJobs.size
        tab("Today")
        rule.runOnIdle { core.app.send(ShellEvent.Key("print")) }
        rule.waitForIdle()
        val choices = requireNotNull(core.app.view.value!!.asking!!.choices).choices
        rule.runOnIdle { core.app.send(ShellEvent.Answer(dev.emassey0135.lumenna.app.Answer.Picked(choices.first().id, null))) }
        // Android's dialog is the print spooler's: what the app gave it is a job of the app's own.
        rule.waitUntil(20_000) { printing.printJobs.size > before }
        assertTrue(printing.printJobs.map { it.info.label }.toString(), printing.printJobs.any { it.info.label.startsWith("Lumenna 20") })
        // Closed once it is there, and gone before this ends: on a slow device it comes well after the job, and
        // Back, or the dialog, was then the next test's.
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        fun inFront() = automation.rootInActiveWindow?.packageName?.toString()
        val app = InstrumentationRegistry.getInstrumentation().targetContext.packageName
        rule.waitUntil(30_000) { inFront().let { it != null && it != app } }
        rule.waitUntil(30_000) {
            val front = inFront()
            if (front != null && front != app) {
                automation.performGlobalAction(android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK)
                Thread.sleep(1_000)
            }
            front == app
        }
    }

    @Test
    fun aNewBlockWithNoTimeOfDayAsksHowManyDays() {
        tab("Today")
        press("New block")
        type("Name", "Conference")
        rule.onNode(hasText("All day, at no set time") and SemanticsMatcher.keyIsDefined(SemanticsProperties.ToggleableState)).performScrollTo().performClick()
        rule.waitForIdle()
        rule.onNode(hasSetTextAction() and hasText("Starts at")).assertDoesNotExist()
        replace("Lasts, in days", "3")
        replace("Place", "Smith Hall")
        press("Add")
        says("Conference", "at Smith Hall")
        assertEquals(3u, core.device.plan(null).blocks.single().days)
    }

    @Test
    fun aTaskCanBeAssignedToABlockAndTimed() {
        seed {
            it.addTask("write the chapter")
            it.addBlock(newBlock(title = "All day", at = "00:00", minutes = 1440u, date = "today", kind = "work", repeat = null))
        }
        tab("Today")
        act("All day", "Assign a task", substring = true)
        button("write the chapter")
        type("Planned length", "45")
        button("Save")
        says("write the chapter", "planned for 45 minutes")
        act("write the chapter", "Start timer")
        says("write the chapter", "in progress")
        act("write the chapter", "Planned length")
        replace("Planned length", "")
        button("Save")
        says("write the chapter", "in progress")
        assertEquals(null, core.device.plan(null).blocks.single().assignments.single().plannedMins)
    }

    @Test
    fun aTimerStartsPausesResumesAndStops() {
        seed {
            it.addTask("write the chapter")
            it.addBlock(newBlock(title = "All day", at = "00:00", minutes = 1440u, date = "today", kind = "work", repeat = null))
        }
        tab("Today")
        act("All day", "Assign a task", substring = true)
        button("write the chapter")
        button("Save")
        for ((action, state) in listOf(
            "Start timer" to "in progress", "Pause timer" to "paused", "Resume timer" to "in progress",
            "Pause timer" to "paused", "Stop timer" to "worked",
        )) {
            act("write the chapter", action)
            says("write the chapter", state)
        }
    }

    private fun valueOf(label: String): String =
        field(label).fetchSemanticsNode().config.getOrNull(SemanticsProperties.EditableText)?.text.orEmpty()

    @Test
    fun aNewBlockStartsWhenTheCoreSaysAndFollowsTheDayUntilItsStartIsChosen() {
        tab("Today")
        press("New block")
        assertEquals(core.device.newBlockStart(null), valueOf("Starts at"))
        replace("Day", "in 3 days")
        assertEquals(core.device.newBlockStart("in 3 days"), valueOf("Starts at"))
        replace("Starts at", "7:15pm")
        replace("Day", "tomorrow")
        assertEquals("a start the person chose stays", "7:15pm", valueOf("Starts at"))
    }

    @Test
    fun aBlockLongerThanADayIsRefusedInTheCoresWordsWithWhatWasTypedKept() {
        tab("Today")
        press("New block")
        replace("Name", "Conference")
        replace("Lasts, in minutes", "1500")
        press(rule.runOnIdle { core.app.view.value!!.blockForm!!.yes })
        val refusal = rule.runOnIdle { core.app.view.value!!.blockForm!!.refusal!! }
        assertTrue(refusal, "24 hours" in refusal)
        rule.onNodeWithText(refusal).assertExists()
        assertEquals("1500", valueOf("Lasts, in minutes"))
        assertEquals(emptyList<Any>(), core.device.plan(null).blocks)
    }

    @Test
    fun aLengthIsReadBackBesideWhatItsFieldTakes() {
        tab("Today")
        press("New block")
        replace("Time to get there, in minutes", "90")
        val hint = rule.runOnIdle { core.app.view.value!!.blockForm!!.fields.first { it.key == "travel_minutes" }.hint }
        assertTrue(hint.isNotEmpty())
        field("Time to get there, in minutes").assert(hasText("1 hour 30 minutes", substring = true)).assert(hasText(hint, substring = true))
    }

    @Test
    fun anotherBlocksFormOpenedInThisOnesPlaceShowsItsOwnName() {
        seed { it.addBlock(newBlock(title = "Chores", at = "10:00", minutes = 60u, date = "today", kind = "work", repeat = null)) }
        tab("Today")
        press("New block")
        replace("Name", "Conference")
        rule.runOnIdle {
            val chores = core.app.view.value!!.day!!.items.first { it.block?.title == "Chores" }
            core.app.send(ShellEvent.ActOn(ActingOn.Row(chores.key), chores.offered.first { it.kind == ActionKind.EDIT }))
        }
        rule.waitForIdle()
        assertEquals("Chores", valueOf("Name"))
    }

    @Test
    fun aBlocksDayAndStartAreFilledByAndroidsOwnPickersBesideTheirLines() {
        tab("Today")
        press("New block")
        // The calendar opens on the day the line names, words or a date, and gives it back ISO.
        replace("Day", "today")
        button("Choose a day")
        button("Choose")
        assertEquals(java.time.LocalDate.now().toString(), valueOf("Day"))
        // The clock opens on the time the line holds and gives it back as HH:MM. On a 24-hour
        // clock: a 12-hour one's AM and PM are Material's own, 36dp tall, which the checks refuse.
        val shell = InstrumentationRegistry.getInstrumentation().uiAutomation
        // Read to its end each time: before Android 11, one closed unread ends the whole run.
        fun run(command: String) = shell.executeShellCommand(command).use { String(java.io.FileInputStream(it.fileDescriptor).readBytes()).trim() }
        val clock = run("settings get system time_12_24")
        run("settings put system time_12_24 24")
        try {
            replace("Starts at", "14:30")
            button("Choose a time")
            button("Choose")
            assertEquals("14:30", valueOf("Starts at"))
        } finally {
            run(if (clock == "null" || clock.isEmpty()) "settings delete system time_12_24" else "settings put system time_12_24 $clock")
        }
    }

    @Test
    fun goToDayHasACalendarBesideItsLineOpenOnTheDayShown() {
        tab("Today")
        press("Next day")
        press("Go to day")
        button("Choose a day")
        button("Choose")
        assertEquals(java.time.LocalDate.now().plusDays(1).toString(), valueOf("Day"))
        button("Go")
        rule.waitUntil(5_000) { core.app.view.value?.asking == null }
    }

    @Test
    fun aBreakSetApartToTakeTasksIsOfferedForThem() {
        tab("Today")
        press("New block")
        type("Name", "Train")
        // Its own start, so what it says holds at any time of day the test runs.
        replace("Starts at", "00:00")
        button("Break")
        val takes = rule.onNode(hasText("Takes tasks") and SemanticsMatcher.keyIsDefined(SemanticsProperties.ToggleableState))
        takes.performScrollTo()
        takes.performClick()
        // The form's button is the core's word for what it does: a new block is added.
        press("Add")
        says("Train", "takes tasks")
        val block = core.device.plan(null).blocks.single()
        assertTrue(block.acceptsTasks)
        assertEquals("break", block.kind)
    }

    @Test
    fun aTaskIsPutInABlockFromItsOwnPage() {
        seed {
            it.addTask("tidy the desk")
            it.addBlock(newBlock(title = "Chores", at = "10:00", minutes = 60u, date = "tomorrow", kind = "work", repeat = null))
            it.addBlock(newBlock(title = "Lunch", at = "12:00", minutes = 30u, date = "tomorrow", kind = "break", repeat = null))
        }
        tab("Tasks")
        row("tidy the desk").performClick()
        rule.waitForIdle()
        button("Put in a block")
        rule.onAllNodes(hasText("Lunch", substring = true)).fetchSemanticsNodes().let { assertTrue("a break takes no tasks", it.isEmpty()) }
        button("Tomorrow, ${Clock.time("10:00")} to ${Clock.time("11:00")}, Chores")
        type("Planned length", "30")
        button("Save")
        val sitting = core.device.plan("tomorrow").blocks.first { it.title == "Chores" }.assignments.single()
        assertEquals("tidy the desk", sitting.title)
        assertEquals(30u, sitting.plannedMins)
    }

    @Test
    fun aCancelledDayIsListedAndCanBePutBack() {
        seed { it.addBlock(newBlock(title = "Run", at = "7:00", minutes = 30u, date = "today", kind = "work", repeat = "every day")) }
        tab("Today")
        act("Run", "Cancel this day", substring = true)
        says("Run", "cancelled for this day")
        act("Run", "Restore this day", substring = true)
        says("Run", "work block")
    }

    @Test
    fun aPlacesOwnActionsAreTheCoresInItsOrderIconsFirstThenTheOverflowMenu() {
        tab("Today")
        val actions = core.app.view.value!!.screenActions
        assertTrue("Today has its own actions", actions.size > 2)
        // As many as fit are icons, in the core's order, each named by its title.
        val icons = actions.takeWhile { rule.onAllNodesWithContentDescription(it.title).fetchSemanticsNodes().isNotEmpty() }
        assertTrue("an icon at least", icons.isNotEmpty())
        // The rest are the overflow menu's, in the same order, none of them an icon too.
        val rest = actions.drop(icons.size)
        rest.forEach { assertTrue(it.title, rule.onAllNodesWithContentDescription(it.title).fetchSemanticsNodes().isEmpty()) }
        press(appWords.more)
        val listed = rule.onAllNodes(hasClickAction() and hasAnyAncestor(isPopup())).fetchSemanticsNodes()
            .map { node -> node.config.getOrNull(SemanticsProperties.Text).orEmpty().joinToString() }
        assertEquals(rest.map { if (it.asks) "${it.title}…" else it.title }, listed)
    }

    @Test
    fun undoWorksFromTheDayToo() {
        seed { it.addBlock(newBlock(title = "Run", at = "7:00", minutes = 30u, date = "today", kind = "work", repeat = "every day")) }
        tab("Today")
        act("Run", "Cancel this day", substring = true)
        says("Run", "cancelled for this day")
        press("Undo")
        says("Run", "work block")
    }

    // MARK: - Browse

    @Test
    fun aProjectHoldsTheTasksAddedInIt() {
        tab("Browse")
        row("Projects").performClick()
        rule.waitForIdle()
        press("New project")
        type("Name", "Work")
        button("Add")
        row("Work").performClick()
        rule.waitForIdle()
        press("New task")
        type("Task", "ship it")
        press("Add")
        row("ship it").assertExists()
        assertEquals(listOf("ship it"), titles("#Work"))
    }

    @Test
    fun aProjectsSectionIsAHeadingAndItsTasksAreNot() {
        seed { it.addProject("Work", null) }
        addSection("Work", "Drafts")
        seed { it.addTask("draft report #Work /Drafts") }
        tab("Browse")
        row("Projects").performClick()
        rule.waitForIdle()
        row("Work").performClick()
        rule.waitForIdle()
        // The core's `heading`, so TalkBack can jump between the project's sections.
        row("Drafts").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        row("draft report").assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Heading))
    }

    @Test
    fun labelsAndSavedFiltersCanBeMade() {
        tab("Browse")
        row("Labels").performClick()
        rule.waitForIdle()
        press("New label")
        type("Name", "calls")
        button("Add")
        row("calls").assertExists()
        press("Back")
        row("Saved filters").performClick()
        rule.waitForIdle()
        press("New saved filter")
        type("Name", "Urgent")
        button("Next")
        type("Query", "p1")
        button("Add")
        row("Urgent").assertExists()
        assertEquals("p1", core.device.listFilters().filters.single().query)
    }

    @Test
    fun aLabelTakesAColourFromThePaletteAndItsRowSaysIt() {
        seed { it.addLabel("calls") }
        tab("Browse")
        row("Labels").performClick()
        rule.waitForIdle()
        act("calls", "Colour")
        // A pick of the palette's colours, No colour first and said to be its colour now.
        shows("Colour of calls")
        shows("its colour now")
        rule.onNode(hasText("teal") and hasClickAction()).performClick()
        rule.waitForIdle()
        // The colour is said in words on the row, beside the dot drawn for it.
        says("calls", "teal")
        assertEquals("no open tasks, teal", core.device.listLabels().rows.single().value)
    }

    @Test
    fun everyBlockIsListedUnderBrowseAndAsksBeforeDeleting() {
        seed { it.addBlock(newBlock(title = "Review", at = "16:00", minutes = 60u, date = "in 10 days", kind = "work", repeat = null)) }
        tab("Browse")
        row("Blocks").performClick()
        rule.waitForIdle()
        act("Review", "Delete block")
        shows("Delete Review?")
        button("Delete block")
        gone("Review")
        assertEquals(0u, core.device.listBlocks().count)
    }

    // MARK: - Settings

    @Test
    fun aTimeSettingTakesHoursAndMinutesAsSaid() {
        tab("Settings")
        row("Planning").performClick()
        rule.waitForIdle()
        rule.onNode(hasText("Day starts") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Role)).performClick()
        rule.waitForIdle()
        // The line is named as the setting is.
        replace("Day starts", "9:30am")
        button("Set")
        assertEquals("09:30", core.device.settings("day-start").settings.single().value)
    }

    @Test
    fun eraseEverythingDeletedIsADestructiveButtonBesideExportAndImportAndAsksFirst() {
        seed {
            it.addTask("in the trash")
            it.trashTask(it.listTasks("").rows.single().id)
        }
        tab("Settings")
        row("Export and import").performClick()
        rule.waitForIdle()
        // The store's own actions, the core's, in sentence case.
        val page = core.app.view.value!!.settings!!.pages.single { it.id == "export" }
        val erase = page.offered.single()
        assertTrue(erase.destructive)
        assertEquals("Erase everything deleted", erase.sentence)
        // Under it, what it takes, in the core's words.
        shows(page.offeredCaption)
        button(erase.sentence)
        // The app's question, through the questions every row's go through.
        shows("Everything in the trash goes")
        assertEquals(listOf("in the trash"), core.device.listTasks("deleted").rows.map { it.title })
        rule.onNode(hasText(erase.sentence) and hasAnyAncestor(isDialog())).performClick()
        rule.waitForIdle()
        rule.waitUntil(5_000) { core.device.listTasks("deleted").rows.isEmpty() }
    }

    @Test
    fun theAccountsPageSaysWhatThisPhoneSignsInWithAndAsksForATokenToImport() {
        tab("Settings")
        row("Accounts").performClick()
        rule.waitForIdle()
        shows("This device signs in with nothing.")
        button("Import from Todoist")
        shows("API token")
    }

    @Test
    fun aboutIsASettingsPageOfTheCoresLinesItsAddressesLinks() {
        tab("Settings")
        row("About").performClick()
        rule.waitForIdle()
        val lines = SettingsPages.of("about")!!.lines
        assertTrue("the core says what Lumenna is", lines.isNotEmpty())
        lines.forEach { line ->
            val node = rule.onNode(hasText(line))
            runCatching { node.performScrollTo() }
            node.assertExists()
            // An address is opened in the browser: not pressed here, where a browser would come in front.
            if ("https://" in line) node.assert(hasClickAction())
        }
    }

    @Test
    fun theDevicesPageSaysThisDevice() {
        tab("Settings")
        row("Devices and sync").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Devices and sync").assertExists()
        rule.onNodeWithContentDescription("Pair a device").assertExists()
        // This device's own row cannot unpair it: the core says which row is this device's.
        val own = core.device.syncStatus().devices.firstOrNull { it.thisDevice }
        if (own != null) assertEquals(listOf("Rename"), actionsOf(own.name))
    }

    @Test
    fun anEmptyCodeFieldSaysACodeIsNeededAndNeverReadsTheClipboard() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val copied = "lumenna-not-a-code"
        rule.runOnIdle {
            (context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager)
                .setPrimaryClip(android.content.ClipData.newPlainText("test", copied))
        }
        tab("Settings")
        row("Devices and sync").performClick()
        rule.waitForIdle()
        press("Pair a device")
        val words = core.app.view.value!!.devices!!.words
        rule.onNodeWithText(words.find!!).assertExists()
        rule.onNodeWithText(words.wait).assertExists()
        button(words.join)
        shows(words.needCode)
        rule.onNode(hasSetTextAction() and hasText(words.theirCode)).assert(
            SemanticsMatcher("left empty") { node ->
                node.config.getOrNull(SemanticsProperties.EditableText)?.text.isNullOrEmpty()
            },
        )
        assertTrue(
            "what was copied is not taken up",
            rule.onAllNodes(hasText(copied, substring = true)).fetchSemanticsNodes().isEmpty(),
        )
    }

    /** Finished once the other device is listed with how it syncs, then its task is here. */
    private fun pairedAndSynced() {
        rule.waitUntil(60_000) {
            rule.onAllNodes(hasContentDescription("not synced yet", substring = true) or hasContentDescription("last synced", substring = true))
                .fetchSemanticsNodes().isNotEmpty()
        }
        tab("Tasks")
        rule.waitUntil(30_000) { rule.onAllNodes(titled("written on the mac")).fetchSemanticsNodes().isNotEmpty() }
    }

    /** Answers the three words, once they come. */
    private fun theyMatch() {
        val yes = core.app.view.value!!.devices!!.words.matchYes
        rule.waitUntil(90_000) { rule.onAllNodes(hasText(yes)).fetchSemanticsNodes().isNotEmpty() }
        button(yes)
    }

    /**
     * Pairs with a device waiting in `lum pair --wait`, its code given as the `PAIR_CODE` argument
     * (`-e PAIR_CODE …`), as the iPhone's test does; skipped without one. The other device holds a
     * task called "written on the mac", which the first sync brings.
     */
    @Test
    fun pairingByCodeBringsTheOtherDevicesTasks() {
        val code = InstrumentationRegistry.getArguments().getString("PAIR_CODE")
        assumeTrue("no device is waiting to pair", !code.isNullOrEmpty())
        core.startSyncing(InstrumentationRegistry.getInstrumentation().targetContext)
        tab("Settings")
        row("Devices and sync").performClick()
        rule.waitForIdle()
        press("Pair a device")
        val words = core.app.view.value!!.devices!!.words
        rule.onNode(hasSetTextAction() and hasText(words.theirCode)).performTextInput(code!!)
        button(words.join)
        theyMatch()
        pairedAndSynced()
    }

    /**
     * Pairs with a `lum pair` looking on this network as this phone does, found by DNS-SD; skipped
     * unless the `PAIR_LOCAL` argument is given. The emulator's NAT passes no multicast, so this
     * is for a real phone on the same network, with nobody else pairing on it: the app has no way to
     * look apart from others.
     */
    @Test
    fun pairingOnTheLocalNetworkNeedsNoCode() {
        assumeTrue("no device is waiting on this network", InstrumentationRegistry.getArguments().getString("PAIR_LOCAL") != null)
        core.startSyncing(InstrumentationRegistry.getInstrumentation().targetContext)
        tab("Settings")
        row("Devices and sync").performClick()
        rule.waitForIdle()
        press("Pair a device")
        button(core.app.view.value!!.devices!!.words.find!!)
        theyMatch()
        pairedAndSynced()
    }

    @Test
    fun anEmptyTrashSaysSoInTheCoresWords() {
        tab("Browse")
        row("Trash").performClick()
        rule.waitForIdle()
        shows("The trash is empty")
    }

    @Test
    fun aChoiceSettingSaysWhichIsChosenAndSetsWhatIsPicked() {
        tab("Settings")
        row("Planning").performClick()
        rule.waitForIdle()
        rule.onNode(hasText("Announcements") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Role)).performScrollTo().performClick()
        rule.waitForIdle()
        val full = hasText("Full sentences") and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton)
        assertEquals(true, rule.onNode(full).fetchSemanticsNode().config.getOrNull(SemanticsProperties.Selected))
        rule.onNode(hasText("Terse") and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton)).performClick()
        rule.waitForIdle()
        assertEquals("terse", core.device.settings("verbosity").settings.single().value)
    }

    // MARK: - The planner

    /** The day's heading, which carries the day's own actions. */
    private fun dayHeading() = rule.onNode(
        SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading) and hasContentDescription("Today. ", substring = true),
    )

    private fun checkBox(text: String) = rule.onNode(
        hasText(text, substring = true) and SemanticsMatcher.keyIsDefined(SemanticsProperties.ToggleableState),
    )

    @Test
    fun theDaysOwnActionsAreOnItsHeadingAndWhatToWorkOnSaysWhyEachIsOffered() {
        seed {
            it.addTask("write the chapter p1")
            it.addBlock(newBlock(title = "All day", at = "00:00", minutes = 1440u, date = "today", kind = "work", repeat = null))
        }
        tab("Today")
        val offered = dayHeading().fetchSemanticsNode().config.getOrNull(SemanticsActions.CustomActions).orEmpty().map { it.label }
        assertEquals(core.device.plan(null).actions.map { it.sentence }, offered)
        val whatNow = core.device.plan(null).actions.single { it.kind == dev.emassey0135.lumenna.app.ActionKind.WHAT_NOW }.sentence
        assertTrue(offered.toString(), offered.containsAll(listOf("Replan from now", whatNow, "End the day")))
        button(whatNow)
        // Why it is offered is its description, beneath its name.
        shows("Suggested because")
        rule.onNode(hasText("write the chapter") and hasText("Suggested because", substring = true)).assertExists()
        button("write the chapter")
        rule.waitUntil(5_000) { core.device.plan(null).blocks.single().assignments.any { it.title == "write the chapter" } }
    }

    @Test
    fun replanFromNowSaysItsProposalAndAfterAChangeTakenAloneShowsTheNext() {
        // The day replanned is a fixed one, at a fixed moment, so the proposal does not depend
        // on when the test runs; a block under way today offers the action.
        plannerNow.value = "2026-05-06T10:40"
        seed {
            it.addBlock(newBlock(title = "All day", at = "00:00", minutes = 1440u, date = "today", kind = "work", repeat = null))
            for ((title, kind, at, minutes) in listOf(
                listOf("Deep work", "work", "09:00", "120"), listOf("Lunch", "break", "10:30", "30"),
                listOf("Review", "work", "11:00", "60"), listOf("Walk", "break", "12:00", "30"),
            )) {
                it.addBlock(newBlock(title = title, at = at, minutes = minutes.toUInt(), date = "2026-05-06", kind = kind, repeat = null))
            }
        }
        val expected = core.device.replan(Clock.style, noPins, plannerNow.value)
        tab("Today")
        button("Replan from now")
        // Said as it opens: the whole proposal in one sentence.
        shows(expected.announcement)
        checkBox("Lunch moves from").assertIsOn()
        checkBox("Review moves from").assertIsOn()
        checkBox("Review moves from").performClick()
        rule.waitForIdle()
        checkBox("Review moves from").assertIsOff()
        button("Make the changes checked")
        // Review kept where it is crowds what follows: the core proposes again around it.
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Walk moves from", substring = true)).fetchSemanticsNodes().isNotEmpty() }
        checkBox("Walk moves from").assertIsOn()
        // The snackbar may still be saying the first proposal; the list no longer has Review.
        assertTrue(rule.onAllNodes(hasText("Review moves from", substring = true) and SemanticsMatcher.keyIsDefined(SemanticsProperties.ToggleableState)).fetchSemanticsNodes().isEmpty())
        button("Make the changes checked")
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Make the changes checked")).fetchSemanticsNodes().isEmpty() }
        val day = core.device.plan("2026-05-06").blocks.associate { it.title to it.start }
        assertEquals("11:00", day["Review"])
        assertEquals("12:00", day["Lunch"])
    }

    @Test
    fun planTheDayGivesEachSittingItsReasonAndPlansAgainAroundOneTurnedDown() {
        seed {
            it.addBlock(newBlock(title = "Morning", at = "09:00", minutes = 30u, date = "tomorrow", kind = "work", repeat = null))
            it.addBlock(newBlock(title = "Afternoon", at = "14:00", minutes = 30u, date = "tomorrow", kind = "work", repeat = null))
            it.addTask("Report p1")
            it.addTask("Email p2")
            it.addTask("Filing p3")
        }
        tab("Today")
        press("Next day")
        button("Plan the day")
        shows("Report goes in Morning")
        rule.onNode(hasText("Report goes in Morning", substring = true) and hasText("Suggested because priority 1", substring = true)).assertExists()
        checkBox("Report goes in Morning").performClick()
        rule.waitForIdle()
        button("Plan the ones checked")
        // Report turned down for Morning, Morning goes to Filing next.
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Filing goes in Morning", substring = true)).fetchSemanticsNodes().isNotEmpty() }
        button("Plan the ones checked")
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Plan the ones checked")).fetchSemanticsNodes().isEmpty() }
        val planned = core.device.plan("tomorrow").blocks.associate { block -> block.title to block.assignments.map { it.title } }
        assertEquals(mapOf("Morning" to listOf("Filing"), "Afternoon" to listOf("Email")), planned)
    }

    @Test
    fun aTasksPageSaysItsHistoryAmongTheCoresLinesUnderAbout() {
        seed { it.addTask("draft the report") }
        tab("Tasks")
        row("draft the report").performClick()
        rule.waitForIdle()
        val history = core.device.showTask(core.device.listTasks("").rows.single().id).task.history
        assertTrue("a task has a history from the day it is added", history.isNotEmpty())
        rule.onNode(hasText("About") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)).performScrollTo()
        // The line's label, then what it says, one stop.
        rule.onNode(hasText("History") and hasText(history.first(), substring = true)).performScrollTo().assertExists()
    }

    /** The replanned day of the core's own tests, at its moment, and a block under way today. */
    private fun replannedDay() {
        plannerNow.value = "2026-05-06T10:40"
        seed {
            it.addBlock(newBlock(title = "All day", at = "00:00", minutes = 1440u, date = "today", kind = "work", repeat = null))
            for ((title, kind, at, minutes) in listOf(
                listOf("Deep work", "work", "09:00", "120"), listOf("Lunch", "break", "10:30", "30"), listOf("Review", "work", "11:00", "60"),
            )) {
                it.addBlock(newBlock(title = title, at = at, minutes = minutes.toUInt(), date = "2026-05-06", kind = kind, repeat = null))
            }
        }
    }

    @Test
    fun anotherOptionOnTheReplanScreenIsProposedInPlaceAndSaid() {
        replannedDay()
        val proposal = core.device.replan(Clock.style, noPins, plannerNow.value)
        val skip = proposal.alternatives.first { it.sentence.startsWith("Skip Lunch today") }
        assertTrue(skip.sentence, skip.sentence.startsWith("Skip Lunch today"))
        tab("Today")
        button("Replan from now")
        rule.onNode(hasText("Other options") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)).assertExists()
        button(skip.sentence)
        val taken = core.device.replan(Clock.style, skip.pins, plannerNow.value)
        shows(taken.announcement)
        checkBox("Lunch is skipped").assertIsOn()
        assertTrue("nothing does better, so no other options", rule.onAllNodes(hasText("Other options")).fetchSemanticsNodes().isEmpty())
        button("Make the changes checked")
        rule.waitUntil(5_000) { core.device.plan("2026-05-06").blocks.none { it.title == "Lunch" } }
    }

    @Test
    fun aBlocksReminderOpensItsDayWithTheBlockInHand() {
        // A day of its own, fixed: today's would hold now, which the day opens on.
        val date = "2030-06-12"
        seed {
            it.addBlock(newBlock(title = "Deep work", at = "9:00", minutes = 60u, date = date, kind = "work", repeat = null))
            it.addBlock(newBlock(title = "Admin", at = "14:00", minutes = 60u, date = date, kind = "work", repeat = null))
        }
        val series = core.device.plan(date).blocks.first { it.title == "Admin" }.series
        tab("Tasks")
        rule.runOnIdle { opened.value = 1L to ReminderOpened("block", series, date) }
        rule.waitUntil(5_000) { core.app.view.value?.focus == "block:$series@$date" }
        says("Admin", "work block")
    }

    @Test
    fun anOverrunsReplanButtonOpensReplanFromNow() {
        replannedDay()
        tab("Tasks")
        rule.runOnIdle { opened.value = 1L to ReminderOpened(Reminders.REPLAN, "", "") }
        rule.waitUntil(5_000) { rule.onAllNodes(hasText("Make the changes checked")).fetchSemanticsNodes().isNotEmpty() }
        checkBox("Lunch moves from").assertIsOn()
    }
}
