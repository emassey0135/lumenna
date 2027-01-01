//! Signing in through the browser (OAuth 2, RFC 6749) as an app that cannot keep a secret does: with
//! a proof made for the one sign-in (PKCE, RFC 7636), so that a code another program on the device
//! catches is no use to it, in the person's own browser and never one of the app's (RFC 8252), which
//! would see what they type.
//!
//! How the browser comes back is the platform's: to a port of this device's own ([`Loopback`]) on a
//! desktop and wherever the browser is on the same device, to an address the system hands the app on a
//! phone and on the web. A device with no browser to come back from (a watch, a braille reader) shows
//! a code to be typed on another ([`Lumenna::begin_with_code`], RFC 8628), where the service has that.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use url::Url;

use super::Secret;
use crate::Lumenna;
use crate::error::{LumennaError, Result};

/// How long before a sign-in runs out it is renewed, so that it does not run out on its way.
const AHEAD: SignedDuration = SignedDuration::from_secs(120);
/// How long an answer is waited for: as long as a browser itself waits, in one.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
const PATIENCE: Duration = Duration::from_secs(30);

/// How many times over what is asked may be sent on.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
const MOST_REDIRECTS: usize = 5;
/// The most of an answer that is read.
const LONGEST: usize = 1 << 20;

/// A service signed in to: what it says of itself, and what it knows Lumenna as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// What a person calls it.
    pub title: String,
    /// Where the person is sent to sign in.
    pub authorize: String,
    /// Where a code is taken for a sign-in, and one renewed.
    pub token: String,
    /// Where a sign-in on another device begins, where it offers that.
    pub device: Option<String>,
    /// What it knows Lumenna as.
    pub client: String,
    /// What some services give an app like this under the name of a secret, and ask to be sent. It is
    /// in every copy of the app, so it is none.
    pub client_secret: Option<String>,
    /// What is asked for, separated by spaces.
    pub scope: String,
    /// What else it wants said where the person is sent, such as `access_type=offline`.
    pub extra: Vec<(String, String)>,
}

impl Service {
    /// This one as it knows Lumenna by `client`, where a sign-in says one: what it calls a secret is that of
    /// the client it gave it to alone.
    fn as_known_to(&self, client: Option<&str>) -> Self {
        match client.filter(|client| *client != self.client) {
            Some(client) => Self { client: client.to_owned(), client_secret: None, ..self.clone() },
            None => self.clone(),
        }
    }
}

/// What signing in gave. Secret, all of it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// What each request is made with.
    pub access: String,
    /// What it is renewed with, where the service gave one.
    pub refresh: Option<String>,
    /// When it runs out, where the service said.
    pub until: Option<Timestamp>,
    /// What the service knew Lumenna as when it was made, which it is renewed as on whatever device: a
    /// service can know the app on a phone apart from one on a computer.
    #[serde(default)]
    pub client: Option<String>,
}

impl fmt::Debug for Grant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Grant").field("until", &self.until).finish_non_exhaustive()
    }
}

/// A sign-in under way: the person is in their browser.
pub struct SigningIn {
    service: Service,
    redirect: String,
    state: String,
    verifier: String,
}

/// A sign-in under way on another device.
pub struct WithCode {
    service: Service,
    device_code: String,
    /// The code the person types there.
    pub code: String,
    /// Where they type it.
    pub address: String,
    every: Duration,
    until: Timestamp,
}

/// What tells a sign-in's own answers from anything else opened at its address.
pub(crate) struct Answers(String);

impl Answers {
    /// Whether `returned` is one.
    pub(super) fn are(&self, returned: &str) -> bool {
        said_to(&self.0, returned).is_some()
    }
}

/// What `returned` says, if it answers what was asked with `state`.
fn said_to(state: &str, returned: &str) -> Option<BTreeMap<String, String>> {
    let said: BTreeMap<String, String> = Url::parse(returned).ok()?.query_pairs().into_owned().collect();
    (said.get("state").map(String::as_str) == Some(state)).then_some(said)
}

