import AppKit
import LumennaApp

/// The menu bar. Everything the app does is here, with its shortcut: the menu bar is
/// how a Mac user — and a VoiceOver user especially, with VO-M — finds what an app can do.
/// The menus are the core's (`Commands`), in its order and words, so a command it adds is here
/// too; what is the Mac's alone (Hide, Services, the Window menu) is added beside, in the core's
/// words for it (`Wording`).
enum MainMenu {
    static func build() -> NSMenu {
        let bar = NSMenu()
        bar.addItem(submenu(app()))
        bar.addItem(submenu(menu("file")))
        bar.addItem(submenu(edit()))
        bar.addItem(submenu(view()))
        bar.addItem(submenu(menu("task")))
        bar.addItem(submenu(menu("day")))
        let window = window()
        bar.addItem(submenu(window))
        NSApp.windowsMenu = window
        let help = NSMenu(title: Commands.menu("help"))
        bar.addItem(submenu(help))
        NSApp.helpMenu = help
        return bar
    }

    private static func submenu(_ menu: NSMenu) -> NSMenuItem {
        let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
        item.submenu = menu
        return item
    }

    private static func item(_ title: String, _ action: Selector, _ key: String = "", _ modifiers: NSEvent.ModifierFlags = .command) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.keyEquivalentModifierMask = key.isEmpty ? [] : modifiers
        return item
    }

    /// The core's commands that are not in the menu it lists them in: the app menu has Settings,
    /// About and Quit, the Window menu the panes, Edit Details in the Task menu is Properties, New
    /// Block is the File menu's though the Day menu lists it too, and the menu bar is the Mac's
    /// keyboard help.
    static let elsewhere: [String: Set<String>] = [
        "file": ["properties", "settings", "quit"],
        "view": ["next-pane", "previous-pane"],
        "day": ["new-block"],
        "help": ["keyboard-help", "about"],
    ]

    /// The command `id`, with its key where it has one: the app delegate runs it by its id, but
    /// for what the window or the details beside the list answer themselves.
    static func command(_ id: String) -> NSMenuItem {
        let action = switch id {
        case "save-task": #selector(TaskDetailViewController.saveTask(_:))
        case "close-window": #selector(NSWindow.performClose(_:))
        default: #selector(AppDelegate.runCommand(_:))
        }
        let key = CommandKey.all[id]
        var modifiers: NSEvent.ModifierFlags = .command
        if key?.shift == true { modifiers.insert(.shift) }
        if key?.option == true { modifiers.insert(.option) }
        let item = item(Commands.asking(id), action, key?.key ?? "", modifiers)
        item.representedObject = id
        return item
    }

    /// The core's menu `id`, a separator between its groups.
    private static func menu(_ id: String) -> NSMenu {
        let menu = NSMenu(title: Commands.menu(id))
        for (index, group) in Commands.groups(id, elsewhere: elsewhere[id] ?? []).enumerated() {
            if index > 0 { menu.addItem(.separator()) }
            for command in group { menu.addItem(Self.command(command)) }
        }
        return menu
    }

    private static func app() -> NSMenu {
        let menu = NSMenu(title: Wording.metadata.name)
        menu.addItem(command("about"))
        menu.addItem(.separator())
        menu.addItem(command("settings"))
        menu.addItem(.separator())
        let services = NSMenu(title: Wording.services)
        let servicesItem = NSMenuItem(title: Wording.services, action: nil, keyEquivalent: "")
        servicesItem.submenu = services
        NSApp.servicesMenu = services
        menu.addItem(servicesItem)
        menu.addItem(.separator())
        menu.addItem(item(Wording.hideApp, #selector(NSApplication.hide(_:)), "h"))
        menu.addItem(item(Wording.hideOthers, #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]))
        menu.addItem(item(Wording.showAll, #selector(NSApplication.unhideAllApplications(_:))))
        menu.addItem(.separator())
        menu.addItem(item(Wording.quitApp, #selector(NSApplication.terminate(_:)), "q"))
        return menu
    }

    /// The core's, with the Mac's own editing between Undo and the filter, and Complete after it.
    private static func edit() -> NSMenu {
        let menu = menu("edit")
        let editing = [
            item(Wording.cut, #selector(NSText.cut(_:)), "x"),
            item(Wording.copy, #selector(NSText.copy(_:)), "c"),
            item(Wording.paste, #selector(NSText.paste(_:)), "v"),
            item(Wording.selectAll, #selector(NSText.selectAll(_:)), "a"),
            .separator(),
        ]
        let filter = (menu.items.firstIndex { $0.isSeparatorItem } ?? menu.items.count - 1) + 1
        for (offset, item) in editing.enumerated() { menu.insertItem(item, at: filter + offset) }
        menu.addItem(item(Wording.complete, #selector(NSTextView.complete(_:)), "\u{1b}", .option))
        return menu
    }

    private static func view() -> NSMenu {
        let menu = menu("view")
        menu.addItem(.separator())
        menu.addItem(item(Wording.toggleSidebar, #selector(NSSplitViewController.toggleSidebar(_:)), "s", [.command, .control]))
        return menu
    }

    private static let f6 = String(Character(UnicodeScalar(UInt16(NSF6FunctionKey))!))

    private static func window() -> NSMenu {
        let menu = NSMenu(title: Wording.window)
        menu.addItem(item(Wording.minimize, #selector(NSWindow.performMiniaturize(_:)), "m"))
        menu.addItem(item(Wording.zoom, #selector(NSWindow.performZoom(_:))))
        menu.addItem(.separator())
        for (id, modifiers) in [("next-pane", NSEvent.ModifierFlags()), ("previous-pane", .shift)] {
            let pane = command(id)
            pane.keyEquivalent = f6
            pane.keyEquivalentModifierMask = modifiers
            menu.addItem(pane)
        }
        menu.addItem(.separator())
        menu.addItem(item(Wording.metadata.name, #selector(AppDelegate.showMainWindow(_:)), "0"))
        return menu
    }
}
