import LumennaApp
import Foundation
import UserNotifications

/// Reminders as the system's notifications, for every Apple app. The core decides when each
/// fires, what it says and what its buttons are called (`upcomingReminders`,
/// `deliverReminders`); this hands them to the notification center and answers its buttons.
///
/// - **iOS and watchOS schedule** (`ReminderSchedule`): the system fires what it was handed
///   even with the app gone, so the app hands over what fires in the next two days, at most
///   60 (iOS keeps 64 pending), and hands it over again on launch, on coming to the front,
///   after the store changes and on a background refresh.
/// - **The Mac delivers** (`ReminderDelivery`): it is resident, so it asks every 20 seconds
///   what has come due and shows that at once, while it holds the device's right to.
///
/// **One firing is shown once, on the iPhone and its watch alike.** Both keep the whole store,
/// so both schedule the same firing. A phone's notification goes to the watch when the phone
/// is locked and the watch worn, so the watch would show it twice: its own and the phone's.
/// Apple's answer (DTS, developer.apple.com/forums/thread/765669) is that watchOS waits for
/// the phone's notification to judge whether the two are one, and they are one when their
/// `UNNotificationRequest.identifier`s match and they fire together. So the identifier is the
/// firing's own, key and occurrence, the same on every device, and the trigger the same
/// moment on both. Without the phone's, the watch shows its own after about 13 seconds.
enum Reminders {
    /// The buttons a reminder may have, by the core's names for them (`DueButton::id`, what
    /// `Device.answerReminder` takes), in the core's order, with the word it gives each: empty
    /// for one the reminder does not have. A sitting's time running out has no Snooze, since it
    /// is said once and never again.
    private static let buttons: [(id: String, word: (LumennaApp.DueReminder) -> String)] = [
        ("stop", \.stop), ("low", \.low), ("dismiss", \.dismiss), ("snooze", \.snooze), ("carry", \.carry), (replan, \.replan),
    ]
    /// The one button that opens a screen, Replan from Now, rather than answering by itself.
    static let replan = "replan"

    /// The category of the reminders with a button named `extra` beside Dismiss and Snooze, or of
    /// those with none.
    static func category(_ extra: String = "") -> String {
        let named = ["stop": ".time-up", "low": ".energy", "carry": ".carry", replan: ".replan"][extra] ?? ""
        return "dev.emassey0135.lumenna.reminder" + named
    }

    /// What names a button's action to the system.
    static func action(_ button: String) -> String { actionPrefix + button }
    private static let actionPrefix = "dev.emassey0135.lumenna.reminder.button."

    /// The button an action pressed is, if it is one of these.
    static func button(_ action: String) -> String? {
        action.hasPrefix(actionPrefix) ? String(action.dropFirst(actionPrefix.count)) : nil
    }

    /// What every reminder's identifier starts with, so re-arming cancels only its own.
    static let prefix = "reminder "
    /// How far ahead to schedule: the system holds 64 pending, so not a week of blocks.
    static let window: TimeInterval = 48 * 60 * 60
    /// At most this many pending, the earliest: under iOS's 64, with room to spare.
    static let most = 60

    /// The firing's own identifier, the same on every device: what a scheduled notification
    /// is replaced by, and how the watch knows the phone's is the same one.
    static func identifier(_ reminder: LumennaApp.DueReminder) -> String {
        "\(prefix)\(reminder.key) \(reminder.occurrence)"
    }

    /// The missed summary's identifier, named by the firings it sums up: the same on the phone
    /// and the watch, so a worn watch can take the phone's for its own rather than show both,
    /// and a summary shown again replaces the one before rather than stacking beside it.
    static func missedIdentifier(_ missed: [LumennaApp.DueReminder]) -> String {
        let last = missed.last.map { "\($0.key) \($0.occurrence)" } ?? ""
        return "\(prefix)missed \(missed.count) \(last)"
    }

