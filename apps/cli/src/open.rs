//! Opening something outside Lumenna from the command line: a block's meeting, or where it is.
//! What may be opened and the addresses that show a place are the core's.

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

/// Opens a service's page for signing in, whose address is said too: where the browser is on another
/// computer than this, or opens on nobody's screen, it is only that.
pub(crate) fn browse(address: String, _: Option<String>) {
    eprintln!("If your browser does not open, open this in it, on this computer:\n{address}");
    outside_opens(&address);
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
#[cfg(not(windows))]
fn outside_opens(address: &str) -> bool {
    use std::process::{Command, Stdio};

    debug_assert!(outside::opens(address) || address.starts_with("maps:"));
    let mut opener = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
    opener.arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

/// The same of Windows, asked itself: the programs that open an address (`rundll32`, `start`) succeed
/// whether or not anything took it.
#[cfg(windows)]
fn outside_opens(address: &str) -> bool {
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    debug_assert!(outside::opens(address));
    let file: Vec<u16> = address.encode_utf16().chain(Some(0)).collect();
    let mut asked = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Done before it returns, since `lum` ends next, and with no message of Windows' own.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: the address ends in a nul and, like the record holding it, outlives the call. What
    // opens it may be a COM object, which needs COM on this thread; it stays, as `lum` ends next.
    unsafe {
        CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        ShellExecuteExW(&raw mut asked) != 0
    }
}
