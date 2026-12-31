//! The one way an assistant acts on the store: [`Lumenna::assist`] runs an operation of
//! `lumenna_records::assistant::operations` by its `id`, with what its parameters were given,
//! for `lum mcp`, Siri and Shortcuts, and Gemini alike.

use lumenna_records::assistant::{Argument, ArgumentValue, Assisted, ParameterKind, operation};
use lumenna_records::automation::{self, Automated, AutomationChoice, AutomationGiven};
use lumenna_records::{ActionKind, BlockEdit, BlockScope, LumennaError, MoveTarget, Question, Result, Subject, TaskEdit};

use crate::Lumenna;

/// What an operation was given, by parameter.
struct Given {
    id: String,
    arguments: Vec<Argument>,
}

impl Given {
    fn take(&mut self, name: &str) -> Option<ArgumentValue> {
        let at = self.arguments.iter().position(|a| a.name == name)?;
        Some(self.arguments.remove(at).value)
    }

    fn text(&mut self, name: &str) -> Result<Option<String>> {
        match self.take(name) {
            None => Ok(None),
            Some(ArgumentValue::Text(text)) => Ok(Some(text)),
            Some(ArgumentValue::Number(n)) => Ok(Some(n.to_string())),
            Some(_) => Err(self.wrong(name, "words")),
        }
    }

    fn required(&mut self, name: &str) -> Result<String> {
        self.text(name)?.filter(|t| !t.trim().is_empty()).ok_or_else(|| {
            LumennaError::new(format!("{} needs {name}", self.id))
        })
    }

    /// Words given, nothing where they are blank.
    fn said(&mut self, name: &str) -> Result<Option<String>> {
        Ok(self.text(name)?.filter(|t| !t.trim().is_empty()))
    }

    /// The task or the block whose reminders are meant, if either is given.
    fn reminded(&mut self) -> Result<Option<String>> {
        match (self.said("task")?, self.said("block")?) {
            (Some(_), Some(_)) => Err(LumennaError::new("say a task or a block, not both")),
            (task, block) => Ok(task.or(block)),
        }
    }

    /// What is to be copied: a task, a project or a block, the one given.
    fn copied(&mut self) -> Result<(Subject, String)> {
        let given = [(Subject::Task, self.said("task")?), (Subject::Project, self.said("project")?), (Subject::Series, self.said("block")?)];
        let mut given = given.into_iter().filter_map(|(subject, id)| Some((subject, id?)));
        match (given.next(), given.next()) {
            (Some(one), None) => Ok(one),
            _ => Err(LumennaError::new("say one task, project or block")),
        }
    }

    fn number(&mut self, name: &str) -> Result<Option<i64>> {
        match self.take(name) {
            None => Ok(None),
            Some(ArgumentValue::Number(n)) => Ok(Some(n)),
            Some(ArgumentValue::Text(text)) if text.trim().is_empty() => Ok(None),
            Some(ArgumentValue::Text(text)) => text.trim().parse().map(Some).map_err(|_| self.wrong(name, "a number")),
            Some(_) => Err(self.wrong(name, "a number")),
        }
    }

    fn minutes(&mut self, name: &str) -> Result<Option<u32>> {
        self.number(name)?.map(|n| u32::try_from(n).map_err(|_| self.wrong(name, "a whole number"))).transpose()
    }

    fn flag(&mut self, name: &str) -> Result<bool> {
        match self.take(name) {
            None => Ok(false),
            Some(ArgumentValue::Flag(flag)) => Ok(flag),
            Some(_) => Err(self.wrong(name, "yes or no")),
        }
    }

    /// A yes or no that has to be given.
    fn yes_or_no(&mut self, name: &str) -> Result<bool> {
        if self.arguments.iter().any(|given| given.name == name) { self.flag(name) } else { Err(LumennaError::new(format!("{} needs {name}", self.id))) }
    }

    fn texts(&mut self, name: &str) -> Result<Option<Vec<String>>> {
        match self.take(name) {
            None => Ok(None),
            Some(ArgumentValue::Texts(texts)) => Ok(Some(texts)),
            Some(ArgumentValue::Text(text)) => Ok(Some(text.split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect())),
            Some(_) => Err(self.wrong(name, "names")),
        }
    }

    /// Fields of the person's own, each a line: one alone may come as words.
    fn fields(&mut self) -> Result<Option<Vec<String>>> {
        match self.take("fields") {
            None => Ok(None),
            Some(ArgumentValue::Texts(lines)) => Ok(Some(lines)),
            Some(ArgumentValue::Text(line)) => Ok(Some(line.lines().map(ToOwned::to_owned).collect())),
            Some(_) => Err(self.wrong("fields", "fields, such as Client=Acme")),
        }
    }

    fn wrong(&self, name: &str, what: &str) -> LumennaError {
        LumennaError::new(format!("{}'s {name} takes {what}", self.id))
    }
}

