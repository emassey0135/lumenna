import AppIntents
import Foundation
import LumennaApp

/// The core's launches (`launchShortcuts()`, `records::launch`) asked for from outside the app — a
/// widget's or complication's URL (`LaunchURL`), a control's press — handed to whoever shows the
/// app: its scene, its window, the watch's root. A launch asked for before that is ready (the app
/// started by it) waits for it, so none is lost to the order a cold start runs in.
/// Somewhere the app is asked to go from outside.
enum Launch: Equatable {
    /// One of the core's launches, by its id: "new-task", "today", "task:<id>".
    case core(String)
    /// A block on its day, in hand: its reminder, chosen.
    case block(series: String, day: String)
    /// Replan from Now, for the overrun warning whose Replan was pressed: the app shows today with
    /// it, and dismisses the warning on every device once something is replanned.
    case replan(key: String, occurrence: String)
    /// A file opened with Lumenna, which the app reads back before anything is taken in.
    case file(name: String, bytes: Data)

    /// The app's event for it.
    var event: LumennaApp.ShellEvent {
        switch self {
        case let .core(id): .launch(id)
        case let .block(series, day): .showBlock(series: series, date: day)
        case let .replan(key, occurrence): .due(.replanFiring(key: key, occurrence: occurrence))
        case let .file(name, bytes): .openFile(name: name, bytes: bytes)
        }
    }
}

@MainActor
final class Launches {
    static let shared = Launches()

    private var pending: [Launch] = []
    private var handler: ((Launch) -> Void)?

    /// Asks for `launch`: now, or once something shows the app.
    func ask(_ launch: Launch) {
        if let handler { handler(launch) } else { pending.append(launch) }
    }

    /// Asks for one of the core's launches, by its id.
    func ask(_ id: String) { ask(.core(id)) }

    /// What does each launch from now on, given every one that waited.
    func handle(_ handler: @escaping (Launch) -> Void) {
        self.handler = handler
        let waiting = pending
        pending = []
        waiting.forEach(handler)
    }

    /// What showed the app has gone (iOS disconnected its scene): a launch waits again for
    /// whatever shows it next, rather than going to a window no longer there.
    func letGo() {
        handler = nil
    }

    /// The core's launches, as the platform offers them by themselves: the app icon's quick
    /// actions, the Dock's menu. Their order and words are the core's.
    nonisolated static var shortcuts: [LumennaApp.LaunchShortcut] { LumennaApp.launchShortcuts() }

    /// The system symbol for one of the core's generic icon names.
    nonisolated static func symbol(_ icon: String) -> String {
        switch icon {
        case "add": "plus"
        case "today": "calendar"
        case "next": "arrow.forward.circle"
        case "energy": "bolt.heart"
        default: "circle"
        }
    }
}

/// Energy Today, Control Center's button (`controls()`, whose id is the launch shortcut's): opens
/// the app on the core's launch, Today with its check-in asked.
struct EnergyTodayControlIntent: AppIntent {
    static let title: LocalizedStringResource = "Energy Today"
    static let openAppWhenRun = true
    /// The control's alone: Shortcuts and Siri offer Say How Your Energy Is Today.
    static let isDiscoverable = false

    /// The launch it opens.
    static let launch = "energy-today"

    init() {}

    @MainActor
    func perform() async throws -> some IntentResult {
        Launches.shared.ask(Self.launch)
        return .result()
    }
}

/// New Task, Control Center's button (`controls()`, whose id is the launch shortcut's): opens the
/// app on the core's `new-task` launch, quick add. Compiled into the app as well as the widgets,
/// since an intent that opens its app runs in the app: a control cannot open an app by a URL
/// scheme of its own (Apple's engineers: only a universal link, which this app has none of).
struct NewTaskControlIntent: AppIntent {
    static let title: LocalizedStringResource = "New Task"
    static let openAppWhenRun = true
    /// The control's alone: Shortcuts and Siri offer Add a Task.
    static let isDiscoverable = false

    /// The launch it opens.
    static let launch = "new-task"

    init() {}

    @MainActor
    func perform() async throws -> some IntentResult {
        Launches.shared.ask(Self.launch)
        return .result()
    }
}
