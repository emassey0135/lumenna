//! What a file's projects, labels and tasks become in a store as it stands: which are here already,
//! and the records the rest make.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jiff::civil::Date;
use lumenna_core::Snapshot;
use lumenna_core::external::file_id;
use lumenna_core::id::{CompletionId, LabelId, ProjectId, SectionId, TaskId};
use lumenna_core::model::{Label, Project, Section, Task, TaskCompletion};
use lumenna_core::order::OrderKey;

use crate::found::{Found, FoundTask, Known, System};

/// What a file makes of a store, none of it written: every record is new.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    /// Projects.
    pub projects: Vec<Project>,
    /// Their sections.
    pub sections: Vec<Section>,
    /// Labels.
    pub labels: Vec<Label>,
    /// Tasks.
    pub tasks: Vec<Task>,
    /// The completions of those done.
    pub completions: Vec<TaskCompletion>,
    /// How many of the file's tasks are here already, and were left as they are.
    pub here: usize,
    /// How many are in the trash here, and stay there.
    pub trashed: usize,
    /// How many were erased for good here, and are not brought back.
    pub erased: usize,
    /// How many had no title and nothing else to them.
    pub blank: usize,
}

/// Between the parts of a name worked out from where something stands: no name holds one.
const WITHIN: char = '\u{1f}';

/// Which identifier a record of the file's has here, and whether it is.
enum Standing<I> {
    /// Here, live.
    Here(I),
    /// To be made.
    New(I),
}

/// The identifier `key` has: the first of its name that nobody deleted. One in the trash, or erased,
/// was the person's to be rid of; what is put in it now goes in another of the name.
fn standing<I: Copy>(kind: &str, space: &str, key: &str, make: fn(uuid::Uuid) -> I, state: impl Fn(I) -> Option<bool>) -> Standing<I> {
    for again in 0_u32.. {
        let key = if again == 0 { key.to_owned() } else { format!("{key}{WITHIN}again {again}") };
        let id = make(file_id(kind, space, &key));
        match state(id) {
            Some(true) => return Standing::Here(id),
            Some(false) => {}
            None => return Standing::New(id),
        }
    }
    unreachable!("the store holds fewer than every one of a name")
}

/// The keys of things given `of` each by its place, a second of one key told from the first.
fn told_apart(keys: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    keys.map(|key| {
        let times = seen.entry(key.clone()).or_default();
        *times += 1;
        if *times == 1 { key } else { format!("{key}{WITHIN}{times}") }
    })
    .collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn folded(name: &str) -> String {
    one_line(name).to_lowercase()
}

fn same_name(one: &str, other: &str) -> bool {
    folded(one) == folded(other)
}

/// What `found` makes in the store `snapshot` is of, `erased` saying which records, by collection and
/// identifier ("tasks/<id>"), were erased from it for good.
///
/// A project or a label of a name already here is that one, whoever made it: a person importing "Work"
/// has a Work. Nothing the person deleted since an import before is made again unless a task new to the
/// store goes in it.
#[must_use]
pub fn place(found: &Found, snapshot: &Snapshot, erased: &dyn Fn(&str) -> bool, now: Timestamp) -> Placed {
    Placing { found, snapshot, erased, now, space: found.system.space(), placed: Placed::default() }.run()
}

struct Placing<'a> {
    found: &'a Found,
    snapshot: &'a Snapshot,
    erased: &'a dyn Fn(&str) -> bool,
    now: Timestamp,
    space: &'static str,
    placed: Placed,
}

/// Where a file's project is here, and whether it has to be made.
#[derive(Clone, Copy)]
struct Home {
    id: ProjectId,
    new: bool,
    /// Whether an import before this one made it, and the person has since put it in the trash.
    gone: bool,
}

