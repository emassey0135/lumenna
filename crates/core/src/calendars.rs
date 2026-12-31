//! The calendars the person follows: which there are, which are shown, and the sets they are shown
//! by.
//!
//! A calendar's events are blocks its source says ([`crate::external`]). One hidden is left out of
//! everything a person is told and the planner counts, by one rule in one place
//! ([`leave_out_hidden`]): what is not in the snapshot is in no list, no plan and no reminder. The
//! blocks themselves stay as they are, so showing it again needs no network, and what its source
//! says goes on being taken in meanwhile.
//!
//! **Which calendars are shown is all that is kept.** A set is only a name some have in common, and
//! showing a set shows those and hides the rest ([`show_only`]), so what is shown is never two
//! answers, a calendar's own and its set's.

use std::collections::BTreeSet;

use jiff::Timestamp;

use crate::custom::folded;
use crate::words::listed;
use crate::edit::{Change, Edit, EditError, Transition};
use crate::external::{self, Source};
use crate::id::{CalendarId, ProjectId};
use crate::model::{BlockSeries, Calendar, Project};
use crate::snapshot::Snapshot;

/// The longest name a set may have, in characters.
pub const SET_NAME_MAX: usize = 60;

/// The calendars followed, by name.
#[must_use]
pub fn followed(snapshot: &Snapshot) -> Vec<&Calendar> {
    let mut live: Vec<&Calendar> = snapshot.calendars.values().filter(|c| c.deleted_at.is_none()).collect();
    live.sort_by_cached_key(|c| (folded(&c.name), c.id));
    live
}

/// The calendar `id`, if it is followed.
///
/// # Errors
///
/// If it is not here, or was removed.
pub fn live(snapshot: &Snapshot, id: CalendarId) -> Result<&Calendar, EditError> {
    snapshot.calendars.get(&id).filter(|c| c.deleted_at.is_none()).ok_or(EditError::NotFound { kind: "calendar" })
}

/// The calendars that have `series`, by identifier, whether or not each is still followed.
fn having(series: &BlockSeries) -> impl Iterator<Item = CalendarId> + '_ {
    let external = series.external.as_ref().filter(|external| !external.gone);
    external.into_iter().flat_map(|external| std::iter::once(&external.source).chain(&external.also)).filter_map(|source| source.parse().ok())
}

/// Whether the calendar `id` has `series`, alone or with others.
#[must_use]
pub fn has(id: CalendarId, series: &BlockSeries) -> bool {
    having(series).any(|of| of == id)
}

/// The calendar followed that `series` is from, one shown before one hidden; none for the person's own.
#[must_use]
pub fn of<'a>(snapshot: &'a Snapshot, series: &BlockSeries) -> Option<&'a Calendar> {
    let followed: Vec<&Calendar> = having(series).filter_map(|id| live(snapshot, id).ok()).collect();
    followed.iter().find(|calendar| !calendar.hidden).or(followed.first()).copied()
}

/// The names of the sets there are, each spelled as its first calendar has it.
#[must_use]
pub fn sets(snapshot: &Snapshot) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut names: Vec<String> =
        followed(snapshot).into_iter().flat_map(|c| &c.sets).filter(|name| seen.insert(folded(name))).cloned().collect();
    names.sort_by_cached_key(|name| folded(name));
    names
}

/// Whether `calendar` is in the set `name`, however it is cased.
#[must_use]
pub fn is_in(calendar: &Calendar, name: &str) -> bool {
    calendar.sets.iter().any(|set| folded(set) == folded(name))
}

/// Whether `series` is shown: the person's own, one opened from a file, which is theirs whatever calendar
/// has it too, or one a calendar followed and not hidden has.
#[must_use]
pub fn is_shown(snapshot: &Snapshot, series: &BlockSeries) -> bool {
    let elsewhere = series.external.as_ref().is_some_and(|external| external.source.parse::<CalendarId>().is_ok());
    !elsewhere || having(series).any(|id| live(snapshot, id).is_ok_and(|calendar| !calendar.hidden))
}

