import Foundation
import LumennaApp
#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

/// The app itself (crates/app, through crates/ffi and BoltFFI), over this device's store:
/// what the screens draw, and where they send what the person does.
///
/// What is in hand, what is folded, which question is open and what to say are the app's; a
/// screen draws `view` with `lines` and sends events, and decides none of them. Every turn the
/// app leaves comes in on a thread of the app's own and is taken on the main thread, in order:
/// drawn — each screen showing it is told (`AppModel.shown`) — then said.
final class AppModel {
    /// Posted on the main thread once a turn is in `view`, for every screen showing it to draw.
    static let shown = Notification.Name("LumennaAppShown")

    /// The store, as the app's own connection holds it: what runs without the screens.
    let device: LumennaApp.Device
    private var app: LumennaApp.App!
    private let relay: Relay
    /// Which of the app's screens this draws (`App.sendOn`): 0, the first window's, but for a window opened
    /// beside it (`another`).
    let screen: UInt32

    #if os(iOS)
    /// The window drawing it, which a page or a file of its own goes over.
    weak var scene: UIWindowScene?
    /// The window the last of those was for.
    private(set) static weak var asking: UIWindowScene?
    #elseif os(macOS)
    /// The window drawing it, which a file of its own goes over.
    weak var window: NSWindow?
    #endif

    /// What to draw: the view model as the app last left it.
    private(set) var view: LumennaApp.ViewModel
    /// The view's lines, in this device's clock and words.
    private(set) var lines: LumennaApp.Lines
    private var seq: UInt32 = 0
    // Foundation's, named in full: the core has a record called `Timer` too.
    private var minutes: Foundation.Timer?
    /// Who asked for the file a turn makes next (an export, to save where the person chooses),
    /// and which request it was: one at a time, the latest asking.
    private var fileWanted: (request: Int, then: (LumennaApp.SaveFile) -> Void)?
    private var fileRequests = 0

