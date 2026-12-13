import AppKit
import LumennaApp
import UserNotifications

/// The Mac app: resident in the menu bar, syncing for as long as it runs, with
/// a window that closes to the menu bar rather than quitting.
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    static weak var shared: AppDelegate?

    private(set) var core: Core!
    private var main: MainWindowController?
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
        let responder = ReminderResponder(device: core.app.device) { [weak self] reminded in self?.open(reminded) }
        UNUserNotificationCenter.current().delegate = responder
        self.responder = responder
        reminders = ReminderDelivery(device: core.app.device)
        reminders?.follow()
        reminders?.start()
        core.watchForChanges()
        // The App Store edition's chosen backup folder, opened again before the first backup.
        BackupFolder.resume()
        backUp()
        // Resident for days at a time, so a backup that falls due while it runs is taken:
        // it checks hourly, as `lum rpc` does.
        backupTimer = Foundation.Timer.scheduledTimer(withTimeInterval: 60 * 60, repeats: true) { [weak self] _ in self?.backUp() }
    }

    func applicationWillTerminate(_ notification: Notification) {
        reminders?.stop()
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

    /// A widget tapped: the core's launch it names.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let id = urls.lazy.compactMap(LaunchURL.id(in:)).first else { return }
        Launches.shared.ask(id)
    }

    /// Launch `id`: the window, on the core's launch, which the window follows, and quick add
    /// over it if the app opened its line (New Task).
    private func launch(_ id: String) {
        guard let core else { return }
        showMainWindow(nil)
        core.app.send(.launch(id))
        core.app.whenStill { [weak self] in
            if core.app.view.line != nil { self?.newTask(nil) }
        }
    }

    /// Closing the window keeps the app running; clicking the Dock icon brings it back.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showMainWindow(nil)
        return true
    }

    private func backUp() {
        core.backUpIfDue { [weak self] message in self?.main?.window?.showFailure(message) }
    }

    // MARK: - Windows

    @objc func showMainWindow(_ sender: Any?) {
        if main == nil { main = MainWindowController(core: core) }
        NSApp.activate(ignoringOtherApps: true)
        main?.showWindow(nil)
        main?.window?.makeKeyAndOrderFront(nil)
    }

    /// About Lumenna: what the core says Lumenna is (`appMetadata()`), from the workspace's one
    /// source, its version among it; the publisher, licence, home and where problems go beneath
    /// what it is, each address a link.
    @objc func showAbout(_ sender: Any?) {
        let about = Wording.metadata
        let font = NSFont.systemFont(ofSize: NSFont.smallSystemFontSize)
        let credits = NSMutableAttributedString()
        for line in [about.description, about.publisher, about.licence] {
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

    /// The menu bar item's timer item.
    private var timerItem: NSMenuItem?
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

    // MARK: - Sync

    /// One round with every paired device, on this app's own endpoint: the app says how it
    /// went.
    @objc func syncNowFromMenu(_ sender: Any?) {
        core.app.send(.devices(.syncNow))
    }

    // MARK: - Undo and redo, of the store

    /// ⌘Z undoes typing while a field is being edited, and otherwise the last change this Mac
    /// made to the store — which is what a person means by it in each place.
    @objc func undoChange(_ sender: Any?) {
        if let editing = editingUndoManager, editing.canUndo {
            editing.undo()
            return
        }
        core.app.send(.undo)
    }

    @objc func redoChange(_ sender: Any?) {
        if let editing = editingUndoManager, editing.canRedo {
            editing.redo()
            return
        }
        core.app.send(.redo)
    }

    private var editingUndoManager: UndoManager? {
        (NSApp.keyWindow?.firstResponder as? NSTextView)?.undoManager
    }

    // MARK: - Places and the selected task

    @objc func goToToday(_ sender: Any?) { go(.today) }
    @objc func goToUpcoming(_ sender: Any?) { go(.upcoming) }
    @objc func goToTasks(_ sender: Any?) { go(.tasks) }
    @objc func goToBlocks(_ sender: Any?) { go(.blocks) }
    @objc func goToTrash(_ sender: Any?) { go(.trash) }
    @objc func goToHistory(_ sender: Any?) { go(.history) }
    @objc func goToReview(_ sender: Any?) { go(.review) }
    @objc func goToReport(_ sender: Any?) { go(.report) }

    /// Time Left: the timer as it is, said, from wherever the window is (the core's `time-left`).
    @objc func timeLeft(_ sender: Any?) {
        core.app.key("time-left")
    }

    /// Energy Today: Today, the day's check-in asked (the core's `energy-today`).
    @objc func energyToday(_ sender: Any?) {
        go(.today) { [weak self] in self?.core.app.key("energy-today") }
    }

    /// Goes to `place`, then `then` on its pane once the window shows it (`MainWindowController.go`).
    private func go(_ place: LumennaApp.Place, then: (() -> Void)? = nil) {
        showMainWindow(nil)
        main?.go(place, then: then)
    }

    /// A reminder chosen in Notification Center: its task, or its block on its day.
    private func open(_ reminded: RemindedOf) {
        showMainWindow(nil)
        if reminded.replan {
            // The overrun warning's Replan: today, with Replan from Now over it, the app's; the
            // window follows.
            core.app.replan(from: reminded)
        } else if reminded.kind == "task" {
            go(.tasks)
            core.app.send(.focus(reminded.target))
            core.app.whenStill { [weak self] in self?.main?.showDetails() }
        } else {
            // The block on its day, in hand: the app's, which the window follows.
            core.app.send(.showBlock(series: reminded.target, date: reminded.day))
        }
    }

    /// New Task: quick add, on the list shown, else from wherever the window is.
    @objc func newTask(_ sender: Any?) {
        showMainWindow(nil)
        if let list = main?.taskList, !list.trash {
            list.addTask()
        } else if let window = main?.window {
            QuickAddSheet.present(on: window, core: core)
        }
    }

    /// New Block: the app's block form, on the day shown or, from anywhere else, today.
    @objc func newBlock(_ sender: Any?) {
        showMainWindow(nil)
        core.app.send(.block(.new(start: nil, minutes: nil)))
    }

    @objc func newProject(_ sender: Any?) { showMainWindow(nil); main?.sidebar.newProject() }
    @objc func newLabel(_ sender: Any?) { showMainWindow(nil); main?.sidebar.newLabel() }
    @objc func newFilter(_ sender: Any?) { showMainWindow(nil); main?.sidebar.newSavedFilter() }

    @objc func focusFilter(_ sender: Any?) {
        if main?.taskList?.filters == true {
            main?.taskList?.focusFilter()
        } else {
            go(.tasks) { [weak self] in self?.main?.taskList?.focusFilter() }
        }
    }

    /// Each Task menu command is the core's (`Event::Key`), by its id in the core's table: the
    /// row in hand's own action of what the id runs, or the task's in the details beside a
    /// sitting, or why it has none, in the core's words.
    private static func command(_ selector: Selector?) -> String? {
        switch selector {
        case #selector(toggleDone(_:)): "mark-done"
        case #selector(putInBlock(_:)): "put-in-block"
        case #selector(moveToProject(_:)): "move-to-project"
        case #selector(moveToSection(_:)): "move-to-section"
        case #selector(makeSubtask(_:)): "make-subtask"
        case #selector(waitFor(_:)): "wait-for"
        case #selector(reconsider(_:)): "reconsider"
        case #selector(markReviewed(_:)): "mark-reviewed"
        case #selector(moveToTrash(_:)): "delete"
        default: nil
        }
    }

    /// Runs the Task menu's command: on the details' task where the day or Blocks shows it beside
    /// a row that is not a task, else on the row in hand.
    private func perform(_ selector: Selector) {
        guard let id = Self.command(selector) else { return }
        let view = core.app.view
        let onDetails = view.details != nil && (view.place == .today || view.place == .blocks)
        core.app.send(onDetails ? .details(.key(id)) : .key(id))
    }

    @objc func toggleDone(_ sender: Any?) { perform(#selector(toggleDone(_:))) }
    @objc func putInBlock(_ sender: Any?) { perform(#selector(putInBlock(_:))) }
    @objc func moveToProject(_ sender: Any?) { perform(#selector(moveToProject(_:))) }
    @objc func moveToSection(_ sender: Any?) { perform(#selector(moveToSection(_:))) }
    @objc func makeSubtask(_ sender: Any?) { perform(#selector(makeSubtask(_:))) }
    @objc func waitFor(_ sender: Any?) { perform(#selector(waitFor(_:))) }
    @objc func reconsider(_ sender: Any?) { perform(#selector(reconsider(_:))) }
    @objc func markReviewed(_ sender: Any?) { perform(#selector(markReviewed(_:))) }
    @objc func moveToTrash(_ sender: Any?) { perform(#selector(moveToTrash(_:))) }

    @objc func nextPane(_ sender: Any?) { main?.nextPane(sender) }
    @objc func previousPane(_ sender: Any?) { main?.previousPane(sender) }
    @objc func previousDay(_ sender: Any?) { main?.day?.previousDay(sender) }
    @objc func nextDay(_ sender: Any?) { main?.day?.nextDay(sender) }
    /// Today on now: the app's own move, which shows the day wherever the window was.
    @objc func goToNow(_ sender: Any?) {
        showMainWindow(nil)
        core.app.send(.day(.now))
    }
    /// Go to Day: the app's question, which the window asks, from wherever it was.
    @objc func goToDay(_ sender: Any?) {
        showMainWindow(nil)
        core.app.send(.day(.ask))
    }

    /// The day's own actions for the Day menu: the day shown's, else none until it is shown;
    /// their keys go to the day first (`DayMenu`).
    var dayActions: [LumennaApp.Offered] {
        core.app.view.place == .today ? core.app.view.day?.offered ?? [] : []
    }

    /// One of the day's actions, from the Day menu.
    func performDay(_ action: LumennaApp.Offered) {
        core.app.act(action, on: .day)
    }

    /// The day's command `id`, from its key with the menu closed: today first, from anywhere
    /// else, then that action, or why the day has none, in the core's words.
    func runDay(_ id: String) {
        go(.today)
        core.app.key(id)
    }

    @objc func backUpNow(_ sender: Any?) {
        core.backUpNow { [weak self] failed in self?.main?.window?.showFailure(failed) }
    }

    @objc func exportOrImport(_ sender: Any?) {
        showSettings(nil)
        settings?.show("export")
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(toggleDone(_:)):
            // Named for what it would do, the app's ("Mark Not Done" on a done task); kept on
            // even where the task has no such action, so choosing it has the app say why.
            item.title = core.app.view.commands.first { $0.id == "mark-done" }?.title ?? item.title
            return true
        case #selector(previousDay(_:)), #selector(nextDay(_:)):
            return main?.day != nil
        case #selector(undoChange(_:)):
            item.title = editingUndoManager?.canUndo == true ? Wording.undoTyping : Commands.title("undo")
            return true
        case #selector(redoChange(_:)):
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
