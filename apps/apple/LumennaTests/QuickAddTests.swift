import LumennaApp
import XCTest
@testable import Lumenna

/// Quick add over the app's line, as the iPhone's, the iPad's, the Mac's and the watch's screens
/// share it.
@MainActor
final class QuickAddTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        core.app.send(.open(.tasks))
    }

    private func settle(_ until: () -> Bool = { true }) {
        let deadline = Date().addingTimeInterval(10)
        repeat {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
        } while !(core.app.isStill && until()) && Date() < deadline
    }

    func testALineTheAppRefusesStaysWithWhatWasTypedAndWhy() throws {
        let line = QuickAddModel(app: core.app)
        var finished = 0
        line.finished = { finished += 1 }
        XCTAssertEqual(line.open(), "")
        XCTAssertFalse(line.canAdd, "nothing to add yet")
        line.type("call the bank #Wrok")
        settle()
        line.add()
        settle { line.refused != nil }
        XCTAssertNotNil(line.refused, "the app's reason, in the readback's place")
        XCTAssertEqual(finished, 0, "the screen stays")
        XCTAssertEqual(core.app.current.view.line?.text, "call the bank #Wrok", "with what was typed")
        XCTAssertTrue(line.canAdd, "and it can be tried again")

        line.type("call the bank")
        XCTAssertNil(line.refused, "changed, it is a line of its own")
        line.add()
        XCTAssertFalse(line.canAdd, "added once, however often Return is pressed")
        settle { finished == 1 }
        XCTAssertEqual(finished, 1, "added, and only now does the screen go")
        XCTAssertEqual(core.app.view.list?.items.map(\.row.title), ["call the bank"])
        line.close()
        XCTAssertEqual(finished, 1)
    }

    func testALineRefusedAndPutAwayLeavesNothingBehindForTheNext() throws {
        let line = QuickAddModel(app: core.app)
        _ = line.open()
        line.type("call the bank #Wrok")
        line.add()
        settle { line.refused != nil }
        line.close()
        settle()
        XCTAssertNil(core.app.view.line)
        let next = QuickAddModel(app: core.app)
        XCTAssertEqual(next.open(), "")
        settle()
        XCTAssertNil(next.refused)
    }
}