    /// The app over the profile in `directory`, saying it runs `platform` in pairing.
    init(directory: URL, platform: String) throws {
        screen = 0
        relay = Relay()
        device = try LumennaApp.Device(directory: directory.path)
        #if !os(watchOS)
        // Calendar's, Contacts' and Reminders' data, which the core asks for once the person does.
        let held = DeviceData()
        device.readAppsWith(apps: held)
        // Weakly: the device keeps what it reads through.
        held.follow { [weak device] in device?.appsChanged() }
        #endif
        #if os(macOS)
        // Before the app starts, so its settings list them. A phone or a watch keeps nothing running to.
        device.runHooksWith(hands: HookHands())
        device.startHooks()
        #endif
        app = try LumennaApp.App(device: device, platform: platform, locale: Writing(), shell: relay)
        view = app.view()
        lines = app.lines()
        relay.draw(self)
        app.send(event: .clock(Clock.style))
        // Title Case, as Apple's platforms write buttons and menus.
        app.send(event: .capitals(.title))
        // What pairing's sentences call this device, which finds others on its network.
        app.send(event: .pairingAs(called: AppModel.thisDevice, nearby: true))
        // What settings depend on here: the iPhone and iPad save and pick files and keep their
        // scheduled backups in a folder beside the profile; the watch does neither. Neither has
        // an About of its own, so About is a settings page. The Mac does all of
        // it, and has its About box. Each opens a block's place in Apple's Maps.
        #if os(watchOS)
        app.send(event: .abilities(LumennaApp.Abilities(files: false, backupFolder: false, ownAbout: false, links: false, maps: .apple, claudeDesktop: false, calendars: false, contacts: false, reminders: false, draws: true, prints: false, browser: .nowhere, windows: false)))
        #elseif os(macOS)
        // The direct download carries `lum`, which Claude Desktop runs; the App Store edition has none.
        #if APP_STORE
        let claudeDesktop = false
        #else
        let claudeDesktop = true
        #endif
        app.send(event: .abilities(LumennaApp.Abilities(files: true, backupFolder: true, ownAbout: true, links: true, maps: .apple, claudeDesktop: claudeDesktop, calendars: true, contacts: true, reminders: true, draws: true, prints: true, browser: .toAPort, windows: true)))
        #else
        let windows = MainActor.assumeIsolated { UIApplication.shared.supportsMultipleScenes }
        app.send(event: .abilities(LumennaApp.Abilities(files: true, backupFolder: true, ownAbout: false, links: true, maps: .apple, claudeDesktop: false, calendars: true, contacts: true, reminders: true, draws: true, prints: true, browser: .toAnAppleApp, windows: windows)))
        #endif
        #if os(macOS)
        if ProcessInfo.processInfo.environment["LUMENNA_NO_SYNC"] != nil {
            // The UI tests' copy: syncing would listen on the network, and on a fresh machine
            // macOS then asks about local networks and incoming connections, over the window
            // under test.
            app.inFront(inFront: false)
        } else {
            // Resident, so in front for as long as it runs: the device's sync process, with no
            // daemon to set up. While it holds the device's endpoint it answers the command
            // surface, as the daemon would, so Emacs and the BTSpeak app reach it.
            app.serveCommands(
                app: LumennaApp.lumennaFor(system: "Mac"),
                deviceName: LumennaApp.deviceNamed(host: Host.current().localizedName ?? "", device: .mac)
            )
        }
        // Opening at login, which Settings offers in the core's words; told again as the app
        // comes to the front, since System Settings can change it meanwhile.
        app.send(event: LoginItem.offered)
        #endif
        // What a sync, the watch or another process wrote, the app takes in; and the minutes,
        // for what is now and due. A tick only looks whether the store or the minute moved.
        NotificationCenter.default.addObserver(forName: Core.changed, object: nil, queue: .main) { [weak self] _ in
            self?.app.tick()
        }
        minutes = Foundation.Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            self?.app.tick()
        }
        // The person changed the region or chose a 12- or 24-hour clock: every time is worded
        // again in it, the core's sentences and the lines alike.
        NotificationCenter.default.addObserver(forName: NSLocale.currentLocaleDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            Clock.localeChanged()
            self?.app.send(event: .clock(Clock.style))
        }
    }

    /// Another screen of `first`'s app, for a window of its own, on what it `shows` (`Turn.windows`): its place, row in hand,
    /// filter, question and forms are its own, while the store, the clock and syncing are the device's.
    private init(beside first: AppModel, showing shows: String) {
        device = first.device
        app = first.app
        relay = first.relay
        screen = relay.next()
        // A screen opens with the first event on it.
        app.sendOn(screen: screen, event: .window(shows))
        view = app.viewOn(screen: screen)
        lines = app.linesOn(screen: screen)
        relay.draw(self)
    }

    func another(showing shows: String) -> AppModel { AppModel(beside: self, showing: shows) }

    /// The first screen, for a window opened to show `shows` or brought back to it.
    func show(window shows: String) {
        send(.window(shows))
        view = app.viewOn(screen: screen)
        lines = app.linesOn(screen: screen)
    }

    /// The window drawing it is gone, and so is its screen, with whatever was open there. The first is kept:
    /// its window only hides.
    func close() {
        guard screen != 0, !closed else { return }
        closed = true
        relay.letGo(self)
        app.closeScreen(screen: screen)
    }

    /// The first screen, for a window other than the one that had it: with nothing left open on it.
    func startOver() {
        app.closeScreen(screen: screen)
        view = app.viewOn(screen: screen)
        lines = app.linesOn(screen: screen)
    }

    /// Whether its window has gone: an event sent after that would open its screen again.
    private var closed = false

    /// Sends what the person did.
    func send(_ event: LumennaApp.ShellEvent) {
        guard !closed else { return }
        lastSent = Date()
        app.sendOn(screen: screen, event: event)
    }

    /// When the person last did something, for telling their changes from arrivals.
    private(set) var lastSent = Date.distantPast

    /// Tells the app something of this device's own, not the person's doing: how opening at
    /// login stands. Not counted as theirs, so a change it brings is not taken for their edit.
    func tell(_ event: LumennaApp.ShellEvent) {
        guard !closed else { return }
        app.sendOn(screen: screen, event: event)
    }

    /// Goes where `launch` asks, then hands `then` the task whose details it opened, if any, once
    /// the app is still.
    func launch(_ launch: Launch, then: @escaping (String?) -> Void) {
        send(launch.event)
        whenStill { [weak self] in
            guard let self else { return }
            // Shown only if the app found it: one gone since is refused in the core's words.
            guard case let .core(asked) = launch, let task = view.details?.task.id else { return then(nil) }
            then((LumennaApp.linkLaunch(link: asked) ?? asked) == "task:\(task)" ? task : nil)
        }
    }

    /// What a widget or complication shows for the next `hours`, the core's, worded in this
    /// device's clock (`GlanceFile`). Safe off the main thread.
    func glance(hours: UInt32) throws -> [LumennaApp.GlanceEntry] {
        try app.glance(hours: hours)
    }

    /// What could go at `cursor` (UTF-8 bytes) in a line of `syntax` outside the app's own quick
    /// add: a filter.
    func complete(_ text: String, cursor: UInt32, syntax: LumennaApp.Syntax) throws -> LumennaApp.Completions {
        try app.complete(text: text, cursor: cursor, syntax: syntax)
    }

    /// The view as the app holds it this moment, ahead of any turn still on its way: for what
    /// must not act on a turn made before the person's last answer (the question open).
    var current: (view: LumennaApp.ViewModel, lines: LumennaApp.Lines) { (app.viewOn(screen: screen), app.linesOn(screen: screen)) }

    /// Sends `event`, which makes a file (an export), and hands that file to `then`, once. Asked
    /// again, the newer request is the one answered; and once the app is done with it without a
    /// file (it refused, and said why), nobody waits for one, so a later export never reaches an
    /// earlier handler.
    func file(from event: LumennaApp.ShellEvent, then: @escaping (LumennaApp.SaveFile) -> Void) {
        fileRequests += 1
        let request = fileRequests
        fileWanted = (request, then)
        send(event)
        whenStill { [weak self] in
            if self?.fileWanted?.request == request { self?.fileWanted = nil }
        }
    }

    /// The app came to the front or left it: it keeps the device in sync only while in front.
    func inFront(_ inFront: Bool) {
        app.inFront(inFront: inFront)
    }

    /// Takes in a change made elsewhere, or a new minute.
    func tick() {
        app.tick()
    }

    /// Whether the app is still: nothing with the store, and every turn drawn. Tests wait on it,
    /// as a person waits for the screen to settle.
    var isStill: Bool { relay.waiting == 0 && app.isStill() }

    /// Runs `then` on the main thread once the app is still: at once if it is, else as soon as
    /// it is found so, looking every 50 milliseconds. A form takes the app's values only then,
    /// since an answer for earlier typing would undo later typing; and the last turn's own
    /// notice can come while a tick of the store's is still under way, with no turn after it.
    func whenStill(_ then: @escaping () -> Void) {
        if isStill { return then() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.whenStill(then) }
    }

    fileprivate func take(_ turn: LumennaApp.Turn) {
        guard turn.seq > seq else { return }
        seq = turn.seq
        view = turn.view
        lines = turn.lines
        NotificationCenter.default.post(name: AppModel.shown, object: self)
        var files = turn.files
        if let wanted = fileWanted, let at = files.firstIndex(where: { $0.purpose == .keep }) {
            fileWanted = nil
            wanted.then(files.remove(at: at))
        }
        // Said after the screens have drawn and moved focus, queued behind what VoiceOver is
        // saying, so neither cuts the other off.
        for said in turn.said { Announcer.say(said, from: self) }
        #if os(iOS)
        if !turn.opening.isEmpty || !files.isEmpty { AppModel.asking = scene }
        #endif
        for opening in turn.opening {
            #if os(iOS)
            if let back = opening.back {
                MainActor.assumeIsolated { SignInPage.show(opening, back: back) { [weak self] in self?.tell(.cameBack($0)) } }
                continue
            }
            #endif
            Outside.open(opening, from: self)
        }
        #if !os(watchOS)
        for file in files { MainActor.assumeIsolated { FileOut.take(file, from: self) } }
        #endif
        for shows in turn.windows {
            #if os(macOS)
            MainActor.assumeIsolated { AppDelegate.shared?.openWindow(showing: shows) }
            #elseif os(iOS)
            MainActor.assumeIsolated { WindowPlace.open(shows, from: scene) }
            #endif
        }
        #if os(macOS)
        // What the person chose for opening at login: the system's to do, and the app told how
        // it went, which it says.
        if let on = turn.background { tell(LoginItem.set(on)) }
        #endif
    }
}

