import AppIntents
import Foundation
import LumennaApp

// One intent per assistant operation (`lumenna_records::assistant`, `assistantOperations()`),
// each running it through `Device.assist`: what Siri, Shortcuts, Spotlight and Apple
// Intelligence can do is what `lum mcp` can, in the same words. App Intents' metadata is read
// at build time, so each identifier, title, description, category and keyword is the table's
// as a literal; `AssistantIntentTests` compares every one with the table at run time.
//
// A parameter taking a task, a project, labels, a block, a sitting, a reminder or a choice takes the
// entity, and gives the operation its identifier (a project or label its name). An operation
// that asks first (`confirms`) puts the core's question to the person and goes ahead only on
// yes; one that applies a proposal proposes it afresh, says it, and asks before applying.

/// Every operation's intent, in the table's order: what the tests compare with the table.
let assistantIntents: [any OperationIntent.Type] = [
    ListTasksIntent.self, SearchTasksIntent.self, ShowTaskIntent.self, ShowDayIntent.self, ListUpcomingIntent.self, ShowPeriodIntent.self,
    ListBlocksIntent.self, ListProjectsIntent.self, ListSectionsIntent.self, ListLabelsIntent.self, ListSavedFiltersIntent.self,
    ListCalendarsIntent.self, ListCalendarEventsIntent.self,
    ListTemplatesIntent.self, ListRemindersIntent.self, WhatShouldIWorkOnIntent.self, ProposeReplanIntent.self, ShowTimerIntent.self, ShowReportIntent.self, LookAheadIntent.self,
    ProposeDayPlanIntent.self,
    AddTaskIntent.self, EditTaskIntent.self, CompleteTaskIntent.self, UncompleteTaskIntent.self,
    TrashTaskIntent.self, EraseTaskPermanentlyIntent.self, EraseEverythingDeletedIntent.self, RestoreTaskIntent.self,
    MoveTaskIntent.self, DuplicateIntent.self, NewFromTemplateIntent.self, SaveTemplateIntent.self,
    RenameTemplateIntent.self, DeleteTemplateIntent.self, ShowCalendarIntent.self, ShowCalendarsIntent.self, AddSectionIntent.self, EditProjectIntent.self, AddReminderIntent.self, EditReminderIntent.self,
    RemoveReminderIntent.self, EditBlockIntent.self, CancelBlockDayIntent.self, RestoreBlockDayIntent.self, AssignIntent.self,
    UnassignIntent.self, StartTimerIntent.self,
    PauseTimerIntent.self, StopTimerIntent.self, ToggleTimerIntent.self, StartOnIntent.self,
    ApplyReplanIntent.self, ApplyDayPlanIntent.self, CheckInEnergyIntent.self, ShowReviewIntent.self, MarkReviewedIntent.self,
    ReviewEveryIntent.self, ReconsiderTaskIntent.self, UndoIntent.self, RedoIntent.self,
]

/// What a write answers: the core's sentence.
private func said(_ assisted: LumennaApp.Assisted) -> some IntentResult & ProvidesDialog {
    .result(dialog: IntentDialog(said: assisted.said))
}

// MARK: - Tasks

struct ListTasksIntent: OperationIntent {
    static let persistentIdentifier = "list_tasks"
    static let title: LocalizedStringResource = "List Tasks"
    static let description: IntentDescription? = IntentDescription(
        "Lists tasks: by default every open task, most urgent first, subtasks under their task; or those a filter admits.",
        categoryName: "Tasks",
        searchKeywords: ["tasks", "to do", "overdue", "due"]
    )

    @Parameter(title: "Filter", description: "A filter in Lumenna's filter language, such as `overdue`, `today & #Work`, `@calls`, `#Work & /Errands` (a section), `p1`, `energy: low`, `client=Acme` (a field of the person's own), or `search: words`; empty for every open task.")
    var query: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[TaskEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier, ["query": .text(query ?? "")])
        return .result(value: store.tasks(listed), dialog: IntentDialog(said: listed.said))
    }
}

struct SearchTasksIntent: OperationIntent {
    static let persistentIdentifier = "search_tasks"
    static let title: LocalizedStringResource = "Search Tasks"
    static let description: IntentDescription? = IntentDescription(
        "Searches task titles and notes for words.",
        categoryName: "Tasks",
        searchKeywords: ["find", "search"]
    )

    @Parameter(title: "Words", description: "Words to search titles and notes for.")
    var text: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[TaskEntity]> & ProvidesDialog {
        let found = try store.assist(Self.persistentIdentifier, ["text": .text(text)])
        return .result(value: store.tasks(found), dialog: IntentDialog(said: found.said))
    }
}

