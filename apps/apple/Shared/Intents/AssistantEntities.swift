import AppIntents
import CoreTransferable
import Foundation
import LumennaApp

// What Siri, Shortcuts and Apple Intelligence find and show: each thing an operation takes,
// built from the record the core answers with, and named in its words. An entity carries its
// record's identifier, which is what the operation is given back.

/// A day and time as the core sends them (`YYYY-MM-DD`, `HH:MM`), as a moment in this
/// device's time zone, for Shortcuts to compare and format; `later` days after that day, or before.
private func moment(_ day: String, _ time: String? = nil, later: Int = 0) -> Date? {
    let date = day.split(separator: "-").compactMap { Int($0) }
    guard date.count == 3 else { return nil }
    var components = DateComponents(year: date[0], month: date[1], day: date[2] + later)
    if let clock = time?.split(separator: ":").compactMap({ Int($0) }), clock.count == 2 {
        components.hour = clock[0]
        components.minute = clock[1]
    }
    return Clock.moment(components)
}

/// `entities` in the order the core's search found them for `text` (`Device.searchResults`),
/// those it did not find left out: what matches is the core's, as on every platform. `key`
/// names an entity as a document of `kind` names it.
private func found<Entity>(
    _ entities: [Entity], _ store: AssistantStore, _ text: String, _ kind: LumennaApp.SearchKind,
    by key: (Entity) -> String, _ named: (LumennaApp.SearchDocument) -> String
) -> [Entity] {
    store.found(text).filter { $0.kind == kind }.flatMap { document in entities.filter { key($0) == named(document) } }
}

// MARK: - Tasks

struct TaskEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Task"
    static let defaultQuery = TaskQuery()

    let id: String
    @Property(title: "Title") var title: String
    @Property(title: "Due") var due: Date?
    @Property(title: "Project") var project: String?
    @Property(title: "Section") var section: String?
    @Property(title: "Labels") var labels: [String]
    @Property(title: "Priority") var priority: Int
    @Property(title: "Done") var done: Bool
    @Property(title: "Notes") var notes: String
    @Property(title: "Estimate in Minutes") var estimate: Int?
    @Property(title: "Sitting Length in Minutes") var sittings: Int?
    /// The day it may be begun; one kept for someday has none, and says so in its states.
    @Property(title: "Starts") var start: Date?
    /// The day it must be done by.
    @Property(title: "Deadline") var deadline: Date?
    /// What it takes of the person's energy, `low`, `medium` or `high`; none when not rated.
    @Property(title: "Energy") var energy: String?
    /// How it repeats, in the core's words ("every weekday").
    @Property(title: "Repeats") var repeats: String?
    /// A repeating task's streak, in the core's words ("done 12 times running").
    @Property(title: "Streak") var streak: String?
    /// The person's own fields it has, each as an edit takes it: "Client=Acme".
    @Property(title: "Fields") var fields: [String]
    /// Its states, as the filter language names them: overdue, blocked, recurring, …
    @Property(title: "States") var states: [String]
    @Property(title: "Added") var added: Date?
    /// What a search shows under its name, the core's: when it is due, its project and labels.
    let line: String?
    /// The words a search finds it by beside its name: its notes, project and labels.
    let keywords: [String]
    /// What opening it hands the app (`ShellEvent.launch`), as its search document has it.
    let launch: String?

    /// A task as its search document has it (`SearchDocument.task`), the core's as the task
    /// stands, so no figure is older than its line; none for a document that is not a task's.
    init?(_ document: LumennaApp.SearchDocument) {
        guard let task = document.task else { return nil }
        id = String(document.id.dropFirst("task:".count))
        line = document.line.isEmpty ? nil : document.line
        keywords = document.keywords
        launch = document.launch
        title = document.title
        due = document.due.flatMap { moment($0, task.dueTime) }
        project = task.project
        section = task.section
        labels = task.labels
        priority = Int(task.priority)
        done = task.done
        notes = task.notes
        estimate = task.estimateMins.map(Int.init)
        sittings = task.sittingMins.map(Int.init)
        // A day, ISO; Someday is no day, and is said among its states.
        start = task.start.flatMap { moment($0) }
        deadline = task.deadline.flatMap { moment($0) }
        energy = task.energy
        repeats = task.repetition
        streak = task.streak
        fields = document.fields
        states = task.states
        added = Instant.parse(task.createdAt)
    }

    /// A task a glance names, by its identifier and title alone: what a widget's Mark Done hands
    /// Complete a Task, which gives the operation the identifier.
    init(glanced task: LumennaApp.GlanceTask) {
        self.init(id: task.id, title: task.title)
    }

    /// A task by its identifier and title alone.
    init(id: String, title: String) {
        self.id = id
        line = nil
        keywords = []
        launch = nil
        self.title = title
        due = nil
        project = nil
        section = nil
        labels = []
        priority = 0
        done = false
        notes = ""
        estimate = nil
        sittings = nil
        start = nil
        deadline = nil
        energy = nil
        repeats = nil
        streak = nil
        fields = []
        states = []
        added = nil
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: line.map { "\($0)" })
    }
}