/// The app's turns, from its own thread onto the main one, in order, counted until drawn.
private final class Relay: LumennaApp.Shell, @unchecked Sendable {
    /// What draws each screen, by its number. The main thread's.
    private var models: [UInt32: Weak] = [:]
    private let lock = NSLock()
    private var handed = 0

    private struct Weak { weak var model: AppModel? }

    /// `model` draws its screen from now on.
    func draw(_ model: AppModel) { models[model.screen] = Weak(model: model) }

    func letGo(_ model: AppModel) { models[model.screen] = nil }

    /// A number no window has had: a turn still on its way for one that closed is drawn by none.
    func next() -> UInt32 {
        opened += 1
        return opened
    }
    private var opened: UInt32 = 0

    var waiting: Int { lock.withLock { handed } }

    func turn(turn: LumennaApp.Turn) {
        lock.withLock { handed += 1 }
        DispatchQueue.main.async { [weak self] in
            // Counted as drawn before it is shown, so what follows the last turn finds the
            // app still.
            self?.lock.withLock { self?.handed -= 1 }
            self?.models[turn.screen]?.model?.take(turn)
        }
    }
}

/// What a row's menus, swipes and keys need of an action: one offered whole (`Action`), or a
/// list row's in short (`Offered`), which the app runs whole for the row in hand.
protocol RowAction: Hashable {
    var kind: LumennaApp.ActionKind { get }
    var title: String { get }
    var sentence: String { get }
    var primary: Bool { get }
    var destructive: Bool { get }
    /// Whether it asks something before it runs: a menu item for it ends in "…" on the Mac.
    var asksFirst: Bool { get }
}

