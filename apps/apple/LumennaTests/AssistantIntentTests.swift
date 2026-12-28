import AppIntents
import LumennaApp
import XCTest
@testable import Lumenna

/// A parameter of an intent, of whatever type, for what it says about itself.
private protocol Declared {
    var isOptional: Bool { get }
    var title: LocalizedStringResource { get }
}

extension IntentParameter: Declared {}

/// Every assistant operation is an App Intent, worded as the core words it: App Intents' words
/// must be literals for the build to read, so this is what keeps them the table's
/// (`assistantOperations()`), and what Siri, Shortcuts and Apple Intelligence offer what
/// `lum mcp` does.
final class AssistantIntentTests: XCTestCase {
    private let operations = assistantOperations()

    private func intent(_ id: String) -> (any OperationIntent.Type)? {
        assistantIntents.first { $0.persistentIdentifier == id }
    }

    /// An intent's parameters by name: whether each may be left out, and its title.
    private func parameters(of intent: any OperationIntent.Type) -> [String: (optional: Bool, title: String)] {
        var found: [String: (optional: Bool, title: String)] = [:]
        for child in Mirror(reflecting: intent.init()).children {
            guard let label = child.label, let parameter = child.value as? Declared else { continue }
            found[String(label.dropFirst())] = (parameter.isOptional, parameter.title.key)
        }
        return found
    }

    func testEveryOperationIsAnIntentInTheTablesOrderAndNoIntentIsAnOperationTheTableLacks() {
        XCTAssertEqual(assistantIntents.map { $0.persistentIdentifier }, operations.map(\.id))
    }

    func testEveryIntentIsTitledDescribedAndFoundByTheTablesWords() throws {
        for operation in operations {
            let intent = try XCTUnwrap(intent(operation.id), "no intent for \(operation.id)")
            XCTAssertEqual(intent.title.key, operation.title, operation.id)
            let description = try XCTUnwrap(intent.description, operation.id)
            XCTAssertEqual(description.descriptionText.key, operation.description, operation.id)
            XCTAssertEqual(description.searchKeywords.map(\.key), operation.keywords, operation.id)
        }
    }

    func testIntentsShareACategoryExactlyWhereTheirOperationsDo() throws {
        for first in operations {
            for second in operations {
                let one = try XCTUnwrap(intent(first.id)?.description?.categoryName?.key, first.id)
                let other = try XCTUnwrap(intent(second.id)?.description?.categoryName?.key, second.id)
                XCTAssertEqual(one == other, first.category == second.category, "\(first.id) and \(second.id)")
            }
        }
    }

    /// Asking first is the intent's own question, and a proposal is the one the core makes as
    /// it applies (`ApplyReplanIntent`, `ApplyDayPlanIntent`), so neither is a parameter.
    func testEveryParameterIsTakenByNameTitledAsTheTableTitlesItAndWhatTheTableRequiresTheIntentRequires() throws {
        for operation in operations {
            let intent = try XCTUnwrap(intent(operation.id), operation.id)
            let taken = parameters(of: intent)
            let given = operation.parameters.filter { $0.name != "confirm" && $0.name != "proposal" }
            for parameter in given {
                let declared = try XCTUnwrap(taken[parameter.name], "\(operation.id) takes no \(parameter.name)")
                XCTAssertEqual(declared.title, parameter.title, "\(operation.id)'s \(parameter.name)")
                // Accepting a proposal's changes may be left at all of them, said before applying.
                if !parameter.optional && parameter.name != "accepted" {
                    XCTAssertFalse(declared.optional, "\(operation.id)'s \(parameter.name) is required")
                }
            }
            // Apply a Day Plan names the day it proposes for, as Propose a Plan for a Day does.
            let extra = Set(taken.keys).subtracting(given.map(\.name)).subtracting(operation.id == "apply_day_plan" ? ["date"] : [])
            XCTAssertEqual(extra, [], "\(operation.id) takes what the table does not")
        }
    }
}