struct ShowTaskIntent: OperationIntent {
    static let persistentIdentifier = "show_task"
    static let title: LocalizedStringResource = "Show a Task"
    static let description: IntentDescription? = IntentDescription(
        "One task whole: its fields, states, subtasks, what it waits for, its sittings and its history.",
        categoryName: "Tasks",
        searchKeywords: ["details", "notes"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity> & ProvidesDialog {
        let shown = try store.assist(Self.persistentIdentifier, ["id": .text(id.id)])
        return .result(value: store.entity(shown.task) ?? id, dialog: IntentDialog(said: shown.said))
    }
}

struct ListProjectsIntent: OperationIntent {
    static let persistentIdentifier = "list_projects"
    static let title: LocalizedStringResource = "List Projects"
    static let description: IntentDescription? = IntentDescription(
        "Every project, its subprojects under it.",
        categoryName: "Tasks",
        searchKeywords: ["projects"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[ProjectEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        let documents = store.searchDocuments()
        return .result(value: rows.rows.filter { $0.role == "project" }.map { ProjectEntity($0, found: documents) }, dialog: IntentDialog(said: listed.said))
    }
}

struct ListSectionsIntent: OperationIntent {
    static let persistentIdentifier = "list_sections"
    static let title: LocalizedStringResource = "List a Project's Sections"
    static let description: IntentDescription? = IntentDescription(
        "A project's sections, the headings its tasks sit under, in order, each with how many open tasks it holds.",
        categoryName: "Tasks",
        searchKeywords: ["sections", "headings"]
    )

    @Parameter(title: "Project", description: "The project, by name.")
    var project: ProjectEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[String]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier, ["project": .text(project.name)])
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        return .result(value: rows.rows.filter { $0.role == "section" }.map(\.title), dialog: IntentDialog(said: listed.said))
    }
}

struct ListLabelsIntent: OperationIntent {
    static let persistentIdentifier = "list_labels"
    static let title: LocalizedStringResource = "List Labels"
    static let description: IntentDescription? = IntentDescription(
        "Every label.",
        categoryName: "Tasks",
        searchKeywords: ["labels", "tags"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[LabelEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        let documents = store.searchDocuments()
        return .result(value: rows.rows.filter { $0.role == "label" }.map { LabelEntity($0, found: documents) }, dialog: IntentDialog(said: listed.said))
    }
}

struct ListSavedFiltersIntent: OperationIntent {
    static let persistentIdentifier = "list_filters"
    static let title: LocalizedStringResource = "List Saved Filters"
    static let description: IntentDescription? = IntentDescription(
        "Every saved filter, with its query.",
        categoryName: "Tasks",
        searchKeywords: ["filters", "views"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[SavedFilterEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .filters(filters) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        let documents = store.searchDocuments()
        return .result(value: filters.filters.map { SavedFilterEntity($0, found: documents) }, dialog: IntentDialog(said: listed.said))
    }
}

struct ListCalendarsIntent: OperationIntent {
    static let persistentIdentifier = "list_calendars"
    static let title: LocalizedStringResource = "List Calendars"
    static let description: IntentDescription? = IntentDescription(
        "Every calendar the person follows, each with whether it is shown, the sets it is in and when it was last read.",
        categoryName: "The Day",
        searchKeywords: ["calendars", "subscriptions", "feeds"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[String]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .calendars(calendars) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        return .result(value: calendars.calendars.map(\.name), dialog: IntentDialog(said: listed.said))
    }
}

struct ListCalendarEventsIntent: OperationIntent {
    static let persistentIdentifier = "list_calendar_events"
    static let title: LocalizedStringResource = "List a Calendar's Events"
    static let description: IntentDescription? = IntentDescription(
        "What is coming in a calendar the person follows, soonest first: each event at the next day it happens, and the tasks it gave that are not done.",
        categoryName: "The Day",
        searchKeywords: ["calendar", "events", "meetings", "assignments"]
    )

    @Parameter(title: "Calendar", description: "The calendar's name, as list_calendars has it.")
    var calendar: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[String]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier, ["calendar": .text(calendar)])
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        return .result(value: rows.rows.map(\.title), dialog: IntentDialog(said: listed.said))
    }
}

struct ListTemplatesIntent: OperationIntent {
    static let persistentIdentifier = "list_templates"
    static let title: LocalizedStringResource = "List Templates"
    static let description: IntentDescription? = IntentDescription(
        "Every template, each with whether it makes a task, a project or a block.",
        categoryName: "Tasks",
        searchKeywords: ["templates", "checklist", "routine"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[String]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .templates(templates) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        return .result(value: templates.templates.map(\.name), dialog: IntentDialog(said: listed.said))
    }
}

struct AddTaskIntent: OperationIntent {
    static let persistentIdentifier = "add_task"
    static let title: LocalizedStringResource = "Add a Task"
    static let description: IntentDescription? = IntentDescription(
        "Adds a task (or, from a line starting with `block`, a time block) from one quick-add line, and says how it read it.",
        categoryName: "Tasks",
        searchKeywords: ["new", "create", "remember", "capture", "remind"]
    )

    @Parameter(title: "Line", description: "A quick-add line, read as a person's would be: the title, then any of a due date or time (\"tomorrow at 3pm\", \"every weekday\"), a priority (p1 to p4), labels (@calls), a project (#Work, #\"Home Office\") and a section of it (/Errands), an estimate (30m), how long a sitting of it is (\"3h in 45m sittings\"), when it may be begun (\"from monday\", or \"someday\"), the day it must be done by (\"by friday\"), a field of the person's own (client=Acme), and after a `//` standing alone its notes, each further `//` a new line of them. A line starting with `block` makes a time block instead (\"block Deep work 9-11am weekdays\"). The answer says how it was read.")
    var text: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let added = try store.assist(Self.persistentIdentifier, ["text": .text(text)])
        return .result(value: store.entity(added.task), dialog: IntentDialog(said: added.said))
    }
}

struct EditTaskIntent: OperationIntent {
    static let persistentIdentifier = "edit_task"
    static let title: LocalizedStringResource = "Edit a Task"
    static let description: IntentDescription? = IntentDescription(
        "Changes a task's fields: only those given.",
        categoryName: "Tasks",
        searchKeywords: ["change", "rename", "reschedule", "due date"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity
    @Parameter(title: "Title", description: "A new title.")
    var title: String?
    @Parameter(title: "Due", description: "A date phrase (\"next monday\", \"in 3 days at 9am\"), or `none` to clear it.")
    var due: String?
    @Parameter(title: "Repeats", description: "A repetition (\"every monday\", \"every! 2 weeks\"), or `none` to stop it repeating.")
    var `repeat`: String?
    @Parameter(title: "Priority", description: "1 to 4, where 1 is highest.", inclusiveRange: (1, 4))
    var priority: Int?
    @Parameter(title: "Estimate", description: "How long it should take (\"45m\", \"1h30m\"), or `none`.")
    var estimate: String?
    @Parameter(title: "Sitting Length", description: "How long one sitting of it is (\"45m\"), for work better done in pieces: planning gives it a sitting at a time. `none` to plan it whole.")
    var sittings: String?
    @Parameter(title: "Starts", description: "When it may be begun, as a person says a day (\"next monday\"): until then it is left out of the lists and the planner. `someday` keeps it until it is given a date; `none` starts it now.")
    var start: String?
    @Parameter(title: "Deadline", description: "The day it must be done by (\"friday\"), or `none`.")
    var deadline: String?
    @Parameter(title: "Energy", description: "What it takes of the person's energy: `low`, `medium` or `high`, or `none` for not rated. Planning puts demanding work in their best hours and plans less on a day they are low.")
    var energy: String?
    @Parameter(title: "Emoji", description: "One emoji to draw beside its title (\"🎯\"), never read aloud, or `none` to take it off.")
    var emoji: String?
    @Parameter(title: "Notes", description: "Its notes, whole.")
    var notes: String?
    @Parameter(title: "Project", description: "The project to move it to, by name.")
    var project: ProjectEntity?
    @Parameter(title: "Labels", description: "Its labels, all of them, by name.")
    var labels: [LabelEntity]?
    @Parameter(title: "Fields", description: "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off.")
    var fields: [String]?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let changed = try store.assist(Self.persistentIdentifier, [
            "id": .text(id.id),
            "title": title.map(ArgumentValue.text),
            "due": due.map(ArgumentValue.text),
            "repeat": `repeat`.map(ArgumentValue.text),
            "priority": priority.map { .number(Int64($0)) },
            "estimate": estimate.map(ArgumentValue.text),
            "sittings": sittings.map(ArgumentValue.text),
            "start": start.map(ArgumentValue.text),
            "deadline": deadline.map(ArgumentValue.text),
            "energy": energy.map(ArgumentValue.text),
            "emoji": emoji.map(ArgumentValue.text),
            "notes": notes.map(ArgumentValue.text),
            "project": project.map { .text($0.name) },
            "labels": labels.map { .texts($0.map(\.name)) },
            "fields": fields.map(ArgumentValue.texts),
        ])
        return .result(value: store.entity(changed.task), dialog: IntentDialog(said: changed.said))
    }
}

struct UncompleteTaskIntent: OperationIntent {
    static let persistentIdentifier = "uncomplete_task"
    static let title: LocalizedStringResource = "Mark a Task Not Done"
    static let description: IntentDescription? = IntentDescription(
        "Marks a done task not done.",
        categoryName: "Tasks",
        searchKeywords: ["undone", "reopen"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let changed = try store.assist(Self.persistentIdentifier, ["id": .text(id.id)])
        return .result(value: store.entity(changed.task), dialog: IntentDialog(said: changed.said))
    }
}

struct MoveTaskIntent: OperationIntent {
    static let persistentIdentifier = "move_task"
    static let title: LocalizedStringResource = "Move a Task"
    static let description: IntentDescription? = IntentDescription(
        "Makes a task a subtask of another, moves it to a project or under a section of one, or makes it a task of its own.",
        categoryName: "Tasks",
        searchKeywords: ["subtask", "project", "move"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity
    @Parameter(title: "Parent Task", description: "A task to make it a subtask of, by identifier.")
    var parent: TaskEntity?
    @Parameter(title: "Project", description: "A project to move it to, by name.")
    var project: ProjectEntity?
    @Parameter(title: "A Task of Its Own", description: "True to make it a task of its own again, under no other.", default: false)
    var top: Bool
    @Parameter(title: "Section", description: "A section of its project to put it under, by name (Project/Section for another project's), or `none` to take it out of the one it is under.")
    var section: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let changed = try store.assist(Self.persistentIdentifier, [
            "id": .text(id.id),
            "parent": parent.map { .text($0.id) },
            "project": project.map { .text($0.name) },
            "top": top ? .flag(true) : nil,
            "section": section.map { .text($0) },
        ])
        return .result(value: store.entity(changed.task), dialog: IntentDialog(said: changed.said))
    }
}

struct DuplicateIntent: OperationIntent {
    static let persistentIdentifier = "duplicate"
    static let title: LocalizedStringResource = "Duplicate a Task, Project or Block"
    static let description: IntentDescription? = IntentDescription(
        "Copies a task with its subtasks, a project with its sections, tasks and the projects inside it, or a block, right after the original. Nothing in the copy is done or worked on.",
        categoryName: "Tasks",
        searchKeywords: ["copy", "duplicate", "again"]
    )

    @Parameter(title: "Task", description: "A task, by identifier. Give one of a task, a project and a block.")
    var task: TaskEntity?
    @Parameter(title: "Project", description: "A project, by name. Give one of a task, a project and a block.")
    var project: ProjectEntity?
    @Parameter(title: "Block", description: "A block, by identifier. Give one of a task, a project and a block.")
    var block: BlockSeriesEntity?
    @Parameter(title: "Day", description: "Of a block, the one day to copy, as a block of its own that happens once; every day still to come if left out.")
    var date: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "task": task.map { .text($0.id) },
            "project": project.map { .text($0.name) },
            "block": block.map { .text($0.series) },
            "date": date.map(ArgumentValue.text),
        ]))
    }
}

struct NewFromTemplateIntent: OperationIntent {
    static let persistentIdentifier = "new_from_template"
    static let title: LocalizedStringResource = "New from Template"
    static let description: IntentDescription? = IntentDescription(
        "Makes what a template holds: a task with its subtasks, a project with everything in it, or a block.",
        categoryName: "Tasks",
        searchKeywords: ["template", "new", "checklist", "routine"]
    )

    @Parameter(title: "Template", description: "The template's name, as list_templates has it.")
    var template: String
    @Parameter(title: "Day", description: "The day the first thing in it is for; everything after keeps its distance from that. Today if left out.")
    var date: String?
    @Parameter(title: "Project", description: "The project what it makes goes in; where it was saved from if left out.")
    var project: ProjectEntity?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "template": .text(template),
            "date": date.map(ArgumentValue.text),
            "project": project.map { .text($0.name) },
        ]))
    }
}

