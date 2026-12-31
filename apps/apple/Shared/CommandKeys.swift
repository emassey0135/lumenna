import LumennaApp

/// The key of each of the core's commands on an Apple keyboard, Command held with every one:
/// the same on the Mac and on an iPad's or an iPhone's keyboard. Plan the Day and Replan from Now
/// take Option too, never Control-Option, which is VoiceOver's; a command with none here is a menu
/// item only. What each is called, and which there are, are the core's menus' (`Commands`).
struct CommandKey {
    let key: String
    var shift = false
    var option = false

    static let all: [String: CommandKey] = [
        "new-task": .init(key: "n"),
        "new-block": .init(key: "n", shift: true),
        "print": .init(key: "p"),
        "sync-now": .init(key: "r", shift: true),
        "settings": .init(key: ","),
        // As Mail's New Viewer Window, Command-N being New Task.
        "new-window": .init(key: "n", option: true),
        "close-window": .init(key: "w"),
        "undo": .init(key: "z"),
        "redo": .init(key: "z", shift: true),
        "filter": .init(key: "f"),
        "go-today": .init(key: "1"),
        "go-tasks": .init(key: "2"),
        "go-blocks": .init(key: "3"),
        "go-trash": .init(key: "4"),
        "go-history": .init(key: "5"),
        "go-review": .init(key: "6"),
        "go-report": .init(key: "7"),
        "go-upcoming": .init(key: "8"),
        "go-weeks": .init(key: "9"),
        // Command-0 alone is the Mac's own window, as Mail's is.
        "go-ahead": .init(key: "0", option: true),
        "mark-done": .init(key: "k"),
        "save-task": .init(key: "s"),
        "put-in-block": .init(key: "b"),
        "move-to-project": .init(key: "m", shift: true),
        "trash-task": .init(key: "\u{8}"),
        "previous-day": .init(key: "["),
        "next-day": .init(key: "]"),
        "go-to-now": .init(key: "t"),
        "go-to-day": .init(key: "j"),
        "plan-day": .init(key: "p", option: true),
        "replan": .init(key: "r", option: true),
        "time-left": .init(key: "t", shift: true),
        "energy-today": .init(key: "e", shift: true),
    ]
}

extension Commands {
    /// A menu's commands by id, in the core's order, a list for each group its separators part:
    /// without those in `elsewhere`, which this platform keeps in another menu or has no use for.
    static func groups(_ menu: String, elsewhere: Set<String> = []) -> [[String]] {
        ids(menu).split(separator: "").map { $0.filter { !elsewhere.contains($0) } }.filter { !$0.isEmpty }
    }

    /// The place a command of the View menu shows; nil for any other command.
    static func place(_ id: String) -> LumennaApp.Place? {
        switch id {
        case "go-today": .today
        case "go-upcoming": .upcoming
        case "go-weeks": .weeks
        case "go-ahead": .ahead
        case "go-tasks": .tasks
        case "go-blocks": .blocks
        case "go-trash": .trash
        case "go-history": .history
        case "go-review": .review
        case "go-report": .report
        default: nil
        }
    }
}
