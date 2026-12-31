import Contacts
import EventKit
import LumennaApp
import XCTest
@testable import Lumenna

/// What this device's own apps hold, as the core is handed it. A rule's words need nobody's leave; the
/// rest reads calendars, contacts and reminders the test makes, where the simulator was told it may
/// (`xcrun simctl privacy <device> grant calendar|reminders|contacts dev.emassey0135.lumenna`, as
/// `test-all.sh` does), and is skipped where it was not. On a Mac it is skipped but in a throwaway VM, which
/// says so (`test-mac-vm.sh`): a Mac in use holds its person's own.
@MainActor
final class DeviceDataTests: XCTestCase {
    private lazy var store = EKEventStore()
    private var made: [EKCalendar] = []

    override func tearDown() async throws {
        for calendar in made {
            try? store.removeCalendar(calendar, commit: true)
        }
    }

    private func onlyOnAThrowawayDevice() throws {
        #if os(macOS)
        try XCTSkipUnless(ProcessInfo.processInfo.environment["DEVICE_DATA"] != nil, "this Mac's own are its person's")
        #endif
    }

    private func calendar(_ kind: EKEntityType, _ title: String) throws -> EKCalendar {
        let calendar = EKCalendar(for: kind, eventStore: store)
        calendar.title = title
        calendar.cgColor = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        let sources = store.sources
        calendar.source = try XCTUnwrap(sources.first { $0.sourceType == .local } ?? store.defaultCalendarForNewEvents?.source ?? sources.first)
        try store.saveCalendar(calendar, commit: true)
        made.append(calendar)
        return calendar
    }

    /// Noon `days` from today.
    private func noon(_ days: Int) -> Date {
        Calendar.current.date(bySettingHour: 12, minute: 0, second: 0, of: Date().addingTimeInterval(Double(days) * 86400))!
    }

    func testARuleIsWrittenAsICalendarWritesIt() {
        let end = EKRecurrenceEnd(end: Date(timeIntervalSince1970: 1_800_000_000))
        let last = EKRecurrenceRule(
            recurrenceWith: .monthly, interval: 2, daysOfTheWeek: [EKRecurrenceDayOfWeek(.friday, weekNumber: -1)],
            daysOfTheMonth: nil, monthsOfTheYear: nil, weeksOfTheYear: nil, daysOfTheYear: nil, setPositions: nil, end: end
        )
        // Which day a week starts on is the device's, said wherever it is known.
        let written = { (rule: EKRecurrenceRule, allDay: Bool) in
            DeviceData.rule(rule, allDay: allDay).replacing(/;WKST=../, with: "")
        }
        XCTAssertEqual(written(last, false), "FREQ=MONTHLY;INTERVAL=2;BYDAY=-1FR;UNTIL=20270115T080000Z")
        let days = EKRecurrenceRule(
            recurrenceWith: .weekly, interval: 1, daysOfTheWeek: [EKRecurrenceDayOfWeek(.monday), EKRecurrenceDayOfWeek(.thursday)],
            daysOfTheMonth: nil, monthsOfTheYear: nil, weeksOfTheYear: nil, daysOfTheYear: nil, setPositions: nil, end: EKRecurrenceEnd(occurrenceCount: 5)
        )
        XCTAssertEqual(written(days, true), "FREQ=WEEKLY;BYDAY=MO,TH;COUNT=5")
    }

