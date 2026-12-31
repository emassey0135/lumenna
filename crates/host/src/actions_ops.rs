//! Running a row's action, and what a pick offers: the half of the actions that reads the
//! store. Which actions a row has, and what each asks, are `lumenna_records::actions`.


use jiff::ZonedDateTime;

use crate::actions::{Action, ActionKind, Answer, Choices, Question, Subject};
use crate::error::{LumennaError, Result};
use crate::types::{Change, Direction, MoveTarget};
use crate::{Lumenna, repaired, resolve};
use lumenna_records::resolve::split_day;

// ---------------------------------------------------------------------------------------
// What a picker offers
// ---------------------------------------------------------------------------------------

fn answer_text(answer: &Answer) -> Result<String> {
    match answer {
        Answer::Text { text } => Ok(text.trim().to_owned()),
        _ => Err(LumennaError::new("this needs a line of text")),
    }
}

fn answer_pick(answer: &Answer) -> Result<(String, Option<String>)> {
    match answer {
        Answer::Picked { id, length } => Ok((id.clone(), length.clone())),
        _ => Err(LumennaError::new("this needs a choice")),
    }
}

/// An optional length: empty is none.
fn length(text: Option<&str>) -> Result<Option<u32>> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(text) => resolve::minutes(text).map(Some),
    }
}

pub(crate) fn timer(timer: crate::types::Timer) -> Change {
    Change {
        announcement: timer.announcement,
        notices: timer.notices,
        changed: timer.changed,
        affected: crate::types::Affected { assignments: vec![timer.assignment], ..Default::default() },
        task: None,
    }
}

