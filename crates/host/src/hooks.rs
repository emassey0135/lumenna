//! Running this device's hooks: noticing what happened, whoever did it and wherever, and doing what the
//! person set up for it (`lumenna_records::hooks`).
//!
//! **What happened is told by comparing** the store as a hook last saw it with the store as it is. So
//! an app, `lum`, a sync and an import are all alike, and nothing that writes has to say so. What a
//! hook last saw is kept on this device with it, as heads: what happened while nothing ran is seen once
//! something does.
//!
//! **A hook never holds anything up.** It runs after the change, off every thread that draws or answers,
//! and can refuse nothing. **It runs at most once** for one thing: what it saw is written down before it
//! runs, so one that brings the process down is not run again for the same.
//!
//! One process at a time runs them, by a lock of their own (`hooks.lock`): whatever stays running, an
//! app or the daemon, or `lum rpc` while its client is there.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use lumenna_core::hooks::{Awaited, Event, Happened, changes, moments, next};
use lumenna_core::snapshot::Snapshot;
use lumenna_records::assistant::ParameterKind;
use lumenna_records::automation::{self, AutomationGiven};
use lumenna_records::hooks::{Hook, HookAbilities, HookAction, HookApp, HookList, HookPrograms, HookRun, Told, filled, told};
use lumenna_store::Store;
use serde::{Deserialize, Serialize};

use crate::error::{LumennaError, Result};
use crate::types::Change;
use crate::words::duration;
use crate::{HOOK_LOG, Lumenna};

/// Where each hook is kept, and what it last saw, by its identifier.
const HOOK: &str = "hook:";
const SEEN: &str = "hook-seen:";

/// How often what happened is looked for.
const LOOK: Duration = Duration::from_secs(1);

/// How often while there is no hook to look for it for: one added is late by no more, and a braille reader
/// sleeps through more of the day.
const IDLE: Duration = Duration::from_secs(5);

/// How often a process that does not hold the lock asks for it.
const TRY: Duration = Duration::from_secs(5);

/// How long what a hook is doing is waited for as they are stopped.
const LAST: Duration = Duration::from_secs(3);

/// How much of what came of a hook is kept.
const KEPT_RUNS: usize = 10;

/// The most a hook does for what is seen at once: an import of a thousand tasks is not a thousand
/// notifications.
const MOST_AT_ONCE: usize = 50;

/// A hook set off in this many looks within [`LOOPING`] is taken to set itself off, through a program of the
/// person's, and is turned off. The time it takes itself is left out, or a slow one would go on for good.
const MOST_LOOKS: usize = 30;
const LOOPING: Duration = Duration::from_secs(120);

/// How long a program is waited for, and then left to go on by itself.
const PATIENCE: Duration = Duration::from_secs(60);

/// How far back the clock's events are looked for after nothing ran for a time.
const LOOK_BACK: SignedDuration = SignedDuration::from_hours(24);

/// What only the platform can do for a hook. Each says why it could not, or nothing.
pub trait Hands: Send + Sync {
    /// What hooks can do here.
    fn abilities(&self) -> HookAbilities;
    /// The apps a message can be sent to.
    fn apps(&self) -> Vec<HookApp> {
        Vec::new()
    }
    /// A hook was added or changed: what is next to be looked for may be sooner, for a platform that wakes the
    /// app for it (`look_once_for_hooks`).
    fn changed(&self) {}
    /// Shows a notification that says `text`.
    fn notify(&self, text: &str) -> Option<String>;
    /// Runs the script `line` names, of those the person put where a sandboxed app may run them, with
    /// `input` on its standard input.
    fn script(&self, line: Vec<String>, input: String) -> Option<String> {
        let _ = (line, input);
        Some(NOT_HERE.to_owned())
    }
    /// Runs a shortcut by its name, with `input`.
    fn shortcut(&self, name: String, input: String) -> Option<String> {
        let _ = (name, input);
        Some(NOT_HERE.to_owned())
    }
    /// Sends `message` to the app `package`, with what is told as named texts.
    fn message(&self, package: String, message: String, told: Vec<(String, String)>) -> Option<String> {
        let _ = (package, message, told);
        Some(NOT_HERE.to_owned())
    }
}

const NOT_HERE: &str = "this device cannot do that";

/// The right to run this device's hooks, held by one process at a time.
pub struct HookLock {
    _file: std::fs::File,
}

/// What a hook last saw: where the store stood, of which generation, and until when the clock's events were
/// looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    generation: String,
    standing: String,
    until: Timestamp,
}

/// The store as it was last looked at, for the next look to compare with.
struct Held {
    seen: Seen,
    snapshot: Arc<Snapshot>,
}