/// Randomness as text an address takes as it is.
fn unguessable() -> Result<String> {
    let mut bytes = [0; 32];
    super::fill(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

impl SigningIn {
    /// Begins signing in to `service`, whose browser is sent back to `redirect`.
    ///
    /// # Errors
    ///
    /// If there is no randomness to be had.
    pub fn new(service: Service, redirect: impl Into<String>) -> Result<Self> {
        Ok(Self { service, redirect: redirect.into(), state: unguessable()?, verifier: unguessable()? })
    }

    /// The scheme of the address it comes back to, for a page that comes back to the app.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub(super) fn scheme(&self) -> Option<String> {
        self.redirect.split_once(':').map(|(scheme, _)| scheme.to_owned())
    }

    /// How its answers are known.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub(super) fn answers(&self) -> Answers {
        Answers(self.state.clone())
    }

    /// Where to send the person's browser.
    ///
    /// # Errors
    ///
    /// If the service's address is none.
    pub fn address(&self) -> Result<String> {
        let mut address = checked(&self.service.authorize)?;
        let challenge = URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, self.verifier.as_bytes()));
        address
            .query_pairs_mut()
            .extend_pairs([
                ("response_type", "code"),
                ("client_id", self.service.client.as_str()),
                ("redirect_uri", self.redirect.as_str()),
                ("scope", self.service.scope.as_str()),
                ("state", self.state.as_str()),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
            ])
            .extend_pairs(&self.service.extra);
        Ok(address.into())
    }

    /// What `returned`, an address the browser came to, says, if it is this sign-in's answer: anything
    /// can open that address, so only what this sign-in began is taken.
    fn answered(&self, returned: &str) -> Option<BTreeMap<String, String>> {
        said_to(&self.state, returned)
    }

    /// The code in `returned`, the whole address the browser came back to.
    fn code(&self, returned: &str) -> Result<String> {
        let title = &self.service.title;
        let Some(said) = self.answered(returned) else {
            return Err(LumennaError::new(format!("That is not the answer to this sign-in to {title}. Try again.")));
        };
        match (said.get("code"), said.get("error").map(String::as_str)) {
            (Some(code), None) => Ok(code.clone()),
            (_, Some("access_denied")) => Err(LumennaError::new(format!("{title} was not allowed: nothing was signed in."))),
            _ => Err(refused(title)),
        }
    }
}

fn refused(title: &str) -> LumennaError {
    LumennaError::new(format!("{title} did not sign this device in. Try again."))
}

/// `address`, if what is sent to it is sent to nobody else: over TLS, or to this device itself.
pub(super) fn checked(address: &str) -> Result<Url> {
    let parsed = Url::parse(address).ok().filter(|url| {
        url.scheme() == "https" || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")))
    });
    parsed.ok_or_else(|| LumennaError::new("a sign-in is made over https alone"))
}

/// What a service answers, right or wrong (RFC 6749, 5; RFC 8628, 3).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<Seconds>,
    error: Option<String>,
    device_code: Option<String>,
    user_code: Option<String>,
    #[serde(alias = "verification_url")]
    verification_uri: Option<String>,
    interval: Option<Seconds>,
}

/// A number of seconds, which some services send as text.
#[derive(Clone, Copy)]
struct Seconds(i64);

impl<'de> Deserialize<'de> for Seconds {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(from)?;
        let read = value.as_f64().or_else(|| value.as_str()?.parse().ok());
        // No sign-in lasts a century, whatever a service says.
        read.map(|seconds| Self(seconds.clamp(0.0, 3.2e9) as i64)).ok_or_else(|| serde::de::Error::custom("not a number of seconds"))
    }
}

impl Answer {
    /// What it grants, kept with `held`'s own renewal where it gives no other.
    fn grant(self, held: Option<&Grant>, service: &Service, now: Timestamp) -> Option<Grant> {
        Some(Grant {
            access: self.access_token.filter(|token| !token.is_empty())?,
            refresh: self.refresh_token.filter(|token| !token.is_empty()).or_else(|| held?.refresh.clone()),
            until: self.expires_in.and_then(|seconds| now.checked_add(SignedDuration::from_secs(seconds.0)).ok()),
            client: Some(service.client.clone()),
        })
    }
}

/// Whether what is asked may be sent on to another address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Redirects {
    /// Never: what is asked holds a sign-in, which is the address's alone.
    Refused,
    /// Yes, a few times and never from https to http: what is asked holds nothing but its address.
    Followed,
}