/// Shortcuts' Find Tasks: each comparison it offers is a query in the filter language, so what
/// matches is the core's (`list_tasks`). A comparison the filter language has no form for is
/// not offered: a title alone (`search:` reads notes too), a priority above or below another,
/// a due date between two, an estimate, the states besides done. A due date, project or
/// energy left empty is the filter language's `no date`, `no project` or `no energy`; it has none for a section left
/// empty, which it refuses, saying why.
/// Names are quoted as the filter language reads a quoted name; a name holding a quotation mark
/// cannot be.
extension TaskQuery: EntityPropertyQuery {
    static let properties = QueryProperties {
        Property(\TaskEntity.$due) {
            LessThanComparator { "due before: \(Clock.isoDay($0))" }
            GreaterThanComparator { "due after: \(Clock.isoDay($0))" }
            EqualToComparator { $0.map { "due on: \(Clock.isoDay($0))" } ?? "no date" }
        }
        Property(\TaskEntity.$priority) {
            EqualToComparator { "p\($0)" }
            NotEqualToComparator { "!p\($0)" }
        }
        Property(\TaskEntity.$project) {
            EqualToComparator { $0.map { "#\"\($0)\"" } ?? "no project" }
            NotEqualToComparator { $0.map { "!#\"\($0)\"" } ?? "!no project" }
        }
        Property(\TaskEntity.$section) {
            EqualToComparator { inSection($0) }
            NotEqualToComparator { "!" + inSection($0) }
        }
        Property(\TaskEntity.$energy) {
            EqualToComparator { takingEnergy($0) }
            NotEqualToComparator { "!" + takingEnergy($0) }
        }
        Property(\TaskEntity.$labels) {
            ContainsComparator { "@\"\($0)\"" }
        }
        Property(\TaskEntity.$done) {
            EqualToComparator { $0 ? "completed" : "!completed" }
        }
    }

    /// Under a section of this name, in whichever project.
    static func inSection(_ name: String?) -> String {
        "/\"\(name ?? "")\""
    }

    /// Taking this much energy, or not rated.
    static func takingEnergy(_ level: String?) -> String {
        level.map { "energy: \($0)" } ?? "no energy"
    }

    static let sortingOptions = SortingOptions {
        SortableBy(\TaskEntity.$due)
        SortableBy(\TaskEntity.$priority)
        SortableBy(\TaskEntity.$title)
    }

    func entities(
        matching comparators: [String],
        mode: ComparatorMode,
        sortedBy: [EntityQuerySort<TaskEntity>],
        limit: Int?
    ) async throws -> [TaskEntity] {
        let query = comparators.map { "(\($0))" }.joined(separator: mode == .and ? " & " : " | ")
        var tasks = store.tasks(try store.assist("list_tasks", ["query": .text(query)]))
        // The order Shortcuts asks for, else the core's (most urgent first).
        for sort in sortedBy.reversed() {
            tasks = order(tasks, by: sort)
        }
        return limit.map { Array(tasks.prefix($0)) } ?? tasks
    }

