//! The listings: tasks by query, projects, labels and saved filters, each a function of the
//! snapshot alone.

use jiff::ZonedDateTime;
use lumenna_core::filter::{Context, Expr, Predicate};
use lumenna_core::model::{Label, Project, SavedFilter};
use lumenna_core::row::{Role, Row, RowId};
use lumenna_core::snapshot::Snapshot;

use crate::error::Result;
use crate::resolve;
use crate::tree::in_tree_order;
use crate::types::{FilterView, Filters, Query, Rows, Unresolved, name_kind};
use crate::words::{count_line, to_u32};


/// Tasks matching a filter query, or every open task for an empty one, most urgent first unless
/// the store or the query says otherwise.
///
/// # Errors
///
/// If the query cannot be read; the message says where and what was expected.
pub fn tasks(snapshot: &Snapshot, query: &str, now: &ZonedDateTime) -> Result<Rows> {
    let (expr, sort) = resolve::list_query(snapshot, query)?;
    let cx = Context::new(snapshot, now);

    let unresolved: Vec<Unresolved> = expr
        .unresolved(snapshot)
        .into_iter()
        .map(|name| Unresolved {
            kind: name_kind(name.kind).to_owned(),
            name: name.name,
            suggestion: name.suggestion,
        })
        .collect();
    let notices: Vec<String> = unresolved
        .iter()
        .map(|name| {
            let hint = name
                .suggestion
                .as_deref()
                .map_or_else(String::new, |near| format!(" — did you mean '{near}'?"));
            format!("no {} called '{}'{hint}", name.kind, name.name)
        })
        .collect();

    let order = sort.unwrap_or(snapshot.settings.task_order);
    // A project's own listing is headed by its sections, and shows everything not done in it,
    // Someday and a start still to come with the rest; any other query lists tasks alone, and
    // leaves those out unless it asks for them.
    let project = snapshot
        .projects
        .values()
        .find(|p| p.deleted_at.is_none() && query.trim() == crate::project_reference(p.name.clone()));
    let projected = match project {
        Some(project) => snapshot.project_rows(project.id, &expr, &cx, order),
        None => snapshot.task_rows_sorted(&expr, &cx, order),
    };
    let tasks = projected.iter().filter(|row| row.role == Role::Task).count();
    let mut rows = Rows::new(&projected, "task");
    // Numbered within their kinds, as a day's blocks and sittings are: the third task is row 3
    // whatever headings come before it.
    let mut counted: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for row in &mut rows.rows {
        let next = counted.entry(row.role.clone()).or_default();
        *next += 1;
        row.row = *next;
    }
    // The count says the tasks, never the headings among them.
    rows.announcement = count_line(tasks, "task");
    if !query.trim().is_empty() {
        rows.query = Some(Query {
            text: query.to_owned(),
            description: resolve::described(&expr, sort),
            unresolved,
        });
    }
    rows.notices = notices;
    // A place's own query reads as that place: a project, a label.
    let is = |reference: String| query.trim() == reference;
    rows.empty = match query.trim() {
        "" => "No open tasks.".to_owned(),
        "deleted" => "The trash is empty.".to_owned(),
        _ if snapshot.projects.values().any(|p| p.deleted_at.is_none() && is(crate::project_reference(p.name.clone()))) => {
            "No open tasks in this project.".to_owned()
        }
        _ if snapshot.labels.values().any(|l| l.deleted_at.is_none() && is(crate::label_reference(l.name.clone()))) => {
            "No open task has this label.".to_owned()
        }
        _ => "No tasks match this filter.".to_owned(),
    };
    crate::actions::fill_rows(&mut rows, snapshot);
    Ok(rows)
}

/// Tasks whose title or notes contain `text`.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn search(snapshot: &Snapshot, text: &str, now: &ZonedDateTime) -> Result<Rows> {
    let expr = Expr::Predicate(Predicate::Search(text.to_owned()));
    let cx = Context::new(snapshot, now);
    let mut rows = Rows::new(&snapshot.task_rows(&expr, &cx), "task");
    rows.empty = format!("No task has {text} in it.");
    crate::actions::fill_rows(&mut rows, snapshot);
    Ok(rows)
}

