import AppKit
import LumennaApp
import UserNotifications

/// The Mac app: resident in the menu bar, syncing for as long as it runs, with
/// a window that closes to the menu bar rather than quitting.
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    static weak var shared: AppDelegate?

    private(set) var core: Core!
    private var main: MainWindowController?
    /// The windows opened beside it, and whichever of them all was in front last, for a command chosen now.
    private var others: [MainWindowController] = []
    private weak var last: MainWindowController?
    private var front: MainWindowController? {
        // One closed to the menu bar gives way to another still there.
        [last, main].compactMap { $0 }.first(where: \.isThere) ?? others.last(where: \.isThere) ?? last ?? main
    }
    private var settings: SettingsWindowController?
    private var quickAdd: QuickAddPanel?
    private var statusItem: NSStatusItem?
    private var backupTimer: Foundation.Timer?
    /// Gives this Mac's reminders while it runs (`Shared/Reminders.swift`).
    private var reminders: ReminderDelivery?
    /// Answers a reminder's Dismiss and Snooze; the notification center holds it weakly.
    private var responder: ReminderResponder?

    func applicationDidFinishLaunching(_ notification: Notification) {
        AppDelegate.shared = self
        do {
            core = try Core()
        } catch {
            // Nothing works without the store, so say why plainly and stop.
            let alert = NSAlert()
            alert.messageText = LumennaApp.storeUnopened(reason: "")
            alert.informativeText = error.sentence
            alert.addButton(withTitle: Wording.close)
            alert.runModal()
            NSApp.terminate(nil)
            return
        }
        // Siri, Shortcuts and Spotlight's intents run on this store. A launch they ask for (a
        // search result chosen) goes where every way in goes, which shows the window.
        Assistant.serve(core.app.device) { Launches.shared.ask($0) }
        NSApp.mainMenu = MainMenu.build()
        menuTracking = [(NSMenu.didBeginTrackingNotification, true), (NSMenu.didEndTrackingNotification, false)].map { name, open in
            NotificationCenter.default.addObserver(forName: name, object: NSApp.mainMenu, queue: nil) { [weak self] _ in self?.menuOpen = open }
        }
        showMainWindow(nil)
        // A widget's or a control's launch (`NewTaskControlIntent`), and any that came first.
        Launches.shared.handle { [weak self] in self?.launch($0) }
        installStatusItem()
        quickAdd = QuickAddPanel(core: core)
        HotKeys.start(
            summon: { [weak self] in self?.showMainWindow(nil) },
            quickAdd: { [weak self] in self?.quickAdd?.show() }
        )
        // Resident, so it gives reminders itself as they come due, as `lum notify` would.
        let responder = ReminderResponder(device: core.app.device) { Launches.shared.ask($0) }
        UNUserNotificationCenter.current().delegate = responder
        self.responder = responder
        reminders = ReminderDelivery(device: core.app.device)
        reminders?.follow()
        reminders?.start()
        core.watchForChanges()
        backUp()
        // Resident for days at a time, so a backup that falls due while it runs is taken:
        // it checks hourly, as `lum rpc` does.
        backupTimer = Foundation.Timer.scheduledTimer(withTimeInterval: 60 * 60, repeats: true) { [weak self] _ in self?.backUp() }
    }

    func applicationWillTerminate(_ notification: Notification) {
        reminders?.stop()
        core?.app.device.stopHooks()
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        core?.timeZoneMayHaveChanged()
        reminders?.now()
        // Opening at login, as the system has it now: System Settings may have changed it.
        core?.app.tell(LoginItem.offered)
    }

    /// The Dock icon's menu: the core's launches, as the iPhone's app icon offers them.
    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
        let menu = NSMenu()
        for shortcut in Launches.shortcuts {
            let item = ClosureMenuItem(title: shortcut.title) { Launches.shared.ask(shortcut.id) }
            item.image = NSImage(systemSymbolName: Launches.symbol(shortcut.icon), accessibilityDescription: nil)
            menu.addItem(item)
        }
        return menu
    }

    /// A widget tapped, a link into Lumenna opened from another app, or a calendar file opened with it.
    func application(_ application: NSApplication, open urls: [URL]) {
        urls.compactMap { LaunchURL.launch(in: $0) { [weak self] in self?.front?.window?.showFailure($0) } }.forEach { Launches.shared.ask($0) }
    }

    /// Launch `launch`: the window, on the app's place, which the window follows, with the task it
    /// opened in the details, and quick add over it if the app opened its line (New Task).
    private func launch(_ launch: Launch) {
        guard let core else { return }
        showMainWindow(nil)
        core.app.launch(launch) { [weak self] task in
            if task != nil { self?.main?.showDetails() }
            if core.app.view.line != nil { self?.newTask() }
        }
    }

    /// Closing the window keeps the app running; clicking the Dock icon brings it back.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showFront()
        return true
    }

    private func backUp() {
        core.backUpIfDue { [weak self] message in self?.front?.window?.showFailure(message) }
    }

    // MARK: - Windows

    @objc func showMainWindow(_ sender: Any?) {
        if main == nil {
            main = MainWindowController(core: core)
            main?.cameToFront = { [weak self] in self?.last = $0 }
        }
        bring(main)
    }

    private func bring(_ window: MainWindowController?) {
        // Now, since it comes to the front only once the app does.
        last = window
        NSApp.activate(ignoringOtherApps: true)
        window?.showWindow(nil)
        window?.window?.makeKeyAndOrderFront(nil)
    }

    /// The window a command chosen now is for: the last in front, else the app's own.
    private func showFront() {
        if let front { bring(front) } else { showMainWindow(nil) }
    }

    /// A window beside the others on `place`, over a screen of its own: New Window, and a place's Open in New
    /// Window.
    func openWindow(on place: LumennaApp.Place) {
        guard let core else { return }
        let beside = front?.window
        let opened = MainWindowController(core: core.another(on: place), place: place)
        opened.cameToFront = { [weak self] in self?.last = $0 }
        opened.closed = { [weak self] gone in
            self?.others.removeAll { $0 === gone }
            if self?.last === gone { self?.last = nil }
        }
        others.append(opened)
        if let window = opened.window, let beside {
            window.setContentSize(beside.contentView?.frame.size ?? window.frame.size)
            window.setFrameTopLeftPoint(window.cascadeTopLeft(from: beside.cascadeTopLeft(from: .zero)))
        }
        bring(opened)
    }

    /// About Lumenna: what the core says Lumenna is (`appMetadata()`), from the workspace's one
    /// source, its version among it; the publisher, licence, home and where problems go beneath
    /// what it is, each address a link.
    @objc func showAbout(_ sender: Any?) {
        let about = Wording.metadata
        let font = NSFont.systemFont(ofSize: NSFont.smallSystemFontSize)
        let credits = NSMutableAttributedString()
        for line in [about.description, about.publisher, about.licence, about.credit] {
            credits.append(NSAttributedString(string: line + "\n", attributes: [.font: font, .foregroundColor: NSColor.labelColor]))
        }
        for address in [about.homepage, about.issues] {
            var attributes: [NSAttributedString.Key: Any] = [.font: font]
            if let url = URL(string: address) { attributes[.link] = url }
            credits.append(NSAttributedString(string: "\n" + address, attributes: attributes))
        }
        credits.addAttribute(.paragraphStyle, value: { let style = NSMutableParagraphStyle(); style.alignment = .center; return style }(), range: NSRange(location: 0, length: credits.length))
        NSApp.activate(ignoringOtherApps: true)
        NSApp.orderFrontStandardAboutPanel(options: [
            .applicationName: about.name,
            .applicationVersion: about.version,
            .credits: credits,
        ])
    }

    @objc func showSettings(_ sender: Any?) {
        if settings == nil { settings = SettingsWindowController(core: core) }
        NSApp.activate(ignoringOtherApps: true)
        settings?.showWindow(nil)
        settings?.window?.center()
    }

    @objc func showQuickAdd(_ sender: Any?) {
        quickAdd?.show()
    }

    // MARK: - The menu bar item

    private func installStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = NSImage(systemSymbolName: "checklist", accessibilityDescription: Wording.metadata.name)
        item.button?.setAccessibilityLabel(Wording.metadata.name)
        // The core's tray menu, in its order; Quit is the Mac's own "Quit Lumenna".
        let menu = NSMenu()
        let actions: [String: Selector] = [
            "show": #selector(showMainWindow(_:)), "new-task": #selector(showQuickAdd(_:)),
            "sync-now": #selector(syncNowFromMenu(_:)), "quit": #selector(NSApplication.terminate(_:)),
        ]
        // The timer's own item says whether a press does anything, so the menu leaves each
        // item's enabling to it.
        menu.autoenablesItems = false
        for entry in LumennaApp.trayMenu(sentence: false) {
            guard !entry.id.isEmpty else {
                menu.addItem(.separator())
                continue
            }
            guard let action = actions[entry.id] else { continue }
            if entry.id == "quit" {
                // The timer's control before Quit, as Windows' and GTK's trays have it: what a
                // press does, on what, and what is left of a sitting's planned length.
                let timer = NSMenuItem(title: "", action: #selector(toggleTimerFromMenu(_:)), keyEquivalent: "")
                timer.isHidden = true
                menu.addItem(timer)
                // Beside it while a timer runs, the core's Pause Timer, as a Live Activity has both.
                let pause = NSMenuItem(title: Wording.pauseTimer, action: #selector(pauseTimerFromMenu(_:)), keyEquivalent: "")
                pause.isHidden = true
                menu.addItem(pause)
                pauseItem = pause
                menu.addItem(.separator())
                timerItem = timer
            }
            let title = entry.id == "quit" ? Wording.quitApp : entry.title + (entry.asks ? "…" : "")
            menu.addItem(withTitle: title, action: action, keyEquivalent: "")
        }
        menu.delegate = self
        item.menu = menu
        statusItem = item
        drawTimerItem()
        // At least each minute, so a countdown read in the menu is never a minute behind; in the
        // common modes, so it goes on while the menu is open.
        let redraw = Foundation.Timer(timeInterval: 15, repeats: true) { [weak self] _ in self?.drawTimerItem() }
        RunLoop.main.add(redraw, forMode: .common)
        timerRedraw = redraw
    }

    /// The menu bar item's timer item, and Pause Timer, shown while a timer runs with the sitting
    /// it is for.
    private var timerItem: NSMenuItem?
    private var pauseItem: NSMenuItem?
    // Foundation's, named in full: the core has a record called `Timer` too.
    private var timerRedraw: Foundation.Timer?
    /// Where the timer's control is read: off the main thread, as the glance is.
    private let timerQueue = DispatchQueue(label: "dev.emassey0135.lumenna.timer-item", qos: .utility)

    /// The timer's item as the core has it now: the control's line (`timerControlLine`: "Stop
    /// Timer, Essay, 12 minutes left"), dimmed where a press would do nothing.
    func drawTimerItem() {
        guard let core, timerItem != nil else { return }
        let device = core.app.device
        timerQueue.async { [weak self] in
            let control = try? device.timerControl()
            let line = control.map { LumennaApp.timerControlLine(control: $0, now: Instant.rfc3339(Date()), sentence: false) }
            DispatchQueue.main.async {
                guard let item = self?.timerItem else { return }
                item.isHidden = line == nil
                if let line, item.title != line { item.title = line }
                item.isEnabled = control?.enabled ?? false
                self?.pauseItem?.representedObject = control?.timer?.sitting
                self?.pauseItem?.isHidden = control?.timer == nil
            }
        }
    }

    /// The timer's item pressed: the core's toggle, as the Timer control's press is, and what it
    /// did said.
    @objc func toggleTimerFromMenu(_ sender: Any?) {
        do {
            let change = try core.app.device.toggleTimer()
            Announcer.say(change.announcement, notices: change.notices)
        } catch {
            Announcer.say(error.sentence)
        }
        drawTimerItem()
    }

    /// Pause Timer chosen: the core's, on the sitting the menu showed.
    @objc func pauseTimerFromMenu(_ sender: NSMenuItem) {
        guard let sitting = sender.representedObject as? String else { return }
        do {
            let timer = try core.app.device.pauseTimer(assignment: sitting)
            Announcer.say(timer.announcement, notices: timer.notices)
        } catch {
            Announcer.say(error.sentence)
        }
        drawTimerItem()
    }

    // MARK: - Sync

    /// One round with every paired device, on this app's own endpoint: the app says how it
    /// went.
    @objc func syncNowFromMenu(_ sender: Any?) {
        app?.send(.devices(.syncNow))
    }

    // MARK: - Undo and redo, of the store

    /// The screen of the window in front, which a command is run on.
    private var app: AppModel? { (front?.core ?? core)?.app }

    /// ⌘Z undoes typing while a field is being edited, and otherwise the last change this Mac
    /// made to the store — which is what a person means by it in each place.
    private func undoChange() {
        if let editing = editingUndoManager, editing.canUndo {
            editing.undo()
            return
        }
        app?.send(.undo)
    }

    private func redoChange() {
        if let editing = editingUndoManager, editing.canRedo {
            editing.redo()
            return
        }
        app?.send(.redo)
    }

    private var editingUndoManager: UndoManager? {
        (NSApp.keyWindow?.firstResponder as? NSTextView)?.undoManager
    }

    // MARK: - The menus' commands

    /// A menu item of the core's (`MainMenu.command`), run by its id.
    @objc func runCommand(_ sender: NSMenuItem) {
        if let id = sender.representedObject as? String { run(id) }
    }

    /// Runs the core's command `id`: what the window has a part in here, a place shown, a settings
    /// page opened, the day gone to first, and every other the core's by its id.
    private func run(_ id: String) {
        if let place = Commands.place(id) { return go(place) }
        if let page = LumennaApp.settingsPageOf(command: id) {
            showSettings(nil)
            settings?.show(page)
            return
        }
        switch id {
        case "new-window": openWindow(on: app?.view.place ?? .today)
        case "about": showAbout(nil)
        case "settings": showSettings(nil)
        case "back-up": core.backUpNow { [weak self] failed in self?.front?.window?.showFailure(failed) }
        case "sync-now": syncNowFromMenu(nil)
        // The timer as it is, said, from wherever the window is.
        case "time-left": app?.key(id)
        case "undo": undoChange()
        case "redo": redoChange()
        case "new-task": newTask()
        // On the day shown, in Blocks into its list, or on today from anywhere else.
        case "new-block", "new-from-template", "go-to-now", "go-to-day", "print":
            showFront()
            app?.key(id)
        case "new-project": showFront(); front?.sidebar.newProject()
        case "new-label": showFront(); front?.sidebar.newLabel()
        case "new-filter": showFront(); front?.sidebar.newSavedFilter()
        case "new-calendar": showFront(); front?.sidebar.newCalendar()
        case "filter": focusFilter()
        case "next-pane": front?.nextPane(nil)
        case "previous-pane": front?.previousPane(nil)
        case "previous-day" where front?.day != nil: front?.day?.previousDay()
        case "next-day" where front?.day != nil: front?.day?.nextDay()
        // A week, a month, a quarter or a year, with the day shown in it.
        case "show-week", "show-month", "show-quarter", "show-year":
            showFront()
            app?.key(id)
        case "previous-day", "next-day": app?.key(id)
        case _ where Commands.ids("day").contains(id): runOnDay(id)
        default: runOnTask(id)
        }
    }

    /// One of the day's own actions: today first, from anywhere else, then that action, or why the
    /// day has none, in the core's words. The menu lists them wherever the window is, as the
    /// iPad's does.
    private func runOnDay(_ id: String) {
        go(.today) { $0.core.app.key(id) }
    }

    /// A Task menu command: on the details' task while focus is in the details, else on the row
    /// focus is on, else on what the app has in hand; the core says why where it has none. The key
    /// that deletes is the core's Delete, which is Delete from Trash on a trashed task.
    private func runOnTask(_ id: String) {
        let id = id == "trash-task" ? "delete" : id
        app?.send(front?.actingOn.map { .keyOn(field0: $0, field1: id) } ?? .key(id))
    }

    /// Goes to `place`, then `then` on its pane once the window shows it (`MainWindowController.go`).
    /// Handed that window, since another may be in front by then.
    private func go(_ place: LumennaApp.Place, then: ((MainWindowController) -> Void)? = nil) {
        showFront()
        guard let window = front else { return }
        window.go(place) { [weak window] in if let window { then?(window) } }
    }

    /// New Task: quick add, on the list shown, else from wherever the window is.
    private func newTask() {
        showFront()
        if let list = front?.taskList, !list.trash {
            list.addTask()
        } else if let window = front?.window {
            QuickAddSheet.present(on: window, core: front?.core ?? core)
        }
    }

    private func focusFilter() {
        if front?.taskList?.filters == true {
            front?.taskList?.focusFilter()
        } else {
            go(.tasks) { $0.taskList?.focusFilter() }
        }
    }

    /// Whether the menu bar is open, and what hears it open and close.
    private var menuOpen = false
    private var menuTracking: [NSObjectProtocol] = []

    /// A row's or the day's command as it stands, the app's: of the details' task while focus is in
    /// them, else of what is in hand.
    private func state(of id: String) -> LumennaApp.CommandState? {
        guard let view = app?.view else { return nil }
        let states = front?.inDetails == true ? view.details?.commands ?? view.commands : view.commands
        return states.first { $0.id == id }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let id = item.representedObject as? String
        if let id, let state = state(of: id) {
            // Named for what it would do ("Mark Not Done" on a done task).
            item.title = Commands.asking(id, named: state.title)
            // Dimmed where it would do nothing, but only in the open menu: its key, which does
            // nothing at all while its item is dimmed, still has the app say why. The day's own
            // go to today first, so from anywhere else they are never judged by the day.
            if ["previous-day", "next-day"].contains(id) { return front?.day != nil || app?.view.place == .weeks }
            let elsewhere = Commands.ids("day").contains(id) && app?.view.place != .today
            return state.enabled || !menuOpen || elsewhere
        }
        switch id {
        case "undo":
            item.title = editingUndoManager?.canUndo == true ? Wording.undoTyping : Commands.title("undo")
            return true
        case "redo":
            item.title = editingUndoManager?.canRedo == true ? Wording.redoTyping : Commands.title("redo")
            return true
        default:
            return true
        }
    }
}

extension AppDelegate: NSMenuDelegate {
    /// The menu bar item's menu, opening: its timer item as the timer is now.
    func menuNeedsUpdate(_ menu: NSMenu) {
        drawTimerItem()
    }
}