/// The refusal of an erasure not yet confirmed: the question the core puts before the action
/// of `kind` among `actions`, in the words every client asks, for the assistant to put to the
/// person.
fn unconfirmed(actions: Vec<lumenna_records::Action>, kind: ActionKind) -> LumennaError {
    let question = actions.into_iter().find(|a| a.kind == kind).map(|a| a.question);
    let asked = match question {
        Some(Question::Confirm { title, message, .. }) => format!("{title} {message} "),
        _ => String::new(),
    };
    LumennaError::new(format!("{asked}Ask the person first, and go ahead with confirm only once they say yes."))
}

impl Lumenna {
    /// Runs the assistant operation `id` with `arguments`, by its parameters' names: the same
    /// operation however an assistant reached it. An operation that `confirms` refuses without
    /// `confirm`, answering with the core's question.
    ///
    /// # Errors
    ///
    /// If there is no such operation, an argument is not of its parameter's kind, or the
    /// operation refuses.
    #[allow(clippy::too_many_lines)]
    pub fn assist(&self, id: &str, arguments: Vec<Argument>) -> Result<Assisted> {
        let Some(found) = operation(id) else {
            return Err(LumennaError::new(format!("there is no operation called {id}")));
        };
        let mut given = Given { id: found.id.clone(), arguments };
        Ok(match found.id.as_str() {
            "list_tasks" => Assisted::Rows(self.list_tasks(&given.text("query")?.unwrap_or_default())?),
            "search_tasks" => Assisted::Rows(self.search_tasks(&given.required("text")?)?),
            "show_task" => Assisted::Task(self.show_task(&given.required("id")?)?),
            "day" => Assisted::Plan(self.plan(given.text("date")?.filter(|d| !d.trim().is_empty()))?),
            "list_blocks" => Assisted::Rows(self.list_blocks()?),
            "list_upcoming" => Assisted::Rows(self.upcoming()?),
            "list_period" => {
                let said = |given: Option<String>| given.filter(|text| !text.trim().is_empty());
                Assisted::Rows(self.period(said(given.text("period")?), said(given.text("date")?))?)
            }
            "list_projects" => Assisted::Rows(self.list_projects()?),
            "list_sections" => Assisted::Rows(self.list_sections(&given.required("project")?)?),
            "list_labels" => Assisted::Rows(self.list_labels()?),
            "list_filters" => Assisted::Filters(self.list_filters()?),
            "list_calendars" => Assisted::Calendars(self.list_calendars()?),
            "list_calendar_events" => Assisted::Rows(self.list_calendar(&given.required("calendar")?)?),
            "show_calendar" => {
                let calendar = given.required("calendar")?;
                let shown = given.yes_or_no("shown")?;
                Assisted::Change(self.hide_calendar(&calendar, !shown)?)
            }
            "show_calendars" => Assisted::Change(self.show_calendars(given.said("set")?.as_deref().map(str::trim))?),
            "list_templates" => Assisted::Templates(self.list_templates()?),
            "list_reminders" => Assisted::Reminders(match given.reminded()? {
                Some(target) => self.reminders_of(target)?,
                None => self.reminders_set()?,
            }),
            "what_should_i_work_on" => Assisted::Choices(self.what_should_i_work_on(None)?),
            "propose_replan" => {
                Assisted::Replan(self.replan(lumenna_records::proposals::TimeStyle::TwentyFourHour, Default::default(), None)?)
            }
            "propose_day_plan" => Assisted::DayPlan(self.propose_day_plan(
                given.text("date")?.filter(|d| !d.trim().is_empty()),
                lumenna_records::proposals::TimeStyle::TwentyFourHour,
                Default::default(),
                None,
            )?),
            "add_task" => Assisted::Change(self.add_task(&given.required("text")?)?),
            "edit_task" => {
                let task = given.required("id")?;
                let priority = given.number("priority")?.map(|p| u8::try_from(p).map_err(|_| given.wrong("priority", "1 to 4"))).transpose()?;
                let edit = TaskEdit {
                    title: given.text("title")?,
                    due: given.text("due")?,
                    repeat: given.text("repeat")?,
                    priority,
                    estimate: given.text("estimate")?,
                    notes: given.text("notes")?,
                    notes_from: None,
                    project: given.text("project")?,
                    // An assistant puts a task under a section with move_task.
                    section: None,
                    labels: given.texts("labels")?,
                    sittings: given.text("sittings")?,
                    start: given.text("start")?,
                    deadline: given.text("deadline")?,
                    energy: given.text("energy")?,
                    emoji: given.text("emoji")?,
                    fields: given.fields()?,
                };
                Assisted::Change(self.edit_task(&task, edit)?)
            }
            "complete_task" => Assisted::Change(self.complete_task(&given.required("id")?)?),
            "uncomplete_task" => Assisted::Change(self.uncomplete_task(&given.required("id")?)?),
            "trash_task" => Assisted::Change(self.trash_task(&given.required("id")?)?),
            "erase_task_permanently" => {
                let task = given.required("id")?;
                if !given.flag("confirm")? {
                    return Err(unconfirmed(self.show_task(&task)?.task.actions, ActionKind::ErasePermanently));
                }
                Assisted::Change(self.erase_task_permanently(&task)?)
            }
            "erase_everything_deleted" => {
                if !given.flag("confirm")? {
                    return Err(unconfirmed(lumenna_records::actions::store_actions(), ActionKind::EraseEverythingDeleted));
                }
                Assisted::Change(self.erase_everything_deleted()?)
            }
            "restore_task" => Assisted::Change(self.restore_task(&given.required("id")?)?),
            "move_task" => {
                let task = given.required("id")?;
                if let Some(section) = given.text("section")?.filter(|s| !s.trim().is_empty()) {
                    let section = Some(section.as_str()).filter(|s| !s.trim().eq_ignore_ascii_case("none"));
                    let project = given.text("project")?.filter(|p| !p.trim().is_empty());
                    return Ok(Assisted::Change(self.move_task_into(&task, project.as_deref(), section)?));
                }
                let to = match (given.text("parent")?, given.text("project")?, given.flag("top")?) {
                    (Some(id), _, _) if !id.trim().is_empty() => MoveTarget::Parent { id },
                    (_, Some(name), _) if !name.trim().is_empty() => MoveTarget::Project { name },
                    (_, _, true) => MoveTarget::Top,
                    _ => return Err(LumennaError::new("say where: a parent, a project, a section, or top")),
                };
                Assisted::Change(self.move_task(&task, to)?)
            }
            "add_section" => Assisted::Change(self.add_section(&given.required("project")?, &given.required("name")?)?),
            "edit_project" => {
                let project = given.required("project")?;
                let (name, colour, emoji) = (given.text("name")?, given.text("colour")?, given.text("emoji")?);
                let fields = given.fields()?;
                Assisted::Change(self.edit_project(&project, name.as_deref(), colour.as_deref(), emoji.as_deref(), fields.as_deref())?)
            }
            "edit_block" => {
                let block = given.required("block")?;
                let edit = BlockEdit {
                    title: given.text("title")?,
                    at: given.said("at")?,
                    minutes: given.minutes("minutes")?,
                    days: given.minutes("days")?,
                    location: given.text("location")?,
                    travel_minutes: given.minutes("travel_minutes")?,
                    link: given.text("link")?,
                    colour: given.text("colour")?,
                    emoji: given.text("emoji")?,
                    fields: given.fields()?,
                    ..BlockEdit::default()
                };
                let (date, every_day) = (given.said("date")?, given.flag("every_day")?);
                if date.is_some() && every_day {
                    return Err(LumennaError::new("say one day or every day, not both"));
                }
                // Which days a repeating block's change is for is asked, never guessed; the rest
                // can only be every day's.
                let every_days = BlockEdit { days: edit.days, colour: edit.colour.clone(), emoji: edit.emoji.clone(), fields: edit.fields.clone(), ..BlockEdit::default() };
                let asks = date.is_some() || edit != every_days;
                let scope = if asks { self.block_scope(&block, date, every_day, "date, or every_day")? } else { BlockScope::Series };
                Assisted::Change(self.edit_block(&block, edit, scope)?)
            }
            "cancel_block_day" => {
                let block = given.required("block")?;
                Assisted::Change(self.cancel_occurrence(&block, &given.required("date")?)?)
            }
            "restore_block_day" => {
                let block = given.required("block")?;
                Assisted::Change(self.restore_occurrence(&block, &given.required("date")?)?)
            }
            "duplicate" => Assisted::Change(match (given.copied()?, given.said("date")?) {
                ((Subject::Series, block), date) => self.duplicate_block(&block, date)?,
                (_, Some(_)) => return Err(LumennaError::new("only a block is copied for one day")),
                ((Subject::Project, project), None) => self.duplicate_project(&project)?,
                ((_, task), None) => self.duplicate_task(&task)?,
            }),
            "new_from_template" => {
                let (template, day, project) = (given.required("template")?, given.said("date")?, given.said("project")?);
                Assisted::Change(self.new_from_template(&template, day.as_deref(), project.as_deref())?)
            }
            "rename_template" => Assisted::Change(self.rename_template(&given.required("template")?, &given.required("name")?)?),
            "delete_template" => Assisted::Change(self.delete_template(&given.required("template")?)?),
            "save_template" => {
                let (subject, target) = given.copied()?;
                let (date, name, replace) = (given.said("date")?, given.said("name")?, given.flag("replace")?);
                Assisted::Change(self.save_template(subject, &target, date, name.as_deref(), replace)?)
            }
            "add_reminder" => {
                let when = given.required("when")?;
                let target = given.reminded()?.ok_or_else(|| LumennaError::new("say which task or block to remind of"))?;
                Assisted::Change(self.add_reminder_saying(target, when)?)
            }
            "edit_reminder" => {
                let reminder = given.required("reminder")?;
                let (when, devices) = (given.said("when")?, given.said("devices")?);
                Assisted::Change(self.change_reminder_saying(reminder, when.as_deref(), devices.as_deref())?)
            }
            "remove_reminder" => Assisted::Change(self.remove_reminder(given.required("reminder")?)?),
            "assign" => {
                let (task, block) = (given.required("task")?, given.required("block")?);
                let (date, minutes) = (given.text("date")?, given.minutes("minutes")?);
                Assisted::Change(self.assign(&task, &block, date, minutes)?)
            }
            "unassign" => Assisted::Change(self.unassign(&given.required("assignment")?)?),
            "start_timer" => Assisted::Change(self.start_timer(&given.required("assignment")?)?),
            // Left out, the sitting is the one whose timer runs: "stop my timer" names none.
            "pause_timer" => Assisted::Timer(self.pause_timer(&self.sitting_or_running(given.text("assignment")?)?)?),
            "stop_timer" => {
                let sitting = self.sitting_or_running(given.text("assignment")?)?;
                Assisted::Timer(self.stop_timer(&sitting, given.minutes("minutes")?)?)
            }
            "timer" => Assisted::Timer(self.timer_now(None)?),
            "report" => Assisted::Rows(self.report()?),
            "check_in_energy" => Assisted::Change(match given.text("level")? {
                Some(level) => self.check_in_energy(&level, None)?,
                None => crate::types::Change::unchanged(self.energy_today()?.announcement),
            }),
            "toggle_timer" => Assisted::Change(self.toggle_timer(None)?),
            "start_on" => Assisted::Change(self.start_on(&given.required("choice")?, None)?),
            "apply_replan" => {
                let (Some(ArgumentValue::Replan(proposal)), Some(ArgumentValue::ReplanChanges(accepted))) =
                    (given.take("proposal"), given.take("accepted"))
                else {
                    return Err(LumennaError::new("apply_replan needs the proposal, and the changes accepted"));
                };
                Assisted::Replanned(self.apply_replan(proposal, accepted, None)?)
            }
            "apply_day_plan" => {
                let (Some(ArgumentValue::DayPlan(proposal)), Some(ArgumentValue::DayPlanSittings(accepted))) =
                    (given.take("proposal"), given.take("accepted"))
                else {
                    return Err(LumennaError::new("apply_day_plan needs the proposal, and the sittings accepted"));
                };
                Assisted::DayPlanned(self.apply_day_plan(proposal, accepted, None)?)
            }
            "review" => Assisted::Rows(self.review()?),
            "mark_reviewed" => Assisted::Change(self.mark_reviewed(&given.required("project")?)?),
            "review_every" => {
                let project = given.required("project")?;
                Assisted::Change(self.review_every(&project, &given.required("every")?)?)
            }
            "reconsider_task" => {
                let task = given.required("id")?;
                Assisted::Change(self.reconsider(&task, &given.required("answer")?)?)
            }
            "undo" => Assisted::Change(self.undo()?),
            "redo" => Assisted::Change(self.redo()?),
            other => return Err(LumennaError::new(format!("{other} is listed but not done; this is a bug"))),
        })
    }
}

