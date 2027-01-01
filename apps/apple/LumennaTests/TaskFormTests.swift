import LumennaApp
import SwiftUI
import UIKit
import XCTest
@testable import Lumenna

/// The task form over the app's details: each field to the app as it changes, and Save sending
/// only what changed.
@MainActor
final class TaskFormTests: XCTestCase {
    private var core: Core!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
    }

    private func settle(_ until: () -> Bool = { true }, file: StaticString = #filePath, line: UInt = #line) {
        waitUntil(still: core.app, until, file: file, line: line)
    }

    /// The form of a task added through the device, once the app has its details.
    private func form(_ text: String) throws -> TaskDetailModel {
        let id = try XCTUnwrap(core.app.device.addTask(text: text).task?.id)
        core.app.tick()
        settle()
        let model = TaskDetailModel(core: core, id: id)
        settle { model.task != nil }
        return model
    }

    func testAProjectChosenAndSavedIsTheTasksProject() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        let model = try form("draft")
        settle { model.projects.contains { $0.id == "Work" } }
        XCTAssertEqual(model.projects.map(\.id), ["Inbox", "Work"])
        model["project"] = "Work"
        settle()
        model.save()
        settle()
        let id = try XCTUnwrap(model.task?.id)
        XCTAssertEqual(try core.app.device.showTask(id: id).task.project, "Work")
        XCTAssertEqual(model["project"], "Work", "the form shows what was saved")
    }

    func testASectionIsChosenFromItsProjectsAndAnotherProjectWithNoneTakesTheFieldAway() throws {
        _ = try core.app.device.addProject(name: "Work", parent: nil)
        _ = try AssistantStore(device: core.app.device).assist("add_section", ["project": .text("Work"), "name": .text("Errands")])
        let model = try form("draft #Work")
        settle { model.form.contains { $0.key == "section" } }
        let keys = model.form.map(\.key)
        let section = try XCTUnwrap(model.form.first { $0.key == "section" }, "a project with a section offers it: \(keys)")
        XCTAssertEqual(keys.firstIndex(of: "section"), keys.firstIndex(of: "project").map { $0 + 1 }, "beside the project")
        XCTAssertEqual(section.options.map(\.id), ["", "Errands"], "No Section first, then the project's")
        XCTAssertEqual(model["section"], "")
        model["section"] = "Errands"
        settle()
        model.save()
        settle()
        let id = try XCTUnwrap(model.task?.id)
        XCTAssertEqual(try core.app.device.showTask(id: id).task.section, "Errands")

        // The Inbox has no sections: the app clears the one chosen and the field goes.
        model["project"] = "Inbox"
        // The field goes with the view, the value only once the app is still (`fill`), a moment
        // later on a slow runner.
        settle { !model.form.contains { $0.key == "section" } && model["section"].isEmpty }
        XCTAssertFalse(model.form.contains { $0.key == "section" })
        XCTAssertEqual(model["section"], "", "the app's cleared section, not the one chosen before")
    }

    func testATitleTypedIsSavedAndNothingElseIsSent() throws {
        let model = try form("water plants tomorrow p2")
        model["title"] = "water the plants"
        settle()
        model.save()
        settle()
        let id = try XCTUnwrap(model.task?.id)
        let saved = try core.app.device.showTask(id: id).task
        XCTAssertEqual(saved.title, "water the plants")
        XCTAssertEqual(saved.priority, 2, "what was not typed stays")
    }

    func testAFieldOfOnesOwnIsALineOfATasksFormAndOfABlocks() throws {
        let model = try form("send the bill")
        model["another_field"] = "Client=Acme"
        settle()
        model.save()
        settle { model.form.contains { $0.key == "field:client" } && model["another_field"].isEmpty }
        XCTAssertEqual(model["field:client"], "Acme")
        XCTAssertEqual(model.form.first { $0.key == "field:client" }?.label, "Client")
        model["field:client"] = "Acme Corp"
        settle()
        model.save()
        settle()
        let id = try XCTUnwrap(model.task?.id)
        XCTAssertEqual(try core.app.device.showTask(id: id).task.fields.map(\.text), ["Acme Corp"])

        let block = try XCTUnwrap(try core.app.device.addBlock(block: newBlock(title: "Gym", at: "09:00", minutes: 60, date: nil)).affected.blocks.first)
        _ = try AssistantStore(device: core.app.device).assist("edit_block", ["block": .text(block), "fields": .texts(["Trainer=Sam"])])
        core.app.tick()
        settle()
        core.app.send(.open(.blocks))
        core.app.send(.key("open"))
        settle { core.app.view.blockForm != nil }
        let gym = AppBlockFormModel(core: core)
        XCTAssertEqual(gym.own("field:trainer").wrappedValue, "Sam")
        gym.own("field:trainer").wrappedValue = "Ada"
        settle()
        gym.save()
        settle { core.app.view.blockForm == nil }
        core.app.send(.key("open"))
        settle { core.app.view.blockForm != nil }
        XCTAssertEqual(core.app.view.blockForm?.values.custom.map(\.text), ["Ada"])
    }

    /// The iPad's third column holds a task's form while VoiceOver passes over the list beside it.
    func testWhatIsDoneInAnOpenFormIsDoneToItsTaskWhateverRowIsInHandBesideIt() throws {
        core.app.send(.open(.tasks))
        let other = try XCTUnwrap(core.app.device.addTask(text: "call the bank").task?.id)
        let model = try form("water plants")
        let id = try XCTUnwrap(model.task?.id)

        core.app.send(.focus(other))
        settle { core.app.view.focus == other }
        XCTAssertEqual(core.app.view.details?.task.id, other, "the app's details follow the row in hand")
        model["title"] = "water the plants"
        settle()
        core.app.send(.focus(other))
        settle()
        model.save()
        settle()
        XCTAssertEqual(try core.app.device.showTask(id: id).task.title, "water the plants")
        XCTAssertEqual(try core.app.device.showTask(id: other).task.title, "call the bank")

        core.app.send(.focus(other))
        settle()
        model.key("mark-done")
        settle()
        XCTAssertTrue(try core.app.device.showTask(id: id).task.state.contains("completed"))
        XCTAssertFalse(try core.app.device.showTask(id: other).task.state.contains("completed"))

        core.app.send(.focus(other))
        settle()
        let trash = try XCTUnwrap(model.task?.offered.first { $0.kind == .delete })
        model.run(trash)
        settle()
        XCTAssertTrue(try core.app.device.listTasks(query: "").rows.contains { $0.id == other }, "the task beside it is not the one trashed")
    }

    func testReturnInALineThatWrapsIsReturnAndBreaksPastedInAreJoined() {
        var (line, returns) = ("", 0)
        let field = Binding(get: { line }, set: { line = $0 }).oneLine { returns += 1 }
        func give(_ text: String) {
            field.wrappedValue = text
            let later = expectation(description: "a turn later")
            DispatchQueue.main.async { later.fulfill() }
            wait(for: [later], timeout: 5)
        }
        give("in 20 days")
        XCTAssertEqual(returns, 0)
        give("in 20 days\n")
        XCTAssertEqual(line, "in 20 days")
        XCTAssertEqual(returns, 1)
        // In the middle of a word, where the caret was.
        give("in 20 da\nys")
        XCTAssertEqual(line, "in 20 days")
        XCTAssertEqual(returns, 2)
        // Over the whole line selected, which stays.
        give("\n")
        XCTAssertEqual(line, "in 20 days")
        XCTAssertEqual(returns, 3)
        give("in 20\n")
        XCTAssertEqual(line, "in 20", "a shorter one pasted over it")
        give("next\nfriday\n")
        XCTAssertEqual(line, "next friday")
        give("")
        give("next friday\n")
        XCTAssertEqual(line, "next friday")
        XCTAssertEqual(returns, 3, "pasted, not pressed")
        // More typed before the line is set right again.
        field.wrappedValue = "next\nweek"
        give("next week, or later")
        XCTAssertEqual(line, "next week, or later")
        field.wrappedValue = "next week, or later\n"
        give("next week, or later still")
        XCTAssertEqual(line, "next week, or later still")
        XCTAssertEqual(returns, 3, "the person went on typing")
    }
}
