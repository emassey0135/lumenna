//! Turning what a client sent into what core takes: identifiers, names, and phrases.

use jiff::{ZonedDateTime, civil};
use lumenna_core::edit::EditError;
use lumenna_core::filter::Expr;
use lumenna_core::id::{AssignmentId, SeriesId, TaskId};
use lumenna_core::model::{BlockRef, Due, Label, Project};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::time::RecurrenceSpec;
use lumenna_parse::quickadd::Known;
use lumenna_parse::{parse_filter, words};

use crate::error::{LumennaError, Result};

/// A whole identifier, or a prefix of one, resolved against `candidates`.
///
/// An ambiguous prefix is an error rather than a guess. Picking one would be a silent wrong
/// answer, and the whole point of short identifiers is that they are typed quickly and
/// therefore checked less.
///
/// A bare number is refused: it is a row number, which only the terminal has, and
/// treating it as a prefix would quietly act on whatever happened to start with those digits.
/// A block occurrence's `<series>@<date>` resolves to its series.
fn resolve(input: &str, candidates: impl Iterator<Item = String>) -> Result<String> {
    let input = input.trim();
    if input.parse::<usize>().is_ok() {
        return Err(LumennaError::new(format!(
            "'{input}' is a row number, and row numbers address the terminal's last listing; \
             pass an identifier"
        )));
    }
    let bare = input.split('@').next().unwrap_or(input).to_lowercase();
    // Nothing is a prefix of everything: with one record, an empty identifier named it.
    if bare.is_empty() {
        return Err(LumennaError::new("no identifier was given"));
    }
    let matches: Vec<String> = candidates.filter(|id| id.starts_with(&bare)).collect();
    match matches.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(LumennaError::new(format!("nothing here matches '{input}'"))),
        many => Err(LumennaError::new(format!(
            "'{input}' matches {} items; type more of it",
            many.len()
        ))),
    }
}

/// The task `input` names: a whole identifier or a prefix of one.
pub fn task_id(snapshot: &Snapshot, input: &str) -> Result<TaskId> {
    resolve(input, snapshot.tasks.keys().map(ToString::to_string))?
        .parse()
        .map_err(|_| LumennaError::new(format!("'{input}' is not a task")))
}

/// The block series `input` names; `<series>@<date>` names its series.
pub fn series_id(snapshot: &Snapshot, input: &str) -> Result<SeriesId> {
    resolve(input, snapshot.series.keys().map(ToString::to_string))?
        .parse()
        .map_err(|_| LumennaError::new(format!("'{input}' is not a block")))
}

/// The block `series` on `day`, which one that happens once has only its own of.
pub fn day_of(snapshot: &Snapshot, series: SeriesId, day: civil::Date) -> Result<BlockRef> {
    let of = snapshot.series.get(&series).ok_or(EditError::NotFound { kind: "block" })?;
    if of.may_fall_on(day) { Ok(of.reference(day)) } else { Err(EditError::NoOccurrence { date: day }.into()) }
}

/// The sitting `input` names.
pub fn assignment_id(snapshot: &Snapshot, input: &str) -> Result<AssignmentId> {
    resolve(input, snapshot.assignments.keys().map(ToString::to_string))?
        .parse()
        .map_err(|_| LumennaError::new(format!("'{input}' is not an assignment")))
}

/// A " — did you mean …?" for a name that matched nothing, or nothing.
fn hint<'a>(name: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    lumenna_core::suggest::nearest(name, names)
        .map_or_else(String::new, |near| format!(" — did you mean '{near}'?"))
}

/// The project whose whole identifier `name` is, as a pick's choice names it, else the project
/// called `name`, or a sentence suggesting the nearest name. A pick names a project by its
/// identifier, since two projects under different parents may share a name, and a name finds
/// the first.
pub fn project<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a Project> {
    let by_id = name.trim().parse().ok().and_then(|id| snapshot.projects.get(&id)).filter(|p| p.deleted_at.is_none());
    by_id.or_else(|| snapshot.project_by_name(name)).ok_or_else(|| {
        let names = snapshot.projects.values().filter(|p| p.deleted_at.is_none()).map(|p| p.name.as_str());
        LumennaError::new(format!("no project called '{name}'{}", hint(name, names)))
    })
}