    func testTheCalendarsHereAreFollowedEachEventOnTheDaysTheDeviceHasItOn() throws {
        try onlyOnAThrowawayDevice()
        try XCTSkipUnless(EKEventStore.authorizationStatus(for: .event) == .fullAccess, "not allowed to read calendars here")
        let work = try calendar(.event, "Lumenna Work")
        let standup = EKEvent(eventStore: store)
        (standup.title, standup.calendar, standup.startDate, standup.endDate) = ("Standup", work, noon(-14), noon(-14).addingTimeInterval(1800))
        standup.recurrenceRules = [EKRecurrenceRule(recurrenceWith: .weekly, interval: 1, end: nil)]
        try store.save(standup, span: .futureEvents, commit: true)
        let trip = EKEvent(eventStore: store)
        (trip.title, trip.calendar, trip.isAllDay, trip.startDate, trip.endDate) = ("Trip", work, true, noon(3), noon(5))
        try store.save(trip, span: .thisEvent, commit: true)
        // Not next week, and a day later the week after.
        let days = { [self] in store.events(matching: store.predicateForEvents(withStart: noon(1), end: noon(30), calendars: [work])).filter { $0.title == "Standup" } }
        try store.remove(days()[0], span: .thisEvent, commit: true)
        let moved = days()[0]
        let was = try XCTUnwrap(moved.startDate)
        (moved.startDate, moved.endDate) = (was.addingTimeInterval(86400), was.addingTimeInterval(86400 + 1800))
        try store.save(moved, span: .thisEvent, commit: true)

        let (from, to) = (noon(-30), noon(60))
        let held = try XCTUnwrap(DeviceData().calendars(from: Int64(from.timeIntervalSince1970 * 1000), to: Int64(to.timeIntervalSince1970 * 1000), mayAsk: false))
        let told = try XCTUnwrap(held.first { $0.name == "Lumenna Work" })
        XCTAssertEqual(told.colour, "#FF0000")
        XCTAssertEqual(told.events.filter { $0.title == "Standup" && $0.insteadOf != nil }.count, 1, "\(told.events)")
        XCTAssertEqual(Set(told.events.filter { $0.title == "Standup" }.map(\.uid)).count, 1, "the day moved is a day of the same event")

        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        let core = try Core()
        let settings = SettingsModel(core: core)
        waitUntil(still: core.app, { settings.page("accounts")?.offered.isEmpty == false }, file: #filePath, line: #line)
        settings.act(try XCTUnwrap(settings.page("accounts")?.offered.first { $0.title == "Add Calendars on This Device" }))
        waitUntil(still: core.app, { core.app.view.asking != nil }, file: #filePath, line: #line)
        core.app.send(.answer(.yes))
        waitUntil(still: core.app, { core.app.view.sidebar.contains { $0.title == "Lumenna Work" } }, file: #filePath, line: #line)

        let day = { (days: Int) -> [String] in
            let writer = DateFormatter()
            writer.dateFormat = "yyyy-MM-dd"
            writer.locale = Foundation.Locale(identifier: "en_US_POSIX")
            return try core.app.device.plan(date: writer.string(from: self.noon(days))).blocks.map { $0.title }.filter { ["Standup", "Trip"].contains($0) }
        }
        XCTAssertEqual(try [-7, 0, 7, 14, 15, 21].map(day), [["Standup"], ["Standup"], [], [], ["Standup"], ["Standup"]])
        XCTAssertEqual(try [2, 3, 4, 5, 6].map(day), [[], ["Trip"], ["Trip"], ["Trip"], []])
    }

    func testRemindersAreHandedOverWithWhatIsSaidOfThem() throws {
        try onlyOnAThrowawayDevice()
        try XCTSkipUnless(EKEventStore.authorizationStatus(for: .reminder) == .fullAccess, "not allowed to read reminders here")
        let list = try calendar(.reminder, "Lumenna Shopping")
        let milk = EKReminder(eventStore: store)
        (milk.title, milk.notes, milk.calendar, milk.priority) = ("Buy milk", "Two litres", list, 1)
        milk.dueDateComponents = DateComponents(year: 2030, month: 1, day: 8, hour: 17, minute: 30)
        milk.recurrenceRules = [EKRecurrenceRule(recurrenceWith: .weekly, interval: 1, end: nil)]
        try store.save(milk, commit: true)
        let told = try XCTUnwrap(DeviceData().reminders(mayAsk: false)?.first { $0.list == "Lumenna Shopping" })
        XCTAssertEqual([told.title, told.notes, told.due, told.dueTime], ["Buy milk", "Two litres", "2030-01-08", "17:30"])
        XCTAssertEqual(told.priority, 1)
        XCTAssertEqual(told.rule?.hasPrefix("FREQ=WEEKLY"), true)
        XCTAssertFalse(told.done)
    }

    func testAContactsBirthdayAndAnniversaryAreHandedOver() throws {
        try onlyOnAThrowawayDevice()
        try XCTSkipUnless(CNContactStore.authorizationStatus(for: .contacts) == .authorized, "not allowed to read contacts here")
        let contacts = CNContactStore()
        let kim = CNMutableContact()
        (kim.givenName, kim.familyName) = ("Kim", "Lumenna")
        kim.birthday = DateComponents(month: 5, day: 12)
        kim.dates = [CNLabeledValue(label: CNLabelDateAnniversary, value: DateComponents(calendar: Calendar(identifier: .gregorian), year: 2015, month: 6, day: 1) as NSDateComponents)]
        let save = CNSaveRequest()
        save.add(kim, toContainerWithIdentifier: nil)
        try contacts.execute(save)
        defer {
            let remove = CNSaveRequest()
            remove.delete(kim)
            try? contacts.execute(remove)
        }
        let told = try XCTUnwrap(DeviceData().people(mayAsk: false)?.first { $0.name == "Kim Lumenna" })
        XCTAssertEqual(told.birthday, LumennaApp.YearlyDay(year: nil, month: 5, day: 12))
        XCTAssertEqual(told.anniversary, LumennaApp.YearlyDay(year: 2015, month: 6, day: 1))
    }
}
