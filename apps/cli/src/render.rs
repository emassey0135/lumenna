//! Turning a [`Response`] into output.
//!
//! Two renderings of one value: `--json` serialises the response as it stands, and text mode
//! writes the prose a terminal wants. Neither computes anything the other does not have —
//! everything either of them says comes off the typed surface, which is what keeps `--json` a
//! contract rather than a second implementation.

use anstream::{eprintln, print, println};
use serde::Serialize;

use lumenna_app::speech::{self, Clock as _};
use lumenna_host::{Plan, PlanItem, Rows, TaskDetail};

use crate::api::{Outcome, Response};

/// How output is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Lines, for a person at a terminal.
    Text,
    /// The typed surface, for a script.
    Json,
}

impl Format {
    /// Reads the `--json` flag.
    #[must_use]
    pub const fn from_flag(json: bool) -> Self {
        if json { Self::Json } else { Self::Text }
    }
}

/// How a time of day and a date are printed: in this device's `clock` setting, since a terminal
/// has no clock setting of its own to follow. JSON keeps `HH:MM` whatever it says.
pub type Clock = speech::Spoken<speech::English>;

fn replan_changes(proposal: &lumenna_host::Replan) {
    for (n, change) in proposal.changes.iter().enumerate() {
        println!("{:>3}  {}", n + 1, change.sentence);
    }
    if !proposal.alternatives.is_empty() {
        println!("Other options, by --option:");
        for (n, option) in proposal.alternatives.iter().enumerate() {
            println!("{:>3}  {}", n + 1, option.sentence);
        }
    }
}

fn day_plan_sittings(plan: &lumenna_host::DayPlan) {
    for (n, sitting) in plan.sittings.iter().enumerate() {
        println!("{:>3}  {}", n + 1, sitting.sentence);
        if let Some(reason) = &sitting.reason {
            println!("     {reason}");
        }
    }
}

/// Writes a response.
pub fn emit(response: &Response, format: Format, clock: Clock) {
    match format {
        Format::Json => print_json(response),
        Format::Text => text(response, clock),
    }
}

fn print_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(text) => println!("{text}"),
        Err(error) => eprintln!("could not render JSON: {error}"),
    }
}