extension RowAction {
    /// Its name on a button or a menu item: the core's title, with "…" after it on the Mac where
    /// it asks something first, as `ScreenAction.named`.
    var named: String {
        #if os(macOS)
        asksFirst ? title + "…" : title
        #else
        title
        #endif
    }
}

extension LumennaApp.Action: RowAction {
    var asksFirst: Bool { question != .immediate }
}

extension LumennaApp.Offered: RowAction {
    var asksFirst: Bool { asks != .nothing }
}

extension AppModel {
    /// Runs one of a row's actions, in short, on the row `key` names: a row of the place shown,
    /// or of a list beside the main one (`side`: the places, a reminder list, the devices), so
    /// the change lands back in that list. The app puts the row in hand and runs its action
    /// whole as it has it now.
    func run(_ action: LumennaApp.Offered, on key: String, side: LumennaApp.Side? = nil) {
        act(action, on: side.map { .held(field0: $0, field1: key) } ?? .row(key))
    }

    /// Runs one of the actions offered on what `on` names: a row, the day, the details' task,
    /// the reminder list.
    func act(_ action: LumennaApp.Offered, on: LumennaApp.ActingOn) {
        send(.actOn(field0: on, field1: action))
    }

    /// A shared key pressed on the row `key` names (or held in `side`), by its id in the core's
    /// table: "delete", "toggle". What it runs is the core's (`keys::runs`), the same on every
    /// app, refused in the core's words where the row has none of it.
    func key(_ id: String, on key: String, side: LumennaApp.Side? = nil) {
        send(.keyOn(field0: side.map { .held(field0: $0, field1: key) } ?? .row(key), field1: id))
    }

