import UIKit
import LumennaApp
import UserNotifications
import XCTest
@testable import Lumenna

/// What the reminders hand the notification center, given a store: the system's own center
/// cannot be relied on to fire in a test, so a stand-in records what it was given. Every
/// block is placed relative to now, so no test depends on the hour it runs.
@MainActor
final class ReminderScheduleTests: XCTestCase {
    private var core: Core!
    private var centre: Centre!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        centre = Centre()
    }

    /// Records what it is handed, holding what it was told is pending.
    final class Centre: NotificationCentre {
        var pending: [String] = []
        var scheduled: [UNNotificationRequest] = []
        var cancelled: [String] = []
        var categories: Set<UNNotificationCategory> = []
        var status: UNAuthorizationStatus = .authorized

        func pendingIdentifiers(_ done: @escaping ([String]) -> Void) { done(pending) }
        /// Whether it is slow to take what it is handed, and what it has yet to take.
        var holds = false
        var held: [() -> Void] = []
        /// Whether it takes nothing, as the system does until notifications are allowed.
        var refuses: () -> Bool = { false }
        func schedule(_ requests: [UNNotificationRequest], _ done: @escaping (_ refused: [String]) -> Void) {
            if holds { return held.append { [weak self] in self?.holds = false; self?.schedule(requests, done) } }
            guard !refuses() else { return done(requests.map(\.identifier)) }
            scheduled += requests
            done([])
        }
        func cancel(_ identifiers: [String]) { cancelled += identifiers }
        /// What is showing, and what was taken away.
        var shown: [(identifier: String, info: [AnyHashable: Any])] = []
        var takenAway: [String] = []
        func showing(_ done: @escaping ([(identifier: String, info: [AnyHashable: Any])]) -> Void) { done(shown) }
        func takeAway(_ identifiers: [String]) { takenAway += identifiers }
        func categories(_ done: @escaping (Set<UNNotificationCategory>) -> Void) { done(categories) }
        func useCategories(_ categories: Set<UNNotificationCategory>) { self.categories = categories }
        func authorization(_ done: @escaping (UNAuthorizationStatus) -> Void) { done(status) }
        func ask(_ done: @escaping (Bool) -> Void) {
            status = .authorized
            done(true)
        }
    }

    /// A one-off block starting `minutes` from now, on whatever day that is; its series.
    @discardableResult
    private func block(_ title: String, inMinutes minutes: Int) throws -> (series: String, start: Date) {
        let start = Date().addingTimeInterval(TimeInterval(minutes * 60))
        let parts = Calendar.current.dateComponents([.hour, .minute], from: start)
        _ = try core.app.device.addBlock(block: newBlock(
            title: title, at: String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0), minutes: 30,
            date: Clock.isoDay(start), kind: "work", repeat: nil
        ))
        let series = try XCTUnwrap(core.app.device.plan(date: Clock.isoDay(start)).blocks.first { $0.title == title }?.series)
        return (series, start)
    }

    /// Re-arms and waits for it to finish.
    private func rearm() {
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        let done = expectation(description: "re-armed")
        schedule.rearm { done.fulfill() }
        wait(for: [done], timeout: 5)
    }

    private func moment(_ request: UNNotificationRequest) -> Date? {
        (request.trigger as? UNCalendarNotificationTrigger)?.nextTriggerDate()
    }

    func testABlockIsHandedOverAtItsDefaultsMomentWithTheCoresWordsAndButtons() throws {
        let (_, start) = try block("Deep work", inMinutes: 60)
        rearm()
        XCTAssertEqual(centre.scheduled.count, 1, "the default, five minutes before it starts")
        let request = try XCTUnwrap(centre.scheduled.first)
        XCTAssertEqual(request.content.title, "Deep work")
        XCTAssertEqual(request.content.body, "Deep work starts in 5 minutes — nothing assigned yet")
        XCTAssertEqual(request.content.categoryIdentifier, Reminders.category())
        XCTAssertTrue(request.identifier.hasPrefix(Reminders.prefix))
        let fires = try XCTUnwrap(moment(request))
        let expected = Calendar.current.date(bySetting: .second, value: 0, of: start.addingTimeInterval(-5 * 60)) ?? start
        XCTAssertEqual(fires.timeIntervalSince1970, expected.timeIntervalSince1970, accuracy: 60, "at the core's moment")
        // By name: the carry and replan categories join it once any reminder has offered them.
        let category = try XCTUnwrap(centre.categories.first { $0.identifier == Reminders.category() })
        XCTAssertEqual(category.actions.map(\.title), ["Dismiss", "Snooze 10 Minutes"], "the core's words")
    }

    func testReArmingTwiceGivesTheSameIdentifierSoTheSystemReplacesRatherThanDuplicates() throws {
        try block("Deep work", inMinutes: 60)
        rearm()
        let first = centre.scheduled.map(\.identifier)
        centre.pending = first
        centre.scheduled = []
        rearm()
        XCTAssertEqual(centre.scheduled.map(\.identifier), first)
        XCTAssertTrue(centre.cancelled.isEmpty, "nothing still firing is cancelled")
    }

    func testWhatNoLongerFiresIsCancelledAndAnotherAppsNotificationsAreLeftAlone() throws {
        try block("Deep work", inMinutes: 60)
        centre.pending = ["\(Reminders.prefix)gone 2026-01-01", "something else"]
        rearm()
        XCTAssertEqual(centre.cancelled, ["\(Reminders.prefix)gone 2026-01-01"])
    }

    func testRemindersTurnedOffOnThisDeviceHandOverNothingAndCancelWhatWasPending() throws {
        try block("Deep work", inMinutes: 60)
        rearm()
        centre.pending = centre.scheduled.map(\.identifier)
        centre.scheduled = []
        _ = try core.app.device.setSetting(key: "reminders", value: "false")
        rearm()
        XCTAssertTrue(centre.scheduled.isEmpty)
        XCTAssertEqual(centre.cancelled, centre.pending)
    }

    func testOnlyTheEarliestSixtyStillToComeAreScheduled() {
        let now = Date()
        let due = (-5..<70).map { minutes in
            LumennaApp.DueReminder(
                key: "key\(minutes)", occurrence: "2026-10-10", at: Instant.rfc3339(now.addingTimeInterval(TimeInterval(minutes * 60 + 30))),
                target: "t", kind: "block", title: "T", text: "T starts", missed: "T started", dismiss: "Dismiss", snooze: "Snooze",
                carry: "", replan: "", stop: "", sitting: "", low: ""
            )
        }.reversed()
        let requests = Reminders.requests(Array(due), after: now)
        XCTAssertEqual(requests.count, Reminders.most)
        XCTAssertEqual(requests.first?.identifier, "\(Reminders.prefix)key0 2026-10-10", "the earliest still to come; past ones have fired")
    }

    /// What the device keeps under `key` in its own settings.
    private func deviceSetting(_ key: String) throws -> String? {
        let file = try Core.profileDirectory().appendingPathComponent("device-settings")
        return try String(contentsOf: file, encoding: .utf8).split(separator: "\n")
            .first { $0.hasPrefix("\(key)\t") }.map { String($0.dropFirst(key.count + 1)) }
    }

    func testWhatIsPastTheMostTheSystemHoldsIsNotCountedAsHandedOver() throws {
        for number in 0...Reminders.most {
            try block("Block \(number)", inMinutes: 60)
        }
        rearm()
        XCTAssertEqual(centre.scheduled.count, Reminders.most)
        let left = try XCTUnwrap(deviceSetting("reminders-left-out"), "the core is told of the one left out")
        XCTAssertEqual(left.split(separator: " ").count, 1)
        XCTAssertFalse(centre.scheduled.contains { left.hasPrefix("\($0.content.userInfo["key"] as? String ?? "")@") }, "the one not scheduled")
    }

    func testWhatTheSystemRefusesIsNotCountedAsHandedOverAndIsHandedOverOnceAllowed() throws {
        try block("Deep work", inMinutes: 60)
        centre.status = .notDetermined
        centre.refuses = { [centre] in centre!.status != .authorized }
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        schedule.follow()
        // A test's process is never let ask, but the system here is a stand-in.
        let profile = String(cString: getenv("LUMENNA_TEST_PROFILE"))
        unsetenv("LUMENNA_TEST_PROFILE")
        defer { setenv("LUMENNA_TEST_PROFILE", profile, 1) }
        let done = expectation(description: "asked")
        schedule.rearm(asking: true) { done.fulfill() }
        wait(for: [done], timeout: 5)
        setenv("LUMENNA_TEST_PROFILE", profile, 1)
        XCTAssertEqual(centre.scheduled.count, 0, "refused, the person not asked yet")
        XCTAssertNotNil(try deviceSetting("reminders-left-out"), "so the core is told")

        let deadline = Date().addingTimeInterval(5)
        while try deviceSetting("reminders-left-out") != nil, Date() < deadline {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        XCTAssertEqual(centre.scheduled.map(\.content.title), ["Deep work"], "allowed, it is handed over at once")
        XCTAssertNil(try deviceSetting("reminders-left-out"))
    }

    func testDismissFromTheNotificationIsTheCoresAndThatFiringIsNoLongerScheduled() throws {
        try block("Deep work", inMinutes: 60)
        rearm()
        let request = try XCTUnwrap(centre.scheduled.first)
        ReminderResponder(device: core.app.device) { _ in }.answer(Reminders.action("dismiss"), info: request.content.userInfo)
        centre.scheduled = []
        rearm()
        XCTAssertTrue(centre.scheduled.isEmpty, "dismissed, on every device")
    }

    func testAReminderShowingIsTakenAwayOnceItIsDealtWithElsewhereAndTheOthersStay() throws {
        // Both fired a few minutes ago, five minutes before their blocks, and are showing.
        try block("Deep work", inMinutes: 2)
        try block("Garden", inMinutes: 3)
        let due = try core.app.device.remindersDue(since: Instant.rfc3339(Date().addingTimeInterval(-600)), now: nil).due
        let deep = try XCTUnwrap(due.first { $0.title == "Deep work" })
        let garden = try XCTUnwrap(due.first { $0.title == "Garden" })
        centre.shown = [deep, garden].map { (Reminders.identifier($0), Reminders.content($0).userInfo) }
        // A summary of what was missed names no firing, so it stays.
        centre.shown.append(("\(Reminders.prefix)missed 2 x", [:]))
        rearm()
        XCTAssertEqual(centre.takenAway, [], "each is still due")
        // As a sync brings it from the other device.
        let firing = try XCTUnwrap(Reminders.firing(Reminders.content(deep).userInfo))
        _ = try core.app.device.answerReminder(button: "dismiss", firings: [firing])
        rearm()
        XCTAssertEqual(centre.takenAway, [Reminders.identifier(deep)])
    }

    func testSnoozeFromTheNotificationSchedulesItAgainTenMinutesFromNow() throws {
        try block("Deep work", inMinutes: 60)
        rearm()
        let request = try XCTUnwrap(centre.scheduled.first)
        ReminderResponder(device: core.app.device) { _ in }.answer(Reminders.action("snooze"), info: request.content.userInfo)
        centre.scheduled = []
        rearm()
        let again = try XCTUnwrap(centre.scheduled.first)
        XCTAssertEqual(again.identifier, request.identifier, "the same firing, replaced")
        let fires = try XCTUnwrap(moment(again))
        XCTAssertEqual(fires.timeIntervalSinceNow, 10 * 60, accuracy: 60)
    }

    func testChoosingTheNotificationOpensWhatItIsAbout() throws {
        let (series, start) = try block("Deep work", inMinutes: 60)
        rearm()
        let request = try XCTUnwrap(centre.scheduled.first)
        var opened: Launch?
        ReminderResponder(device: core.app.device) { opened = $0 }.answer(UNNotificationDefaultActionIdentifier, info: request.content.userInfo)
        XCTAssertEqual(opened, .block(series: series, day: Clock.isoDay(start)), "on the occurrence's day")
    }

    func testAProcessThatRunsShowsWhatCameDueOnceAndThenNothingMore() throws {
        try block("Deep work", inMinutes: 60)
        let fire = try XCTUnwrap(Instant.parse(core.app.device.upcomingReminders(until: Instant.rfc3339(Date().addingTimeInterval(3 * 3600))).due[0].at))
        let delivery = ReminderDelivery(device: core.app.device, centre: centre)
        XCTAssertTrue(delivery.deliver(now: Instant.rfc3339(fire.addingTimeInterval(-120))).isEmpty, "nothing owed from before it ran")
        let shown = delivery.deliver(now: Instant.rfc3339(fire.addingTimeInterval(60)))
        XCTAssertEqual(shown.map(\.content.title), ["Deep work"])
        XCTAssertNil(shown.first?.trigger, "shown at once")
        XCTAssertTrue(delivery.deliver(now: Instant.rfc3339(fire.addingTimeInterval(120))).isEmpty, "given once")
    }

    /// Sets this device's own settings as an earlier run left them, in the file the core
    /// keeps them in: what moments in the past cannot be made any other way.
    private func deviceSettings(_ values: [String: String]) throws {
        let profile = try Core.profileDirectory()
        let file = profile.appendingPathComponent("device-settings")
        let kept = ((try? String(contentsOf: file, encoding: .utf8)) ?? "")
            .split(separator: "\n").map(String.init)
            .filter { line in !values.keys.contains { line.hasPrefix("\($0)\t") } }
        let lines = kept + values.map { "\($0.key)\t\($0.value)" }
        try (lines.joined(separator: "\n") + "\n").write(to: file, atomically: true, encoding: .utf8)
    }

    func testAFiringPastTheArmedWindowIsCaughtUpAndShownOnce() throws {
        // One fired three minutes ago, recent enough to say as it is; one half an hour ago,
        // said in the summary. Both after the window last handed over ended.
        try block("Stand-up", inMinutes: 2)
        try block("Deep work", inMinutes: -25)
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        XCTAssertTrue(schedule.catchUp().isEmpty, "the first time, nothing is owed")
        let hoursAgo = { (hours: Double) in Instant.rfc3339(Date().addingTimeInterval(-hours * 3600)) }
        // As if last armed two hours ago, for a window that ran out an hour ago.
        try deviceSettings(["reminders-caught-up": hoursAgo(2), "reminders-armed-until": hoursAgo(1)])
        let shown = schedule.catchUp()
        XCTAssertEqual(shown.count, 2, "\(shown.map(\.content.body))")
        let fresh = try XCTUnwrap(shown.first { $0.content.title == "Stand-up" })
        XCTAssertNil(fresh.trigger, "shown at once")
        XCTAssertEqual(fresh.content.categoryIdentifier, Reminders.category(), "with Dismiss and Snooze")
        let summary = try XCTUnwrap(shown.first { $0.content.title.isEmpty })
        XCTAssertEqual(summary.content.body, "1 reminder missed: Deep work started.")
        XCTAssertTrue(schedule.catchUp().isEmpty, "shown once")
    }

    func testAFiringWithinTheArmedWindowIsTheSystemsToShowAndNotCaughtUp() throws {
        try block("Stand-up", inMinutes: 2)
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        schedule.catchUp()
        let hoursAgo = { (hours: Double) in Instant.rfc3339(Date().addingTimeInterval(-hours * 3600)) }
        try deviceSettings(["reminders-caught-up": hoursAgo(2), "reminders-armed-until": hoursAgo(-40)])
        XCTAssertTrue(schedule.catchUp().isEmpty, "the system kept what it was handed")
    }

    func testOneEditReArmsOnceAndReArmingCausesNoMore() throws {
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        schedule.follow()
        try block("Deep work", inMinutes: 60)
        NotificationCenter.default.post(name: Core.changed, object: nil)
        // Long enough for a re-arm that led to another, and that to a third, to show.
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 3))
        XCTAssertEqual(schedule.rearms, 1, "one edit, one re-arm, and nothing after")
        XCTAssertEqual(centre.scheduled.count, 1)
    }

    // MARK: - Carry Forward on a reminder

    private let day = "2026-05-06"

    private func reminder(carry: String, replan: String = "") -> LumennaApp.DueReminder {
        LumennaApp.DueReminder(
            key: "k", occurrence: day, at: "\(day)T10:00:00Z", target: "series", kind: "block", title: "Deep work",
            text: "Deep work ends now. Carry the rest forward?", missed: "Deep work ended", dismiss: "Dismiss",
            snooze: "Snooze", carry: carry, replan: replan, stop: "", sitting: "", low: ""
        )
    }

    /// The categories a centre has once it is given those `due` needs.
    private func given(_ due: [LumennaApp.DueReminder]) -> Set<UNNotificationCategory> {
        Reminders.giveCategories(for: due, to: centre)
        return centre.categories
    }

    func testANotificationShownByAnEarlierRunOfTheAppKeepsItsButtons() throws {
        // As the system has it from before this process started.
        let earlier = UNNotificationCategory(identifier: "dev.emassey0135.lumenna.reminder.earlier", actions: [], intentIdentifiers: [])
        centre.categories = [earlier]
        try block("Deep work", inMinutes: 60)
        rearm()
        XCTAssertTrue(centre.categories.contains { $0.identifier == earlier.identifier }, "still the system's to name its buttons by")
        XCTAssertTrue(centre.categories.contains { $0.identifier == Reminders.category() }, "beside the ones needed now")
    }

    func testTheSystemIsToldAButtonIsAnsweredOnlyOnceWhatItLeftIsScheduled() throws {
        try block("Deep work", inMinutes: 60)
        rearm()
        let request = try XCTUnwrap(centre.scheduled.first)
        centre.scheduled = []
        let schedule = ReminderSchedule(device: core.app.device, centre: centre)
        let done = expectation(description: "answered")
        var scheduled: [String]?
        centre.holds = true
        ReminderResponder(device: core.app.device, schedule: schedule) { _ in }.answer(Reminders.action("snooze"), info: request.content.userInfo) { [centre] in
            scheduled = centre!.scheduled.map(\.identifier)
            done.fulfill()
        }
        let deadline = Date().addingTimeInterval(5)
        while centre.held.isEmpty, Date() < deadline { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02)) }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.2))
        XCTAssertNil(scheduled, "the system has not taken it yet")
        centre.held.forEach { $0() }
        wait(for: [done], timeout: 5)
        XCTAssertEqual(scheduled, [request.identifier], "the snoozed reminder, handed over before the app may be suspended")
    }

    /// A block nearly over with work left short, and another to take it.
    func testCarryForwardFromTheNotificationCarriesTheRestAndDismissesTheReminderInOneChange() throws {
        let (series, start) = try block("Deep work", inMinutes: -25)
        try block("More work", inMinutes: 24 * 60)
        let on = Clock.isoDay(start)
        let task = try XCTUnwrap(core.app.device.addTask(text: "Essay").task?.id)
        let past = try XCTUnwrap(core.app.device.plan(date: on).blocks.first { $0.series == series })
        _ = try core.app.device.assign(task: task, block: past.id, date: on, minutes: 25)
        let due = try core.app.device.upcomingReminders(until: Instant.rfc3339(Date().addingTimeInterval(3600))).due
        let end = try XCTUnwrap(due.first { !$0.carry.isEmpty }, "\(due)")
        var answered = false
        ReminderResponder(device: core.app.device) { _ in }.answer(Reminders.action("carry"), info: Reminders.content(end).userInfo) { answered = true }
        XCTAssertTrue(answered)
        let left = try core.app.device.upcomingReminders(until: Instant.rfc3339(Date().addingTimeInterval(3600))).due
        XCTAssertFalse(left.contains { $0.key == end.key && $0.occurrence == end.occurrence }, "dismissed, on every device")
    }

    func testAReminderOfferingCarryForwardHasTheButtonBesideDismissAndSnooze() throws {
        let carried = reminder(carry: "Carry Forward")
        XCTAssertEqual(Reminders.content(carried).categoryIdentifier, Reminders.category("carry"))
        XCTAssertEqual(Reminders.content(reminder(carry: "")).categoryIdentifier, Reminders.category())
        let categories = given([reminder(carry: ""), carried])
        let carry = try XCTUnwrap(categories.first { $0.identifier == Reminders.category("carry") })
        XCTAssertEqual(carry.actions.map(\.title), ["Dismiss", "Snooze", "Carry Forward"])
        XCTAssertEqual(carry.actions.last?.identifier, Reminders.action("carry"))
        let plain = try XCTUnwrap(categories.first { $0.identifier == Reminders.category() })
        XCTAssertEqual(plain.actions.map(\.title), ["Dismiss", "Snooze"])
    }

    func testAnOverrunWarningHasAReplanButtonThatOpensTheAppAtReplanFromNow() throws {
        let warned = reminder(carry: "", replan: "Replan")
        XCTAssertEqual(Reminders.content(warned).categoryIdentifier, Reminders.category("replan"))
        let categories = given([warned])
        let replan = try XCTUnwrap(categories.first { $0.identifier == Reminders.category("replan") })
        XCTAssertEqual(replan.actions.map(\.title), ["Dismiss", "Snooze", "Replan"])
        XCTAssertEqual(replan.actions.last?.identifier, Reminders.action("replan"))
        XCTAssertTrue(replan.actions.last?.options.contains(.foreground) ?? false, "it brings the app to the front")

        var opened: Launch?
        let responder = ReminderResponder(device: core.app.device) { opened = $0 }
        responder.answer(Reminders.action("replan"), info: Reminders.content(warned).userInfo)
        XCTAssertEqual(opened, .replan(key: "k", occurrence: day))
    }

    // MARK: - A sitting's planned length running out

    /// A sitting of `minutes` in a block under way, its timer running; its identifier.
    private func runningSitting(minutes: UInt32) throws -> String {
        let (series, start) = try block("Deep work", inMinutes: -5)
        let task = try XCTUnwrap(core.app.device.addTask(text: "Essay").task?.id)
        let day = Clock.isoDay(start)
        let block = try XCTUnwrap(core.app.device.plan(date: day).blocks.first { $0.series == series })
        _ = try core.app.device.assign(task: task, block: block.id, date: day, minutes: minutes)
        let sitting = try XCTUnwrap(core.app.device.plan(date: day).blocks.first { $0.series == series }?.assignments.first?.id)
        _ = try AssistantStore(device: core.app.device).assist("start_timer", ["assignment": .text(sitting)])
        return sitting
    }

    func testATimeRunningOutOffersStopTimerThenDismissAndNeverSnooze() throws {
        let up = LumennaApp.DueReminder(
            key: "time-up s", occurrence: day, at: "\(day)T10:25:00Z", target: "task", kind: "task", title: "Essay",
            text: "Essay's 25 minutes are up", missed: "Essay's 25 minutes ran out", dismiss: "Dismiss", snooze: "",
            carry: "", replan: "", stop: "Stop Timer", sitting: "s", low: ""
        )
        let content = Reminders.content(up)
        XCTAssertEqual(content.categoryIdentifier, Reminders.category("stop"))
        XCTAssertEqual(content.userInfo["sitting"] as? String, "s", "what Stop Timer stops")
        let categories = given([up])
        let stop = try XCTUnwrap(categories.first { $0.identifier == Reminders.category("stop") })
        XCTAssertEqual(stop.actions.map(\.title), ["Stop Timer", "Dismiss"], "the core's order and words")
        XCTAssertEqual(stop.actions.map(\.identifier), [Reminders.action("stop"), Reminders.action("dismiss")])
        XCTAssertFalse(stop.actions.contains { $0.identifier == Reminders.action("snooze") }, "said once, never snoozed")
        XCTAssertFalse(stop.actions.contains { $0.options.contains(.foreground) }, "an ordinary notification, nothing opened")
        XCTAssertFalse(categories.contains { $0.actions.contains { $0.title.isEmpty } }, "no button named by an empty snooze")
    }

    func testATimerRunningWithAPlannedLengthArmsItsRunningOutWithItsSitting() throws {
        let sitting = try runningSitting(minutes: 20)
        rearm()
        let up = try XCTUnwrap(centre.scheduled.first { $0.content.categoryIdentifier == Reminders.category("stop") })
        XCTAssertEqual(up.content.userInfo["sitting"] as? String, sitting)
        let fires = try XCTUnwrap(moment(up))
        XCTAssertEqual(fires.timeIntervalSinceNow, 20 * 60, accuracy: 90, "when its planned length runs out")
        let category = try XCTUnwrap(centre.categories.first { $0.identifier == Reminders.category("stop") })
        XCTAssertEqual(category.actions.first?.title, "Stop Timer")
    }

    func testStopTimerFromTheNotificationStopsTheSittingsTimerAndItIsArmedNoMore() throws {
        try runningSitting(minutes: 20)
        rearm()
        let up = try XCTUnwrap(centre.scheduled.first { $0.content.categoryIdentifier == Reminders.category("stop") })
        ReminderResponder(device: core.app.device) { _ in }.answer(Reminders.action("stop"), info: up.content.userInfo)
        XCTAssertFalse(try core.app.device.timerControl().running, "the timer stopped")
        centre.scheduled = []
        rearm()
        XCTAssertFalse(centre.scheduled.contains { $0.content.categoryIdentifier == Reminders.category("stop") }, "nothing runs out now")
    }

    func testPausingTheTimerDisarmsItsRunningOut() throws {
        let sitting = try runningSitting(minutes: 20)
        rearm()
        XCTAssertTrue(centre.scheduled.contains { $0.content.categoryIdentifier == Reminders.category("stop") })
        _ = try core.app.device.pauseTimer(assignment: sitting)
        centre.scheduled = []
        rearm()
        XCTAssertFalse(centre.scheduled.contains { $0.content.categoryIdentifier == Reminders.category("stop") })
    }
}