fn text(response: &Response, clock: Clock) {
    if response.silent {
        return;
    }
    // Notices go to stderr so a pipeline keeps its payload, and first so that they read as
    // context for what follows rather than an afterthought.
    for notice in response.notices() {
        eprintln!("lum: {notice}");
    }
    match &response.outcome {
        // Completions, previews and server information are reachable over `lum rpc` only,
        // where nothing renders text. Announcing them is the honest fallback rather than a
        // branch that cannot be reached.
        Outcome::Change(_)
        | Outcome::Timer(_)

        | Outcome::Server(_)
        | Outcome::Backup(_)
        | Outcome::Restore(_)
        | Outcome::Import(_) => println!("{}", response.announcement()),
        Outcome::Paired(_) => println!("{}", response.announcement()),
        Outcome::Choices(offered) => {
            println!("{}", response.announcement());
            for (n, choice) in offered.choices.iter().enumerate() {
                match &choice.detail {
                    Some(detail) => println!("{:>3}  {}, {detail}", n + 1, choice.title),
                    None => println!("{:>3}  {}", n + 1, choice.title),
                }
                if let Some(reason) = &choice.reason {
                    println!("     {reason}");
                }
            }
        }
        Outcome::Replan(proposal) => {
            println!("{}", response.announcement());
            replan_changes(proposal);
        }
        Outcome::Replanned(done) => {
            println!("{}", response.announcement());
            replan_changes(&done.next);
        }
        Outcome::DayPlan(plan) => {
            println!("{}", response.announcement());
            day_plan_sittings(plan);
        }
        Outcome::DayPlanned(done) => {
            println!("{}", response.announcement());
            day_plan_sittings(&done.next);
        }
        Outcome::History(found) => {
            println!("{}", response.announcement());
            for part in &found.history {
                println!("  {part}");
            }
            println!("urgency {}", found.urgency);
            for term in &found.terms {
                println!("  {:+.1}  {}", term.value, term.words);
            }
            if !found.weight.is_empty() {
                println!("  times {}", found.weight);
            }
        }
        Outcome::Reminders(list) => {
            println!("{}", response.announcement());
            for reminder in &list.reminders {
                let id = if reminder.own { format!("  ({})", reminder.id) } else { String::new() };
                println!("  {}{id}", speech::reminder_line(reminder, &clock).text);
            }
        }
        Outcome::DueReminders(found) => {
            println!("{}", response.announcement());
            if !found.missed_summary.is_empty() {
                println!("{}", found.missed_summary);
            }
            for (notification, text) in found.missed.iter().map(|n| (n, &n.missed)).chain(found.due.iter().map(|n| (n, &n.text))) {
                let at = notification.at.parse::<jiff::Timestamp>();
                let at = at.map_or_else(
                    |_| notification.at.clone(),
                    |at| {
                        let local = at.to_zoned_datetime(jiff::tz::TimeZone::system());
                        format!("{} {}", local.date(), clock.time(&format!("{:02}:{:02}", local.hour(), local.minute())))
                    },
                );
                // With what it is dismissed or snoozed by.
                println!("  {at}  {text}  ({} {})", notification.key, notification.occurrence);
            }
        }
        Outcome::Synced(report) => {
            println!("{}", response.announcement());
            for peer in &report.peers {
                match &peer.error {
                    None if peer.changed.is_empty() => {
                        println!("{}: synced, nothing new from it", peer.name);
                    }
                    None => println!("{}: brought in {}", peer.name, peer.changed.join(", ")),
                    Some(error) => println!("{}: not synced, {error}", peer.name),
                }
            }
        }
        Outcome::SyncStatus(status) => {
            println!("{}", response.announcement());
            for device in &status.devices {
                println!("{}", device_line(device));
            }
        }
        Outcome::Devices(list) => {
            println!("{}", response.announcement());
            for device in &list.devices {
                println!("{}", device_line(device));
            }
        }
        Outcome::Accounts(list) => {
            println!("{}", response.announcement());
            for line in list.accounts.iter().map(|account| &account.line).chain(&list.elsewhere) {
                println!("{line}");
            }
        }
        Outcome::Hooks(list) => {
            println!("{}", response.announcement());
            let now = jiff::Timestamp::now();
            for (at, hook) in list.hooks.iter().enumerate() {
                let last = hook.last(now).map(|last| format!(" {last}.")).unwrap_or_default();
                println!("{}. {}.{last}", at + 1, hook.line);
            }
        }
        Outcome::HookRuns(hook) => {
            println!("{}", response.announcement());
            for run in &hook.runs {
                println!("{}, {}: {}", run.at, if run.done { "done" } else { "not done" }, run.said);
            }
        }
        // An export to standard output is the payload itself, exactly, so it can be piped
        // or redirected into a file that is nothing but the export.
        Outcome::Shared(event) => match &event.content {
            Some(content) => print!("{content}"),
            None => println!("{}", response.announcement()),
        },
        Outcome::Export(exported) => match &exported.content {
            Some(content) => print!("{content}"),
            None => println!("{}", response.announcement()),
        },
        Outcome::Rows(rows) => list(rows, response.announcement(), clock),
        Outcome::Task(shown) => detail(&shown.task, clock),
        Outcome::Block(block) => {
            let mut fields = vec![
                ("title", block.title.clone()),
                ("id", block.id.clone()),
                ("starts", if block.days.is_some() { block.start_date.clone() } else { format!("{} on {}", clock.time(&block.start), block.start_date) }),
                ("lasts", block.days.map_or_else(|| lumenna_host::words::duration(block.minutes), lumenna_host::words::whole_days)),
                ("kind", block.kind.clone()),
            ];
            if let Some(minutes) = block.day_minutes.filter(|_| block.days.is_some()) {
                fields.push(("each day", lumenna_host::words::duration(minutes)));
            }
            if let Some(place) = &block.location {
                fields.push(("place", place.clone()));
            }
            if let Some(minutes) = block.travel_minutes.filter(|_| block.days.is_none()) {
                fields.push(("getting there", lumenna_host::words::duration(minutes)));
            }
            if let Some(link) = &block.link {
                fields.push(("link", link.clone()));
            }
            match (&block.repetition, &block.rrule) {
                (Some(phrase), _) => fields.push(("repeats", phrase.clone())),
                (None, Some(rule)) => fields.push(("repeats", format!("by the rule {rule}"))),
                (None, None) => {}
            }
            let yes = |value: bool| if value { "yes" } else { "no" }.to_owned();
            fields.push(("takes tasks", yes(block.accepts_tasks)));
            fields.push(("counts capacity", yes(block.counts_capacity)));
            fields.push(("anchored", yes(block.anchored)));
            if let Some(minutes) = block.min_minutes {
                fields.push(("shortest", lumenna_host::words::duration(minutes)));
            }
            if let Some(until) = &block.until {
                fields.push(("until", until.clone()));
            }
            if let Some(filter) = &block.task_filter {
                fields.push(("tasks from", filter.clone()));
            }
            if let Some(colour) = &block.colour {
                fields.push(("colour", colour.clone()));
            }
            if let Some(hours) = block.hours.as_deref().and_then(|h| h.parse().ok()) {
                fields.push(("energy then", lumenna_records::energy::hours_phrase(hours).to_owned()));
            }
            for field in &block.fields {
                fields.push((&field.name, field.text.clone()));
            }
            if !block.notes.is_empty() {
                fields.push(("notes", block.notes.clone()));
            }
            let width = fields.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
            for (key, value) in fields {
                println!("{key:>width$}: {value}", width = width);
            }
        }
        Outcome::Plan(plan) => day(plan, clock),
        Outcome::Operations(table) => operations(table),
        Outcome::Completions(found) => {
            println!("{}", response.announcement());
            for candidate in &found.candidates {
                println!("{}", candidate.text);
            }
        }
        Outcome::Templates(templates) => {
            println!("{}", response.announcement());
            for template in &templates.templates {
                println!("{}  {}  {}", template.row, template.name, template.detail);
            }
        }
        Outcome::Calendars(calendars) => {
            println!("{}", response.announcement());
            for calendar in &calendars.calendars {
                let read = calendar.fetched.as_ref().map(|read| format!("  {read}")).unwrap_or_default();
                println!("{}  {}  {}{read}", calendar.row, calendar.name, calendar.detail);
            }
        }
        Outcome::Filters(filters) => {
            println!("{}", response.announcement());
            for filter in &filters.filters {
                let colour = filter.colour.as_ref().map(|colour| format!("  {colour}")).unwrap_or_default();
                println!("{}  {}  {}{colour}", filter.row, filter.name, filter.query);
            }
        }
        Outcome::Settings(settings) => match settings.settings.as_slice() {
            // One setting was asked for by name, so the name is not news.
            [only] => println!("{}", only.value),
            all => {
                let width = all.iter().map(|s| s.key.len()).max().unwrap_or(0);
                for setting in all {
                    println!("{:>width$}: {}", setting.key, setting.value, width = width);
                }
            }
        },
    }
}