/// Leaves out of `snapshot` every block that only calendars not followed and shown have: hidden, removed
/// here while another device fetched an event for it, or gone altogether, as undoing the adding of one
/// leaves it. What a hidden one gives to do stays: a day is made clearer without its events, and an
/// assignment out of sight would only be late.
pub fn leave_out_hidden(snapshot: &mut Snapshot) {
    let mut series = std::mem::take(&mut snapshot.series);
    // One in the trash is listed nowhere already, and what empties the trash looks for it there.
    series.retain(|_, series| series.deleted_at.is_some() || is_shown(snapshot, series));
    snapshot.series = series;
}

fn changed(before: &Calendar, after: Calendar) -> Change {
    Change::Calendar(Box::new(Transition { before: Some(before.clone()), after: Some(after) }))
}

fn edited(description: String, before: &Calendar, after: Calendar) -> Edit {
    if *before == after { Edit::nothing() } else { Edit { description, changes: vec![changed(before, after)] } }
}

/// Follows `calendar`. One followed before and removed since comes back as the person had it, shown;
/// one followed already is left as it is.
#[must_use]
pub fn follow(snapshot: &Snapshot, calendar: Calendar) -> Edit {
    let (name, changes) = match snapshot.calendars.get(&calendar.id) {
        None => (calendar.name.clone(), vec![Change::Calendar(Box::new(Transition::created(calendar)))]),
        Some(held) if held.deleted_at.is_some() => {
            let mut changes = vec![changed(held, Calendar { deleted_at: None, hidden: false, ..held.clone() })];
            // The projects made for its tasks that went with it, at the same moment.
            let source = held.id.to_string();
            let its = snapshot.tasks.values().filter(|task| task.external.as_ref().is_some_and(|external| external.source == source));
            let of_its: BTreeSet<ProjectId> = its.map(|task| task.project_id).collect();
            let went = snapshot.projects.values().filter(|project| project.deleted_at == held.deleted_at && of_its.contains(&project.id));
            changes.extend(went.map(|project| {
                let back = Project { deleted_at: None, ..project.clone() };
                Change::Project(Box::new(Transition { before: Some(project.clone()), after: Some(back) }))
            }));
            (held.name.clone(), changes)
        }
        Some(_) => return Edit::nothing(),
    };
    Edit { description: format!("Added calendar {name}"), changes }
}

/// Renames the calendar `id`, on the person's devices alone.
///
/// # Errors
///
/// If it is not followed.
pub fn rename(snapshot: &Snapshot, id: CalendarId, name: &str) -> Result<Edit, EditError> {
    let before = live(snapshot, id)?;
    Ok(edited(format!("Renamed calendar {} to {name}", before.name), before, Calendar { name: name.to_owned(), ..before.clone() }))
}

/// Gives the calendar `id` a colour, or takes it off.
///
/// # Errors
///
/// If it is not followed.
pub fn recolour(snapshot: &Snapshot, id: CalendarId, colour: Option<String>) -> Result<Edit, EditError> {
    let before = live(snapshot, id)?;
    let said = match &colour {
        Some(colour) => format!("Gave calendar {} the colour {colour}", before.name),
        None => format!("Took the colour off calendar {}", before.name),
    };
    Ok(edited(said, before, Calendar { color: colour, ..before.clone() }))
}

/// Hides the calendar `id`, or shows it.
///
/// # Errors
///
/// If it is not followed.
pub fn hide(snapshot: &Snapshot, id: CalendarId, hidden: bool) -> Result<Edit, EditError> {
    let before = live(snapshot, id)?;
    let said = format!("{} calendar {}", if hidden { "Hid" } else { "Showed" }, before.name);
    Ok(edited(said, before, Calendar { hidden, ..before.clone() }))
}

