//! Templates as a person is told of them: which there are, what making something new from one asks,
//! and what one can be saved over by. What one holds is the store's to read; here it is only what
//! it says of itself (`Template::about`).

use lumenna_core::model::{Template, TemplateKind};
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::actions::{self, Action, ActionKind, Choice, Choices, Question, Subject};
use crate::places::Place;
use crate::words::count_line;

/// What New from Template's last choice is picked by, which goes on to renaming or deleting one:
/// templates have no screen of their own, being few and seldom looked at.
pub const MANAGE: &str = "manage-templates";

/// What there being none says.
pub const EMPTY: &str = "There are no templates yet. Any task, project or block can be saved as one.";

/// What one this build cannot read says of itself, in place of what it makes.
pub const NEWER: &str = "made by a newer version of Lumenna";

/// The templates there are.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Templates {
    /// How many there are, in a sentence.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// How many there are.
    pub count: u32,
    /// Them, by name.
    pub templates: Vec<TemplateView>,
    /// What a client says in place of them when there are none.
    pub empty: String,
}

crate::announced!(Templates);

/// One template.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateView {
    /// Its position, counting from one.
    pub row: u32,
    /// The full identifier.
    pub id: String,
    /// Its name.
    pub name: String,
    /// What it makes: `task`, `project` or `block`; empty where this build cannot read it.
    pub kind: String,
    /// The same in words, or why this build cannot say.
    pub detail: String,
    /// Whether something in it has a day, so making something from it asks the day it begins.
    pub dated: bool,
    /// What can be done to it, in the order offered ([`crate::actions`]).
    pub actions: Vec<Action>,
}

const fn kind_word(template: &Template) -> &'static str {
    match template.about {
        Some(about) => match about.kind {
            TemplateKind::Task => "task",
            TemplateKind::Project => "project",
            TemplateKind::Block => "block",
        },
        None => "",
    }
}

/// Whether making something from `template` asks the day it begins.
#[must_use]
pub fn is_dated(template: &Template) -> bool {
    template.about.is_some_and(|about| about.first_day.is_some())
}

/// The live templates, by name.
#[must_use]
pub fn live(snapshot: &Snapshot) -> Vec<&Template> {
    let mut live: Vec<&Template> = snapshot.templates.values().filter(|t| t.deleted_at.is_none()).collect();
    live.sort_by_cached_key(|t| (t.name.to_lowercase(), t.id));
    live
}

/// Every template, by name.
#[must_use]
pub fn templates(snapshot: &Snapshot) -> Templates {
    let live = live(snapshot);
    Templates {
        announcement: count_line(live.len(), "template"),
        notices: Vec::new(),
        count: u32::try_from(live.len()).unwrap_or(u32::MAX),
        templates: live
            .iter()
            .zip(1..)
            .map(|(template, row)| TemplateView {
                row,
                id: template.id.to_string(),
                name: template.name.clone(),
                kind: kind_word(template).to_owned(),
                detail: detail(template),
                dated: is_dated(template),
                actions: actions::template(template),
            })
            .collect(),
        empty: EMPTY.to_owned(),
    }
}

fn detail(template: &Template) -> String {
    match kind_word(template) {
        "" => NEWER.to_owned(),
        kind => kind.to_owned(),
    }
}

/// Every template to choose among, to rename or delete it.
#[must_use]
pub fn all(snapshot: &Snapshot) -> Choices {
    let choices: Vec<Choice> = live(snapshot).into_iter().map(choice).collect();
    let announcement = if choices.is_empty() { EMPTY.to_owned() } else { count_line(choices.len(), "template") };
    Choices { announcement, notices: Vec::new(), choices }
}

fn choice(template: &Template) -> Choice {
    Choice { id: template.id.to_string(), title: template.name.clone(), detail: Some(detail(template)), ..Choice::default() }
}

/// The templates `action`, New from Template, offers: those that make what its place holds, or
/// every one where none does, and any this build cannot read, which says so.
#[must_use]
pub fn offered(snapshot: &Snapshot, action: &Action) -> Choices {
    let fits = |template: &Template| match (action.other.as_deref(), kind_word(template)) {
        (None, _) | (_, "") => true,
        (Some("block"), kind) => kind == "block",
        (Some(_), kind) => kind != "block",
    };
    let live = live(snapshot);
    if !live.iter().any(|t| fits(t) && t.about.is_some()) {
        return all(snapshot);
    }
    let choices: Vec<Choice> = live.into_iter().filter(|t| fits(t)).map(choice).collect();
    Choices { announcement: count_line(choices.len(), "template"), notices: Vec::new(), choices }
}

/// New from Template over `place`: what it makes goes in the project shown, and a day's screen and
/// the blocks' offer blocks, a list of tasks the rest.
#[must_use]
pub fn new_from(place: Option<&Place>) -> Action {
    let target = match place {
        Some(Place::Project { id, .. }) => id.clone(),
        _ => String::new(),
    };
    let mut action = Action::new(ActionKind::NewFromTemplate, Subject::Template, "New from Template", target);
    action.other = match place {
        Some(Place::Today | Place::Blocks | Place::Calendar { .. }) => Some("block".to_owned()),
        Some(Place::Tasks | Place::Upcoming | Place::Project { .. } | Place::Label { .. } | Place::Filter { .. }) => Some("task".to_owned()),
        _ => None,
    };
    action.question = Question::Pick { title: "New from which template?".to_owned(), length: None, yes: "Add".to_owned() };
    action
}

/// What picking a template to rename or delete asks.
#[must_use]
pub fn manage_question() -> Question {
    Question::Pick { title: "Rename or delete which template?".to_owned(), length: None, yes: "Next".to_owned() }
}

/// What New from Template's last choice is called.
#[must_use]
pub fn manage_title() -> String {
    "Rename or Delete a Template".to_owned()
}

/// Which day something made from the template `name` begins, `day` filled in.
#[must_use]
pub fn day_question(name: &str, day: &str) -> Question {
    let title = format!("When does {name} begin?");
    Question::Text {
        sentence: title.clone(),
        title,
        label: "Day".to_owned(),
        initial: day.to_owned(),
        hint: "The day of the first thing in it. Everything after keeps its distance from that.".to_owned(),
        optional: false,
        yes: "Add".to_owned(),
    }
}

/// `action`, Save as Template, asking whether to replace the template of the name typed.
#[must_use]
pub fn replacing(action: Action, name: &str) -> Action {
    Action {
        question: Question::Confirm {
            title: format!("Replace the template {name}?"),
            message: "There is a template of that name already, and this takes its place.".to_owned(),
            yes: "Replace".to_owned(),
        },
        other: Some(name.to_owned()),
        ..action
    }
}

/// Why a template is not saved under a name in use, for a client that did not ask.
#[must_use]
pub fn name_in_use(name: &str) -> String {
    format!("there is a template called {name} already: say to replace it, or give another name")
}
