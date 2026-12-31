import LumennaApp
import UIKit

/// What a keyboard command asks for. Each travels up the responder chain from what has
/// focus, so the screen in front answers before `RootTabs`, which answers the rest: on the
/// day, New Block adds to the day shown; anywhere else, to today.
@objc protocol CommandActions {
    /// New Window, on the place shown (the iPad's).
    @objc optional func newWindow()
    @objc optional func newTask()
    @objc optional func newBlock()
    @objc optional func newProject()
    @objc optional func newLabel()
    @objc optional func newFilter()
    @objc optional func newCalendar()
    /// New from Template: the core asks which, and its day, over whatever is in front.
    @objc optional func newFromTemplate()
    @objc optional func syncNow()
    @objc optional func showSettings()
    /// The settings page a command names (`settingsPageOf`): the devices, a backup to restore from.
    @objc optional func showSettingsPage(_ command: UICommand)
    @objc optional func backUp()
    @objc optional func undoChange()
    @objc optional func redoChange()
    @objc optional func filterTasks()
    /// The place a command names (`Commands.place`).
    @objc optional func goToPlace(_ command: UICommand)
    /// Weeks and Months, on what a command names (`show-month`).
    @objc optional func showPeriod(_ command: UICommand)
    /// Time Left: the timer as it is, said (the core's `time-left`).
    @objc optional func timeLeft()
    /// Print: the core's question of what.
    @objc optional func printPage()
    /// The Task menu's: the command's own on the task in front.
    @objc optional func runOnTask(_ command: UICommand)
    @objc optional func saveChanges()
    @objc optional func previousDay()
    @objc optional func nextDay()
    @objc optional func goToNow()
    @objc optional func goToDay()
    /// The day's own actions (`Plan.actions`), the command's on the day shown.
    @objc optional func runOnDay(_ command: UICommand)
}

extension UICommand {
    /// Which of the core's commands this is, by its id.
    var id: String { propertyList as? String ?? "" }

    /// Named for what it would do where it goes now, the app's ("Mark Not Done" on a done task).
    /// Never dimmed where that has no such action: its key would do nothing at all, where it has
    /// the app say why.
    func named(by states: [LumennaApp.CommandState]) {
        guard let state = states.first(where: { $0.id == id }) else { return }
        title = Commands.asking(id, named: state.title)
        discoverabilityTitle = title
    }
}

/// Every keyboard command, once: the core's menus (`Commands`), in its order and words, "…" after
/// what asks first, with the Mac app's keys (`CommandKey`) — an iPad or iPhone keyboard is a Mac
/// keyboard. On iPad they are the menu bar (`build(_:)`); the iPhone has none, so there they are
/// the root's key commands (`all`).
enum KeyboardCommands {
    /// What each of the core's commands asks for: its id goes with it, for the few that run many.
    static func action(_ id: String) -> Selector {
        switch id {
        case "new-window": #selector(CommandActions.newWindow)
        case "new-task": #selector(CommandActions.newTask)
        case "new-block": #selector(CommandActions.newBlock)
        case "new-project": #selector(CommandActions.newProject)
        case "new-label": #selector(CommandActions.newLabel)
        case "new-filter": #selector(CommandActions.newFilter)
        case "new-calendar": #selector(CommandActions.newCalendar)
        case "new-from-template": #selector(CommandActions.newFromTemplate)
        case "sync-now": #selector(CommandActions.syncNow)
        case "back-up": #selector(CommandActions.backUp)
        case "settings": #selector(CommandActions.showSettings)
        case "undo": #selector(CommandActions.undoChange)
        case "redo": #selector(CommandActions.redoChange)
        case "filter": #selector(CommandActions.filterTasks)
        case "save-task": #selector(CommandActions.saveChanges)
        case "previous-day": #selector(CommandActions.previousDay)
        case "next-day": #selector(CommandActions.nextDay)
        case "go-to-now": #selector(CommandActions.goToNow)
        case "go-to-day": #selector(CommandActions.goToDay)
        case "time-left": #selector(CommandActions.timeLeft)
        case "print": #selector(CommandActions.printPage)
        case _ where id.hasPrefix("show-"): #selector(CommandActions.showPeriod(_:))
        case _ where Commands.place(id) != nil: #selector(CommandActions.goToPlace(_:))
        case _ where LumennaApp.settingsPageOf(command: id) != nil: #selector(CommandActions.showSettingsPage(_:))
        case _ where Commands.ids("day").contains(id): #selector(CommandActions.runOnDay(_:))
        default: #selector(CommandActions.runOnTask(_:))
        }
    }