/// Shows the calendars of the set `name` and hides the rest, or shows every one.
///
/// # Errors
///
/// If no calendar is in that set.
pub fn show_only(snapshot: &Snapshot, name: Option<&str>) -> Result<Edit, EditError> {
    let every = followed(snapshot);
    if name.is_some_and(|name| !every.iter().any(|c| is_in(c, name))) {
        return Err(EditError::NotFound { kind: "set of calendars" });
    }
    let changes = every.into_iter().filter_map(|before| {
        let hidden = name.is_some_and(|name| !is_in(before, name));
        (before.hidden != hidden).then(|| changed(before, Calendar { hidden, ..before.clone() }))
    });
    let changes: Vec<Change> = changes.collect();
    if changes.is_empty() {
        return Ok(Edit::nothing());
    }
    let description = name.map_or_else(|| "Showed every calendar".to_owned(), |name| format!("Showed only the calendars of {name}"));
    Ok(Edit { description, changes })
}

/// Reads the names of sets, separated by commas: the spaces of each single, and each once.
///
/// # Errors
///
/// In words, when one is longer than [`SET_NAME_MAX`].
pub fn read_sets(given: &str) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let names = given.split(',').map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "));
    let names: Vec<String> = names.filter(|name| !name.is_empty() && seen.insert(folded(name))).collect();
    if names.iter().any(|name| name.chars().count() > SET_NAME_MAX) {
        return Err(format!("a set's name is at most {SET_NAME_MAX} characters long"));
    }
    Ok(names)
}

/// Has the calendar `id` be in the sets `names` and no other. A set there is keeps its spelling, one
/// there is not is made, and one goes with its last calendar.
///
/// # Errors
///
/// If it is not followed.
pub fn put_in_sets(snapshot: &Snapshot, id: CalendarId, names: &[String]) -> Result<Edit, EditError> {
    let before = live(snapshot, id)?;
    let known = sets(snapshot);
    let spelled = |name: &String| known.iter().find(|set| folded(set) == folded(name)).unwrap_or(name).clone();
    let sets: BTreeSet<String> = names.iter().map(spelled).collect();
    let said = if sets.is_empty() {
        format!("Took {} out of every set", before.name)
    } else {
        format!("Put {} in {}", before.name, listed(&sets.iter().cloned().collect::<Vec<_>>()))
    };
    Ok(edited(said, before, Calendar { sets, ..before.clone() }))
}

/// What a calendar is to what it says of its events (`crate::external`).
#[must_use]
pub fn source(calendar: &Calendar) -> Source {
    Source { provider: calendar.provider, id: calendar.id.to_string(), read_only: true }
}

/// What follows the calendars `ids` no more, and their names.
fn removing(snapshot: &Snapshot, ids: &BTreeSet<CalendarId>, now: Timestamp) -> Result<(Vec<Change>, String), EditError> {
    let followed = ids.iter().map(|id| live(snapshot, *id)).collect::<Result<Vec<_>, _>>()?;
    let mut changes: Vec<Change> = followed.iter().map(|before| changed(before, Calendar { deleted_at: Some(now), ..(*before).clone() })).collect();
    changes.extend(external::emptied(snapshot, &followed.iter().map(|calendar| source(calendar)).collect::<Vec<_>>(), now));
    Ok((changes, called(&followed)))
}

/// Calendars by their names, as an edit's description has them: "calendars Home and Work".
fn called(calendars: &[&Calendar]) -> String {
    let names: Vec<&str> = calendars.iter().map(|calendar| calendar.name.as_str()).collect();
    format!("{} {}", if names.len() == 1 { "calendar" } else { "calendars" }, listed(&names))
}

/// Stops following the calendar `id`: its events go with it, and what tasks it gave that are not done
/// go to the trash, from where all of them come back if it is followed again.
///
/// # Errors
///
/// If it is not followed.
pub fn remove(snapshot: &Snapshot, id: CalendarId, now: Timestamp) -> Result<Edit, EditError> {
    let (changes, called) = removing(snapshot, &[id].into(), now)?;
    Ok(Edit { description: format!("Removed {called}"), changes })
}

