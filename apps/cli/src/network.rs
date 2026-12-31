//! `lum pair`, `lum sync`, `lum daemon run` and `lum device`.
//!
//! The protocol is in `lumenna-sync`; what is here is how a person at a terminal drives it,
//! and how processes on one device share it.
//!
//! # One endpoint per device, decided by a lock
//!
//! Every process on a device is the same device — the key lives in the store — but only one of
//! them may run the endpoint at a time, or two processes would answer for one key. The **sync
//! lock**, an advisory lock on `sync.lock` in the profile, decides which. `lum
//! daemon run` holds it for as long as it runs; `lum sync` takes it for one round when nothing
//! else has it, and otherwise asks the daemon over its socket to sync now.
//!
//! **Pairing needs no lock.** It runs on an endpoint of its own (`lumenna_sync::invite`), so a
//! person can pair from a terminal while the daemon carries on syncing beside it.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use anstream::eprint;
use anstream::eprintln;
use lumenna_app::words::{ThisDevice, device_named};
use lumenna_host::fields::{pairing_match, pairing_note};
use lumenna_host::hooks::Computer;
use lumenna_host::{LumennaError, PairBy, PairingAnswers, PairingStep, Reach, SyncListener, pairing_words, sentence_case};

use crate::api::Response;
use crate::error::{CliError, Result};
use crate::profile::Profile;

pub(crate) const fn network(local_only: bool) -> Reach {
    if local_only { Reach::LocalOnly } else { Reach::Internet }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| CliError::Message(format!("could not start the runtime: {e}")))
}

/// Whether a process on this device holds the sync endpoint — the daemon, usually.
pub(crate) fn endpoint_held(profile: &Profile) -> Result<bool> {
    Ok(profile.endpoint_held()?)
}

/// What another device calls this one until a person names it.
pub(crate) fn default_name() -> String {
    let kind = match platform() {
        "btspeak" => ThisDevice::Device,
        "macos" => ThisDevice::Mac,
        "windows" => ThisDevice::Pc,
        _ => ThisDevice::Computer,
    };
    device_named(&gethostname::gethostname().to_string_lossy(), kind)
}

pub(crate) fn platform() -> &'static str {
    if Path::new("/BTSpeak").exists() { "btspeak" } else { std::env::consts::OS }
}

/// Asks about each pairing's words on a thread of its own, since a line being typed cannot be taken
/// back: the question it was typed for may have gone, the other device's person having said no first.
///
/// That line, whenever it is finished, is then nobody's answer, and only after it are the next
/// words shown.
struct Questions {
    next: mpsc::Sender<(u32, String)>,
    /// How many are still to be answered at the terminal, one that has gone among them.
    open: Arc<AtomicUsize>,
}

impl Questions {
    /// `finishing` is what a yes is answered with: the other device's person has still to say so.
    fn new(answers: Arc<PairingAnswers>, finishing: String) -> Self {
        let (next, asked) = mpsc::channel::<(u32, String)>();
        let open = Arc::new(AtomicUsize::new(0));
        let still_open = Arc::clone(&open);
        std::thread::spawn(move || {
            for (number, question) in asked {
                forget_typed();
                eprint!("{question} Type yes or no: ");
                let mut answer = String::new();
                let read = std::io::stdin().read_line(&mut answer).is_ok();
                let yes = read && matches!(answer.trim().to_lowercase().as_str(), "yes" | "y");
                // Answered to these words or to none: `answer` takes no other's.
                if answers.answer(number, yes) && yes {
                    eprintln!("{finishing}");
                }
                still_open.fetch_sub(1, Ordering::Relaxed);
            }
        });
        Self { next, open }
    }

    fn ask(&self, number: u32, question: String) {
        if self.open.fetch_add(1, Ordering::Relaxed) > 0 {
            eprintln!("Press Enter to see the words of the next device.");
        }
        let _ = self.next.send((number, question));
    }
}

/// Throws away what was typed at the terminal before a question was asked, which answers another or
/// none: a yes typed twice would say yes to the next device's words unseen. What comes from a pipe is
/// left, written there by whoever knows what will be asked.
fn forget_typed() {
    #[cfg(unix)]
    {
        // Refused by anything that is not a terminal.
        let _ = rustix::termios::tcflush(std::io::stdin(), rustix::termios::QueueSelector::IFlush);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{FlushConsoleInputBuffer, GetStdHandle, STD_INPUT_HANDLE};
        // SAFETY: the handle is this process's own standard input; it fails, harmlessly, on one that is
        // not a console.
        unsafe { FlushConsoleInputBuffer(GetStdHandle(STD_INPUT_HANDLE)) };
    }
}

/// The daemon has nothing to redraw when something arrives.
struct Quietly;

impl SyncListener for Quietly {
    fn changed(&self) {}
}