    /// What the notification says: the target's name as its title, the core's whole message
    /// as its body, so a screen reader reads all of it and nothing rests on a sound or a look.
    static func content(_ reminder: LumennaApp.DueReminder) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = reminder.title
        content.body = reminder.text
        content.sound = .default
        content.categoryIdentifier = category(for: reminder).identifier
        // The reminders of one task or block group together.
        content.threadIdentifier = reminder.target
        content.userInfo = [
            "key": reminder.key, "occurrence": reminder.occurrence, "kind": reminder.kind, "target": reminder.target,
            // The sitting whose time ran out, which Stop Timer stops; empty for any other.
            "sitting": reminder.sitting,
        ]
        return content
    }

    /// The category of `reminder`: the buttons it has, worded by the core. Only Replan brings the
    /// app to the front, since what it opens is a screen.
    static func category(for reminder: LumennaApp.DueReminder) -> UNNotificationCategory {
        let offered = buttons.filter { !$0.word(reminder).isEmpty }
        return UNNotificationCategory(
            identifier: category(offered.first { !["dismiss", "snooze"].contains($0.id) }?.id ?? ""),
            actions: offered.map { button in
                UNNotificationAction(identifier: action(button.id), title: button.word(reminder), options: button.id == replan ? [.foreground] : [])
            },
            intentIdentifiers: [],
            options: []
        )
    }

    /// The categories this process has given the system: each needs giving once, and one given is
    /// never taken back, so a notification still showing keeps its buttons.
    private static var given: [String: UNNotificationCategory] = [:]

    /// Gives `centre` the categories `due` needs, beside those it has. Setting them replaces them
    /// all, and those of a notification shown by an earlier run of the app, or by the widgets'
    /// extension, are only the system's to name.
    static func giveCategories(for due: [LumennaApp.DueReminder], to centre: NotificationCentre, then done: @escaping () -> Void = {}) {
        guard !due.isEmpty else { return done() }
        for reminder in due {
            let category = category(for: reminder)
            given[category.identifier] = category
        }
        centre.categories { had in
            centre.useCategories(had.filter { given[$0.identifier] == nil }.union(given.values))
            done()
        }
    }

    /// What to hand a system that schedules: each firing still to come, at its moment, the
    /// earliest `most`. One due now or past has fired already, or will not be scheduled late.
    static func requests(_ due: [LumennaApp.DueReminder], after now: Date) -> [UNNotificationRequest] {
        let calendar = Calendar.current
        return due
            .compactMap { reminder in Instant.parse(reminder.at).map { (reminder, $0) } }
            .filter { $0.1 > now }
            .sorted { $0.1 < $1.1 }
            .prefix(most)
            .map { reminder, at in
                // A calendar trigger, so the phone's and the watch's fire at the same moment.
                let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute, .second], from: at)
                return UNNotificationRequest(
                    identifier: identifier(reminder),
                    content: content(reminder),
                    trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)
                )
            }
    }

    /// Hands `centre` what fires next, replacing what it held of ours and cancelling what no
    /// longer fires. `done` hears whether anything is to fire, and what of it the system does not
    /// hold: past `most`, or refused, as everything is before the person allows notifications. The
    /// core is told (`Device.remindersHandedOver`), or it would count them as given.
    static func arm(
        _ upcoming: LumennaApp.DueReminders, now: Date, centre: NotificationCentre,
        then done: @escaping (_ any: Bool, _ left: [LumennaApp.DueReminder]) -> Void
    ) {
        let requests = requests(upcoming.due, after: now)
        let wanted = Set(requests.map(\.identifier))
        giveCategories(for: upcoming.due, to: centre) {
            centre.pendingIdentifiers { pending in
                let stale = pending.filter { $0.hasPrefix(prefix) && !wanted.contains($0) }
                if !stale.isEmpty { centre.cancel(stale) }
                // The same identifier replaces what was pending, so a snooze or an edit moves it.
                centre.schedule(requests) { refused in
                    let held = wanted.subtracting(refused)
                    let left = upcoming.due.filter { due in
                        !held.contains(identifier(due)) && Instant.parse(due.at).map { $0 > now } ?? false
                    }
                    done(!requests.isEmpty, left)
                }
            }
        }
    }

    #if !os(macOS)
    /// What a process with no `ReminderSchedule` of its own hands over once it has changed the
    /// store: the Timer control's press in the widget extension (the iPhone's, the watch's), the
    /// app perhaps not running, so a sitting's time running out is armed, or no longer, as the
    /// press left the timer. Returns what the system does not hold, for the core to be told.
    @MainActor
    static func arm(
        _ upcoming: LumennaApp.DueReminders, now: Date = Date(), centre: NotificationCentre = UNUserNotificationCenter.current()
    ) async -> [LumennaApp.DueReminder] {
        await withCheckedContinuation { done in
            arm(upcoming, now: now, centre: centre) { _, left in done.resume(returning: left) }
        }
    }
    #endif

    /// Whether this process may ask for permission. A UI test's never does: the system's
    /// question would cover the app under test.
    static var mayAsk: Bool {
        ProcessInfo.processInfo.environment["LUMENNA_TEST_PROFILE"] == nil
    }

    /// Asks to show notifications if the person has not yet been asked: when they first open
    /// a reminder list, add a reminder, turn reminders on, or make something a reminder will
    /// fire for. Never at launch, before there is anything to be reminded of.
    static func askIfUndecided(_ centre: NotificationCentre = UNUserNotificationCenter.current(), then done: @escaping () -> Void = {}) {
        guard mayAsk else { return done() }
        centre.authorization { status in
            guard status == .notDetermined else { return done() }
            centre.ask { granted in
                if granted { NotificationCenter.default.post(name: allowed, object: nil) }
                done()
            }
        }
    }

    /// Posted once the person allows notifications: the system refused all it was handed before,
    /// so it is handed over again.
    static let allowed = Notification.Name("LumennaRemindersAllowed")

    /// Whether a change notice is the person's own edit here, rather than a sync bringing
    /// something in or the app coming back to the front: only their own asks for permission.
    static func isOwnEdit(_ note: Notification) -> Bool {
        note.object == nil && note.userInfo?["arrived"] == nil && note.userInfo?["fromPhone"] == nil
    }
}

