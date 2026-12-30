//! Doing what a link into Lumenna asks (`lumenna_records::links`), and what goes back to its app.

use lumenna_records::links::{Link, Linked, answered};
use lumenna_records::{LumennaError, Result, automation};

use crate::Lumenna;

/// What came of following a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    /// What to say, or why it was not done.
    pub said: Result<String>,
    /// The address its app asked to have opened now, if any.
    pub back: Option<String>,
}

impl Lumenna {
    /// Does what `link` asks of the store: adds its tasks, or runs its operation, where it has this
    /// device's token. One that opens something is the app's own, and does nothing here.
    pub fn follow(&self, link: &Link) -> Followed {
        let (known, done) = match &link.what {
            Linked::Open { .. } => (false, Ok((String::new(), Vec::new()))),
            Linked::Add { lines, token } => {
                let add = || self.add_each(lines).map(|said| (said, Vec::new()));
                if token.is_empty() { (false, add()) } else { self.let_in(token, add) }
            }
            Linked::Run { operation, given, token } => self.let_in(token, || self.run_linked(operation, given)),
        };
        let back = if known { link.answer(&done.clone().map(|(_, values)| values)) } else { None };
        Followed { said: done.map(|(said, _)| said), back }
    }

    /// Does `what` where `shown` is this device's token: whether it was, and what came of it.
    fn let_in<T>(&self, shown: &str, what: impl FnOnce() -> Result<T>) -> (bool, Result<T>) {
        match self.device_setting("link-token") {
            None => (false, Err(LumennaError::new("Other apps cannot run commands here. Turn that on in Lumenna's settings, under General."))),
            Some(token) if !same(&token, shown) => {
                (false, Err(LumennaError::new("That link does not have this device's link token, which is in Lumenna's settings, under General.")))
            }
            Some(_) => (true, what()),
        }
    }

    fn run_linked(&self, operation: &str, given: &[automation::AutomationGiven]) -> Result<(String, Vec<(String, String)>)> {
        let op = automation::operation(operation)?;
        let done = automation::automated(&self.assist(&op.id, automation::arguments(&op, given.to_vec())?)?);
        Ok((done.announcement.clone(), answered(&done)))
    }

    /// Adds a task from each line, saying what one became, or how many were made.
    fn add_each(&self, lines: &[String]) -> Result<String> {
        let mut said = Vec::new();
        for line in lines {
            let change = self.add_task(line).map_err(|error| match said.len() {
                0 => error,
                n => LumennaError::new(format!("Added {n} of {}. {}", lines.len(), error.message())),
            })?;
            said.push(crate::words::spoken(&change.announcement, &change.notices));
        }
        Ok(if said.len() == 1 { said.remove(0) } else { format!("Added {}", crate::words::count_line(said.len(), "task")) })
    }
}

/// Whether two texts are the same, in a time that says nothing of where they differ.
fn same(one: &str, other: &str) -> bool {
    one.len() == other.len() && one.bytes().zip(other.bytes()).fold(0, |differ, (a, b)| differ | (a ^ b)) == 0
}