impl Placing<'_> {
    fn run(mut self) -> Placed {
        let found = self.found;
        let project_keys = self.project_keys();
        let task_keys = self.task_keys(&project_keys);
        let children: BTreeSet<usize> = found.tasks.iter().filter_map(|task| task.parent).collect();

        // Which tasks are new, before anything is made to put them in.
        let mut ids: Vec<Option<TaskId>> = Vec::with_capacity(found.tasks.len());
        let mut fresh = Vec::new();
        for (at, task) in found.tasks.iter().enumerate() {
            if task.title.trim().is_empty() && task.notes.is_empty() && task.due.is_none() && !children.contains(&at) {
                self.placed.blank += 1;
                ids.push(None);
                continue;
            }
            let id = match task.known {
                Known::Ours(id) => id,
                _ => TaskId::from_uuid(file_id("task", self.space, &task_keys[at])),
            };
            if (self.erased)(&format!("tasks/{id}")) {
                self.placed.erased += 1;
                ids.push(None);
                continue;
            }
            match self.snapshot.tasks.get(&id) {
                Some(held) if held.is_deleted() => {
                    self.placed.trashed += 1;
                    ids.push(None);
                }
                Some(_) => {
                    self.placed.here += 1;
                    ids.push(Some(id));
                }
                None => {
                    fresh.push(at);
                    ids.push(Some(id));
                }
            }
        }

        let homes = self.projects(&project_keys, &fresh);
        let sections = self.sections(&project_keys, &homes, &fresh);
        let labels = self.labels(&fresh);
        self.tasks(&fresh, &ids, &task_keys, &homes, &sections, &labels);
        self.placed
    }

    /// `name` with the spaces a todo.txt cannot have in one, for finding what is here by it: "+Home_Office"
    /// is a project called Home Office.
    fn spaced(&self, name: &str) -> String {
        if self.found.system == System::TodoTxt { name.replace('_', " ") } else { name.to_owned() }
    }

    /// What each project of the file is known by: its own identifier, or its name and those it is
    /// inside.
    fn project_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for project in &self.found.projects {
            let within = project.parent.map_or("", |parent| keys[parent].as_str());
            keys.push(project.id.as_ref().map_or_else(|| format!("{within}{WITHIN}{}", one_line(&project.name)), |id| format!("#{id}")));
        }
        told_apart(keys.into_iter())
    }

    /// What each task of the file is known by, likewise.
    fn task_keys(&self, projects: &[String]) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for task in &self.found.tasks {
            let within = match (task.parent, task.project) {
                (Some(parent), _) => keys[parent].as_str(),
                (None, Some(project)) => projects[project].as_str(),
                (None, None) => "",
            };
            keys.push(match &task.known {
                Known::Theirs(id) => format!("#{id}"),
                Known::Ours(id) => format!("#{id}"),
                Known::Name => format!("{within}{WITHIN}{WITHIN}{}", one_line(&task.title)),
                Known::NameAnd(more) => format!("{within}{WITHIN}{WITHIN}{}{WITHIN}{more}", one_line(&task.title)),
            });
        }
        told_apart(keys.into_iter())
    }

    /// Where each project of the file is, those a new task needs made, and those never seen before.
    fn projects(&mut self, keys: &[String], fresh: &[usize]) -> Vec<ProjectId> {
        let found = self.found;
        let mut needed: BTreeSet<usize> = fresh.iter().filter_map(|at| found.tasks[*at].project).collect();
        for at in (0..found.projects.len()).rev() {
            if needed.contains(&at) {
                needed.extend(found.projects[at].parent);
            }
        }
        let last = self.snapshot.projects.values().filter(|p| p.deleted_at.is_none()).map(|p| &p.order).max();
        let mut orders = OrderKey::run(last, found.projects.len());
        let mut homes: Vec<Home> = Vec::new();
        for (at, project) in found.projects.iter().enumerate() {
            let order = orders.next().unwrap_or_else(OrderKey::middle);
            let parent = project.parent.map(|parent| homes[parent]);
            let gone = std::cell::Cell::new(false);
            let standing = standing("project", self.space, &keys[at], ProjectId::from_uuid, |id| {
                let held = self.snapshot.projects.get(&id).map(|held| held.deleted_at.is_none());
                let state = held.or_else(|| (self.erased)(&format!("projects/{id}")).then_some(false));
                gone.set(gone.get() || state == Some(false));
                state
            });
            let gone = gone.get() || parent.is_some_and(|parent| parent.gone);
            let home = match standing {
                Standing::Here(id) => Home { id, new: false, gone: false },
                Standing::New(id) => {
                    let inside = parent.map(|parent| parent.id);
                    let named = self.snapshot.projects.values().find(|held| {
                        held.deleted_at.is_none() && !held.archived && !held.is_inbox && held.parent_id == inside && (same_name(&held.name, &project.name) || same_name(&held.name, &self.spaced(&project.name)))
                    });
                    match named {
                        Some(held) => Home { id: held.id, new: false, gone: false },
                        None => Home { id, new: true, gone },
                    }
                }
            };
            if home.new && (!home.gone || needed.contains(&at)) {
                let mut made = Project {
                    id: home.id,
                    parent_id: parent.map(|parent| parent.id),
                    archived: project.archived,
                    // Its first review counts from now: its identifier does not say when it was made.
                    reviewed_at: Some(self.now),
                    ..Project::new(named(&project.name, "Untitled project"), order)
                };
                for (name, text) in &project.custom {
                    made.custom.set(&self.snapshot.field_spelled(name), Some(text.clone()));
                }
                self.placed.projects.push(made);
            }
            homes.push(home);
        }
        homes.into_iter().map(|home| home.id).collect()
    }

    /// Where each section of the file is, likewise.
    fn sections(&mut self, projects: &[String], homes: &[ProjectId], fresh: &[usize]) -> Vec<Option<SectionId>> {
        let found = self.found;
        let needed: BTreeSet<usize> = fresh.iter().filter_map(|at| found.tasks[*at].section).collect();
        let made: BTreeSet<ProjectId> = self.placed.projects.iter().map(|project| project.id).collect();
        let last = self.snapshot.sections.values().map(|section| &section.order).max();
        let mut orders = OrderKey::run(last, found.sections.len());
        let mut all = Vec::new();
        for (at, section) in found.sections.iter().enumerate() {
            let order = orders.next().unwrap_or_else(OrderKey::middle);
            let project = section.project.map_or(ProjectId::INBOX, |project| homes[project]);
            let held = self.snapshot.sections_of(project).into_iter().find(|held| same_name(&held.name, &section.name)).map(|held| held.id);
            if held.is_some() || !(needed.contains(&at) || made.contains(&project)) {
                all.push(held);
                continue;
            }
            let key = format!("{}{WITHIN}{WITHIN}{WITHIN}{}", section.project.map_or("", |project| projects[project].as_str()), one_line(&section.name));
            let state = |id| match self.snapshot.sections.get(&id) {
                // One renamed or moved since is the person's: another is made of the name.
                Some(_) => Some(false),
                None => (self.erased)(&format!("sections/{id}")).then_some(false),
            };
            let (Standing::New(id) | Standing::Here(id)) = standing("section", self.space, &key, SectionId::from_uuid, state);
            self.placed.sections.push(Section { id, ..Section::new(project, named(&section.name, "Untitled section"), order) });
            all.push(Some(id));
        }
        all
    }

    /// The label each name a new task has is, made where there is none.
    fn labels(&mut self, fresh: &[usize]) -> BTreeMap<String, LabelId> {
        let mut known: BTreeMap<String, LabelId> =
            self.snapshot.labels.values().rev().filter(|label| label.deleted_at.is_none()).map(|label| (folded(&label.name), label.id)).collect();
        let names = fresh.iter().flat_map(|at| &self.found.tasks[*at].labels).map(|name| one_line(name)).filter(|name| !name.is_empty());
        let mut new: Vec<String> = Vec::new();
        for name in names {
            if let Some(label) = known.get(&folded(&self.spaced(&name))).copied() {
                known.entry(folded(&name)).or_insert(label);
            }
            if !known.contains_key(&name.to_lowercase()) && !new.iter().any(|other| same_name(other, &name)) {
                new.push(name);
            }
        }
        let last = self.snapshot.labels.values().map(|label| &label.order).max();
        for (name, order) in new.iter().zip(OrderKey::run(last, new.len())) {
            let state = |id| match self.snapshot.labels.get(&id) {
                Some(_) => Some(false),
                None => (self.erased)(&format!("labels/{id}")).then_some(false),
            };
            // By its name alone, whichever app's file it is in: one label is one label.
            let (Standing::New(id) | Standing::Here(id)) = standing("label", "names", &name.to_lowercase(), LabelId::from_uuid, state);
            self.placed.labels.push(Label { id, ..Label::new(name, order) });
            known.insert(name.to_lowercase(), id);
        }
        known
    }

    fn tasks(&mut self, fresh: &[usize], ids: &[Option<TaskId>], keys: &[String], homes: &[ProjectId], sections: &[Option<SectionId>], labels: &BTreeMap<String, LabelId>) {
        let last = self.snapshot.tasks.values().map(|task| &task.order).max();
        // A new task's project, for its subtasks.
        let mut made: BTreeMap<TaskId, ProjectId> = BTreeMap::new();
        for (at, order) in fresh.iter().zip(OrderKey::run(last, fresh.len())) {
            let found = &self.found.tasks[*at];
            let Some(id) = ids[*at] else { continue };
            // Under one that is not here it stands by itself, in the project the file has it in.
            let parent = found.parent.and_then(|parent| ids[parent]);
            let within = parent.and_then(|parent| made.get(&parent).copied().or_else(|| self.snapshot.tasks.get(&parent).map(|task| task.project_id)));
            let project = within.unwrap_or_else(|| found.project.map_or(ProjectId::INBOX, |project| homes[project]));
            made.insert(id, project);
            let mut task = Task {
                id,
                notes: found.notes.clone(),
                parent_id: parent,
                section_id: found.section.filter(|_| parent.is_none()).and_then(|section| sections[section]),
                priority: found.priority,
                labels: found.labels.iter().filter_map(|name| labels.get(&one_line(name).to_lowercase()).copied()).collect(),
                depends: found.depends.iter().filter_map(|other| ids[*other]).filter(|other| *other != id).collect(),
                due: found.due.clone(),
                start: found.start,
                deadline: found.deadline,
                estimate_mins: found.estimate_mins,
                created_at: found.created.unwrap_or(self.now),
                ..Task::new(project, named(&found.title, "Untitled task"), order)
            };
            for (name, text) in &found.custom {
                task.custom.set(&self.snapshot.field_spelled(name), Some(text.clone()));
            }
            self.completions(found, &mut task, &keys[*at]);
            self.placed.tasks.push(task);
        }
    }

    /// The completions of `task`, which is `found`, and `key` in the file.
    fn completions(&mut self, found: &FoundTask, task: &mut Task, key: &str) {
        let made = |which: &str, at: Timestamp, day: Option<Date>| {
            let id = CompletionId::from_uuid(file_id("completion", self.space, &format!("{key}{WITHIN}{which}")));
            TaskCompletion { id, completed_at: at, ..TaskCompletion::new(task.id, day) }
        };
        let mut all: Vec<TaskCompletion> = found.rounds.iter().map(|(day, at)| made(&day.to_string(), *at, Some(*day))).collect();
        if found.done {
            // When is not always said: then the last thing known of it is.
            all.push(made("", found.done_at.or(found.created).unwrap_or(self.now), None));
        }
        if found.done && let Some(due) = &mut task.due {
            // Done for good, so it comes round no more.
            due.recurrence = None;
        }
        self.placed.completions.extend(all);
    }
}

fn named(name: &str, unnamed: &str) -> String {
    let name = one_line(name);
    if name.is_empty() { unnamed.to_owned() } else { name }
}