/// What following the calendars `ids` has done, for the undo history: undone, they are removed as
/// [`remove`] removes one, with the `projects` made for their tasks, and can be followed again.
///
/// # Errors
///
/// If one is not followed.
pub fn added(snapshot: &Snapshot, ids: &BTreeSet<CalendarId>, projects: &BTreeSet<ProjectId>, now: Timestamp) -> Result<Edit, EditError> {
    let (mut changes, called) = removing(snapshot, ids, now)?;
    let made = projects.iter().filter_map(|id| snapshot.projects.get(id));
    changes.extend(made.map(|project| {
        let trashed = Project { deleted_at: Some(now), ..project.clone() };
        Change::Project(Box::new(Transition { before: Some(project.clone()), after: Some(trashed) }))
    }));
    let removed = Edit { description: String::new(), changes };
    Ok(Edit { description: format!("Added {called}"), ..removed.inverse() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockKind, ExternalProvider};
    use jiff::civil::{date, time};

    fn calendar(name: &str, sets: &[&str]) -> Calendar {
        Calendar {
            id: external::calendar_id("ics", name),
            provider: ExternalProvider::IcsUrl,
            name: name.to_owned(),
            zone: None,
            color: None,
            hidden: false,
            sets: sets.iter().map(|set| (*set).to_owned()).collect(),
            deleted_at: None,
        }
    }

    fn after(mut snapshot: Snapshot, edit: Edit) -> Snapshot {
        for change in edit.changes {
            match change {
                Change::Calendar(change) => {
                    let after = change.after.unwrap();
                    snapshot.calendars.insert(after.id, after);
                }
                Change::Series(change) => {
                    let after = change.after.unwrap();
                    snapshot.series.insert(after.id, after);
                }
                other => panic!("{other:?}"),
            }
        }
        snapshot
    }

    fn following(calendars: &[Calendar]) -> Snapshot {
        calendars.iter().fold(Snapshot::default(), |snapshot, one| {
            let edit = follow(&snapshot, one.clone());
            after(snapshot, edit)
        })
    }

    fn shown(snapshot: &Snapshot) -> Vec<&str> {
        followed(snapshot).into_iter().filter(|c| !c.hidden).map(|c| c.name.as_str()).collect()
    }

    fn with_event(snapshot: &Snapshot, of: &Calendar) -> Snapshot {
        let block = BlockSeries::one_off("Standup", BlockKind::Event, date(2030, 4, 9), time(9, 0, 0, 0), 30).unwrap();
        let source = external::Source { provider: of.provider, id: of.id.to_string(), read_only: true };
        let told = external::Told { external_id: "a".to_owned(), record: block, says: &["title"], days: std::collections::BTreeMap::new() };
        let fetched = external::Fetched { source, projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), blocks: vec![told], whole: None };
        after(snapshot.clone(), external::take_in(snapshot, &fetched, &BTreeSet::new(), Timestamp::UNIX_EPOCH))
    }

    #[test]
    fn showing_a_set_shows_its_calendars_and_hides_the_rest_and_showing_all_shows_every_one() {
        let held = following(&[calendar("Work", &["Office"]), calendar("Team", &["Office", "Travel"]), calendar("Family", &[])]);
        assert_eq!(sets(&held), ["Office", "Travel"]);
        let office = after(held.clone(), show_only(&held, Some("office")).unwrap());
        assert_eq!(shown(&office), ["Team", "Work"]);
        let travel = after(office.clone(), show_only(&office, Some("Travel")).unwrap());
        assert_eq!(shown(&travel), ["Team"]);
        let every = after(travel.clone(), show_only(&travel, None).unwrap());
        assert_eq!(shown(&every), ["Family", "Team", "Work"]);
        assert!(show_only(&every, None).unwrap().is_empty());
        assert!(show_only(&every, Some("Holiday")).is_err());
    }

    #[test]
    fn a_set_is_one_however_it_is_cased_and_goes_with_its_last_calendar() {
        let held = following(&[calendar("Work", &["Office"]), calendar("Team", &[])]);
        let (work, team) = (external::calendar_id("ics", "Work"), external::calendar_id("ics", "Team"));
        let edit = put_in_sets(&held, team, &read_sets(" OFFICE ,, Out  of town, office").unwrap()).unwrap();
        assert_eq!(edit.description, "Put Team in Office and Out of town");
        let held = after(held, edit);
        assert_eq!(sets(&held), ["Office", "Out of town"]);
        let held = after(held.clone(), put_in_sets(&held, team, &[]).unwrap());
        assert!(put_in_sets(&held, work, &["office".to_owned()]).unwrap().is_empty());
        let held = after(held.clone(), put_in_sets(&held, work, &[]).unwrap());
        assert!(sets(&held).is_empty());
        assert!(read_sets(&"x".repeat(SET_NAME_MAX + 1)).is_err());
    }

    #[test]
    fn a_hidden_calendars_events_are_left_out_and_a_removed_ones_go_until_it_is_followed_again() {
        let work = calendar("Work", &[]);
        let held = with_event(&following(std::slice::from_ref(&work)), &work);
        let left = |snapshot: &Snapshot| {
            let mut seen = snapshot.clone();
            leave_out_hidden(&mut seen);
            seen.series.len()
        };
        assert_eq!(left(&held), 1);
        let hidden = after(held.clone(), hide(&held, work.id, true).unwrap());
        assert_eq!(left(&hidden), 0);

        let removed = after(held.clone(), remove(&held, work.id, Timestamp::UNIX_EPOCH).unwrap());
        let event = removed.series.values().next().unwrap();
        assert!(event.deleted_at.is_some() && event.external.as_ref().unwrap().gone);
        assert!(followed(&removed).is_empty() && rename(&removed, work.id, "Job").is_err());
        // Fetched on another device before it heard: here, and shown nowhere.
        let late = with_event(&removed, &work);
        assert!(late.series.values().next().unwrap().deleted_at.is_none());
        assert_eq!(left(&late), 0);
        let again = after(late.clone(), follow(&late, Calendar { name: "As its feed says".to_owned(), ..work.clone() }));
        assert_eq!((shown(&again), left(&again)), (vec!["Work"], 1));
        // Undoing the adding of it takes the calendar itself away, and leaves what was fetched.
        let undone = Snapshot { calendars: std::collections::BTreeMap::new(), ..held };
        assert_eq!(left(&undone), 0);
    }

    #[test]
    fn a_meeting_two_calendars_have_is_there_while_either_has_it_and_is_shown() {
        let (mine, theirs) = (calendar("Mine", &[]), calendar("A colleague's", &[]));
        let held = with_event(&following(&[mine.clone(), theirs.clone()]), &theirs);
        let held = with_event(&held, &mine);
        let seen = |snapshot: &Snapshot| {
            let mut seen = snapshot.clone();
            leave_out_hidden(&mut seen);
            seen.series.values().filter(|series| series.deleted_at.is_none()).count()
        };
        let event = |snapshot: &Snapshot| snapshot.series.values().next().unwrap().clone();
        assert_eq!((held.series.len(), of(&held, &event(&held)).unwrap().id), (1, theirs.id));
        assert!(has(mine.id, &event(&held)) && has(theirs.id, &event(&held)));
        // Told the same again, there is nothing to write.
        assert_eq!(with_event(&held, &mine).series, held.series);

        let hidden = after(held.clone(), hide(&held, theirs.id, true).unwrap());
        assert_eq!((seen(&hidden), of(&hidden, &event(&hidden)).unwrap().id), (1, mine.id));
        let both = after(hidden.clone(), hide(&hidden, mine.id, true).unwrap());
        assert_eq!(seen(&both), 0);

        let removed = after(held.clone(), remove(&held, theirs.id, Timestamp::UNIX_EPOCH).unwrap());
        assert_eq!((seen(&removed), has(theirs.id, &event(&removed))), (1, false));
        let neither = after(removed.clone(), remove(&removed, mine.id, Timestamp::UNIX_EPOCH).unwrap());
        assert!(event(&neither).deleted_at.is_some());
        // The one it was not first from goes first: the other still has it alone.
        let removed = after(held.clone(), remove(&held, mine.id, Timestamp::UNIX_EPOCH).unwrap());
        assert_eq!((seen(&removed), event(&removed).external.unwrap().also.len()), (1, 0));
    }
}
