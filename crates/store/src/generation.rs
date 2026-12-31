//! Generations: the store's history begun again, without what a real erasure removed.
//!
//! An Automerge document keeps every change it was ever given, so a record purged from the
//! current state is still in its history, in every replica and every backup. The only way to
//! erase it for good is to write a new history: every document begun again from its genesis,
//! holding the current state as one change, with the erased records left out. That is a
//! **generation**: a UUIDv7, newest wins, under which every document syncs as `core@<id>`
//! (`SyncName`). An older build reads no such name, so it can never send the old history back
//! into the new one, and the sync session's protocol says the same to one that would mix them.
//!
//! A device that meets a newer generation **adopts** it: it syncs the newer documents into
//! documents held aside, then writes into them, field by field, whatever it changed that the
//! rebuild never saw (`Doc::fold`, against each document as it stood with only the changes the
//! rebuild had), and replaces its own. Nothing erased comes back that way: each
//! generation names everything erased so far (`erased`, at core's root), and a record named
//! there, or one belonging to a task named there, is never written into a generation.
//!
//! Two devices erasing at once make two generations from one. The newer is adopted by both;
//! a device whose own erasure the newer one lacks erases again on top of it, so the result
//! holds both.
//!
//! Each generation's documents say at their root which generation they are (`generation`),
//! what they were rebuilt from (`rebuilt_from`: the generation before, its heads, and every
//! change it had, `crate::seen`), and in core what has been erased and how often each task's
//! date was put off, which the history the tally reads from no longer holds (`postponed`).

use std::collections::{BTreeMap, BTreeSet};

use automerge::ChangeHash;

use crate::doc::{Doc, DocId, Documents, Raw};
use crate::error::Result;
use crate::seen::Seen;

/// A new generation, after `after` if there is one: identifiers are time-ordered, and newest
/// wins, so one made on a clock behind another device's must still be the newer. Its time is
/// this clock's or, where that is behind, `after`'s, just past it.
pub(crate) fn mint(after: Option<&str>) -> String {
    let minted = uuid::Uuid::now_v7().to_string();
    let Some(after) = after.filter(|after| minted.as_str() <= *after) else { return minted };
    // The least identifier past it: as a number, one more. What is no identifier is followed by
    // itself and more, as names are ordered.
    uuid::Uuid::parse_str(after)
        .ok()
        .and_then(|number| Some(uuid::Uuid::from_u128(number.as_u128().checked_add(1)?).to_string()))
        .filter(|next| next.as_str() > after)
        .unwrap_or_else(|| format!("{after}0"))
}

/// What every document of a generation says of where it came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RebuiltFrom {
    /// The generation it was rebuilt from: `None` for the first.
    pub generation: Option<String>,
    /// That generation's heads of the same document, when the rebuild had it.
    pub heads: Vec<ChangeHash>,
    /// Every change the rebuild had, of that generation and of those before it: what a device
    /// without all of the heads still shares with it. `None` from a build from before it was said.
    pub seen: Option<Seen>,
}

impl RebuiltFrom {
    fn encode(&self) -> String {
        serde_json::json!({
            "generation": self.generation,
            "heads": self.heads.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "seen": self.seen.as_ref().map(Seen::encode),
        })
        .to_string()
    }

    fn decode(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        Some(Self {
            generation: value.get("generation")?.as_str().map(str::to_owned),
            heads: value.get("heads")?.as_array()?.iter().filter_map(|h| h.as_str()?.parse().ok()).collect(),
            seen: value.get("seen").and_then(|seen| Seen::decode(seen.as_str()?)),
        })
    }

    /// What `doc` says of itself.
    fn of(doc: &Doc) -> Option<Self> {
        Self::decode(&doc.root_text("rebuilt_from")?)
    }
}

/// Every change `doc` has of any generation, held still or not.
fn seen_by(doc: &mut Doc) -> Seen {
    let mut seen = Seen::of(doc);
    if let Some(before) = RebuiltFrom::of(doc).and_then(|rebuilt| rebuilt.seen) {
        seen.join(&before);
    }
    seen
}