/// What happened between two readings of the store, and the hooks that led to it, the first first.
struct Passed {
    before: Arc<Snapshot>,
    after: Arc<Snapshot>,
    happened: Vec<Happened>,
    chain: Vec<String>,
    /// Which hooks it is news to: all but where one saw further than another.
    news_to: Option<BTreeSet<String>>,
}

/// What a run of looks remembers between them.
#[derive(Default)]
pub struct Looks {
    held: Option<Held>,
    /// When the clock next has something, and what for and in which zone that was worked out.
    due: Option<(BTreeSet<Awaited>, TimeZone, Option<Timestamp>)>,
}

/// When each hook was lately set off, a look at a time, and how long what it did then took.
pub(crate) type Lately = Arc<Mutex<std::collections::BTreeMap<String, Vec<(Instant, Duration)>>>>;

/// Whether a hook set off now, for `took`, was in so many of the last looks that it is taken to set itself off.
fn is_looping(lately: &mut Vec<(Instant, Duration)>, now: Instant, took: Duration) -> bool {
    lately.push((now, took));
    // Each is as long ago as the hook did nothing since.
    let mut busy = Duration::ZERO;
    let mut kept = Vec::new();
    for (then, took) in lately.drain(..).rev() {
        if now.duration_since(then).saturating_sub(busy) >= LOOPING {
            break;
        }
        busy += took;
        kept.push((then, took));
    }
    kept.reverse();
    *lately = kept;
    let looping = lately.len() >= MOST_LOOKS;
    if looping {
        lately.clear();
    }
    looping
}

impl Looks {
    /// Whether the clock is known to have nothing yet, for a store that stands as it did.
    fn nothing_due(&self, awaited: &BTreeSet<Awaited>, now: &ZonedDateTime) -> bool {
        self.due.as_ref().is_some_and(|(was, zone, due)| was == awaited && zone == now.time_zone() && due.is_none_or(|due| due > now.timestamp()))
    }

    /// Goes on from `held`, and says when the clock next has something.
    fn go_on(&mut self, held: Held, awaited: BTreeSet<Awaited>, now: &ZonedDateTime) -> Option<Timestamp> {
        let stood = self.held.as_ref().is_some_and(|was| was.seen.standing == held.seen.standing);
        if !stood || !self.nothing_due(&awaited, now) {
            let at = next(&held.snapshot, &awaited, now.timestamp(), now.time_zone());
            self.due = Some((awaited, now.time_zone().clone(), at));
        }
        self.held = Some(held);
        self.due.as_ref().and_then(|(.., at)| *at)
    }
}

/// A store read for hooks: repaired, and with what is hidden still in it, since hiding a calendar deletes
/// nothing.
fn read(store: &mut Store) -> Result<Arc<Snapshot>> {
    store.load_all_years()?;
    let (mut snapshot, _) = store.snapshot();
    snapshot.repair();
    Ok(Arc::new(snapshot))
}

fn standing(store: &mut Store, until: Timestamp) -> Result<Seen> {
    store.load_all_years()?;
    Ok(Seen { generation: store.generation().unwrap_or_default().to_owned(), standing: store.standing(), until })
}

fn hooks_in(store: &Store) -> Result<Vec<Hook>> {
    // One a newer build wrote stays as it is, and does nothing here.
    Ok(store.local_values(HOOK)?.into_iter().filter_map(|(_, value)| serde_json::from_slice(&value).ok()).collect())
}

fn seen_by(store: &Store, id: &str) -> Result<Option<Seen>> {
    Ok(store.local_value(&format!("{SEEN}{id}"))?.and_then(|value| serde_json::from_slice(&value).ok()))
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|error| LumennaError::new(error.to_string()))
}

fn log_of(store: &Store, id: &str) -> Result<Vec<HookRun>> {
    Ok(store.local_value(&format!("{HOOK_LOG}{id}"))?.and_then(|value| serde_json::from_slice(&value).ok()).unwrap_or_default())
}

impl Lumenna {
    /// Says what does for hooks what only the platform can: with it, hooks are listed here.
    pub fn run_hooks_with(&self, hands: Arc<dyn Hands>) {
        *self.hands.lock().unwrap_or_else(PoisonError::into_inner) = Some(hands);
    }