/// What asks a service, as patient as [`PATIENCE`].
#[cfg_attr(all(target_family = "wasm", target_os = "unknown"), expect(unused_variables, reason = "a browser follows them itself"))]
pub(super) fn client(redirects: Redirects) -> Result<reqwest::Client> {
    let failed = |error: &dyn fmt::Display| LumennaError::new(format!("no connection can be made: {error}"));
    let builder = reqwest::Client::builder();
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    let builder = {
        // Another part of the process may have chosen already, which is as good.
        let _ = std::sync::Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
        let policy = match redirects {
            Redirects::Refused => reqwest::redirect::Policy::none(),
            Redirects::Followed => reqwest::redirect::Policy::custom(|attempt| {
                let left_https = attempt.url().scheme() != "https" && attempt.previous().last().is_some_and(|from| from.scheme() == "https");
                if left_https || attempt.previous().len() > MOST_REDIRECTS { attempt.stop() } else { attempt.follow() }
            }),
        };
        builder.timeout(PATIENCE).redirect(policy).user_agent(crate::words::NAME)
    };
    // Android's own certificates are reached only through an app's Java, which this has none of.
    #[cfg(target_os = "android")]
    let builder = {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        builder.tls_backend_preconfigured(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
    };
    builder.build().map_err(|error| failed(&error))
}

/// That `title`, a service, could not be reached.
pub(super) fn unreached(title: &str) -> LumennaError {
    LumennaError::new(format!("{title} could not be reached. Try again when this device is online."))
}

/// Sends `request` to the service `title`, and gives its status and its answer, one longer than
/// `longest` refused as it is read. An error never says what was sent.
pub(super) async fn send(request: reqwest::RequestBuilder, title: &str, longest: usize) -> Result<(u16, Vec<u8>)> {
    send_whole(request, title, longest).await.map(|answer| (answer.status, answer.body))
}

/// An answer whole.
pub(super) struct Whole {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Vec<u8>,
}

/// As [`send`], with the answer's headers.
pub(super) async fn send_whole(request: reqwest::RequestBuilder, title: &str, longest: usize) -> Result<Whole> {
    read_whole(request.send().await.map_err(|_| unreached(title))?, title, longest).await
}

/// Reads what a service answers, up to `longest` bytes.
#[cfg_attr(all(target_family = "wasm", target_os = "unknown"), allow(unused_mut))]
pub(super) async fn read_whole(mut answer: reqwest::Response, title: &str, longest: usize) -> Result<Whole> {
    let (status, headers) = (answer.status().as_u16(), answer.headers().clone());
    let too_long = || LumennaError::new(format!("{title} answered with more than Lumenna reads at once"));
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    let read = {
        let mut read = Vec::new();
        while let Some(part) = answer.chunk().await.map_err(|_| unreached(title))? {
            read.extend_from_slice(&part);
            if read.len() > longest {
                return Err(too_long());
            }
        }
        read
    };
    // A browser gives an answer whole, and holds the tab alone to its size.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    let read = answer.bytes().await.map_err(|_| unreached(title))?.to_vec();
    if read.len() > longest { Err(too_long()) } else { Ok(Whole { status, headers, body: read }) }
}

/// Sends `form` to `address` and reads the answer. An error names the service and never what was sent.
async fn ask(service: &Service, address: &str, form: &[(&str, &str)]) -> Result<Answer> {
    let its = [("client_id", Some(&service.client)), ("client_secret", service.client_secret.as_ref())];
    let its = its.iter().filter_map(|(name, value)| Some((*name, value.as_ref()?.as_str())));
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).extend_pairs(its).finish();
    let request = client(Redirects::Refused)?
        .post(checked(address)?)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(body);
    let (status, read) = send(request, &service.title, LONGEST).await?;
    let failing = status >= 500;
    match serde_json::from_slice::<Answer>(&read) {
        // One that is failing answers only where it says what it refuses.
        Ok(answer) if !failing || answer.error.is_some() => Ok(answer),
        _ => Err(if failing { unreached(&service.title) } else { refused(&service.title) }),
    }
}