impl Lumenna {
    /// Runs an action another app set up (`lumenna_records::automation`): the operation `id`,
    /// given its values as text, answered as that app's variables. Never one that asks first.
    ///
    /// # Errors
    ///
    /// If the operation may not run unattended, a value is not what its parameter takes, or the
    /// operation refuses.
    pub fn automate(&self, id: &str, given: Vec<AutomationGiven>) -> Result<Automated> {
        let op = automation::operation(id)?;
        let arguments = automation::arguments(&op, given)?;
        Ok(automation::automated(&self.assist(&op.id, arguments)?))
    }

    /// What the parameter `name` of the operation `id` can be given, as the button beside its
    /// line offers it: the open tasks, the projects, the labels, the templates, the calendars, the priorities, today's blocks
    /// and sittings, every block and every reminder set, what to work on now. Empty for a parameter that offers nothing.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn automation_choices(&self, id: &str, name: &str) -> Result<Vec<AutomationChoice>> {
        let Some(kind) = automation::operation(id).ok().and_then(|op| op.parameters.into_iter().find(|p| p.name == name)).map(|p| p.kind)
        else {
            return Ok(Vec::new());
        };
        let choice = |value: &str, title: &str, detail: Option<String>| AutomationChoice {
            value: value.to_owned(),
            title: title.to_owned(),
            detail: detail.filter(|d| !d.is_empty()),
        };
        Ok(match kind {
            ParameterKind::Task => self.list_tasks("")?.rows.iter().map(|r| choice(&r.id, &r.title, r.due.clone())).collect(),
            ParameterKind::Project => self.list_projects()?.rows.iter().map(|r| choice(&r.title, &r.title, None)).collect(),
            ParameterKind::Labels => self.list_labels()?.rows.iter().map(|r| choice(&r.title, &r.title, None)).collect(),
            ParameterKind::Template => self.list_templates()?.templates.iter().map(|t| choice(&t.name, &t.name, None)).collect(),
            ParameterKind::Calendar => self.list_calendars()?.calendars.iter().map(|c| choice(&c.name, &c.name, Some(c.detail.clone()))).collect(),
            ParameterKind::Priority => automation::priority_choices(),
            ParameterKind::Flag => automation::flag_choices(),
            ParameterKind::Block => self.plan(None)?.blocks.iter().map(|b| choice(&b.id, &b.title, Some(b.when.clone()))).collect(),
            ParameterKind::Series => self.list_blocks()?.rows.iter().map(|r| choice(&r.id, &r.title, r.due.clone())).collect(),
            ParameterKind::Reminder => self.reminders_set()?.reminders.iter().map(|r| choice(&r.id, &r.about, Some(r.when()))).collect(),
            ParameterKind::Sitting => self
                .plan(None)?
                .blocks
                .iter()
                .flat_map(|b| b.assignments.iter().map(move |s| choice(&s.id, &s.title, Some(b.title.clone()))))
                .collect(),
            ParameterKind::Choice => {
                self.what_should_i_work_on(None)?.choices.iter().map(|c| choice(&c.id, &c.title, c.reason.clone())).collect()
            }
            _ => Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_operation_listed_is_one_the_dispatcher_does() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        for op in lumenna_records::assistant::operations() {
            if let Err(refused) = lumenna.assist(&op.id, Vec::new()) {
                assert!(!refused.message().contains("this is a bug"), "{}: {}", op.id, refused.message());
            }
        }
    }

    fn text(name: &str, text: &str) -> Argument {
        Argument { name: name.to_owned(), value: ArgumentValue::Text(text.to_owned()) }
    }

    #[test]
    fn a_project_is_renamed_coloured_and_given_an_emoji_as_one_change_never_saying_the_emoji() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_project("Work", None).unwrap();

        let given = lumenna.assist("edit_project", vec![text("project", "Work"), text("emoji", "💼")]).unwrap();
        assert_eq!(given.announcement(), "Gave project Work an emoji");
        let renamed = lumenna.assist("edit_project", vec![text("project", "Work"), text("name", "Job")]).unwrap();
        assert_eq!(renamed.announcement(), "Renamed Work to Job");

        let edited = lumenna
            .assist("edit_project", vec![text("project", "Job"), text("name", "Office"), text("colour", "teal"), text("emoji", "none")])
            .unwrap();
        assert!(!edited.announcement().contains('💼'), "{}", edited.announcement());
        let row = |name: &str| lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == name);
        let office = row("Office").unwrap();
        assert_eq!((office.emoji.as_deref(), office.swatch.map(|s| s.name)), (None, Some("teal".to_owned())));

