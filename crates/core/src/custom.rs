//! Fields of a person's own on a task, a block or a project: a name and a line of text each, for
//! what Lumenna has no field for ("Client: Acme", "Invoice number: 12").
//!
//! A name is one name however it is cased, on every record: two devices giving a task a field
//! "Client" and a field "client" gave it one, and the text written last is what it says. So a
//! record keeps each under its name folded, with the name as it was spelled beside the text.

use std::collections::BTreeMap;

use crate::snapshot::Snapshot;

/// The longest name, in characters.
pub const NAME_MAX: usize = 60;

/// The longest text, in characters.
pub const TEXT_MAX: usize = 1000;

/// One field: its name as spelled here, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Field {
    /// Its name, as it was spelled when it was last written.
    pub name: String,
    /// What it says: one line, never empty.
    pub text: String,
}

/// A record's fields, by their names folded, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CustomFields(BTreeMap<String, Field>);

/// `name` as fields are told apart by it: lowercase, its spaces single.
#[must_use]
pub fn folded(name: &str) -> String {
    single_spaced(name).to_lowercase()
}

fn single_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads a field's name: its spaces single.
///
/// # Errors
///
/// In words, when it is empty, longer than [`NAME_MAX`], begins with neither a letter nor a
/// digit, or holds the `=` or the quotation marks a field is written with.
pub fn read_name(given: &str) -> Result<String, String> {
    let name = single_spaced(given);
    if name.is_empty() {
        return Err("a field needs a name".to_owned());
    }
    if !name.starts_with(char::is_alphanumeric) || name.contains(['=', '"']) || name.contains(char::is_control) {
        return Err(format!("'{name}' is not a name for a field: it starts with a letter or a digit, and has no = or quotation marks"));
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("a field's name is at most {NAME_MAX} characters long"));
    }
    Ok(name)
}

/// Reads what a field says, as one line: `None` for nothing, which takes the field off.
///
/// # Errors
///
/// In words, when it is longer than [`TEXT_MAX`].
pub fn read_text(given: &str) -> Result<Option<String>, String> {
    let text = given.split(char::is_control).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    if text.chars().count() > TEXT_MAX {
        return Err(format!("a field's text is at most {TEXT_MAX} characters long: a longer one belongs in the notes"));
    }
    Ok((!text.is_empty()).then_some(text))
}

impl CustomFields {
    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each field, by its name in order.
    pub fn iter(&self) -> impl Iterator<Item = &Field> {
        self.0.values()
    }

    /// Each field with its name folded, in order.
    pub fn by_name(&self) -> impl Iterator<Item = (&str, &Field)> {
        self.0.iter().map(|(folded, field)| (folded.as_str(), field))
    }

    /// The field called `name`, however it is cased.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Field> {
        self.0.get(&folded(name))
    }

    /// Gives the field `name` the text `text`, or takes it off where that is empty.
    pub fn set(&mut self, name: &str, text: Option<String>) {
        match text.filter(|text| !text.is_empty()) {
            Some(text) => self.0.insert(folded(name), Field { name: single_spaced(name), text }),
            None => self.0.remove(&folded(name)),
        };
    }

    /// These, with what only `other` has.
    #[must_use]
    pub fn or(&self, other: &Self) -> Self {
        let mut all = other.0.clone();
        all.extend(self.0.clone());
        Self(all)
    }

    /// What changing these into `after` is said as where that is one field's change, of `what`
    /// ("Pay the rent", "project Work"): "Set Client to Acme on project Work", "Took Client off
    /// project Work". `None` when more than one changed.
    #[must_use]
    pub fn changed(&self, after: &Self, what: &str) -> Option<String> {
        let mut names: Vec<&String> = self.0.keys().chain(after.0.keys()).filter(|name| self.0.get(*name) != after.0.get(*name)).collect();
        names.sort();
        names.dedup();
        let [name] = names[..] else { return None };
        match (after.0.get(name), self.0.get(name)) {
            (Some(field), _) => Some(format!("Set {} to {} on {what}", field.name, field.text)),
            (None, Some(field)) => Some(format!("Took {} off {what}", field.name)),
            (None, None) => None,
        }
    }
}

impl FromIterator<Field> for CustomFields {
    fn from_iter<I: IntoIterator<Item = Field>>(fields: I) -> Self {
        Self(fields.into_iter().filter(|field| !field.text.is_empty()).map(|field| (folded(&field.name), field)).collect())
    }
}

