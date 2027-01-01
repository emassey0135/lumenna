import Combine
import LumennaApp
import SwiftUI
import UIKit

/// A place's tasks, with a filter field above them, the trash, or every block series (Blocks):
/// the app's list
/// (`ViewModel.list`) while this screen shows its place, which it opens as it comes to the front.
///
/// The first of the iPhone's lists in SwiftUI, which VoiceOver, the audits and every test judged
/// as the UIKit list was: each row says its title, then the rest of its line, its
/// folding and its level; its primary actions are its swipes, Mark Done from the leading edge,
/// the rest and Expand or Collapse from the trailing, every other one an accessibility action,
/// and all of them in its context menu. VoiceOver goes to the row in hand only when the app
/// moved it, and where VoiceOver goes is the app's row in hand.
struct TaskListScreen: View {
    @ObservedObject var model: TaskListModel
    @AccessibilityFocusState private var spoken: String?
    @FocusState private var typing: Bool
    /// What could finish the filter's last word, the app's.
    @State private var offered: LumennaApp.Completions?
    /// The list of what fits, open: the field's Show Completions action, its button, or Down.
    @State private var listing = false

    var body: some View {
        ScrollViewReader { scroller in
            WithTimeline(app: model.core.app, drawing: model.drawing, rows: model.timeline { scroller.scrollTo($0, anchor: .center) }) {
                List {
                    Section {
                        if model.filters {
                            TextField(QuickAddText.filter, text: $model.filter.oneLine(returned: found), prompt: Text(QuickAddText.filterHint), axis: .vertical)
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                                .focused($typing)
                                .accessibilityLabel(QuickAddText.filter)
                                .takesTouchesAround()
                                .onChange(of: model.filter) { _, text in complete(text) }
                                .accessibilityAction(named: CompletionWords.show) { showCompletions() }
                                .onKeyPress(.downArrow) {
                                    showCompletions()
                                    return .handled
                                }
                        }
                        // The readback: how the query was understood, and how many it found. A
                        // misread filter shows wrong results silently, and wrong results are invisible.
                        Text(model.readback)
                            .font(.footnote)
                            .foregroundStyle(Color.quietLabel)
                        if model.screenActions.contains(where: ScreenActionBar.moves) {
                            ScreenActionRow(actions: model.screenActions.filter(ScreenActionBar.moves), spread: true, run: { model.core.app.perform($0) }, trailing: {})
                                .buttonStyle(.borderless)
                        }
                    }
                    ForEach(model.shown) { row in
                        rowView(row)
                    }
                }
                .listStyle(.plain)
            }
            .navigationTitle(model.title)
            .toolbar {
                ToolbarItemGroup(placement: .keyboard) {
                    // What could finish the last word, the app's, above the keyboard.
                    if let offered, !offered.candidates.isEmpty {
                        ScrollView(.horizontal) {
                            HStack {
                                ForEach(offered.candidates, id: \.text) { candidate in
                                    Button(candidate.text) { insert(candidate, at: offered) }
                                        .accessibilityLabel(LumennaApp.candidateLine(candidate: candidate))
                                }
                                Button(CompletionWords.show) { showCompletions() }
                            }
                        }
                    }
                }
            }
            .sheet(isPresented: $listing) {
                CompletionList(offered: offered) { candidate in
                    listing = false
                    if let candidate, let offered { insert(candidate, at: offered) }
                }
            }
            .onChange(of: model.landed?.count) { _, _ in
                // The app moved the row in hand: VoiceOver goes there, once the row is drawn.
                guard let key = model.landed?.key else { return }
                scroller.scrollTo(key, anchor: .center)
                DispatchQueue.main.async { spoken = key }
            }
            .onChange(of: spoken) { _, key in
                if let key { model.moved(to: key) }
            }
            // Filter Tasks: the field takes focus as soon as it is on screen.
            .onChange(of: model.filterWanted && model.filters, initial: true) { _, wanted in
                guard wanted else { return }
                model.filterWanted = false
                typing = true
            }
        }
    }

