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
    private func wait(_ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !done(), Date() < deadline { settle(0.05) }
    }

    /// Sends `id` as its menu item or key does: to whatever answers it, from the first responder.
    private func choose(_ id: String) -> Bool {
        let command = KeyboardCommands.command(id)
        return UIApplication.shared.sendAction(command.action, to: nil, from: command, for: nil)
    }

    func testNewTaskOnAProjectAddsToIt() throws {
        _ = try core.app.device.addProject(name: "Garden", parent: nil)
        _ = try core.app.device.addTask(text: "weed #Garden")
        let root = try showRoot()
        core.app.send(.open(.project("Garden")))
        wait { core.app.view.place == .project("Garden") }
        root.showAppPlace(opening: nil)
        wait { core.app.view.place == .project("Garden") && core.app.view.list?.items.isEmpty == false }
        settle(0.5)
        XCTAssertTrue(choose("new-task"))
        wait { core.app.view.line != nil }
        XCTAssertEqual(core.app.view.place, .project("Garden"), "the project left for Tasks")
        XCTAssertEqual(core.app.view.line?.text.contains("#Garden"), true, "\(String(describing: core.app.view.line?.text))")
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
        let deadline = Date().addingTimeInterval(5)
        while core.app.view.place != .report, Date() < deadline { settle(0.05) }
        XCTAssertEqual(core.app.view.place, .report)
    }

    func testFilterTasksFromTodayOpensTheTasksWithTheFilterInHand() throws {
        let root = try showRoot()
        XCTAssertEqual(root.selectedIndex, 0)
        // Sent as a key command sends it: to whatever answers it, from the first responder.
        XCTAssertTrue(UIApplication.shared.sendAction(#selector(CommandActions.filterTasks), to: nil, from: nil, for: nil))
        var field: UIView?
        for _ in 0..<50 {
            guard field == nil else { break }
            settle(0.1)
            // The Tasks tab's one text field, SwiftUI's, whose name is on SwiftUI's own element.
            let tasks = root.selectedViewController?.view
            field = (UIResponder.first as? UIView).flatMap { ($0 is UITextView || $0 is UITextField) && tasks.map($0.isDescendant) == true ? $0 : nil }
        }
        XCTAssertEqual(root.selectedIndex, 1)
        XCTAssertNotNil(field, "the Filter is first responder")
    }
}