impl Snapshot {
    /// The names of the fields in use on anything not deleted, each once and in order, with the
    /// texts it has said, each once: what typing one offers.
    #[must_use]
    pub fn field_names(&self) -> Vec<(String, Vec<String>)> {
        let tasks = self.tasks.values().filter(|t| t.deleted_at.is_none()).map(|t| &t.custom);
        let blocks = self.series.values().filter(|s| s.deleted_at.is_none()).map(|s| &s.custom);
        let projects = self.projects.values().filter(|p| p.deleted_at.is_none()).map(|p| &p.custom);
        // The spelling most of them have, the first in order among equals, so every device says it
        // the same.
        let mut found: BTreeMap<&str, (BTreeMap<&str, usize>, Vec<&str>)> = BTreeMap::new();
        for (folded, field) in tasks.chain(blocks).chain(projects).flat_map(CustomFields::by_name) {
            let (spellings, texts) = found.entry(folded).or_default();
            *spellings.entry(&field.name).or_default() += 1;
            texts.push(&field.text);
        }
        found
            .into_values()
            .map(|(spellings, mut texts)| {
                texts.sort_unstable();
                texts.dedup();
                let most = spellings.values().copied().max().unwrap_or_default();
                let name = spellings.into_iter().find(|(_, times)| *times == most).map_or_else(String::new, |(name, _)| name.to_owned());
                (name, texts.into_iter().map(ToOwned::to_owned).collect())
            })
            .collect()
    }

    /// `name` as the fields in use spell it, or as given where none is called that.
    #[must_use]
    pub fn field_spelled(&self, name: &str) -> String {
        let wanted = folded(name);
        self.field_names().into_iter().map(|(name, _)| name).find(|other| folded(other) == wanted).unwrap_or_else(|| single_spaced(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Project, Task};
    use crate::order::OrderKey;

    #[test]
    fn a_name_is_one_name_however_it_is_cased_and_spaced() {
        let mut fields = CustomFields::default();
        fields.set("Invoice  number", Some("12".to_owned()));
        fields.set("invoice number", Some("13".to_owned()));
        assert_eq!(fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("invoice number", "13")]);
        fields.set("INVOICE NUMBER", None);
        assert!(fields.is_empty());
    }

    #[test]
    fn a_name_that_could_not_be_written_is_refused_in_words() {
        assert_eq!(read_name(" Invoice   number ").unwrap(), "Invoice number");
        for bad in ["", "  ", "=", "a=b", "say \"x\"", "#work", "@x", &"n".repeat(61)] {
            assert!(read_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(read_text("  one\ntwo ").unwrap().as_deref(), Some("one two"));
        assert_eq!(read_text(" \n ").unwrap(), None);
        assert!(read_text(&"t".repeat(TEXT_MAX + 1)).is_err());
    }

    #[test]
    fn one_fields_change_is_said_and_several_are_not() {
        let field = |name: &str, text: &str| Field { name: name.to_owned(), text: text.to_owned() };
        let none = CustomFields::default();
        let one: CustomFields = [field("Client", "Acme")].into_iter().collect();
        let two: CustomFields = [field("Client", "Acme"), field("Budget", "500")].into_iter().collect();
        assert_eq!(none.changed(&one, "Call").as_deref(), Some("Set Client to Acme on Call"));
        assert_eq!(one.changed(&none, "Call").as_deref(), Some("Took Client off Call"));
        assert_eq!(none.changed(&two, "Call"), None);
        assert_eq!(one.changed(&one, "Call"), None);
    }

    #[test]
    fn the_names_in_use_are_each_said_once_as_most_spell_them_and_never_a_deleted_records() {
        let mut snapshot = Snapshot::default();
        let inbox = Project { is_inbox: true, ..Project::new("Inbox", OrderKey::middle()) };
        let mut add = |name: &str, text: &str, deleted: bool| {
            let mut task = Task::new(inbox.id, "x", OrderKey::middle());
            task.custom.set(name, Some(text.to_owned()));
            task.deleted_at = deleted.then(crate::time::now);
            snapshot.tasks.insert(task.id, task);
        };
        add("client", "Acme", false);
        add("Client", "Beta", false);
        add("Client", "Acme", false);
        add("Gone", "x", true);
        assert_eq!(snapshot.field_names(), [("Client".to_owned(), vec!["Acme".to_owned(), "Beta".to_owned()])]);
        assert_eq!(snapshot.field_spelled("CLIENT"), "Client");
        assert_eq!(snapshot.field_spelled("New  one"), "New one");
    }
}