    private func order(_ tasks: [TaskEntity], by sort: EntityQuerySort<TaskEntity>) -> [TaskEntity] {
        let ascending = sort.order == .ascending
        func ordered<Value: Comparable>(_ value: (TaskEntity) -> Value?) -> [TaskEntity] {
            // Stable, what has no value last either way.
            tasks.enumerated().sorted { a, b in
                switch (value(a.element), value(b.element)) {
                case let (x?, y?) where x != y: ascending ? x < y : x > y
                case (nil, _?): false
                case (_?, nil): true
                default: a.offset < b.offset
                }
            }.map(\.element)
        }
        switch sort.by {
        case \TaskEntity.$due: return ordered { $0.due }
        case \TaskEntity.$priority: return ordered { $0.priority }
        case \TaskEntity.$title: return ordered { $0.title.lowercased() }
        default: return tasks
        }
    }
}

/// A task as text, for Shortcuts' Use Model action, sharing and anything that takes words:
/// its title, then its notes.
extension TaskEntity: Transferable {
    static var transferRepresentation: some TransferRepresentation {
        ProxyRepresentation { (task: TaskEntity) in
            task.notes.isEmpty ? task.title : task.title + "\n\n" + task.notes
        }
    }
}

struct TaskQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    func entities(for identifiers: [TaskEntity.ID]) async throws -> [TaskEntity] {
        #if LUMENNA_WIDGETS && os(macOS) && !APP_STORE
        // The direct download's widget reaches no store: its Mark Done hands the identifier on
        // to the app (`WidgetRequests`), which is all it needs of the task.
        return identifiers.map { TaskEntity(id: $0, title: "") }
        #else
        return store.entities(identifiers)
        #endif
    }

    func entities(matching string: String) async throws -> [TaskEntity] {
        store.found(string).compactMap(TaskEntity.init)
    }

    /// The open tasks, most urgent first, as every list orders them.
    func suggestedEntities() async throws -> [TaskEntity] {
        store.tasks(try store.assist("list_tasks", ["query": .text("")]))
    }
}

// MARK: - Projects, labels and saved filters

/// A project, a label: each by the row the core lists it as.
private func rows(_ assisted: LumennaApp.Assisted, _ role: String) -> [LumennaApp.RowView] {
    guard case let .rows(rows) = assisted else { return [] }
    return rows.rows.filter { $0.role == role }
}

struct ProjectEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Project"
    static let defaultQuery = ProjectQuery()

    let id: String
    @Property(title: "Name") var name: String
    /// The person's own fields it has, each as an edit takes it: "Client=Acme".
    @Property(title: "Fields") var fields: [String]
    /// What the core says beside its name: how many tasks are in it.
    let value: String?
    /// What a platform's search has of it, the core's.
    let document: LumennaApp.SearchDocument?

    init(_ row: LumennaApp.RowView, found documents: [LumennaApp.SearchDocument] = []) {
        id = row.id
        value = row.value
        let document = documents.first { $0.id == "project:\(row.id)" }
        self.document = document
        name = row.title
        fields = document?.fields ?? []
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", subtitle: value.map { "\($0)" })
    }
}

struct ProjectQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    private func all() throws -> [ProjectEntity] {
        let documents = store.searchDocuments()
        return rows(try store.assist("list_projects"), "project").map { ProjectEntity($0, found: documents) }
    }

    func entities(for identifiers: [ProjectEntity.ID]) async throws -> [ProjectEntity] {
        try all().filter { identifiers.contains($0.id) }
    }

    func entities(matching string: String) async throws -> [ProjectEntity] {
        Self.matching(string, try all(), store)
    }

    /// Those of `all` the core's search finds for `text`.
    static func matching(_ text: String, _ all: [ProjectEntity], _ store: AssistantStore) -> [ProjectEntity] {
        found(all, store, text, .project, by: { "project:\($0.id)" }, \.id)
    }

    func suggestedEntities() async throws -> [ProjectEntity] {
        try all()
    }
}

