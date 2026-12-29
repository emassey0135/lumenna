//! Projects, labels, and saved filters.


use jiff::ZonedDateTime;
use lumenna_core::edit::{self, EditError, ProjectDeletion};
use lumenna_core::id::FilterId;
use lumenna_core::model::{Label, Project, SavedFilter};
use lumenna_core::order::OrderKey;

use crate::error::{LumennaError, Result};
use crate::resolve::{self, order_after};
use crate::tasks::{record, record_or};
use crate::types::{Announced, Change, Direction, Filters, Rows, Weight};
use crate::{Lumenna, named, repaired};


impl Lumenna {
    // -----------------------------------------------------------------------------------
    // Projects
    // -----------------------------------------------------------------------------------

    /// Adds a project, at the top level or under `parent`.
    ///
    /// # Errors
    ///
    /// If there is already a project by that name, or no parent by that one.
    pub fn add_project(&self, name: &str, parent: Option<String>) -> Result<Change> {
        named("project", "a name", name)?;
        self.told(|store| {
            let snapshot = repaired(store);
            if snapshot.project_by_name(name).is_some() {
                return Err(LumennaError::new(format!("there is already a project '{name}'")));
            }
            let mut project =
                Project::new(name, order_after(snapshot.projects.values().map(|p| p.order.clone())));
            if let Some(parent) = parent {
                project.parent_id = Some(resolve::project(&snapshot, &parent)?.id);
            }
            record(store, &edit::create_project(project))
        })
    }

