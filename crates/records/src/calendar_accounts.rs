//! Signing in to an account that keeps calendars: which services there are, and what each asks, a
//! question at a time.

use std::fmt;

use lumenna_core::words::listed;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionKind, Choice, Choices, Question, Subject};
use crate::error::{LumennaError, Result};
use crate::words::count_line;

/// A service whose calendars are read by signing in to it: over CalDAV with a name and a password, or in
/// the person's own browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarService {
    /// What a pick and `lum` name it by.
    pub id: &'static str,
    /// What it is called.
    pub title: &'static str,
    /// What is kept as the service of an account with it.
    pub account: &'static str,
    how: How,
}

/// How a service is signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// With a name and a password, over CalDAV.
    Password {
        /// Where it answers, for one that is in one place; one that is not asks for its address.
        server: Option<&'static str>,
        /// What its user name is, and where its password is found.
        user: (&'static str, &'static str),
        password: (&'static str, &'static str),
    },
    /// In the person's browser, which the service knows Lumenna by: its `client`, and what some give an
    /// app like this under the name of a secret, which is in every copy of it. `apps` is what it knows it as
    /// where the page comes back to the app itself, for a service that has each platform's registered apart.
    Browser { client: &'static str, client_secret: Option<&'static str>, apps: Option<AppClients> },
}

/// What a service knows the apps its page comes back to as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppClients {
    apple: &'static str,
    android: &'static str,
}

/// Where the page a service is signed in to on comes back to, as a device has it.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComesBack {
    /// Nowhere here: another of the person's devices signs in, and hands the account over.
    #[default]
    Nowhere,
    /// A port of this device's own, from the person's browser: a computer's.
    ToAPort,
    /// An iPhone's or an iPad's app itself, which shows the page in the system's sheet for that and is given
    /// the address it came to.
    ToAnAppleApp,
    /// An Android phone's or tablet's app itself, likewise, over its browser.
    ToAnAndroidApp,
}

impl ComesBack {
    /// Whether that is the app itself, which hands on the address the page came to.
    #[must_use]
    pub const fn to_the_app(self) -> bool {
        matches!(self, Self::ToAnAppleApp | Self::ToAnAndroidApp)
    }
}

impl CalendarService {
    /// Where it answers over CalDAV, for one that is in one place.
    #[must_use]
    pub const fn server(&self) -> Option<&'static str> {
        match self.how {
            How::Password { server, .. } => server,
            How::Browser { .. } => None,
        }
    }

    /// What it knows Lumenna as, for one signed in to in the browser, and what it calls that's secret,
    /// where its page comes back so.
    #[must_use]
    pub const fn client(&self, comes_back: ComesBack) -> Option<(&'static str, Option<&'static str>)> {
        match (self.how, comes_back) {
            (How::Password { .. }, _) => None,
            (How::Browser { apps: Some(apps), .. }, ComesBack::ToAnAppleApp) => Some((apps.apple, None)),
            (How::Browser { apps: Some(apps), .. }, ComesBack::ToAnAndroidApp) => Some((apps.android, None)),
            (How::Browser { client, client_secret, .. }, _) => Some((client, client_secret)),
        }
    }

    /// Whether it is signed in to in the browser, which not every device is come back to from.
    #[must_use]
    pub const fn is_in_browser(&self) -> bool {
        matches!(self.how, How::Browser { .. })
    }

    /// Whether it is offered: one Lumenna is not registered with yet takes no sign-in, though a
    /// developer's build has it there.
    fn is_offered(&self, comes_back: ComesBack) -> bool {
        cfg!(debug_assertions) || self.client(comes_back).is_none_or(|(client, _)| !client.is_empty())
    }

    /// Whether some device of the person's is offered it.
    fn is_offered_anywhere(&self) -> bool {
        [ComesBack::ToAPort, ComesBack::ToAnAppleApp, ComesBack::ToAnAndroidApp].into_iter().any(|comes_back| self.is_offered(comes_back))
    }
}