struct SaveTemplateIntent: OperationIntent {
    static let persistentIdentifier = "save_template"
    static let title: LocalizedStringResource = "Save as a Template"
    static let description: IntentDescription? = IntentDescription(
        "Saves a task with its subtasks, a project with everything in it, or a block as a template, to make again on other days.",
        categoryName: "Tasks",
        searchKeywords: ["template", "save", "reuse"]
    )

    @Parameter(title: "Task", description: "A task, by identifier. Give one of a task, a project and a block.")
    var task: TaskEntity?
    @Parameter(title: "Project", description: "A project, by name. Give one of a task, a project and a block.")
    var project: ProjectEntity?
    @Parameter(title: "Block", description: "A block, by identifier. Give one of a task, a project and a block.")
    var block: BlockSeriesEntity?
    @Parameter(title: "Day", description: "Of a block, the one day to save, as a block that happens once; the whole of it if left out.")
    var date: String?
    @Parameter(title: "Name", description: "What to call the template; the task's, project's or block's own name if left out.")
    var name: String?
    @Parameter(title: "Replace", description: "Whether to replace a template of that name; one there is refused otherwise. Ask the person first.")
    var replace: Bool?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "task": task.map { .text($0.id) },
            "project": project.map { .text($0.name) },
            "block": block.map { .text($0.series) },
            "date": date.map(ArgumentValue.text),
            "name": name.map(ArgumentValue.text),
            "replace": replace.map(ArgumentValue.flag),
        ]))
    }
}

struct RenameTemplateIntent: OperationIntent {
    static let persistentIdentifier = "rename_template"
    static let title: LocalizedStringResource = "Rename a Template"
    static let description: IntentDescription? = IntentDescription(
        "Gives a template another name.",
        categoryName: "Tasks",
        searchKeywords: ["template", "rename", "name"]
    )

    @Parameter(title: "Template", description: "The template's name, as list_templates has it.")
    var template: String
    @Parameter(title: "Name", description: "The new name, one no other template has.")
    var name: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["template": .text(template), "name": .text(name)]))
    }
}

struct DeleteTemplateIntent: OperationIntent {
    static let persistentIdentifier = "delete_template"
    static let title: LocalizedStringResource = "Delete a Template"
    static let description: IntentDescription? = IntentDescription(
        "Deletes a template. What was made from it stays.",
        categoryName: "Tasks",
        searchKeywords: ["template", "delete", "remove"]
    )

    @Parameter(title: "Template", description: "The template's name, as list_templates has it.")
    var template: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["template": .text(template)]))
    }
}

struct ShowCalendarIntent: OperationIntent {
    static let persistentIdentifier = "show_calendar"
    static let title: LocalizedStringResource = "Show or Hide a Calendar"
    static let description: IntentDescription? = IntentDescription(
        "Shows a calendar's events, or hides them everywhere, on every device. It is followed either way.",
        categoryName: "The Day",
        searchKeywords: ["calendar", "hide", "show"]
    )

    @Parameter(title: "Calendar", description: "The calendar's name, as list_calendars has it.")
    var calendar: String
    @Parameter(title: "Shown", description: "True to show its events, false to leave them out of the day, the plans and the reminders.")
    var shown: Bool

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["calendar": .text(calendar), "shown": .flag(shown)]))
    }
}