    /// Every project, in order, with how many tasks each holds.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn list_projects(&self) -> Result<Rows> {
        self.told(|store| crate::lists::projects(&repaired(store)))
    }

    /// Renames a project.
    ///
    /// # Errors
    ///
    /// If there is no project by the first name, already one by the second, or it is the Inbox.
    pub fn rename_project(&self, name: &str, to: &str) -> Result<Change> {
        named("project", "a name", to)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            keeps_its_place(&before, "renamed", to != before.name)?;
            if snapshot.project_by_name(to).is_some_and(|other| other.id != before.id) {
                return Err(LumennaError::new(format!("there is already a project '{to}'")));
            }
            let said = format!("Renamed {} to {to}", before.name);
            let mut after = before.clone();
            after.name = to.to_owned();
            let change = edit::update_project(before, after);
            store.apply_recorded(&change)?;
            Ok(Change::announced(said, &change))
        })
    }

    /// Archives a project, keeping its tasks out of active views — or unarchives it, if it
    /// already was.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or it is the Inbox.
    pub fn archive_project(&self, name: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let mut after = before.clone();
            after.archived = !before.archived;
            keeps_its_place(&before, "archived", after.archived)?;
            let said = format!("{} {}", if after.archived { "Archived" } else { "Unarchived" }, before.name);
            let change = edit::update_project(before, after);
            store.apply_recorded(&change)?;
            Ok(Change::announced(said, &change))
        })
    }

    /// Deletes a project. Its tasks go to the trash with it, or to the Inbox when
    /// `keep_tasks` is set.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or it is the Inbox.
    pub fn delete_project(&self, name: &str, keep_tasks: bool) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let target = resolve::project(&snapshot, name)?;
            if target.is_inbox {
                return Err(LumennaError::new("the Inbox cannot be deleted"));
            }
            let disposition = if keep_tasks {
                ProjectDeletion::MoveTasksToInbox
            } else {
                ProjectDeletion::TrashTasks
            };
            let change = edit::trash_project(&snapshot, target.id, disposition)?;
            record(store, &change)
        })
    }

    /// Copies a project with its sections, its tasks and the projects inside it, right after it.
    /// The copy has its name, so it is named by identifier from then on.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or it is the Inbox.
    pub fn duplicate_project(&self, name: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::project(&snapshot, name)?.id;
            record(store, &lumenna_core::copy::duplicate_project(&snapshot, id, &now)?)
        })
    }

    /// Folds one project into another: its tasks, sections and subprojects move there, and it goes
    /// to the trash. For two of one name, as two devices each make one: of those the older is kept,
    /// looking as `into` did, so devices that merge them each way agree.
    ///
    /// # Errors
    ///
    /// If either project does not exist, or is the Inbox.
    pub fn merge_projects(&self, from: &str, into: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let (loser, winner) = (resolve::project(&snapshot, from)?, resolve::project(&snapshot, into)?);
            if loser.is_inbox || winner.is_inbox {
                return Err(LumennaError::new("the Inbox cannot be merged"));
            }
            record(store, &edit::merge_projects(&snapshot, loser.id, winner.id)?)
        })
    }

    /// Sets a project's urgency multiplier, or has it inherit its parent's again.
    ///
    /// This is not a second priority. Task priority is how much one item matters; weight is
    /// how much a whole area matters right now.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or the weight is not a positive number.
    pub fn weigh_project(&self, name: &str, weight: Weight) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            // Said by its name, whatever named it: a row's action names it by its identifier.
            let name = before.name.clone();
            let mut after = before.clone();
            let Weight::Value { value } = weight else {
                let project_id = before.id;
                after.weight = None;
                let change = edit::update_project(before, after);
                if change.is_empty() {
                    return Ok(Change::unchanged("it already inherits its weight"));
                }
                store.apply_recorded(&change)?;
                let inherited = repaired(store).effective_weight(project_id);
                return Ok(Change::announced(
                    format!("{name} now inherits its weight, which is {inherited}"),
                    &change,
                ));
            };
            if !value.is_finite() || value <= 0.0 {
                return Err(LumennaError::new("a weight has to be a positive number"));
            }
            after.weight = Some(value);
            let change = edit::update_project(before, after);
            store.apply_recorded(&change)?;

            let result = Change::announced(format!("{name} now weighs {value}"), &change);
            let (low, high) = Project::WEIGHT_RANGE;
            Ok(if value < low || value > high {
                result.note(format!(
                    "{value} is outside the usual range of {low} to {high}; a wider range \
                     lets one project dominate every ranking"
                ))
            } else {
                result
            })
        })
    }

    // -----------------------------------------------------------------------------------
    // Labels
    // -----------------------------------------------------------------------------------

    /// Adds a label. A leading `@` is ignored.
    ///
    /// # Errors
    ///
    /// If there is already a label by that name.
    pub fn add_label(&self, name: &str) -> Result<Change> {
        named("label", "a name", name)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let name = name.trim_start_matches('@');
            if snapshot.label_by_name(name).is_some() {
                return Err(LumennaError::new(format!("there is already a label '{name}'")));
            }
            let change = edit::create_label(Label::new(
                name,
                order_after(snapshot.labels.values().map(|l| l.order.clone())),
            ));
            record(store, &change)
        })
    }

    /// Every label, in order, with how many tasks wear each.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn list_labels(&self) -> Result<Rows> {
        self.told(|store| crate::lists::labels(&repaired(store)))
    }

    /// Renames a label. Every task wearing it follows.
    ///
    /// # Errors
    ///
    /// If there is no label by the first name, or already one by the second — which is what
    /// [`merge_labels`](Self::merge_labels) is for.
    pub fn rename_label(&self, name: &str, to: &str) -> Result<Change> {
        named("label", "a name", to)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::label(&snapshot, name)?.clone();
            let to = to.trim_start_matches('@');
            if snapshot.label_by_name(to).is_some_and(|other| other.id != before.id) {
                return Err(LumennaError::new(format!(
                    "there is already a label '{to}'; merge them to fold one into the other"
                )));
            }
            let mut after = before.clone();
            after.name = to.to_owned();
            record(store, &edit::update_label(before, after))
        })
    }

    /// Folds one label into another, for when a typo made a near-duplicate. Of two of one name the
    /// older is kept, as [`merge_projects`](Self::merge_projects) keeps it.
    ///
    /// # Errors
    ///
    /// If either label does not exist.
    pub fn merge_labels(&self, from: &str, into: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let loser = resolve::label(&snapshot, from)?.id;
            let winner = resolve::label(&snapshot, into)?.id;
            let change = edit::merge_labels(&snapshot, loser, winner)?;
            record(store, &change)
        })
    }

    /// Deletes a label. Tasks wearing it simply stop showing it.
    ///
    /// # Errors
    ///
    /// If there is no label by that name.
    pub fn delete_label(&self, name: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let target = resolve::label(&snapshot, name)?.id;
            let change = edit::trash_label(&snapshot, target)?;
            store.apply_recorded(&change)?;
            // Worth stating, because it surprises people: the tasks are untouched.
            Ok(Change::announced(
                format!("{}; tasks that wore it are unchanged", change.description),
                &change,
            ))
        })
    }

    // -----------------------------------------------------------------------------------
    // Saved filters
    // -----------------------------------------------------------------------------------

    /// Saves a filter query under a name.
    ///
    /// Checked now, so a broken query is caught here rather than the first time it is used,
    /// but stored as text: a saved filter containing `today` has to mean today at
    /// evaluation time.
    ///
    /// # Errors
    ///
    /// If the query cannot be read.
    pub fn add_filter(&self, name: &str, query: &str) -> Result<Change> {
        named("saved filter", "a name", name)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let (expr, sort) = resolve::list_query(&snapshot, query)?;
            let change = edit::create_filter(SavedFilter {
                id: FilterId::new(),
                name: name.to_owned(),
                query: query.to_owned(),
                order: order_after(snapshot.saved_filters.values().map(|f| f.order.clone())),
                color: None,
                deleted_at: None,
            });
            store.apply_recorded(&change)?;
            Ok(Change::announced(format!("Saved {name}: {}", resolve::described(&expr, sort)), &change))
        })
    }

    /// The saved filters, in order.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn list_filters(&self) -> Result<Filters> {
        self.told(|store| crate::lists::filters(&repaired(store)))
    }

    /// Deletes a saved filter by name.
    ///
    /// # Errors
    ///
    /// If there is no filter by that name, or no colour of the palette's by that one.
    pub fn delete_filter(&self, name: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let target = resolve::filter(&snapshot, name)?;
            let change = edit::trash_filter(&snapshot, target.id)?;
            record_or(store, &change, "that filter is already gone")
        })
    }
}