impl Lumenna {
    /// Finishes `signing`, whose browser came back to `returned`, and gives what it was granted, for
    /// [`add_account`](Lumenna::add_account).
    ///
    /// # Errors
    ///
    /// If the person did not allow it, that is not this sign-in's answer, or the service cannot be
    /// reached or refuses.
    pub async fn finish_sign_in(&self, signing: SigningIn, returned: &str) -> Result<Secret> {
        let code = signing.code(returned)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", signing.redirect.as_str()),
            ("code_verifier", signing.verifier.as_str()),
        ];
        let answer = ask(&signing.service, &signing.service.token, &form).await?;
        answer.grant(None, &signing.service, lumenna_core::time::now()).map(Secret::SignIn).ok_or_else(|| refused(&signing.service.title))
    }

    /// Begins a sign-in to `service` that is made on another device, with a code.
    ///
    /// # Errors
    ///
    /// If the service offers none, cannot be reached or refuses.
    pub async fn begin_with_code(&self, service: Service) -> Result<WithCode> {
        let none = || LumennaError::new(format!("{} can only be signed in to on a device with a browser.", service.title));
        let address = service.device.as_deref().ok_or_else(none)?;
        let answer = ask(&service, address, &[("scope", &service.scope)]).await?;
        let (Some(device_code), Some(code), Some(address)) = (answer.device_code, answer.user_code, answer.verification_uri) else {
            return Err(refused(&service.title));
        };
        // Shown to the person, or opened for them.
        let address = checked(&address).map_err(|_| refused(&service.title))?.into();
        let lasts = SignedDuration::from_secs(answer.expires_in.map_or(600, |seconds| seconds.0));
        Ok(WithCode {
            device_code,
            code,
            address,
            every: Duration::from_secs(answer.interval.map_or(5, |seconds| seconds.0).max(1).unsigned_abs()),
            until: lumenna_core::time::now().checked_add(lasts).unwrap_or(Timestamp::MAX),
            service,
        })
    }

    /// Waits until the person has typed the code of `waiting`, and gives what was granted. Dropped, it
    /// is given up.
    ///
    /// # Errors
    ///
    /// If they did not allow it, the code ran out, or the service refuses.
    pub async fn finish_with_code(&self, mut waiting: WithCode) -> Result<Secret> {
        let title = waiting.service.title.clone();
        loop {
            // Never asked sooner than the service says, so not at all where the code runs out first.
            let left = Duration::try_from(waiting.until.duration_since(lumenna_core::time::now())).unwrap_or_default();
            n0_future::time::sleep(waiting.every.min(left)).await;
            // Slept past it too, as on a device that was itself asleep.
            if left <= waiting.every || lumenna_core::time::now() >= waiting.until {
                break;
            }
            let form = [("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", waiting.device_code.as_str())];
            // Offline for a moment is no answer: it is asked again until the code runs out.
            let Ok(answer) = ask(&waiting.service, &waiting.service.token, &form).await else { continue };
            match answer.error.as_deref() {
                None => return answer.grant(None, &waiting.service, lumenna_core::time::now()).map(Secret::SignIn).ok_or_else(|| refused(&title)),
                Some("authorization_pending") => {}
                Some("slow_down") => waiting.every += Duration::from_secs(5),
                Some("access_denied") => return Err(LumennaError::new(format!("{title} was not allowed: nothing was signed in."))),
                Some("expired_token") => break,
                Some(_) => return Err(refused(&title)),
            }
        }
        Err(LumennaError::new(format!("The code for {title} ran out. Try again.")))
    }

    /// What to ask `service` with, for the account `id`: its token, or its sign-in's, renewed first where
    /// that is about to run out. One process on the device renews at a time, since most services take
    /// back what a renewal was made with, and one made with it again signs the person out.
    ///
    /// # Errors
    ///
    /// If it cannot be opened or renewed: the sentence says whether to sign in again.
    pub async fn account_access(&self, id: &str, service: &Service) -> Result<String> {
        let ends = |grant: &Grant, ahead| grant.until.is_some_and(|until| until.duration_since(lumenna_core::time::now()) <= ahead);
        let mut turn = None;
        loop {
            let (was, secret) = self.account_as_kept(id, &service.title)?;
            let grant = match secret {
                Secret::Token(token) | Secret::Address(token) | Secret::Password { password: token, .. } => return Ok(token),
                Secret::SignIn(grant) if !ends(&grant, AHEAD) => return Ok(grant.access),
                Secret::SignIn(grant) => grant,
                Secret::Here => return Err(super::none_such()),
            };
            // Good for a moment yet, which is what there is where it cannot be renewed now.
            let good = || !ends(&grant, SignedDuration::ZERO);
            if good() && grant.refresh.is_none() {
                return Ok(grant.access);
            }
            if turn.is_none() {
                // Read again once it is this one's turn: whoever had it may have renewed it.
                turn = Some(self.turn_to_renew().await?);
                continue;
            }
            let again = || LumennaError::new(format!("{} has signed this device out: sign in again.", service.title));
            let later = || LumennaError::new(format!("{} cannot renew this sign-in now. Try again later.", service.title));
            let refresh = grant.refresh.as_deref().ok_or_else(again)?;
            let service = &service.as_known_to(grant.client.as_deref());
            let answer = match ask(service, &service.token, &[("grant_type", "refresh_token"), ("refresh_token", refresh)]).await {
                Err(_) if good() => return Ok(grant.access),
                answer => answer?,
            };
            if answer.error.is_some() {
                // A service that is only busy says so in words of its own, and is asked again next time.
                let over = matches!(answer.error.as_deref(), Some("invalid_grant" | "invalid_client" | "unauthorized_client"));
                return if over {
                    Err(again())
                } else if good() {
                    Ok(grant.access)
                } else {
                    Err(later())
                };
            }
            let renewed = match answer.grant(Some(&grant), service, lumenna_core::time::now()) {
                Some(renewed) => renewed,
                None if good() => return Ok(grant.access),
                None => return Err(later()),
            };
            let access = renewed.access.clone();
            // Signed in again meanwhile, or taken away: what the person did stands, and is read again.
            if self.renew_account(id, &was, &Secret::SignIn(renewed))? {
                return Ok(access);
            }
        }
    }

    /// Waits for this process's turn to renew a sign-in, which lasts as long as what is given does.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    async fn turn_to_renew(&self) -> Result<std::fs::File> {
        let mut options = std::fs::OpenOptions::new();
        let file = options.create(true).truncate(false).write(true).open(self.directory.join("accounts.lock"))?;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                // No longer than the other can wait for its answer, so it is never held for good.
                Err(std::fs::TryLockError::WouldBlock) => n0_future::time::sleep(Duration::from_millis(100)).await,
                Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }

    /// The one tab that has the store open is the only one there is, so the turns are its own.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    async fn turn_to_renew(&self) -> Result<tokio::sync::MutexGuard<'static, ()>> {
        static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        Ok(TURN.lock().await)
    }
}

