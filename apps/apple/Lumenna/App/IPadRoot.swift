import LumennaApp
import UIKit

/// The iPad's top level, as the Mac's window is: the places in a sidebar, the place chosen
/// beside it, and beside that whatever was opened from it — a task, a settings page — or a
/// line saying nothing is. The iPhone has tabs instead (`RootTabs`).
final class IPadRoot: UISplitViewController, UISplitViewControllerDelegate, CommandActions, PlaceFollowing {
    private let core: Core
    private lazy var sidebar = SidebarViewController(core: core) { [weak self] in self?.show($0) }
    /// The place shown: the middle column.
    let list = UINavigationController()
    // Kept, so coming back to them finds them as they were left.
    private lazy var day = DayViewController(core: core)
    private lazy var tasks = TaskListViewController(core: core, place: .tasks)
    private var empty = Wording.details.none

    /// On today, but for a window opened to show something else, or brought back to it, which the app shows
    /// already: its place, with the details of a task kept in hand open beside it.
    init(core: Core, showing shows: String? = nil) {
        self.core = core
        super.init(style: .tripleColumn)
        delegate = self
        preferredDisplayMode = .twoBesideSecondary
        preferredSplitBehavior = .tile
        // The place at an iPhone's width where there is room: narrower, its rows wrap after a
        // word or two, and a swipe across one runs its first action.
        preferredSupplementaryColumnWidth = 375
        setViewController(UINavigationController(rootViewController: sidebar), for: .primary)
        setViewController(list, for: .supplementary)
        show(.place(shows == nil ? .today : core.app.current.view.place ?? .today))
        if let shows, LumennaApp.windowKeepsRow(shows: shows), let task = core.app.current.view.details?.task.id {
            open(TaskDetailViewController(core: core, id: task))
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    /// The app's questions, asked over whatever is in front, and the forms they open, beside
    /// the place shown.
    private lazy var asker = PhoneAsker(core: core, from: self)
    private var questions: AppQuestions?
    private var sheets: AppSheets?

    override func viewDidLoad() {
        super.viewDidLoad()
        sheets = AppSheets(core: core, root: self) { [weak self] list in
            guard let self else { return }
            // Over a task's page, which is already the thing open; beside the list otherwise.
            if let open = self.viewController(for: .secondary) as? UINavigationController, open.topViewController is TaskDetailViewController {
                open.pushViewController(list, animated: true)
            } else {
                (self.list.topViewController ?? self).showBeside(list)
            }
        }
        questions = AppQuestions(app: core.app, asker: asker) { [weak self] action in
            guard let self else { return }
            (self.list.topViewController ?? self).openForm(action, core: self.core)
        }
    }

    /// Whether something is open beside the place.
    private(set) var hasOpen = false

    /// The app's place, where a launch from outside left it.
    func showAppPlace(opening task: String?) {
        guard let place = core.app.view.place else { return }
        show(.place(place), following: true) { [weak self] _ in
            guard let self, let task else { return }
            open(TaskDetailViewController(core: core, id: task))
        }
    }

    /// Shows `destination`, then `then` on its screen once it is in the window: a screen not
    /// yet shown can neither present nor take focus. `following` the app, which has gone there
    /// itself, a question of the app's own stays up.
    func show(_ destination: Destination, following: Bool = false, then: ((UIViewController) -> Void)? = nil) {
        if following { questions?.clear(self, keepingWhat: asker, sheets) } else { questions?.clear(self) }
        let screen = screen(for: destination)
        empty = if case .settings = destination { Wording.noSettingsPage } else { Wording.details.none }
        list.setViewControllers([screen], animated: false)
        sidebar.current = destination
        close()
        show(.supplementary)
        // Lying over the place, as in portrait, the sidebar goes once a place is chosen, as
        // Mail's does; otherwise it stays over what was chosen, and over what is tapped next.
        // A turn later: hidden in the turn its row was tapped in, the SwiftUI row's pressed
        // highlight was left animating in a column no longer shown, and UI tests under load
        // waited a minute a step for the app to be still.
        if !isCollapsed && displayMode != .twoBesideSecondary {
            DispatchQueue.main.async { [weak self] in self?.hide(.primary) }
        }
        if let then { DispatchQueue.main.async { then(screen) } }
    }

    private func screen(for destination: Destination) -> UIViewController {
        guard case let .place(place) = destination else { return SettingsViewController(core: core) }
        switch place {
        case .today: return day
        case .tasks: return tasks
        // Every other place is a list, one the core adds among them.
        default: return TaskListViewController(core: core, place: place)
        }
    }

    /// Shows `detail` beside the place, and puts VoiceOver on it, as a push would.
    func open(_ detail: UIViewController) {
        hasOpen = true
        setViewController(UINavigationController(rootViewController: detail), for: .secondary)
        DispatchQueue.main.async { UIAccessibility.post(notification: .screenChanged, argument: nil) }
    }

    /// Nothing open beside the place.
    func close() {
        hasOpen = false
        setViewController(UINavigationController(rootViewController: Unopened(empty)), for: .secondary)
    }

    // Narrowed to one column — Slide Over, a narrow Split View — it shows the place unless
    // something was opened from it.
    func splitViewController(
        _ svc: UISplitViewController, topColumnForCollapsingToProposedTopColumn proposedTopColumn: UISplitViewController.Column
    ) -> UISplitViewController.Column {
        hasOpen ? .secondary : .supplementary
    }

    // MARK: - Keyboard commands (`KeyboardCommands`); the screen in front answers first.

    override var canBecomeFirstResponder: Bool { true }

    /// The Home Screen's New Task, and ⌘N: on the place shown, or being opened, where it takes
    /// tasks (a project, a label), whatever is open beside it, else on Tasks.
    @objc func newTask() {
        listInFront(offering: "new-task") { root, shown in
            if let shown { shown.addTask() } else { root.show(.place(.tasks)) { ($0 as? TaskListViewController)?.addTask() } }
        }
    }

    /// The task list in the middle column, if it offers `id`, once it has come in
    /// (`TaskListViewController.inFront`).
    private func listInFront(offering id: String, then: @escaping (IPadRoot, TaskListViewController?) -> Void) {
        TaskListViewController.inFront(
            offering: id, app: core.app,
            front: { [weak self] in self?.list.topViewController },
            // Not one merely out of the window: the person can hide the column, or narrow the
            // window to another.
            coming: { !$0.hasAppeared },
            then: { [weak self] list in if let self { then(self, list) } }
        )
    }
    @objc func newWindow() { core.app.key("new-window") }
    @objc func newBlock() { show(.place(.today)) { ($0 as? DayViewController)?.newBlock() } }
    @objc func newProject() { sidebar.newProject() }
    @objc func newLabel() { sidebar.newLabel() }
    @objc func newFilter() { sidebar.newFilter() }
    @objc func newCalendar() { sidebar.newCalendar() }
    /// The filter of the place shown, or being opened, where it has one, else of Tasks.
    @objc func filterTasks() {
        listInFront(offering: "filter") { root, shown in
            guard let shown else { return root.show(.place(.tasks)) { ($0 as? TaskListViewController)?.focusFilter() } }
            root.questions?.clear(root)
            shown.focusFilter()
        }
    }
    @objc func goToPlace(_ command: UICommand) {
        if let place = Commands.place(command.id) { show(.place(place)) }
    }
    /// The app's first, which has the day shown now in what it goes to.
    @objc func showPeriod(_ command: UICommand) {
        core.app.key(command.id)
        core.app.whenStill { [weak self] in self?.showAppPlace() }
    }
    @objc func showSettings() { show(.settings) }
    @objc func showSettingsPage(_ command: UICommand) {
        guard let page = LumennaApp.settingsPageOf(command: command.id) else { return }
        show(.settings) { ($0 as? SettingsViewController)?.show(page: page) }
    }
    @objc func backUp() { core.backUpNow { [weak self] failed in self?.showFailure(failed) } }
    /// Time Left: the timer as it is, said, from any place (the core's `time-left`).
    @objc func timeLeft() { core.app.key("time-left") }
    @objc func printPage() { core.app.key("print") }
    @objc func newFromTemplate() { core.app.key("new-from-template") }
    @objc func undoChange() { undoInStore(core) }
    @objc func redoChange() { redoInStore(core) }
    @objc func syncNow() { syncAndSay(core) }

    // A list with no row in hand passes its command on: the task open beside it takes it.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        action == #selector(runOnTask(_:))
            ? openTask?.canPerformAction(action, withSender: sender) ?? false
            : super.canPerformAction(action, withSender: sender)
    }

    override func validate(_ command: UICommand) {
        super.validate(command)
        if command.action == #selector(runOnTask(_:)) { openTask?.validate(command) }
    }

    @objc func runOnTask(_ command: UICommand) { openTask?.runOnTask(command) }

    /// The task open beside the place, if one is.
    private var openTask: TaskDetailViewController? {
        (viewController(for: .secondary) as? UINavigationController)?.topViewController as? TaskDetailViewController
    }

    // The day's own actions from anywhere else: today's, on the day.
    @objc func runOnDay(_ command: UICommand) {
        show(.place(.today)) { ($0 as? DayViewController)?.runDay(command.id) }
    }
}

/// The column beside a list, before anything is opened from it.
final class Unopened: UIViewController {
    init(_ text: String) {
        super.init(nibName: nil, bundle: nil)
        var content = UIContentUnavailableConfiguration.empty()
        content.text = text
        content.textProperties.font = .preferredFont(forTextStyle: .title3)
        content.textProperties.color = .quietLabel
        contentUnavailableConfiguration = content
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }
}

extension UIViewController {
    /// Makes this screen where keyboard commands start, as it appears: with nothing first
    /// responder, UIKit has no chain to send the Task and Day menus' commands down, and they
    /// reach nothing. Text being edited keeps its place.
    func takeKeyboardCommands() {
        // Only text still on screen: a closing sheet's field is first responder until it goes.
        let first = UIResponder.first
        let editing = first is UITextInput && (first as? UIView)?.window != nil
        if !editing { becomeFirstResponder() }
    }