    /// A command of the core's table (`keys::what_runs`) by its id: the row in hand's own action
    /// ("mark-done"), the day's ("plan-day"), or the app's ("go-today"), refused in the core's
    /// words where it has none. What each id runs is the core's, never a list of kinds here.
    func key(_ id: String) {
        send(.key(id))
    }

    /// How pairing's sentences name this device: "this iPhone", "this Mac", the core's.
    static var thisDevice: String { Wording.thisDevice }

    /// A row's speech after its title: its line's detail, whether what is under it is folded
    /// away, and the level where it changes from the row shown before — what a tree control
    /// would say by itself, and a list cell does not.
    static func spoken(detail: String?, expanded: Bool?, level: String?) -> String {
        LumennaApp.detailWithState(line: Line(title: "", detail: detail ?? "", text: "", braille: "", level: level), expanded: expanded)
    }
}

/// One row of a list drawn from the app: what identifies it to the app (the key it is held
/// by), how it reads, and what can be done to it, the app's.
struct AppItem: Hashable {
    var key: String
    var title: String
    var detail: String?
    var depth: UInt32 = 0
    /// What VoiceOver says after the title: the detail, then folding and the level.
    var spoken: String?
    /// Whether what is under it is shown, for a row with something under it.
    var expanded: Bool?
    /// "level 2", where the level changes from the row shown before.
    var level: String?
    /// A heading over the items under it, as the sidebar's Projects and Labels are.
    var heading = false
    var actions: [LumennaApp.Offered] = []
    /// Why it is offered, a line beneath and VoiceOver's hint, never its name.
    var reason: String?
    /// A project's, label's, saved filter's or colour's colour, drawn beside its name.
    var swatch: LumennaApp.Swatch?
    /// A project's emoji, drawn before its name and never said (`EmojiMark`).
    var emoji: String?
}

extension AppItem {
    /// A sidebar entry as a list shows it: its detail, the depth it is drawn at and, said after
    /// the detail, whether it is folded and its level where that changes (`SidebarEntry`'s
    /// `expanded` and `level`, the core's), its actions, its swatch and its emoji.
    init(entry: LumennaApp.SidebarEntry) {
        self.init(
            key: entry.key, title: entry.title, detail: entry.detail.isEmpty ? nil : entry.detail, depth: entry.depth,
            actions: entry.offered, swatch: entry.swatch, emoji: entry.emoji
        )
        spoken = AppModel.spoken(detail: entry.detail, expanded: entry.expanded, level: entry.level)
        expanded = entry.expanded
        level = entry.level
        if case .group = entry.kind { heading = true }
    }
}

extension LumennaApp.GroupScreen {
    /// Its places as a list shows them, those folded away left out, each with the level the
    /// core says against the others shown.
    var shown: [AppItem] {
        entries.filter { !$0.hidden }.map(AppItem.init(entry:))
    }
}

extension AppModel {
    /// The sidebar's rows as a list shows them, those folded away left out: the app's
    /// (`SidebarEntry`'s `hidden`, `expanded`, `level`).
    func sidebarItems() -> [AppItem] {
        view.sidebar.filter { !$0.hidden }.map(AppItem.init(entry:))
    }

    /// Where the iPhone and the watch put the places, the core's (`placeArrangement`): the
    /// iPhone's tabs, Browse's rows and each group's screen, and the watch's root list, from the
    /// sidebar the app shows now. An Apple Watch syncs only through its iPhone, so its list has
    /// no Sync Now (its own iPhone section says how syncing stands); the iPhone reads no `watch`.
    var arrangement: LumennaApp.Arrangement {
        LumennaApp.placeArrangement(sidebar: view.sidebar, watch: .throughItsPhone, capitals: .title)
    }

    /// One group's own screen, the core's: its heading, its places a level shallower, and what
    /// it says with none.
    func groupScreen(_ group: LumennaApp.SidebarGroup) -> LumennaApp.GroupScreen? {
        arrangement.groups.first { $0.group == group }
    }

    /// The sidebar entry held by `key`.
    func sidebarEntry(_ key: String) -> LumennaApp.SidebarEntry? {
        view.sidebar.first { $0.key == key }
    }
}