/// The label whose whole identifier `name` is, as a pick's choice names it, else the label
/// called `name`, or a sentence suggesting the nearest name.
pub fn label<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a Label> {
    let name = name.trim_start_matches('@');
    let by_id = name.trim().parse().ok().and_then(|id| snapshot.labels.get(&id)).filter(|l| l.deleted_at.is_none());
    by_id.or_else(|| snapshot.label_by_name(name)).ok_or_else(|| {
        let names = snapshot.labels.values().filter(|l| l.deleted_at.is_none()).map(|l| l.name.as_str());
        LumennaError::new(format!("no label called '{name}'{}", hint(name, names)))
    })
}

/// The calendar followed whose whole identifier `name` is, as a row's actions name it, else the one
/// called `name`, or a sentence suggesting the nearest name.
pub fn calendar<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a lumenna_core::model::Calendar> {
    let live = lumenna_core::calendars::followed(snapshot);
    let id = name.trim().parse().ok();
    if let Some(found) = live.iter().find(|c| Some(c.id) == id) {
        return Ok(found);
    }
    let called: Vec<_> = live.iter().filter(|c| lumenna_core::suggest::same_name(&c.name, name)).collect();
    match called[..] {
        [one] => Ok(one),
        [] => Err(LumennaError::new(format!("no calendar called '{name}'{}", hint(name, live.iter().map(|c| c.name.as_str()))))),
        _ => Err(LumennaError::new(format!("more than one calendar is called '{name}': rename one, or name it by its identifier"))),
    }
}

/// The section `input` names: its whole identifier, as a row's actions name it, or a prefix of
/// one; else, within `project` where one is given, the section called `input`; else
/// `<project>/<section>`, or a name only one project's sections have.
pub fn section<'a>(snapshot: &'a Snapshot, input: &str, project: Option<&str>) -> Result<&'a lumenna_core::model::Section> {
    let input = input.trim();
    let named_in = |project: &Project, name: &str| {
        snapshot.sections_of(project.id).into_iter().find(|s| lumenna_core::suggest::same_name(&s.name, name))
    };
    if let Some(project) = project {
        let project = self::project(snapshot, project)?;
        let name = input.trim_start_matches('/');
        return named_in(project, name).ok_or_else(|| {
            let sections = snapshot.sections_of(project.id);
            LumennaError::new(format!(
                "no section called '{name}' in {}{}",
                project.name,
                hint(name, sections.iter().map(|s| s.name.as_str()))
            ))
        });
    }
    let live = || snapshot.sections.values().filter(|s| s.deleted_at.is_none());
    if let Some(section) = input.parse().ok().and_then(|id| snapshot.section(id)) {
        return Ok(section);
    }
    // `Work/Errands`, at whichever slash splits a project's name from one of its sections'.
    for (at, _) in input.match_indices('/') {
        if let Some(project) = snapshot.project_by_name(&input[..at])
            && let Some(section) = named_in(project, &input[at + 1..])
        {
            return Ok(section);
        }
    }
    let name = input.trim_start_matches('/');
    let mut found: Vec<_> = live().filter(|s| lumenna_core::suggest::same_name(&s.name, name)).collect();
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => resolve(input, live().map(|s| s.id.to_string()))
            .ok()
            .and_then(|id| id.parse().ok())
            .and_then(|id| snapshot.section(id))
            .ok_or_else(|| LumennaError::new(format!("no section called '{name}'{}", hint(name, live().map(|s| s.name.as_str()))))),
        _ => Err(LumennaError::new(format!("more than one project has a section called '{name}'; say which, as Project/{name}"))),
    }
}

