import LumennaApp
import UIKit

/// The iPhone's top level: the core's tabs (`Arrangement.tabs`), in its order and words — the
/// day, the tasks, everything else to browse, and settings.
///
/// Each tab is its own navigation stack, so a person deep in a project's tasks can look at
/// today and come back to exactly where they were. The iPad has a sidebar instead
/// (`IPadRoot`).
final class RootTabs: UITabBarController, CommandActions, PlaceFollowing {
    private let core: Core
    private let day: DayViewController
    private let tasks: TaskListViewController
    private let browse: BrowseViewController
    private let settings: SettingsViewController
    /// What each tab shows, in the tab bar's order.
    private let kinds: [LumennaApp.TabKind]

    init(core: Core) {
        self.core = core
        day = DayViewController(core: core)
        tasks = TaskListViewController(core: core, place: .tasks)
        browse = BrowseViewController(core: core)
        settings = SettingsViewController(core: core)
        let tabs = core.app.arrangement.tabs
        kinds = tabs.map(\.kind)
        super.init(nibName: nil, bundle: nil)
        viewControllers = tabs.map { tab in
            let navigation = UINavigationController(rootViewController: screen(for: tab.kind))
            navigation.tabBarItem = UITabBarItem(title: tab.title, image: UIImage(systemName: Self.symbol(for: tab.kind)), selectedImage: nil)
            return navigation
        }
    }

    /// The screen at the root of a tab.
    private func screen(for kind: LumennaApp.TabKind) -> UIViewController {
        switch kind {
        case .place(.today): day
        case .place(.tasks): tasks
        case let .place(place): TaskListViewController(core: core, place: place)
        case .browse: browse
        case .settings: settings
        }
    }

    /// A tab's picture: the system's symbol for what it shows.
    private static func symbol(for kind: LumennaApp.TabKind) -> String {
        switch kind {
        case .place(.today): "calendar.day.timeline.left"
        case .place(.tasks): "checklist"
        case .place: "list.bullet"
        case .browse: "folder"
        case .settings: "gearshape"
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    /// The app's questions, asked over whatever is in front, and the forms they open, over the
    /// tab shown.
    private lazy var asker = PhoneAsker(core: core, from: self)
    private var questions: AppQuestions?
    private var sheets: AppSheets?

    override func viewDidLoad() {
        super.viewDidLoad()
        sheets = AppSheets(core: core, root: self) { [weak self] list in
            guard let self else { return }
            let shown = (self.selectedViewController as? UINavigationController)?.topViewController ?? self
            shown.showBeside(list)
        }
        questions = AppQuestions(app: core.app, asker: asker) { [weak self] action in
            guard let self else { return }
            let shown = (self.selectedViewController as? UINavigationController)?.topViewController ?? self
            shown.openForm(action, core: self.core)
        }
    }

    /// The tab showing `kind`, at its root, then `then` once it is in the window: a screen not
    /// yet shown can neither present nor take focus.
    /// `following` the app, which has gone there itself, a question of the app's own stays up.
    private func select(_ kind: LumennaApp.TabKind, following: Bool = false, then: ((RootTabs) -> Void)? = nil) {
        guard let index = kinds.firstIndex(of: kind) else { return }
        if following { questions?.clear(self, keepingWhat: asker, sheets) } else { questions?.clear(self) }
        selectedIndex = index
        (viewControllers?[index] as? UINavigationController)?.popToRootViewController(animated: false)
        if let then { DispatchQueue.main.async { [weak self] in self.map(then) } }
    }

    // The iPhone has no menu bar, so its keyboard commands are here.
    override var keyCommands: [UIKeyCommand]? { KeyboardCommands.all }

    /// The Home Screen's New Task (`SceneDelegate`), and ⌘N: quick add, over the task list it
    /// adds to: the place shown, or being opened, where it takes tasks (a project, a label), else
    /// Tasks.
    @objc func newTask() {
        listInFront(offering: "new-task") { tabs, shown in
            if let shown { shown.addTask() } else { tabs.select(.place(.tasks)) { $0.tasks.addTask() } }
        }
    }

    /// The task list on the tab shown, if it offers `id`, once it has come in
    /// (`TaskListViewController.inFront`). A turn later, as `select` puts a place there a turn
    /// after its tab.
    private func listInFront(offering id: String, then: @escaping (RootTabs, TaskListViewController?) -> Void) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            TaskListViewController.inFront(
                offering: id, app: core.app,
                front: { [weak self] in (self?.selectedViewController as? UINavigationController)?.topViewController },
                // The tab's top screen always comes to the window, unless something covers it. One
                // opened while another slides in is not even the top on iOS 17 until that has.
                coming: { [weak self] list in
                    guard let self, presentedViewController?.isBeingDismissed != false else { return false }
                    return list.viewIfLoaded?.window == nil || selectedViewController?.transitionCoordinator != nil
                },
                then: { [weak self] list in if let self { then(self, list) } }
            )
        }
    }
    @objc func newBlock() { select(.place(.today)) { $0.day.newBlock() } }
    @objc func newProject() { openFromBrowse(.group(.projects)) { ($0 as? PlacesViewController)?.add() } }
    @objc func newLabel() { openFromBrowse(.group(.labels)) { ($0 as? PlacesViewController)?.add() } }
    @objc func newFilter() { openFromBrowse(.group(.filters)) { ($0 as? PlacesViewController)?.add() } }
    @objc func newCalendar() { openFromBrowse(.group(.calendars)) { ($0 as? PlacesViewController)?.add() } }

