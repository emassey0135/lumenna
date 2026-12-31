import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// The iPhone's keyboard commands, run as UIKit runs a key command: down the responder chain
/// from the screen in front. For a key the simulator keeps from the app (⌘F, from its second
/// launch on), this is what shows the command does what it says.
@MainActor
final class KeyboardCommandTests: XCTestCase {
    private var core: Core!
    private var window: UIWindow!

    override func setUp() async throws {
        // A store of its own: Core takes its profile from here.
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    override func tearDown() async throws {
        window?.isHidden = true
        window = nil
    }

    /// The iPhone's root in a window of its own, in front, on Today.
    private func showRoot() throws -> RootTabs {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let root = RootTabs(core: core)
        window = UIWindow(windowScene: scene)
        window.rootViewController = root
        window.makeKeyAndVisible()
        settle()
        return root
    }

    private func settle(_ seconds: TimeInterval = 0.2) {
        RunLoop.current.run(until: Date(timeIntervalSinceNow: seconds))
    }

    /// The core's menus, against what the bar and the key commands hold.
    func testEveryCommandOfTheCoresMenusIsInTheKeyboardsButThoseThatAreElsewhere() {
        let listed = Set(["file", "edit", "view", "task", "day"].flatMap(Commands.ids).filter { !$0.isEmpty })
        let held = KeyboardCommands.commands.map(\.id)
        XCTAssertEqual(Set(held).union(KeyboardCommands.elsewhere), listed)
        XCTAssertEqual(held.count, Set(held).count, "iPadOS takes a command once")
        for id in ["devices", "back-up", "restore-backup", "export-import", "open-task", "move-to-top", "restore-task", "erase-task", "erase-permanently"] {
            XCTAssertTrue(held.contains(id), "\(id) is in no menu")
        }
    }

    /// A key without a command, or two commands with one, reaches nothing.
    func testEveryKeyIsACommandsOfItsOwn() {
        let keys = KeyboardCommands.all.map { "\($0.modifierFlags.rawValue) \($0.input ?? "")" }
        XCTAssertEqual(keys.count, Set(keys).count)
        XCTAssertTrue(CommandKey.all.keys.allSatisfy { Commands.title($0) != $0 }, "a key for no command of the core's")
    }

    func testCommandFIsTheIPhonesFilterTasks() {
        let filter = KeyboardCommands.all.first { $0.input == "f" && $0.modifierFlags == .command }
        XCTAssertEqual(filter?.action, #selector(CommandActions.filterTasks))
        XCTAssertEqual(filter?.title, "Filter Tasks")
    }

    func testCommandSevenIsTheTimeReportAndShiftCommandTTimeLeftInTheCoresWords() {
        let report = KeyboardCommands.all.first { $0.input == "7" && $0.modifierFlags == .command }
        XCTAssertEqual(report?.id, "go-report")
        XCTAssertEqual(report?.title, Commands.title("go-report"))
        let left = KeyboardCommands.all.first { $0.input == "t" && $0.modifierFlags == [.command, .shift] }
        XCTAssertEqual(left?.action, #selector(CommandActions.timeLeft))
        XCTAssertEqual(left?.title, Commands.title("time-left"))
    }

    /// Waits for `done`, the turns of the app and the screens' own drawn meanwhile.
    private func wait(file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) {
        waitUntil(done, file: file, line: line)
    }

    /// The list on the tab shown, on the screen or still on its way there.
    private func front(_ root: RootTabs) -> TaskListViewController? {
        (root.selectedViewController as? UINavigationController)?.topViewController as? TaskListViewController
    }

    /// Sends `id` as its menu item or key does: to whatever answers it, from the first responder.
    private func choose(_ id: String) -> Bool {
        let command = KeyboardCommands.command(id)
        return UIApplication.shared.sendAction(command.action, to: nil, from: command, for: nil)
    }

    func testTheDaysKeysMoveTheMonthShownInWeeksAndMonths() throws {
        let root = try showRoot()
        XCTAssertTrue(choose("show-month"))
        wait { front(root)?.place == .weeks && front(root)?.offers("next-day") == true }
        let month = core.app.view.list?.announcement
        XCTAssertNotNil(core.app.view.focus, "the day in hand")
        XCTAssertTrue(choose("next-day"))
        wait { core.app.view.list?.announcement != month }
        let next = KeyboardCommands.command("next-day")
        front(root)?.validate(next)
        XCTAssertEqual(next.title, "Next Month")
        XCTAssertTrue(choose("go-to-now"))
        wait { core.app.view.list?.announcement == month }
        // The buttons over its rows, and the rest in its menu.
        let weeks = try XCTUnwrap(front(root))
        XCTAssertEqual(core.app.view.screenActions.filter(ScreenActionBar.moves).map(\.title), ["Previous Month", "Next Month", "Go to Day", "This Month"])
        // Before iOS 26 the item says them by group alone once SwiftUI has had it.
        let bar = weeks.navigationItem
        let items = bar.rightBarButtonItems ?? bar.trailingItemGroups.flatMap(\.barButtonItems)
        let menu = try XCTUnwrap(items.compactMap(\.menu).first)
        XCTAssertEqual(menu.children.map(\.title), ["Week", "Month", "Quarter", "Year", "Print"])
    }

    /// A project the app has in its sidebar, which is where one is opened from.
    private func garden() throws -> LumennaApp.Place {
        let place = try core.app.device.projectPlace("Garden")
        core.app.tick()
        wait { core.app.view.sidebar.contains { $0.key == place.key } }
        return place
    }

    func testNewTaskOnAProjectAddsToIt() throws {
        let garden = try garden()
        _ = try core.app.device.addTask(text: "weed #Garden")
        let root = try showRoot()
        core.app.send(.open(garden))
        wait { core.app.view.place == garden }
        root.showAppPlace(opening: nil)
        // The project's own screen, not only the app's place, which was the project before it.
        wait { front(root)?.place == garden && front(root)?.offers("new-task") == true }
        XCTAssertTrue(choose("new-task"))
        wait { core.app.view.line != nil }
        XCTAssertEqual(core.app.view.place, garden, "the project left for Tasks")
        XCTAssertEqual(core.app.view.line?.text.contains("#Garden"), true, "\(String(describing: core.app.view.line?.text))")
    }

    /// Pressed as soon as a project is chosen, before its screen has come in or the app's list for
    /// it been drawn, which on a slow device is long enough to press a key in.
    func testNewTaskPressedWhileAProjectIsOpeningAddsToIt() throws {
        let garden = try garden()
        _ = try core.app.device.addTask(text: "weed #Garden")
        let root = try showRoot()
        XCTAssertTrue(choose("go-report"))
        wait { front(root)?.place == .report && core.app.view.place == .report }
        let browse = try XCTUnwrap((root.selectedViewController as? UINavigationController)?.viewControllers.first as? BrowseViewController)
        _ = browse.show(.place(garden))
        XCTAssertEqual(front(root)?.offers("new-task"), false, "not there yet")
        XCTAssertTrue(choose("new-task"))
        wait { core.app.view.line != nil }
        XCTAssertEqual(core.app.view.place, garden, "the project left for Tasks")
        XCTAssertEqual(core.app.view.line?.text, "#Garden ")
        XCTAssertEqual(front(root)?.place, garden)
        XCTAssertNotNil(front(root)?.presentedViewController, "quick add, over it")
    }

    /// The same of Filter Tasks: the filter of the project opening, not of all tasks.
    func testFilterTasksPressedWhileAProjectIsOpeningFiltersIt() throws {
        let garden = try garden()
        let root = try showRoot()
        XCTAssertTrue(choose("go-report"))
        wait { front(root)?.place == .report && core.app.view.place == .report }
        let browse = try XCTUnwrap((root.selectedViewController as? UINavigationController)?.viewControllers.first as? BrowseViewController)
        _ = browse.show(.place(garden))
        root.filterTasks()
        wait { UIResponder.first is UITextInput }
        XCTAssertEqual(core.app.view.place, garden, "the project left for Tasks")
        XCTAssertEqual(front(root)?.place, garden)
    }

    /// A place that never comes to the screen: the command is still done, as with none in front.
    func testAPlaceThatNeverComesIsNotWaitedForForGood() throws {
        let list = TaskListViewController(core: core, place: .tasks)
        var answered = false
        TaskListViewController.inFront(
            offering: "new-task", app: core.app, until: Date(timeIntervalSinceNow: 0.3), front: { list }, coming: { _ in true },
            then: { shown in
                XCTAssertNil(shown)
                answered = true
            }
        )
        XCTAssertFalse(answered, "waited for at first")
        wait { answered }
    }

    /// The iPad's columns, whose place is set at once and drawn a moment later.
    func testNewTaskPressedAsTheIPadsPlaceChangesAddsToIt() throws {
        let garden = try garden()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "the iPhone has tabs")
        let root = IPadRoot(core: core)
        window = UIWindow(windowScene: scene)
        window.rootViewController = root
        window.makeKeyAndVisible()
        wait { core.app.view.place == .today && core.app.isStill }
        root.show(.place(garden))
        root.newTask()
        wait { core.app.view.line != nil }
        XCTAssertEqual(core.app.view.place, garden, "the project left for Tasks")
        XCTAssertEqual(core.app.view.line?.text, "#Garden ")
    }

    /// Today's rows are rows as any list's: the Task menu acts on the one in hand, not on nothing.
    func testATaskCommandOnTodayActsOnTheRowInHand() throws {
        _ = try core.app.device.addBlock(block: newBlock(title: "Deep work", at: "23:00", minutes: 30, date: nil))
        _ = try showRoot()
        core.app.tick()
        func block() -> String? { core.app.view.day?.items.first { $0.kind == .block }?.key }
        wait { block() != nil && core.app.isStill }
        core.app.send(.focus(try XCTUnwrap(block())))
        wait { core.app.view.focus == block() }
        XCTAssertTrue(choose("trash-task"), "nothing took it")
        wait { core.app.view.asking != nil }
        guard case let .confirm(title, _, _) = core.app.view.asking?.question else { return XCTFail("nothing asked") }
        XCTAssertEqual(title, "Delete Deep work?")
    }

    /// Named for what it would do to the task it would go to, as the menu opens.
    func testMarkDoneIsNamedForTheTaskItWouldGoTo() throws {
        let id = try core.app.device.addTask(text: "weed").affected.tasks.first ?? ""
        let list = TaskListViewController(core: core, place: .tasks)
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        window = UIWindow(windowScene: scene)
        window.rootViewController = UINavigationController(rootViewController: list)
        window.makeKeyAndVisible()
        core.app.tick()
        wait { core.app.view.place == .tasks && core.app.view.focus != nil && core.app.isStill }
        let command = KeyboardCommands.command("mark-done")
        list.validate(command)
        XCTAssertEqual(command.title, "Mark Done")
        core.app.key("mark-done")
        let form = TaskDetailViewController(core: core, id: id)
        form.loadViewIfNeeded()
        form.viewWillAppear(false)
        wait { core.app.view.details?.task.id == id && core.app.view.details?.task.state.contains("completed") == true }
        form.validate(command)
        XCTAssertEqual(command.title, "Mark Not Done")
        XCTAssertTrue(form.canPerformAction(command.action, withSender: command), "never dimmed: its key would say nothing")
    }

    /// The iPad's columns: the form while focus is in it, else the row in hand, else, the list
    /// holding none, the form's task.
    func testATaskCommandGoesToTheOpenTaskWhereTheListHasNoRow() throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "the iPhone shows one at a time")
        let id = try core.app.device.addTask(text: "weed").affected.tasks.first ?? ""
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let root = IPadRoot(core: core)
        window = UIWindow(windowScene: scene)
        window.rootViewController = root
        window.makeKeyAndVisible()
        root.show(.place(.tasks))
        wait { core.app.view.place == .tasks && core.app.view.focus != nil && core.app.isStill }
        let list = try XCTUnwrap(root.list.topViewController as? TaskListViewController)
        root.open(TaskDetailViewController(core: core, id: id))
        wait { core.app.view.details?.task.id == id }
        core.app.send(.filter("p1"))
        wait { core.app.view.focus == nil && core.app.isStill }
        settle()
        XCTAssertTrue(list.becomeFirstResponder())
        XCTAssertTrue(choose("mark-done"), "nothing took it")
        wait { (try? core.app.device.listTasks(query: "").rows.isEmpty) == true }
    }

