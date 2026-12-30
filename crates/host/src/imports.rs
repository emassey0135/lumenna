//! Taking in the files other task managers export: `lumenna-import` reads them and says what they
//! make here, and this writes it and says what was done.

use std::path::Path;

use jiff::ZonedDateTime;
use lumenna_core::time::long_date;
use lumenna_import::{Asks, Clock, DAY_FIRST, Field, Found, MONTH_FIRST, Placed, Read, THE_REST, place, read};
use lumenna_records::proposals::TimeStyle;
use lumenna_store::backup;
use lumenna_store::export::Imported as Records;

use crate::error::{LumennaError, Result};
use crate::events::Taking;
use crate::types::{Announced, ImportDone, ImportQuestion, Imported, Opened};
use crate::words::{count_line, to_u32};
use crate::{Choice, Choices, Lumenna, Question, repaired};

impl Lumenna {
    /// Takes in the file `name`, holding `bytes`, where another task manager wrote it, or says what has
    /// to be asked first; none where it is of no kind known.
    pub(crate) fn import_theirs(&self, name: &str, bytes: &[u8], answers: &[String]) -> Result<Option<Imported>> {
        let now = ZonedDateTime::now();
        let (called, read) = self.read_theirs(name, bytes, answers, &now)?;
        let found = match read {
            Read::Found(found) => found,
            Read::Events(events) => {
                return self
                    .told(|store| {
                        let taking = Taking::of(store, &called, &events, &now)?;
                        if !taking.edit.is_empty() {
                            self.merged();
                            store.apply_recorded(&taking.edit)?;
                        }
                        Ok(taking.done())
                    })
                    .map(|done| Some(Imported::Export { done }));
            }
            Read::Asks(asks) => return Ok(Some(Imported::Asks { question: question(&called, &asks) })),
            Read::Unknown => return Ok(None),
        };
        self.take_found(&called, &found, &now).map(|done| Some(Imported::Export { done }))
    }

    /// Writes what `found`, out of what is `called` that, makes here, and says what that was.
    pub(crate) fn take_found(&self, called: &str, found: &Found, now: &ZonedDateTime) -> Result<ImportDone> {
        self.told(|store| {
            let snapshot = repaired(store);
            let erased = store.erased();
            let placed = place(found, &snapshot, &|name| erased.contains(name), lumenna_core::time::truncate(now.timestamp()));
            let mut records = Records::default();
            records.projects.clone_from(&placed.projects);
            records.sections.clone_from(&placed.sections);
            records.labels.clone_from(&placed.labels);
            records.tasks.clone_from(&placed.tasks);
            records.completions.clone_from(&placed.completions);
            if !records.is_empty() {
                self.merged();
                store.import(&records, &format!("Imported {called}"))?;
            }
            Ok(done(called, found, &placed, records.len()))
        })
    }

    /// What dates in what is imported are read by.
    pub(crate) fn import_clock(&self, now: &ZonedDateTime) -> Result<Clock> {
        let week_start = self.with(|store| Ok(repaired(store).settings.week_start))?;
        Ok(Clock { now: now.clone(), week_start, day_first: None })
    }
}

impl Lumenna {
    /// The file `name` by its own name alone, and what it is.
    fn read_theirs(&self, name: &str, bytes: &[u8], answers: &[String], now: &ZonedDateTime) -> Result<(String, Read)> {
        let called = Path::new(name).file_name().map_or_else(|| name.to_owned(), |name| name.to_string_lossy().into_owned());
        let clock = self.import_clock(now)?;
        let read = read(&called, bytes, &clock, answers).map_err(|why| LumennaError::new(format!("cannot import {called}: {why}")))?;
        Ok((called, read))
    }

    /// What importing the file `name` would do, asked before it does: for one opened from outside
    /// Lumenna, by a mail program or a page. An event's times are said in `style`'s clock.
    ///
    /// # Errors
    ///
    /// If it is of no kind that can be imported, or the store cannot be read.
    pub fn open_file(&self, name: &str, bytes: &[u8], style: TimeStyle) -> Result<Opened> {
        let now = ZonedDateTime::now();
        let ask = |title: String, message: &str, yes: &str| Opened::Asks(Question::Confirm { title, message: message.to_owned(), yes: yes.to_owned() });
        if backup::is_backup(bytes) {
            let called = Path::new(name).file_name().map_or_else(|| name.to_owned(), |name| name.to_string_lossy().into_owned());
            return Ok(ask(format!("Restore {called}?"), "What the backup holds that this device lacks is added. Nothing here is removed.", "Restore"));
        }
        let (called, read) = self.read_theirs(name, bytes, &[], &now)?;
        match read {
            Read::Events(events) => self.with(|store| {
                let taking = Taking::of(store, &called, &events, &now)?;
                Ok(match taking.question(&called, &now, style) {
                    Some(question) => Opened::Asks(question),
                    None => {
                        let done = taking.done();
                        Opened::Nothing(lumenna_records::words::spoken(&done.announcement, &done.notices))
                    }
                })
            }),
            Read::Found(_) | Read::Asks(_) => Ok(ask(format!("Import {called}?"), "The tasks it holds that are not here yet are added. Nothing here is changed or removed.", "Import")),
            Read::Unknown => {
                crate::durability::export_of(name, bytes)?;
                Ok(ask(format!("Import {called}?"), "What differs here is changed to match it, your settings too. Nothing here is removed.", "Import"))
            }
        }
    }
}