/// The saved filter whose whole identifier `name` is, as its row's actions name it, else the one
/// called `name`, or a sentence suggesting the nearest name.
pub fn filter<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a lumenna_core::model::SavedFilter> {
    let live = || snapshot.saved_filters.values().filter(|f| f.deleted_at.is_none());
    let by_id = name.trim().parse().ok().and_then(|id| snapshot.saved_filters.get(&id)).filter(|f| f.deleted_at.is_none());
    by_id.or_else(|| live().find(|f| lumenna_core::suggest::same_name(&f.name, name))).ok_or_else(|| {
        LumennaError::new(format!("no saved filter called '{name}'{}", hint(name, live().map(|f| f.name.as_str()))))
    })
}

/// The template whose whole identifier `name` is, else the one called `name`, or a sentence
/// suggesting the nearest name.
pub fn template<'a>(snapshot: &'a Snapshot, name: &str) -> Result<&'a lumenna_core::model::Template> {
    let live = || snapshot.templates.values().filter(|t| t.deleted_at.is_none());
    let by_id = name.trim().parse().ok().and_then(|id| snapshot.templates.get(&id)).filter(|t| t.deleted_at.is_none());
    by_id.or_else(|| lumenna_core::template::named(snapshot, name.trim())).ok_or_else(|| {
        LumennaError::new(format!("no template called '{name}'{}", hint(name, live().map(|t| t.name.as_str()))))
    })
}

/// A date phrase, resolved against now — `today`, `friday`, `2026-03-01`, `next week` from
/// the week starting on `week_start` — or today when there is none.
pub fn date(text: Option<&str>, now: &ZonedDateTime, week_start: civil::Weekday) -> Result<civil::Date> {
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(now.date());
    };
    let tokens = words(text);
    let (spec, used) = lumenna_parse::date::parse_date(&tokens, 0)
        .ok_or_else(|| LumennaError::new(format!("could not read a date from '{text}'")))?;
    whole(text, &tokens, used, "a date")?;
    spec.resolve_in(now, week_start)
        .ok_or_else(|| LumennaError::new(format!("could not read a date from '{text}'")))
}

/// A due phrase, or `none` to clear it.
///
/// The whole text has to be the phrase. Reading `friday blah` as Friday would swallow words
/// silently, which quick add never does: here there is no title for the rest to land in, so
/// it is refused.
pub fn due(text: &str, now: &ZonedDateTime, week_start: civil::Weekday) -> Result<Option<Due>> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let tokens = words(text);
    let when = lumenna_parse::date::parse_when(&tokens, 0)
        .ok_or_else(|| LumennaError::new(format!("could not read a date from '{text}'")))?;
    whole(text, &tokens, when.words, "a date")?;
    Ok(when.spec.resolve_in(now, week_start)?)
}

/// A day alone, read as a date phrase is (`next monday`, `2026-10-12`), or `none`: a start or a
/// deadline, which name a day and never a time or a repetition.
pub fn day(text: &str, now: &ZonedDateTime, week_start: civil::Weekday) -> Result<Option<civil::Date>> {
    if text.trim().eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let tokens = words(text);
    let (spec, used) = lumenna_parse::date::parse_date(&tokens, 0)
        .ok_or_else(|| LumennaError::new(format!("could not read a day from '{text}'")))?;
    whole(text, &tokens, used, "a day")?;
    spec.resolve_in(now, week_start).map(Some).ok_or_else(|| LumennaError::new(format!("there is no day {text}")))
}

/// When a task may be begun: a day as [`day`] reads one, `someday`, or `none`.
pub fn start(text: &str, now: &ZonedDateTime, week_start: civil::Weekday) -> Result<Option<lumenna_core::model::Start>> {
    if text.trim().eq_ignore_ascii_case(lumenna_core::model::Start::SOMEDAY) {
        return Ok(Some(lumenna_core::model::Start::Someday));
    }
    Ok(day(text, now, week_start)?.map(lumenna_core::model::Start::On))
}