/// The notification center as reminders use it: the seam a test replaces to see what would be
/// handed over. Callbacks come on the main thread.
protocol NotificationCentre: AnyObject {
    func pendingIdentifiers(_ done: @escaping ([String]) -> Void)
    /// `done` once the system has answered for them all, with the identifiers of those it refused:
    /// a process about to be suspended waits for it.
    func schedule(_ requests: [UNNotificationRequest], _ done: @escaping (_ refused: [String]) -> Void)
    func cancel(_ identifiers: [String])
    /// What is still showing: each notification's identifier and what it was sent with.
    func showing(_ done: @escaping ([(identifier: String, info: [AnyHashable: Any])]) -> Void)
    func takeAway(_ identifiers: [String])
    func categories(_ done: @escaping (Set<UNNotificationCategory>) -> Void)
    func useCategories(_ categories: Set<UNNotificationCategory>)
    func authorization(_ done: @escaping (UNAuthorizationStatus) -> Void)
    func ask(_ done: @escaping (Bool) -> Void)
}

extension UNUserNotificationCenter: NotificationCentre {
    func pendingIdentifiers(_ done: @escaping ([String]) -> Void) {
        getPendingNotificationRequests { requests in
            let identifiers = requests.map(\.identifier)
            DispatchQueue.main.async { done(identifiers) }
        }
    }

    func schedule(_ requests: [UNNotificationRequest], _ done: @escaping (_ refused: [String]) -> Void) {
        let adding = DispatchGroup()
        // Touched on the main thread alone, wherever the system answers.
        var refused: [String] = []
        for request in requests {
            adding.enter()
            add(request) { error in
                let failed = error != nil
                DispatchQueue.main.async {
                    if failed { refused.append(request.identifier) }
                    adding.leave()
                }
            }
        }
        adding.notify(queue: .main) { done(refused) }
    }

    func cancel(_ identifiers: [String]) {
        removePendingNotificationRequests(withIdentifiers: identifiers)
    }

    func showing(_ done: @escaping ([(identifier: String, info: [AnyHashable: Any])]) -> Void) {
        getDeliveredNotifications { shown in
            let requests = shown.map(\.request)
            DispatchQueue.main.async { done(requests.map { ($0.identifier, $0.content.userInfo) }) }
        }
    }

    func takeAway(_ identifiers: [String]) {
        removeDeliveredNotifications(withIdentifiers: identifiers)
    }

    func categories(_ done: @escaping (Set<UNNotificationCategory>) -> Void) {
        getNotificationCategories { categories in DispatchQueue.main.async { done(categories) } }
    }

    func useCategories(_ categories: Set<UNNotificationCategory>) {
        setNotificationCategories(categories)
    }

