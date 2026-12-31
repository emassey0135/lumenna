//! Signing in to an account that keeps calendars: which services there are, and what each asks, a
//! question at a time.

use std::fmt;

use lumenna_core::words::listed;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionKind, Choice, Choices, Question, Subject};
use crate::error::{LumennaError, Result};
use crate::words::count_line;

/// A service whose calendars are read by signing in to it, over CalDAV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarService {
    /// What a pick and `lum` name it by.
    pub id: &'static str,
    /// What it is called.
    pub title: &'static str,
    /// What is kept as the service of an account with it.
    pub account: &'static str,
    /// Where it answers, for one that is in one place; one that is not asks for its address.
    pub server: Option<&'static str>,
    /// What its user name is, and where its password is found.
    user: (&'static str, &'static str),
    password: (&'static str, &'static str),
}

/// Every one there is, any other server last.
pub const SERVICES: [CalendarService; 4] = [
    CalendarService {
        id: "icloud",
        title: "iCloud",
        account: "iCloud",
        server: Some("https://caldav.icloud.com/"),
        user: ("Apple Account", "The email address you sign in to iCloud with."),
        password: (
            "App-specific password",
            "Not the password of your Apple Account, which Apple gives no other app. At account.apple.com, open Sign-In and Security, then App-Specific Passwords, and make one for Lumenna.",
        ),
    },
    CalendarService {
        id: "fastmail",
        title: "Fastmail",
        account: "Fastmail",
        server: Some("https://caldav.fastmail.com/"),
        user: ("Fastmail address", "The whole address you sign in to Fastmail with."),
        password: (
            "App password",
            "Not the password you sign in to Fastmail with. In Fastmail's settings, under Privacy & Security, make an app password that may use your calendars.",
        ),
    },
    CalendarService {
        id: "nextcloud",
        title: "Nextcloud",
        account: "Nextcloud",
        server: None,
        user: ("User name", "The name you sign in to Nextcloud with."),
        password: (
            "App password",
            "In Nextcloud's settings, under Security, make an app password for Lumenna. Your own password works too, unless you sign in with a second step.",
        ),
    },
    CalendarService {
        id: "caldav",
        title: "Another CalDAV Server",
        account: "CalDAV",
        server: None,
        user: ("User name", "The name you sign in with there, often an email address."),
        password: ("Password", "An app password, where the service gives you one."),
    },
];

/// Whether an account with `service` is one whose calendars are read.
#[must_use]
pub fn keeps_calendars(service: &str) -> bool {
    SERVICES.iter().any(|one| one.account == service)
}

/// A sign-in to a service that keeps calendars, as far as it has been answered.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarSignIn {
    /// Which service, by its [`CalendarService::id`].
    pub service: String,
    /// The server's address, for a service that is not in one place.
    #[serde(default)]
    pub server: Option<String>,
    /// Who signs in.
    #[serde(default)]
    pub user: Option<String>,
    /// With what.
    #[serde(default)]
    pub password: Option<String>,
}

impl fmt::Debug for CalendarSignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarSignIn").field("service", &self.service).finish_non_exhaustive()
    }
}

impl CalendarSignIn {
    /// One to the service `named` by its identifier or what it is called.
    ///
    /// # Errors
    ///
    /// If there is none, saying which there are.
    pub fn to(named: &str) -> Result<Self> {
        let named = named.trim();
        let found = SERVICES.iter().find(|one| [one.id, one.title, one.account].iter().any(|name| name.eq_ignore_ascii_case(named)));
        let known = || listed(&SERVICES.iter().map(|one| one.id).collect::<Vec<_>>());
        let found = found.ok_or_else(|| LumennaError::new(format!("Lumenna signs in to no '{named}' for calendars; it does to {}", known())))?;
        Ok(Self { service: found.id.to_owned(), ..Self::default() })
    }