/// A port of this device's own for the browser to come back to (RFC 8252, 7.3), open only while a
/// person signs in and reachable from this device alone.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub struct Loopback {
    listener: tokio::net::TcpListener,
    /// Where the service is to send the browser: [`SigningIn::new`]'s `redirect`.
    pub redirect: String,
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Loopback {
    /// Opens one, which the service has the browser come back to as `host`: `127.0.0.1`, or `localhost`
    /// where that is what it knows.
    ///
    /// # Errors
    ///
    /// If the system gives no port.
    pub async fn open(host: &str) -> Result<Self> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let redirect = format!("http://{host}:{}", listener.local_addr()?.port());
        Ok(Self { listener, redirect })
    }

    /// Waits for the browser to come back from `signing`, tells the person there that they can close
    /// it, and gives the whole address it came to. Dropped, it is given up.
    ///
    /// # Errors
    ///
    /// If the system takes the port away.
    pub async fn returned(&self, signing: &SigningIn) -> Result<String> {
        use n0_future::StreamExt as _;

        // Together, and none for long: a browser opens connections it says nothing on.
        let mut answering = n0_future::FuturesUnordered::new();
        loop {
            tokio::select! {
                came = self.listener.accept() => {
                    answering.push(tokio::time::timeout(Duration::from_secs(5), self.answer(came?.0, signing)));
                }
                Some(answered) = answering.next() => if let Ok(Ok(Some(returned))) = answered {
                    return Ok(returned);
                },
            }
        }
    }

    /// Answers one request, and gives where it came to if it is the one waited for.
    async fn answer(&self, mut stream: tokio::net::TcpStream, signing: &SigningIn) -> std::io::Result<Option<String>> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut read = Vec::new();
        while !read.windows(4).any(|end| end == b"\r\n\r\n") {
            let mut part = [0; 4096];
            let count = stream.read(&mut part).await?;
            if count == 0 || read.len() > 64 * 1024 {
                return Ok(None);
            }
            read.extend_from_slice(&part[..count]);
        }
        let text = String::from_utf8_lossy(&read);
        let mut line = text.lines().next().unwrap_or_default().split(' ');
        let returned = match (line.next(), line.next()) {
            (Some("GET"), Some(path)) => path.starts_with('/').then(|| format!("{}{path}", self.redirect)),
            _ => None,
        };
        // Whatever else a page or a program on this device asks of the port is told nothing.
        let returned = returned.filter(|returned| signing.answered(returned).is_some());
        let (status, page) = match &returned {
            Some(returned) if signing.code(returned).is_ok() => ("200 OK", page("Go back to Lumenna", "You can close this page and go back to Lumenna.")),
            Some(_) => ("200 OK", page("Not signed in", "Nothing was signed in. You can close this page and go back to Lumenna.")),
            None => ("404 Not Found", page("Nothing here", "There is nothing here.")),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n",
            page.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(page.as_bytes()).await?;
        stream.shutdown().await?;
        Ok(returned)
    }
}

/// A page that says one thing, in the browser's own light or dark.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn page(title: &str, says: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title></head><body><main><h1>{title}</h1><p>{says}</p></main></body></html>"
    )
}
