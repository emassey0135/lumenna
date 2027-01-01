import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// The places over the app — the iPad's sidebar and Browse's lists — each row's swipe actions,
/// custom actions and menu asked for directly, as VoiceOver offers them. The store is seeded
/// through the device, and the app takes that in.
@MainActor
final class BrowseTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        // A store of its own: Core takes its profile from here.
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    /// `screen` loaded and laid out.
    private func shown<Screen: UIViewController>(_ screen: Screen) -> Screen {
        screen.loadViewIfNeeded()
        screen.view.frame = CGRect(x: 0, y: 0, width: 400, height: 900)
        screen.beginAppearanceTransition(true, animated: false)
        screen.endAppearanceTransition()
        screen.view.layoutIfNeeded()
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
        return screen
    }

    /// What a row offers, each way: its swipes, its other accessibility actions, its menu.
    private struct Offered {
        var leading: [String] = []
        var trailing: [String]
        var custom: [String]
        var menu: [String]

        /// What VoiceOver, Switch Control and Full Keyboard Access list: the swipes, and the
        /// custom actions UIKit adds to them.
        var listed: [String] { leading + trailing + custom }
    }

    /// Runs the main loop until the app is still and `until` holds, as a person waits for the
    /// screen to settle: the app answers on a thread of its own.
    private func settle(_ until: () -> Bool = { true }, file: StaticString = #filePath, line: UInt = #line) {
        waitUntil(still: core.app, until, file: file, line: line)
    }

    /// The row's actions as the list splits them (`AppRowActions`): its swipes, its other
    /// accessibility actions, its context menu.
    private func offered(_ list: AppListViewController, _ item: Int) -> Offered {
        let split = list.rowActions(for: list.items[item])
        return Offered(
            leading: split.leading.map(\.title), trailing: split.trailing.map(\.title),
            custom: split.others.map(\.title), menu: split.actions.map(\.title)
        )
    }

    /// `list` shown once the app has taken in what was seeded and its rows are drawn.
    private func shownList<List: AppListViewController>(_ list: List) -> List {
        core.app.tick()
        settle()
        let shown = shown(list)
        settle { list.items.count > 0 }
        return shown
    }

    private func assertEachOnce(_ offered: Offered, _ actions: [LumennaApp.Offered], file: StaticString = #filePath, line: UInt = #line) {
        let names = actions.map(\.title)
        let listed = offered.listed
        XCTAssertEqual(listed.sorted(), names.sorted(), "each action listed once: \(offered)", file: file, line: line)
        XCTAssertEqual(Set(listed).count, listed.count, "nothing listed twice: \(offered)", file: file, line: line)
        let swiped = Set(actions.filter { $0.primary || [.expand, .collapse].contains($0.kind) }.map(\.title))
        XCTAssertTrue((offered.leading + offered.trailing).allSatisfy(swiped.contains), "only primary actions and folding swipe: \(offered)", file: file, line: line)
        XCTAssertEqual(offered.menu, names, "the menu has every action, in the app's order: \(offered)", file: file, line: line)
    }

    func testAPlacesEmojiIsDrawnBesideItsNameAndNeverInWhatVoiceOverSays() {
        let item = AppItem(key: "project:Work", title: "Work", detail: "3 tasks", spoken: "3 tasks", emoji: "💼")
        XCTAssertEqual(EmojiMark.shown(item.emoji), "💼", "drawn before the name")
        let speech = AppListScreen.speech(of: item)
        XCTAssertEqual(speech.label, "Work", "the name alone")
        XCTAssertEqual(speech.value, "3 tasks")
        XCTAssertNil(EmojiMark.shown(nil), "nothing drawn for none")
        XCTAssertNil(EmojiMark.shown(" "))
        XCTAssertEqual(EmojiMark.before("Deep work", "🧠"), "🧠 Deep work", "a complication's one line")
        XCTAssertEqual(EmojiMark.before("Deep work", nil), "Deep work")
    }

    func testTheSidebarOffersNewProjectAndCollapseOnItsProjectsHeading() throws {
        _ = try core.app.device.addLabel(name: "calls")
        let sidebar = shownList(SidebarViewController(core: core) { _ in })
        settle { sidebar.items.contains { $0.title == "calls" } }
        let keys = sidebar.items.map(\.key)
        let projects = try XCTUnwrap(keys.firstIndex(of: LumennaApp.sidebarKey(kind: .group(.projects))))
        XCTAssertEqual(offered(sidebar, projects).trailing, ["New Project", "Collapse"])
        let calls = try XCTUnwrap(sidebar.items.firstIndex { $0.title == "calls" })
        let label = offered(sidebar, calls)
        XCTAssertEqual(label.trailing, ["Rename", "Delete"], "a label's primary actions, the core's")
        let window = UIApplication.shared.supportsMultipleScenes ? ["Open in New Window"] : []
        XCTAssertEqual(label.custom, ["Merge Into", "Colour"] + window, "the rest, as Browse offers them: alone, it moves neither up nor down")
        for (index, item) in sidebar.items.enumerated() {
            assertEachOnce(offered(sidebar, index), item.actions)
        }
    }

    func testMoveUnderOffersWhatTheCoreOffersNotTheListAsFolded() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        _ = try core.app.device.addProject(name: "Reports", parent: "Work")
        _ = try core.app.device.addProject(name: "Home", parent: nil)
        let projects = shownList(PlacesViewController(core: core, group: .projects))
        settle { projects.items.contains { $0.title == "Home" } }
        let index = try XCTUnwrap(projects.items.firstIndex { $0.title == "Work" })
        // Folding Work away hides Reports from the list, and must not change what is offered.
        let collapse = try XCTUnwrap(projects.items[index].actions.first { $0.kind == .collapse })
        projects.perform(collapse, on: projects.items[index])
        settle { !projects.items.contains { $0.title == "Reports" } }
        let work = try XCTUnwrap(projects.items.first { $0.title == "Work" })
        let move = try XCTUnwrap(work.actions.first { $0.kind == .moveUnder })
        projects.perform(move, on: work)
        settle { core.app.view.asking?.choices != nil }
        XCTAssertEqual(core.app.view.asking?.choices?.choices.map(\.title), ["Home"])
    }

    func testBrowseListsTheCoresRowsCountingEveryProjectUnderAGroup() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        _ = try core.app.device.addProject(name: "Reports", parent: "Work")
        let browse = shownList(BrowseViewController(core: core))
        settle { browse.items.first { $0.key == LumennaApp.sidebarKey(kind: .group(.projects)) }?.detail == "3 projects" }
        XCTAssertEqual(browse.items.map(\.key), core.app.arrangement.browse.map(\.key), "the core's rows, in its order")
        let projects = try XCTUnwrap(browse.items.first { $0.key == LumennaApp.sidebarKey(kind: .group(.projects)) })
        XCTAssertEqual(projects.detail, "3 projects", "the Inbox, Work and Reports inside it")
        XCTAssertFalse(browse.items.contains { $0.key == LumennaApp.sidebarKey(kind: .place(.today)) }, "Today is a tab of its own")
    }

    func testAGroupsScreenIsTitledAndAddsAsItsHeading() throws {
        // None made, so nothing to wait for in the list: the screen once the app has the sidebar.
        core.app.tick()
        settle { core.app.groupScreen(.filters) != nil }
        let filters = shown(PlacesViewController(core: core, group: .filters))
        let screen = try XCTUnwrap(core.app.groupScreen(.filters))
        XCTAssertEqual(filters.title, screen.heading.title, "the heading's whole title")
        XCTAssertEqual(filters.addTitle, screen.heading.offered.first { $0.kind == .new }?.title)
    }

    func testTheWatchsRootListIsHomeWithoutSyncNowSinceItSyncsThroughItsPhone() {
        core.app.tick()
        settle { !core.app.view.sidebar.isEmpty }
        let actions = core.app.arrangement.watch.compactMap { row -> String? in
            if case let .action(action) = row { action.id } else { nil }
        }
        XCTAssertEqual(actions, ["new-task", "new-from-template", "undo", "redo", "what-now", "time-left", "energy-today", "settings"], "its iPhone section syncs it")
    }
}
