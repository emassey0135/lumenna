import LumennaApp
import UIKit

/// A window: the iPhone's one, or one of the iPad's, each drawing a screen of its own over the one store
/// (`Core.another`). The app's first screen goes to whichever window finds it free, since iPadOS lets go of
/// any of them, the first too, and brings each back on the place it was left on (`WindowPlace`).
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var core: Core?
    /// The window drawing the app's first screen.
    private static weak var onFirst: SceneDelegate?
    /// Which window that was last, by what iPadOS calls it: the same when it brings the window back.
    private static var lastOnFirst: String?
    /// The window last in front, which what is asked for from outside any one of them goes to.
    private static weak var latest: SceneDelegate?

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.tintColor = .lumennaTint
        switch AppDelegate.core {
        case let .success(app):
            let place = WindowPlace.place(connectionOptions.userActivities.first ?? session.stateRestorationActivity, app) ?? .today
            let core: Core
            if Self.onFirst == nil {
                Self.onFirst = self
                core = app
                // Another window's has its question or its line still open, which are not this one's.
                if let last = Self.lastOnFirst, last != session.persistentIdentifier { core.app.startOver() }
                Self.lastOnFirst = session.persistentIdentifier
            } else {
                core = app.another(on: place)
            }
            self.core = core
            core.app.scene = scene
            // The iPad's sidebar, as on the Mac; the iPhone's tabs.
            window.rootViewController = UIDevice.current.userInterfaceIdiom == .pad
                ? IPadRoot(core: core, place: place) : RootTabs(core: core)
        case let .failure(error):
            // Nothing works without the store, so say why plainly rather than showing an
            // empty list that looks like there is nothing to do.
            window.rootViewController = FailureViewController(
                message: LumennaApp.storeUnopened(reason: error.sentence)
            )
        }
        self.window = window
        window.makeKeyAndVisible()
        // What the app says, shown for a moment, for a person who reads rather than listens.
        SaidBanner.install(on: window, app: core?.app)
        // The app icon's quick actions: the core's launches.
        UIApplication.shared.shortcutItems = QuickActions.items
        // Launched by one of them.
        if let shortcut = connectionOptions.shortcutItem {
            DispatchQueue.main.async { [weak self] in _ = self?.perform(shortcut) }
        }
        // Opened by a link: a widget's, on one of the core's launches, or another app's.
        let links = connectionOptions.urlContexts.map(\.url)
        DispatchQueue.main.async { [weak self] in links.forEach { self?.open($0) } }
        // A control's launch (`NewTaskControlIntent`), a reminder chosen, and any that came before the window did.
        Self.latest = self
        DispatchQueue.main.async { [weak self] in self?.takeLaunches() }
        core?.backUpIfDue(presentingFrom: window.rootViewController)
    }

    /// What is asked for from outside, and what was before there was a window, is this one's to show.
    private func takeLaunches() {
        guard Self.latest === self else { return }
        Launches.shared.handle { [weak self] in self?.launch($0) }
    }

    /// A widget tapped, or another app's link opened, while the app was running.
    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        contexts.map(\.url).forEach(open)
    }

    /// What a link into Lumenna, or a file opened with it, asks (`LaunchURL`).
    private func open(_ url: URL) {
        if let launch = LaunchURL.launch(in: url, refused: { window?.rootViewController?.showFailure($0) }) { self.launch(launch) }
    }

    /// Launch `launch`, which the app does, then the screen showing the place it left, once it is
    /// still, with the task it opened, and quick add over it if the app opened its line (New Task).
    private func launch(_ launch: Launch) {
        guard let core else { return }
        core.app.launch(launch) { [weak self] task in
            guard let root = self?.window?.rootViewController else { return }
            (root as? PlaceFollowing)?.showAppPlace(opening: task)
            if core.app.view.line != nil { (root as? CommandActions)?.newTask?() }
        }
    }

    /// The Home Screen's quick action, chosen while the app was running.
    func windowScene(
        _ windowScene: UIWindowScene,
        performActionFor shortcutItem: UIApplicationShortcutItem,
        completionHandler: @escaping (Bool) -> Void
    ) {
        completionHandler(perform(shortcutItem))
    }

    /// One of the app icon's quick actions (long press, or VoiceOver's actions rotor): the core's
    /// launch it names, taken where every way in from outside goes.
    private func perform(_ shortcut: UIApplicationShortcutItem) -> Bool {
        guard let id = QuickActions.launch(of: shortcut) else { return false }
        Launches.shared.ask(id)
        return true
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        core?.timeZoneMayHaveChanged()
        core?.backUpIfDue(presentingFrom: window?.rootViewController)
        // What fired past the window last handed over, then the window moved on.
        AppDelegate.reminders?.rearm(catchingUp: true)
        NotificationCenter.default.post(name: Core.changed, object: core)
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        Self.latest = self
        takeLaunches()
        // The app keeps this device in sync while it is in front.
        core?.app.inFront(true)
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        // A launch asked for from now on waits for the next window, or goes to one still here.
        if Self.latest === self {
            Launches.shared.letGo()
            Self.latest = Self.windows.first { $0 !== self }
            Self.latest?.takeLaunches()
        }
        if Self.onFirst === self { Self.onFirst = nil }
        window?.rootViewController = nil
        window = nil
        core?.app.close()
        core = nil
    }

    /// Every window there is.
    private static var windows: [SceneDelegate] {
        UIApplication.shared.connectedScenes.compactMap { $0.delegate as? SceneDelegate }
    }

    /// The place it shows, which iPadOS keeps for when it brings the window back.
    func stateRestorationActivity(for scene: UIScene) -> NSUserActivity? {
        guard scene.session.role == .windowApplication, UIApplication.shared.supportsMultipleScenes else { return nil }
        return core?.app.view.place.map(WindowPlace.activity)
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        // One last round before stopping, so what was just edited is sent now; not while another
        // window is still in front.
        guard !UIApplication.shared.connectedScenes.contains(where: { $0 !== scene && [.foregroundActive, .foregroundInactive].contains($0.activationState) }) else { return }
        if case let .success(core) = AppDelegate.core { BackgroundSync.leaving(core) }
    }
}