/// The assistant table: each operation by its id and name, what it does, what it does to the
/// store, and what it takes.
fn operations(table: &crate::api::Operations) {
    println!("{}", table.announcement);
    for op in &table.operations {
        println!();
        println!("{}, {}", op.id, op.sentence);
        println!("    {}", op.description);
        let effect = match (op.writes, op.destructive, op.confirms) {
            (_, _, true) => "Changes the store, removing something, and runs only with confirm=true.",
            (_, true, false) => "Changes the store, removing something.",
            (true, false, false) => "Changes the store.",
            (false, ..) => "Only reads.",
        };
        println!("    {effect}");
        for parameter in &op.parameters {
            let optional = if parameter.optional { ", optional" } else { "" };
            println!("    {}{optional}: {}", parameter.name, parameter.description);
        }
    }
}

fn list(rows: &Rows, announcement: &str, clock: Clock) {
    if let Some(query) = &rows.query {
        // The readback: a mis-parsed filter shows wrong results *silently*, and wrong
        // results are invisible.
        println!("{}", query.description);
    }
    println!("{announcement}");
    let width = rows.rows.len().to_string().len();
    // Numbered within each kind, as `lum` takes a number (Upcoming lists blocks and tasks
    // together); a heading, which no command takes, is not numbered.
    let mut counted: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for row in &rows.rows {
        let indent = "  ".repeat(row.depth as usize);
        let number = if row.role == "group" {
            String::new()
        } else {
            let count = counted.entry(row.role.as_str()).or_default();
            *count += 1;
            count.to_string()
        };
        // A block on a day reads as the day reads it: its times, then its name.
        let title = match (&row.due_time, &row.ends) {
            (Some(start), Some(end)) => format!("{} to {}, {}", clock.time(start), clock.time(end), row.title),
            _ => row.title.clone(),
        };
        let mut line = format!("{number:>width$}  {indent}{title}");
        let mut trailing: Vec<String> = Vec::new();
        if row.checked == Some(true) {
            trailing.push("done".to_owned());
        }
        if let Some(due) = &row.due {
            trailing.push(match &row.due_time {
                Some(time) => format!("{due} at {}", clock.time(time)),
                None => due.clone(),
            });
        }
        if let Some(value) = &row.value {
            trailing.push(value.clone());
        }
        trailing.extend(row.trailing_states().map(ToOwned::to_owned));
        if !trailing.is_empty() {
            line.push_str("  ");
            line.push_str(&trailing.join(", "));
        }
        println!("{line}");
    }
}

