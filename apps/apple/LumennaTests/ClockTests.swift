import LumennaApp
import XCTest
@testable import Lumenna

/// The core's dates on a device whose calendar is not the Gregorian one, as Thailand's and
/// Japan's often are.
@MainActor
final class ClockTests: XCTestCase {
    /// Sets the region as Settings does, and waits for Foundation to follow.
    private func region(_ identifier: String?) {
        if let identifier {
            UserDefaults.standard.set(identifier, forKey: "AppleLocale")
        } else {
            UserDefaults.standard.removeObject(forKey: "AppleLocale")
        }
        let changed = CFNotificationName("AppleLanguagePreferencesChangedNotification" as CFString)
        CFNotificationCenterPostNotification(CFNotificationCenterGetDarwinNotifyCenter(), changed, nil, nil, true)
        let deadline = Date().addingTimeInterval(5)
        while Locale.current.identifier != identifier ?? home, Date() < deadline {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        }
    }

    private let home = Locale.current.identifier

    override func tearDown() async throws { region(nil) }

    func testADayIsTheCoresOnADeviceWithAnotherCalendarAndWrittenInItsOwn() throws {
        // A Wednesday.
        for (calendar, year) in [("buddhist", "2569"), ("japanese", "8"), ("gregorian", "2026")] {
            region("en_US@calendar=\(calendar)")
            XCTAssertEqual("\(Calendar.current.identifier)", calendar)
            let written = Writing().date(year: 2026, month: 12, day: 30, withYear: true)
            XCTAssertTrue(written.contains("Wednesday") && written.contains("30") && written.contains(year), "\(calendar): \(written)")
        }
    }

    func testADueDateGivenToShortcutsIsItsDayOnADeviceWithAnotherCalendar() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        region("en_US@calendar=buddhist")
        let core = try Core()
        _ = try core.app.device.addTask(text: "call the bank 2030-12-30 at 9am")
        let document = try XCTUnwrap(core.app.device.searchResults(text: "bank").first)
        let entity = try XCTUnwrap(TaskEntity(document))
        XCTAssertEqual(entity.due.map(Clock.isoDay), "2030-12-30")
    }
}
