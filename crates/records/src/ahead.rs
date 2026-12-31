//! Looking ahead (`lumenna_core::forecast`) as it is told: how full today and the weeks ahead are, what
//! would be late, when each project and each task with subtasks would be done and what holds it back, and
//! how early a task that waits could be begun. All of it is what planning every day as Plan the Day does
//! would come to, and none of it is written anywhere.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::forecast::{Forecast, Hold, Load, forecast as foreseen, load, load_of};
use lumenna_core::id::{ProjectId, TaskId};
use lumenna_core::model::Task;
use lumenna_core::row::{Role, Row, RowId, task_row};
use lumenna_core::snapshot::Snapshot;

use crate::error::Result;
use crate::types::{RowView, Rows};
use crate::words::{count_line, duration, listed, to_u32};

/// What the place, its command and its notification are called, in Title Case.
pub const TITLE: &str = "Looking Ahead";

/// How many tasks a line names one after another before it counts the rest.
const NAMED: usize = 4;

/// When each task would be done, from `now`.
#[must_use]
pub fn forecast(snapshot: &Snapshot, now: &ZonedDateTime) -> Forecast {
    foreseen(snapshot, now, &crate::dayplan::filters(snapshot))
}

/// "done about Friday 3 April", "done today"; of a day never reached, "not done by Thursday 29 October".
fn done_words(done: Option<Date>, forecast: &Forecast, today: Date) -> String {
    match done {
        Some(day) if day <= today.saturating_add(jiff::Span::new().days(1)) => format!("done {}", lumenna_core::time::day_words(day, today)),
        Some(day) => format!("done about {}", lumenna_core::time::day_words(day, today)),
        None => format!("not done by {}", lumenna_core::time::day_words(forecast.until, today)),
    }
}

/// What holds back a finish, said from the last: "Test it, which waits for Fit it, which waits until 5 days
/// after Order part", then, of one never done, why. `about` is the task it is of, which is not named: "waits
/// for Order part". `None` where there is nothing to say but that it takes the time it does.
fn held_words(snapshot: &Snapshot, forecast: &Forecast, holds: &[Hold], about: Option<TaskId>) -> Option<String> {
    let title = |id: TaskId| snapshot.tasks.get(&id).map_or("a task not loaded here", |task| task.title.as_str());
    let first = holds.first()?;
    let itself = about == Some(first.task);
    // Done in its turn, waiting for nothing: it is the hours there are that hold the finish back, and it only
    // comes last.
    if !itself && first.after.is_none() && forecast.tasks.get(&first.task).is_some_and(|foreseen| foreseen.done.is_some()) {
        return Some(format!("{} last", title(first.task)));
    }
    let mut said = if itself { String::new() } else { format!("held back by {}", title(first.task)) };
    for (at, hold) in holds.iter().enumerate() {
        let Some((on, days)) = hold.after else { break };
        if at + 1 >= NAMED && holds.len() > NAMED {
            said.push_str(&format!(", and {} before that", count_line(holds.len() - at - 1, "more task")));
            break;
        }
        if !said.is_empty() {
            said.push_str(", which ");
        }
        said.push_str(&match days {
            0 => format!("waits for {}", title(on)),
            days => format!("waits until {}", crate::waits::wait_line(title(on), days)),
        });
    }
    // Why the last of them is never done, which is why none of the rest is.
    let last = holds.last().filter(|hold| hold.after.is_none())?;
    // What is done already holds nothing back but by its gap, which was said.
    if let Some(task) = snapshot.tasks.get(&last.task).filter(|task| !snapshot.is_completed(task))
        && forecast.tasks.get(&last.task).is_none_or(|foreseen| foreseen.done.is_none())
    {
        let why = if forecast.tasks.contains_key(&last.task) {
            "no block has room for"
        } else if task.due.as_ref().is_some_and(|due| due.recurrence.is_some()) {
            "repeats, so it is never done for good"
        } else {
            "has no day it would be done"
        };
        let room = forecast.tasks.contains_key(&last.task);
        said = match (said.is_empty(), room) {
            (true, true) => format!("{why} it"),
            (true, false) => why.to_owned(),
            (false, true) => format!("{said}, which {why}"),
            (false, false) => format!("{said}, which {why}"),
        };
    }
    (!said.is_empty()).then_some(said)
}