/// Every project, in tree order, with how many open tasks each holds.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn projects(snapshot: &Snapshot) -> Result<Rows> {
    let live = in_tree_order(snapshot);
    let count = to_u32(live.len());
    let facts = snapshot.facts();
    let rows: Vec<Row> = live
        .iter()
        .enumerate()
        .map(|(index, (project, depth))| {
            // Open tasks: a project of two hundred finished ones is not two hundred
            // tasks' worth of anything.
            let tasks = snapshot
                .tasks
                .values()
                .filter(|t| t.project_id == project.id && !t.is_deleted())
                .filter(|t| !facts.is_completed(t))
                .count();
            let mut value = count_line(tasks, "open task");
            let weight = snapshot.effective_weight(project.id);
            if (weight - Project::NEUTRAL_WEIGHT).abs() > f32::EPSILON {
                value.push_str(&format!(", weight {weight}"));
            }
            // Said in words, never colour alone.
            if let Some(colour) = &project.color {
                value.push_str(&format!(", {colour}"));
            }
            Row {
                id: RowId::Project(project.id),
                role: Role::Project,
                depth: *depth,
                index: to_u32(index) + 1,
                count,
                expanded: None,
                checked: None,
                title: project.name.clone(),
                state: Vec::new(),
                due: None,
                due_time: None,
                value: Some(value),
                hint: None,
                priority: None,
            }
        })
        .collect();
    let mut rows = Rows::new(&rows, "project");
    // Archived is a state of the row, not a word in its value, so a client can offer
    // to unarchive without reading prose. Core's states are a task's; this is not.
    for (row, (project, _)) in rows.rows.iter_mut().zip(&live) {
        if project.archived {
            row.state.push("archived".to_owned());
        }
    }
    crate::actions::fill_rows(&mut rows, snapshot);
    Ok(rows)
}

/// Every label, in order, with how many open tasks wear it.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn labels(snapshot: &Snapshot) -> Result<Rows> {
    let mut live: Vec<&Label> =
        snapshot.labels.values().filter(|l| l.deleted_at.is_none()).collect();
    live.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
    let count = to_u32(live.len());
    let facts = snapshot.facts();
    let rows: Vec<Row> = live
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let used = snapshot
                .tasks
                .values()
                .filter(|t| t.labels.contains(&label.id) && !t.is_deleted())
                .filter(|t| !facts.is_completed(t))
                .count();
            let mut value = count_line(used, "open task");
            // Said in words, never colour alone.
            if let Some(colour) = &label.color {
                value.push_str(&format!(", {colour}"));
            }
            Row {
                id: RowId::Label(label.id),
                role: Role::Label,
                depth: 0,
                index: to_u32(index) + 1,
                count,
                expanded: None,
                checked: None,
                title: label.name.clone(),
                state: Vec::new(),
                due: None,
                due_time: None,
                value: Some(value),
                hint: None,
                priority: None,
            }
        })
        .collect();
    let mut rows = Rows::new(&rows, "label");
    crate::actions::fill_rows(&mut rows, snapshot);
    Ok(rows)
}

/// Every saved filter, in order.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn filters(snapshot: &Snapshot) -> Result<Filters> {
    let mut live: Vec<&SavedFilter> =
        snapshot.saved_filters.values().filter(|f| f.deleted_at.is_none()).collect();
    live.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
    Ok(Filters {
        announcement: count_line(live.len(), "filter"),
        notices: Vec::new(),
        count: to_u32(live.len()),
        filters: live
            .iter()
            .enumerate()
            .map(|(index, saved)| FilterView {
                row: to_u32(index + 1),
                id: saved.id.to_string(),
                name: saved.name.clone(),
                query: saved.query.clone(),
                colour: saved.color.clone(),
                swatch: crate::types::Swatch::of(saved.color.as_deref()),
                actions: crate::actions::filter(snapshot, saved),
            })
            .collect(),
        empty: crate::places::SidebarGroup::Filters.empty(),
    })
}

/// How far back History looks.
pub const HISTORY_DAYS: i64 = 14;