/// A repetition phrase — `every monday`, `every! 2 weeks` — as the rule and whether it counts
/// from completion. The whole text has to be the phrase.
pub fn repetition(text: &str) -> Result<(RecurrenceSpec, bool)> {
    let tokens = words(text);
    let (spec, from_completion, used) = lumenna_parse::date::parse_recurrence(&tokens, 0)
        .ok_or_else(|| {
            LumennaError::new(format!(
                "could not read a repetition from '{text}'; try something like 'every monday'"
            ))
        })?;
    whole(text, &tokens, used, "a repetition")?;
    Ok((spec, from_completion))
}

/// Refuses a phrase with words left over after what was understood, naming them.
fn whole(text: &str, tokens: &[lumenna_parse::Word], used: usize, what: &str) -> Result<()> {
    match tokens.get(used) {
        None => Ok(()),
        Some(word) => Err(LumennaError::new(format!(
            "read {what} from the start of '{text}' but not '{}'",
            text[word.start..].trim()
        ))),
    }
}

/// A time of day: `9am`, `14:30` — or `14:30:00`, the form these were once shown in, so a
/// value read back unchanged still reads.
pub fn time(text: &str) -> Result<civil::Time> {
    if let Ok(time) = text.trim().parse::<civil::Time>() {
        return Ok(time);
    }
    let tokens = words(text);
    let (time, used) = lumenna_parse::date::parse_time(&tokens, 0)
        .ok_or_else(|| LumennaError::new(format!("could not read a time from '{text}'")))?;
    whole(text, &tokens, used, "a time")?;
    Ok(time)
}

/// A block's or a filter's query, read against the names the store holds.
pub fn query(snapshot: &Snapshot, text: &str) -> Result<Expr> {
    Ok(parse_filter(text, &Known::from_snapshot(snapshot))?)
}

/// What a list's query selects, and the order it names, as said back.
pub fn described(expr: &Expr, sort: Option<lumenna_core::filter::Sort>) -> String {
    match sort {
        None => expr.describe(),
        Some(lumenna_core::filter::Sort::Urgency) => format!("{}, most urgent first", expr.describe()),
        Some(lumenna_core::filter::Sort::Added) => format!("{}, in the order added", expr.describe()),
    }
}

/// A list's query, which may end in `sort: urgency`.
pub fn list_query(snapshot: &Snapshot, text: &str) -> Result<(Expr, Option<lumenna_core::filter::Sort>)> {
    Ok(lumenna_parse::parse_query(text, &Known::from_snapshot(snapshot))?)
}

/// `45m`, `2h`, `1h30m`, `1h 30m`, `45 minutes`, or a bare number of minutes: the whole text,
/// so `45m tomorrow` is refused rather than read as 45.
pub fn minutes(text: &str) -> Result<u32> {
    if let Ok(plain) = text.trim().parse::<u32>() {
        return Ok(plain);
    }
    let joined: String = text.to_lowercase().split_whitespace().collect();
    lumenna_parse::words::minutes_of(&joined)
        .ok_or_else(|| LumennaError::new(format!("could not read a duration from '{text}'")))
}

/// A task's energy as typed: `low`, `medium`, `high`, or `none` (also empty) for not rated.
///
/// # Errors
///
/// If it is none of those.
pub fn energy(text: &str) -> Result<Option<lumenna_core::energy::Energy>> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") || text.eq_ignore_ascii_case("not rated") {
        return Ok(None);
    }
    text.parse()
        .map(Some)
        .map_err(|()| LumennaError::new(format!("'{text}' is not an energy; say low, medium, high, or none")))
}

/// A block's hours as typed: `best`, `worst`, or `none` (also empty) for ordinary.
///
/// # Errors
///
/// If it is none of those.
pub fn hours(text: &str) -> Result<Option<lumenna_core::energy::Hours>> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") || text.eq_ignore_ascii_case("ordinary") {
        return Ok(None);
    }
    text.parse()
        .map(Some)
        .map_err(|()| LumennaError::new(format!("'{text}' is not a block's hours; say best, worst, or none")))
}