/// What a generation has erased, as `<collection>/<key>`.
pub(crate) type Erased = BTreeSet<String>;

/// How often each thing was erased, by the same names.
type Times = BTreeMap<String, usize>;

/// The text of a value read whole, if it is text.
fn raw_text(raw: &Raw) -> Option<String> {
    match raw {
        Raw::Scalar(automerge::ScalarValue::Str(text)) => Some(text.to_string()),
        Raw::Text(text) => Some(text.says.clone()),
        _ => None,
    }
}

/// The generation a set of documents is, as its `core` says; `None` for the first.
pub(crate) fn of(docs: &Documents) -> Option<String> {
    docs.core_ref().root_text("generation")
}

/// What `docs` has erased and not had again since: a calendar followed anew, and what it holds, are
/// known by the names they had before.
pub(crate) fn erased(docs: &Documents) -> Erased {
    let mut erased = named(docs);
    erased.retain(|name| !docs.has(name));
    erased
}

/// Everything `docs` ever erased.
pub(crate) fn named(docs: &Documents) -> Erased {
    times(docs).into_keys().collect()
}

/// How often `docs` erased each thing it ever did: its name is there once for each. One had again and
/// erased a second time is told by that from one that only was erased before it was had again.
fn times(docs: &Documents) -> Times {
    let named = docs.core_ref().root_text("erased").and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok());
    let mut times = BTreeMap::new();
    for name in named.unwrap_or_default() {
        *times.entry(name).or_default() += 1;
    }
    times
}

/// What a history begun again says was erased, beside what the one before it did.
pub(crate) struct More {
    /// How often, by now.
    times: Times,
    /// Those that go. Any other was had again since.
    pub(crate) gone: Erased,
}

impl More {
    pub(crate) fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// `names`, erased from `docs`.
    pub(crate) fn erased(docs: &Documents, names: &Erased) -> Self {
        let times = times(docs);
        let more = |name: &String| times.get(name).map_or(1, |times| times + usize::from(docs.has(name)));
        Self { times: names.iter().map(|name| (name.clone(), more(name))).collect(), gone: names.clone() }
    }

    /// What `mine` has erased that `newer` has not, or not as often. That is said of what is gone from both,
    /// or here in both, too: a third device tells by it whether what it has, or lacks, is from before.
    pub(crate) fn lacking(newer: &Documents, mine: &Documents) -> Self {
        let theirs = times(newer);
        let mut times = times(mine);
        times.retain(|name, times| theirs.get(name) < Some(times));
        let gone = times.keys().filter(|name| !mine.has(name)).cloned().collect();
        Self { times, gone }
    }
}

/// How often each task's date was put off before this generation began, by task.
pub(crate) fn postponed_before(docs: &Documents) -> BTreeMap<String, u32> {
    docs.core_ref().root_text("postponed").and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Whether the reminder `raw` is of a task or a block `erased` names.
fn of_something_in(erased: &Erased, raw: &Raw) -> bool {
    let collection = match raw.text_at("target_kind") {
        Some("task") => "tasks",
        Some("block") => "series",
        _ => return false,
    };
    raw.text_at("target_id").is_some_and(|id| erased.contains(&format!("{collection}/{id}")))
}

/// What goes with what was erased, worked out once from the documents: the tasks erased, and
/// the reminders that go with them or were erased themselves, whose acknowledgements go too.
pub(crate) struct Gone<'a> {
    pub(crate) erased: &'a Erased,
    tasks: BTreeSet<String>,
    reminders: BTreeSet<String>,
    /// Acknowledgements, by `<reminder>@<date>`, that say they were for something erased.
    acks: BTreeSet<String>,
}

