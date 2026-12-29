import Foundation
import LumennaApp
@testable import Lumenna

/// A block to seed a test's store with, through the device: BoltFFI's records have no defaults,
/// so what a test leaves unsaid is left to the kind.
func newBlock(title: String, at: String, minutes: UInt32, date: String?, kind: String = "work", repeat repeating: String? = nil, emoji: String? = nil) -> LumennaApp.NewBlock {
    LumennaApp.NewBlock(
        title: title, at: at, minutes: minutes, days: nil, dayMinutes: nil, location: nil, travelMinutes: nil, link: nil,
        date: date, kind: kind, repeat: repeating, notes: nil, acceptsTasks: nil,
        countsCapacity: nil, anchored: nil, minMinutes: nil, taskFilter: nil, until: nil, colour: nil, hours: nil,
        emoji: emoji, fields: nil
    )
}

extension LumennaApp.Device {
    /// A project to seed a test's store with, as the place its list shows.
    func projectPlace(_ name: String) throws -> LumennaApp.Place {
        .project(id: try addProject(name: name, parent: nil).affected.projects.first ?? "", name: name)
    }
}

extension AppModel {
    /// Two projects, two labels and two saved filters of one name, as two devices each making one
    /// leave them and no single device can: taken in as an import's.
    func seedTwins() -> (projects: [LumennaApp.Place], labels: [LumennaApp.Place], filters: [LumennaApp.Place]) {
        let id = { (n: Int) in "0190a000-0000-7000-8000-00000000000\(n)" }
        let orders = ["V", "k"]
        let records = { (first: Int, fields: String) in
            (0...1).map { "{\"id\": \"\(id(first + $0))\", \"order\": \"\(orders[$0])\", \(fields)}" }.joined(separator: ", ")
        }
        let file = """
        {"format": "lumenna-export", "version": 1, "projects": [\(records(1, "\"name\": \"Work\""))],
         "labels": [\(records(3, "\"name\": \"calls\""))], "filters": [\(records(5, "\"name\": \"Urgent\", \"query\": \"p1\""))]}
        """
        send(.settings(.import(name: "twins.json", bytes: Data(file.utf8))))
        return (
            (1...2).map { .project(id: id($0), name: "Work") }, (3...4).map { .label(id: id($0), name: "calls") },
            (5...6).map { .filter(id: id($0), name: "Urgent", query: "p1") }
        )
    }
}