/// What was done, newest first: each task once, at the latest time it was completed or worked
/// in a block over the last [`HISTORY_DAYS`] days, with how long it was worked in that time.
/// One row a task, so a list keyed by its rows, and the details beside it, hold it as any task.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn history(snapshot: &Snapshot, now: &ZonedDateTime) -> Result<Rows> {
    use std::collections::BTreeMap;
    let today = now.date();
    // Fourteen days, today the last of them: fourteen back from today would be fifteen.
    let since = today.checked_sub(jiff::Span::new().days(HISTORY_DAYS - 1)).unwrap_or(today);
    let zone = now.time_zone().clone();
    // The latest event per task: when, whether it was a completion, the block it was in.
    let mut latest: BTreeMap<lumenna_core::id::TaskId, (jiff::civil::DateTime, bool, Option<String>)> = BTreeMap::new();
    let mut worked: BTreeMap<lumenna_core::id::TaskId, u32> = BTreeMap::new();
    let mut note = |task, at: jiff::civil::DateTime, done: bool, block: Option<String>| {
        let entry = latest.entry(task).or_insert((at, done, block.clone()));
        if at > entry.0 {
            *entry = (at, done, block);
        }
    };
    for completion in snapshot.completions.values() {
        let at = completion.completed_at.to_zoned_datetime(zone.clone()).datetime();
        if at.date() >= since {
            note(completion.task_id, at, true, None);
        }
    }
    for sitting in snapshot.assignments.values().filter(|a| a.accumulated_mins > 0) {
        let Some(series) = snapshot.series.get(&sitting.block_ref.series_id()) else { continue };
        let Some(day) = snapshot.assignment_date(sitting) else { continue };
        if day < since || day > today {
            continue;
        }
        *worked.entry(sitting.task_id).or_default() += sitting.accumulated_mins;
        note(sitting.task_id, day.to_datetime(series.start_time), false, Some(series.title.clone()));
    }
    let facts = snapshot.facts();
    let mut done: Vec<_> = latest
        .into_iter()
        .filter_map(|(id, event)| Some((snapshot.tasks.get(&id).filter(|t| !t.is_deleted())?, event)))
        .collect();
    done.sort_by_key(|(_, (at, _, _))| std::cmp::Reverse(*at));
    let count = to_u32(done.len());
    let rows: Vec<Row> = done
        .iter()
        .enumerate()
        .map(|(index, (task, (at, completed, block)))| {
            let minutes = worked.get(&task.id).copied().unwrap_or(0);
            let value = match (completed, block, minutes) {
                (false, Some(block), m) => Some(format!("{} in {block}", crate::words::duration(m))),
                (true, _, 0) => None,
                (true, _, m) => Some(format!("after {} worked", crate::words::duration(m))),
                (false, None, _) => None,
            };
            Row {
                id: RowId::Task(task.id),
                role: Role::Task,
                depth: 0,
                index: to_u32(index) + 1,
                count,
                expanded: None,
                checked: Some(facts.is_completed(task)),
                title: task.title.clone(),
                state: Vec::new(),
                // "completed yesterday" or "worked today", said with its time as a due date is.
                due: Some(format!("{} {}", if *completed { "completed" } else { "worked" }, lumenna_core::time::day_words(at.date(), today))),
                due_time: Some(at.time()),
                value,
                hint: None,
                priority: None,
            }
        })
        .collect();
    let mut listed = Rows::new(&rows, "task");
    listed.announcement = match rows.len() {
        0 => "Nothing done".to_owned(),
        n => format!("{} done in the last two weeks", crate::words::capitalised(&count_line(n, "task"))),
    };
    listed.empty = "Nothing done in the last two weeks.".to_owned();
    crate::actions::fill_rows(&mut listed, snapshot);
    Ok(listed)
}

/// How many days Upcoming shows, today the first of them: a week.
pub const UPCOMING_DAYS: i16 = 7;