struct ShowCalendarsIntent: OperationIntent {
    static let persistentIdentifier = "show_calendars"
    static let title: LocalizedStringResource = "Show a Set of Calendars"
    static let description: IntentDescription? = IntentDescription(
        "Shows the calendars of one set and hides the rest, or shows every calendar.",
        categoryName: "The Day",
        searchKeywords: ["calendars", "set", "only", "focus"]
    )

    @Parameter(title: "Set", description: "The set's name, as list_calendars has it. Left out, every calendar is shown.")
    var set: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["set": set.map { .text($0) }]))
    }
}

struct AddSectionIntent: OperationIntent {
    static let persistentIdentifier = "add_section"
    static let title: LocalizedStringResource = "Add a Section"
    static let description: IntentDescription? = IntentDescription(
        "Adds a section to a project, after its others: a heading its tasks can sit under.",
        categoryName: "Tasks",
        searchKeywords: ["section", "heading", "new"]
    )

    @Parameter(title: "Project", description: "The project, by name.")
    var project: ProjectEntity
    @Parameter(title: "Name", description: "The section's name.")
    var name: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["project": .text(project.name), "name": .text(name)]))
    }
}

struct EditProjectIntent: OperationIntent {
    static let persistentIdentifier = "edit_project"
    static let title: LocalizedStringResource = "Edit a Project"
    static let description: IntentDescription? = IntentDescription(
        "Changes a project's name, colour, emoji or fields of the person's own: only those given.",
        categoryName: "Tasks",
        searchKeywords: ["rename", "colour", "color", "emoji", "project"]
    )

    @Parameter(title: "Project", description: "The project, by name.")
    var project: ProjectEntity
    @Parameter(title: "Name", description: "A new name.")
    var name: String?
    @Parameter(title: "Colour", description: "A colour of Lumenna's palette, by name (\"teal\", \"red\"), or `none` to take it away. It is drawn beside the name, never in place of it.")
    var colour: String?
    @Parameter(title: "Emoji", description: "One emoji to draw beside its name (\"📚\"), never read aloud, or `none` to take it off.")
    var emoji: String?
    @Parameter(title: "Fields", description: "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off.")
    var fields: [String]?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "project": .text(project.name),
            "name": name.map(ArgumentValue.text),
            "colour": colour.map(ArgumentValue.text),
            "emoji": emoji.map(ArgumentValue.text),
            "fields": fields.map(ArgumentValue.texts),
        ]))
    }
}

// MARK: - Reminders

struct ListRemindersIntent: OperationIntent {
    static let persistentIdentifier = "list_reminders"
    static let title: LocalizedStringResource = "List Reminders"
    static let description: IntentDescription? = IntentDescription(
        "The reminders a task or a block has, each with when it goes off and where: its own (`own`), or the defaults it takes from settings while it has none. With neither given, every reminder set on a task or a block itself.",
        categoryName: "Tasks",
        searchKeywords: ["reminders", "alerts", "notifications"]
    )

    @Parameter(title: "Task", description: "The task's identifier, for a task's reminders. Give this or `block`, not both.")
    var task: TaskEntity?
    @Parameter(title: "Block", description: "The block's identifier, for a block's reminders, which are every day's. Give this or `task`, not both.")
    var block: BlockSeriesEntity?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[ReminderEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier, ["task": task.map { .text($0.id) }, "block": block.map { .text($0.series) }])
        return .result(value: store.reminders(listed), dialog: IntentDialog(said: listed.said))
    }
}

struct AddReminderIntent: OperationIntent {
    static let persistentIdentifier = "add_reminder"
    static let title: LocalizedStringResource = "Add a Reminder"
    static let description: IntentDescription? = IntentDescription(
        "Gives a task or a block a reminder of its own. The first it has replaces the defaults it took from settings.",
        categoryName: "Tasks",
        searchKeywords: ["remind", "alert", "notify", "reminder"]
    )

    @Parameter(title: "When", description: "When it goes off: counted from a task's due time (\"30m before\", \"at due\", \"1h after\") or a block's start or end (\"5m before start\", \"at end\"), or a day and a time (\"tomorrow at 9am\"), the only kind for a task with no due date.")
    var when: String
    @Parameter(title: "Task", description: "The task's identifier, for a task's reminders. Give this or `block`, not both.")
    var task: TaskEntity?
    @Parameter(title: "Block", description: "The block's identifier, for a block's reminders, which are every day's. Give this or `task`, not both.")
    var block: BlockSeriesEntity?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "when": .text(when),
            "task": task.map { .text($0.id) },
            "block": block.map { .text($0.series) },
        ]))
    }
}

struct EditReminderIntent: OperationIntent {
    static let persistentIdentifier = "edit_reminder"
    static let title: LocalizedStringResource = "Change a Reminder"
    static let description: IntentDescription? = IntentDescription(
        "Changes when one of a task's or a block's own reminders goes off, which of the person's devices it goes off on, or both: only what is given. A default is not changed for one task or block alone: it is changed in settings, or a reminder added in the defaults' place.",
        categoryName: "Tasks",
        searchKeywords: ["reminder", "time", "earlier", "later", "device", "only on"]
    )

    @Parameter(title: "Reminder", description: "The identifier of a task's or a block's own reminder, whole, as `list_reminders` gives it.")
    var reminder: ReminderEntity
    @Parameter(title: "When", description: "When it goes off instead, as `add_reminder` takes it: \"1h before\", \"at end\", \"tomorrow at 9am\".")
    var when: String?
    @Parameter(title: "Devices", description: "`all` for every device, `only` and a device's name for that one alone, or `except` and a device's name for every other.")
    var devices: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "reminder": .text(reminder.id),
            "when": when.map(ArgumentValue.text),
            "devices": devices.map(ArgumentValue.text),
        ]))
    }
}

struct RemoveReminderIntent: OperationIntent {
    static let persistentIdentifier = "remove_reminder"
    static let title: LocalizedStringResource = "Remove a Reminder"
    static let description: IntentDescription? = IntentDescription(
        "Removes one of a task's or a block's own reminders. With its last one gone it takes the defaults from settings again; a default is not removed from one task or block alone.",
        categoryName: "Tasks",
        searchKeywords: ["reminder", "stop reminding", "delete"]
    )

    @Parameter(title: "Reminder", description: "The identifier of a task's or a block's own reminder, whole, as `list_reminders` gives it.")
    var reminder: ReminderEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["reminder": .text(reminder.id)]))
    }
}

// MARK: - The trash

struct TrashTaskIntent: OperationIntent {
    static let persistentIdentifier = "trash_task"
    static let title: LocalizedStringResource = "Move a Task to the Trash"
    static let description: IntentDescription? = IntentDescription(
        "Moves a task to the trash, from which `restore_task` brings it back.",
        categoryName: "The Trash",
        searchKeywords: ["delete", "remove", "trash"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["id": .text(id.id)]))
    }
}

