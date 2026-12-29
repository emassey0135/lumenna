//! Opening something outside Lumenna from the command line: a block's meeting, or where it is.
//! What may be opened and the addresses that show a place are the core's.

use std::process::{Command, Stdio};

use lumenna_core::outside;
use lumenna_host::{ActionKind, Subject};
use lumenna_records::maps::{Maps, map_links, no_map, no_opener};

use crate::api::Response;
use crate::error::{CliError, Result};
use crate::profile::Profile;

/// Opens what `kind` (`Join`, `OpenPlace`) opens of the block `id`, on the day it names, or with
/// `print` only says the address.
pub(crate) fn block(profile: &Profile, id: &str, kind: ActionKind, print: bool) -> Result<Response> {
    let id = profile.row(id, "block")?;
    let given = profile
        .actions_of(Subject::Block, &id)?
        .into_iter()
        .find(|action| action.kind == kind)
        .and_then(|action| action.other)
        .ok_or_else(|| CliError::Message(if kind == ActionKind::Join { "that block has no link to join" } else { "that block has no place" }.to_owned()))?;
    let (addresses, unopened) = if kind == ActionKind::Join {
        (vec![given.clone()], no_opener(&given))
    } else {
        (map_links(&given, maps()), no_map(&given))
    };
    if print {
        return Ok(Response::unchanged(addresses.first().cloned().unwrap_or_default()));
    }
    match addresses.iter().find(|address| outside_opens(address)) {
        Some(address) => Ok(Response::unchanged(format!("Opened {address}"))),
        None => Err(CliError::Message(unopened)),
    }
}

const fn maps() -> Maps {
    if cfg!(target_os = "macos") {
        Maps::Apple
    } else if cfg!(windows) {
        Maps::Web
    } else {
        Maps::Gnome
    }
}

/// Whether the system had something for `address`. Handed over as one argument to the system's own
/// opener, never through a shell, which would read an address's `&` as its own.
fn outside_opens(address: &str) -> bool {
    debug_assert!(outside::opens(address) || address.starts_with("maps:"));
    let mut opener = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut handler = Command::new("rundll32");
        handler.arg("url.dll,FileProtocolHandler");
        handler
    } else {
        Command::new("xdg-open")
    };
    opener.arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}
