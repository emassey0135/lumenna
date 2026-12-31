import Foundation
import LumennaApp

/// A place's tasks, or every block series, as the app lists them (`ViewModel.list`), for a SwiftUI list: every row with
/// its line, those folded away marked, the row in hand, and each time the app moves it.
///
/// The app decides what is listed and folded, which row is in hand after a change and what each
/// row offers; this follows it and reports the person's own moves (`moved(to:)`). The list opens
/// its place as it comes to the front, unless the app shows it already.
final class TaskListModel: ObservableObject {
    /// A row as the list draws it: the app's, and its line in this device's words.
    struct Row: Identifiable, Equatable {
        let item: LumennaApp.Item
        let line: LumennaApp.Line?
        /// What can be done to it, in short: its places among the list's own (`offered`).
        let actions: [LumennaApp.Offered]
        /// What names it in the list and to the app (`Item.key`), which has a row each for a task
        /// Upcoming shows on two days; `row.id` is the task's, for opening its details.
        var id: String { item.key }
        var row: LumennaApp.RowView { item.row }
    }

    let core: Core
    /// The place this list shows, as it was called when the list was made: compared by its
    /// identity (`isSame`), since its name can change under it.
    let place: LumennaApp.Place
    var trash: Bool { place == .trash }
    /// Whether this is the Blocks list, every block series, rather than tasks.
    var blocks: Bool { place == .blocks }
    /// Whether the list has a filter above it: wherever the core offers Filter Tasks among the
    /// place's own actions (`screenActions`), the field being how the filter is drawn.
    var filters: Bool { screenActions.contains { $0.id == "filter" } }
    /// Whether this is the Time Report: sums by week, project and label, no tasks.
    var report: Bool { place == .report }
    /// Whether its rows are tasks that can be checked off: not the trash's, nor Blocks', nor the
    /// Time Report's sums.
    var checks: Bool { !trash && !blocks && !report }
    /// Whether `row` has a checkbox: only one that can be checked off (`checked` set), never
    /// Upcoming's days and blocks.
    func checks(_ row: LumennaApp.RowView) -> Bool { checks && row.checked != nil }
    /// A row's action took the app to another place (Upcoming's Show the Day, to the day): a
    /// shell whose screens do not follow the app's place by themselves shows that place.
    var left: ((LumennaApp.Place) -> Void)?
    /// Every row, those folded away included (`hidden`): a tree draws them inside their
    /// collapsed parents, a flat list leaves them out.
    @Published private(set) var rows: [Row] = []
    /// How the query was understood and how many it found, or what is empty.
    @Published private(set) var readback = ""
    @Published private(set) var title: String
    /// What the place offers of its own beside its rows, the core's (`ViewModel.screenActions`),
    /// as the app last showed it here.
    @Published private(set) var screenActions: [LumennaApp.ScreenAction] = []
    /// Its week, month, quarter or year, the core's, where it is drawn (`WithTimeline`).
    @Published private(set) var drawing: LumennaApp.Drawing?
    /// The row in hand, the app's.
    @Published private(set) var focus: String?
    /// The row the app moved focus to, each time it moves it: a new `count` is a new move.
    @Published private(set) var landed: (key: String, count: Int)?
    /// Whether the filter is wanted in hand (Filter Tasks), until the field has taken focus.
    @Published var filterWanted = false
    /// The filter as typed, sent to the app as it changes.
    @Published var filter = "" {
        didSet { if !following, filter != oldValue { core.app.send(.filter(filter)) } }
    }

    /// Whether the filter is being set from the app's, not typed.
    private var following = false
    /// The app's landing count at the last look.
    private var landing: UInt32?
    private var observer: NSObjectProtocol?

    init(core: Core, place: LumennaApp.Place) {
        self.core = core
        self.place = place
        title = LumennaApp.placeTitle(place: place)
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: core.app, queue: .main) { [weak self] _ in
            self?.draw()
        }
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    /// Whether the app is showing this list's place: only then is its list this one's.
    var here: Bool { place.isSame(as: core.app.view.place) }