impl Lumenna {
    /// The actions of the record `target` names, found as the operation acting on it finds
    /// it: a project, label or saved filter by name, a block by identifier, a device by name or
    /// identifier. For a client that offers one action by name rather than from a row it
    /// listed, such as a command line asking the action's question before deleting.
    ///
    /// # Errors
    ///
    /// If nothing, or more than one record, matches, or `subject` is not one of those.
    pub fn actions_of(&self, subject: Subject, target: &str) -> Result<Vec<Action>> {
        #[cfg(feature = "link")]
        if subject == Subject::Device {
            return self.device_actions(target);
        }
        self.with(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            Ok(match subject {
                Subject::Project => crate::actions::project(&snapshot, resolve::project(&snapshot, target)?),
                Subject::Label => crate::actions::label(&snapshot, resolve::label(&snapshot, target)?),
                Subject::Section => crate::actions::section(&snapshot, resolve::section(&snapshot, target, None)?),
                Subject::Filter => crate::actions::filter(&snapshot, resolve::filter(&snapshot, target)?),
                Subject::Calendar => lumenna_records::calendars::actions(resolve::calendar(&snapshot, target)?),
                Subject::Template => crate::actions::template(resolve::template(&snapshot, target)?),
                // One day of a block as that day has it.
                Subject::Block if target.contains('@') => {
                    let (series, date) = split_day(target)?;
                    let id = resolve::series_id(&snapshot, series)?;
                    let named = format!("{id}@{date}");
                    let now = ZonedDateTime::now();
                    let day = crate::plan::starts_on(&snapshot, &named, &now).ok_or_else(|| LumennaError::new("no such block"))?;
                    let block = crate::plan::plan(&snapshot, day, &now)?.blocks.into_iter().find(|block| block.id == named);
                    crate::actions::block(&snapshot, &block.ok_or_else(|| LumennaError::new("that block does not happen that day"))?)
                }
                Subject::Series | Subject::Block => {
                    let id = resolve::series_id(&snapshot, target)?;
                    let series = snapshot.series.get(&id).ok_or_else(|| LumennaError::new("no such block"))?;
                    crate::actions::series(series)
                }
                other => return Err(LumennaError::new(format!("the actions of a {other:?} are found on its row"))),
            })
        })
    }

    /// What a [`Question::Pick`] offers for `action`, in order: never a task as its own
    /// parent or a project inside itself, never a wait that would close a cycle.
    ///
    /// # Errors
    ///
    /// If the record it acts on cannot be found, or the action picks nothing.
    pub fn choices(&self, action: Action) -> Result<Choices> {
        let now = ZonedDateTime::now();
        self.with(|store| {
            store.load_all_years()?;
            lumenna_records::choices::offered(&repaired(store), &action, &now)
        })
    }
    /// Runs `action` with the answer to its question: [`Answer::Yes`] for one that asks
    /// nothing or a confirmation.
    ///
    /// # Errors
    ///
    /// If the answer is not the kind its question asks, the action is a client's form, or
    /// the operation it runs refuses.
    pub fn act(&self, action: Action, answer: Answer) -> Result<Change> {
        use ActionKind as K;
        use Subject as S;
        if action.question == Question::Form {
            return Err(LumennaError::new(format!("{} opens a form of the app's own", action.title)));
        }
        if matches!(action.question, Question::Confirm { .. } | Question::Immediate) && answer != Answer::Yes {
            return Ok(Change::unchanged("nothing was done"));
        }
        let target = action.target.as_str();
        match (action.subject, action.kind) {
            (S::Task, K::MarkDone) => self.complete_task(target),
            (S::Task, K::MarkNotDone) => self.uncomplete_task(target),
            (S::Task, K::Delete) => self.trash_task(target),
            (S::Task, K::Restore) => self.restore_task(target),
            (S::Task, K::Duplicate) => self.duplicate_task(target),
            (S::Project, K::Duplicate) => self.duplicate_project(target),
            (S::Block | S::Series, K::Duplicate) => self.duplicate_block(target, None),
            (S::Task | S::Project | S::Block | S::Series, K::SaveAsTemplate) => {
                // The name typed, or, asked whether to replace the one that has it, that one's.
                let replaces = matches!(action.question, Question::Confirm { .. });
                let typed = if replaces { None } else { Some(answer_text(&answer)?) };
                let name = typed.as_deref().or(action.other.as_deref());
                self.save_template(action.subject, target, None, name, typed.is_none())
            }
            (S::Template, K::NewFromTemplate) => {
                let (template, day) = answer_pick(&answer)?;
                self.new_from_template(&template, day.as_deref(), Some(target).filter(|project| !project.is_empty()))
            }
            (S::Template, K::Rename) => self.rename_template(target, &answer_text(&answer)?),
            (S::Template, K::Delete) => self.delete_template(target),
            (S::Task, K::DeleteForGood) => self.erase_task(target),
            (S::Task, K::ErasePermanently) => self.erase_task_permanently(target),
            (S::Store, K::EraseEverythingDeleted) => self.erase_everything_deleted(),
            (S::Task, K::MoveToTopLevel) => self.move_task(target, MoveTarget::Top),
            (S::Task, K::MoveToProject) => {
                self.move_task(target, MoveTarget::Project { name: answer_pick(&answer)?.0 })
            }
            (S::Task, K::MoveToSection) => {
                let picked = answer_pick(&answer)?.0;
                self.move_task_to_section(target, Some(picked.as_str()).filter(|p| *p != lumenna_records::choices::NO_SECTION))
            }
            (S::Task, K::New) => self.add_task_in_section(target, &answer_text(&answer)?),
            (S::Section, K::New) => self.add_section(target, &answer_text(&answer)?),
            (S::Section, K::Rename) => self.rename_section(target, &answer_text(&answer)?),
            (S::Section, K::MoveUp) => self.reorder_section(target, Direction::Up),
            (S::Section, K::MoveDown) => self.reorder_section(target, Direction::Down),
            (S::Section, K::Delete) => self.delete_section(target, answer_pick(&answer)?.0 == "keep"),
            (S::Task, K::MakeSubtaskOf) => self.move_task(target, MoveTarget::Parent { id: answer_pick(&answer)?.0 }),
            (S::Task, K::WaitFor) => self.add_dependency(target, &answer_pick(&answer)?.0),
            (S::Task, K::StopWaiting) => self.remove_dependency(target, action.other.as_deref().unwrap_or_default()),
            (S::Task, K::GapAfter) => self.wait_after(target, action.other.as_deref().unwrap_or_default(), &answer_text(&answer)?),
            (S::Task, K::PutInBlock) => {
                let (block, minutes) = answer_pick(&answer)?;
                self.assign(target, &block, None, length(minutes.as_deref())?)
            }
            (S::Block, K::AssignTask) => {
                let (task, minutes) = answer_pick(&answer)?;
                self.assign(&task, target, None, length(minutes.as_deref())?)
            }
            (S::Block, K::CancelDay) => {
                let (series, date) = split_day(target)?;
                self.cancel_occurrence(series, date)
            }
            (S::Block, K::RestoreDay) => {
                let (series, date) = split_day(target)?;
                self.restore_occurrence(series, date)
            }
            (S::Block | S::Series, K::Delete) => self.delete_block(target),
            (S::Sitting, K::StartTimer | K::ResumeTimer) => self.start_timer(target),
            (S::Sitting, K::PauseTimer) => self.pause_timer(target).map(timer),
            (S::Sitting, K::StopTimer) => self.stop_timer(target, None).map(timer),
            (S::Sitting, K::PlannedLength) => self.plan_minutes(target, length(Some(&answer_text(&answer)?))?),
            (S::Sitting, K::LogMinutes) => {
                let text = answer_text(&answer)?;
                if text.is_empty() {
                    return Err(LumennaError::new("say how many minutes, such as 45m"));
                }
                self.stop_timer(target, Some(resolve::minutes(&text)?)).map(timer)
            }
            (S::Sitting, K::Unassign) => self.unassign(target),
            (S::Reminder, K::Edit) => self.change_reminder(target.to_owned(), Some(&answer_text(&answer)?), None),
            (S::Reminder, K::DeliverOn) => self.deliver_reminder(target.to_owned(), answer_pick(&answer)?.0),
            (S::Task, K::TimeZone) => self.set_task_zone(target, Some(answer_text(&answer)?)),
            (S::Series, K::TimeZone) => self.set_block_zone(target, Some(answer_text(&answer)?)),
            (S::Sitting, K::Skip) => self.skip_sitting(target, true),
            (S::Sitting, K::Unskip) => self.skip_sitting(target, false),
            (S::Sitting, K::MoveUp) => self.reorder_sitting(target, Direction::Up),
            (S::Sitting, K::MoveDown) => self.reorder_sitting(target, Direction::Down),
            (S::Sitting, K::CarryForward) => self.carry_forward(target, &answer_pick(&answer)?.0),
            (S::Block, K::EndNow) => self.end_block_now(target),
            (S::Block, K::Extend) => self.extend_block(target, crate::day::EXTEND_MINS),
            (S::Block, K::CarryRest) => self.carry_rest_forward(target),
            (S::Day, K::WhatNow) => self.work_on(&answer_pick(&answer)?.0, &ZonedDateTime::now()),
            (S::Day, K::EndDay) => self.end_day(true),
            (S::Day, K::ClearDay) => self.end_day(false),
            (S::Project, K::Rename) => self.rename_project(target, &answer_text(&answer)?),
            (S::Project, K::NewInside) => self.add_project(&answer_text(&answer)?, Some(target.to_owned())),
            (S::Project, K::New) => self.add_project(&answer_text(&answer)?, None),
            (S::Project, K::MoveUnder) => self.move_project(target, Some(answer_pick(&answer)?.0)),
            (S::Project, K::MoveToTopLevel) => self.move_project(target, None),
            (S::Project, K::MoveUp) => self.reorder_project(target, Direction::Up),
            (S::Project, K::MoveDown) => self.reorder_project(target, Direction::Down),
            (S::Project, K::Weight) => self.weigh_project(target, crate::form::parse_weight(answer_text(&answer)?)?),
            (S::Project, K::Archive | K::Unarchive) => {
                let archived = resolve_archived(self, target)?;
                if archived == (action.kind == K::Archive) {
                    Ok(Change::unchanged(if archived { "it is already archived" } else { "it is not archived" }))
                } else {
                    self.archive_project(target)
                }
            }
            (S::Project, K::Delete) => self.delete_project(target, answer_pick(&answer)?.0 == "keep"),
            (S::Project, K::MergeInto) => self.merge_projects(target, &answer_pick(&answer)?.0),
            (S::Project, K::MarkReviewed) => self.mark_reviewed(target),
            (S::Project, K::ReviewEvery) => {
                // A pick of the intervals, by days; a line saying one, from a client that asks so.
                let every = match &answer {
                    Answer::Picked { id, .. } => id.clone(),
                    _ => answer_text(&answer)?,
                };
                self.review_every(target, &every)
            }
            (S::Task, K::Reconsider) => self.reconsider(target, &answer_pick(&answer)?.0),
            (S::Task, K::Energy) => self.edit_task(target, crate::types::TaskEdit { energy: Some(answer_pick(&answer)?.0), ..Default::default() }),
            (S::Day, K::CheckIn) => self.check_in_energy(&answer_pick(&answer)?.0, None),
            (S::Label, K::Rename) => self.rename_label(target, &answer_text(&answer)?),
            (S::Label, K::New) => self.add_label(&answer_text(&answer)?),
            (S::Label, K::MergeInto) => self.merge_labels(target, &answer_pick(&answer)?.0),
            (S::Label | S::Project | S::Filter | S::Calendar, K::Colour) => {
                // A pick of the palette's colours; a line naming one, from a client that asks so.
                let colour = match &answer {
                    Answer::Picked { id, .. } => id.clone(),
                    _ => answer_text(&answer)?,
                };
                let colour = lumenna_records::colours::colour_named(&colour)?;
                match action.subject {
                    S::Project => self.recolour_project(target, colour),
                    S::Filter => self.recolour_filter(target, colour),
                    S::Calendar => self.recolour_calendar(target, colour),
                    _ => self.recolour_label(target, colour),
                }
            }
            (S::Project, K::Emoji) => self.set_project_emoji(target, &answer_text(&answer)?),
            (S::Project, K::Fields) => {
                let line = match &answer {
                    Answer::Picked { id, length } => lumenna_records::custom::answered(id, length.as_deref().unwrap_or_default()),
                    _ => answer_text(&answer)?,
                };
                self.edit_project(target, None, None, None, Some(&[line]))
            }
            (S::Label, K::MoveUp) => self.reorder_label(target, Direction::Up),
            (S::Label, K::MoveDown) => self.reorder_label(target, Direction::Down),
            (S::Label, K::Delete) => self.delete_label(target),
            (S::Filter, K::Rename) => self.edit_filter(target, Some(answer_text(&answer)?), None),
            (S::Filter, K::ChangeQuery) => {
                let query = answer_text(&answer)?;
                if query.is_empty() {
                    return Err(LumennaError::new("a saved filter needs a query"));
                }
                self.edit_filter(target, None, Some(query))
            }
            (S::Filter, K::MoveUp) => self.reorder_filter(target, Direction::Up),
            (S::Filter, K::MoveDown) => self.reorder_filter(target, Direction::Down),
            (S::Filter, K::Delete) => self.delete_filter(target),
            (S::Calendar, K::Rename) => self.rename_calendar(target, &answer_text(&answer)?),
            // What it asks for goes with `sign_in_calendars`, once it is all answered.
            (S::Calendar, K::SignIn) => Err(LumennaError::new("signing in takes the service, who signs in and a password")),
            (S::Calendar, K::Sets) => self.put_calendar_in_sets(target, &answer_text(&answer)?),
            (S::Calendar, K::Hide) => self.hide_calendar(target, true),
            // The heading's shows every one.
            (S::Calendar, K::Show) if target.is_empty() => self.show_calendars(None),
            (S::Calendar, K::Show) => self.hide_calendar(target, false),
            (S::Calendar, K::ShowOnly) => {
                let picked = answer_pick(&answer)?.0;
                self.show_calendars(lumenna_records::calendars::set_chosen(&picked))
            }
            (S::Calendar, K::Delete) => self.remove_calendar(target),
            (S::Reminder, K::New) => self.add_reminder_saying(target.to_owned(), answer_text(&answer)?),
            (S::Reminder, K::Delete) => self.remove_reminder(target.to_owned()),
            #[cfg(feature = "link")]
            (S::Device, K::Rename) => self.rename_device(target, &answer_text(&answer)?),
            #[cfg(feature = "link")]
            (S::Device, K::Unpair) => self.unpair_device(target),
            #[cfg(feature = "sync")]
            (S::Account, K::Delete) => self.take_away_account(target),
            #[cfg(feature = "sync")]
            (S::Account, K::HandOver) => self.hand_over_account(target, &answer_pick(&answer)?.0),
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            (S::Hook, K::TurnOn | K::TurnOff) => self.turn_hook(target, action.kind == K::TurnOn),
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            (S::Hook, K::Delete) => self.delete_hook(target),
            _ => Err(LumennaError::new(format!("{} is not something this build can do", action.title))),
        }
    }
}

fn resolve_archived(lumenna: &Lumenna, name: &str) -> Result<bool> {
    lumenna.with(|store| Ok(resolve::project(&repaired(store), name)?.archived))
}