/// When all of `tasks` would be done, what holds that back, and how many are counted without an estimate.
fn finish(snapshot: &Snapshot, forecast: &Forecast, tasks: &[TaskId], about: Option<TaskId>, today: Date) -> Option<String> {
    let done = forecast.all_done(tasks.iter().copied())?;
    let holds = forecast.holds(snapshot, tasks.iter().copied());
    let mut parts = vec![done_words(done, forecast, today)];
    parts.extend(held_words(snapshot, forecast, &holds, about));
    let assumed = tasks.iter().filter(|id| forecast.tasks.get(id).is_some_and(|foreseen| foreseen.assumed)).count();
    if assumed > 0 {
        parts.push(match tasks.len() {
            1 => "no estimate".to_owned(),
            _ => format!("{} without an estimate", count_line(assumed, "task")),
        });
    }
    Some(parts.join(", "))
}

/// `id` and every task beneath it.
fn with_beneath(snapshot: &Snapshot, id: TaskId) -> Vec<TaskId> {
    let mut all = vec![id];
    let mut at = 0;
    while let Some(parent) = all.get(at).copied() {
        let children: Vec<TaskId> = snapshot.tasks.values().filter(|t| t.parent_id == Some(parent) && !t.is_deleted() && !all.contains(&t.id)).map(|t| t.id).collect();
        all.extend(children);
        at += 1;
    }
    all
}

/// Whether anything is told of `task` in its details: it waits for something, or something is beneath it.
#[must_use]
pub fn is_told_of(snapshot: &Snapshot, task: &Task) -> bool {
    let facts = snapshot.facts();
    let open = |task: &Task| !task.is_deleted() && !facts.is_completed(task);
    open(task) && (!task.depends.is_empty() || snapshot.tasks.values().any(|child| child.parent_id == Some(task.id) && open(child)))
}

/// What is foreseen of `task`, for its details: "not before about Tuesday 24 February, after Order part",
/// then when it would be done with all beneath it.
#[must_use]
pub fn of_task(snapshot: &Snapshot, task: &Task, forecast: &Forecast, today: Date) -> Option<String> {
    let of = forecast.tasks.get(&task.id)?;
    let mut parts = Vec::new();
    if let Some((from, on)) = of.from.filter(|(from, _)| *from > today)
        && let Some(on) = snapshot.tasks.get(&on)
    {
        let about = if snapshot.facts().is_completed(on) { "" } else { "about " };
        parts.push(format!("not before {about}{}, {}", lumenna_core::time::day_words(from, today), {
            let days = task.gap_after(on.id);
            if days == 0 { format!("after {}", on.title) } else { crate::waits::wait_line(&on.title, days) }
        }));
    }
    parts.extend(finish(snapshot, forecast, &with_beneath(snapshot, task.id), Some(task.id), today));
    let said = parts.join("; ");
    Some(crate::words::capitalised(&said))
}

/// A stretch's hours: "5 hours booked, 3 hours of it for tasks, 6 hours free, 2 hours of tasks due".
fn load_words(load: &Load) -> String {
    let mut parts = vec![if load.booked == 0 { "nothing booked".to_owned() } else { format!("{} booked", duration(load.booked)) }];
    if load.for_tasks > 0 {
        parts.push(if load.for_tasks >= load.booked { "all of it for tasks".to_owned() } else { format!("{} of it for tasks", duration(load.for_tasks)) });
    }
    parts.push(if load.free == 0 { "nothing free".to_owned() } else { format!("{} free", duration(load.free)) });
    if load.due > 0 {
        parts.push(format!("{} of tasks due", duration(load.due)));
    }
    parts.join(", ")
}

/// Today in short, for the sidebar: "5 hours booked and 6 hours free today".
#[must_use]
pub fn count(snapshot: &Snapshot, now: &ZonedDateTime) -> String {
    let today = load_of(snapshot, now.date(), now);
    let booked = if today.booked == 0 { "Nothing booked".to_owned() } else { format!("{} booked", crate::words::capitalised(&duration(today.booked))) };
    let free = if today.free == 0 { "nothing free".to_owned() } else { format!("{} free", duration(today.free)) };
    format!("{booked} and {free} today")
}