    /// Makes this list's place the app's, unless it is already. Coming back to it, from a
    /// task's details or another place, finds the row in hand and the filter it was left with:
    /// the app keeps them. Opening is the list coming to the front, which VoiceOver says itself:
    /// no landing.
    func appear() {
        // Only where neither the last turn drawn nor the app as it is now shows this place: a
        // place the app has just gone to (a launch, a task's reminder) is not opened again over
        // what was put in hand, and a pane the Mac's window made for a place the app has since
        // left (the first place, as the window opens on the day) does not pull the app back.
        if !here, !place.isSame(as: core.app.current.view.place) {
            core.app.send(.open(place))
            landing = nil
        }
        draw()
    }

    /// The app's list, while it shows this place.
    private func draw() {
        let view = core.app.view
        guard place.isSame(as: view.place), let list = view.list else { return }
        let lines = core.app.lines
        let rows = list.items.enumerated().map { index, item in
            Row(
                item: item,
                line: index < lines.list.count ? lines.list[index] : nil,
                actions: item.actions.compactMap { at in Int(at) < list.offered.count ? list.offered[Int(at)] : nil }
            )
        }
        if rows != self.rows { self.rows = rows }
        if readback != lines.readback { readback = lines.readback }
        if title != view.title { title = view.title }
        if screenActions != view.screenActions { screenActions = view.screenActions }
        if drawing != view.drawing { drawing = view.drawing }
        if focus != view.focus { focus = view.focus }
        if filters, filter != view.query, core.app.isStill {
            following = true
            filter = view.query
            following = false
        }
        let moved = landing.map { view.landing > $0 } ?? false
        landing = view.landing
        if moved, let key = view.focus { landed = (key, (landed?.count ?? 0) + 1) }
    }

    /// The rows a flat list shows: those not folded away.
    var shown: [Row] { rows.filter { !$0.item.hidden } }

    /// The person moved to a row: the app's row in hand, whose details show beside it.
    func moved(to id: String) {
        guard here, id != core.app.view.focus else { return }
        core.app.send(.focus(id))
        // In hand here at once: a key pressed straight after the move acts on this row, not on
        // the one the app's next turn has yet to replace.
        focus = id
    }

    /// Runs one of a row's actions, the app's: the row in hand, then the action, whose question
    /// the window's `AppQuestions` asks.
    func run(_ action: LumennaApp.Offered, on row: Row) {
        core.app.run(action, on: row.id)
        follow()
    }

    /// The core's command `id` on `row` ("open", "mark-done"): what it runs is the core's, or
    /// it says why the row has none.
    func key(_ id: String, on row: Row) {
        core.app.key(id, on: row.id)
        follow()
    }

    /// Once the app is still, the place it went on to from here, if it left this one.
    private func follow() {
        guard left != nil else { return }
        core.app.whenStill { [weak self] in
            guard let self, let shown = self.core.app.view.place, !shown.isSame(as: self.place) else { return }
            self.left?(shown)
        }
    }

    #if !os(watchOS)
    /// What its drawing does with its rows, `taken` what the list does once one is in hand.
    func timeline(taken: @escaping (String) -> Void) -> TimelineRows {
        let row = { [weak self] (key: String) in self?.rows.first { $0.id == key } }
        return TimelineRows(
            hold: { [weak self] key in
                self?.moved(to: key)
                taken(key)
            },
            open: { [weak self] key in if let row = row(key) { self?.key("open", on: row) } },
            offered: { row($0)?.actions ?? [] },
            run: { [weak self] action, key in if let row = row(key) { self?.run(action, on: row) } }
        )
    }
    #endif

    /// The row in hand, if it is listed.
    var inHand: Row? {
        focus.flatMap { focus in rows.first { $0.id == focus } }
    }
}