    private func rowView(_ row: TaskListModel.Row) -> some View {
        let actions = row.actions
        // Split as every iPhone list splits them (`AppRowActions`), each listed once.
        let split = TaskListScreen.actions(of: row, blocks: model.blocks) { _ in }
        let leading = split.leading
        let folds = actions.filter { [.expand, .collapse].contains($0.kind) }
        let trailing = split.trailing
        let others = split.others
        let done = row.row.checked == true
        let detail = row.line?.detail ?? ""
        return Button {
            // The core's Open, as Return is on every app: a task's details (its form, which the
            // window opens beside the list), a block's Edit Block, a trashed task restored.
            model.key("open", on: row)
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                if model.checks(row.row) {
                    Image(systemName: done ? "checkmark.circle.fill" : "circle")
                        .foregroundStyle(done ? Color.accentColor : Color.quietLabel)
                }
                SwatchMark(swatch: row.row.swatch)
                EmojiMark(emoji: row.row.emoji)
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.row.title).strikethrough(done)
                    if !detail.isEmpty {
                        // Overdue is said in words as well as colour, never colour alone.
                        Text(detail)
                            .font(.subheadline)
                            .foregroundStyle(row.row.state.contains("overdue") ? Color.warningLabel : Color.quietLabel)
                    }
                }
                Spacer(minLength: 0)
            }
            // Depth shown by indentation, for sight only; VoiceOver hears it in words, where it
            // changes.
            .padding(.leading, CGFloat(row.row.depth) * 20)
            .contentShape(Rectangle())
        }
        .foregroundStyle(Color.primary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.row.title)
        .accessibilityValue(AppModel.spoken(detail: detail, expanded: row.row.expanded, level: row.item.level))
        .accessibilityHint(TaskListScreen.hint(of: row, in: model.place))
        // A section's heading, Upcoming's day or the report's heading is a heading, as the app
        // marks it, so VoiceOver's headings rotor steps through them.
        .accessibilityAddTraits(row.item.heading ? [.isButton, .isHeader] : .isButton)
        .accessibilityFocused($spoken, equals: row.id)
        .swipeActions(edge: .leading) {
            ForEach(leading, id: \.self) { action in
                Button(action.title) { model.run(action, on: row) }.tint(.green).listedOnce()
            }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            ForEach(trailing, id: \.self) { action in
                Button(action.title, role: action.destructive ? .destructive : nil) { model.run(action, on: row) }
                    .tint(folds.contains(action) ? Color.lumennaTint : nil)
                    .listedOnce()
            }
        }
        .accessibilityActions {
            // Only what is not swiped: the row's cell offers the swipe actions to VoiceOver.
            ForEach(others, id: \.self) { action in
                Button(action.title) { model.run(action, on: row) }
            }
        }
        .contextMenu {
            ForEach(actions, id: \.self) { action in
                Button(action.title, role: action.destructive ? .destructive : nil) { model.run(action, on: row) }
            }
        }
    }

    /// What activating a row does, for VoiceOver's hint: a task shows its details, a block of
    /// Blocks its every occurrence's form, and Upcoming's days and blocks are shown on their day;
    /// any other says what the core's Enter does to it (`keyRunsOn`): a project in Review opened,
    /// a trashed task restored, a section folded.
    static func hint(of row: TaskListModel.Row, in place: LumennaApp.Place) -> String {
        switch (place, row.row.role) {
        case (.blocks, _): Wording.editsEveryOccurrence
        case (.upcoming, "group"): Wording.showsTheDay
        case (.upcoming, "block"): Wording.showsItOnItsDay
        case (_, "task") where place != .trash: Wording.showsDetails
        default: LumennaApp.keyRunsOn(id: "open", offered: row.actions)?.title ?? ""
        }
    }

    /// A row's actions as the list offers them (`AppRowActions`): a task's Mark Done swiped from
    /// the leading edge, the other primary ones and Expand or Collapse from the trailing, the
    /// rest as accessibility actions, every one in the context menu.
    static func actions(
        of row: TaskListModel.Row, blocks: Bool = false, run: @escaping (LumennaApp.Offered) -> Void
    ) -> AppRowActions<LumennaApp.Offered> {
        AppRowActions(actions: row.actions, doneLeads: !blocks, run: run)
    }

    /// Done with the filter: typing in it is silent, and finishing it says what it found.
    private func found() {
        typing = false
        // What the last letter typed found, which is still on its way.
        model.core.app.whenStill { Announcer.say(model.readback, from: model.core.app) }
    }

    private func showCompletions() {
        complete(model.filter)
        listing = true
    }

    private func complete(_ text: String) {
        offered = try? model.core.app.complete(text, cursor: UInt32(text.utf8.count), syntax: .filter)
    }

    private func insert(_ candidate: LumennaApp.Candidate, at offered: LumennaApp.Completions) {
        model.filter = CompletionText.insert(candidate.text, into: model.filter, start: offered.start, end: offered.end).text
    }
}