// ---------------------------------------------------------------------------------------
// Pairing and syncing
// ---------------------------------------------------------------------------------------

/// `lum pair`: finds or dials the other device, compares words, and syncs. The code and the
/// question go to standard error, so that standard output stays the response. Control-C is how a
/// terminal gives it up.
pub(crate) fn pair(profile: &Profile, by: PairBy, local_only: bool) -> Result<Response> {
    let words = pairing_words("this device".to_owned(), true);
    let finding = by == PairBy::Find;
    match by {
        PairBy::Find => eprintln!(
            "{}\nIn a terminal there, run `lum pair` too. For a device on another network, use `lum pair --wait`.",
            words.looking
        ),
        PairBy::Join(_) => eprintln!("{}", words.connecting),
        PairBy::Wait => {}
    }
    let answers = Arc::new(PairingAnswers::default());
    let questions = Questions::new(Arc::clone(&answers), words.finishing.clone());
    let tell = |step| match step {
        PairingStep::Code(code) => eprintln!("{}\nIn a terminal there, run:\nlum pair {code}", words.waiting),
        PairingStep::Words { number, words: three } => {
            questions.ask(number, format!("{} {}", pairing_match(&words, &three, finding), sentence_case(words.match_title.clone())));
        }
        PairingStep::Note(note) => eprintln!("{}", pairing_note(&words, &note, finding)),
    };
    Ok(Response::new(profile.pair(by, network(local_only), default_name(), platform().to_owned(), &answers, tell)?))
}

/// `lum sync`: one round with every paired device — on the endpoint the daemon or an app
/// holds, when one does.
pub(crate) fn sync_once(profile: &Profile, local_only: bool) -> Result<Response> {
    match profile.sync_now(network(local_only)) {
        Ok(report) => {
            let response = Response::new(report);
            Ok(if response.announcement().contains("not paired") {
                response.note("`lum pair` pairs one")
            } else {
                response
            })
        }
        // Held, and the holder could not be asked.
        Err(LumennaError::SyncElsewhere { .. }) => Ok(Response::unchanged(
            "another process is running sync for this profile, so it is already syncing; \
             `lum sync status` says how it is going",
        )),
        Err(error) => Err(error.into()),
    }
}

/// What is answering at the profile's address, by what it says it is: `daemon`, an app's
/// name, or nothing.
fn answering(profile: &Profile) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    let mut connection = lumenna_host::endpoint::connect(profile.directory())?;
    connection.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    connection.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n").ok()?;
    let mut line = String::new();
    BufReader::new(connection).read_line(&mut line).ok()?;
    let reply: serde_json::Value = serde_json::from_str(&line).ok()?;
    reply.pointer("/result/process").and_then(|p| p.as_str()).map(ToOwned::to_owned)
}

/// `lum daemon run`: holds the endpoint and keeps this device in sync until stopped,
/// serving the command surface at the profile's address while it does.
pub(crate) fn daemon(profile: &Profile, local_only: bool, pair_token_file: Option<&Path>) -> Result<()> {
    // A second daemon is refused, by a lock of the daemons' own: one still waiting its turn for
    // the endpoint serves nothing that could be asked. An app holding the endpoint is waited
    // for instead, and taken over from when it quits.
    let _daemon = daemon_lock(profile)?;
    if answering(profile).as_deref() == Some("daemon") {
        return Err(CliError::Message("a sync daemon is already running for this profile".to_owned()));
    }
    let service = profile.start_sync(network(local_only), Arc::new(Quietly))?;
    if service.is_running() {
        eprintln!("lum: syncing as {}", profile.sync_status()?.this_device);
    } else {
        eprintln!("lum: another process is syncing this profile; this daemon takes over when it stops");
    }

    // Once paired the file is of no more use, and may have been deleted. One still there is read all the
    // same, which spends it: it must let nobody in should this device be unpaired later.
    if let Some(file) = pair_token_file {
        match std::fs::read_to_string(file) {
            // Asked here, not on the thread that waits: a device already paired spends it by asking,
            // before anything can unpair it.
            Ok(token) => match profile.is_pairing_token_good(&token) {
                Ok(true) => pair_by(token, profile.shared(), network(local_only)),
                Ok(false) => {}
                // One that is no token stops no device from syncing with those it has.
                Err(error) => eprintln!("lum: could not pair by the token in {}: {error}", file.display()),
            },
            Err(_) if profile.devices()?.devices.iter().any(|device| !device.this_device) => {}
            Err(error) => {
                return Err(CliError::Message(format!("could not read the pairing token in {}: {error}", file.display())));
            }
        }
    }

    let host = lumenna_host::rpc::Host {
        process: "daemon".to_owned(),
        device_name: default_name(),
        platform: platform().to_owned(),
        // A round asked of the daemon runs on the endpoint it holds.
        sync: Some({
            let service = Arc::clone(&service);
            Arc::new(move |reach| service.sync_now(reach))
        }),
        // The daemon does it all itself, here and below.
        stands_alone: false,
        hands: Some(Arc::new(Computer)),
        apps: Some(Arc::new(lumenna_ffi::rpc::Apps { platform: platform().to_owned(), keeps_in_sync: None })),
    };
    let shared = profile.shared();
    shared.run_hooks_with(Arc::new(Computer));
    let hooks = shared.start_hooks();
    let holding = Arc::clone(&service);
    let endpoint = lumenna_host::rpc::Endpoint::serve(profile.directory().to_path_buf(), host, move || holding.is_running());

    runtime()?.block_on(async {
        // A resident process takes a backup when one is due, checking hourly.
        let mut hourly = tokio::time::interval(Duration::from_secs(60 * 60));
        hourly.tick().await;
        loop {
            tokio::select! {
                _ = hourly.tick() => crate::durability::back_up_if_due(profile),
                () = stop_requested() => break,
            }
        }
    });
    hooks.stop();
    endpoint.stop();
    service.stop();
    Ok(())
}