struct RestoreTaskIntent: OperationIntent {
    static let persistentIdentifier = "restore_task"
    static let title: LocalizedStringResource = "Restore a Task"
    static let description: IntentDescription? = IntentDescription(
        "Brings a task back from the trash.",
        categoryName: "The Trash",
        searchKeywords: ["undelete", "bring back", "restore"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let changed = try store.assist(Self.persistentIdentifier, ["id": .text(id.id)])
        return .result(value: store.entity(changed.task), dialog: IntentDialog(said: changed.said))
    }
}

extension OperationIntent {
    /// Runs an operation that asks first: puts `question` to the person (else the question the
    /// core refuses with, unconfirmed) and runs it with `confirm` only once they say yes.
    func confirmed(_ store: AssistantStore, _ arguments: [String: ArgumentValue?], asking question: String?) async throws -> LumennaApp.Assisted {
        var asking = question
        if asking == nil {
            do {
                return try store.assist(Self.persistentIdentifier, arguments)
            } catch let refusal as AssistantRefusal {
                asking = refusal.sentence
            }
        }
        if let asking { try await askFirst(asking) }
        return try store.assist(Self.persistentIdentifier, arguments.merging(["confirm": .flag(true)]) { $1 })
    }
}

struct EraseTaskPermanentlyIntent: OperationIntent {
    static let persistentIdentifier = "erase_task_permanently"
    static let title: LocalizedStringResource = "Erase a Task Permanently"
    static let description: IntentDescription? = IntentDescription(
        "Erases a task in the trash permanently: from the history every device keeps, and with it the history of everything deleted before. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.",
        categoryName: "The Trash",
        searchKeywords: ["erase", "permanently", "forever"]
    )

    @Parameter(title: "Task", description: "The identifier of a task in the trash.")
    var id: TaskEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        // The question every client asks before this action, the core's.
        let action = try store.task(id.id)?.actions.first { $0.kind == .erasePermanently }
        var question: String?
        if case let .confirm(title, message, _) = action?.question { question = "\(title) \(message)" }
        return said(try await confirmed(store, ["id": .text(id.id)], asking: question))
    }
}

struct EraseEverythingDeletedIntent: OperationIntent {
    static let persistentIdentifier = "erase_everything_deleted"
    static let title: LocalizedStringResource = "Erase Everything Deleted"
    static let description: IntentDescription? = IntentDescription(
        "Erases everything deleted permanently: every task in the trash, and the history of everything ever deleted, on every device. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.",
        categoryName: "The Trash",
        searchKeywords: ["erase", "empty the trash", "permanently"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try await confirmed(store, [:], asking: nil))
    }
}

// MARK: - The day

struct ShowDayIntent: OperationIntent {
    static let persistentIdentifier = "day"
    static let title: LocalizedStringResource = "Show the Day"
    static let description: IntentDescription? = IntentDescription(
        "A day as it is lived: its blocks in time order, each with the tasks in it (its sittings), the free time between them, and where now falls.",
        categoryName: "The Day",
        searchKeywords: ["today", "schedule", "agenda", "blocks", "plan"]
    )

    @Parameter(title: "Day", description: "The day, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out.")
    var date: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[BlockEntity]> & ProvidesDialog {
        let day = try store.assist(Self.persistentIdentifier, ["date": date.map(ArgumentValue.text)])
        guard case let .plan(plan) = day else { return .result(value: [], dialog: IntentDialog(said: day.said)) }
        return .result(value: plan.blockEntities, dialog: IntentDialog(said: day.said))
    }
}

struct ListUpcomingIntent: OperationIntent {
    static let persistentIdentifier = "list_upcoming"
    static let title: LocalizedStringResource = "Show What Is Coming Up"
    static let description: IntentDescription? = IntentDescription(
        "The days ahead at once, today first: each day's blocks in time order, then the tasks due, starting or with their deadline that day.",
        categoryName: "The Day",
        searchKeywords: ["upcoming", "this week", "coming up", "ahead", "forecast"]
    )

    @AppDependency private var store: AssistantStore

    /// The tasks falling on the days ahead, in the listing's order, so a found task passes on to
    /// the next action; the days and their blocks are the listing's to say.
    func perform() async throws -> some IntentResult & ReturnsValue<[TaskEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        return .result(value: store.tasks(listed), dialog: IntentDialog(said: listed.said))
    }
}

struct ShowPeriodIntent: OperationIntent {
    static let persistentIdentifier = "list_period"
    static let title: LocalizedStringResource = "Show a Week, Month, Quarter or Year"
    static let description: IntentDescription? = IntentDescription(
        "A week, a month, a quarter or a year, a row to each of its days, weeks or months, each with how many blocks and tasks it holds.",
        categoryName: "The Day",
        searchKeywords: ["week", "month", "quarter", "year", "calendar", "how busy"]
    )

    @Parameter(title: "Which", description: "`week`, `month`, `quarter` or `year`; the one the person has Weeks and Months open on if left out.")
    var period: String?

    @Parameter(title: "Day", description: "A day in it, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out.")
    var date: String?

    @AppDependency private var store: AssistantStore

    /// What it holds in all, the core's sentence, then each of its days, weeks or months with what it
    /// holds, which pass on to the next action too.
    func perform() async throws -> some IntentResult & ReturnsValue<[String]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier, ["period": period.map(ArgumentValue.text), "date": date.map(ArgumentValue.text)])
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        let lines = rows.rows.map { [$0.title, $0.value].compactMap { $0 }.joined(separator: ", ") }
        return .result(value: lines, dialog: IntentDialog(said: ([listed.said] + lines).joined(separator: "\n")))
    }
}

struct ListBlocksIntent: OperationIntent {
    static let persistentIdentifier = "list_blocks"
    static let title: LocalizedStringResource = "List Blocks"
    static let description: IntentDescription? = IntentDescription(
        "Every time block, each with when it happens and how often.",
        categoryName: "The Day",
        searchKeywords: ["blocks", "routine", "schedule"]
    )

    @AppDependency private var store: AssistantStore

    /// Each block as the Blocks list has it, by its search document.
    func perform() async throws -> some IntentResult & ReturnsValue<[BlockSeriesEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        guard case let .rows(rows) = listed else { return .result(value: [], dialog: IntentDialog(said: listed.said)) }
        let documents = store.searchDocuments().filter { $0.kind == .block }
        // A row names its block's first day, `<series>@<date>`; a document its series.
        let series = rows.rows.filter { $0.role == "block" }.compactMap { $0.id.split(separator: "@").first.map(String.init) }
        let blocks = series.compactMap { series in documents.first { $0.id == "block:\(series)" } }
        return .result(value: blocks.map(BlockSeriesEntity.init), dialog: IntentDialog(said: listed.said))
    }
}

struct EditBlockIntent: OperationIntent {
    static let persistentIdentifier = "edit_block"
    static let title: LocalizedStringResource = "Edit a Block"
    static let description: IntentDescription? = IntentDescription(
        "Changes a block's title, start time, length, place, link, colour, emoji or fields of the person's own: only those given. For a block that repeats, all but its colour, its emoji, its fields and how many days it lasts need `date`, for that day alone, or `every_day`: ask the person which they mean. Those are always every day's.",
        categoryName: "The Day",
        searchKeywords: ["rename", "time", "length", "longer", "shorter", "all day", "place", "location", "travel", "link", "meeting", "colour", "color", "emoji", "block"]
    )

