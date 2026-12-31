//! Calendars of a service signed in to in the person's own browser (`signin.rs`): Google's and
//! Microsoft's, read by each service's own interface (`google.rs`, `graph.rs`). What either has is
//! written as iCalendar and read as any other calendar is, as this device's own apps' is (`device.rs`).

use jiff::Timestamp;
use lumenna_import::{Clock, LARGEST};
use lumenna_records::calendar_accounts::{ComesBack, SERVICES};
use lumenna_records::words::NAME;
use reqwest::header::{ACCEPT, AUTHORIZATION};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use url::Url;

use super::dav::Listed;
use super::signin::{self, Redirects, Service};
use super::{google, graph};
use crate::error::{LumennaError, Result};

/// The most pages of one answer that are asked for, so that a service whose pages never end is left.
const MOST_PAGES: usize = 200;

/// Which service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Google,
    Microsoft,
}

impl Which {
    /// The one accounts with `service` are with, as [`Account::service`](super::Account::service) has it.
    pub(super) fn with(service: &str) -> Option<Self> {
        match service {
            "Google" => Some(Self::Google),
            "Microsoft" => Some(Self::Microsoft),
            _ => None,
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Microsoft",
        }
    }

    /// What the browser comes back to on this device: each service lets one name for it have any port.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub(super) const fn port_on(self) -> &'static str {
        match self {
            Self::Google => "127.0.0.1",
            Self::Microsoft => "localhost",
        }
    }

    /// Where it signs people in, renews that, and answers about their calendars.
    fn places(self) -> [String; 3] {
        #[cfg(any(test, debug_assertions))]
        if let Some(stand_in) = stand_in() {
            return [format!("{stand_in}/authorize"), format!("{stand_in}/token"), stand_in];
        }
        let places = match self {
            Self::Google => ["https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token", "https://www.googleapis.com/calendar/v3"],
            Self::Microsoft => [
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                "https://login.microsoftonline.com/common/oauth2/v2.0/token",
                "https://graph.microsoft.com/v1.0",
            ],
        };
        places.map(str::to_owned)
    }

    /// The address its page comes back to the app at, which it knows as `client`: of a scheme the app's own name
    /// makes, or for Google and Apple's devices the client's. Another app that claims the scheme gains nothing
    /// by what comes to it, which only who asked can finish with.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub(super) fn app_address(self, comes_back: ComesBack, client: &str) -> String {
        match self {
            Self::Google if comes_back == ComesBack::ToAnAndroidApp => format!("{}:/signed-in", lumenna_records::words::PACKAGE_ID),
            Self::Google => format!("com.googleusercontent.apps.{}:/signed-in", client.strip_suffix(".apps.googleusercontent.com").unwrap_or(client)),
            Self::Microsoft => format!("{}://signed-in", lumenna_records::words::PACKAGE_ID),
        }
    }

    /// How it is signed in to, on a page that comes back so. What is asked for only reads.
    pub(super) fn service(self, comes_back: ComesBack) -> Service {
        let [authorize, token, _] = self.places();
        let (client, client_secret) = SERVICES.iter().find(|one| one.account == self.title()).and_then(|one| one.client(comes_back)).unwrap_or_default();
        // As each registers it, so that a test tells one from the other.
        #[cfg(any(test, debug_assertions))]
        let (client, client_secret) = match (self, comes_back) {
            _ if stand_in().is_none() => (client, client_secret),
            (Self::Google, ComesBack::ToAnAppleApp) => ("1-apple.apps.googleusercontent.com", None),
            (Self::Google, ComesBack::ToAnAndroidApp) => ("1-android.apps.googleusercontent.com", None),
            (Self::Google, _) => ("1-computer.apps.googleusercontent.com", Some("said")),
            (Self::Microsoft, _) => ("lumenna", None),
        };
        let (scope, extra): (&str, &[(&str, &str)]) = match self {
            Self::Google => (
                "https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/calendar.events.readonly",
                // It gives what renews a sign-in only so, and only where it asks the person again.
                &[("access_type", "offline"), ("prompt", "select_account consent")],
            ),
            Self::Microsoft => ("https://graph.microsoft.com/Calendars.Read offline_access", &[("prompt", "select_account")]),
        };
        Service {
            title: self.title().to_owned(),
            authorize,
            token,
            device: None,
            client: client.to_owned(),
            client_secret: client_secret.map(ToOwned::to_owned),
            scope: scope.to_owned(),
            extra: extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
        }
    }
}

/// An account with one of them, asked with what its sign-in gave.
pub(super) struct Online {
    which: Which,
    client: reqwest::Client,
    api: Url,
    access: String,
    /// The clock an event by no zone of its own is by.
    pub(super) clock: Clock,
}