struct LabelEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Label"
    static let defaultQuery = LabelQuery()

    let id: String
    @Property(title: "Name") var name: String
    let value: String?
    /// What a platform's search has of it, the core's.
    let document: LumennaApp.SearchDocument?

    init(_ row: LumennaApp.RowView, found documents: [LumennaApp.SearchDocument] = []) {
        id = row.id
        value = row.value
        document = documents.first { $0.id == "label:\(row.id)" }
        name = row.title
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", subtitle: value.map { "\($0)" })
    }
}

struct LabelQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    private func all() throws -> [LabelEntity] {
        let documents = store.searchDocuments()
        return rows(try store.assist("list_labels"), "label").map { LabelEntity($0, found: documents) }
    }

    func entities(for identifiers: [LabelEntity.ID]) async throws -> [LabelEntity] {
        try all().filter { identifiers.contains($0.id) }
    }

    func entities(matching string: String) async throws -> [LabelEntity] {
        Self.matching(string, try all(), store)
    }

    /// Those of `all` the core's search finds for `text`.
    static func matching(_ text: String, _ all: [LabelEntity], _ store: AssistantStore) -> [LabelEntity] {
        found(all, store, text, .label, by: { "label:\($0.id)" }, \.id)
    }

    func suggestedEntities() async throws -> [LabelEntity] {
        try all()
    }
}

struct SavedFilterEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Saved Filter"
    static let defaultQuery = SavedFilterQuery()

    let id: String
    @Property(title: "Name") var name: String
    /// Its query in the filter language, which List Tasks takes.
    @Property(title: "Query") var query: String
    /// What a platform's search has of it, the core's.
    let document: LumennaApp.SearchDocument?

    init(_ filter: LumennaApp.FilterView, found documents: [LumennaApp.SearchDocument] = []) {
        id = filter.id
        document = documents.first { $0.id == "filter:\(filter.id)" }
        name = filter.name
        query = filter.query
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)", subtitle: "\(query)")
    }
}

struct SavedFilterQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    private func all() throws -> [SavedFilterEntity] {
        guard case let .filters(filters) = try store.assist("list_filters") else { return [] }
        let documents = store.searchDocuments()
        return filters.filters.map { SavedFilterEntity($0, found: documents) }
    }

    func entities(for identifiers: [SavedFilterEntity.ID]) async throws -> [SavedFilterEntity] {
        try all().filter { identifiers.contains($0.id) }
    }

    func entities(matching string: String) async throws -> [SavedFilterEntity] {
        Self.matching(string, try all(), store)
    }

    /// Those of `all` the core's search finds for `text`.
    static func matching(_ text: String, _ all: [SavedFilterEntity], _ store: AssistantStore) -> [SavedFilterEntity] {
        found(all, store, text, .filter, by: { "filter:\($0.id)" }, \.id)
    }

    func suggestedEntities() async throws -> [SavedFilterEntity] {
        try all()
    }
}

/// A block as the Blocks list has it, every day of it: what a platform's search indexes of
/// blocks, built from its search document alone.
struct BlockSeriesEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Block"
    static let defaultQuery = BlockSeriesQuery()

    /// Its search document's: `block:<series>`.
    let id: String
    @Property(title: "Title") var title: String
    /// The person's own fields it has, each as an edit takes it: "Client=Acme".
    @Property(title: "Fields") var fields: [String]
    let document: LumennaApp.SearchDocument

    init(_ document: LumennaApp.SearchDocument) {
        id = document.id
        self.document = document
        title = document.title
        fields = document.fields
    }

    /// The block's own identifier, which an operation takes: its document's without `block:`.
    var series: String {
        id.hasPrefix("block:") ? String(id.dropFirst("block:".count)) : id
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: document.line.isEmpty ? nil : "\(document.line)")
    }
}

struct BlockSeriesQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    private func all() -> [BlockSeriesEntity] {
        store.searchDocuments().filter { $0.kind == .block }.map(BlockSeriesEntity.init)
    }

    func entities(for identifiers: [BlockSeriesEntity.ID]) async throws -> [BlockSeriesEntity] {
        all().filter { identifiers.contains($0.id) }
    }

    func entities(matching string: String) async throws -> [BlockSeriesEntity] {
        store.found(string).filter { $0.kind == .block }.map(BlockSeriesEntity.init)
    }

    func suggestedEntities() async throws -> [BlockSeriesEntity] {
        all()
    }
}

