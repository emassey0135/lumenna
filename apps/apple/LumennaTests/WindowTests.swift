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
        let beside = core.another(on: .tasks)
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
        let beside = core.another(on: .tasks)
        waitUntil { beside.app.view.ready }
        beside.app.close()
        beside.app.send(.open(.blocks))
        waitUntil { self.core.app.isStill }
        XCTAssertNil(beside.app.current.view.place, "its screen is gone")
        XCTAssertTrue(core.app.view.ready, "and the first's is not")
    }

    func testAWindowIsBroughtBackOnThePlaceItWasLeftOnWhileThereIsOne() {
        waitUntil { self.core.app.view.ready }
        XCTAssertEqual(WindowPlace.place(WindowPlace.activity(.upcoming), core), .upcoming)
        XCTAssertNil(WindowPlace.place(nil, core))
        XCTAssertNil(WindowPlace.place(NSUserActivity(activityType: "dev.example.other"), core))
        let gone = LumennaApp.Place.project(id: UUID().uuidString, name: "Garden")
        XCTAssertNil(WindowPlace.place(WindowPlace.activity(gone), core))
    }
}