/// Pairs with `token` on a thread of its own, beside the daemon, which syncs with the device as soon as
/// it is listed. What stops it is the process ending.
fn pair_by(token: String, lumenna: Arc<lumenna_host::Lumenna>, reach: Reach) {
    std::thread::spawn(move || {
        let me = (default_name(), platform().to_owned());
        let failed = |why: &str| eprintln!("lum: waiting to be paired: {why}");
        match lumenna.pair_by_token(&token, reach, me, &PairingAnswers::default(), failed) {
            Ok(Some(paired)) => eprintln!("lum: {}", paired.announcement),
            Ok(None) => {}
            Err(error) => eprintln!("lum: could not pair by the token: {error}"),
        }
    });
}

/// Leaves the console this process was started in, on Windows, sending what it says to
/// `daemon.log` in the profile: a logon task's console is a window of its own, which
/// would be shown at every logon and stop the daemon when closed. Elsewhere, nothing.
pub(crate) fn detach(profile: &Profile) {
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;

        use windows_sys::Win32::System::Console::{FreeConsole, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

        let log = std::fs::OpenOptions::new().create(true).append(true).open(profile.directory().join("daemon.log"));
        unsafe { FreeConsole() };
        if let Ok(log) = log {
            // Kept open for the rest of the process, as the console was.
            let handle = log.into_raw_handle();
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, handle);
                SetStdHandle(STD_ERROR_HANDLE, handle);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = profile;
}

/// The lock only one sync daemon per profile holds, for as long as it runs.
fn daemon_lock(profile: &Profile) -> Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(profile.directory().join("daemon.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(CliError::Message("a sync daemon is already running for this profile".to_owned()))
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Control-C, or — on Unix — the SIGTERM a service manager sends to stop a daemon.
async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// `lum rpc`: the command surface on stdio, for one client. When the daemon or an app holds
/// this profile's endpoint, it is relayed there, so the client reaches the running process
/// as a client that can open its address does; otherwise this serves it.
pub(crate) fn serve_rpc(profile: &Profile) -> Result<()> {
    if lumenna_host::rpc::relay(profile.directory())? {
        return Ok(());
    }
    let host = lumenna_host::rpc::Host {
        process: "lum rpc".to_owned(),
        device_name: default_name(),
        platform: platform().to_owned(),
        sync: None,
        stands_alone: true,
        hands: Some(Arc::new(Computer)),
        // Nothing else holds the endpoint, or this would have relayed: the client's app keeps
        // the device in sync, once paired, as every app does.
        apps: Some(Arc::new(lumenna_ffi::rpc::Apps { platform: platform().to_owned(), keeps_in_sync: Some(default_name()) })),
    };
    lumenna_host::rpc::serve_streams(
        profile.shared(),
        std::io::BufReader::new(std::io::stdin()),
        Box::new(std::io::stdout()),
        host,
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Status and devices
// ---------------------------------------------------------------------------------------

/// `lum sync status`: how sync is going, as sentences rather than an icon.
pub(crate) fn status(profile: &Profile) -> Result<Response> {
    let response = Response::new(profile.sync_status()?);
    Ok(if response.announcement().starts_with("Not paired") {
        response.note("`lum pair` pairs one")
    } else {
        response
    })
}

/// `lum device list`.
pub(crate) fn list_devices(profile: &Profile) -> Result<Response> {
    Ok(Response::new(profile.devices()?))
}

/// `lum device rename`.
pub(crate) fn rename_device(profile: &Profile, input: &str, name: &str) -> Result<Response> {
    Ok(Response::new(profile.rename_device(input, name)?))
}

/// `lum device unpair`.
pub(crate) fn unpair_device(profile: &Profile, input: &str) -> Result<Response> {
    Ok(Response::new(profile.unpair_device(input)?))
}