// MARK: - Reminders

/// A reminder a task or a block has: what it is for, and when it goes off as its list says it.
struct ReminderEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Reminder"
    static let defaultQuery = ReminderQuery()

    let id: String
    @Property(title: "About") var about: String
    @Property(title: "When") var when: String
    /// Where it goes off, or that it is a default, the core's.
    let detail: String

    init(_ reminder: LumennaApp.ReminderView) {
        let line = LumennaApp.reminderLine(reminder: reminder, locale: Writing())
        id = reminder.id
        detail = line.detail
        about = reminder.about
        when = line.title
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(about)", subtitle: "\(when)")
    }
}

/// Offered, not searched: the core's search covers no reminder.
struct ReminderQuery: EntityQuery {
    @AppDependency private var store: AssistantStore

    func entities(for identifiers: [ReminderEntity.ID]) async throws -> [ReminderEntity] {
        let set = try await suggestedEntities()
        return identifiers.compactMap { id in set.first { $0.id == id } }
    }

    /// Every reminder set on a task or a block itself: a default is changed in settings alone.
    func suggestedEntities() async throws -> [ReminderEntity] {
        store.reminders(try store.assist("list_reminders"))
    }
}

// MARK: - The day

/// A block on a day, as the day lists it: its identifier is `<series>@<date>`, the date the
/// series' own by the clock it is held to.
struct BlockEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Block on a Day"
    static let defaultQuery = BlockQuery()

    let id: String
    /// The block (series) it is a day of.
    let series: String
    @Property(title: "Title") var title: String
    @Property(title: "Starts") var start: Date?
    @Property(title: "Ends") var end: Date?
    /// How many days one with no time of day lasts.
    @Property(title: "Lasts, in Days") var days: Int?
    @Property(title: "Place") var location: String?
    @Property(title: "Time to Get There, in Minutes") var travel: Int?
    @Property(title: "Link to Join") var link: URL?
    /// Its times as the core sends them, and the core's details: its length, its kind, now,
    /// the tasks in it.
    let times: String
    let details: [String]

    init(_ block: LumennaApp.PlanBlock) {
        id = block.id
        series = block.series
        times = LumennaApp.blockSpan(start: block.start, end: block.end, locale: Writing())
        details = block.details
        title = block.title
        days = block.days.map(Int.init)
        location = block.location
        travel = block.travelMins.map(Int.init)
        link = block.link.flatMap(URL.init(string:))
        // The day it starts here, which is not the one shown for one of last night's, nor always
        // the one its identifier names, the series' own by the clock it is held to. One with no time
        // of day has the day shown, whichever of its days that is (`day`, from 1).
        let first = 1 - Int(block.day ?? 1)
        let start = moment(block.date, block.start ?? "00:00", later: first)
        self.start = start
        // Its end is its start plus its minutes, across a change of clocks too; one with no time of
        // day ends with its last day.
        end = if let days = block.days {
            moment(block.date, later: first + Int(days))
        } else {
            start?.addingTimeInterval(TimeInterval(block.durationMins) * 60)
        }
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: "\(([times] + details).joined(separator: ", "))")
    }
}

extension LumennaApp.Plan {
    /// Its blocks, as entities.
    var blockEntities: [BlockEntity] {
        blocks.map(BlockEntity.init)
    }

    /// Every sitting in its blocks, as entities, in the day's order.
    var sittingEntities: [SittingEntity] {
        blocks.flatMap { block in block.assignments.map { SittingEntity($0, in: block) } }
    }
}

struct BlockQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore
    #if LUMENNA_WIDGETS
    // A widget has no Put a Task in a Block (it compiles Complete a Task alone): today's blocks.
    private let day: String? = nil
    #else
    /// The day Put a Task in a Block names, whose blocks it offers.
    @IntentParameterDependency<AssignIntent>(\.$date) private var assigning
    private var day: String? { assigning?.date }
    #endif

    private func offered() throws -> [BlockEntity] {
        try store.day(day)?.blockEntities ?? []
    }

    func entities(for identifiers: [BlockEntity.ID]) async throws -> [BlockEntity] {
        store.blocks(identifiers)
    }

    func entities(matching string: String) async throws -> [BlockEntity] {
        found(try offered(), store, string, .block, by: { "block:\($0.series)" }, \.id)
    }

    func suggestedEntities() async throws -> [BlockEntity] {
        try offered()
    }
}