    /// One of Browse's places, then `then` on its screen.
    private func openFromBrowse(_ kind: LumennaApp.SidebarKind, following: Bool = false, then: ((UIViewController) -> Void)? = nil) {
        select(.browse, following: following) { tabs in
            let shown = tabs.browse.show(kind)
            then?(shown)
        }
    }

    /// The tab showing the app's place: a tab's own, any other in Browse.
    func showAppPlace(opening task: String?) {
        guard let place = core.app.view.place else { return }
        go(to: place, following: true) { shown in
            if let task { shown.showBeside(TaskDetailViewController(core: self.core, id: task)) }
        }
    }

    /// The tab showing `place`: its own, else Browse's, wherever the core's arrangement puts it.
    /// `then` runs on its screen.
    private func go(to place: LumennaApp.Place, following: Bool = false, then: ((UIViewController) -> Void)? = nil) {
        guard kinds.contains(.place(place)) else { return openFromBrowse(.place(place), following: following, then: then) }
        select(.place(place), following: following) { tabs in
            if let shown = (tabs.selectedViewController as? UINavigationController)?.topViewController { then?(shown) }
        }
    }

    /// The filter of the place shown, or being opened, where it has one, else of Tasks.
    @objc func filterTasks() {
        listInFront(offering: "filter") { tabs, shown in
            guard let shown else { return tabs.select(.place(.tasks)) { $0.tasks.focusFilter() } }
            tabs.questions?.clear(tabs)
            shown.focusFilter()
        }
    }
    @objc func goToPlace(_ command: UICommand) {
        if let place = Commands.place(command.id) { go(to: place) }
    }
    /// The app's first, which has the day shown now in what it goes to.
    @objc func showPeriod(_ command: UICommand) {
        core.app.key(command.id)
        core.app.whenStill { [weak self] in self?.showAppPlace() }
    }
    @objc func showSettings() { select(.settings) }
    @objc func showSettingsPage(_ command: UICommand) {
        guard let page = LumennaApp.settingsPageOf(command: command.id) else { return }
        select(.settings) { $0.settings.show(page: page) }
    }
    @objc func backUp() { core.backUpNow { [weak self] failed in self?.showFailure(failed) } }
    /// Time Left: the timer as it is, said, from any tab (the core's `time-left`).
    @objc func timeLeft() { core.app.key("time-left") }
    @objc func printPage() { core.app.key("print") }
    @objc func newFromTemplate() { core.app.key("new-from-template") }
    @objc func undoChange() { undoInStore(core) }
    @objc func redoChange() { redoInStore(core) }
    @objc func syncNow() { syncAndSay(core) }

    // The day's own actions from anywhere else: today's, on the day.
    @objc func runOnDay(_ command: UICommand) { select(.place(.today)) { $0.day.runDay(command.id) } }
}
