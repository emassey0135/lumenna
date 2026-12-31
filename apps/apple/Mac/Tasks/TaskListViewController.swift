import AppKit
import LumennaApp
import SwiftUI

/// A place's tasks, with the filter above them, the trash, or every block series (Blocks): the
/// app's list (`ViewModel.list`)
/// in SwiftUI, which is AppKit's own outline underneath, so VoiceOver hears each row's level and
/// expansion from it. The first of the Mac's lists in SwiftUI, judged by VoiceOver's own words
/// and every test as the AppKit outline was.
///
/// Rows nest as the app lists them, a parent folding by its own Expand or Collapse; the
/// selection is the app's row in hand, and moving it is the person's move; Space, Delete and
/// Return are the row's own actions of those kinds, and its context menu every one of them. A
/// block's Return and double click are its Edit Block, the form for every occurrence.
struct MacTaskListScreen: View {
    @ObservedObject var model: TaskListModel
    /// Runs one of the place's own actions: the AppKit controller's, which has quick add's sheet.
    let run: (LumennaApp.ScreenAction) -> Void
    @FocusState private var listFocused: Bool
    @FocusState private var filterFocused: Bool

    typealias Node = OutlineNode<TaskListModel.Row>

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            // The place's own actions, the core's, in its order: New Task or New Block, Filter
            // Tasks, New Project Inside, New Section, Undo, Redo.
            ScreenActionRow(actions: model.screenActions, run: run)
                .padding(.horizontal, 12)
                .padding(.top, 12)
            if model.filters {
                // The filter language, which completes: a strip beneath, and a list on Down.
                CompletingLine(app: model.core.app, syntax: .filter, text: $model.filter) {
                    TextField(QuickAddText.filter, text: $model.filter, prompt: Text(QuickAddText.filterHint))
                        .accessibilityLabel(QuickAddText.filter)
                        .focused($filterFocused)
                        .onSubmit {
                            // Typing is silent; finishing the filter says what it found, then goes to it.
                            Announcer.say(model.readback, from: model.core.app)
                            listFocused = true
                        }
                }
                .padding(.horizontal, 12)
            }
            Text(model.readback)
                .font(.subheadline)
                .foregroundStyle(Color.quietLabel)
                .padding(.horizontal, 12)
            ScrollViewReader { scroller in
                WithTimeline(app: model.core.app, drawing: model.drawing, rows: model.timeline {
                    scroller.scrollTo($0)
                    listFocused = true
                }) {
                    List(selection: Binding(get: { model.focus }, set: { if let id = $0 {
                        // A row chosen takes the list's focus with it: a click selects a SwiftUI list's
                        // row without making the list first responder, and Space went elsewhere.
                        listFocused = true
                        model.moved(to: id)
                    } })) {
                        ForEach(Self.tree(model.rows)) { node in
                            NodeView(node: node, model: model)
                        }
                    }
                    .accessibilityLabel(model.title)
                    .focused($listFocused)
                    .contextMenu(forSelectionType: String.self) { ids in
                        if let id = ids.first, let shown = model.rows.first(where: { $0.id == id }) {
                            ForEach(shown.actions, id: \.self) { action in
                                Button(action.named) { model.run(action, on: shown) }
                            }
                        }
                    } primaryAction: { _ in
                        open()
                    }
                }
                .onChange(of: model.landed?.count) { _, _ in
                    // The app moved the row in hand: the outline scrolls to it, which the
                    // selection alone does not, so VoiceOver finds it on screen.
                    if let key = model.landed?.key { scroller.scrollTo(key) }
                }
            }
        }

        // Filter Tasks: the field takes focus as soon as it is on screen.
        .onChange(of: model.filterWanted && model.filters, initial: true) { _, wanted in
            guard wanted else { return }
            model.filterWanted = false
            filterFocused = true
        }
    }

    /// Space, Delete and Return on the row in hand (`ListKeys`): Space and Delete are the core's
    /// (Mark Done or Restore; Move to Trash or Delete from Trash, never Erase Permanently);
    /// Return opens it. Whether it took the key.
    func key(_ key: ListKey) -> Bool {
        guard let row = model.inHand else { return false }
        switch key {
        case .space:
            guard !model.blocks else { return false }
            model.core.app.key("toggle", on: row.id)
        case .returnKey:
            open()
        case .delete:
            model.core.app.key("delete", on: row.id)
        }
        return true
    }

    /// Return or a double click on the row in hand: the core's Open, a task's details beside
    /// the list (its form, which the window opens), a block's Edit Block, a trashed task restored.
    private func open() {
        if let row = model.inHand { model.key("open", on: row) }
    }

    /// The rows as the outline shows them, in its order.
    var shown: [String] {
        Outline.shown(Self.tree(model.rows)) { $0.row.expanded != false }
    }

    /// The app's rows as a tree, nested by depth.
    static func tree(_ rows: [TaskListModel.Row]) -> [Node] {
        Outline.tree(rows, id: \.id, depth: \.row.depth)
    }

    /// A row, and inside a disclosure group the rows beneath it, folded by its own action.
    private struct NodeView: View {
        let node: Node
        @ObservedObject var model: TaskListModel

        var body: some View {
            if node.children.isEmpty {
                RowLabel(row: node.row, model: model).tag(node.id)
            } else {
                DisclosureGroup(isExpanded: Binding(get: { node.row.row.expanded != false }, set: { open in
                    let kind: LumennaApp.ActionKind = open ? .expand : .collapse
                    if let fold = node.row.actions.first(where: { $0.kind == kind }) { model.run(fold, on: node.row) }
                })) {
                    ForEach(node.children) { child in
                        AnyView(NodeView(node: child, model: model))
                    }
                } label: {
                    RowLabel(row: node.row, model: model)
                }
                // A disclosure group makes its label a heading, which only the app's headings
                // are (a section's, Upcoming's day): a task with subtasks is a row like any
                // other, not "Test, heading, expanded".
                .accessibilityRemoveTraits(node.row.item.heading ? [] : .isHeader)
                .tag(node.id)
            }
        }
    }

    /// One task: a checkbox, the title, and the rest of its line beneath it.
    private struct RowLabel: View {
        let row: TaskListModel.Row
        @ObservedObject var model: TaskListModel

        var body: some View {
            let done = row.row.checked == true
            let detail = row.line?.detail ?? ""
            HStack(alignment: .top, spacing: 6) {
                if model.checks(row.row) {
                    // For a pointer alone, as the web's is: Space and the row's menu mark it done
                    // for everyone else, and its line says "completed" in words. Left in, the
                    // check box was said before the title, and differently on a row with
                    // subtasks than on one without.
                    Toggle(isOn: Binding(get: { done }, set: { _ in
                        model.key("mark-done", on: row)
                    })) { EmptyView() }
                    .toggleStyle(.checkbox)
                    .accessibilityHidden(true)
                }
                SwatchMark(swatch: row.row.swatch).padding(.top, 4)
                EmojiMark(emoji: row.row.emoji)
                VStack(alignment: .leading, spacing: 2) {
                    Text(row.row.title).strikethrough(done)
                    if !detail.isEmpty {
                        Text(detail)
                            .font(.subheadline)
                            .rowDetailColour(row.row.state.contains("overdue") ? .warningLabel : .quietLabel)
                    }
                }
            }
            // A group named by its whole line, as the phone says it: the title, then the rest
            // ("Test2, subtask, level 1"). As static text VoiceOver said its value alone and no
            // level or expansion; named by the title with the rest as its value, a row without
            // subtasks was said as "subtask". The level and whether it is expanded are the
            // outline's own to report. Found by its title (the identifier).
            .accessibilityElement(children: .contain)
            .accessibilityLabel(row.line?.text ?? row.row.title)
            // A heading as the app marks it, so VoiceOver's heading keys move between them;
            // one with nothing under it is no disclosure group to make it one.
            .accessibilityAddTraits(row.item.heading ? .isHeader : [])
            .accessibilityIdentifier(row.row.title)
        }
    }
}

