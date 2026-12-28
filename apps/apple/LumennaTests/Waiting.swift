import XCTest
@testable import Lumenna

extension XCTestCase {
    /// Runs the main loop until `until` holds and `app`, where one is given, is still, as a person
    /// waits for the screen to settle: the app answers on a thread of its own. One that never comes
    /// fails the test where it was waited for: gone on from in silence, what failed after it was
    /// put down to something else.
    @MainActor
    func waitUntil(still app: AppModel? = nil, _ until: () -> Bool, file: StaticString, line: UInt) {
        // Long, for a slow runner: only a wait that fails takes it all.
        let deadline = Date().addingTimeInterval(30)
        var held = false
        repeat {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
            held = app?.isStill != false && until()
        } while !held && Date() < deadline
        guard !held else { return }
        XCTFail(app?.isStill == false ? "the app was never still" : "what this waits for never came", file: file, line: line)
    }
}