    /// Any block, as the Blocks list has it, not only a day's: which days change is said beside it.
    @Parameter(title: "Block", description: "The block's identifier, as the day or the list of blocks names it.")
    var block: BlockSeriesEntity
    @Parameter(title: "Title", description: "A new title.")
    var title: String?
    @Parameter(title: "Starts at", description: "A new time to start, such as \"9am\" or \"14:30\".")
    var at: String?
    @Parameter(title: "Length in Minutes", description: "How long it lasts, in minutes.")
    var minutes: Int?
    @Parameter(title: "Lasts, in Days", description: "For a block with no time of day: how many days it lasts, 1 for an all-day block. 0 gives it back its time of day, as a new time to start does.")
    var days: Int?
    @Parameter(title: "Place", description: "Where it is: a room, an address. `none` for nowhere.")
    var location: String?
    @Parameter(title: "Time to Get There, in Minutes", description: "How long it takes to get there, as the person says: kept free before it, with a reminder when to leave. 0 for none.")
    var travel_minutes: Int?
    @Parameter(title: "Link to Join", description: "The web address that joins a meeting, or a number to call (`tel:+15551234567`). `none` to take it off.")
    var link: String?
    @Parameter(title: "Only on This Day", description: "For a block that repeats: the one day that changes, the others staying as they are.")
    var date: String?
    @Parameter(title: "Every Day", description: "For a block that repeats: true to change every day it happens.", default: false)
    var every_day: Bool
    @Parameter(title: "Colour", description: "A colour of Lumenna's palette, by name (\"teal\", \"red\"), or `none` to take it away. It is drawn beside the name, never in place of it.")
    var colour: String?
    @Parameter(title: "Emoji", description: "One emoji to draw beside its title (\"☕\"), never read aloud, or `none` to take it off.")
    var emoji: String?
    @Parameter(title: "Fields", description: "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off.")
    var fields: [String]?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "block": .text(block.series),
            "title": title.map(ArgumentValue.text),
            "at": at.map(ArgumentValue.text),
            "minutes": minutes.map { .number(Int64($0)) },
            "days": days.map { .number(Int64($0)) },
            "location": location.map(ArgumentValue.text),
            "travel_minutes": travel_minutes.map { .number(Int64($0)) },
            "link": link.map(ArgumentValue.text),
            "date": date.map(ArgumentValue.text),
            "every_day": every_day ? .flag(true) : nil,
            "colour": colour.map(ArgumentValue.text),
            "emoji": emoji.map(ArgumentValue.text),
            "fields": fields.map(ArgumentValue.texts),
        ]))
    }
}

struct CancelBlockDayIntent: OperationIntent {
    static let persistentIdentifier = "cancel_block_day"
    static let title: LocalizedStringResource = "Cancel a Day of a Block"
    static let description: IntentDescription? = IntentDescription(
        "Cancels one day of a block that repeats, every other day staying as it is. `restore_block_day` brings it back.",
        categoryName: "The Day",
        searchKeywords: ["cancel", "skip", "day off", "block"]
    )

    @Parameter(title: "Block", description: "The block's identifier, as the day or the list of blocks names it.")
    var block: BlockSeriesEntity
    @Parameter(title: "Day", description: "The day to cancel, as a person says it (\"friday\", \"2026-11-03\").")
    var date: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["block": .text(block.series), "date": .text(date)]))
    }
}

struct RestoreBlockDayIntent: OperationIntent {
    static let persistentIdentifier = "restore_block_day"
    static let title: LocalizedStringResource = "Bring Back a Day of a Block"
    static let description: IntentDescription? = IntentDescription(
        "Puts one day of a block that repeats back as its other days are: a day cancelled (`day` lists those), or one whose title, time or length was changed alone.",
        categoryName: "The Day",
        searchKeywords: ["restore", "uncancel", "bring back", "block"]
    )

    @Parameter(title: "Block", description: "The block's identifier, as the day or the list of blocks names it.")
    var block: BlockSeriesEntity
    @Parameter(title: "Day", description: "The day to bring back, as a person says it (\"friday\", \"2026-11-03\").")
    var date: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["block": .text(block.series), "date": .text(date)]))
    }
}

struct AssignIntent: OperationIntent {
    static let persistentIdentifier = "assign"
    static let title: LocalizedStringResource = "Put a Task in a Block"
    static let description: IntentDescription? = IntentDescription(
        "Puts a task in a block, as a sitting: one session of work on it there.",
        categoryName: "The Day",
        searchKeywords: ["schedule", "block", "time block", "plan"]
    )

    @Parameter(title: "Task", description: "The task's identifier.")
    var task: TaskEntity
    @Parameter(title: "Block", description: "The block's identifier, as the day lists it.")
    var block: BlockEntity
    @Parameter(title: "Day", description: "The day, for a block that repeats; the block's own day otherwise.")
    var date: String?
    @Parameter(title: "Minutes", description: "How long the sitting is planned to take, in minutes.")
    var minutes: Int?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "task": .text(task.id),
            "block": .text(block.id),
            "date": date.map(ArgumentValue.text),
            "minutes": minutes.map { .number(Int64($0)) },
        ]))
    }
}

struct UnassignIntent: OperationIntent {
    static let persistentIdentifier = "unassign"
    static let title: LocalizedStringResource = "Take a Task out of a Block"
    static let description: IntentDescription? = IntentDescription(
        "Takes a sitting out of its block; the task itself stays.",
        categoryName: "The Day",
        searchKeywords: ["unschedule", "remove from block"]
    )

    @Parameter(title: "Sitting", description: "The sitting's identifier: a task's place in a block, as the day lists it.")
    var assignment: SittingEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["assignment": .text(assignment.id)]))
    }
}

// MARK: - Timers

struct ShowTimerIntent: OperationIntent {
    static let persistentIdentifier = "timer"
    static let title: LocalizedStringResource = "Show the Timer"
    static let description: IntentDescription? = IntentDescription(
        "What the timer is doing now: running, on which task, how long so far and how much of the sitting's planned length is left; else what `toggle_timer` would start, or why nothing would.",
        categoryName: "Timers",
        searchKeywords: ["timer", "running", "how long", "tracking", "time left", "countdown"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}

struct ShowReportIntent: OperationIntent {
    static let persistentIdentifier = "report"
    static let title: LocalizedStringResource = "Show the Time Report"
    static let description: IntentDescription? = IntentDescription(
        "What every sitting logged over the last four weeks, summed by week, by project and by label, each with the estimates of the tasks worked beside it.",
        categoryName: "Timers",
        searchKeywords: ["report", "time spent", "logged", "hours", "productivity", "estimates"]
    )

    @AppDependency private var store: AssistantStore

    /// What was logged in all, the core's sentence; the sums are the Time Report's place.
    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}

struct LookAheadIntent: OperationIntent {
    static let persistentIdentifier = "look_ahead"
    static let title: LocalizedStringResource = "Look Ahead"
    static let description: IntentDescription? = IntentDescription(
        "How full today and the next four weeks are (hours booked in blocks, hours free, hours of tasks due), which tasks would be late, and when each project and each task with subtasks would be done with the blocks as they are, with what holds it back. A forecast, only told: nothing is planned or changed.",
        categoryName: "Planning",
        searchKeywords: ["forecast", "workload", "how full", "when would it be done", "late", "briefing"]
    )

    @AppDependency private var store: AssistantStore

    /// The day's briefing and what would be late, the core's sentence; the rest is Looking Ahead's place.
    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}

struct StartTimerIntent: OperationIntent {
    static let persistentIdentifier = "start_timer"
    static let title: LocalizedStringResource = "Start a Timer"
    static let description: IntentDescription? = IntentDescription(
        "Starts, or resumes, a sitting's timer.",
        categoryName: "Timers",
        searchKeywords: ["start", "begin", "work on", "resume"]
    )

    @Parameter(title: "Sitting", description: "The sitting's identifier: a task's place in a block, as the day lists it.")
    var assignment: SittingEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["assignment": .text(assignment.id)]))
    }
}