/// A sitting: a task's place in a block, one session of work on it there.
struct SittingEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Sitting"
    static let defaultQuery = SittingQuery()

    let id: String
    /// The task it is a sitting of.
    let taskID: String
    @Property(title: "Task") var task: String
    @Property(title: "Block") var block: String
    @Property(title: "Running") var running: Bool
    @Property(title: "Minutes Worked") var minutes: Int
    /// The core's details: its status, its time, a capped timer.
    let details: [String]

    init(_ sitting: LumennaApp.PlanAssignment, in block: LumennaApp.PlanBlock) {
        id = sitting.id
        taskID = sitting.task
        details = sitting.details
        task = sitting.title
        self.block = block.title
        running = sitting.running
        minutes = Int(sitting.minutes)
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(task)", subtitle: "\(([block] + details).joined(separator: ", "))")
    }
}

struct SittingQuery: EntityStringQuery {
    @AppDependency private var store: AssistantStore

    func entities(for identifiers: [SittingEntity.ID]) async throws -> [SittingEntity] {
        // Today's first, where a timer is started, paused and stopped; then the days beside it.
        var found: [SittingEntity] = []
        for day in [nil, "yesterday", "tomorrow"] where !identifiers.allSatisfy({ id in found.contains { $0.id == id } }) {
            found += (try? store.day(day))?.sittingEntities ?? []
        }
        return identifiers.compactMap { id in found.first { $0.id == id } }
    }

    /// Today's sittings of the tasks the core's search finds.
    func entities(matching string: String) async throws -> [SittingEntity] {
        found(try await suggestedEntities(), store, string, .task, by: { "task:\($0.taskID)" }, \.id)
    }

    /// Today's sittings.
    func suggestedEntities() async throws -> [SittingEntity] {
        try store.day(nil)?.sittingEntities ?? []
    }
}

/// Today's sittings, what Pause and Stop may name: left out, they act on the one whose timer
/// runs, which the core finds as it acts rather than as the shortcut was set up.
struct TodaysSittings: DynamicOptionsProvider {
    @AppDependency private var store: AssistantStore

    func results() async throws -> [SittingEntity] {
        try store.day(nil)?.sittingEntities ?? []
    }
}

// MARK: - Planning

/// One of What Should I Work On?'s choices, with the reason it is offered.
struct ChoiceEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Choice"
    static let defaultQuery = ChoiceQuery()

    let id: String
    @Property(title: "Title") var title: String
    @Property(title: "Reason") var reason: String?
    let detail: String?

    init(_ choice: LumennaApp.Choice) {
        id = choice.id
        detail = choice.detail
        title = choice.title
        reason = choice.reason
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: (reason ?? detail).map { "\($0)" })
    }
}

/// Offered, not searched: the core's search covers no choice.
struct ChoiceQuery: EntityQuery {
    @AppDependency private var store: AssistantStore

    func entities(for identifiers: [ChoiceEntity.ID]) async throws -> [ChoiceEntity] {
        let offered = try store.choices().map(ChoiceEntity.init)
        return identifiers.compactMap { id in offered.first { $0.id == id } }
    }

    /// What it offers now, in its order.
    func suggestedEntities() async throws -> [ChoiceEntity] {
        try store.choices().map(ChoiceEntity.init)
    }
}

/// One change a replan of today proposes, named by its sentence. A replan is proposed afresh
/// whenever one is asked for, so a change is known again by what it does.
struct ReplanChangeEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Replan Change"
    static let defaultQuery = ReplanChangeQuery()

    let id: String
    @Property(title: "Change") var sentence: String
    let change: LumennaApp.ReplanChange

    init(_ change: LumennaApp.ReplanChange) {
        id = [change.kind, change.target, "\(change.fromStart)", "\(change.toStart)", "\(change.fromMins)", "\(change.toMins)", change.destination]
            .joined(separator: "|")
        self.change = change
        sentence = change.sentence
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(sentence)")
    }
}