    /// The service.
    ///
    /// # Errors
    ///
    /// If there is none of that name.
    pub fn service(&self) -> Result<&'static CalendarService> {
        SERVICES.iter().find(|one| one.id == self.service).ok_or_else(|| LumennaError::new("there is no such calendar service"))
    }

    /// Whether what is asked next is a secret.
    #[must_use]
    pub fn asks_a_secret(&self) -> bool {
        self.user.is_some() && self.password.is_none()
    }

    /// What is to be asked next; none once everything is answered.
    #[must_use]
    pub fn question(&self) -> Option<Question> {
        let service = self.service().ok()?;
        let ask = |(label, hint): (&str, &str), yes: &str| {
            let to = if service.id == "caldav" { "a CalDAV Server" } else { service.title };
            Some(Question::Text {
                title: format!("Sign In to {to}"),
                sentence: format!("Sign in to {}", if service.id == "caldav" { "a CalDAV server" } else { service.title }),
                label: label.to_owned(),
                initial: String::new(),
                hint: hint.to_owned(),
                optional: false,
                yes: yes.to_owned(),
            })
        };
        if service.server.is_none() && self.server.is_none() {
            let hint = if service.id == "nextcloud" {
                "Where you open Nextcloud in a browser, such as cloud.example.com."
            } else {
                "The address the service gives for CalDAV, such as dav.example.com."
            };
            return ask(("Server address", hint), "Next");
        }
        if self.user.is_none() {
            return ask(service.user, "Next");
        }
        if let (Some(user), None) = (&self.user, &self.password) {
            // Who signs in is read back, where a slip in it would otherwise show as a wrong password.
            let (label, hint) = service.password;
            return ask((label, &format!("For {user}. {hint}")), "Sign In");
        }
        None
    }

    /// This one with `text` in answer to its [`question`](Self::question).
    ///
    /// # Errors
    ///
    /// If nothing was typed.
    pub fn answered(mut self, text: &str) -> Result<Self> {
        let Some(Question::Text { label, .. }) = self.question() else { return Ok(self) };
        let text = text.trim();
        if text.is_empty() {
            return Err(LumennaError::new(format!("Type the {}", label.to_lowercase())));
        }
        let next = if self.service()?.server.is_none() && self.server.is_none() {
            &mut self.server
        } else if self.user.is_none() {
            &mut self.user
        } else {
            &mut self.password
        };
        *next = Some(text.to_owned());
        Ok(self)
    }

    /// What is said as it is sent.
    #[must_use]
    pub fn asking(&self) -> String {
        format!("Asking {} for your calendars", self.service().map_or("the server", |service| if service.id == "caldav" { "the server" } else { service.title }))
    }
}

/// Add Calendar Account, which asks which service.
#[must_use]
pub fn add() -> Action {
    let title = "Add Calendar Account";
    let asks = Question::Pick { title: "Sign in to which calendar service?".to_owned(), length: None, yes: "Next".to_owned() };
    Action::new(ActionKind::SignIn, Subject::Calendar, title, String::new()).asking(asks)
}

/// What [`add`] offers.
#[must_use]
pub fn services() -> Choices {
    let choices: Vec<Choice> = SERVICES.iter().map(|one| Choice { id: one.id.to_owned(), title: one.title.to_owned(), ..Choice::default() }).collect();
    Choices { announcement: count_line(choices.len(), "service"), notices: Vec::new(), choices }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_asks_for_what_its_service_needs_and_the_password_last_as_a_secret() {
        let labels = |service: &str| {
            let mut signing = CalendarSignIn::to(service).unwrap();
            let mut asked = Vec::new();
            while let Some(Question::Text { label, .. }) = signing.question() {
                asked.push((label, signing.asks_a_secret()));
                signing = signing.answered(" typed ").unwrap();
            }
            assert!(!format!("{signing:?}").contains("typed"));
            asked
        };
        assert_eq!(labels("iCloud"), [("Apple Account".to_owned(), false), ("App-specific password".to_owned(), true)]);
        assert_eq!(labels("nextcloud").iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["Server address", "User name", "App password"]);
        assert!(CalendarSignIn::to("icloud").unwrap().answered(" ").is_err());
        assert!(CalendarSignIn::to("outlook").unwrap_err().message().contains("fastmail"));
    }
}