fn detail(task: &TaskDetail, clock: Clock) {
    let mut fields: Vec<(&str, String)> = vec![("title", task.title.clone())];
    fields.push(("id", task.id.clone()));
    if let Some(project) = &task.project {
        fields.push(("project", project.clone()));
    }
    if let Some(section) = &task.section {
        fields.push(("section", section.clone()));
    }
    if task.has_priority() {
        fields.push(("priority", format!("p{}", task.priority)));
    }
    if let Some(due) = &task.due {
        let mut text = due.clone();
        if let Some(time) = &task.due_time {
            text.push_str(&format!(" at {}", clock.time(time)));
        }
        match (&task.repetition, &task.recurrence) {
            (Some(phrase), _) => text.push_str(&format!(", {phrase}")),
            (None, Some(rule)) => text.push_str(&format!(", repeats by the rule {rule}")),
            (None, None) => {}
        }
        fields.push(("due", text));
    }
    if let Some(start) = &task.start {
        fields.push(("starts", start.clone()));
    }
    if let Some(deadline) = &task.deadline {
        fields.push(("deadline", deadline.clone()));
    }
    if let Some(minutes) = task.estimate_mins {
        fields.push(("estimate", format!("{minutes} minutes")));
    }
    if let Some(minutes) = task.sitting_mins {
        fields.push(("sittings", format!("{minutes} minutes each")));
    }
    if let Some(energy) = &task.energy {
        fields.push(("energy", energy.clone()));
    }
    if !task.labels.is_empty() {
        fields.push(("labels", task.labels.join(", ")));
    }
    if !task.depends.is_empty() {
        let titles: Vec<&str> = task.depends.iter().map(|d| d.line.as_str()).collect();
        fields.push(("depends on", titles.join(", ")));
    }
    if let Some(ahead) = &task.ahead {
        fields.push(("ahead", ahead.clone()));
    }
    if !task.state.is_empty() {
        fields.push(("state", task.state.join(", ")));
    }
    if let Some(streak) = &task.streak {
        fields.push(("streak", streak.clone()));
    }
    // The planner's question, which `lum task reconsider` answers.
    if let Some(asking) = &task.asking {
        fields.push(("asks", asking.clone()));
    }
    for field in &task.fields {
        fields.push((&field.name, field.text.clone()));
    }
    if !task.notes.is_empty() {
        fields.push(("notes", task.notes.clone()));
    }

    let width = fields.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
    for (key, value) in fields {
        println!("{key:>width$}: {value}", width = width);
    }
}

fn day(plan: &Plan, clock: Clock) {
    // The summary carries the count the announcement does, so it replaces it rather than
    // following it.
    if plan.summary.is_empty() {
        println!("{}", plan.announcement);
    } else {
        println!("{}. {}", plan.date, plan.summary);
    }
    // The core words the details for every app; the terminal adds the row numbers.
    let block_line = |block: &lumenna_host::PlanBlock| {
        println!(
            "{}  {}  {}  {}",
            block.row,
            match (&block.start, &block.end) {
                (Some(start), Some(end)) => format!("{} to {}", clock.time(start), clock.time(end)),
                _ => lumenna_host::words::all_day().to_owned(),
            },
            block.title,
            block.details.join(", ")
        );
        for assignment in &block.assignments {
            println!("     {}  {}  {}", assignment.row, assignment.title, assignment.details.join(", "));
        }
    };
    // The timeline is the day as lived — free time and now as rows. An older reader's
    // plan has none, and gets the blocks alone.
    if plan.timeline.is_empty() {
        plan.blocks.iter().for_each(block_line);
    }
    for item in &plan.timeline {
        match item {
            PlanItem::Block { row } => {
                if let Some(block) = plan.blocks.get(*row as usize - 1) {
                    block_line(block);
                }
            }
            PlanItem::Free { start, end, minutes, .. } => {
                println!(
                    "   free, {} from {} to {}",
                    lumenna_host::words::duration(*minutes),
                    clock.time(start),
                    clock.time(end)
                );
            }
            PlanItem::Now { time, .. } => println!("   now, {}", clock.time(time)),
        }
    }
    // What is not happening today but could be put back, with the command that does it.
    for block in &plan.cancelled {
        let short = &block.series[..block.series.len().min(8)];
        println!(
            "   cancelled for this day: {}{}  (lum block restore {short} --date {})",
            block.title,
            block.start.as_ref().map(|start| format!(" at {}", clock.time(start))).unwrap_or_default(),
            block.date
        );
    }
}

/// One device as a sentence: what it is, and how syncing with it last went. Words rather
/// than a symbol, because a glyph communicates nothing to a screen reader.
fn device_line(device: &lumenna_host::DeviceView) -> String {
    let mut parts = vec![device.name.clone(), device.platform.clone()];
    parts.extend(device.status.iter().cloned());
    parts.join(", ")
}