struct ReplanChangeQuery: EntityQuery {
    @AppDependency private var store: AssistantStore

    func entities(for identifiers: [ReplanChangeEntity.ID]) async throws -> [ReplanChangeEntity] {
        let proposed = try await suggestedEntities()
        return identifiers.compactMap { id in proposed.first { $0.id == id } }
    }

    /// The changes proposed now.
    func suggestedEntities() async throws -> [ReplanChangeEntity] {
        try store.replan()?.changes.map(ReplanChangeEntity.init) ?? []
    }
}

/// One sitting a day plan proposes, named by its sentence and why.
struct ProposedSittingEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Proposed Sitting"
    static let defaultQuery = ProposedSittingQuery()

    let id: String
    @Property(title: "Sitting") var sentence: String
    @Property(title: "Reason") var reason: String?
    let sitting: LumennaApp.ProposedSitting
    /// The day whose plan proposes it, as an ISO date: its block's identifier names the series'
    /// own, which for a block held to another place's clock can be the day beside it.
    let day: String

    init(_ sitting: LumennaApp.ProposedSitting, on day: String) {
        id = [sitting.task, sitting.block, "\(sitting.minutes)"].joined(separator: "|")
        self.sitting = sitting
        self.day = day
        sentence = sitting.sentence
        reason = sitting.reason
    }

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(sentence)", subtitle: reason.map { "\($0)" })
    }
}

struct ProposedSittingQuery: EntityQuery {
    @AppDependency private var store: AssistantStore
    #if LUMENNA_WIDGETS
    // A widget has no Apply a Day Plan: today's plan.
    private let day: String? = nil
    #else
    /// The day Apply a Day Plan names, whose plan it offers.
    @IntentParameterDependency<ApplyDayPlanIntent>(\.$date) private var applying
    private var day: String? { applying?.date }
    #endif

    func entities(for identifiers: [ProposedSittingEntity.ID]) async throws -> [ProposedSittingEntity] {
        store.proposedSittings(identifiers)
    }

    /// The sittings proposed now for the day named, or today.
    func suggestedEntities() async throws -> [ProposedSittingEntity] {
        try store.dayPlan(day)?.sittingEntities ?? []
    }
}

extension AssistantStore {
    /// The blocks `ids` name, each as its day lists it.
    func blocks(_ ids: [BlockEntity.ID]) -> [BlockEntity] {
        named(ids, onTheDayOf: { $0 }) { (try? day($0))?.blockEntities ?? [] }
    }

    /// The sittings `ids` name, as their day's plan is proposed now.
    func proposedSittings(_ ids: [ProposedSittingEntity.ID]) -> [ProposedSittingEntity] {
        named(ids, onTheDayOf: { $0.split(separator: "|").dropFirst().first.map(String.init) ?? "" }) {
            (try? dayPlan($0))?.sittingEntities ?? []
        }
    }

    /// What each of `ids` names among what `on` finds on a day: the day its block's identifier
    /// (`<series>@<date>`) has, else the day before or after, which is where a block held to
    /// another place's clock can fall here.
    private func named<Entity: AppEntity>(
        _ ids: [String], onTheDayOf block: (String) -> String, _ on: (String) -> [Entity]
    ) -> [Entity] where Entity.ID == String {
        var days: [String: [Entity]] = [:]
        return ids.compactMap { id in
            guard let date = block(id).split(separator: "@").last.map(String.init), let day = Clock.day(date) else { return nil }
            for beside in [0, -1, 1] {
                guard let near = Calendar.current.date(byAdding: .day, value: beside, to: day).map(Clock.isoDay) else { continue }
                let found = days[near] ?? on(near)
                days[near] = found
                if let entity = found.first(where: { $0.id == id }) { return entity }
            }
            return nil
        }
    }
}

extension LumennaApp.DayPlan {
    /// Its sittings, as entities.
    var sittingEntities: [ProposedSittingEntity] { sittings.map { ProposedSittingEntity($0, on: date) } }
}