/// The SwiftUI list in the main window's middle pane, hosted by a view that steps out of
/// VoiceOver's tree (`FlatHostingView`): left as a group, it was a nameless one around the list.
final class TaskListViewController: NSViewController {
    private let core: Core
    private let model: TaskListModel
    private let screen: MacTaskListScreen
    var place: LumennaApp.Place { model.place }
    var trash: Bool { model.trash }
    /// Whether the list has a filter to put in hand.
    var filters: Bool { model.filters }
    /// The row in hand, by its key.
    var inHand: String? { model.inHand?.id }

    init(core: Core, window: MainWindowController, place: LumennaApp.Place) {
        self.core = core
        let model = TaskListModel(core: core, place: place)
        self.model = model
        weak var host: TaskListViewController?
        screen = MacTaskListScreen(model: model, run: { action in host?.perform(action) })
        super.init(nibName: nil, bundle: nil)
        host = self
        title = model.title
    }

    /// One of the place's own actions: the filter field put in hand, and every other the core's,
    /// quick add's sheet coming up where it opened the app's line.
    func perform(_ action: LumennaApp.ScreenAction) {
        core.app.perform(action, shell: { [weak self] id in
            if id == "filter" { self?.focusFilter() }
        }, lineOpened: { [weak self] in
            self?.addTask()
        })
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override func loadView() {
        view = FlatHostingView(rootView: screen)
    }

    override func viewWillAppear() {
        super.viewWillAppear()
        model.appear()
    }

    /// The list's own table, AppKit's under SwiftUI's `List`: where focus goes as the pane
    /// appears and when F6 reaches it.
    override var preferredFirstResponder: NSView? { view.firstTable ?? view }

    /// Focus for the list at any click on it, and its keys.
    private var clicks: FocusOnClick?
    private var keys: ListKeys?

    override func viewDidAppear() {
        super.viewDidAppear()
        // Once SwiftUI has laid the list out: SwiftUI's own focus, asked for as the app
        // launches, went nowhere.
        view.whenTable { [weak self] table in
            guard let self else { return }
            if self.clicks == nil { self.clicks = FocusOnClick(in: self.view) }
            if self.keys == nil {
                self.keys = ListKeys(in: self.view) { [weak self] key, table in
                    guard let self else { return false }
                    table.inHand(shown: self.screen.shown) { self.model.moved(to: $0) }
                    return self.screen.key(key)
                }
            }
            table.takeFocusIfNowhere()
        }
    }

    func addTask() {
        guard let window = view.window, window.attachedSheet == nil else { return }
        QuickAddSheet.present(on: window, core: core)
    }

    /// Puts the filter in hand: SwiftUI's focus, taken once the field is on screen. Kept until the
    /// app has said what the place has, which a list just made for it has yet to hear.
    func focusFilter() {
        model.filterWanted = true
    }
}