struct PauseTimerIntent: OperationIntent {
    static let persistentIdentifier = "pause_timer"
    static let title: LocalizedStringResource = "Pause a Timer"
    static let description: IntentDescription? = IntentDescription(
        "Pauses a sitting's timer, keeping what it has logged: the timer running, unless a sitting is named. Refused when none runs.",
        categoryName: "Timers",
        searchKeywords: ["pause", "break"]
    )

    @Parameter(title: "Sitting", description: "The sitting's identifier, as the day lists it; the sitting whose timer runs when left out.", optionsProvider: TodaysSittings())
    var assignment: SittingEntity?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["assignment": assignment.map { .text($0.id) }]))
    }
}

struct StopTimerIntent: OperationIntent {
    static let persistentIdentifier = "stop_timer"
    static let title: LocalizedStringResource = "Stop a Timer"
    static let description: IntentDescription? = IntentDescription(
        "Stops a sitting's timer and logs its time: the timer running, unless a sitting is named. Refused when none runs.",
        categoryName: "Timers",
        searchKeywords: ["stop", "finish", "log time"]
    )

    @Parameter(title: "Sitting", description: "The sitting's identifier, as the day lists it; the sitting whose timer runs when left out.", optionsProvider: TodaysSittings())
    var assignment: SittingEntity?
    @Parameter(title: "Minutes", description: "The minutes to log instead of the timer's, when it ran on by mistake.")
    var minutes: Int?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, [
            "assignment": assignment.map { .text($0.id) },
            "minutes": minutes.map { .number(Int64($0)) },
        ]))
    }
}

struct ToggleTimerIntent: OperationIntent {
    static let persistentIdentifier = "toggle_timer"
    static let title: LocalizedStringResource = "Start or Stop the Timer"
    static let description: IntentDescription? = IntentDescription(
        "Presses the timer's one control: stops the timer running, or with none running starts on the first of What Should I Work On?'s choices, its timer running. `timer` says first which it would do.",
        categoryName: "Timers",
        searchKeywords: ["timer", "toggle", "start", "stop", "track time"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}

// MARK: - Planning

struct WhatShouldIWorkOnIntent: OperationIntent {
    static let persistentIdentifier = "what_should_i_work_on"
    static let title: LocalizedStringResource = "What Should I Work On?"
    static let description: IntentDescription? = IntentDescription(
        "What to work on now, ranked, each choice with the reason it is offered: in a block under way its own unfinished sittings, then its suggestions; in free time, what fits before the next block. Starting on one is `start_on`.",
        categoryName: "Planning",
        searchKeywords: ["next", "focus", "now", "suggest"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[ChoiceEntity]> & ProvidesDialog {
        let offered = try store.assist(Self.persistentIdentifier)
        guard case let .choices(choices) = offered else { return .result(value: [], dialog: IntentDialog(said: offered.said)) }
        return .result(value: choices.choices.map(ChoiceEntity.init), dialog: IntentDialog(said: offered.said))
    }
}

struct StartOnIntent: OperationIntent {
    static let persistentIdentifier = "start_on"
    static let title: LocalizedStringResource = "Start on a Choice"
    static let description: IntentDescription? = IntentDescription(
        "Starts on one of What Should I Work On?'s choices at once, its timer running: in the block under way, or in a block of its own in free time.",
        categoryName: "Planning",
        searchKeywords: ["start", "work on", "focus"]
    )

    @Parameter(title: "Choice", description: "The `id` of one of the choices What Should I Work On? offered.")
    var choice: ChoiceEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["choice": .text(choice.id)]))
    }
}

struct ProposeReplanIntent: OperationIntent {
    static let persistentIdentifier = "propose_replan"
    static let title: LocalizedStringResource = "Propose a Replan of Today"
    static let description: IntentDescription? = IntentDescription(
        "Proposes how to replan the rest of today, when the day has slipped: every change as a whole sentence. Nothing changes until `apply_replan` is given the ones the person accepted; say them to the person first.",
        categoryName: "Planning",
        searchKeywords: ["replan", "behind", "reschedule", "running late"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[ReplanChangeEntity]> & ProvidesDialog {
        let proposed = try store.assist(Self.persistentIdentifier)
        guard case let .replan(replan) = proposed else { return .result(value: [], dialog: IntentDialog(said: proposed.said)) }
        return .result(value: replan.changes.map(ReplanChangeEntity.init), dialog: IntentDialog(said: replan.said))
    }
}

struct ProposeDayPlanIntent: OperationIntent {
    static let persistentIdentifier = "propose_day_plan"
    static let title: LocalizedStringResource = "Propose a Plan for a Day"
    static let description: IntentDescription? = IntentDescription(
        "Proposes which tasks to put in each of a day's work blocks still to come, each with why. Nothing changes until `apply_day_plan` is given the sittings the person accepted.",
        categoryName: "Planning",
        searchKeywords: ["plan the day", "fill", "schedule"]
    )

    @Parameter(title: "Day", description: "The day, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out.")
    var date: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[ProposedSittingEntity]> & ProvidesDialog {
        let proposed = try store.assist(Self.persistentIdentifier, ["date": date.map(ArgumentValue.text)])
        guard case let .dayPlan(plan) = proposed else { return .result(value: [], dialog: IntentDialog(said: proposed.said)) }
        return .result(value: plan.sittingEntities, dialog: IntentDialog(said: plan.said))
    }
}

struct ApplyReplanIntent: OperationIntent {
    static let persistentIdentifier = "apply_replan"
    static let title: LocalizedStringResource = "Apply a Replan"
    static let description: IntentDescription? = IntentDescription(
        "Makes the replan changes the person accepted, as one change they can undo, and proposes again around what they turned down.",
        categoryName: "Planning",
        searchKeywords: ["replan", "accept"]
    )

    /// Left out, every change proposed. The proposal itself is the one the core makes now,
    /// which a person hears before anything changes.
    @Parameter(title: "Accepted", description: "Those of its `changes` the person accepted, each as it was proposed.")
    var accepted: [ReplanChangeEntity]?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let proposed = try store.assist("propose_replan")
        guard case let .replan(proposal) = proposed else { return .result(dialog: IntentDialog(said: proposed.said)) }
        let changes = accepted.map { $0.map(\.change) } ?? proposal.changes
        guard !changes.isEmpty else { return .result(dialog: IntentDialog(said: proposal.said)) }
        try await askFirst(changes == proposal.changes ? proposal.said : changes.map(\.sentence).joined(separator: "\n"))
        let applied = try store.assist(Self.persistentIdentifier, ["proposal": .replan(proposal), "accepted": .replanChanges(changes)])
        return .result(dialog: IntentDialog(said: applied.said))
    }
}

struct ApplyDayPlanIntent: OperationIntent {
    static let persistentIdentifier = "apply_day_plan"
    static let title: LocalizedStringResource = "Apply a Day Plan"
    static let description: IntentDescription? = IntentDescription(
        "Puts the sittings the person accepted into their blocks, as one change they can undo, and plans again around what they turned down.",
        categoryName: "Planning",
        searchKeywords: ["plan", "accept"]
    )