    func authorization(_ done: @escaping (UNAuthorizationStatus) -> Void) {
        getNotificationSettings { settings in
            let status = settings.authorizationStatus
            DispatchQueue.main.async { done(status) }
        }
    }

    func ask(_ done: @escaping (Bool) -> Void) {
        requestAuthorization(options: [.alert, .sound]) { granted, _ in
            DispatchQueue.main.async { done(granted) }
        }
    }
}

// What follows is the apps' own: a widget extension arms only what one press left (`arm`).
#if !LUMENNA_WIDGETS
extension Reminders {
    /// The firing a notification was sent for, if it is one reminder's: a summary of several is not.
    static func firing(_ info: [AnyHashable: Any]) -> LumennaApp.ReminderFiring? {
        guard let key = info["key"] as? String, let occurrence = info["occurrence"] as? String else { return nil }
        return LumennaApp.ReminderFiring(
            key: key, occurrence: occurrence, target: info["target"] as? String ?? "", sitting: info["sitting"] as? String ?? ""
        )
    }

    /// Takes away what `centre` still shows and the core says is dealt with: dismissed or snoozed
    /// on another device, its task done, its timer stopped. The core is asked on `work`, never the
    /// main thread, and only when something is showing.
    static func takeAwayDealtWith(_ device: LumennaApp.Device, centre: NotificationCentre, on work: DispatchQueue, then done: @escaping () -> Void = {}) {
        centre.showing { shown in
            let ours = shown.compactMap { shown in firing(shown.info).map { (shown.identifier, $0) } }
            guard !ours.isEmpty else { return done() }
            work.async {
                let gone = (try? device.remindersDealtWith(shown: ours.map(\.1), now: nil)) ?? []
                DispatchQueue.main.async {
                    let identifiers = ours.filter { gone.contains($0.1) }.map(\.0)
                    if !identifiers.isEmpty { centre.takeAway(identifiers) }
                    done()
                }
            }
        }
    }
}

/// Keeps the system's pending notifications to what the core says fires next (iOS, watchOS).
final class ReminderSchedule {
    private let device: LumennaApp.Device
    private let centre: NotificationCentre
    private let now: () -> Date
    private var queued = false
    private var observers: [NSObjectProtocol] = []
    /// How many times it has re-armed: a test holds it to one per change, since a re-arm that
    /// caused another would keep the app from ever going idle.
    private(set) var rearms = 0

    init(device: LumennaApp.Device, centre: NotificationCentre = UNUserNotificationCenter.current(), now: @escaping () -> Date = Date.init) {
        self.device = device
        self.centre = centre
        self.now = now
    }

    /// Re-arms after every change to the store, whoever made it, and asks for permission
    /// after the person's own edit left something to remind them of; and once they allow it.
    func follow() {
        observers = [
            NotificationCenter.default.addObserver(forName: Core.changed, object: nil, queue: .main) { [weak self] note in
                self?.soon(asking: Reminders.isOwnEdit(note))
            },
            NotificationCenter.default.addObserver(forName: Reminders.allowed, object: nil, queue: .main) { [weak self] _ in
                self?.soon()
            },
        ]
    }