    pub(crate) fn hands(&self) -> Option<Arc<dyn Hands>> {
        self.hands.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Takes the right to run this device's hooks, or `None` while another process holds it.
    ///
    /// # Errors
    ///
    /// If the lock file cannot be opened.
    pub fn take_hooks(&self) -> Result<Option<HookLock>> {
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.directory.join("hooks.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(HookLock { _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// This device's hooks, with what came of each lately.
    ///
    /// # Errors
    ///
    /// If none run on this device, or the store cannot be read.
    pub fn hooks(&self) -> Result<HookList> {
        let hands = self.hands().ok_or_else(|| LumennaError::new("no hooks run on this device"))?;
        let found = {
            let store = self.store();
            hooks_in(&store)?.into_iter().map(|hook| log_of(&store, &hook.id).map(|runs| (hook, runs))).collect::<Result<Vec<_>>>()?
        };
        Ok(lumenna_records::hooks::hooks(found, hands.abilities(), hands.apps()))
    }

    /// Keeps `hook`: a new one, with no identifier, or one changed. It waits for what happens from here on.
    ///
    /// # Errors
    ///
    /// If it cannot be done here, names what is not there, or cannot be written.
    pub fn save_hook(&self, mut hook: Hook) -> Result<Change> {
        let hands = self.hands().ok_or_else(|| LumennaError::new("no hooks run on this device"))?;
        if !hook.action.can(hands.abilities()) {
            return Err(LumennaError::new(NOT_HERE));
        }
        if let HookAction::Web { address } = &hook.action {
            crate::accounts::event_address(address)?;
        }
        self.with(|store| {
            store.load_all_years()?;
            let notices = hook.check(&crate::repaired(store))?;
            let new = hook.id.is_empty();
            if new {
                hook.id = uuid();
            } else {
                // Whether it is on is asked apart, and may have been changed since its questions began.
                let kept = store.local_value(&format!("{HOOK}{}", hook.id))?.ok_or_else(gone)?;
                hook.on = serde_json::from_slice::<Hook>(&kept).is_ok_and(|kept| kept.on);
            }
            self.write_hook(store, &hook)?;
            Ok(Change { changed: true, notices, ..Change::unchanged(if new { "Added the hook" } else { "Changed the hook" }) })
        })
    }

    /// Writes `hook`, which has seen all there is by now.
    fn write_hook(&self, store: &mut Store, hook: &Hook) -> Result<()> {
        let seen = standing(store, Timestamp::now())?;
        store.set_local_value(&format!("{SEEN}{}", hook.id), &json(&seen)?)?;
        store.set_local_value(&format!("{HOOK}{}", hook.id), &json(hook)?)?;
        if let Some(hands) = self.hands() {
            hands.changed();
        }
        Ok(())
    }

    fn hook(&self, id: &str) -> Result<Hook> {
        let mut found = hooks_in(&self.store())?;
        found.retain(|hook| !id.is_empty() && hook.id.starts_with(&id.to_lowercase()));
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(gone()),
            _ => Err(LumennaError::new(format!("'{id}' begins the identifiers of several hooks"))),
        }
    }

    /// Turns a hook on or off. One turned on waits for what happens from then on.
    ///
    /// # Errors
    ///
    /// If there is no such hook, or it cannot be written.
    pub fn turn_hook(&self, id: &str, on: bool) -> Result<Change> {
        let hook = Hook { on, ..self.hook(id)? };
        self.with(|store| self.write_hook(store, &hook))?;
        Ok(Change { changed: true, ..Change::unchanged(if on { "The hook is on" } else { "The hook is off" }) })
    }

    /// Deletes a hook, and what came of it.
    ///
    /// # Errors
    ///
    /// If there is no such hook, or it cannot be written.
    pub fn delete_hook(&self, id: &str) -> Result<Change> {
        let id = self.hook(id)?.id;
        let mut store = self.store();
        for kept in [HOOK, SEEN, HOOK_LOG] {
            store.remove_local_value(&format!("{kept}{id}"))?;
        }
        Ok(Change { changed: true, ..Change::unchanged("Deleted the hook") })
    }

    /// Does what a hook does now, for something it could have waited for, on or off. It takes as long as
    /// what it does.
    ///
    /// # Errors
    ///
    /// If there is no such hook, nothing it could have waited for, or it could not be done: why.
    pub fn try_hook(&self, id: &str) -> Result<Change> {
        let hook = self.hook(id)?;
        let now = ZonedDateTime::now();
        let snapshot = self.with(read)?;
        let happened = hook.example(&snapshot, &now).ok_or_else(|| LumennaError::new("there is nothing here yet that it takes"))?;
        let said = self.run(&hook, &happened, (&snapshot, &snapshot), &now)?;
        Ok(Change { changed: true, ..Change::unchanged(said) })
    }

    /// Does what `hook` does for `happened`, and says what that was.
    fn run(&self, hook: &Hook, happened: &Happened, (before, after): (&Snapshot, &Snapshot), now: &ZonedDateTime) -> Result<String> {
        let hands = self.hands().ok_or_else(|| LumennaError::new(NOT_HERE))?;
        let here = hands.abilities();
        if !hook.action.can(here) {
            return Err(LumennaError::new(NOT_HERE));
        }
        let (told, facts) = told(&hook.id, happened, before, after, now);
        let fill = |text: &str| filled(text, &facts);
        let done = |failed: Option<String>, said: String| failed.map_or(Ok(said), |why| Err(LumennaError::new(why)));
        let input = || serde_json::to_string(&told).map_err(|error| LumennaError::new(error.to_string()));
        match &hook.action {
            HookAction::Operation { id, given } => {
                let parameters = automation::operation(id)?.parameters;
                let of = |one: &AutomationGiven| {
                    let text = fill(&one.text);
                    // Every day of a block, where that is what is asked for.
                    let whole = parameters.iter().any(|p| p.name == one.name && p.kind == ParameterKind::Series);
                    let text = if whole { text.split('@').next().unwrap_or_default().to_owned() } else { text };
                    AutomationGiven { name: one.name.clone(), text }
                };
                let done = self.automate(id, given.iter().map(of).collect())?;
                Ok(done.announcement)
            }
            HookAction::Notify { text } => {
                let text = fill(text);
                done(hands.notify(&text), format!("Showed “{text}”"))
            }
            HookAction::Web { address } => {
                let host = crate::sync::runtime()?.block_on(crate::accounts::post_event(address, input()?))?;
                Ok(format!("Sent it to {host}"))
            }
            HookAction::Program { line } => {
                let ran = format!("Ran {}", line.first().map(String::as_str).unwrap_or_default());
                if here.programs == HookPrograms::Scripts {
                    return done(hands.script(line.clone(), input()?), ran);
                }
                run_program(line, &self.environment(&told, &facts), input()?).map(|end| match end {
                    Ended::Well => ran,
                    Ended::StillRunning => format!("{ran}, which was still running after {}", duration(1)),
                })
            }
            HookAction::Shortcut { name } => {
                let ran = format!("Ran the shortcut “{name}”");
                // A sandboxed app asks the system for one; any other has Apple's own command.
                if here.programs == HookPrograms::Any {
                    let line = ["/usr/bin/shortcuts", "run", name.as_str(), "--input-path", "-"].map(str::to_owned);
                    return run_program(&line, &[], input()?).map(|_| ran);
                }
                done(hands.shortcut(name.clone(), input()?), ran)
            }
            HookAction::App { package, name, message } => {
                let mut extras: Vec<(String, String)> = facts.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
                extras.push(("event".to_owned(), told.event.clone()));
                extras.push(("json".to_owned(), input()?));
                done(hands.message(package.clone(), message.clone(), extras), format!("Told {name}"))
            }
        }
    }

    /// What a program finds in its environment: what happened by name, and which store it was in.
    fn environment(&self, told: &Told, facts: &[(&'static str, String)]) -> Vec<(String, String)> {
        let facts = facts.iter().map(|(name, value)| (format!("LUMENNA_{}", name.to_uppercase()), value.clone()));
        let rest = [("LUMENNA_EVENT", told.event.clone()), ("LUMENNA_HOOK", told.hook.clone()), ("LUMENNA_PROFILE", self.directory())];
        facts.chain(rest.map(|(name, value)| (name.to_owned(), value))).collect()
    }

    /// Looks for what happened since each hook last looked, does what they do for it, and says when the
    /// clock next has something for one. `lock` is the right to.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written. That a hook could not do its thing is kept with it, and is
    /// no error.
    pub fn look_for_hooks(&self, lock: &HookLock, looks: &mut Looks, now: &ZonedDateTime) -> Result<Option<Timestamp>> {
        let _held = lock;
        let hooks: Vec<Hook> = hooks_in(&self.store())?.into_iter().filter(|hook| hook.on).collect();
        if hooks.is_empty() {
            *looks = Looks::default();
            return Ok(None);
        }
        let awaited: BTreeSet<Awaited> = hooks.iter().filter_map(Hook::awaits).collect();
        let (mut waiting, mut held, clock_went_back) = self.what_passed(&hooks, looks, &awaited, now)?;
        // Before anything runs: what is run for once is not run for again, whatever comes of it.
        if !waiting.is_empty() || clock_went_back || looks.held.as_ref().is_none_or(|was| was.seen.standing != held.seen.standing) {
            self.saw(&hooks, &held.seen)?;
        }
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        let mut took: std::collections::BTreeMap<&str, Duration> = std::collections::BTreeMap::new();
        let mut at = 0;
        while at < waiting.len() {
            // What a hook here changes joins the end, with it in its chain.
            let (before, after, chain) = (Arc::clone(&waiting[at].before), Arc::clone(&waiting[at].after), waiting[at].chain.clone());
            for happened in std::mem::take(&mut waiting[at].happened) {
                for hook in &hooks {
                    if waiting[at].news_to.as_ref().is_some_and(|ids| !ids.contains(&hook.id)) {
                        continue;
                    }
                    match hook.takes(&happened, &before, &after, now) {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(why) => {
                            self.log(hook, false, why.message())?;
                            continue;
                        }
                    }
                    if chain.contains(&hook.id) {
                        self.log(hook, false, "it had set itself off, and was stopped there")?;
                        continue;
                    }
                    let late = now.timestamp().duration_since(happened.at);
                    // By whole minutes: a look is always a moment after what it finds.
                    if happened.event.is_of_the_clock() && late.as_mins() > i64::from(hook.late_mins) {
                        let mins = u32::try_from(late.as_mins()).unwrap_or(u32::MAX);
                        self.log(hook, false, &format!("it was {} late", duration(mins)))?;
                        continue;
                    }
                    let count = counts.entry(&hook.id).or_default();
                    *count += 1;
                    if *count > MOST_AT_ONCE {
                        continue;
                    }
                    // Turned off, changed or deleted while another ran, it does nothing more as it was.
                    if !self.stands(hook)? {
                        continue;
                    }
                    let begun = Instant::now();
                    let ran = self.run(hook, &happened, (&before, &after), now);
                    *took.entry(&hook.id).or_default() += begun.elapsed();
                    match ran {
                        Ok(said) => self.log(hook, true, &said)?,
                        Err(why) => self.log(hook, false, why.message())?,
                    }
                    if matches!(hook.action, HookAction::Operation { .. }) {
                        let mut led = chain.clone();
                        led.push(hook.id.clone());
                        if let Some(passed) = self.since(&mut held, led)? {
                            // Before what it leads to is run, as what was seen first was.
                            self.saw(&hooks, &held.seen)?;
                            waiting.push(passed);
                        }
                    }
                }
            }
            at += 1;
        }
        for hook in &hooks {
            let Some(count) = counts.get(hook.id.as_str()) else { continue };
            if *count > MOST_AT_ONCE {
                self.log(hook, false, &format!("there were {} more at once", count - MOST_AT_ONCE))?;
            }
            // A notification changes nothing, so it cannot set itself off however often it is shown.
            if matches!(hook.action, HookAction::Notify { .. }) {
                continue;
            }
            let looping = {
                let mut lately = self.lately.lock().unwrap_or_else(PoisonError::into_inner);
                is_looping(lately.entry(hook.id.clone()).or_default(), Instant::now(), took.get(hook.id.as_str()).copied().unwrap_or_default())
            };
            if looping {
                self.stop_looping(hook)?;
            }
        }
        Ok(looks.go_on(held, awaited, now))
    }

    /// What passed since each hook last looked, the store as it is now, and whether one last looked at a
    /// time that is still to come, the clock having been put right since.
    fn what_passed(&self, hooks: &[Hook], looks: &mut Looks, awaited: &BTreeSet<Awaited>, now: &ZonedDateTime) -> Result<(Vec<Passed>, Held, bool)> {
        let at = now.timestamp();
        self.with(|store| {
            let seen = standing(store, at)?;
            let snapshot = match &looks.held {
                Some(held) if held.seen.standing == seen.standing && held.seen.generation == seen.generation => Arc::clone(&held.snapshot),
                _ => read(store)?,
            };
            // Hooks that saw as much go together: all of them, but for one just added.
            let mut together: Vec<(Seen, BTreeSet<String>)> = Vec::new();
            let mut went_back = false;
            for hook in hooks {
                let saw = seen_by(store, &hook.id)?.unwrap_or_else(|| seen.clone());
                went_back |= saw.until > at;
                let saw = Seen { until: saw.until.min(at), ..saw };
                // Looked since, with nothing to write down.
                let saw = match &looks.held {
                    Some(held) if held.seen.standing == saw.standing && held.seen.generation == saw.generation && held.seen.until > saw.until => held.seen.clone(),
                    _ => saw,
                };
                match together.iter_mut().find(|(one, _)| *one == saw) {
                    Some((_, ids)) => ids.insert(hook.id.clone()),
                    None => {
                        together.push((saw, BTreeSet::from([hook.id.clone()])));
                        true
                    }
                };
            }
            let mut passed = Vec::new();
            for (saw, ids) in together {
                let before = if saw.generation != seen.generation {
                    // Its history began again without what was erased: there is nothing to compare with.
                    Arc::clone(&snapshot)
                } else if saw.standing == seen.standing {
                    Arc::clone(&snapshot)
                } else if let Some(held) = looks.held.as_ref().filter(|held| held.seen.standing == saw.standing) {
                    Arc::clone(&held.snapshot)
                } else {
                    store.snapshot_at(&saw.standing)?.map_or_else(|| Arc::clone(&snapshot), |mut before| {
                        before.repair();
                        Arc::new(before)
                    })
                };
                let mut happened = if Arc::ptr_eq(&before, &snapshot) { Vec::new() } else { changes(&before, &snapshot, at) };
                // The clock's, but where it is known to have nothing yet.
                if saw.standing != seen.standing || !looks.nothing_due(awaited, now) {
                    let from = saw.until.max(at.checked_sub(LOOK_BACK).unwrap_or(saw.until));
                    happened.extend(moments(&snapshot, awaited, from, at, now.time_zone()));
                }
                if !happened.is_empty() {
                    passed.push(Passed { before, after: Arc::clone(&snapshot), happened, chain: Vec::new(), news_to: Some(ids) });
                }
            }
            Ok((passed, Held { seen, snapshot }, went_back))
        })
    }

    /// Everything that happened since `looks` was last used here, for a client that runs hooks of its own in
    /// its own process (Emacs): nothing the first time. A block is told of as upcoming `ahead_mins` before
    /// it. What the clock had longer ago than a hook waits for by itself is left out.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn what_happened(&self, looks: &mut Looks, ahead_mins: u32, now: &ZonedDateTime) -> Result<Vec<Told>> {
        let at = now.timestamp();
        let ahead = |event| if event == Event::BlockUpcoming { ahead_mins } else { 0 };
        let awaited: BTreeSet<Awaited> = Event::ALL.into_iter().filter(|event| event.is_of_the_clock()).map(|event| (event, ahead(event))).collect();
        let held = self.with(|store| {
            let seen = standing(store, at)?;
            let snapshot = match &looks.held {
                Some(held) if held.seen.standing == seen.standing => Arc::clone(&held.snapshot),
                _ => read(store)?,
            };
            Ok(Held { seen, snapshot })
        })?;
        let mut found = Vec::new();
        if let Some(was) = looks.held.as_ref().filter(|was| was.seen.generation == held.seen.generation) {
            let stood = was.seen.standing == held.seen.standing;
            let mut happened = if stood { Vec::new() } else { changes(&was.snapshot, &held.snapshot, at) };
            if !stood || !looks.nothing_due(&awaited, now) {
                let late = SignedDuration::from_mins(i64::from(lumenna_records::hooks::LATE_MINS));
                let from = was.seen.until.max(at.checked_sub(late).unwrap_or(was.seen.until));
                happened.extend(moments(&held.snapshot, &awaited, from, at, now.time_zone()));
            }
            found.extend(happened.iter().map(|one| told("", one, &was.snapshot, &held.snapshot, now).0));
        }
        looks.go_on(held, awaited, now);
        Ok(found)
    }

    /// What a hook just done changed, `chain` the hooks that led to it; `held` moves on to it. What somebody
    /// else changed in the same moment is taken for it, and only means the same hook is not run for that.
    fn since(&self, held: &mut Held, chain: Vec<String>) -> Result<Option<Passed>> {
        self.with(|store| {
            let seen = standing(store, held.seen.until)?;
            if seen == held.seen {
                return Ok(None);
            }
            let after = read(store)?;
            let before = std::mem::replace(&mut held.snapshot, Arc::clone(&after));
            let same = seen.generation == held.seen.generation;
            held.seen = seen;
            let happened = if same { changes(&before, &after, Timestamp::now()) } else { Vec::new() };
            Ok(Some(Passed { before, after, happened, chain, news_to: None }))
        })
    }

    fn saw(&self, hooks: &[Hook], seen: &Seen) -> Result<()> {
        let mut store = self.store();
        let kept = json(seen)?;
        for hook in hooks {
            // One deleted meanwhile stays so.
            if store.local_value(&format!("{HOOK}{}", hook.id))?.is_some() {
                store.set_local_value(&format!("{SEEN}{}", hook.id), &kept)?;
            }
        }
        Ok(())
    }

    /// Whether `hook` is still on, and as it was read.
    fn stands(&self, hook: &Hook) -> Result<bool> {
        let kept = self.store().local_value(&format!("{HOOK}{}", hook.id))?;
        Ok(kept.is_some_and(|kept| serde_json::from_slice::<Hook>(&kept).is_ok_and(|kept| kept == *hook)))
    }

    /// Keeps what came of `hook`, the newest first.
    fn log(&self, hook: &Hook, done: bool, said: &str) -> Result<()> {
        let mut store = self.store();
        if store.local_value(&format!("{HOOK}{}", hook.id))?.is_none() {
            return Ok(());
        }
        let mut runs = log_of(&store, &hook.id)?;
        runs.insert(0, HookRun { at: lumenna_core::time::now().to_string(), done, said: said.to_owned() });
        runs.truncate(KEPT_RUNS);
        Ok(store.set_local_value(&format!("{HOOK_LOG}{}", hook.id), &json(&runs)?)?)
    }

    /// Turns off a hook that goes on setting itself off, and says so.
    fn stop_looping(&self, hook: &Hook) -> Result<()> {
        const SAID: &str = "it ran again and again, as one that sets itself off does, and was turned off";
        {
            let mut store = self.store();
            let key = format!("{HOOK}{}", hook.id);
            // Changed meanwhile, it is another hook, which may be the end of it.
            let off = json(&Hook { on: false, ..hook.clone() })?;
            if !store.replace_local_value(&key, Some(&json(hook)?), &off)? {
                return Ok(());
            }
        }
        self.log(hook, false, SAID)?;
        if let Some(hands) = self.hands() {
            let _ = hands.notify(&format!("Turned off a hook: {SAID}. {}.", hook.line()));
        }
        Ok(())
    }

    /// One look, for a platform that wakes the app rather than let it stay running; it says when the clock
    /// next has something. Where another holds the right to for longer than a moment, it runs them.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn look_once_for_hooks(&self) -> Result<Option<Timestamp>> {
        let asked = Instant::now();
        loop {
            if let Some(lock) = self.take_hooks()? {
                return self.look_for_hooks(&lock, &mut Looks::default(), &ZonedDateTime::now());
            }
            if asked.elapsed() > Duration::from_secs(2) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let awaited: BTreeSet<Awaited> = hooks_in(&self.store())?.iter().filter(|hook| hook.on).filter_map(Hook::awaits).collect();
        if awaited.is_empty() {
            return Ok(None);
        }
        let now = ZonedDateTime::now();
        Ok(next(&*self.with(read)?, &awaited, now.timestamp(), now.time_zone()))
    }

    /// Runs this device's hooks for as long as the service is kept, whenever no other process does.
    #[must_use]
    pub fn start_hooks(&self) -> HookService {
        let going = Arc::new((Mutex::new(true), Condvar::new()));
        let (mine, lumenna) = (Arc::clone(&going), self.beside());
        // With no thread there are no hooks, and nothing else to be done about it.
        let thread = std::thread::Builder::new().name("hooks".to_owned()).spawn(move || {
            let wait = |time| {
                let going = mine.0.lock().unwrap_or_else(PoisonError::into_inner);
                *mine.1.wait_timeout_while(going, time, |going| *going).unwrap_or_else(PoisonError::into_inner).0
            };
            let lock = loop {
                if let Ok(Some(lock)) = lumenna.take_hooks() {
                    break lock;
                }
                if !wait(TRY) {
                    return;
                }
            };
            let mut looks = Looks::default();
            while wait(if looks.held.is_some() { LOOK } else { IDLE }) {
                // Unreadable now, it is looked at again: nothing is lost by it.
                let _ = lumenna.look_for_hooks(&lock, &mut looks, &ZonedDateTime::now());
            }
        });
        HookService { going, thread: Mutex::new(thread.ok()) }
    }
}

/// This device's hooks being run, until it is dropped.
pub struct HookService {
    going: Arc<(Mutex<bool>, Condvar)>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl HookService {
    /// Stops running them, once what one is doing is done, or after a few seconds: a program that goes on
    /// is not waited for by an app that is closing.
    pub fn stop(&self) {
        self.end();
        if let Some(thread) = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let by = std::time::Instant::now() + LAST;
            while !thread.is_finished() && std::time::Instant::now() < by {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn end(&self) {
        *self.going.0.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.going.1.notify_all();
    }
}

impl Drop for HookService {
    // Never waited for here: whoever drops it may be drawing.
    fn drop(&mut self) {
        self.end();
    }
}

fn gone() -> LumennaError {
    LumennaError::new("there is no such hook on this device")
}

fn uuid() -> String {
    // As every other identifier is made, so they are listed in the order they were added.
    lumenna_core::TaskId::new().to_string()
}

/// How a program ended.
enum Ended {
    Well,
    StillRunning,
}

/// Starts `line`, a script of a kind Windows runs through another program among them.
fn command(line: &[String]) -> Command {
    let (program, given) = line.split_first().map_or(("", [].as_slice()), |(program, given)| (program.as_str(), given));
    let script = cfg!(windows) && Path::new(program).extension().is_some_and(|end| end.eq_ignore_ascii_case("ps1"));
    let mut command = if script {
        // PowerShell 7 where it is, else the one Windows has.
        let has = std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|folder| folder.join("pwsh.exe").is_file()));
        let mut command = Command::new(if has { "pwsh.exe" } else { "powershell.exe" });
        command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", program]);
        command
    } else {
        Command::new(program)
    };
    command.args(given);
    #[cfg(target_os = "linux")]
    outside_the_appimage(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window of its own.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Leaves out of `command`'s environment what an AppImage sets for the program inside it, which would have
/// the person's own programs load its libraries' modules: every folder of it (`APPDIR`), in every variable.
#[cfg(target_os = "linux")]
fn outside_the_appimage(command: &mut Command) {
    let Some(inside) = std::env::var("APPDIR").ok().filter(|inside| inside.len() > 1) else { return };
    for (name, value) in std::env::vars_os() {
        let Some(value) = value.to_str().filter(|value| value.contains(&inside)) else { continue };
        let rest: Vec<&str> = value.split(':').filter(|part| !part.starts_with(&inside)).collect();
        if rest.iter().all(|part| part.is_empty()) {
            command.env_remove(name);
        } else {
            command.env(name, rest.join(":"));
        }
    }
}

/// Runs `line` with `input` on its standard input and `environment` beside this process's own, and waits for
/// it, a while.
fn run_program(line: &[String], environment: &[(String, String)], input: String) -> Result<Ended> {
    let program = line.first().cloned().unwrap_or_default();
    let mut child = command(line)
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| LumennaError::new(format!("{program} could not be run: {error}")))?;
    // Each on a thread of its own, as one that reads nothing and one that says a great deal both need.
    if let Some(mut given) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = given.write_all(input.as_bytes());
        });
    }
    let (said, hears) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut why = Vec::new();
        if let Some(mut errors) = child.stderr.take() {
            let _ = errors.by_ref().take(4096).read_to_end(&mut why);
            let _ = std::io::copy(&mut errors, &mut std::io::sink());
        }
        // Waited for however long it takes, so nothing is left of it.
        let _ = said.send((child.wait(), why));
    });
    match hears.recv_timeout(PATIENCE) {
        Err(_) => Ok(Ended::StillRunning),
        Ok((Ok(status), _)) if status.success() => Ok(Ended::Well),
        Ok((Ok(status), why)) => {
            let why = String::from_utf8_lossy(&why);
            let why = why.lines().map(str::trim).rfind(|line| !line.is_empty()).map(|line| format!(": {line}")).unwrap_or_default();
            Err(LumennaError::new(format!("{program} failed ({status}){why}")))
        }
        Ok((Err(error), _)) => Err(LumennaError::new(format!("{program} failed: {error}"))),
    }
}