/// The day's briefing at `now`: what is left of it, and what is due by its end. "4 blocks today, 5 hours booked
/// and 6 hours free. 3 tasks due, 1 overdue."
#[must_use]
pub fn briefing(snapshot: &Snapshot, now: &ZonedDateTime) -> String {
    let today = now.date();
    let held = snapshot.spans(&(today..=today), now.time_zone()).held(today, now).iter().filter(|span| span.occurrence.days.is_some() || span.ends > now.timestamp()).count();
    let facts = snapshot.facts();
    let due = |on: &dyn Fn(Date) -> bool| {
        let open = snapshot.tasks.values().filter(|t| !t.is_deleted() && !lumenna_core::when::is_someday(t) && !facts.is_completed(t));
        open.filter_map(lumenna_core::when::done_by).filter(|by| on(*by)).count()
    };
    let (now_due, overdue) = (due(&|by| by == today), due(&|by| by < today));
    let blocks = crate::words::capitalised(&format!("{} left today", count_line(held, "block")));
    let mut said = format!("{blocks}. {}.", count(snapshot, now));
    let tasks: Vec<String> = [(now_due, "due today"), (overdue, "overdue")].into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{} {what}", count_line(n, "task"))).collect();
    if !tasks.is_empty() {
        said.push_str(&format!(" {}.", crate::words::capitalised(&listed(&tasks))));
    }
    said
}

/// The briefing's notification: its title and words, and the same said of the past.
#[must_use]
pub fn reminder_words(snapshot: &Snapshot, at: &ZonedDateTime) -> (String, String, String) {
    ("The Day Ahead".to_owned(), briefing(snapshot, at), "Your day was ready to look over".to_owned())
}

/// A project's tasks and those of the projects inside it.
fn projects_tasks(snapshot: &Snapshot, project: ProjectId) -> Vec<TaskId> {
    let within = |mut id: ProjectId| {
        // As many steps as there are projects, since merge can close a circle of them.
        for _ in 0..=snapshot.projects.len() {
            if id == project {
                return true;
            }
            let Some(parent) = snapshot.projects.get(&id).and_then(|p| p.parent_id) else { return false };
            id = parent;
        }
        false
    };
    snapshot.tasks.values().filter(|task| within(task.project_id)).map(|task| task.id).collect()
}