    /// Re-arms a moment from now, once for any number of changes in between: a sync brings
    /// in many at once.
    func soon(asking: Bool = false) {
        guard !queued else { return }
        queued = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
            guard let self else { return }
            queued = false
            rearm(asking: asking)
        }
    }

    /// Shows what fired while nothing was armed for it: past the window last handed over, as
    /// when the app went unopened for two days. The system keeps what it was handed, so the
    /// core counts all it was handed as given (`kept`), and only that: what was past the most it
    /// takes, or refused, is missed too. Recent ones are shown as
    /// they are, at once, with their buttons; older ones as one summary. Returns what it
    /// handed over. Asked just before re-arming, which moves the window on.
    @discardableResult
    func catchUp() -> [UNNotificationRequest] {
        show(missed())
    }

    /// What the core says was missed; asked anywhere but the main thread when re-arming.
    private func missed() -> LumennaApp.DueReminders? {
        try? device.remindersMissed(shown: [], kept: true)
    }

    /// Hands what was missed to the notification center, on the main thread.
    @discardableResult
    private func show(_ found: LumennaApp.DueReminders?) -> [UNNotificationRequest] {
        guard let found else { return [] }
        let requests = ReminderDelivery.requests(found)
        Reminders.giveCategories(for: found.due, to: centre) { [centre] in centre.schedule(requests) { _ in } }
        return requests
    }

    /// Hands the notification center everything that fires in the next two days, replacing
    /// what it held of ours and cancelling what no longer fires; `catchingUp` first shows what
    /// was missed (on launch, on coming to the front, in a background refresh). `done` runs
    /// on the main thread once it has.
    ///
    /// Off the main thread, on a queue of its own: asking the core loads every year of the
    /// store, after every change, and the main thread must never wait on it, nor on the
    /// sync queue, which this never touches. One re-arm at a time, in order.
    func rearm(asking: Bool = false, catchingUp: Bool = false, then done: @escaping () -> Void = {}) {
        let device = device
        let now = now()
        rearms += 1
        work.async { [weak self] in
            let missed = catchingUp ? self?.missed() : nil
            let until = Instant.rfc3339(now.addingTimeInterval(Reminders.window))
            let upcoming = try? device.upcomingReminders(until: until)
            // What is handed over is the notification center's to do, quickly, on the main
            // thread, where its answers come back too.
            DispatchQueue.main.async {
                guard let self else { return done() }
                self.show(missed)
                guard let upcoming else { return done() }
                let centre = self.centre, work = self.work
                Reminders.arm(upcoming, now: now, centre: centre) { any, left in
                    work.async {
                        try? device.remindersHandedOver(until: until, left: left)
                        DispatchQueue.main.async {
                            let finish = { Reminders.takeAwayDealtWith(device, centre: centre, on: work, then: done) }
                            if asking, any {
                                Reminders.askIfUndecided(centre, then: finish)
                            } else {
                                finish()
                            }
                        }
                    }
                }
            }
        }
    }

    /// Where re-arming asks the core: never the main thread, never the sync queue. At the
    /// main thread's own priority but one, since the main thread may wait for the store while
    /// this holds it, and waiting on a lower priority is an inversion.
    private let work = DispatchQueue(label: "lumenna.reminders", qos: .userInitiated)
}

/// Gives reminders as they come due, for a process that runs (the Mac): while it holds the
/// device's right to (`takeReminders`), every 20 seconds and on coming to the front.
final class ReminderDelivery {
    private let device: LumennaApp.Device
    private let centre: NotificationCentre
    /// Whether this process has the device's right to give reminders, as the last look found.
    private var holding = false
    private var last: Date?
    // Foundation's, named in full: the core has a record called `Timer` too.
    private var timer: Foundation.Timer?
    static let every: TimeInterval = 20
    /// How often to ask again for the right while another process holds it.
    static let waiting: TimeInterval = 5

    init(device: LumennaApp.Device, centre: NotificationCentre = UNUserNotificationCenter.current()) {
        self.device = device
        self.centre = centre
    }

    func start() {
        timer = Foundation.Timer.scheduledTimer(withTimeInterval: Self.waiting, repeats: true) { [weak self] _ in
            self?.tick(force: false)
        }
        tick(force: true)
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        device.letGoOfReminders()
        holding = false
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    private var observer: NSObjectProtocol?

    /// After the person's own edit leaves something to remind them of, asks to show
    /// notifications if never asked, then looks at once.
    func follow() {
        observer = NotificationCenter.default.addObserver(forName: Core.changed, object: nil, queue: .main) { [weak self] note in
            guard let self, Reminders.isOwnEdit(note) else { return }
            let device = device
            work.async { [weak self] in
                let until = Instant.rfc3339(Date().addingTimeInterval(Reminders.window))
                guard let upcoming = try? device.upcomingReminders(until: until), !upcoming.due.isEmpty else { return }
                DispatchQueue.main.async {
                    guard let self else { return }
                    Reminders.askIfUndecided(self.centre) { [weak self] in self?.now() }
                }
            }
        }
    }

    /// Looks now, as on coming to the front, or when the store changed.
    func now() { tick(force: true) }

    /// Where the store is asked what is due: never the main thread, one look at a time.
    private let work = DispatchQueue(label: "lumenna.reminders.delivery", qos: .userInitiated)

    private func tick(force: Bool) {
        if !force, holding, let last, Date().timeIntervalSince(last) < Self.every { return }
        centre.authorization { [weak self] status in
            guard let self else { return }
            // Without permission nothing would be shown, so the right is left for another
            // process (`lum notify`) that can say them; given later, it starts where it last
            // stopped, with what was missed in one summary.
            guard [.authorized, .provisional].contains(status) else {
                device.letGoOfReminders()
                holding = false
                return
            }
            // Asking reads the store, every year of it: never on the main thread.
            let device = device
            work.async { [weak self] in
                let found = try? device.deliverReminders(now: nil)
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.show(found)
                    Reminders.takeAwayDealtWith(device, centre: self.centre, on: self.work)
                }
            }
        }
    }