/// Why a service refused, as both say it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refused {
    error: Why,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Why {
    errors: Vec<Reason>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reason {
    reason: String,
}

impl Online {
    pub(super) fn new(which: Which, access: String, clock: Clock) -> Result<Self> {
        let [_, _, api] = which.places();
        Ok(Self { which, client: signin::client(Redirects::Refused)?, api: signin::checked(&api)?, access, clock })
    }

    /// Whose account it is, and the calendars it has.
    pub(super) async fn calendars(&self) -> Result<(String, Vec<Listed>)> {
        match self.which {
            Which::Google => google::calendars(self).await,
            Which::Microsoft => graph::calendars(self).await,
        }
    }

    /// What `calendar` holds between `from` and `to`, as iCalendar.
    pub(super) async fn holds(&self, calendar: &Listed, from: Timestamp, to: Timestamp) -> Result<Vec<u8>> {
        match self.which {
            Which::Google => google::holds(self, calendar, from, to).await,
            Which::Microsoft => graph::holds(self, calendar, from, to).await,
        }
        .map(String::into_bytes)
    }

    /// The address of `path` below the service's interface, each part of it escaped, with `query`.
    pub(super) fn at(&self, path: &[&str], query: &[(&str, &str)]) -> Url {
        let mut at = self.api.clone();
        if let Ok(mut parts) = at.path_segments_mut() {
            parts.pop_if_empty().extend(path);
        }
        at.query_pairs_mut().extend_pairs(query);
        at
    }

    /// Why nothing is taken of an answer that is not as it should be.
    pub(super) fn unread(&self) -> LumennaError {
        LumennaError::new(format!("{} answered with something {NAME} does not read", self.which.title()))
    }

    /// What is answered at `at`, asked with `headers` beside the sign-in.
    pub(super) async fn ask<T: DeserializeOwned>(&self, at: Url, headers: &[(&str, &str)]) -> Result<T> {
        let title = self.which.title();
        let mut request = self.client.get(at).header(AUTHORIZATION, format!("Bearer {}", self.access)).header(ACCEPT, "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let (status, read) = signin::send(request, title, LARGEST).await?;
        let busy = || LumennaError::new(format!("{title} cannot answer now. Try again later."));
        match status {
            200..300 => serde_json::from_slice(&read).map_err(|_| self.unread()),
            401 => Err(LumennaError::new(format!("{title} has signed this device out: sign in again."))),
            404 => Err(LumennaError::new("it is no longer there")),
            403 => {
                // Both refuse who asks too often so too.
                let why: Refused = serde_json::from_slice(&read).unwrap_or_default();
                let often = why.error.errors.iter().any(|why| why.reason.contains("ateLimit") || why.reason.contains("uota"));
                Err(if often { busy() } else { LumennaError::new(format!("{title} did not let {NAME} see your calendars. Sign in again, and allow all it asks for.")) })
            }
            429 | 500.. => Err(busy()),
            _ => Err(LumennaError::new(format!("{title} did not answer about your calendars"))),
        }
    }

    /// Every page from `first` on, as `next` finds where each page's next is, and `each` takes one. None is
    /// asked for anywhere but of the service, whose alone what it is asked with is.
    pub(super) async fn pages<T: DeserializeOwned>(&self, first: Url, headers: &[(&str, &str)], next: impl Fn(&T, &Url) -> Option<Url>, mut each: impl FnMut(T)) -> Result<()> {
        let mut at = Some(first);
        for _ in 0..MOST_PAGES {
            let Some(page) = at.take_if(|page| page.origin() == self.api.origin()) else { break };
            let answer: T = self.ask(page.clone(), headers).await?;
            at = next(&answer, &page);
            each(answer);
        }
        // Taken in part, the rest would look removed.
        if at.is_none() { Ok(()) } else { Err(LumennaError::new(format!("{} answered with more than {NAME} reads at once", self.which.title()))) }
    }
}

#[cfg(test)]
thread_local! {
    static STAND_IN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn stand_in() -> Option<String> {
    STAND_IN.with_borrow(Clone::clone)
}

/// Where both services are answered for on this device, for an app's own tests: a developer's build alone looks.
#[cfg(all(debug_assertions, not(test)))]
fn stand_in() -> Option<String> {
    std::env::var("LUMENNA_TEST_SIGN_IN").ok().filter(|address| address.starts_with("http://127.0.0.1:"))
}

/// Has both services answered for at `address`, for what this thread asks.
#[cfg(test)]
pub(super) fn answered_at(address: &str) {
    STAND_IN.set(Some(address.trim_end_matches('/').to_owned()));
}