/// A task as Siri, Shortcuts and Spotlight have it: its search document, the core's, made as the
/// task stands, so its figures are never older than its line.
@MainActor
final class TaskEntityTests: XCTestCase {
    private var core: Core!
    private var store: AssistantStore!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        store = AssistantStore(device: core.app.device)
    }

    private func added(_ line: String) throws -> String {
        try XCTUnwrap(store.entity(try XCTUnwrap(store.assist("add_task", ["text": .text(line)]).task))).id
    }

    func testTasksBecomeEntitiesInTheOrderNamedDoneOnesTooAndAnUnknownOneLeftOut() throws {
        let rent = try added("Pay the rent p1")
        _ = try store.assist("edit_task", ["id": .text(rent), "estimate": .text("30m")])
        let call = try added("Call the bank")
        _ = try store.assist("complete_task", ["id": .text(call)])

        let entities = store.entities([call, "0190a000-0000-7000-8000-000000000000", rent])
        XCTAssertEqual(entities.map(\.title), ["Call the bank", "Pay the rent"])
        XCTAssertTrue(entities[0].done)
        XCTAssertEqual(entities[1].priority, 1)
        XCTAssertEqual(entities[1].estimate, 30)
        XCTAssertEqual(entities[1].launch, "task:\(rent)")
    }

    func testATaskChangedSinceIsTheEntityAsItIsNow() throws {
        let rent = try added("Pay the rent")
        _ = try store.assist("edit_task", ["id": .text(rent), "priority": .number(2)])
        XCTAssertEqual(store.entities([rent]).first?.priority, 2)
    }
}