    /// The iPad's root, if this list is the place it shows beside its details.
    private var besideRoot: IPadRoot? {
        guard let root = splitViewController as? IPadRoot, !root.isCollapsed, navigationController === root.list
        else { return nil }
        return root
    }

    /// Opens `detail`: beside this list on iPad, over it on iPhone.
    func showBeside(_ detail: UIViewController) {
        if let root = besideRoot {
            root.open(detail)
        } else {
            navigationController?.pushViewController(detail, animated: true)
        }
    }

    /// Leaves `self`, opened by `showBeside`: back to the list either way.
    func closeBeside() {
        if let root = splitViewController as? IPadRoot, !root.isCollapsed, navigationController !== root.list {
            root.close()
        } else {
            navigationController?.popViewController(animated: true)
        }
    }

    /// ⌘Z where no screen of its own answers. In a text field with typing to undo, the
    /// typing is what goes; otherwise the last change to the store, the app's.
    func undoInStore(_ core: Core) {
        if let typing = UIResponder.editingWithUndo, typing.canUndo { typing.undo(); return }
        core.app.key("undo")
    }

    func redoInStore(_ core: Core) {
        if let typing = UIResponder.editingWithUndo, typing.canRedo { typing.redo(); return }
        core.app.key("redo")
    }

    /// A round with every paired device now: the app says it is syncing, then how it went.
    func syncAndSay(_ core: Core) {
        core.app.send(.devices(.syncNow))
    }
}