impl<'a> Gone<'a> {
    /// What goes from `docs` with `erased`: every reminder of an erased task, and every
    /// acknowledgement of one or of something erased. An acknowledgement says what it was for
    /// (`target`), so one of a default reminder is found whatever the default reminders are now;
    /// one from a build before that is found by the defaults' keys as they are set now
    /// (`remind::default_key`).
    pub(crate) fn of(erased: &'a Erased, docs: &Documents) -> Self {
        let tasks: BTreeSet<String> = erased.iter().filter_map(|key| key.strip_prefix("tasks/")).map(str::to_owned).collect();
        let mut reminders: BTreeSet<String> =
            erased.iter().filter_map(|key| key.strip_prefix("reminders/")).map(str::to_owned).collect();
        let core = docs.core_ref();
        for (key, raw) in core.entries("reminders").unwrap_or_default() {
            if of_something_in(erased, &raw) {
                reminders.insert(key);
            }
        }
        let mut by_ack: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
        for (key, raw) in core.entries("acks").unwrap_or_default() {
            let Some((record, field)) = key.split_once('/') else { continue };
            let text = || raw_text(&raw);
            let entry = by_ack.entry(record.to_owned()).or_default();
            match field {
                "target_kind" => entry.0 = text(),
                "target_id" => entry.1 = text(),
                _ => {}
            }
        }
        let acks = by_ack
            .into_iter()
            .filter(|(_, target)| match target {
                (Some(kind), Some(id)) if kind == "task" => tasks.contains(id),
                (Some(kind), Some(id)) if kind == "block" => erased.contains(&format!("series/{id}")),
                _ => false,
            })
            .map(|(record, _)| record)
            .collect();
        let defaults = core.settings().default_task_reminders;
        for task in &tasks {
            let Ok(task) = task.parse() else { continue };
            let target = lumenna_core::model::ReminderTarget::Task(task);
            reminders.extend(defaults.iter().map(|trigger| lumenna_core::remind::default_key(&target, trigger).to_string()));
        }
        Self { erased, tasks, reminders, acks }
    }

    /// Whether `reminder`, from outside the store, may come in: not erased, nor one of something
    /// erased.
    pub(crate) fn keeps_reminder(&self, reminder: &lumenna_core::model::Reminder) -> bool {
        use lumenna_core::model::ReminderTarget;
        let of = match reminder.target {
            ReminderTarget::Task(task) => self.erased.contains(&format!("tasks/{task}")),
            ReminderTarget::Block(series) => self.erased.contains(&format!("series/{series}")),
            ReminderTarget::Day => false,
        };
        !of && !self.reminders.contains(&reminder.id.to_string())
    }

    /// Whether a record goes into a generation that has erased what this names: not one named
    /// there, nor a completion, sitting or reminder of a task named there, nor a day or a reminder
    /// of a block named there, nor an acknowledgement of a reminder that went.
    pub(crate) fn keeps(&self, collection: &str, key: &str, raw: &Raw) -> bool {
        // An inline record's fields are keys of their own, `<record>/<field>`.
        let record = key.split_once('/').map_or(key, |(record, _)| record);
        if self.erased.contains(&format!("{collection}/{record}")) {
            return false;
        }
        match collection {
            "completions" | "assignments" => raw.text_at("task_id").is_none_or(|task| !self.tasks.contains(task)),
            "reminders" => !self.reminders.contains(record) && !of_something_in(self.erased, raw),
            // Keyed `<series>@<date>`.
            "exceptions" => !record.split_once('@').is_some_and(|(series, _)| self.erased.contains(&format!("series/{series}"))),
            // Keyed `<reminder>@<date>`.
            "acks" => {
                !self.acks.contains(record)
                    && !record.split_once('@').is_some_and(|(reminder, _)| self.reminders.contains(reminder))
            }
            _ => true,
        }
    }
}