    /// The day whose plan the core proposes now, as Propose a Plan for a Day takes it.
    @Parameter(title: "Day", description: "The day, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out.")
    var date: String?
    /// Left out, every sitting proposed.
    @Parameter(title: "Accepted", description: "Those of its `sittings` the person accepted, each as it was proposed.")
    var accepted: [ProposedSittingEntity]?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let proposed = try store.assist("propose_day_plan", ["date": (date ?? accepted?.first?.day).map(ArgumentValue.text)])
        guard case let .dayPlan(proposal) = proposed else { return .result(dialog: IntentDialog(said: proposed.said)) }
        let sittings = accepted.map { $0.map(\.sitting) } ?? proposal.sittings
        guard !sittings.isEmpty else { return .result(dialog: IntentDialog(said: proposal.said)) }
        var asking = proposal
        asking.sittings = sittings
        try await askFirst(sittings == proposal.sittings ? proposal.said : asking.said)
        let applied = try store.assist(Self.persistentIdentifier, ["proposal": .dayPlan(proposal), "accepted": .dayPlanSittings(sittings)])
        return .result(dialog: IntentDialog(said: applied.said))
    }
}

// MARK: - The review

struct ShowReviewIntent: OperationIntent {
    static let persistentIdentifier = "review"
    static let title: LocalizedStringResource = "Show the Review"
    static let description: IntentDescription? = IntentDescription(
        "What is due for a second look: the projects due for review, each with when it was last reviewed and how often it is, then the tasks the planner asks about, each with its question in short. A task's whole question is its `asking` in `show_task`.",
        categoryName: "Planning",
        searchKeywords: ["review", "weekly review", "stale", "put off", "second look"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<[TaskEntity]> & ProvidesDialog {
        let listed = try store.assist(Self.persistentIdentifier)
        return .result(value: store.tasks(listed), dialog: IntentDialog(said: listed.said))
    }
}

struct MarkReviewedIntent: OperationIntent {
    static let persistentIdentifier = "mark_reviewed"
    static let title: LocalizedStringResource = "Mark a Project Reviewed"
    static let description: IntentDescription? = IntentDescription(
        "Marks a project reviewed now: it leaves the review until its interval comes round.",
        categoryName: "Planning",
        searchKeywords: ["reviewed", "review", "looked at"]
    )

    @Parameter(title: "Project", description: "The project, by name.")
    var project: ProjectEntity

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["project": .text(project.name)]))
    }
}

struct CheckInEnergyIntent: OperationIntent {
    static let persistentIdentifier = "check_in_energy"
    static let title: LocalizedStringResource = "Say How Your Energy Is Today"
    static let description: IntentDescription? = IntentDescription(
        "Says how the person's energy is today, which planning weighs for today alone: low plans less and leaves what takes the most for another day, high plans more. On a low day, `propose_replan` then proposes a lighter rest of the day.",
        categoryName: "Planning",
        searchKeywords: ["energy", "tired", "low", "check in", "capacity", "spoons", "exhausted"]
    )

    @Parameter(title: "Energy", description: "How the person says they are today: `low`, `usual` or `high`. Left out, says what they said today.")
    var level: String?

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["level": level.map(ArgumentValue.text)]))
    }
}

struct ReviewEveryIntent: OperationIntent {
    static let persistentIdentifier = "review_every"
    static let title: LocalizedStringResource = "Set How Often a Project Is Reviewed"
    static let description: IntentDescription? = IntentDescription(
        "Sets how often a project comes up for review.",
        categoryName: "Planning",
        searchKeywords: ["review", "interval", "how often"]
    )

    @Parameter(title: "Project", description: "The project, by name.")
    var project: ProjectEntity
    @Parameter(title: "Every", description: "How often, such as every week, every 2 weeks, every month, or never.")
    var every: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier, ["project": .text(project.name), "every": .text(every)]))
    }
}

struct ReconsiderTaskIntent: OperationIntent {
    static let persistentIdentifier = "reconsider_task"
    static let title: LocalizedStringResource = "Answer the Planner's Question About a Task"
    static let description: IntentDescription? = IntentDescription(
        "Answers the planner's question about a task (its `asking` in `show_task`, put to the person first): keeps it, drops it, makes it repeat less often, or takes its date away.",
        categoryName: "Planning",
        searchKeywords: ["keep", "drop", "less often", "stale", "put off"]
    )

    @Parameter(title: "Task", description: "The task's identifier: a whole UUID, or a prefix that names one task.")
    var id: TaskEntity
    @Parameter(title: "Answer", description: "One of the answers its question offers: `keep` (asked again later), `drop` (to the trash), `less-often` (a repeating task half as often), or `no-date` (its due date taken away).")
    var answer: String

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ReturnsValue<TaskEntity?> & ProvidesDialog {
        let changed = try store.assist(Self.persistentIdentifier, ["id": .text(id.id), "answer": .text(answer)])
        return .result(value: store.entity(changed.task), dialog: IntentDialog(said: changed.said))
    }
}

// MARK: - Undo

struct UndoIntent: OperationIntent {
    static let persistentIdentifier = "undo"
    static let title: LocalizedStringResource = "Undo"
    static let description: IntentDescription? = IntentDescription(
        "Undoes the last change made on this device, whoever made it: an app, a command, or an assistant.",
        categoryName: "Undo",
        searchKeywords: ["undo", "take back"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}

struct RedoIntent: OperationIntent {
    static let persistentIdentifier = "redo"
    static let title: LocalizedStringResource = "Redo"
    static let description: IntentDescription? = IntentDescription(
        "Redoes what was last undone.",
        categoryName: "Undo",
        searchKeywords: ["redo"]
    )

    @AppDependency private var store: AssistantStore

    func perform() async throws -> some IntentResult & ProvidesDialog {
        said(try store.assist(Self.persistentIdentifier))
    }
}
