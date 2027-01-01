import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// More than one window over the one store: a screen of the app's for each.
@MainActor
final class WindowTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    private func waitUntil(file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) {
        waitUntil(done, file: file, line: line)
    }

    func testAnotherWindowHasAPlaceAndAQuestionOfItsOwnAndSaysWhatIsDoneInIt() throws {
        let beside = core.another(showing: "tasks")
        core.app.send(.open(.today))
        waitUntil { beside.app.view.ready && self.core.app.view.place == .today }
        XCTAssertEqual(beside.app.view.place, .tasks)
        beside.app.send(.day(.ask))
        waitUntil { beside.app.view.asking != nil }
        XCTAssertNil(core.app.view.asking, "asked in its own window alone")
        beside.app.send(.quickAdd("Call Sam"))
        waitUntil { beside.app.view.list?.items.contains { $0.row.title == "Call Sam" } == true }
        XCTAssertEqual(core.app.view.place, .today)
    }

    func testAWindowThatClosedIsNotOpenedAgainByWhatItsScreensSendAsTheyGo() {
        let beside = core.another(showing: "tasks")
        waitUntil { beside.app.view.ready }
        beside.app.close()
        beside.app.send(.open(.blocks))
        waitUntil { self.core.app.isStill }
        XCTAssertNil(beside.app.current.view.place, "its screen is gone")
        XCTAssertTrue(core.app.view.ready, "and the first's is not")
    }

    func testAWindowIsBroughtBackOnWhatItWasLeftOn() {
        XCTAssertEqual(WindowPlace.shows(WindowPlace.activity("upcoming")), "upcoming")
        XCTAssertNil(WindowPlace.shows(nil))
        XCTAssertNil(WindowPlace.shows(NSUserActivity(activityType: "dev.example.other")))
        // Its project gone since, on today.
        waitUntil { self.core.app.view.ready }
        XCTAssertEqual(core.another(showing: "project:\(UUID().uuidString)").app.view.place, .today)
    }

    func testAnIPadsNewWindowHasTheTaskKeptInHandOpenBesideItsList() throws {
        core.app.send(.quickAdd("Call Sam"))
        core.app.send(.quickAdd("Buy milk"))
        waitUntil { self.core.app.view.list?.items.count == 2 }
        let milk = try XCTUnwrap(core.app.view.list?.items.first { $0.row.title == "Buy milk" }?.key)
        let beside = core.another(showing: "tasks\nrow \(milk)")
        XCTAssertEqual(beside.app.view.focus, milk)
        XCTAssertTrue(IPadRoot(core: beside, showing: "tasks\nrow \(milk)").hasOpen)
        XCTAssertFalse(IPadRoot(core: core.another(showing: "tasks"), showing: "tasks").hasOpen, "a place alone opens no task")
    }
}