/// A yes or a no, in the words a person types for one.
pub fn yes_or_no(text: &str) -> Result<bool> {
    match text.to_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        other => Err(LumennaError::new(format!("'{other}' is not yes or no"))),
    }
}

/// A key that sorts after everything already there.
pub fn order_after(existing: impl Iterator<Item = OrderKey>) -> OrderKey {
    existing.max().map_or_else(OrderKey::middle, |last| OrderKey::after(&last))
}

/// A block kind's word: work, break or event.
pub fn block_kind(word: &str) -> Result<lumenna_core::model::BlockKind> {
    match word.to_lowercase().as_str() {
        "work" => Ok(lumenna_core::model::BlockKind::Work),
        "break" => Ok(lumenna_core::model::BlockKind::Break),
        "event" => Ok(lumenna_core::model::BlockKind::Event),
        other => Err(LumennaError::new(format!(
            "'{other}' is not a block kind; use work, break, or event"
        ))),
    }
}

/// A day of a block, `<series>@<date>`, as its two halves.
///
/// # Errors
///
/// If it names no day.
pub fn split_day(target: &str) -> Result<(&str, &str)> {
    target.split_once('@').ok_or_else(|| LumennaError::new(format!("'{target}' does not name a day of a block")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::model::Task;

    #[test]
    fn an_empty_identifier_names_nothing_even_with_one_record() {
        let mut snapshot = Snapshot::default();
        let task = Task::new(Project::inbox().id, "Only", OrderKey::middle());
        snapshot.tasks.insert(task.id, task);
        assert!(task_id(&snapshot, "").is_err());
        assert!(task_id(&snapshot, "  ").is_err());
    }

    #[test]
    fn a_length_is_the_whole_text() {
        assert_eq!(minutes("45m").unwrap(), 45);
        assert_eq!(minutes("1h 30m").unwrap(), 90);
        assert_eq!(minutes("45 minutes").unwrap(), 45);
        assert!(minutes("45m tomorrow").is_err());
    }

    #[test]
    fn a_project_picked_by_identifier_is_that_one_though_another_shares_its_name() {
        let mut snapshot = Snapshot::default();
        let first = Project::new("Home", OrderKey::middle());
        let second = Project::new("Home", OrderKey::middle());
        let wanted = second.id;
        snapshot.projects.insert(first.id, first);
        snapshot.projects.insert(second.id, second);
        assert_eq!(project(&snapshot, &wanted.to_string()).unwrap().id, wanted);
    }

    #[test]
    fn a_projects_labels_and_filters_own_actions_name_it_by_identifier_and_find_it_again() {
        use lumenna_core::model::{Label, SavedFilter};
        let mut snapshot = Snapshot::default();
        let home = Project::new("Home", OrderKey::middle());
        let other = Project::new("Home", OrderKey::middle());
        let calls = Label::new("calls", OrderKey::middle());
        let urgent = SavedFilter {
            id: lumenna_core::id::FilterId::new(),
            name: "Urgent".to_owned(),
            query: "p1".to_owned(),
            order: OrderKey::middle(),
            color: None,
            deleted_at: None,
        };
        snapshot.projects.insert(other.id, other);
        snapshot.projects.insert(home.id, home.clone());
        snapshot.labels.insert(calls.id, calls.clone());
        snapshot.saved_filters.insert(urgent.id, urgent.clone());
        for action in crate::actions::project(&snapshot, &home) {
            assert_eq!(project(&snapshot, &action.target).unwrap().id, home.id, "{:?}", action.kind);
        }
        for action in crate::actions::label(&snapshot, &calls) {
            assert_eq!(label(&snapshot, &action.target).unwrap().id, calls.id, "{:?}", action.kind);
        }
        for action in crate::actions::filter(&snapshot, &urgent) {
            assert_eq!(filter(&snapshot, &action.target).unwrap().id, urgent.id, "{:?}", action.kind);
        }
    }
}