    func testDevicesAndPairingOpensItsSettingsPage() throws {
        let root = try showRoot()
        XCTAssertTrue(choose("devices"))
        wait { (root.selectedViewController as? UINavigationController)?.topViewController is DevicesViewController }
        XCTAssertTrue((root.selectedViewController as? UINavigationController)?.topViewController is DevicesViewController)
    }

    func testGoToTimeReportFromTodayOpensItInBrowse() throws {
        let root = try showRoot()
        XCTAssertTrue(choose("go-report"))
        wait { front(root)?.place == .report && core.app.view.place == .report }
    }

    func testFilterTasksFromTodayOpensTheTasksWithTheFilterInHand() throws {
        let root = try showRoot()
        XCTAssertEqual(root.selectedIndex, 0)
        // Sent as a key command sends it: to whatever answers it, from the first responder.
        XCTAssertTrue(UIApplication.shared.sendAction(#selector(CommandActions.filterTasks), to: nil, from: nil, for: nil))
        // The Tasks tab's one text field, SwiftUI's, whose name is on SwiftUI's own element.
        wait {
            guard let field = UIResponder.first as? UIView, field is UITextView || field is UITextField else { return false }
            return root.selectedViewController?.view.map(field.isDescendant) == true
        }
        XCTAssertEqual(root.selectedIndex, 1)
    }

    /// As on a phone so busy that the app has yet to answer with what a place just opened has.
    func testFilterTasksIsNotForgottenWhereTheAppHasYetToDrawTheList() throws {
        let garden = try garden()
        let root = try showRoot()
        let list = TaskListViewController(core: core, place: garden)
        list.focusFilter()
        (root.selectedViewController as? UINavigationController)?.pushViewController(list, animated: false)
        wait {
            guard let field = UIResponder.first as? UIView, field is UITextView || field is UITextField else { return false }
            return field.isDescendant(of: list.view)
        }
    }
}
