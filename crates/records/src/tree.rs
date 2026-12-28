//! Projects in the order a tree of them is read.

use std::collections::{BTreeMap, BTreeSet};

use lumenna_core::id::ProjectId;
use lumenna_core::model::Project;
use lumenna_core::snapshot::Snapshot;

/// How deep a project sits, stopping at a cycle merge may have made.
/// Live projects with their depths, each followed by its own subprojects, siblings in their
/// order. A list sorted by order alone puts a subproject wherever its key falls, which in a
/// list that shows depth reads as a child of whatever is above it. A project whose parent is
/// gone is at the top.
pub fn in_tree_order(snapshot: &Snapshot) -> Vec<(&Project, u32)> {
    let live: Vec<&Project> = snapshot.projects.values().filter(|p| p.deleted_at.is_none()).collect();
    let ids: BTreeSet<ProjectId> = live.iter().map(|p| p.id).collect();
    let mut children: BTreeMap<Option<ProjectId>, Vec<&Project>> = BTreeMap::new();
    for project in &live {
        let parent = project.parent_id.filter(|id| ids.contains(id) && *id != project.id);
        children.entry(parent).or_default().push(project);
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
    }
    let mut ordered = Vec::with_capacity(live.len());
    let mut seen = BTreeSet::new();
    let mut stack: Vec<(&Project, u32)> =
        children.get(&None).into_iter().flatten().rev().map(|p| (*p, 0)).collect();
    while let Some((project, depth)) = stack.pop() {
        if !seen.insert(project.id) {
            continue;
        }
        ordered.push((project, depth));
        if let Some(under) = children.get(&Some(project.id)) {
            stack.extend(under.iter().rev().map(|p| (*p, depth + 1)));
        }
    }
    // A cycle that repair has not broken yet is unreachable from the top; list it anyway.
    for project in live {
        if seen.insert(project.id) {
            ordered.push((project, 0));
        }
    }
    ordered
}

/// The choice of no section, in Move to Section's pick and the task form's Section field.
pub const NO_SECTION: &str = "No Section";

/// What names `project` among the Project field's choices: its name, or its identifier where one
/// made before it has that name, which the name finds.
#[must_use]
pub fn project_choice(snapshot: &Snapshot, project: &Project) -> String {
    match snapshot.project_by_name(&project.name) {
        Some(first) if first.id != project.id => project.id.to_string(),
        _ => project.name.clone(),
    }
}

/// What a task's Section field offers when its form holds `project` (as [`project_choice`] names
/// it, or typed): No Section
/// first, held as empty, then the project's sections in their order, `id` each one's name as
/// `task_edit` takes it. Nothing for a project with no sections, or no project of that name.
#[must_use]
pub fn section_options(snapshot: &Snapshot, project: &str) -> Vec<crate::Choice> {
    let Ok(project) = crate::resolve::project(snapshot, project.trim()) else { return Vec::new() };
    let sections = snapshot.sections_of(project.id);
    if sections.is_empty() {
        return Vec::new();
    }
    std::iter::once(crate::Choice { id: String::new(), title: NO_SECTION.to_owned(), ..crate::Choice::default() })
        .chain(sections.into_iter().map(|s| crate::Choice { id: s.name.clone(), title: s.name.clone(), ..crate::Choice::default() }))
        .collect()
}

/// The projects a task's Project field offers, in tree order: every one not archived, `id` as
/// [`project_choice`] names it and `task_edit` takes it.
#[must_use]
pub fn project_options(snapshot: &Snapshot) -> Vec<crate::Choice> {
    in_tree_order(snapshot)
        .into_iter()
        .filter(|(project, _)| !project.archived)
        .map(|(project, depth)| crate::Choice { id: project_choice(snapshot, project), title: project.name.clone(), depth, ..crate::Choice::default() })
        .collect()
}