/// Looking Ahead, as a listing: Workload, today's and each week's; Would Be Late, the tasks forecast for after
/// they are due; Projects, and Tasks with Subtasks, when each would be done and what holds it back.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn ahead(snapshot: &Snapshot, now: &ZonedDateTime, forecast: &Forecast) -> Result<Rows> {
    let today = now.date();
    let mut rows: Vec<RowView> = Vec::new();
    let mut group = |id: &str, title: &str, items: Vec<RowView>| {
        if items.is_empty() {
            return;
        }
        rows.push(RowView { id: format!("ahead:{id}"), role: "group".to_owned(), expanded: Some(true), title: title.to_owned(), ..RowView::default() });
        let count = to_u32(items.len());
        rows.extend(items.into_iter().enumerate().map(|(index, row)| RowView { depth: 1, index: to_u32(index) + 1, count, ..row }));
    };

    let total = |id: String, title: String, load: &Load| RowView { id, role: crate::report::TOTAL.to_owned(), title, value: Some(load_words(load)), ..RowView::default() };
    let mut loads = vec![total("ahead:today".to_owned(), "Today".to_owned(), &load_of(snapshot, today, now))];
    loads.extend(load(snapshot, now).iter().enumerate().map(|(ahead, week)| {
        let title = match ahead {
            0 => "This week".to_owned(),
            1 => "Next week".to_owned(),
            _ => crate::words::capitalised(&lumenna_core::time::days_words(&(week.first..=week.last), today)),
        };
        total(format!("ahead:{}", week.first), title, week)
    }));
    group("workload", "Workload", loads);

    // Every task's and project's row at once, as any list has it, then each under its heading.
    let cx = lumenna_core::filter::Context::new(snapshot, now);
    let facts = cx.facts();
    let mut found: Vec<(Row, String)> = Vec::new();
    let mut late: Vec<(&Task, Date)> = forecast
        .tasks
        .iter()
        .filter_map(|(id, foreseen)| {
            let task = snapshot.tasks.get(id)?;
            let by = lumenna_core::when::done_by(task)?;
            foreseen.done.is_none_or(|done| done > by).then_some((task, by))
        })
        .collect();
    late.sort_by_key(|(task, by)| (*by, task.id));
    for (task, _) in &late {
        let said = finish(snapshot, forecast, &with_beneath(snapshot, task.id), Some(task.id), today).unwrap_or_default();
        found.push((task_row(&cx, task, 1, 1, 1, None), said));
    }
    let projects = found.len();
    for (project, _) in crate::tree::in_tree_order(snapshot) {
        if project.is_inbox || project.archived {
            continue;
        }
        if let Some(said) = finish(snapshot, forecast, &projects_tasks(snapshot, project.id), None, today) {
            found.push((Row { depth: 1, ..Row::new(RowId::Project(project.id), Role::Project, 0, 1, project.name.clone()) }, said));
        }
    }
    let parents = found.len();
    let told = |id: &TaskId| late.iter().any(|(task, _)| task.id == *id);
    let mut holding: Vec<&Task> = forecast
        .tasks
        .keys()
        .filter_map(|id| snapshot.tasks.get(id))
        .filter(|task| task.parent_id.is_none() && !told(&task.id))
        .filter(|task| snapshot.tasks.values().any(|child| child.parent_id == Some(task.id) && !child.is_deleted() && !facts.is_completed(child)))
        .collect();
    holding.sort_by_key(|task| (forecast.tasks.get(&task.id).and_then(|f| f.done).unwrap_or(Date::MAX), task.id));
    for task in holding {
        let said = finish(snapshot, forecast, &with_beneath(snapshot, task.id), Some(task.id), today).unwrap_or_default();
        found.push((task_row(&cx, task, 1, 1, 1, None), said));
    }
    let mut listed = Rows::new(&found.iter().map(|(row, _)| row.clone()).collect::<Vec<_>>(), "task");
    crate::actions::fill_rows(&mut listed, snapshot);
    for (row, (_, said)) in listed.rows.iter_mut().zip(&found) {
        row.value = Some(row.value.take().map_or_else(|| said.clone(), |value| format!("{said}, {value}")));
        if row.role == crate::types::role_name(Role::Project)
            && let Some(project) = row.id.parse().ok().and_then(|id| snapshot.projects.get(&id))
        {
            row.actions.insert(0, crate::review::open_project_action(project));
        }
    }
    let mut under = std::mem::take(&mut listed.rows);
    let with_subtasks = under.split_off(parents);
    let in_projects = under.split_off(projects);
    group("late", "Would Be Late", under);
    group("projects", "Projects", in_projects);
    group("subtasks", "Tasks with Subtasks", with_subtasks);

    // The headings' places among themselves, as every listing numbers its siblings.
    let headings = to_u32(rows.iter().filter(|r| r.depth == 0).count());
    let mut heading = 0;
    for (at, row) in rows.iter_mut().enumerate() {
        row.row = to_u32(at + 1);
        if row.depth == 0 {
            heading += 1;
            row.index = heading;
            row.count = headings;
        }
    }
    let lateness = match late.len() {
        0 => "Nothing would be late.".to_owned(),
        n => format!("{} would be late.", crate::words::capitalised(&count_line(n, "task"))),
    };
    listed.announcement = format!("{} {lateness}", briefing(snapshot, now));
    listed.count = to_u32(rows.len());
    listed.rows = rows;
    listed.empty = "Nothing to look ahead to.".to_owned();
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::model::{BlockKind, BlockSeries, Due, Project, Start};
    use lumenna_core::order::OrderKey;

    /// Wednesday 6 May 2026 at eight, with an hour's work every day at nine.
    fn world() -> (Snapshot, ZonedDateTime, Project) {
        let now: ZonedDateTime = "2026-05-06T08:00:00[UTC]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let mut work = BlockSeries::one_off("Work", BlockKind::Work, now.date(), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        (work.rrule, work.end_date) = (Some("FREQ=DAILY".to_owned()), None);
        snapshot.series.insert(work.id, work);
        let inbox = Project::inbox();
        snapshot.projects.insert(inbox.id, inbox);
        let shed = Project::new("Shed", OrderKey::middle());
        snapshot.projects.insert(shed.id, shed.clone());
        (snapshot, now, shed)
    }

    fn add(snapshot: &mut Snapshot, project: &Project, title: &str, estimate: Option<u32>, change: impl FnOnce(&mut Task)) -> TaskId {
        let mut task = Task::new(project.id, title, OrderKey::middle());
        task.estimate_mins = estimate;
        change(&mut task);
        let id = task.id;
        snapshot.tasks.insert(id, task);
        id
    }

    fn said(snapshot: &Snapshot, now: &ZonedDateTime) -> Vec<String> {
        let rows = ahead(snapshot, now, &forecast(snapshot, now)).unwrap();
        rows.rows.iter().map(|row| format!("{}: {}", row.title, row.value.as_deref().unwrap_or_default())).collect()
    }

    #[test]
    fn a_wait_after_something_done_that_ends_past_what_is_foreseen_blames_the_wait_alone() {
        let (mut snapshot, now, shed) = world();
        let order = add(&mut snapshot, &shed, "Order part", Some(20), |_| {});
        let fit = add(&mut snapshot, &shed, "Fit it", Some(20), |task| (task.depends, task.gaps) = ([order].into(), [(order, 200)].into()));
        let done = lumenna_core::model::TaskCompletion { completed_at: now.timestamp(), ..lumenna_core::model::TaskCompletion::new(order, None) };
        snapshot.completions.insert(done.id, done);
        let said = of_task(&snapshot, &snapshot.tasks[&fit], &forecast(&snapshot, &now), now.date()).unwrap();
        assert!(said.ends_with("waits until 200 days after Order part"), "{said}");
    }

    #[test]
    fn it_says_how_full_the_weeks_are_what_would_be_late_and_what_holds_a_finish_back() {
        let (mut snapshot, now, shed) = world();
        let order = add(&mut snapshot, &shed, "Order part", Some(20), |_| {});
        let fit = add(&mut snapshot, &shed, "Fit it", Some(20), |task| (task.depends, task.gaps) = ([order].into(), [(order, 9)].into()));
        let test = add(&mut snapshot, &shed, "Test it", Some(20), |task| {
            task.depends = [fit].into();
            task.due = Some(Due::on("2026-05-12".parse().unwrap()));
        });
        let painted = add(&mut snapshot, &shed, "Paint", None, |_| {});
        add(&mut snapshot, &shed, "Undercoat", Some(30), |task| task.parent_id = Some(painted));
        let said = said(&snapshot, &now);
        assert_eq!(said[..4], [
            "Workload: ",
            "Today: 1 hour booked, all of it for tasks, 13 hours free",
            "This week: 5 hours booked, all of it for tasks, 65 hours free",
            "Next week: 7 hours booked, all of it for tasks, 91 hours free, 20 minutes of tasks due",
        ]);
        let holds = "waits for Fit it, which waits until 9 days after Order part";
        assert_eq!(said[6..], [
            "Would Be Late: ".to_owned(),
            format!("Test it: done about Friday 15 May, {holds}"),
            "Projects: ".to_owned(),
            format!("Shed: done about Friday 15 May, held back by Test it, which {holds}, 1 task without an estimate"),
            "Tasks with Subtasks: ".to_owned(),
            "Paint: done tomorrow, 1 task without an estimate".to_owned(),
        ]);
        let rows = ahead(&snapshot, &now, &forecast(&snapshot, &now)).unwrap();
        assert_eq!(rows.announcement, "1 block left today. 1 hour booked and 13 hours free today. 1 task would be late.");
        assert_eq!(rows.rows[9].actions[0].kind, crate::ActionKind::OpenProject);
        let foreseen = forecast(&snapshot, &now);
        assert_eq!(
            of_task(&snapshot, &snapshot.tasks[&fit], &foreseen, now.date()).unwrap(),
            "Not before about Friday 15 May, 9 days after Order part; done about Friday 15 May, waits until 9 days after Order part"
        );
        assert!(is_told_of(&snapshot, &snapshot.tasks[&test]) && !is_told_of(&snapshot, &snapshot.tasks[&order]));
    }

    #[test]
    fn what_would_never_be_done_says_why() {
        let (mut snapshot, now, shed) = world();
        let sail = add(&mut snapshot, &shed, "Learn to sail", Some(30), |task| task.start = Some(Start::Someday));
        let boat = add(&mut snapshot, &shed, "Buy a boat", Some(30), |task| task.depends = [sail].into());
        let of = |snapshot: &Snapshot, id: TaskId| of_task(snapshot, &snapshot.tasks[&id], &forecast(snapshot, &now), now.date()).unwrap();
        assert_eq!(of(&snapshot, boat), "Not done by Tuesday 3 November, waits for Learn to sail, which has no day it would be done");
        snapshot.series.clear();
        let nail = add(&mut snapshot, &shed, "Buy nails", None, |_| {});
        assert_eq!(of(&snapshot, nail), "Not done by Tuesday 3 November, no block has room for it, no estimate");
        assert_eq!(briefing(&snapshot, &now), "No blocks left today. Nothing booked and 14 hours free today.");
    }
}
