//! Templates: saving a task, a project or a block as one, making something from one, and naming
//! and deleting them. What one keeps and where what it makes falls are `lumenna_core::template`'s;
//! how it is written down is the store's (`lumenna_store::export`).

use jiff::ZonedDateTime;
use lumenna_core::copy::Contents;
use lumenna_core::edit::EditError;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::template;
use lumenna_records::templates::{self as told, Templates};
use lumenna_store::export::{template_contents, template_of};

use crate::actions::Subject;
use crate::error::{LumennaError, Result};
use crate::tasks::{record, record_or};
use crate::types::{Change, TaskDetail};
use crate::{Lumenna, named, repaired, resolve};

/// What is saved: a task, a project, a block, or a block's one day (`date`, or `<series>@<date>`).
fn contents(snapshot: &Snapshot, subject: Subject, target: &str, date: Option<String>, now: &ZonedDateTime) -> Result<Contents> {
    let date = date.or_else(|| target.split_once('@').map(|(_, day)| day.to_owned()));
    let contents = match (subject, date) {
        (Subject::Block | Subject::Series, date) => {
            let series = resolve::series_id(snapshot, target)?;
            match date {
                Some(date) => {
                    let day = resolve::date(Some(&date), now, snapshot.settings.week_start)?;
                    let of = snapshot.series.get(&series).ok_or(EditError::NotFound { kind: "block" })?;
                    Contents::of_day(snapshot, of.reference(day))?
                }
                None => Contents::of_block(snapshot, series)?,
            }
        }
        (Subject::Task, None) => Contents::of_task(snapshot, resolve::task_id(snapshot, target)?)?,
        (Subject::Project, None) => Contents::of_project(snapshot, resolve::project(snapshot, target)?.id)?,
        (Subject::Task | Subject::Project, Some(_)) => return Err(LumennaError::new("only a block is saved for one day")),
        _ => return Err(LumennaError::new("only a task, a project or a block can be a template")),
    };
    Ok(contents.for_template())
}

impl Lumenna {
    /// The templates, by name.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn list_templates(&self) -> Result<Templates> {
        self.told(|store| Ok(told::templates(&repaired(store))))
    }

    /// Saves the task, project or block `target` as the template `name`, its own name when none is
    /// given; of a block, only its day `date`, or the one `target` names, when there is one. One of
    /// that name already is replaced only where `replace` says so.
    ///
    /// # Errors
    ///
    /// If nothing matches `target`, it is the Inbox, the name is blank, or it is in use and
    /// `replace` does not say to replace it.
    pub fn save_template(&self, subject: Subject, target: &str, date: Option<String>, name: Option<&str>, replace: bool) -> Result<Change> {
        if let Some(name) = name {
            named("template", "a name", name)?;
        }
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let contents = contents(&snapshot, subject, target, date, &now)?;
            let name = name.map_or_else(|| contents.title().to_owned(), |name| name.trim().to_owned());
            if !replace && let Some(used) = template::named(&snapshot, &name) {
                return Err(LumennaError::new(told::name_in_use(&used.name)));
            }
            let saved = template_of(&name, &contents).ok_or_else(|| LumennaError::new("there is nothing to save"))?;
            record(store, &template::save(&snapshot, saved, &contents.described()))
        })
    }

    /// Makes what the template `name` holds: the first day in it on `day` (today when absent), the
    /// rest as far from it as they were; a task or a project in `project`, where given.
    ///
    /// # Errors
    ///
    /// If there is no template or project by those names, the day cannot be read, or a newer
    /// version of Lumenna made the template.
    pub fn new_from_template(&self, name: &str, day: Option<&str>, project: Option<&str>) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let template = resolve::template(&snapshot, name)?;
            let contents = template_contents(template)?;
            let into = project.map(|project| resolve::project(&snapshot, project).map(|p| p.id)).transpose()?;
            let given = day.map(str::trim).filter(|day| !day.is_empty());
            let dated = told::is_dated(template);
            let on = if dated { Some(resolve::date(given, &now, snapshot.settings.week_start)?) } else { None };
            let of_task = contents.projects.is_empty();
            let mut made = record(store, &template::make(&snapshot, &template.name, contents, on, into, &now)?)?;
            if of_task {
                let after = repaired(store);
                let task = made.affected.tasks.first().and_then(|id| after.tasks.get(&id.parse().ok()?));
                made.task = task.map(|task| TaskDetail::of(task, &after, &now));
            }
            if given.is_some() && !dated {
                made.notices.push("Nothing in it has a day, so the day given changes nothing.".to_owned());
            }
            Ok(made)
        })
    }

    /// Renames a template.
    ///
    /// # Errors
    ///
    /// If there is no template by that name, the new one is blank, or another has it.
    pub fn rename_template(&self, name: &str, to: &str) -> Result<Change> {
        named("template", "a name", to)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::template(&snapshot, name)?.id;
            if let Some(used) = template::named(&snapshot, to.trim()).filter(|t| t.id != id) {
                return Err(LumennaError::new(format!("there is already a template '{}'", used.name)));
            }
            record_or(store, &template::rename(&snapshot, id, to.trim())?, "nothing changed")
        })
    }

    /// Deletes a template. What was made from it stays.
    ///
    /// # Errors
    ///
    /// If there is no template by that name.
    pub fn delete_template(&self, name: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            record(store, &template::trash(&snapshot, resolve::template(&snapshot, name)?.id)?)
        })
    }
}
