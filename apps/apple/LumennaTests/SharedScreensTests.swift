import LumennaApp
import UIKit
import XCTest
@testable import Lumenna

/// What every Apple app's screens follow (`Shared/`), driven over a store of the test's own as a
/// screen drives it: the app's questions, the sidebar as a list says it, the block form, pairing,
/// an export's file, and the ways in from outside.
@MainActor
final class SharedScreensTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        // A store of its own: Core takes its profile from here.
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    /// Runs the main loop until the app is still and `until` holds, as a person waits for the
    /// screen to settle: the app answers on a thread of its own.
    private func settle(_ until: () -> Bool = { true }, file: StaticString = #filePath, line: UInt = #line) {
        waitUntil(still: core.app, until, file: file, line: line)
    }

    /// Asks as a platform would, keeping what it was asked: only a line of text is answered here.
    private final class Asker: QuestionAsking {
        var asked: [(title: String, initial: String, problem: String?, day: String?, answer: (String?) -> Void)] = []

        func text(title: String, label: String, initial: String, hint: String, problem: String?, yes: String, syntax: LumennaApp.Syntax?, day: String?, answered: @escaping (String?) -> Void) {
            asked.append((title, initial, problem, day, answered))
        }

        func confirm(title: String, message: String, yes: String, destructive: Bool, answered: @escaping (Bool) -> Void) { answered(false) }
        /// The pick asked, for the test to answer.
        var picking: (offered: [Lumenna.Offered], answer: (Picked) -> Void)?
        func pick(title: String, offered: [Lumenna.Offered], yes: String, answered: @escaping (Picked) -> Void) { picking = (offered, answered) }
        func choose(title: String, message: String, answers: [(id: String, title: String)], destructive: Bool, answered: @escaping (String?) -> Void) { answered(nil) }
        func tell(title: String, _ sentence: String) {}
        func withdraw() { withdrawn += 1 }
        var withdrawn = 0
    }

    func testAQuestionTheAppClosesIsTakenDownAndTheNextIsStillAsked() throws {
        let asker = Asker()
        let questions = AppQuestions(app: core.app, asker: asker) { _ in }
        core.app.send(.open(.today))
        settle { core.app.view.day != nil }
        core.app.send(.day(.ask))
        settle { !asker.asked.isEmpty }
        // A widget, a control or a quick action, the question never answered: the app closes it.
        core.app.send(.launch("today"))
        settle { asker.withdrawn == 1 }
        XCTAssertEqual(asker.withdrawn, 1, "taken down, since the app has none open")
        core.app.send(.day(.ask))
        settle { asker.asked.count == 2 }
        XCTAssertEqual(asker.asked.count, 2, "and the next question is asked")
        // The sheet that went reports its going as a cancel: no answer to the question now open.
        asker.asked[0].answer(nil)
        settle()
        XCTAssertNotNil(core.app.current.view.asking, "the second question is still open")
        // Replaced by another before it was answered: taken down for it.
        let project = try XCTUnwrap(core.app.view.sidebar.first { $0.key == "group:Projects" }?.offered.first { $0.kind == .new })
        core.app.run(project, on: "group:Projects", side: .sidebar)
        settle { asker.asked.count == 3 }
        XCTAssertEqual(asker.asked.count, 3)
        asker.asked[1].answer("tomorrow")
        settle()
        XCTAssertEqual(core.app.view.day?.date, Clock.isoDay(.now), "an answer to a question gone answers nothing")
        asker.asked[2].answer("Garden")
        settle { if case .project(_, "Garden") = core.app.view.place { true } else { false } }
        XCTAssertEqual(asker.asked.count, 3, "answered once, asked once")
        _ = questions
    }

    /// A project whose name another has offers to be merged into it, an action like any other.
    func testAProjectWhoseNameAnotherHasOffersToBeMergedIntoItAndAsksWhich() throws {
        let twins = core.app.seedTwins()
        _ = try core.app.device.addProject(name: "Garden", parent: nil)
        settle { core.app.view.sidebar.filter { $0.title == "Work" }.count == 2 }
        let row = try XCTUnwrap(core.app.sidebarItems().first { $0.key == twins.projects[0].key })
        let merge = try XCTUnwrap(row.actions.first { $0.kind == .mergeInto })
        XCTAssertFalse(core.app.sidebarItems().first { $0.title == "Garden" }?.actions.contains { $0.kind == .mergeInto } ?? true)
        let asker = Asker()
        let questions = AppQuestions(app: core.app, asker: asker) { _ in }
        core.app.run(merge, on: row.key, side: .sidebar)
        settle { asker.picking != nil }
        let picking = try XCTUnwrap(asker.picking)
        XCTAssertEqual(picking.offered.map(\.title), ["Work"], "the other of its name")
        picking.answer(.chose(picking.offered[0].id))
        settle { core.app.view.sidebar.filter { $0.title == "Work" }.count == 1 }
        XCTAssertEqual(core.app.view.sidebar.filter { $0.title == "Work" }.map(\.key), [twins.projects[0].key], "the older of the two stays, whichever was picked")
        _ = questions
    }

    func testGoToDayIsAskedWithTheDayShownAndARefusedDayIsAskedAgainWithWhy() throws {
        let asker = Asker()
        let questions = AppQuestions(app: core.app, asker: asker) { _ in }
        // The day first, once the app holds the store: asked for at once, on a slow runner
        // Go to Day came before the store, with no day to open on, and asked nothing.
        core.app.send(.open(.today))
        settle { core.app.view.day != nil }
        core.app.send(.day(.ask))
        settle { !asker.asked.isEmpty }
        let first = try XCTUnwrap(asker.asked.first)
        XCTAssertEqual(first.day, Clock.isoDay(.now), "the calendar opens on the day shown, today")
        first.answer("someday soon")
        settle { asker.asked.count == 2 }
        let again = try XCTUnwrap(asker.asked.last)
        XCTAssertNotNil(again.problem, "why, in the core's words")
        XCTAssertEqual(again.initial, "someday soon", "with what was typed")
        let tomorrow = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 1, to: .now))
        again.answer(Clock.isoDay(tomorrow))
        settle { core.app.view.asking == nil }
        XCTAssertEqual(core.app.view.day?.date, Clock.isoDay(tomorrow))
        _ = questions
    }

    /// The Projects screen's rows, the core's (`GroupScreen`).
    private func projectRows() -> [AppItem] {
        core.app.groupScreen(.projects)?.shown ?? []
    }

    func testAGroupsScreenLeavesOutWhatIsFoldedAndSaysTheLevelWhereItChanges() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        _ = try core.app.device.addProject(name: "Reports", parent: "Work")
        _ = try core.app.device.addProject(name: "Home", parent: nil)
        settle { projectRows().contains { $0.title == "Reports" } }
        let projects = projectRows().filter { ["Work", "Reports", "Home"].contains($0.title) }
        XCTAssertEqual(projects.map(\.title), ["Work", "Reports", "Home"])
        XCTAssertEqual(projects.map(\.level), [nil, "level 2", "level 1"], "said only where it changes")
        XCTAssertEqual(projects[0].expanded, true)
        let collapse = try XCTUnwrap(projects[0].actions.first { $0.kind == .collapse })
        core.app.run(collapse, on: projects[0].key, side: .sidebar)
        settle { !projectRows().contains { $0.title == "Reports" } }
        let folded = try XCTUnwrap(projectRows().first { $0.title == "Work" })
        XCTAssertEqual(folded.expanded, false)
        XCTAssertTrue(folded.spoken?.contains("collapsed") == true, folded.spoken ?? "")
    }

    func testANewBlockTypedInTheFormIsSavedAndTheFormCloses() throws {
        openBlockForm()
        let form = AppBlockFormModel(core: core)
        var closed = false
        form.close = { closed = true }
        settle()
        form.fields.title = "Deep work"
        settle()
        form.save()
        settle { closed }
        XCTAssertTrue(closed, "the app let the form go")
        XCTAssertTrue(try core.app.device.plan(date: nil).blocks.contains { $0.title == "Deep work" })
    }

    func testPairingOpensOnTheCoresWordsAndAnEmptyCodeIsRefusedInThem() throws {
        // The Devices page first, as pairing is opened from it, once the app holds the store:
        // pairing's words come with it.
        core.app.send(.devices(.show))
        settle { core.app.view.devices != nil }
        let pairing = PairingModel(core: core, thisDevice: "this iPhone", name: "Test iPhone")
        XCTAssertEqual(pairing.status, pairing.words.intro)
        var said: String?
        pairing.failed = { said = $0 }
        pairing.entered = "   "
        pairing.join()
        XCTAssertEqual(said, pairing.words.needCode, "asked for a code, not paired with nothing")
    }

    func testPairingOpensAgainOnTheScreenOpenedAfterOneHasEnded() throws {
        core.app.send(.devices(.show))
        settle { core.app.view.devices != nil }
        for turn in ["first", "second"] {
            let pairing = PairingModel(core: core, thisDevice: "this iPhone", name: "Test iPhone")
            pairing.begin()
            settle { core.app.view.devices?.pairing != nil }
            XCTAssertNotNil(core.app.view.devices?.pairing, "nothing to wait or join with on the \(turn) screen")
            pairing.cancel()
            settle { core.app.view.devices?.pairing == nil }
            XCTAssertNil(core.app.view.devices?.pairing)
        }
    }

    func testAnExportGoesToTheLatestRequestAlone() throws {
        // Once the app holds the store: asked sooner, on a slow runner, there was nothing yet
        // to export.
        core.app.send(.open(.today))
        settle { core.app.view.day != nil }
        var first = 0
        var latest: [LumennaApp.SaveFile] = []
        core.app.file(from: .settings(.export(.json))) { _ in first += 1 }
        core.app.file(from: .settings(.export(.json))) { latest.append($0) }
        settle { !latest.isEmpty }
        settle()
        XCTAssertEqual(first, 0, "the earlier request was replaced")
        XCTAssertEqual(latest.count, 1, "and the latest answered once")
        XCTAssertFalse(latest[0].bytes.isEmpty)
    }

    func testAListMadeForAPlaceTheAppHasLeftDoesNotPullTheAppBack() {
        // As the Mac's window opens: its first turn shows the app's first place, Tasks, while
        // the window has already asked for the day.
        core.app.send(.open(.tasks))
        settle { core.app.view.place == .tasks }
        core.app.send(.open(.today))
        TaskListModel(core: core, place: .tasks).appear()
        settle()
        XCTAssertEqual(core.app.view.place, .today, "the day the window asked for, not Tasks again")
    }

    func testTheAppIconsQuickActionsAreTheCoresLaunchesAndHandEachBack() {
        let items = QuickActions.items
        XCTAssertEqual(items.map(\.localizedTitle), LumennaApp.launchShortcuts().map(\.title))
        XCTAssertEqual(items.compactMap(QuickActions.launch(of:)), LumennaApp.launchShortcuts().map(\.id))
        XCTAssertNil(QuickActions.launch(of: UIApplicationShortcutItem(type: "elsewhere", localizedTitle: "Other")))
    }

    func testALaunchWaitsForWhatShowsTheAppAgainOnceItsSceneHasGone() {
        var handled: [Launch] = []
        Launches.shared.handle { handled.append($0) }
        Launches.shared.letGo()
        Launches.shared.ask("today")
        XCTAssertTrue(handled.isEmpty, "not sent to a window no longer there")
        var next: [Launch] = []
        Launches.shared.handle { next.append($0) }
        XCTAssertEqual(next, [.core("today")])
        Launches.shared.letGo()
    }

    func testATaskOpenedFromOutsideIsTheOneShownThoughItsListWasLeftFilteredOnAnother() throws {
        let essay = try XCTUnwrap(core.app.device.addTask(text: "essay").task?.id)
        _ = try core.app.device.addTask(text: "groceries")
        core.app.tick()
        core.app.send(.open(.tasks))
        core.app.send(.filter("search:groceries"))
        settle { core.app.view.list?.items.count == 1 }
        core.app.send(.open(.today))
        settle()
        var opened: String?
        core.app.launch(.core("task:\(essay)")) { opened = $0 }
        settle { opened != nil }
        XCTAssertEqual(opened, essay)
        XCTAssertEqual(core.app.view.details?.task.title, "essay", "its details, not those of the row in hand before")
        // One gone since is no task to open: the app says it is gone.
        var answered = false
        core.app.launch(.core("task:0199c0de-0000-7000-8000-000000000000")) { opened = $0; answered = true }
        settle { answered }
        XCTAssertNil(opened)
    }

    /// Has the app open a new block's form, once it has read its store: before that none opens.
    private func openBlockForm() {
        settle { !core.app.view.sidebar.isEmpty }
        core.app.send(.open(.today))
        core.app.send(.block(.new(start: nil, minutes: nil)))
        settle { core.app.view.blockForm != nil }
    }

    /// The new block's form, open.
    private func blockForm() -> AppBlockFormModel {
        openBlockForm()
        let model = AppBlockFormModel(core: core)
        settle()
        return model
    }

    func testABlocksDayAndStartAreLinesReadAsTypedAndARefusedOneStaysAsItWasTyped() throws {
        let model = blockForm()
        model.fields.title = "Deep work"
        model.start = "elevenish"
        model.day = "tomorrow"
        settle()
        XCTAssertEqual(model.start, "elevenish", "the start the person set, not the day's")
        model.save()
        settle { model.failure != nil }
        XCTAssertEqual(model.failure?.contains("elevenish"), true, "\(model.failure ?? "")")
        XCTAssertEqual([model.day, model.start], ["tomorrow", "elevenish"], "as they were typed")
        model.start = "9am"
        model.save()
        settle { core.app.view.blockForm == nil }
        XCTAssertEqual(try core.app.device.plan(date: "tomorrow").blocks.map { [$0.title, $0.start] }, [["Deep work", "09:00"]])
    }

    /// The picker beside a line shows what the line says, and what it is set to is read back.
    func testAPickerShowsWhatItsLineSaysAndFillsItAsTheCoreReadsIt() throws {
        let device = core.app.device
        let tomorrow = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 1, to: .now))
        XCTAssertEqual(LinePart.day.read("tomorrow", on: device).map(Clock.isoDay), Clock.isoDay(tomorrow))
        XCTAssertEqual(LinePart.day.written(tomorrow), Clock.isoDay(tomorrow))
        XCTAssertEqual(LinePart.time.read("2:30pm", on: device).map(Clock.clock), "14:30")
        for unsaid in ["", "somed"] {
            XCTAssertNil(LinePart.day.read(unsaid, on: device), "the picker stays as it was")
            XCTAssertNil(LinePart.time.read(unsaid, on: device))
        }
        XCTAssertEqual([LinePart.day.name, LinePart.time.name], ["Choose a Day", "Choose a Time"])
    }

    func testADayLeftEmptyIsTheOneThePickerOpensOnAndOneChosenOrTypedIsTheLines() throws {
        var given: [String?] = []
        let asked = DayAsked(label: "Day", hint: "", typed: "", problem: nil, day: "2031-05-06", device: core.app.device) { given.append($0) }
        asked.go()
        asked.askAgain(problem: "no such day") { given.append($0) }
        XCTAssertEqual([asked.problem, "\(asked.refusals)"], ["no such day", "1"])
        // Chosen in the calendar, which fills the line.
        asked.typed = LinePart.day.written(try XCTUnwrap(Clock.day("2031-05-09")))
        asked.go()
        asked.go()
        XCTAssertEqual(given, ["2031-05-06", "2031-05-09"], "answered once each time it is asked")
    }

    func testABlockLongerThanADayIsRefusedInTheCoresWordsAndOneOfADayIsMade() throws {
        let model = blockForm()
        model.fields.title = "Away"
        model.start = "00:00"
        model.day = "tomorrow"
        model.minutes = AppBlockFormModel.longest + 5
        model.save()
        settle { model.failure != nil }
        XCTAssertEqual(model.failure?.contains("24 hours"), true, "\(model.failure ?? "")")
        XCTAssertEqual(model.minutes, AppBlockFormModel.longest + 5, "left to be put right")
        model.minutes = AppBlockFormModel.longest
        model.save()
        settle { core.app.view.blockForm == nil }
        XCTAssertEqual(try core.app.device.plan(date: "tomorrow").blocks.map(\.durationMins), [1440])
    }

    func testABlockWithNoTimeOfDayAsksHowManyDaysAndKeepsItsPlaceAndItsLink() throws {
        let model = blockForm()
        XCTAssertTrue(model.shows("start") && model.shows("travel_minutes") && !model.shows("days"))
        model.fields.allDay = true
        settle { model.shows("days") }
        XCTAssertFalse(model.shows("start") || model.shows("minutes") || model.shows("travel_minutes"))
        model.fields.title = "Conference"
        model.fields.days = "3"
        model.fields.location = "Smith Hall"
        model.fields.link = "https://example.com/join"
        model.save()
        settle { core.app.view.blockForm == nil }
        let block = try XCTUnwrap(core.app.device.plan(date: nil).blocks.first)
        XCTAssertEqual([block.title, block.location, block.link, block.start], ["Conference", "Smith Hall", "https://example.com/join", nil])
        XCTAssertEqual(block.days, 3)
        let entity = BlockEntity(block)
        XCTAssertEqual(entity.times, "All day")
        XCTAssertEqual(entity.start.map(Clock.isoDay), block.date)
        XCTAssertEqual(entity.end, entity.start.flatMap { Calendar.current.date(byAdding: .day, value: 3, to: $0) })
        // On its second day it starts and ends when it did on its first.
        let second = BlockEntity(try XCTUnwrap(core.app.device.plan(date: "tomorrow").blocks.first))
        XCTAssertEqual([second.start, second.end], [entity.start, entity.end])
    }

    func testAFieldsNameChosenHasWhatItSaysStraightAfterItAndAWholeWordASpace() throws {
        let task = try XCTUnwrap(core.app.device.addTask(text: "Call the bank").task?.id)
        _ = try AssistantStore(device: core.app.device).assist("edit_task", ["id": .text(task), "fields": .texts(["Client=Acme"])])
        // An empty line has the names in use beneath it; an empty filter nothing nobody asked for.
        XCTAssertTrue(CompletionText.shows(beneath: "", of: .field))
        XCTAssertFalse(CompletionText.shows(beneath: "", of: .filter))
        let offered = try core.app.complete("", cursor: 0, syntax: .field)
        XCTAssertEqual(offered.candidates.map(\.text), ["Client="])
        let named = CompletionText.insert(offered.candidates[0].text, into: "", start: offered.start, end: offered.end)
        XCTAssertEqual([named.text, "\(named.cursor)"], ["Client=", "7"])
        XCTAssertEqual(CompletionText.insert("#Work", into: "call #Wo", start: 5, end: 8).text, "call #Work ")
        for sigil in ["#", "@", "/"] {
            XCTAssertEqual(CompletionText.insert(sigil, into: "today & ", start: 8, end: 8).text, "today & \(sigil)")
        }
    }

    func testATimeSettingIsALineTheCoreReadsBack() throws {
        let model = SettingsModel(core: core)
        settle { !model.settings.isEmpty }
        let setting = try XCTUnwrap(model.settings.first { $0.kind == .time })
        model.set(setting.key, "7am")
        settle { model.values[setting.key] == "07:00" }
        model.set(setting.key, "sevenish")
        settle { model.problems[setting.key] != nil }
        XCTAssertEqual(model.values[setting.key], "07:00", "refused, it stays as it was")
    }

    func testABlockFormsRefusalIsSaidOnceForEachTimeItIsRefused() throws {
        openBlockForm()
        let model = AppBlockFormModel(core: core)
        model.save()
        settle { model.failure != nil }
        XCTAssertNotNil(model.failure, "a block with no name")
        // Its alert closed; then any turn at all, a minute passing or a sync.
        model.failure = nil
        core.app.send(.day(.next))
        settle()
        XCTAssertNil(model.failure, "said already")
        model.save()
        settle { model.failure != nil }
        XCTAssertNotNil(model.failure, "refused again, said again")
    }

    func testAReminderAtAMomentIsReadInThisDevicesClockAsThePhonesListReadsIt() throws {
        let task = try XCTUnwrap(core.app.device.addTask(text: "essay").task?.id)
        core.app.tick()
        core.app.send(.open(.tasks))
        settle { core.app.view.list?.items.isEmpty == false }
        let reminders = try XCTUnwrap(core.app.view.list?.offered.first { $0.kind == .reminders })
        core.app.run(reminders, on: task)
        settle { core.app.view.reminders != nil }
        let model = RemindersModel(core: core)
        model.typed = "2031-05-06 14:30"
        model.add()
        settle { !model.rows.isEmpty && model.typed.isEmpty }
        let line = try XCTUnwrap(model.rows.first?.line, "\(model.problem ?? "")")
        XCTAssertTrue(line.title.contains(Clock.time("14:30")), line.title)
        XCTAssertEqual(model.rows.map(\.line), core.app.lines.reminders)
        XCTAssertEqual(model.typed, "", "taken, the field starts again")
    }

    func testTheMissedSummaryIsNamedByWhatItSumsUp() {
        let missed = [("a", "2026-10-10"), ("b", "2026-10-11")].map { key, occurrence in
            LumennaApp.DueReminder(
                key: key, occurrence: occurrence, at: "2026-10-10T09:00:00Z", target: "t", kind: "block", title: "T",
                text: "T starts", missed: "T started", dismiss: "Dismiss", snooze: "Snooze", carry: "", replan: "",
                stop: "", sitting: "", low: ""
            )
        }
        XCTAssertEqual(Reminders.missedIdentifier(missed), Reminders.missedIdentifier(missed), "the same each time, on every device")
        XCTAssertNotEqual(Reminders.missedIdentifier(missed), Reminders.missedIdentifier(Array(missed.prefix(1))))
    }

    func testAnInstantIsReadToTheNanosecondOrTheSecond() throws {
        let whole = try XCTUnwrap(Instant.parse("2026-10-25T09:30:00Z"))
        let fine = try XCTUnwrap(Instant.parse("2026-10-25T09:30:00.5Z"))
        XCTAssertEqual(fine.timeIntervalSince(whole), 0.5, accuracy: 0.001)
        XCTAssertEqual(Instant.parse(Instant.rfc3339(whole)), whole)
    }
}