        lumenna.undo().unwrap();
        assert_eq!(row("Job").unwrap().emoji.as_deref(), Some("💼"));
        assert!(row("Office").is_none());
    }

    #[test]
    fn a_task_a_project_and_a_block_are_given_fields_of_the_persons_own() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_project("Work", None).unwrap();
        let task = lumenna.add_task("Call them").unwrap().task.unwrap().id;
        let block = lumenna.add_block(crate::NewBlock { title: "Gym".to_owned(), at: "9am".to_owned(), minutes: 60, kind: "work".to_owned(), repeat: Some("every day".to_owned()), ..Default::default() }).unwrap();
        let block = block.affected.blocks[0].clone();
        let fields = |lines: &[&str]| Argument { name: "fields".to_owned(), value: ArgumentValue::Texts(lines.iter().map(|l| (*l).to_owned()).collect()) };
        let given = lumenna.assist("edit_task", vec![text("id", &task), fields(&["Client=Acme, of Leeds", "Invoice number=12"])]).unwrap();
        assert_eq!(given.announcement(), "Edited Call them");
        // Every day's, so it is not asked which.
        assert_eq!(lumenna.assist("edit_block", vec![text("block", &block), fields(&["client=Beta"])]).unwrap().announcement(), "Set Client to Beta on block Gym");
        assert_eq!(lumenna.assist("edit_project", vec![text("project", "Work"), text("fields", "Client=Gamma")]).unwrap().announcement(), "Set Client to Gamma on project Work");
        assert_eq!(lumenna.assist("edit_task", vec![text("id", &task), fields(&["Invoice number="])]).unwrap().announcement(), "Took Invoice number off Call them");
        let shown = |fields: Vec<lumenna_records::CustomField>| fields.into_iter().map(|f| format!("{}={}", f.name, f.text)).collect::<Vec<_>>();
        assert_eq!(shown(lumenna.show_task(&task).unwrap().task.fields), ["Client=Acme, of Leeds"]);
        assert_eq!(shown(lumenna.show_block(&block).unwrap().fields), ["Client=Beta"]);
        assert_eq!(shown(lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Work").unwrap().fields), ["Client=Gamma"]);
        assert_eq!(lumenna.list_tasks("client=acme*").unwrap().rows.len(), 1);
        for wrong in ["Client", "=x", "#a=b"] {
            assert!(lumenna.assist("edit_task", vec![text("id", &task), fields(&[wrong])]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_project_or_block_given_what_is_no_emoji_or_colour_is_refused_in_the_cores_words() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_project("Work", None).unwrap();
        let refused = lumenna.assist("edit_project", vec![text("project", "Work"), text("emoji", "🎯🎯")]).unwrap_err();
        assert_eq!(refused.message(), lumenna_core::emoji::REFUSED);
        assert!(lumenna.assist("edit_project", vec![text("project", "Work"), text("colour", "plaid")]).is_err());

        lumenna.add_task("block Deep work 9-11am weekdays").unwrap();
        let block = lumenna.list_blocks().unwrap().rows.into_iter().find(|r| r.title == "Deep work").map(|r| r.id).unwrap();
        let refused = lumenna.assist("edit_block", vec![text("block", &block), text("emoji", "words")]).unwrap_err();
        assert_eq!(refused.message(), lumenna_core::emoji::REFUSED);
    }

    fn yes(name: &str) -> Argument {
        Argument { name: name.to_owned(), value: ArgumentValue::Flag(true) }
    }

    fn number(name: &str, n: i64) -> Argument {
        Argument { name: name.to_owned(), value: ArgumentValue::Number(n) }
    }

    /// A block's title, start and length on `date`; none on a day it does not happen.
    fn shown(lumenna: &Lumenna, date: &str) -> Option<(String, String, u32)> {
        let day = lumenna.plan(Some(date.to_owned())).unwrap();
        day.blocks.into_iter().next().map(|b| (b.title, b.start.unwrap_or_default(), b.duration_mins))
    }

    #[test]
    fn a_repeating_blocks_time_changes_on_one_day_or_every_day_as_it_is_told_and_never_as_a_guess() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_task("block Deep work 9-11am every day").unwrap();
        // Named as a day lists it, which is still no answer to which days are meant.
        let block = lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks[0].id.clone();
        let was = |date| shown(&lumenna, date).unwrap();

        for change in [text("at", "2pm"), number("minutes", 30), text("title", "Focus")] {
            let refused = lumenna.assist("edit_block", vec![text("block", &block), change.clone()]).unwrap_err();
            assert!(refused.message().contains("say which day to change") && refused.message().contains("every_day"), "{}", refused.message());
            let both = vec![text("block", &block), change, text("date", "tomorrow"), yes("every_day")];
            assert_eq!(lumenna.assist("edit_block", both).unwrap_err().message(), "say one day or every day, not both");
        }
        assert_eq!(was("tomorrow"), ("Deep work".to_owned(), "09:00".to_owned(), 120));

        lumenna
            .assist("edit_block", vec![text("block", &block), text("at", "2pm"), number("minutes", 30), text("date", "tomorrow")])
            .unwrap();
        assert_eq!(was("tomorrow"), ("Deep work".to_owned(), "14:00".to_owned(), 30));
        assert_eq!(was("in 2 days"), ("Deep work".to_owned(), "09:00".to_owned(), 120));

        lumenna.assist("edit_block", vec![text("block", &block), text("at", "10:15"), yes("every_day")]).unwrap();
        assert_eq!(was("in 2 days").1, "10:15");
        assert_eq!(was("tomorrow").1, "14:00", "a day changed alone keeps its own time");
        assert!(lumenna.assist("edit_block", vec![text("block", &block), number("minutes", 0), yes("every_day")]).is_err());
        let colour = vec![text("block", &block), text("colour", "teal"), text("date", "tomorrow")];
        assert!(lumenna.assist("edit_block", colour).unwrap_err().message().contains("belong to every occurrence"));
    }

    #[test]
    fn a_block_that_happens_once_changes_with_nothing_asked() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_task("block Dentist tomorrow 9-10am").unwrap();
        let block = lumenna.list_blocks().unwrap().rows[0].id.clone();
        lumenna.assist("edit_block", vec![text("block", &block), text("at", "11am"), number("minutes", 45)]).unwrap();
        assert_eq!(shown(&lumenna, "tomorrow").unwrap(), ("Dentist".to_owned(), "11:00".to_owned(), 45));
        lumenna.undo().unwrap();
        assert_eq!(shown(&lumenna, "tomorrow").unwrap(), ("Dentist".to_owned(), "09:00".to_owned(), 60));
    }

    #[test]
    fn one_day_of_a_block_is_cancelled_and_brought_back() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_task("block Deep work 9-11am every day").unwrap();
        let block = lumenna.list_blocks().unwrap().rows[0].id.clone();
        for operation in ["cancel_block_day", "restore_block_day"] {
            let undated = lumenna.assist(operation, vec![text("block", &block)]).unwrap_err();
            assert_eq!(undated.message(), format!("{operation} needs date"));
        }
        let cancelled = lumenna.assist("cancel_block_day", vec![text("block", &block), text("date", "tomorrow")]).unwrap();
        assert!(cancelled.announcement().starts_with("Cancelled Deep work on "), "{}", cancelled.announcement());
        assert_eq!(shown(&lumenna, "tomorrow"), None);
        assert!(shown(&lumenna, "in 2 days").is_some());

        // As the day lists the one cancelled.
        let series = lumenna.plan(Some("tomorrow".to_owned())).unwrap().cancelled[0].series.clone();
        lumenna.assist("restore_block_day", vec![text("block", &series), text("date", "tomorrow")]).unwrap();
        assert_eq!(shown(&lumenna, "tomorrow").unwrap().1, "09:00");
    }

    fn reminders(lumenna: &Lumenna, of: Vec<Argument>) -> lumenna_records::reminders::ReminderList {
        let Assisted::Reminders(list) = lumenna.assist("list_reminders", of).unwrap() else { panic!("not reminders") };
        list
    }

    #[test]
    fn a_tasks_and_a_blocks_reminders_are_added_listed_and_removed() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        let task = lumenna.add_task("Call the bank tomorrow at 3pm").unwrap().task.unwrap().id;
        lumenna.add_task("block Deep work 9-11am every day").unwrap();
        // As a day lists it: a block's reminders are every day's.
        let block = lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks[0].id.clone();
        assert!(reminders(&lumenna, vec![text("task", &task)]).reminders.iter().all(|r| !r.own));
        assert_eq!(reminders(&lumenna, Vec::new()).announcement, "No task or block has a reminder of its own");

        let added = lumenna.assist("add_reminder", vec![text("task", &task), text("when", "30m before")]).unwrap();
        assert_eq!(added.announcement(), "Reminding of Call the bank 30 minutes before it is due");
        lumenna.assist("add_reminder", vec![text("block", &block), text("when", "at end")]).unwrap();
        lumenna.assist("add_reminder", vec![text("block", &block), text("when", "tomorrow at 8am")]).unwrap();

        let of_block = reminders(&lumenna, vec![text("block", &block)]);
        assert_eq!(of_block.reminders.iter().map(|r| r.words.as_str()).next(), Some("when it ends"));
        assert!(of_block.reminders[1].when().ends_with(" at 08:00"), "{}", of_block.reminders[1].when());
        let all = reminders(&lumenna, Vec::new());
        assert_eq!(all.announcement, "3 reminders set on tasks and blocks");
        assert_eq!(all.reminders.iter().map(|r| r.about.as_str()).collect::<Vec<_>>(), ["Call the bank", "Deep work", "Deep work"]);
        assert_eq!(all.reminders[0].target, task);

        lumenna.assist("remove_reminder", vec![text("reminder", &all.reminders[0].id)]).unwrap();
        assert_eq!(reminders(&lumenna, Vec::new()).reminders.len(), 2);
        lumenna.undo().unwrap();
        assert_eq!(reminders(&lumenna, Vec::new()).reminders.len(), 3);
        // One in the trash reminds of nothing.
        lumenna.trash_task(&task).unwrap();
        assert_eq!(reminders(&lumenna, Vec::new()).reminders.len(), 2);
    }

    #[test]
    fn a_reminder_for_neither_or_both_a_task_and_a_block_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        let task = lumenna.add_task("Call the bank tomorrow at 3pm").unwrap().task.unwrap().id;
        let neither = lumenna.assist("add_reminder", vec![text("when", "30m before")]).unwrap_err();
        assert_eq!(neither.message(), "say which task or block to remind of");
        for operation in ["list_reminders", "add_reminder"] {
            let both = vec![text("when", "at due"), text("task", &task), text("block", &task)];
            assert_eq!(lumenna.assist(operation, both).unwrap_err().message(), "say a task or a block, not both");
        }
    }

    #[test]
    fn a_reminder_goes_off_on_the_devices_named_and_a_name_no_device_has_is_refused_with_those_there_are() {
        use lumenna_core::snapshot::Snapshot;
        let device = |byte: u8, name: &str| lumenna_core::model::Device {
            node_id: lumenna_core::id::NodeId::from_bytes([byte; 32]),
            name: name.to_owned(),
            platform: "test".to_owned(),
            paired_at: jiff::Timestamp::UNIX_EPOCH,
            last_seen: jiff::Timestamp::UNIX_EPOCH,
            schema: 0,
            accounts: Vec::new(),
        };
        let mut snapshot = Snapshot::default();
        for device in [device(1, "Kitchen iPad"), device(2, "Phone")] {
            snapshot.devices.insert(device.node_id, device);
        }
        let read = |phrase: &str| crate::reminders::delivery_choice(&snapshot, phrase).map_err(|e| e.message().to_owned());
        let (ipad, phone) = (device(1, "").node_id, device(2, "").node_id);
        for all in ["all", "Every device", " ALL "] {
            assert_eq!(read(all).unwrap(), "all");
        }
        for (phrase, choice) in [
            ("only kitchen ipad", format!("only:{ipad}")),
            ("only on Kitchen iPad", format!("only:{ipad}")),
            ("except Phone", format!("except:{phone}")),
            ("on every device but Phone", format!("except:{phone}")),
        ] {
            assert_eq!(read(phrase).unwrap(), choice, "{phrase}");
        }
        assert_eq!(read(&format!("only {phone}")).unwrap(), format!("only:{phone}"));
        assert_eq!(read("only Fridge").unwrap_err(), "no device here is called Fridge; there is Kitchen iPad and Phone");
        for unread in ["Phone", "only", "", "onlyPhone"] {
            assert!(read(unread).unwrap_err().contains("is not all, or only or except"), "{unread}");
        }
    }

    #[test]
    fn an_action_set_up_picks_from_every_block_and_every_reminder_set() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_task("block Dentist tomorrow 9-10am").unwrap();
        let block = lumenna.automation_choices("edit_block", "block").unwrap();
        assert_eq!(block.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Dentist"]);
        lumenna.automate("add_reminder", vec![given("block", &block[0].value), given("when", "at end")]).unwrap();
        let reminder = lumenna.automation_choices("remove_reminder", "reminder").unwrap();
        assert_eq!((reminder[0].title.as_str(), reminder[0].detail.as_deref()), ("Dentist", Some("when it ends")));
        let listed = lumenna.automate("list_reminders", Vec::new()).unwrap();
        let times = listed.values.iter().find(|v| v.name == "times").unwrap();
        assert_eq!(times.values, ["when it ends"]);
        lumenna.automate("remove_reminder", vec![given("reminder", &reminder[0].value)]).unwrap();
        assert!(lumenna.automation_choices("remove_reminder", "reminder").unwrap().is_empty());
    }

    #[test]
    fn a_repeating_blocks_title_colour_and_emoji_change_every_day_it_happens() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        lumenna.add_task("block Deep work 9-11am every day").unwrap();
        let day = lumenna.plan(None).unwrap();
        let block = day.blocks.iter().find(|b| b.title == "Deep work").unwrap().id.clone();

        let given = lumenna.assist("edit_block", vec![text("block", &block), text("emoji", "🧠")]).unwrap();
        assert!(!given.announcement().contains('🧠'), "{}", given.announcement());
        lumenna
            .assist("edit_block", vec![text("block", &block), text("title", "Focus"), text("colour", "blue"), yes("every_day")])
            .unwrap();
        for date in [None, Some("tomorrow".to_owned())] {
            let day = lumenna.plan(date).unwrap();
            let shown = day.blocks.iter().find(|b| b.title == "Focus").unwrap();
            assert_eq!(shown.emoji.as_deref(), Some("🧠"));
            assert_eq!(shown.swatch.as_ref().map(|s| s.name.as_str()), Some("blue"));
        }
    }

    fn given(name: &str, text: &str) -> AutomationGiven {
        AutomationGiven { name: name.to_owned(), text: text.to_owned() }
    }

    #[test]
    fn every_operation_answers_what_its_variables_say() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        let task = lumenna.add_task("Write the report p2").unwrap().task.unwrap().id;
        let texts = |op: &lumenna_records::assistant::AssistantOperation| -> Vec<Argument> {
            op.parameters
                .iter()
                .filter(|p| !p.optional)
                .filter_map(|p| match p.kind {
                    ParameterKind::Task => Some(Argument { name: p.name.clone(), value: ArgumentValue::Text(task.clone()) }),
                    ParameterKind::Text | ParameterKind::Line => {
                        Some(Argument { name: p.name.clone(), value: ArgumentValue::Text("report".to_owned()) })
                    }
                    _ => None,
                })
                .collect()
        };
        let mut answered = 0;
        for op in automation::operations() {
            if let Ok(answer) = lumenna.assist(&op.id, texts(&op)) {
                assert_eq!(Some(automation::Answers::of(&answer)), automation::Answers::to(&op.id), "{}", op.id);
                answered += 1;
            }
        }
        assert!(answered >= 15, "only {answered} answered");
    }

    #[test]
    fn an_action_set_up_runs_from_text_and_answers_as_variables() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
        let added = lumenna.automate("add_task", vec![given("text", "Buy milk tomorrow")]).unwrap();
        let value = |name: &str| added.values.iter().find(|v| v.name == name).map(|v| v.values.clone());
        assert_eq!(value("announcement"), Some(vec![added.announcement.clone()]));
        assert_eq!(value("task_title"), Some(vec!["Buy milk".to_owned()]));
        let id = value("task_id").unwrap().remove(0);

        let listed = lumenna.automate("list_tasks", vec![given("query", "")]).unwrap();
        let ids = listed.values.iter().find(|v| v.name == "ids").unwrap();
        assert!(ids.several && ids.values == vec![id.clone()]);

        lumenna.automate("edit_task", vec![given("id", &id), given("priority", "p1")]).unwrap();
        assert_eq!(lumenna.show_task(&id).unwrap().task.priority, 1);
        let choices = lumenna.automation_choices("complete_task", "id").unwrap();
        assert_eq!((choices[0].value.as_str(), choices[0].title.as_str()), (id.as_str(), "Buy milk"));
        lumenna.save_template(crate::Subject::Task, &id, None, Some("Shopping"), false).unwrap();
        assert_eq!(lumenna.automation_choices("new_from_template", "template").unwrap()[0].value, "Shopping");

        let refused = lumenna.automate("erase_everything_deleted", vec![given("confirm", "yes")]).unwrap_err();
        assert!(refused.message().contains("cannot run unattended"));
        assert!(lumenna.automate("edit_task", vec![given("id", &id), given("priority", "9")]).is_err());
    }
}
