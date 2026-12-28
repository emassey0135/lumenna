//! `lum pair`, `lum sync`, `lum sync-daemon` and `lum device`.
//!
//! The protocol is in `lumenna-sync`; what is here is how a person at a terminal drives it,
//! and how processes on one device share it.
//!
//! # One endpoint per device, decided by a lock
//!
//! Every process on a device is the same device — the key lives in the store — but only one of
//! them may run the endpoint at a time, or two processes would answer for one key. The **sync
//! lock**, an advisory lock on `sync.lock` in the profile, decides which. `lum
//! sync-daemon` holds it for as long as it runs; `lum sync` takes it for one round when nothing
//! else has it, and otherwise asks the daemon over its socket to sync now.
//!
//! **Pairing needs no lock.** It runs on an endpoint of its own (`lumenna_sync::invite`), so a
//! person can pair from a terminal while the daemon carries on syncing beside it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anstream::eprint;
use anstream::eprintln;
use lumenna_app::words::{ThisDevice, device_named};
use lumenna_host::fields::pairing_note;
use lumenna_host::{LumennaError, PairBy, PairingNote, PairingPrompt, Reach, SyncListener, pairing_words};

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

/// Pairing at a terminal: the code and the question go to standard error, so that standard
/// output stays the response.
struct TerminalPrompt {
    name: String,
    finding: bool,
}

impl PairingPrompt for TerminalPrompt {
    fn show_code(&self, code: String) {
        eprintln!(
            "Waiting to pair, as {}, with a device that has this code. In Lumenna there, enter it \
             where you pair a device, or run:\nlum pair {code}",
            self.name
        );
    }

    fn confirm(&self, words: Vec<String>) -> bool {
        eprintln!("The words are: {}.", words.join(", "));
        if self.finding {
            eprintln!("If your other device shows others or none, say no, and this one looks again.");
        }
        eprint!("Do the same three words show on the other device? Type yes or no: ");
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).is_err() {
            return false;
        }
        matches!(answer.trim().to_lowercase().as_str(), "yes" | "y")
    }

    fn note(&self, note: PairingNote) {
        eprintln!("{}", pairing_note(&pairing_words("this device".to_owned(), true), &note, self.finding));
    }

    fn is_cancelled(&self) -> bool {
        // Control-C ends the process, which is how a terminal cancels.
        false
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

/// `lum pair`: finds or dials the other device, compares words, and syncs.
pub(crate) fn pair(profile: &Profile, by: PairBy, local_only: bool) -> Result<Response> {
    let name = default_name();
    match by {
        PairBy::Find => eprintln!(
            "Looking for a device on this network, as {name}. Run `lum pair` on the other one too, \
             or have Lumenna there look for a device. For one on another network, use `lum pair --wait`."
        ),
        PairBy::Join(_) => eprintln!("Connecting to the other device..."),
        PairBy::Wait => {}
    }
    let prompt = Arc::new(TerminalPrompt { name: name.clone(), finding: by == PairBy::Find });
    Ok(Response::new(profile.pair(
        by,
        network(local_only),
        name,
        platform().to_owned(),
        prompt,
    )?))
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

/// `lum sync-daemon`: holds the endpoint and keeps this device in sync until stopped,
/// serving the command surface at the profile's address while it does.
pub(crate) fn daemon(profile: &Profile, local_only: bool) -> Result<()> {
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

    let host = lumenna_host::rpc::Host {
        process: "daemon".to_owned(),
        device_name: default_name(),
        platform: platform().to_owned(),
        // A round asked of the daemon runs on the endpoint it holds.
        sync: Some({
            let service = Arc::clone(&service);
            Arc::new(move |reach| service.sync_now(reach))
        }),
        // The daemon takes them itself, below.
        backups: false,
        apps: Some(Arc::new(lumenna_ffi::rpc::Apps { platform: platform().to_owned(), keeps_in_sync: None })),
    };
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
    endpoint.stop();
    service.stop();
    Ok(())
}

/// Leaves the console this process was started in, on Windows, sending what it says to
/// `sync-daemon.log` in the profile: a logon task's console is a window of its own, which
/// would be shown at every logon and stop the daemon when closed. Elsewhere, nothing.
pub(crate) fn detach(profile: &Profile) {
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;

        use windows_sys::Win32::System::Console::{FreeConsole, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

        let log = std::fs::OpenOptions::new().create(true).append(true).open(profile.directory().join("sync-daemon.log"));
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
        // Something that stays running, so it takes the backup when one is due.
        backups: true,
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