/// The hands of a process with no app around it on a computer: the daemon, `lum`.
pub struct Computer;

impl Hands for Computer {
    fn abilities(&self) -> HookAbilities {
        HookAbilities { runs: true, programs: HookPrograms::Any, shortcuts: cfg!(target_os = "macos"), apps: false }
    }

    fn notify(&self, text: &str) -> Option<String> {
        notify(text).err().map(|error| error.message().to_owned())
    }
}

/// Shows a notification, by what the system has for any process to.
#[cfg(target_os = "macos")]
fn notify(text: &str) -> Result<()> {
    // Given to the script rather than written in it.
    let script = format!("display notification (item 1 of argv) with title \"{}\"", crate::words::NAME);
    let line = ["/usr/bin/osascript", "-e", "on run argv", "-e", &script, "-e", "end run", "--", text].map(str::to_owned);
    run_program(&line, &[], String::new()).map(|_| ())
}

#[cfg(windows)]
fn notify(text: &str) -> Result<()> {
    // Windows PowerShell, which has these types as PowerShell 7 does not, and an identity to show them as.
    const SCRIPT: &str = "$null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]; \
        $shown = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText01); \
        $null = $shown.GetElementsByTagName('text').Item(0).AppendChild($shown.CreateTextNode($env:LUMENNA_TEXT)); \
        [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($shown))";
    let line = ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", SCRIPT].map(str::to_owned);
    run_program(&line, &[("LUMENNA_TEXT".to_owned(), text.to_owned())], String::new()).map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn notify(text: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::collections::HashMap;
        let shown = crate::sync::runtime()?.block_on(async {
            let bus = zbus::Connection::session().await?;
            let hints: HashMap<&str, zbus::Variant<'_>> = HashMap::new();
            let sent = (crate::words::NAME, 0_u32, "", text, "", Vec::<&str>::new(), hints, -1_i32);
            bus.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &sent).await?;
            zbus::Result::Ok(())
        });
        shown.map_err(|_| LumennaError::new("nothing here shows notifications"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = text;
        Err(LumennaError::new(NOT_HERE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many looks, `every` apart but for the `took` of each, before a hook is taken to set itself off.
    fn looks(every: Duration, took: Duration) -> Option<usize> {
        let (mut lately, mut now) = (Vec::new(), Instant::now());
        (1..200).find(|_| {
            now += took + every;
            is_looping(&mut lately, now, took)
        })
    }

    #[test]
    fn a_hook_that_sets_itself_off_is_found_out_however_long_it_takes() {
        assert_eq!(looks(LOOK, Duration::ZERO), Some(MOST_LOOKS));
        assert_eq!(looks(LOOK, PATIENCE), Some(MOST_LOOKS));
        assert_eq!(looks(Duration::from_secs(5), Duration::ZERO), None, "one the person sets off now and then");
        assert_eq!(looks(Duration::from_secs(5), PATIENCE), None);
    }
}