/// The records an assistant hands back and takes, named as the core's table names them
/// (`assistantEntities()`): App Intents reads an entity's name, its properties' titles and an Open
/// intent's title at build time, so they are literals, and this keeps them the table's.
@MainActor
final class AssistantEntityTests: XCTestCase {
    private let table = assistantEntities()
    private var core: Core!
    private var store: AssistantStore!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        store = AssistantStore(device: core.app.device)
    }

    private func entity(_ id: String) throws -> LumennaApp.AssistantEntity {
        try XCTUnwrap(table.first { $0.id == id }, "the table has no \(id)")
    }

    /// Each of an entity's properties by its name in code, with its title.
    private func titles(of entity: Any) -> [String: String] {
        var found: [String: String] = [:]
        for child in Mirror(reflecting: entity).children {
            guard let label = child.label, let property = child.value as? Titled else { continue }
            found[String(label.dropFirst())] = property.title.key
        }
        return found
    }

    func testEveryEntityIsNamedAndOpenedAsTheTableSays() throws {
        let declared: [(String, TypeDisplayRepresentation, LocalizedStringResource?)] = [
            ("task", TaskEntity.typeDisplayRepresentation, OpenTaskIntent.title),
            ("project", ProjectEntity.typeDisplayRepresentation, OpenProjectIntent.title),
            ("label", LabelEntity.typeDisplayRepresentation, OpenLabelIntent.title),
            ("saved_filter", SavedFilterEntity.typeDisplayRepresentation, OpenSavedFilterIntent.title),
            ("block", BlockSeriesEntity.typeDisplayRepresentation, OpenBlockIntent.title),
            ("block_on_day", BlockEntity.typeDisplayRepresentation, nil),
            ("sitting", SittingEntity.typeDisplayRepresentation, nil),
            ("reminder", ReminderEntity.typeDisplayRepresentation, nil),
            ("choice", ChoiceEntity.typeDisplayRepresentation, nil),
            ("replan_change", ReplanChangeEntity.typeDisplayRepresentation, nil),
            ("proposed_sitting", ProposedSittingEntity.typeDisplayRepresentation, nil),
        ]
        XCTAssertEqual(declared.map(\.0), table.map(\.id), "an entity for every one the table has, in its order")
        for (id, name, open) in declared {
            let entity = try entity(id)
            XCTAssertEqual(name.name.key, entity.name, id)
            XCTAssertEqual(open?.key, entity.open, id)
        }
    }

    func testFindTasksFindsThoseInASectionAndRefusesNoneInTheCoresWords() throws {
        _ = try core.app.device.addProject(name: "Garden", parent: nil)
        _ = try store.assist("add_section", ["project": .text("Garden"), "name": .text("Raised beds")])
        _ = try core.app.device.addTask(text: "weed #Garden /\"Raised beds\"")
        _ = try core.app.device.addTask(text: "mow #Garden")
        let found = { (query: String) in try self.store.tasks(self.store.assist("list_tasks", ["query": .text(query)])).map(\.title) }
        XCTAssertEqual(try found("(\(TaskQuery.inSection("Raised beds")))"), ["weed"])
        XCTAssertEqual(try found("(!\(TaskQuery.inSection("Raised beds")))"), ["mow"])
        XCTAssertThrowsError(try found("(\(TaskQuery.inSection(nil)))"))
    }

    func testFindTasksFindsThoseTakingAnEnergyAndThoseNotRated() throws {
        for (title, level) in [("Write the report", "high"), ("Sort the post", "low"), ("Call Sam", nil)] {
            let id = try XCTUnwrap(store.assist("add_task", ["text": .text(title)]).task).id
            if let level { _ = try store.assist("edit_task", ["id": .text(id), "energy": .text(level)]) }
        }
        let found = { (query: String) in Set(try self.store.tasks(self.store.assist("list_tasks", ["query": .text(query)])).map(\.title)) }
        XCTAssertEqual(try found("(\(TaskQuery.takingEnergy("low")))"), ["Sort the post"])
        XCTAssertEqual(try found("(!\(TaskQuery.takingEnergy("low")))"), ["Write the report", "Call Sam"])
        XCTAssertEqual(try found("(\(TaskQuery.takingEnergy(nil)))"), ["Call Sam"])
        XCTAssertEqual(try found("(!\(TaskQuery.takingEnergy(nil)))"), ["Write the report", "Sort the post"])
        XCTAssertThrowsError(try found("(\(TaskQuery.takingEnergy("tired")))"), "no level: the core says which there are")
    }

    /// Two devices can each make a project of one name: a search and Spotlight name each by its
    /// identifier, so a result opens its own.
    func testEachOfTwoPlacesOfOneNameIsFoundAndOpenedAsItself() throws {
        let twins = core.app.seedTwins()
        waitUntil(still: core.app, { core.app.view.sidebar.filter { $0.title == "Work" }.count == 2 }, file: #filePath, line: #line)
        let documents = store.searchDocuments()
        guard case let .rows(projects) = try store.assist("list_projects"), case let .rows(labels) = try store.assist("list_labels"),
              case let .filters(filters) = try store.assist("list_filters") else { return XCTFail("nothing listed") }
        let work = projects.rows.filter { $0.title == "Work" }.map { ProjectEntity($0, found: documents) }
        let calls = labels.rows.filter { $0.title == "calls" }.map { LabelEntity($0, found: documents) }
        let urgent = filters.filters.filter { $0.name == "Urgent" }.map { SavedFilterEntity($0, found: documents) }
        let opened = { (places: [LumennaApp.Place]) in places.map { String($0.key.dropFirst("place:".count)) } }
        XCTAssertEqual(work.map { $0.document?.launch }, opened(twins.projects))
        XCTAssertEqual(calls.map { $0.document?.launch }, opened(twins.labels))
        XCTAssertEqual(urgent.map { $0.document?.launch }, opened(twins.filters))
        XCTAssertEqual(ProjectQuery.matching("Work", work, store).map(\.id), work.map(\.id), "each once")
        XCTAssertEqual(LabelQuery.matching("calls", calls, store).map(\.id), calls.map(\.id))
        XCTAssertEqual(SavedFilterQuery.matching("Urgent", urgent, store).map(\.id), urgent.map(\.id))
    }

    /// A block held to another place's clock falls on another day here than the one its
    /// identifier names, and one of last night's is on two days: its times are its own day's, and
    /// it is found again whichever day that is.
    func testABlockWhoseDayHereIsNotItsIdentifiersIsDatedAndFoundByItsOwnDay() throws {
        // Fourteen hours ahead of Greenwich, and twelve behind it: one or the other is another
        // day than this device's, whatever its own clock.
        var elsewhere = 0
        var planned = 0
        for title in ["Essay", "Report"] {
            let task = try XCTUnwrap(core.app.device.addTask(text: "\(title) p1").task?.id)
            _ = try store.assist("edit_task", ["id": .text(task), "estimate": .text("30m")])
        }
        for (title, zone, at) in [("Kiritimati", "Pacific/Kiritimati", "00:30"), ("Baker", "Etc/GMT+12", "23:30")] {
            _ = try core.app.device.addBlock(block: newBlock(title: title, at: at, minutes: 60, date: "tomorrow"))
            try hold(title, to: zone)
            for asked in ["today", "tomorrow", "in 2 days"] {
                guard let plan = try store.day(asked), let shown = plan.blocks.first(where: { $0.title == title }) else { continue }
                let named = String(try XCTUnwrap(shown.id.split(separator: "@").last))
                let entity = try XCTUnwrap(plan.blockEntities.first { $0.id == shown.id })
                XCTAssertEqual(entity.start.map(Clock.isoDay), shown.date, title)
                XCTAssertEqual(store.blocks([shown.id]).map(\.title), [title], "found again by its identifier")
                // A sitting proposed in it is of the day whose plan proposes it, and found there again.
                let proposed = try XCTUnwrap(store.dayPlan(asked)).sittingEntities.filter { $0.sitting.block == shown.id }
                planned += proposed.count
                XCTAssertEqual(proposed.map(\.day), proposed.map { _ in plan.date })
                XCTAssertEqual(store.proposedSittings(proposed.map(\.id)).map(\.day), proposed.map(\.day))
                if named != shown.date { elsewhere += 1 }
            }
        }
        XCTAssertGreaterThan(elsewhere, 0, "one falls on another day here than its identifier names")
        // Either block can be over already here; the other is still to come.
        XCTAssertGreaterThan(planned, 0, "nothing proposed in either")
    }

    /// Gives the block called `title` the clock of `zone`, as its Time Zone action does.
    private func hold(_ title: String, to zone: String) throws {
        let settle = { (until: () -> Bool) in self.waitUntil(still: self.core.app, until, file: #filePath, line: #line) }
        core.app.tick()
        core.app.send(.open(.blocks))
        settle { core.app.view.place == .blocks && core.app.view.list?.items.contains { $0.row.title == title } == true }
        let list = try XCTUnwrap(core.app.view.list)
        let item = try XCTUnwrap(list.items.first { $0.row.title == title })
        let action = try XCTUnwrap(item.actions.map { list.offered[Int($0)] }.first { $0.kind == .timeZone })
        core.app.run(action, on: item.key)
        settle { core.app.view.asking != nil }
        core.app.send(.answer(.text(text: zone)))
        settle { core.app.view.asking == nil }
    }

    /// One of last night's, still under way: listed today, begun yesterday.
    func testABlockOverMidnightStartsOnTheDayItBeganHoweverItIsListed() throws {
        _ = try core.app.device.addBlock(block: newBlock(title: "Night shift", at: "22:00", minutes: 600, date: "tomorrow"))
        let after = try XCTUnwrap(try store.day("in 2 days"))
        let first = try XCTUnwrap(try store.day("tomorrow"))
        let began = try XCTUnwrap(first.blockEntities.first { $0.title == "Night shift" })
        XCTAssertEqual(began.start.map(Clock.isoDay), first.date)
        if let later = after.blockEntities.first(where: { $0.title == "Night shift" }) {
            XCTAssertEqual(later.start, began.start)
        }
    }

    func testEveryEntityTheStoreHandsBackTitlesItsPropertiesAsTheTableDoes() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        _ = try core.app.device.addLabel(name: "calls")
        _ = try store.assist("add_task", ["text": .text("block Deep work 9-11am")])
        let blocks = try store.assist("list_blocks")
        if case let .rows(blocks) = blocks, let block = blocks.rows.first {
            _ = try store.assist("add_reminder", ["block": .text(block.id), "when": .text("5m before start")])
        }
        guard case let .rows(projects) = try store.assist("list_projects"), let project = projects.rows.first,
              case let .rows(labels) = try store.assist("list_labels"), let label = labels.rows.first,
              case let .plan(day) = try store.assist("day"), let block = day.blocks.first,
              let series = store.searchDocuments().first(where: { $0.kind == .block }),
              let reminder = store.reminders(try store.assist("list_reminders")).first
        else { return XCTFail("the store handed back no project, label, block or reminder") }
        XCTAssertEqual(reminder.about, "Deep work")
        XCTAssertEqual(reminder.when, "5 minutes before it starts")
        let made: [(String, Any)] = [
            ("task", TaskEntity(id: "0190a000-0000-7000-8000-000000000000", title: "Email the landlord")),
            ("project", ProjectEntity(project)),
            ("label", LabelEntity(label)),
            ("block", BlockSeriesEntity(series)),
            ("block_on_day", BlockEntity(block)),
            ("reminder", reminder),
        ]
        for (id, instance) in made {
            let entity = try entity(id)
            XCTAssertEqual(titles(of: instance), Dictionary(uniqueKeysWithValues: entity.properties.map { ($0.name, $0.title) }), id)
        }
    }
}

/// An entity's property, of whatever type, for its title.
private protocol Titled {
    var title: LocalizedStringResource { get }
}

extension EntityProperty: Titled {}

