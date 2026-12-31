import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// The task list over the app: each row's actions as the list offers them (its swipes, its
/// other accessibility actions, its menu: `TaskListScreen.actions`), asked for and run
/// directly, without a swipe having to land. What VoiceOver lists of them is the VoiceOver UI
/// tests'. The store is seeded through the device, and the app takes that in.
@MainActor
final class TaskListTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        // A store of its own: Core takes its profile from here.
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    /// What a row offers, each way: its swipes, its other accessibility actions, its menu.
    private struct Offered {
        var leading: [String] = []
        var trailing: [String]
        var custom: [String]
        var menu: [String]

        /// What VoiceOver, Switch Control and Full Keyboard Access list: the swipes, and the
        /// accessibility actions SwiftUI adds to them.
        var listed: [String] { leading + trailing + custom }
    }

    /// Runs the main loop until the app is still and `until` holds, as a person waits for the
    /// screen to settle: the app answers on a thread of its own.
    private func settle(_ until: () -> Bool = { true }, file: StaticString = #filePath, line: UInt = #line) {
        waitUntil(still: core.app, until, file: file, line: line)
    }

    /// The task list of `place`, opened as its screen opens it, once the app has taken in what
    /// was seeded and listed it.
    private func shownTasks(_ place: LumennaApp.Place = .tasks) -> TaskListModel {
        core.app.tick()
        settle()
        let tasks = TaskListModel(core: core, place: place)
        tasks.appear()
        settle { core.app.view.place == place && tasks.shown.count == shownItems.count }
        return tasks
    }

    /// The project called `name`, as the app's sidebar has it.
    private func projectCalled(_ name: String) throws -> LumennaApp.Place {
        core.app.tick()
        settle()
        for case let .place(.project(id, title)) in core.app.view.sidebar.map(\.kind) where title == name { return .project(id: id, name: title) }
        return try XCTUnwrap(nil, "no project called \(name)")
    }

    /// The app's rows shown, not folded away.
    private var shownItems: [LumennaApp.Item] { (core.app.view.list?.items ?? []).filter { !$0.hidden } }

    /// The row's actions as the list splits them, each run as the list runs it.
    private func split(_ tasks: TaskListModel, _ item: Int) -> AppRowActions<LumennaApp.Offered> {
        let row = tasks.shown[item]
        return TaskListScreen.actions(of: row) { [weak tasks] action in tasks?.run(action, on: row) }
    }

    private func offered(_ tasks: TaskListModel, _ item: Int) -> Offered {
        let split = split(tasks, item)
        return Offered(
            leading: split.leading.map(\.title), trailing: split.trailing.map(\.title),
            custom: split.others.map(\.title), menu: split.actions.map(\.title)
        )
    }

    /// Runs the row's action called `title`, as VoiceOver's action does.
    private func run(_ title: String, _ tasks: TaskListModel, _ item: Int) {
        let split = split(tasks, item)
        guard let action = split.actions.first(where: { $0.title == title }) else {
            return XCTFail("no action called \(title) among \(split.actions.map(\.title))")
        }
        split.run(action)
    }

    private func assertEachOnce(_ offered: Offered, _ actions: [some RowAction], file: StaticString = #filePath, line: UInt = #line) {
        let names = actions.map(\.title)
        let listed = offered.listed
        XCTAssertEqual(listed.sorted(), names.sorted(), "each action listed once: \(offered)", file: file, line: line)
        XCTAssertEqual(Set(listed).count, listed.count, "nothing listed twice: \(offered)", file: file, line: line)
        let swiped = Set(actions.filter { $0.primary || [.expand, .collapse].contains($0.kind) }.map(\.title))
        XCTAssertTrue((offered.leading + offered.trailing).allSatisfy(swiped.contains), "only primary actions and folding swipe: \(offered)", file: file, line: line)
        XCTAssertEqual(offered.menu, names, "the menu has every action, in the app's order: \(offered)", file: file, line: line)
    }

    func testATaskOnTwoDaysOfUpcomingIsTwoRowsEachPutInHandAndActedOnByItself() throws {
        for title in ["essay", "email"] {
            _ = try core.app.device.addTask(text: "\(title) from tomorrow in 3 days")
        }
        let upcoming = shownTasks(.upcoming)
        let essays = upcoming.shown.filter { $0.row.title == "essay" }
        XCTAssertEqual(essays.count, 2, "the day it starts and the day it is due")
        XCTAssertEqual(Set(upcoming.shown.map(\.id)).count, upcoming.shown.count, "each row its own")
        let due = try XCTUnwrap(essays.last)

        upcoming.moved(to: due.id)
        settle()
        XCTAssertEqual(core.app.view.focus, due.item.key, "the second, not the first")
        XCTAssertEqual(upcoming.inHand, due)
        XCTAssertEqual(core.app.view.details?.task.id, due.row.id, "with the task's details beside it")

        // Done from its second row, both go, and focus lands on a row shown, the app's.
        let landed = upcoming.landed?.count ?? 0
        upcoming.key("mark-done", on: due)
        settle { !upcoming.shown.contains { $0.row.title == "essay" } }
        XCTAssertFalse(upcoming.shown.contains { $0.row.title == "essay" })
        XCTAssertGreaterThan(upcoming.landed?.count ?? 0, landed)
        XCTAssertEqual(upcoming.landed?.key, core.app.view.focus)
        XCTAssertNotNil(upcoming.inHand, "\(upcoming.shown.map(\.id))")
    }

    /// A task's actions after Mark Done, as the core gives them; Move to Trash is swiped.
    private let otherTaskActions = ["Edit Details", "Put in a Block", "Move to Project", "Make Subtask Of", "Wait For", "Energy", "Reminders", "Duplicate", "Save as Template"]

    func testATaskSwipesMarkDoneOneWayAndMoveToTrashTheOtherAndOffersTheRestOnceAsActions() throws {
        _ = try core.app.device.addTask(text: "water the plants")
        let tasks = shownTasks()
        let row = offered(tasks, 0)
        XCTAssertEqual(row.leading, ["Mark Done"])
        XCTAssertEqual(row.trailing, ["Move to Trash"])
        XCTAssertEqual(row.custom, otherTaskActions)
        assertEachOnce(row, tasks.shown[0].actions)
        run("Mark Done", tasks, 0)
        settle()
        XCTAssertTrue(try core.app.device.listTasks(query: "").rows.isEmpty, "completed, so no longer listed")
    }

    func testATaskWithSubtasksAlsoOffersCollapse() throws {
        _ = try core.app.device.addTask(text: "essay")
        _ = try core.app.device.addTask(text: "outline")
        let rows = try core.app.device.listTasks(query: "").rows
        let essay = try XCTUnwrap(rows.first { $0.title == "essay" })
        let outline = try XCTUnwrap(rows.first { $0.title == "outline" })
        _ = try core.app.device.moveTask(id: outline.id, to: .parent(id: essay.id))
        let tasks = shownTasks()
        XCTAssertEqual(offered(tasks, 0).trailing, ["Move to Trash", "Collapse"])
        assertEachOnce(offered(tasks, 0), tasks.shown[0].actions)
        run("Collapse", tasks, 0)
        settle { tasks.shown.count == 1 }
        XCTAssertEqual(tasks.shown.count, 1, "the subtask is folded away")
        XCTAssertEqual(offered(tasks, 0).trailing, ["Move to Trash", "Expand"])
        XCTAssertEqual(offered(tasks, 0).menu.last, "Expand")
    }

    func testATrashedTaskSwipesRestoreAndDeleteFromTrashAndOffersErasePermanentlyOnlyAsAnAction() throws {
        let added = try core.app.device.addTask(text: "old idea")
        _ = try core.app.device.trashTask(id: try XCTUnwrap(added.task?.id))
        let trash = shownTasks(.trash)
        XCTAssertTrue(offered(trash, 0).leading.isEmpty, "nothing to mark done in the trash")
        XCTAssertEqual(offered(trash, 0).trailing, ["Restore", "Delete from Trash"])
        XCTAssertEqual(offered(trash, 0).custom, ["Erase Permanently"], "never a swipe, which a stray gesture could run")
        XCTAssertEqual(offered(trash, 0).menu, ["Restore", "Delete from Trash", "Erase Permanently"])
        assertEachOnce(offered(trash, 0), trash.shown[0].actions)
        run("Restore", trash, 0)
        settle()
        XCTAssertEqual(try core.app.device.listTasks(query: "").rows.map(\.title), ["old idea"])
    }

    func testErasePermanentlyAsksFirstAndOnceConfirmedTheTaskIsGoneFromTheTrash() throws {
        let added = try core.app.device.addTask(text: "the secret")
        _ = try core.app.device.trashTask(id: try XCTUnwrap(added.task?.id))
        let trash = shownTasks(.trash)
        run("Erase Permanently", trash, 0)
        settle { core.app.view.asking != nil }
        guard case let .confirm(title, message, yes) = core.app.view.asking?.question else {
            return XCTFail("a confirmation first: \(String(describing: core.app.view.asking?.question))")
        }
        XCTAssertEqual(title, "Erase the secret permanently?")
        XCTAssertTrue(message.hasPrefix("Permanently erase — rebuilds your database and re-syncs all devices."), message)
        XCTAssertEqual(yes, "Erase Permanently")
        XCTAssertEqual(try core.app.device.listTasks(query: "deleted").rows.map(\.title), ["the secret"], "nothing erased before the answer")
        core.app.send(.answer(.yes))
        settle { (try? core.app.device.listTasks(query: "deleted").rows.isEmpty) == true }
        XCTAssertTrue(try core.app.device.listTasks(query: "deleted").rows.isEmpty)
        XCTAssertTrue(try core.app.device.listTasks(query: "").rows.isEmpty)
    }

    func testTheAccountsPageSaysWhatThisDeviceSignsInWithAndImportsOnceTheAppHasAskedForTheToken() throws {
        let settings = SettingsModel(core: core)
        settle { settings.page("accounts")?.offered.isEmpty == false }
        let page = try XCTUnwrap(settings.page("accounts"))
        XCTAssertEqual(page.lines, ["This device signs in with nothing."])
        XCTAssertEqual(page.offered.map(\.title), ["Import from Todoist", "Import from Reminders", "Add Calendar Account", "Add Calendars on This Device", "Add Birthdays from Contacts"])
        settings.act(page.offered[0])
        settle { core.app.view.asking != nil }
        guard case let .text(_, label, _, _, _, yes, _) = core.app.view.asking?.question else {
            return XCTFail("it asks for the token: \(String(describing: core.app.view.asking?.question))")
        }
        XCTAssertEqual([label, yes], ["API token", "Import"])
        core.app.send(.cancel)
    }

    func testSettingsOfferEraseEverythingDeletedWhichAsksFirstThenEmptiesTheTrash() throws {
        let added = try core.app.device.addTask(text: "the secret")
        _ = try core.app.device.trashTask(id: try XCTUnwrap(added.task?.id))
        core.app.tick()
        settle()
        let settings = SettingsModel(core: core)
        settle { core.app.view.settings != nil }
        let page = try XCTUnwrap(settings.page("export"))
        XCTAssertEqual(page.offered.map(\.title), ["Erase Everything Deleted"])
        XCTAssertTrue(page.offered[0].destructive)
        XCTAssertTrue(page.offeredCaption.hasPrefix("Takes what was deleted out of the history"), "the core's caption beneath: \(page.offeredCaption)")
        settings.act(page.offered[0])
        settle { core.app.view.asking != nil }
        guard case let .confirm(_, message, yes) = core.app.view.asking?.question else {
            return XCTFail("a confirmation first: \(String(describing: core.app.view.asking?.question))")
        }
        XCTAssertTrue(message.hasPrefix("Permanently erase — rebuilds your database and re-syncs all devices."), message)
        XCTAssertEqual(yes, "Erase Everything Deleted")
        core.app.send(.answer(.yes))
        settle { (try? core.app.device.listTasks(query: "deleted").rows.isEmpty) == true }
        XCTAssertTrue(try core.app.device.listTasks(query: "deleted").rows.isEmpty)
    }

    func testMarkingDoneFromTheKeyboardIsTheRowsOwnAction() throws {
        _ = try core.app.device.addTask(text: "water the plants")
        core.app.tick()
        settle()
        let tasks = TaskListViewController(core: core, place: .tasks)
        tasks.loadViewIfNeeded()
        tasks.beginAppearanceTransition(true, animated: false)
        tasks.endAppearanceTransition()
        // The first row is in hand as soon as the list opens: the Task menu's commands act on it.
        settle { core.app.view.list?.items.isEmpty == false && core.app.view.focus != nil }
        XCTAssertTrue(tasks.canPerformAction(#selector(TaskListViewController.runOnTask(_:)), withSender: nil))
        tasks.runOnTask(KeyboardCommands.command("mark-done"))
        settle()
        XCTAssertTrue(try core.app.device.listTasks(query: "").rows.isEmpty, "completed, so no longer listed")
    }

    /// A list's screen, opened as the window opens it, its first row in hand.
    private func opened(_ place: LumennaApp.Place) -> TaskListViewController {
        core.app.tick()
        settle()
        let tasks = TaskListViewController(core: core, place: place)
        tasks.loadViewIfNeeded()
        tasks.beginAppearanceTransition(true, animated: false)
        tasks.endAppearanceTransition()
        settle { core.app.view.place == place && core.app.view.list?.items.isEmpty == false && core.app.view.focus != nil }
        return tasks
    }

    func testCommandDeleteMovesATaskToTheTrashAndOnATrashedOneAsksToDeleteItFromThereNeverToEraseIt() throws {
        _ = try core.app.device.addTask(text: "the secret")
        opened(.tasks).runOnTask(KeyboardCommands.command("trash-task"))
        settle { (try? core.app.device.listTasks(query: "").rows.isEmpty) == true }
        XCTAssertTrue(try core.app.device.listTasks(query: "").rows.isEmpty, "moved to the trash")

        opened(.trash).runOnTask(KeyboardCommands.command("trash-task"))
        settle { core.app.view.asking != nil }
        guard case let .confirm(title, message, _) = core.app.view.asking?.question else {
            return XCTFail("a confirmation first: \(String(describing: core.app.view.asking?.question))")
        }
        XCTAssertEqual(title, "Delete the secret from the trash?")
        XCTAssertTrue(message.hasPrefix("Undo can bring it back"), "Delete from Trash's question, not Erase Permanently's: \(message)")
    }

    func testTheTimeReportListsTheCoresSumsUnderTheirHeadingsWithNothingToCheckOrDo() throws {
        let report = shownTasks(.report)
        XCTAssertFalse(report.checks, "sums, not tasks to check off")
        XCTAssertTrue(report.shown.isEmpty)
        XCTAssertFalse(report.readback.isEmpty, "the core's words for nothing logged")
        XCTAssertEqual(report.title, LumennaApp.placeTitle(place: .report))

        // Half an hour logged on a task in a block under way.
        let start = Date().addingTimeInterval(-5 * 60)
        let parts = Calendar.current.dateComponents([.hour, .minute], from: start)
        let day = Clock.isoDay(start)
        _ = try core.app.device.addBlock(block: newBlock(
            title: "Deep work", at: String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0), minutes: 60, date: day
        ))
        let task = try XCTUnwrap(core.app.device.addTask(text: "Essay").task?.id)
        let block = try XCTUnwrap(core.app.device.plan(date: day).blocks.first { $0.title == "Deep work" })
        _ = try core.app.device.assign(task: task, block: block.id, date: day, minutes: 25)
        let sitting = try XCTUnwrap(core.app.device.plan(date: day).blocks.first { $0.title == "Deep work" }?.assignments.first?.id)
        _ = try AssistantStore(device: core.app.device).assist("start_timer", ["assignment": .text(sitting)])
        _ = try core.app.device.stopTimer(assignment: sitting, minutes: 30)

        let logged = shownTasks(.report)
        settle { !logged.shown.isEmpty }
        XCTAssertEqual(logged.shown.first?.row.role, "group", "a heading over its sums")
        XCTAssertEqual(logged.shown.first?.item.heading, true, "marked a heading for VoiceOver")
        XCTAssertTrue(logged.shown.contains { $0.row.role == "total" })
        XCTAssertTrue(logged.shown.filter { $0.row.role == "total" }.allSatisfy { $0.actions.isEmpty }, "a sum has nothing to do to it")
    }

    func testAProjectsSectionIsAHeadingRowAndItsTasksAreNot() throws {
        _ = try core.app.device.addProject(name: "Garden", parent: nil)
        _ = try AssistantStore(device: core.app.device).assist("add_section", ["project": .text("Garden"), "name": .text("Beds")])
        _ = try core.app.device.addTask(text: "weed #Garden /Beds")
        let garden = shownTasks(try projectCalled("Garden"))
        settle { garden.shown.contains { $0.row.title == "weed" } }
        let beds = try XCTUnwrap(garden.shown.first { $0.row.title == "Beds" }, "\(garden.shown.map(\.row.title))")
        XCTAssertTrue(beds.item.heading, "the app marks a section's heading, which the row's trait follows")
        let weed = try XCTUnwrap(garden.shown.first { $0.row.title == "weed" })
        XCTAssertFalse(weed.item.heading)
    }

    func testASectionsHintIsWhatActivatingItDoesAndNotATasks() throws {
        _ = try core.app.device.addProject(name: "Garden", parent: nil)
        let assistant = AssistantStore(device: core.app.device)
        _ = try assistant.assist("add_section", ["project": .text("Garden"), "name": .text("Beds")])
        _ = try assistant.assist("add_section", ["project": .text("Garden"), "name": .text("Pond")])
        _ = try core.app.device.addTask(text: "weed #Garden /Beds")
        let garden = shownTasks(try projectCalled("Garden"))
        func hint(_ title: String) throws -> String {
            let row = try XCTUnwrap(garden.shown.first { $0.row.title == title }, "\(garden.shown.map(\.row.title))")
            return TaskListScreen.hint(of: row, in: garden.place)
        }
        XCTAssertEqual(try hint("weed"), Wording.showsDetails)
        XCTAssertEqual(try hint("Beds"), "Collapse")
        XCTAssertEqual(try hint("Pond"), "Rename", "nothing under it to fold")
        let beds = try XCTUnwrap(garden.shown.first { $0.row.title == "Beds" })
        garden.key("open", on: beds)
        settle { !garden.shown.contains { $0.row.title == "weed" } }
        XCTAssertEqual(try hint("Beds"), "Expand")
    }

    func testAProjectInReviewAndATrashedTaskHintAtWhatActivatingThemDoes() throws {
        _ = try core.app.device.addTask(text: "the secret")
        opened(.tasks).runOnTask(KeyboardCommands.command("trash-task"))
        settle { (try? core.app.device.listTasks(query: "").rows.isEmpty) == true }
        let trash = shownTasks(.trash)
        settle { !trash.shown.isEmpty }
        let secret = try XCTUnwrap(trash.shown.first)
        XCTAssertEqual(TaskListScreen.hint(of: secret, in: .trash), "Restore")
        // A project's review comes due a week after it is made, so its row is made here.
        var item = secret.item
        item.row.role = "project"
        let open = LumennaApp.Offered(
            kind: .openProject, subject: .project, title: "Open Project", sentence: "Open project", destructive: false, primary: true, other: nil, asks: .nothing
        )
        XCTAssertEqual(TaskListScreen.hint(of: TaskListModel.Row(item: item, line: nil, actions: [open]), in: .review), "Open Project")
    }

    /// Renamed here or on another device, a project is the same place: its list went on showing
    /// what it had, its place compared name and all.
    func testAProjectRenamedKeepsItsListAndTakesItsNewName() throws {
        let garden = try core.app.device.projectPlace("Garden")
        _ = try core.app.device.addTask(text: "weed #Garden")
        let list = shownTasks(garden)
        let entry = try XCTUnwrap(core.app.view.sidebar.first { $0.title == "Garden" })
        core.app.run(try XCTUnwrap(entry.offered.first { $0.kind == .rename }), on: entry.key, side: .sidebar)
        settle { core.app.view.asking != nil }
        core.app.send(.answer(.text(text: "Allotment")))
        settle { core.app.view.title == "Allotment" }
        _ = try core.app.device.addTask(text: "mow #Allotment")
        core.app.tick()
        settle { core.app.view.list?.items.count == 2 }
        XCTAssertTrue(list.here)
        XCTAssertEqual(list.title, "Allotment")
        XCTAssertEqual(list.shown.map(\.row.title), ["weed", "mow"])
        let mow = try XCTUnwrap(list.shown.last)
        list.key("mark-done", on: mow)
        settle { list.shown.count == 1 }
        XCTAssertEqual(try core.app.device.listTasks(query: "").rows.map(\.title), ["weed"])
    }

    /// Two devices can each make a project, a label or a filter of one name, and both stay.
    func testTwoPlacesOfOneNameEachShowAndActOnTheirOwn() throws {
        let twins = core.app.seedTwins()
        settle { core.app.view.sidebar.filter { $0.title == "Work" }.count == 2 }
        for (place, title) in zip(twins.projects, ["ours", "theirs"]) {
            let list = shownTasks(place)
            core.app.key("new-task")
            settle { core.app.view.line != nil }
            core.app.send(.quickAdd((core.app.view.line?.text ?? "") + title))
            settle { list.shown.map(\.row.title) == [title] }
        }
        let ours = shownTasks(twins.projects[0])
        XCTAssertEqual(ours.shown.map(\.row.title), ["ours"])
        // The first one's list is not the second's, though each is called Work.
        let theirs = shownTasks(twins.projects[1])
        XCTAssertFalse(ours.here)
        XCTAssertEqual(theirs.shown.map(\.row.title), ["theirs"])
        // And an action on one's row in the sidebar is done to it alone.
        let keys = core.app.view.sidebar.filter { $0.title == "Work" }.map(\.key)
        XCTAssertEqual(keys, twins.projects.map(\.key))
        let entry = try XCTUnwrap(core.app.sidebarEntry(keys[1]))
        core.app.run(try XCTUnwrap(entry.offered.first { $0.kind == .archive }), on: entry.key, side: .sidebar)
        let archived = { (key: String) in self.core.app.sidebarEntry(key)?.offered.contains { $0.kind == .unarchive } }
        settle { archived(keys[1]) == true }
        XCTAssertEqual(archived(keys[0]), false)
        for place in twins.labels + twins.filters {
            _ = shownTasks(place)
            XCTAssertEqual(core.app.view.place?.key, place.key)
        }
    }
}