/// Refuses what would take the Inbox from its name or place: its row offers none of it
/// (`actions::project`), so whatever did it could not be put back from an app. `done` is what
/// it would be; `changes` is whether it would be anything else than it is.
fn keeps_its_place(project: &Project, done: &str, changes: bool) -> Result<()> {
    if project.is_inbox && changes {
        return Err(LumennaError::new(format!("the Inbox cannot be {done}")));
    }
    Ok(())
}

impl Lumenna {
    /// Moves a project under another, or to the top level when `parent` is absent.
    ///
    /// # Errors
    ///
    /// If either project does not exist, it is the Inbox, or the move would put a project
    /// inside itself.
    pub fn move_project(&self, name: &str, parent: Option<String>) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let parent = parent.map(|p| resolve::project(&snapshot, &p).map(|p| p.id)).transpose()?;
            keeps_its_place(&before, "moved", parent != before.parent_id)?;
            // A local move that closes a cycle is a mistake this device can see; merge can
            // still make one, which `repair` handles.
            let mut ancestor = parent;
            while let Some(id) = ancestor {
                if id == before.id {
                    return Err(EditError::WouldCycle.into());
                }
                ancestor = snapshot.projects.get(&id).and_then(|p| p.parent_id);
            }
            let mut after = before.clone();
            after.parent_id = parent;
            after.order = order_after(
                snapshot
                    .projects
                    .values()
                    .filter(|p| p.parent_id == parent && p.id != before.id)
                    .map(|p| p.order.clone()),
            );
            let change = edit::update_project(before, after);
            record_or(store, &change, "it is already there")
        })
    }

    /// Moves a project one place up or down among its siblings.
    ///
    /// # Errors
    ///
    /// If there is no project by that name.
    pub fn reorder_project(&self, name: &str, direction: Direction) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let siblings: Vec<(lumenna_core::id::ProjectId, OrderKey)> = snapshot
                .projects
                .values()
                .filter(|p| p.deleted_at.is_none() && p.parent_id == before.parent_id)
                .map(|p| (p.id, p.order.clone()))
                .collect();
            let Some(order) = moved(&siblings, before.id, direction)? else {
                return Ok(Change::unchanged(edge(direction)));
            };
            let mut after = before.clone();
            after.order = order;
            record(store, &edit::update_project(before, after))
        })
    }

    /// Moves a label one place up or down.
    ///
    /// # Errors
    ///
    /// If there is no label by that name, or no colour of the palette's by that one.
    pub fn reorder_label(&self, name: &str, direction: Direction) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::label(&snapshot, name)?.clone();
            let siblings: Vec<_> = snapshot
                .labels
                .values()
                .filter(|l| l.deleted_at.is_none())
                .map(|l| (l.id, l.order.clone()))
                .collect();
            let Some(order) = moved(&siblings, before.id, direction)? else {
                return Ok(Change::unchanged(edge(direction)));
            };
            let mut after = before.clone();
            after.order = order;
            record(store, &edit::update_label(before, after))
        })
    }

    /// Gives a project a colour by name — `red`, `teal` — or takes it away. A colour is never
    /// the only thing that says which is which: the name always shows.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or no colour of the palette's by that one.
    pub fn recolour_project(&self, name: &str, colour: Option<String>) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let mut after = before.clone();
            after.color = match colour { Some(name) => lumenna_records::colours::colour_named(&name)?, None => None };
            let change = edit::update_project(before, after);
            record_or(store, &change, "it is already that colour")
        })
    }

    /// Gives a project one emoji to draw beside its name, or takes it off with an empty line
    /// or `none`. It is never said: the name is.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, or what is given is not one emoji.
    pub fn set_project_emoji(&self, name: &str, emoji: &str) -> Result<Change> {
        let emoji = lumenna_records::colours::emoji_given(emoji)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let mut after = before.clone();
            let unchanged = if emoji.is_none() { "it has no emoji" } else { "it already has that emoji" };
            after.emoji = emoji;
            let change = edit::update_project(before, after);
            record_or(store, &change, unchanged)
        })
    }

    /// Changes what of a project is given, as one change to undo: its name (`to`), its colour
    /// by the palette's name, its emoji (`none` takes either away), and the person's own
    /// fields (`custom::given`'s lines). What is not given is
    /// left as it is, so a concurrent change to it elsewhere stands.
    ///
    /// # Errors
    ///
    /// If there is no project by that name, already another by the new one, it is the Inbox and
    /// another name for it is given, no colour of the
    /// palette's by that name, what is given as its emoji is not one emoji, or a line gives no
    /// field.
    pub fn edit_project(&self, name: &str, to: Option<&str>, colour: Option<&str>, emoji: Option<&str>, fields: Option<&[String]>) -> Result<Change> {
        if let Some(to) = to {
            named("project", "a name", to)?;
        }
        let colour = colour.map(lumenna_records::colours::colour_named).transpose()?;
        let emoji = emoji.map(lumenna_records::colours::emoji_given).transpose()?;
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::project(&snapshot, name)?.clone();
            let mut after = before.clone();
            if let Some(to) = to {
                keeps_its_place(&before, "renamed", to != before.name)?;
                if snapshot.project_by_name(to).is_some_and(|other| other.id != before.id) {
                    return Err(LumennaError::new(format!("there is already a project '{to}'")));
                }
                to.clone_into(&mut after.name);
            }
            if let Some(colour) = colour {
                after.color = colour;
            }
            if let Some(emoji) = emoji {
                after.emoji = emoji;
            }
            if let Some(fields) = fields {
                after.custom = lumenna_records::custom::given(&snapshot, &after.custom, fields)?;
            }
            let renamed_alone = Project { name: before.name.clone(), ..after.clone() } == before && after.name != before.name;
            let change = edit::update_project(before.clone(), after.clone());
            if renamed_alone {
                store.apply_recorded(&change)?;
                return Ok(Change::announced(format!("Renamed {} to {}", before.name, after.name), &change));
            }
            record_or(store, &change, "nothing changed")
        })
    }

    /// Gives a saved filter a colour, by name, or clears it with `None`.
    ///
    /// # Errors
    ///
    /// If there is no filter by that name, or no colour of the palette's by that one.
    pub fn recolour_filter(&self, name: &str, colour: Option<String>) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::filter(&snapshot, name)?.clone();
            let mut after = before.clone();
            after.color = match colour { Some(name) => lumenna_records::colours::colour_named(&name)?, None => None };
            let change = edit::update_filter(before, after);
            record_or(store, &change, "it is already that colour")
        })
    }

    /// Gives a label a colour by name — `red`, `teal` — or takes it away. A colour is never
    /// the only thing that says which label is which: the name always shows.
    ///
    /// # Errors
    ///
    /// If there is no label by that name, or no colour of the palette's by that one.
    pub fn recolour_label(&self, name: &str, colour: Option<String>) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::label(&snapshot, name)?.clone();
            let mut after = before.clone();
            after.color = match colour { Some(name) => lumenna_records::colours::colour_named(&name)?, None => None };
            let change = edit::update_label(before, after);
            record_or(store, &change, "it is already that colour")
        })
    }

    /// Renames a saved filter or changes its query; `None` leaves either alone.
    ///
    /// # Errors
    ///
    /// If there is no filter by that name, or no colour of the palette's by that one. another already has the new one, or the new query
    /// cannot be read.
    pub fn edit_filter(
        &self,
        name: &str,
        rename: Option<String>,
        query: Option<String>,
    ) -> Result<Change> {
        if let Some(to) = &rename {
            named("saved filter", "a name", to)?;
        }
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::filter(&snapshot, name)?.clone();
            let mut after = before.clone();
            if let Some(rename) = rename {
                if snapshot.saved_filters.values().any(|f| {
                    f.deleted_at.is_none() && f.id != before.id && f.name.eq_ignore_ascii_case(&rename)
                }) {
                    return Err(LumennaError::new(format!("there is already a filter '{rename}'")));
                }
                after.name = rename;
            }
            let mut readback = None;
            if let Some(query) = query {
                // Checked now, stored as text.
                let (expr, sort) = resolve::list_query(&snapshot, &query)?;
                readback = Some(resolve::described(&expr, sort));
                after.query = query;
            }
            let change = edit::update_filter(before, after);
            if change.is_empty() {
                return Ok(Change::unchanged("nothing changed"));
            }
            store.apply_recorded(&change)?;
            let result = Change::of(&change);
            Ok(match readback {
                Some(understood) => result.note(understood),
                None => result,
            })
        })
    }

    /// Moves a saved filter one place up or down.
    ///
    /// # Errors
    ///
    /// If there is no filter by that name, or no colour of the palette's by that one.
    pub fn reorder_filter(&self, name: &str, direction: Direction) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let before = resolve::filter(&snapshot, name)?.clone();
            let siblings: Vec<_> = snapshot
                .saved_filters
                .values()
                .filter(|f| f.deleted_at.is_none())
                .map(|f| (f.id, f.order.clone()))
                .collect();
            let Some(order) = moved(&siblings, before.id, direction)? else {
                return Ok(Change::unchanged(edge(direction)));
            };
            let mut after = before.clone();
            after.order = order;
            record(store, &edit::update_filter(before, after))
        })
    }
}