/// The days ahead at once, today first (`UPCOMING_DAYS`): each day a heading, under it its
/// blocks in time order (each with its start as `due_time` and its end as `ends`, said as the
/// day says a block), then the open tasks due, starting or with their deadline that day, most
/// urgent first. A task starting later or Someday is not left out here: its start is what
/// puts it on its day. A day with nothing on it says so.
///
/// # Errors
///
/// If a block's repetition cannot be read.
pub fn upcoming(snapshot: &Snapshot, now: &ZonedDateTime) -> Result<Rows> {
    use lumenna_core::model::Task;
    let today = now.date();
    let cx = Context::new(snapshot, now);
    let facts = cx.facts();
    let open: Vec<&Task> = snapshot.tasks.values().filter(|t| !t.is_deleted() && !facts.is_completed(t)).collect();
    let mut rows: Vec<Row> = Vec::new();
    // Each block's end, by its row's place, set once the rows are numbered.
    let mut ends: Vec<(usize, String)> = Vec::new();
    for offset in 0..UPCOMING_DAYS {
        let Some(day) = today.checked_add(jiff::Span::new().days(offset)).ok() else { break };
        let plan = crate::plan::plan(snapshot, day, now)?;
        let mut tasks: Vec<&Task> = open.iter().copied().filter(|t| lumenna_core::when::falls_on(t, day)).collect();
        // A time due that day first, in time order; then the rest most urgent first.
        let urgency = |t: &Task| lumenna_core::urgency::urgency(snapshot, facts, t, now, &snapshot.settings.urgency).score;
        let timed = |t: &Task| t.due.as_ref().filter(|due| due.date == day).and_then(|due| due.time);
        tasks.sort_by(|a, b| match (timed(a), timed(b)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => urgency(b).total_cmp(&urgency(a)).then(a.id.cmp(&b.id)),
        });
        let under = plan.blocks.len() + tasks.len();
        let said: Vec<String> = [(plan.blocks.len(), "block"), (tasks.len(), "task")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, noun)| count_line(n, noun))
            .collect();
        rows.push(Row {
            id: RowId::Day(day),
            role: Role::Group,
            depth: 0,
            index: u32::try_from(offset).unwrap_or(0) + 1,
            count: u32::try_from(UPCOMING_DAYS).unwrap_or(0),
            expanded: (under > 0).then_some(true),
            checked: None,
            title: crate::words::capitalised(&lumenna_core::time::day_words(day, today)),
            state: Vec::new(),
            due: None,
            due_time: None,
            value: Some(if said.is_empty() { "nothing planned".to_owned() } else { lumenna_core::words::listed(&said) }),
            hint: None,
            priority: None,
        });
        let count = to_u32(under);
        for (index, block) in plan.blocks.iter().enumerate() {
            let Ok(series) = block.series.parse() else { continue };
            ends.push((rows.len(), block.end.clone()));
            rows.push(Row {
                id: RowId::Occurrence(series, day),
                role: Role::Block,
                depth: 1,
                index: to_u32(index) + 1,
                count,
                expanded: None,
                checked: None,
                title: block.title.clone(),
                state: Vec::new(),
                due: None,
                due_time: block.start.parse().ok(),
                value: (!block.details.is_empty()).then(|| block.details.join(", ")),
                hint: None,
                priority: None,
            });
        }
        for (index, task) in tasks.iter().enumerate() {
            rows.push(lumenna_core::row::task_row(&cx, task, 1, to_u32(plan.blocks.len() + index) + 1, count, None));
        }
    }
    let days = rows.iter().filter(|row| row.role == Role::Group).count();
    let mut listed = Rows::new(&rows, "day");
    // What the days hold in all, said with how many: "7 days, 3 blocks and 5 tasks".
    let blocks = rows.iter().filter(|row| row.role == Role::Block).count();
    let tasks = rows.iter().filter(|row| row.role == Role::Task).count();
    let held: Vec<String> =
        [(blocks, "block"), (tasks, "task")].into_iter().filter(|(n, _)| *n > 0).map(|(n, noun)| count_line(n, noun)).collect();
    listed.announcement = if held.is_empty() {
        format!("{}, nothing planned", count_line(days, "day"))
    } else {
        format!("{}, {}", count_line(days, "day"), lumenna_core::words::listed(&held))
    };
    listed.empty = "Nothing is coming up.".to_owned();
    for (at, end) in ends {
        if let Some(row) = listed.rows.get_mut(at) {
            row.ends = Some(end);
        }
    }
    crate::actions::fill_rows(&mut listed, snapshot);
    Ok(listed)
}