/// What is said of an import, `created` being how many records it made.
fn done(called: &str, found: &Found, placed: &Placed, created: usize) -> ImportDone {
    let from = found.system.name().filter(|name| *name != called).map(|name| format!(" from {name}")).unwrap_or_default();
    let announcement = if created > 0 {
        let projects = Some(placed.projects.len()).filter(|count| *count > 0).map(|count| format!("{}, ", count_line(count, "project"))).unwrap_or_default();
        format!("Imported {called}{from}: {projects}{}", count_line(placed.tasks.len(), "task"))
    } else if placed.here + placed.trashed + placed.erased > 0 {
        format!("{called} holds nothing new")
    } else {
        format!("{called} holds nothing to import")
    };
    let mut done = ImportDone {
        announcement,
        notices: Vec::new(),
        created: to_u32(created),
        updated: 0,
        unchanged: to_u32(placed.here),
        skipped: to_u32(placed.trashed + placed.erased + placed.blank),
        block: None,
    };
    let tasks = |count: usize, one: &str, more: &str| format!("{} {}", count_line(count, "task"), if count == 1 { one } else { more });
    let mut notices = Vec::new();
    if placed.here > 0 {
        notices.push(tasks(placed.here, "was here already, and is as it was", "were here already, and are as they were"));
    }
    if placed.trashed > 0 {
        notices.push(tasks(placed.trashed, "is in the trash here, and stays there", "are in the trash here, and stay there"));
    }
    if placed.erased > 0 {
        notices.push(format!("left out {}", tasks(placed.erased, "erased for good here", "erased for good here")));
    }
    if placed.blank > 0 {
        notices.push(format!("left out {} with no title and nothing else to them", count_line(placed.blank, "task")));
    }
    notices.extend(found.odd.iter().map(|(odd, count)| odd.words(*count)));
    if created > 0 {
        notices.extend(found.system.leaves_out().map(str::to_owned));
    }
    for notice in notices {
        done = done.note(notice);
    }
    done
}

/// `text`, short enough to be said in a question.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 40 { line } else { format!("{}…", line.chars().take(39).collect::<String>().trim_end()) }
}

/// What `asks` puts to the person of the file `called`.
fn question(called: &str, asks: &Asks) -> ImportQuestion {
    let named = |columns: &mut dyn Iterator<Item = (&String, &String)>| columns.map(|(name, example)| format!("{name} (such as {})", short(example))).collect::<Vec<_>>().join(", ");
    let choice = |id: String, title: String| Choice { id, title, ..Choice::default() };
    let (title, unsaid, choices) = match asks {
        Asks::Title(columns) => (
            format!("Which column of {called} says what each task is?"),
            format!("{called} has no column Lumenna knows for a task's title: it has {}", named(&mut columns.iter().map(|(name, example)| (name, example)))),
            columns.iter().map(|(name, example)| Choice { detail: Some(format!("such as {}", short(example))), ..choice(format!("{name}={}", Field::Title.word()), name.clone()) }).collect(),
        ),
        Asks::Column { name, example, fields, rest } => {
            let mut choices: Vec<Choice> = fields.iter().map(|field| choice(format!("{name}={}", field.word()), field_title(*field, name))).collect();
            if !rest.is_empty() {
                choices.push(choice(format!("{THE_REST}={}", Field::Own.word()), "This and the columns after it, each as a field of its own".to_owned()));
                choices.push(choice(format!("{THE_REST}={}", Field::Leave.word()), "Leave out this and the columns after it".to_owned()));
            }
            (
                format!("What is the column {name}, such as {}?", short(example)),
                format!("{called} has columns Lumenna does not know: {}", named(&mut std::iter::once((name, example)).chain(rest.iter().map(|(name, example)| (name, example))))),
                choices,
            )
        }
        Asks::Order { example, day_first, month_first } => (
            format!("Which day is {example}?"),
            format!("the dates in {called}, such as {example}, could have the day or the month first"),
            vec![choice(DAY_FIRST.to_owned(), long_date(*day_first)), choice(MONTH_FIRST.to_owned(), long_date(*month_first))],
        ),
    };
    ImportQuestion { title, choices: Choices { announcement: count_line(choices.len(), "choice"), notices: Vec::new(), choices }, unsaid }
}

/// What `field` is called where the column `name` is to be one.
fn field_title(field: Field, name: &str) -> String {
    match field {
        Field::Title => "The task's title",
        Field::Notes => "Notes",
        Field::Project => "Project",
        Field::Folder => "The project its project is inside",
        Field::Section => "Section",
        Field::Labels => "Labels",
        Field::Priority => "Priority",
        Field::Flagged => "Whether it is flagged",
        Field::Start => "Start date",
        Field::Due => "Due date",
        Field::Time => "The time it is due",
        Field::Deadline => "Deadline",
        Field::Repeat => "How it repeats",
        Field::Length => "How long it takes, in minutes",
        Field::Hours => "How long it takes, in hours",
        Field::Status => "Whether it is done",
        Field::Completed => "When it was done",
        Field::Created => "When it was made",
        Field::Parent => "The task it is under",
        Field::Id => "Its identifier",
        Field::Own => return format!("A field of its own, called {name}"),
        Field::Leave => "Leave it out",
    }
    .to_owned()
}