    /// Takes the right if free and shows what has come due, all at once on the calling thread;
    /// `now` is for tests. Returns what was handed to the notification center.
    @discardableResult
    func deliver(now: String?) -> [UNNotificationRequest] {
        show(try? device.deliverReminders(now: now))
    }

    /// What the core gave: shown, if this process holds the right to give them.
    @discardableResult
    private func show(_ found: LumennaApp.DueReminders?) -> [UNNotificationRequest] {
        // The right is the device's to give one process at a time: taken here when free, and
        // while another holds it, nothing is given.
        guard let found else { return [] }
        holding = !found.elsewhere
        guard holding else { return [] }
        last = Date()
        let requests = Self.requests(found)
        Reminders.giveCategories(for: found.due, to: centre) { [centre] in centre.schedule(requests) { _ in } }
        return requests
    }

    /// Each firing shown now, then what was missed as one notification of its own.
    static func requests(_ found: LumennaApp.DueReminders) -> [UNNotificationRequest] {
        var requests = found.due.map { reminder in
            UNNotificationRequest(identifier: Reminders.identifier(reminder), content: Reminders.content(reminder), trigger: nil)
        }
        if !found.missedSummary.isEmpty {
            let content = UNMutableNotificationContent()
            content.body = found.missedSummary
            content.sound = .default
            requests.append(UNNotificationRequest(identifier: Reminders.missedIdentifier(found.missed), content: content, trigger: nil))
        }
        return requests
    }
}

/// Answers a reminder's buttons as the core does (`Device.answerReminder`), and opens what it is
/// about when it is chosen. Set as the notification center's delegate before launching finishes,
/// so a button pressed while the app was not running reaches it.
final class ReminderResponder: NSObject, UNUserNotificationCenterDelegate {
    private let device: LumennaApp.Device
    private let schedule: ReminderSchedule?
    private let open: (Launch) -> Void

    /// `schedule` is what the answer leaves to be armed again, where the system does the firing.
    init(device: LumennaApp.Device, schedule: ReminderSchedule? = nil, open: @escaping (Launch) -> Void) {
        self.device = device
        self.schedule = schedule
        self.open = open
    }

    /// In front, a reminder still shows and sounds, so a screen reader announces it as any
    /// notification.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list, .sound])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        let action = response.actionIdentifier
        DispatchQueue.main.async { [self] in
            answer(action, info: info, then: completionHandler)
        }
    }

    /// What one of a reminder's buttons does, or choosing the notification itself. `done` runs once
    /// what the answer left to fire has been handed over: told sooner, the system may suspend the
    /// app before a snooze is scheduled, or while the store is read for it.
    func answer(_ action: String, info: [AnyHashable: Any], then done: @escaping () -> Void = {}) {
        guard let firing = Reminders.firing(info) else { return done() }
        let button = Reminders.button(action)
        if button == Reminders.replan {
            open(.replan(key: firing.key, occurrence: firing.occurrence))
            return done()
        }
        guard let button else {
            if action == UNNotificationDefaultActionIdentifier {
                switch info["kind"] as? String {
                // The day's own: its energy check-in, or its briefing. What it opens is its target.
                case "day": open(.core(firing.target))
                case "task": open(.core("task:\(firing.target)"))
                default: open(.block(series: firing.target, day: firing.occurrence))
                }
            }
            return done()
        }
        do {
            let change = try device.answerReminder(button: button, firings: [firing])
            // Every view reads the store again, the schedule follows, and the watch sends it on.
            NotificationCenter.default.post(name: Core.changed, object: nil)
            Announcer.say(change.announcement, notices: change.notices)
        } catch {
            Announcer.say(error.sentence)
        }
        guard let schedule else { return done() }
        schedule.rearm(then: done)
    }
}
#endif