/// Every one there is, any other server last.
pub const SERVICES: [CalendarService; 6] = [
    // What Lumenna is registered as with each is not a secret: neither is any use without the person's own
    // yes in their browser.
    CalendarService { id: "google", title: "Google", account: "Google", how: How::Browser { client: "", client_secret: Some(""), apps: Some(AppClients { apple: "", android: "" }) } },
    CalendarService { id: "outlook", title: "Outlook or Microsoft 365", account: "Microsoft", how: How::Browser { client: "", client_secret: None, apps: None } },
    CalendarService {
        id: "icloud",
        title: "iCloud",
        account: "iCloud",
        how: How::Password {
            server: Some("https://caldav.icloud.com/"),
            user: ("Apple Account", "The email address you sign in to iCloud with."),
            password: (
                "App-specific password",
                "Not the password of your Apple Account, which Apple gives no other app. At account.apple.com, open Sign-In and Security, then App-Specific Passwords, and make one for Lumenna.",
            ),
        },
    },
    CalendarService {
        id: "fastmail",
        title: "Fastmail",
        account: "Fastmail",
        how: How::Password {
            server: Some("https://caldav.fastmail.com/"),
            user: ("Fastmail address", "The whole address you sign in to Fastmail with."),
            password: (
                "App password",
                "Not the password you sign in to Fastmail with. In Fastmail's settings, under Privacy & Security, make an app password that may use your calendars.",
            ),
        },
    },
    CalendarService {
        id: "nextcloud",
        title: "Nextcloud",
        account: "Nextcloud",
        how: How::Password {
            server: None,
            user: ("User name", "The name you sign in to Nextcloud with."),
            password: (
                "App password",
                "In Nextcloud's settings, under Security, make an app password for Lumenna. Your own password works too, unless you sign in with a second step.",
            ),
        },
    },
    CalendarService {
        id: "caldav",
        title: "Another CalDAV Server",
        account: "CalDAV",
        how: How::Password {
            server: None,
            user: ("User name", "The name you sign in with there, often an email address."),
            password: ("Password", "An app password, where the service gives you one."),
        },
    },
];

/// Said where a sign-in's page cannot be opened, whose address would say nothing to anybody.
pub const NOT_OPENED: &str = "The page to sign in on could not be opened.";

/// Whether an account with `service` is one whose calendars are read.
#[must_use]
pub fn keeps_calendars(service: &str) -> bool {
    SERVICES.iter().any(|one| one.account == service)
}

/// Whether an account with `service` is one signed in to in the browser.
#[must_use]
pub fn signs_in_by_browser(service: &str) -> bool {
    SERVICES.iter().any(|one| one.account == service && one.is_in_browser())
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
    /// Whether they said yes to signing in in their browser, for a service that is.
    #[serde(default)]
    pub agreed: bool,
    /// Where the page they do so on comes back to, a port where nothing is said.
    #[serde(default)]
    pub comes_back: ComesBack,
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
        let found = SERVICES.iter().filter(|one| one.is_offered_anywhere()).find(|one| [one.id, one.title, one.account].iter().any(|name| name.eq_ignore_ascii_case(named)));
        let known = || listed(&SERVICES.iter().filter(|one| one.is_offered_anywhere()).map(|one| one.id).collect::<Vec<_>>());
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
        matches!(self.question(), Some(Question::Text { .. })) && self.user.is_some()
    }

    /// What is to be asked next; none once everything is answered.
    #[must_use]
    pub fn question(&self) -> Option<Question> {
        let service = self.service().ok()?;
        let How::Password { server, user, password } = service.how else {
            let account = service.account;
            let (opens, yes) = if self.comes_back.to_the_app() { (format!("A page of {account}'s opens"), "Open Page") } else { ("Your browser opens".to_owned(), "Open Browser") };
            return (!self.agreed).then(|| Question::Confirm {
                title: format!("Sign In to {}", service.title),
                message: format!("{opens}, and {account} asks there whether Lumenna may see your calendars. Lumenna changes nothing in them."),
                yes: yes.to_owned(),
            });
        };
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
        if server.is_none() && self.server.is_none() {
            let hint = if service.id == "nextcloud" {
                "Where you open Nextcloud in a browser, such as cloud.example.com."
            } else {
                "The address the service gives for CalDAV, such as dav.example.com."
            };
            return ask(("Server address", hint), "Next");
        }
        if self.user.is_none() {
            return ask(user, "Next");
        }
        if let (Some(user), None) = (&self.user, &self.password) {
            // Who signs in is read back, where a slip in it would otherwise show as a wrong password.
            let (label, hint) = password;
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
        let next = if self.service()?.server().is_none() && self.server.is_none() {
            &mut self.server
        } else if self.user.is_none() {
            &mut self.user
        } else {
            &mut self.password
        };
        *next = Some(text.to_owned());
        Ok(self)
    }

    /// This one with yes in answer to its [`question`](Self::question), where that asks for one.
    #[must_use]
    pub fn agreed(self) -> Self {
        Self { agreed: true, ..self }
    }

    /// What is said as it is sent.
    #[must_use]
    pub fn asking(&self) -> String {
        if let Ok(service) = self.service()
            && service.is_in_browser()
        {
            return if self.comes_back.to_the_app() { format!("Opening {}'s page", service.account) } else { format!("Sign in to {} in your browser", service.account) };
        }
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

/// What [`add`] offers, those signed in to in a browser among them where this device is come back to from it.
#[must_use]
pub fn services(browser: ComesBack) -> Choices {
    let offered = SERVICES.iter().filter(|one| one.is_offered(browser) && (browser != ComesBack::Nowhere || !one.is_in_browser()));
    let choices: Vec<Choice> = offered.map(|one| Choice { id: one.id.to_owned(), title: one.title.to_owned(), ..Choice::default() }).collect();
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
        assert!(CalendarSignIn::to("exchange").unwrap_err().message().contains("fastmail"));
    }
}