pub(crate) const fn edge(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "it is already first",
        Direction::Down => "it is already last",
    }
}

/// The order key that puts `id` one place up or down among `siblings`, or `None` at the end
/// of the list. Only the moved record gets a new key — a single last-writer-wins string, so a
/// concurrent reorder elsewhere merges rather than fighting over a list.
pub(crate) fn moved<I: Ord + Copy>(
    siblings: &[(I, OrderKey)],
    id: I,
    direction: Direction,
) -> Result<Option<OrderKey>> {
    let mut sorted: Vec<&(I, OrderKey)> = siblings.iter().collect();
    sorted.sort_by(|a, b| a.1.cmp_with(&a.0, &b.1, &b.0));
    let Some(at) = sorted.iter().position(|(sibling, _)| *sibling == id) else {
        return Ok(None);
    };
    let (before, after) = match direction {
        Direction::Up if at == 0 => return Ok(None),
        Direction::Up => (at.checked_sub(2).map(|i| &sorted[i].1), Some(&sorted[at - 1].1)),
        Direction::Down if at + 1 == sorted.len() => return Ok(None),
        Direction::Down => (Some(&sorted[at + 1].1), sorted.get(at + 2).map(|s| &s.1)),
    };
    OrderKey::between(before, after)
        .map(Some)
        .map_err(|e| LumennaError::new(e.to_string()))
}