/// Every loaded document of `docs`, begun again as generation `generation` holding what each
/// holds now, less what `more` says went and everything erased before: the documents a real erasure leaves.
/// `postponed` is the tally the old history held. `heads` are what each document is said to have
/// been rebuilt from, when `docs` holds more than any other device could.
pub(crate) fn rebuild(
    docs: &mut Documents,
    generation: &str,
    more: &More,
    postponed: &BTreeMap<String, u32>,
    heads: Option<&BTreeMap<DocId, Vec<ChangeHash>>>,
) -> Result<Documents> {
    let from = of(docs);
    let erased: Erased = erased(docs).into_iter().chain(more.gone.iter().cloned()).collect();
    let mut times = times(docs);
    times.extend(more.times.iter().map(|(name, times)| (name.clone(), *times)));
    let named: Vec<&String> = times.iter().flat_map(|(name, times)| std::iter::repeat_n(name, *times)).collect();
    let gone = Gone::of(&erased, docs);
    let keep = |collection: &str, key: &str, raw: &Raw| gone.keeps(collection, key, raw);
    let mut fresh = Documents::new();
    for doc in docs.iter_mut() {
        let id = doc.id();
        let heads = heads.map_or_else(|| doc.heads(), |heads| heads.get(&id).cloned().unwrap_or_default());
        let rebuilt_from = RebuiltFrom { generation: from.clone(), heads, seen: Some(seen_by(doc)) };
        let target = fresh.get_mut(id);
        target.ensure_schema()?;
        // Changes every device makes alike, a newer build's schema among them, are carried as
        // they are: made again here, under this device's actor, they would be made twice.
        target.load_incremental(&doc.genesis_changes())?;
        doc.copy_into(target, &keep)?;
        target.set_root_text("generation", generation)?;
        target.set_root_text("rebuilt_from", &rebuilt_from.encode())?;
        if id == DocId::Core {
            target.set_root_text("erased", &serde_json::to_string(&named).unwrap_or_default())?;
            target.set_root_text("postponed", &serde_json::to_string(postponed).unwrap_or_default())?;
        }
    }
    Ok(fresh)
}

/// Writes into `newer`, a newer generation synced from a peer, what `mine` changed that the
/// rebuild never saw, leaving out everything `newer` has erased.
///
/// Each document's base is where the two histories part: what this device holds of the changes
/// the rebuild had. Where this device's own rebuild is none of those, two devices erased apart,
/// and it is where this device's generation began (`began`): what was made before then is gone
/// from its history, though the newer may never have had it (`Doc::fold`'s `apart`). A rebuild
/// by a build that does not say what it had names its heads alone, of which this device may lack
/// some. A document the rebuild never had is all this device's.
pub(crate) fn fold_in(newer: &mut Documents, mine: &mut Documents, began: &BTreeMap<DocId, Vec<ChangeHash>>) -> Result<()> {
    let my_generation = of(mine);
    let generation = of(newer).unwrap_or_default();
    // What this device erased as often, and has had again since, is not what the newer one means.
    let (theirs, ours) = (times(newer), times(mine));
    let (again, erased): (Erased, Erased) =
        erased(newer).into_iter().partition(|name| ours.contains_key(name) && ours.get(name) >= theirs.get(name) && mine.has(name));
    let (gone, again) = (Gone::of(&erased, mine), Gone::of(&again, mine));
    for doc in mine.iter_mut() {
        let id = doc.id();
        let theirs = newer.get_mut(id);
        theirs.ensure_schema()?;
        // As in a rebuild: what every device makes alike goes across as it is.
        theirs.load_incremental(&doc.genesis_changes())?;
        let own = doc.rebuild_change();
        let (base, apart) = match RebuiltFrom::of(theirs) {
            Some(RebuiltFrom { seen: Some(seen), .. }) if own.is_none_or(|own| seen.holds(&own)) => (doc.heads_within(&seen), false),
            Some(rebuilt) if rebuilt.generation == my_generation => (rebuilt.heads, false),
            Some(_) => (began.get(&id).cloned().unwrap_or_default(), true),
            None => (Vec::new(), false),
        };
        let mut base = doc.at(&base)?;
        theirs.fold(&mut base, doc, &gone, &again, &generation, apart)?;
    }
    Ok(())
}