/// A window's place as iPadOS keeps it, and hands it to a new window: the core's text of it (`routeId`),
/// which opens nothing once its project or label has gone.
enum WindowPlace {
    private static let type = (Bundle.main.bundleIdentifier ?? "") + ".place"
    private static let key = "place"

    static func activity(_ place: LumennaApp.Place) -> NSUserActivity {
        let activity = NSUserActivity(activityType: type)
        activity.userInfo = [key: LumennaApp.routeId(route: .place(place))]
        // On this device alone.
        activity.isEligibleForHandoff = false
        return activity
    }

    static func place(_ activity: NSUserActivity?, _ core: Core) -> LumennaApp.Place? {
        guard let activity, activity.activityType == type, let kept = activity.userInfo?[key] as? String,
              case let .place(place)? = core.app.reopened(kept) else { return nil }
        return place
    }

    /// A window on `place`, beside the one `screen` is in.
    static func open(_ place: LumennaApp.Place, from screen: UIViewController?) {
        let options = UIWindowScene.ActivationRequestOptions()
        options.requestingScene = screen?.view.window?.windowScene
        UIApplication.shared.activateSceneSession(for: UISceneSessionActivationRequest(role: .windowApplication, userActivity: activity(place), options: options)) {
            Announcer.say($0.localizedDescription)
        }
    }
}

/// The app icon's quick actions: the core's launches (`Launches.shortcuts`), each handed back as
/// its launch, so what each opens is the core's.
enum QuickActions {
    /// What a quick action's type starts with; its launch's id follows.
    static let prefix = "dev.emassey0135.lumenna.launch."

    static var items: [UIApplicationShortcutItem] {
        Launches.shortcuts.map { shortcut in
            UIApplicationShortcutItem(
                type: prefix + shortcut.id, localizedTitle: shortcut.title, localizedSubtitle: nil,
                icon: UIApplicationShortcutIcon(systemImageName: Launches.symbol(shortcut.icon))
            )
        }
    }

    /// The launch a quick action asks for, if it is one of these.
    static func launch(of item: UIApplicationShortcutItem) -> String? {
        item.type.hasPrefix(prefix) ? String(item.type.dropFirst(prefix.count)) : nil
    }
}

/// A top level that shows the app's place when a launch from outside has moved it.
protocol PlaceFollowing: AnyObject {
    /// Its place, and the details of `task` where the launch was to one.
    func showAppPlace(opening task: String?)
}

extension PlaceFollowing {
    func showAppPlace() { showAppPlace(opening: nil) }
}

/// What shows when the store cannot be opened.
private final class FailureViewController: UIViewController {
    private let message: String

    init(message: String) {
        self.message = message
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let label = UILabel()
        label.text = message
        label.numberOfLines = 0
        label.font = .preferredFont(forTextStyle: .body)
        label.adjustsFontForContentSizeCategory = true
        label.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: view.readableContentGuide.leadingAnchor),
            label.trailingAnchor.constraint(equalTo: view.readableContentGuide.trailingAnchor),
            label.centerYAnchor.constraint(equalTo: view.centerYAnchor),
        ])
    }
}