    /// The command `id`, with its key where it has one.
    static func command(_ id: String) -> UICommand {
        guard let key = CommandKey.all[id] else {
            return UICommand(title: Commands.asking(id), action: action(id), propertyList: id)
        }
        var modifiers: UIKeyModifierFlags = .command
        if key.shift { modifiers.insert(.shift) }
        if key.option { modifiers.insert(.alternate) }
        return UIKeyCommand(title: Commands.asking(id), action: action(id), input: key.key, modifierFlags: modifiers, propertyList: id)
    }

    /// The core's commands that are not in the menu it lists them in: Settings is the app menu's,
    /// closing and quitting the system's, a new window the iPad's alone, Properties the Task menu's Edit Details, moving between
    /// panes the system's Tab, and what is in two menus is in the first, since iPadOS takes a
    /// command once.
    static let elsewhere: Set<String> = Set(["settings", "properties", "close-window", "quit", "next-pane", "previous-pane"])
        .union(UIApplication.shared.supportsMultipleScenes ? [] : ["new-window"])

    /// A menu's commands, a group for each its separators part.
    private static func groups(_ menu: String) -> [[UICommand]] {
        let taken = menu == "day" ? elsewhere.union(["new-block"]) : elsewhere
        return Commands.groups(menu, elsewhere: taken).map { $0.map(command) }
    }

    /// The menus with commands of ours, in the core's order.
    private static let menus = ["file", "edit", "view", "task", "day"]

    /// Every command, as the menus list them.
    static var commands: [UICommand] { menus.flatMap { groups($0).flatMap { $0 } } + [command("settings")] }

    /// The iPhone's: every command with a key.
    static var all: [UIKeyCommand] { commands.compactMap { $0 as? UIKeyCommand } }

    /// The groups of `menu` as inline menus, which the bar draws separators between.
    private static func inlined(_ menu: String) -> [UIMenu] {
        groups(menu).enumerated().map { inline("\(menu)-\($0)", $1) }
    }

    private static func inline(_ name: String, _ children: [UIMenuElement]) -> UIMenu {
        UIMenu(title: "", identifier: UIMenu.Identifier("dev.emassey0135.lumenna.\(name)"), options: .displayInline, children: children)
    }

    /// The iPad's menu bar: the system's menus, with what does not apply taken out — Find and
    /// Format would take ⌘F and ⌘B — and Undo and Redo replaced by the store's, which hand
    /// an edit in a text field to the field's own undo (`RootTabs.undoChange`).
    static func build(_ builder: UIMenuBuilder) {
        // The iPhone's are `RootTabs.keyCommands`: in both, a key would have two commands.
        guard builder.system == .main, UIDevice.current.userInterfaceIdiom == .pad else { return }
        for gone: UIMenu.Identifier in [.format, .find, .newScene, .openRecent] where builder.menu(for: gone) != nil {
            builder.remove(menu: gone)
        }
        // The Edit menu's groups: Undo and Redo, then the filter.
        let edit = inlined("edit")
        if builder.menu(for: .undoRedo) != nil {
            builder.replace(menu: .undoRedo, with: edit[0])
        } else {
            builder.insertChild(edit[0], atStartOfMenu: .edit)
        }
        for group in edit.dropFirst() { builder.insertChild(group, atEndOfMenu: .edit) }
        for group in inlined("file").reversed() { builder.insertChild(group, atStartOfMenu: .file) }
        let settings = inline("settings", [command("settings")])
        if builder.menu(for: .preferences) != nil {
            builder.replace(menu: .preferences, with: settings)
        } else {
            builder.insertChild(settings, atStartOfMenu: .application)
        }
        for group in inlined("view").reversed() { builder.insertChild(group, atStartOfMenu: .view) }
        let task = UIMenu(title: Commands.menu("task"), identifier: UIMenu.Identifier("dev.emassey0135.lumenna.task"), children: inlined("task"))
        let day = UIMenu(title: Commands.menu("day"), identifier: UIMenu.Identifier("dev.emassey0135.lumenna.day"), children: inlined("day"))
        builder.insertSibling(task, afterMenu: .view)
        builder.insertSibling(day, afterMenu: task.identifier)
    }
}

extension UIResponder {
    private static weak var found: UIResponder?

    /// Whatever has focus now: where the responder chain starts.
    static var first: UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(noteFirst), to: nil, from: nil, for: nil)
        return found
    }

    @objc private func noteFirst() {
        UIResponder.found = self
    }

    /// Text being edited, with something of its own to undo: ⌘Z there undoes the typing.
    /// Only a field still on screen: an alert's field stays first responder after the alert
    /// has gone, holding the name typed into it.
    static var editingWithUndo: UndoManager? {
        guard let first = first, first is UITextInput, (first as? UIView)?.window != nil,
              let manager = first.undoManager else { return nil }
        return manager
    }
}
