//! Where the person was, as text a shell can keep: a platform that ends an app in the background
//! opens it again where they left it (Android), from the texts of the screens they had open.
//!
//! What is kept is only which screen, never what it showed: a place goes by its record's identifier
//! ([`Place::id`]), so one renamed meanwhile opens under its new name, and one gone is not opened.

use lumenna_core::snapshot::Snapshot;
use lumenna_records::places::{Place, SidebarGroup};
use serde::{Deserialize, Serialize};

/// A screen of a shell's, one of those open over each other.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Route {
    /// A place: `Event::Open` shows it, saying nothing.
    Place(Place),
    /// A heading's own screen: every project, label, saved filter or calendar.
    Group(SidebarGroup),
    /// A task's details, by its identifier: `DetailsEvent::Show`.
    Task(String),
    /// The list of settings pages.
    Settings,
    /// One of them, by its id (`SettingsPage::id`).
    SettingsPage(String),
    /// A screen of the shell's own (Browse), by whatever text it is known there.
    Shell(String),
}

const GROUPS: [(&str, SidebarGroup); 4] = [
    ("group:projects", SidebarGroup::Projects),
    ("group:labels", SidebarGroup::Labels),
    ("group:filters", SidebarGroup::Filters),
    ("group:calendars", SidebarGroup::Calendars),
];

impl Route {
    /// The route as text, which [`Route::of_id`] reads again. A place's and a task's are what
    /// `Event::Launch` takes too.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Place(place) => place.id(),
            Self::Group(group) => GROUPS.iter().find(|(_, of)| of == group).map(|(id, _)| (*id).to_owned()).unwrap_or_default(),
            Self::Task(id) => format!("task:{id}"),
            Self::Settings => "settings".to_owned(),
            Self::SettingsPage(id) => format!("settings:{id}"),
            Self::Shell(id) => id.clone(),
        }
    }

    /// The route `text` names: the shell's own where it is no other.
    #[must_use]
    pub fn of_id(text: &str) -> Self {
        if let Some((_, group)) = GROUPS.iter().find(|(id, _)| *id == text) {
            return Self::Group(*group);
        }
        if let Some(place) = Place::of_id(text) {
            return Self::Place(place);
        }
        match text.split_once(':') {
            Some(("task", id)) => Self::Task(id.to_owned()),
            Some(("settings", id)) => Self::SettingsPage(id.to_owned()),
            _ if text == "settings" => Self::Settings,
            _ => Self::Shell(text.to_owned()),
        }
    }

    /// The route as the store has it now; none for a place or a task deleted since.
    fn found(self, snapshot: &Snapshot) -> Option<Self> {
        match self {
            Self::Place(place) => place.found(snapshot).ok().map(Self::Place),
            // One in the trash still has its details, opened from there.
            Self::Task(id) => id.parse().is_ok_and(|id| snapshot.tasks.contains_key(&id)).then_some(Self::Task(id)),
            route => Some(route),
        }
    }
}

/// What the screens kept as `ids` are now, the first opened first: each place under the name it has
/// now, up to the first whose record has gone, since what was over it was opened from it.
#[must_use]
pub fn reopened(ids: &[String], snapshot: &Snapshot) -> Vec<Route> {
    ids.iter().map_while(|id| Route::of_id(id).found(snapshot)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::model::{Project, Task};
    use lumenna_core::order::OrderKey;

    #[test]
    fn every_route_reads_back_from_its_text() {
        let places = crate::screen_actions::every_kind_of_place().into_iter().map(|mut place| {
            if let Place::Project { id, .. } | Place::Label { id, .. } | Place::Filter { id, .. } | Place::Calendar { id, .. } = &mut place {
                *id = lumenna_core::id::ProjectId::new().to_string();
            }
            Route::Place(place)
        });
        let groups = GROUPS.iter().map(|(_, group)| Route::Group(*group));
        let pages = lumenna_records::fields::settings_pages(false, false).into_iter().map(|page| Route::SettingsPage(page.id));
        let rest = [Route::Task("t".to_owned()), Route::Settings, Route::Shell("browse".to_owned())];
        for route in places.chain(groups).chain(pages).chain(rest) {
            assert_eq!(Route::of_id(&route.id()).id(), route.id());
            assert_eq!(std::mem::discriminant(&Route::of_id(&route.id())), std::mem::discriminant(&route), "{}", route.id());
        }
    }

    #[test]
    fn screens_reopen_under_the_names_their_records_have_now_up_to_the_first_gone() {
        let mut snapshot = Snapshot::default();
        let mut project = Project::new("Garden", OrderKey::middle());
        let task = Task::new(project.id, "Weed", OrderKey::middle());
        let kept = [
            Route::Shell("browse".to_owned()),
            Route::Group(SidebarGroup::Projects),
            Route::Place(Place::project(&project)),
            Route::Task(task.id.to_string()),
        ]
        .map(|route| route.id());
        project.name = "Allotment".to_owned();
        let (project_id, task_id) = (project.id, task.id);
        snapshot.projects.insert(project.id, project.clone());
        snapshot.tasks.insert(task.id, task);
        let open = reopened(&kept, &snapshot);
        assert_eq!(open[2], Route::Place(Place::project(&project)), "by its new name");
        assert_eq!(open.len(), 4);
        snapshot.tasks.remove(&task_id);
        assert_eq!(reopened(&kept, &snapshot).len(), 3);
        snapshot.projects.get_mut(&project_id).unwrap().deleted_at = Some(lumenna_core::time::now());
        assert_eq!(reopened(&kept, &snapshot).last(), Some(&Route::Group(SidebarGroup::Projects)));
    }
}
