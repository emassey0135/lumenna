//! The person's own fields (`lumenna_core::custom`) as records, form lines and questions: what a
//! task, a block or a project holds beside Lumenna's own fields.
//!
//! A change to them is a list of lines, `Client=Acme` each, of only the fields that change; one
//! with nothing after the `=` is taken off. Unlike a line of quick add's, what follows the first
//! `=` is the text whole, spaces and all, since the line holds nothing else.

use lumenna_core::custom::{self, CustomFields, folded};
use lumenna_core::snapshot::Snapshot;
use lumenna_parse::words::{rest_read, rest_written};
use serde::{Deserialize, Serialize};

use crate::actions::{Choice, Question};
use crate::error::{LumennaError, Result};
use crate::fields::FormField;

/// One of a record's own fields.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CustomField {
    /// Its name: "Client".
    pub name: String,
    /// What it says: "Acme".
    pub text: String,
}

/// What the form's line for a field of one's own is keyed by, before its name folded.
const KEY: &str = "field:";

/// The key of the forms' line that adds a field.
pub const ANOTHER: &str = "another_field";

/// The choice of a project's Fields that adds one, which no field can be named.
pub const NEW_FIELD: &str = "=new";

/// What a line naming a field takes.
const LINE: &str = "Its name, an equals sign, then what it says, such as Client=Acme.";

/// `fields` as records.
#[must_use]
pub fn custom_fields(fields: &CustomFields) -> Vec<CustomField> {
    fields.iter().map(|field| CustomField { name: field.name.clone(), text: field.text.clone() }).collect()
}

/// `current` with the lines `given` done to them, each name as those in use spell it.
///
/// # Errors
///
/// In words, when a line has no `=`, or its name or its text is one no field has.
pub fn given(snapshot: &Snapshot, current: &CustomFields, given: &[String]) -> Result<CustomFields> {
    let mut fields = current.clone();
    let in_use = if given.is_empty() { Vec::new() } else { snapshot.field_names() };
    for line in given.iter().map(|line| line.trim()).filter(|line| !line.is_empty()) {
        let Some((name, text)) = line.split_once('=') else {
            return Err(LumennaError::new(format!("'{line}' is not a field: write its name, an equals sign, then what it says, such as Client=Acme")));
        };
        let name = custom::read_name(&rest_read(name)).map_err(LumennaError::new)?;
        let text = custom::read_text(&rest_read(text)).map_err(LumennaError::new)?;
        let spelled = in_use.iter().map(|(name, _)| name).find(|other| folded(other) == folded(&name));
        fields.set(spelled.unwrap_or(&name), text);
    }
    Ok(fields)
}

/// The line giving `name` the text `text`, exactly: one all in quotation marks keeps them.
#[must_use]
pub fn line(name: &str, text: &str) -> String {
    format!("{name}={}", rest_written(text))
}

/// The lines that change a form's `before` into `after`, and add what its Another Field line now
/// says: nothing where nothing changed.
#[must_use]
pub fn changes(before: (&[CustomField], &str), after: (&[CustomField], &str)) -> Option<Vec<String>> {
    let was = |name: &str| before.0.iter().find(|field| folded(&field.name) == folded(name)).map_or("", |field| field.text.trim());
    let mut lines: Vec<String> =
        after.0.iter().filter(|field| field.text.trim() != was(&field.name)).map(|field| line(&field.name, &field.text)).collect();
    if after.1.trim() != before.1.trim() && !after.1.trim().is_empty() {
        lines.push(after.1.trim().to_owned());
    }
    (!lines.is_empty()).then_some(lines)
}

/// What the form's line `key` holds, where it is one of `fields`' own.
#[must_use]
pub fn get(fields: &[CustomField], key: &str) -> Option<String> {
    let name = key.strip_prefix(KEY)?;
    Some(fields.iter().find(|field| folded(&field.name) == name).map(|field| field.text.clone()).unwrap_or_default())
}

/// Sets what the form's line `key` holds, where it is one of `fields`' own.
pub fn set(fields: &mut [CustomField], key: &str, text: String) {
    if let Some(name) = key.strip_prefix(KEY)
        && let Some(field) = fields.iter_mut().find(|field| folded(&field.name) == name)
    {
        field.text = text;
    }
}

/// The key of the form's line for the field `name`.
#[must_use]
pub fn key_of(name: &str) -> String {
    format!("{KEY}{}", folded(name))
}

/// The line a form adds a field with, the names in use and what they say offered as it is typed.
#[must_use]
pub fn another_field() -> FormField {
    FormField { syntax: Some(crate::types::Syntax::Field), ..crate::fields::field(ANOTHER, "Another field", crate::fields::FieldKind::Line, LINE, "Client=Acme") }
}

/// `form` with a line for each of `fields`, in place before the line that adds one.
#[must_use]
pub fn in_form(mut form: Vec<FormField>, fields: &[CustomField]) -> Vec<FormField> {
    if let Some(at) = form.iter().position(|line| line.key == ANOTHER) {
        let own = fields.iter().map(|field| {
            crate::fields::field(&key_of(&field.name), &field.name, crate::fields::FieldKind::Line, "A field of your own. Empty takes it off.", "")
        });
        form.splice(at..at, own);
    }
    form
}

/// What a project's Fields offers: each it has with what it says, then those in use elsewhere,
/// then a new one.
#[must_use]
pub fn choices(snapshot: &Snapshot, fields: &CustomFields) -> Vec<Choice> {
    let has = fields.iter().map(|field| Choice { id: field.name.clone(), title: field.name.clone(), detail: Some(field.text.clone()), ..Choice::default() });
    let others = snapshot
        .field_names()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| fields.get(name).is_none())
        .map(|name| Choice { id: name.clone(), title: name, ..Choice::default() });
    let new = Choice { id: NEW_FIELD.to_owned(), title: "New Field".to_owned(), ..Choice::default() };
    has.chain(others).chain(std::iter::once(new)).collect()
}

/// What a project's Fields asks once one of its [`choices`] is picked: what it says, or for a new
/// one its name with it.
#[must_use]
pub fn field_question(picked: &Choice) -> Question {
    let new = picked.id == NEW_FIELD;
    let text = picked.detail.clone().unwrap_or_default();
    Question::Text {
        title: picked.title.clone(),
        label: if new { "Field".to_owned() } else { picked.title.clone() },
        initial: text,
        hint: if new { LINE.to_owned() } else { "Empty takes it off.".to_owned() },
        optional: !new,
        yes: if new { "Add" } else { "Save" }.to_owned(),
        sentence: if new { "New field".to_owned() } else { picked.title.clone() },
    }
}

/// The line a project's Fields was answered with: the field `picked`, and what was typed once it
/// was.
#[must_use]
pub fn answered(picked: &str, typed: &str) -> String {
    if picked == NEW_FIELD { typed.to_owned() } else { line(picked, typed) }
}