/// The SwiftUI list in the UIKit shell: the bars, the keyboard's commands and a task's own
/// screen are UIKit's, as for every screen.
final class TaskListViewController: UIHostingController<TaskListScreen> {
    private let core: Core
    private let model: TaskListModel
    var place: LumennaApp.Place { model.place }
    private var observer: NSObjectProtocol?

    init(core: Core, place: LumennaApp.Place) {
        self.core = core
        let model = TaskListModel(core: core, place: place)
        self.model = model
        super.init(rootView: TaskListScreen(model: model))
        title = model.title
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: core.app, queue: .main) { [weak self] _ in
            guard let self else { return }
            if self.title != self.model.title { self.title = self.model.title }
        }
        // A row's action that took the app to another place (Upcoming's Show the Day): the
        // window shows it, as it does a launch's.
        model.left = { [weak self] _ in
            (self?.view.window?.rootViewController as? PlaceFollowing)?.showAppPlace()
        }
        // The place's own actions, the core's, in the bar: Undo and Redo, New Task or New Block,
        // and the rest (the filter, New Project Inside) in its Place Actions menu.
        actions = model.$screenActions.removeDuplicates().sink { [weak self] actions in
            guard let self else { return }
            ScreenActionBar.place(actions, in: self.navigationItem, menu: true) { [weak self] action in self?.perform(action) }
        }
    }

    private var actions: AnyCancellable?

    /// One of the place's own actions: Undo Typing where a field has typing to undo, the filter
    /// field put in hand, and every other the core's, quick add coming up over the list where
    /// it opened the app's line.
    func perform(_ action: LumennaApp.ScreenAction) {
        guard !ScreenActionBar.undoesTyping(action) else { return }
        core.app.perform(action, shell: { [weak self] id in
            if id == "filter" { self?.focusFilter() }
        }, lineOpened: { [weak self] in
            // Unless quick add is up already: the line is the one it shows.
            guard self?.presentedViewController == nil else { return }
            self?.presentQuickAdd()
        })
    }

    @available(*, unavailable)
    required dynamic init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        model.appear()
    }

    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        hasAppeared = true
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        takeKeyboardCommands()
        offerRotors()
    }

    /// VoiceOver's Overdue rotor, from one overdue task to the next (`RowRotor`), on the list
    /// and the view holding it: VoiceOver collects a rotor from any container above its row.
    private func offerRotors() {
        guard place != .trash, place != .blocks, place != .report, place != .weeks else { return }
        let model = model
        let overdue = RowRotor.make(
            Wording.overdue, in: self,
            rows: { model.shown.map(\.id) },
            wanted: { index in model.shown.indices.contains(index) && model.shown[index].row.state.contains("overdue") },
            current: { model.focus },
            landed: { model.moved(to: $0) }
        )
        view.accessibilityCustomRotors = [overdue]
        RowRotor.list(in: view)?.accessibilityCustomRotors = [overdue]
    }

    @objc func undoChange() { undoInStore(core) }
    @objc func redoChange() { redoInStore(core) }

    /// Whether the app's place is this one, and it has drawn what the core offers there.
    private var drawn: Bool { model.here && !model.screenActions.isEmpty }

    /// Whether the place has the core's screen action `id` of its own (New Task, Filter Tasks),
    /// and is on the screen, where quick add can come up over it and its filter take focus.
    func offers(_ id: String) -> Bool {
        viewIfLoaded?.window != nil && drawn && model.screenActions.contains { $0.id == id }
    }

    /// Whether it has ever been on the screen: one just made to be opened is on its way there.
    private(set) var hasAppeared = false

    /// Hands `then` the task list in `front` if it `offers` the action `id`, else nil, for a
    /// command that acts on the place shown, or on Tasks where that has nothing for it. A place
    /// just chosen is waited for, `coming` saying a list is still on its way to the screen: a key
    /// pressed while a project slides in, or before the app's list for it is drawn, is meant for
    /// the project. `front` is asked again at each look, so whatever has come to the front
    /// meanwhile is what answers. One that has not come by `until` is not waited for longer: the
    /// command then does what it does with none in front, rather than nothing.
    static func inFront(
        offering id: String, app: AppModel, until: Date = Date(timeIntervalSinceNow: 10), front: @escaping () -> UIViewController?,
        coming: @escaping (TaskListViewController) -> Bool, then: @escaping (TaskListViewController?) -> Void
    ) {
        guard let list = front() as? TaskListViewController else { return then(nil) }
        if list.offers(id) { return then(list) }
        guard Date() < until, coming(list) || (!list.drawn && !app.isStill) else { return then(nil) }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
            inFront(offering: id, app: app, until: until, front: front, coming: coming, then: then)
        }
    }

    /// Quick add, or in Blocks the block form for a new one: the keyboard's New Task.
    @objc func addTask() {
        guard place != .trash, place != .report else { return }
        guard place != .blocks else { return core.app.send(.block(.new(start: nil, minutes: nil))) }
        presentQuickAdd()
    }

    /// Quick add over the list, on the app's line.
    private func presentQuickAdd() {
        let adding = QuickAddViewController(core: core)
        adding.closed = { [weak self] in self?.takeKeyboardCommands() }
        present(UINavigationController(rootViewController: adding), animated: true)
    }

    /// Puts the filter in hand: SwiftUI's focus, taken once the field is on screen. Kept until the
    /// app has said what the place has, which a list just made for it has yet to hear.
    func focusFilter() {
        model.filterWanted = true
    }

    // The Task menu's commands act on the row in hand, the app's (`KeyboardCommands`).
    override var canBecomeFirstResponder: Bool { true }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        switch action {
        case #selector(runOnTask(_:)): model.inHand != nil
        case #selector(filterTasks): model.filters
        case #selector(previousDay), #selector(nextDay), #selector(goToNow), #selector(goToDay):
            model.screenActions.contains(where: ScreenActionBar.moves)
        default: super.canPerformAction(action, withSender: sender)
        }
    }

    override func validate(_ command: UICommand) {
        super.validate(command)
        if model.inHand != nil { command.named(by: core.app.view.commands) }
    }

    /// The core's command on the row in hand, or the app says why it has none. The key that
    /// deletes is the core's Delete: Move to Trash, or Delete from Trash in the trash, never Erase
    /// Permanently.
    @objc func runOnTask(_ command: UICommand) {
        guard let row = model.inHand else { return }
        model.key(command.id == "trash-task" ? "delete" : command.id, on: row)
    }

    @objc func filterTasks() {
        focusFilter()
    }

    // The day's moves, which on Weeks and Months are the week's or the month's.
    @objc func previousDay() { core.app.key("previous-day") }
    @objc func nextDay() { core.app.key("next-day") }
    @objc func goToNow() { core.app.key("go-to-now") }
    @objc func goToDay() { core.app.key("go-to-day") }
}
