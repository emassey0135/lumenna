//! What differs when the app runs as an MSIX package, as the Microsoft Store installs it: Windows
//! opens it at sign-in through the package's startup task rather than the Run key, which a
//! package's registry writes never reach, and its notifications are the package's own. Its store
//! is the package's too (`profile::default_directory`), and with it the one-instance lock and
//! the pipe named from its path.

use windows::ApplicationModel::Activation::{ActivationKind, FileActivatedEventArgs, LaunchActivatedEventArgs, ProtocolActivatedEventArgs, ShareTargetActivatedEventArgs};
use windows::ApplicationModel::DataTransfer::StandardDataFormats;
use windows::ApplicationModel::{AppInstance, StartupTask, StartupTaskState};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, Interface};

use crate::profile;

/// The startup task the package's manifest declares (`installer/msix/AppxManifest.xml`).
const STARTUP_TASK: &str = "LumennaAtSignIn";

/// Whether this process runs in a package.
pub fn packaged() -> bool {
    profile::package_family().is_some()
}

/// Whether Windows started this process at sign-in, through the package's startup task: as
/// `--background` does for the Run key, it then opens in the notification area alone.
pub fn started_at_sign_in() -> bool {
    packaged()
        && AppInstance::GetActivatedEventArgs()
            .and_then(|arguments| arguments.Kind())
            .is_ok_and(|kind| kind == ActivationKind::StartupTask)
}

/// What a package's app was started with by Windows rather than on a command line: a Jump
/// List item's arguments (`--launch <id>`), a link into Lumenna, a file to open, or what another app
/// shared, made one of those.
pub fn launched_with() -> Vec<String> {
    if !packaged() {
        return Vec::new();
    }
    let Ok(activated) = AppInstance::GetActivatedEventArgs() else { return Vec::new() };
    if let Ok(link) = activated.cast::<ProtocolActivatedEventArgs>().and_then(|link| link.Uri()).and_then(|uri| uri.RawUri()) {
        return vec![link.to_string_lossy()];
    }
    if let Ok(file) = activated.cast::<FileActivatedEventArgs>().and_then(|opened| opened.Files()).and_then(|files| files.GetAt(0)?.Path()) {
        return vec![file.to_string_lossy()];
    }
    if let Ok(shared) = activated.cast::<ShareTargetActivatedEventArgs>() {
        // Waited for on a thread of its own: this one has the window, and what is shared may come
        // from another program's.
        return std::thread::spawn(move || shared_link(&shared)).join().ok().and_then(Result::ok).into_iter().collect();
    }
    activated
        .cast::<LaunchActivatedEventArgs>()
        .and_then(|launched| launched.Arguments())
        .map(|arguments| arguments.to_string_lossy().split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// What another app shared from the Share sheet, as the link that opens quick add on it; a file's path.
fn shared_link(shared: &ShareTargetActivatedEventArgs) -> windows::core::Result<String> {
    let _apartment = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let operation = shared.ShareOperation()?;
    let data = operation.Data()?;
    let title = data.Properties()?.Title()?.to_string_lossy();
    let holds = |format: windows::core::Result<HSTRING>| format.and_then(|format| data.Contains(&format)).unwrap_or(false);
    if holds(StandardDataFormats::StorageItems()) {
        let file = data.GetStorageItemsAsync()?.join()?.GetAt(0)?.Path()?.to_string_lossy();
        operation.ReportCompleted()?;
        return Ok(file);
    }
    let text = if holds(StandardDataFormats::Text()) { data.GetTextAsync()?.join()?.to_string_lossy() } else { String::new() };
    let address = if holds(StandardDataFormats::WebLink()) { data.GetWebLinkAsync()?.join()?.RawUri()?.to_string_lossy() } else { String::new() };
    // Read whole: the app it came from may go on.
    operation.ReportCompleted()?;
    Ok(lumenna_records::links::capture_link(&title, &text, &address))
}

fn task() -> windows::core::Result<StartupTask> {
    StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK))?.join()
}

/// Whether the startup task opens the app at sign-in.
pub fn opens_at_sign_in() -> bool {
    task()
        .and_then(|task| task.State())
        .is_ok_and(|state| state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy)
}

/// Turns the startup task on or off, or says why Windows would not. Asking can take a moment,
/// so it is asked off the window's thread.
pub fn open_at_sign_in(on: bool) -> Result<(), String> {
    let reason = |error: windows::core::Error| error.message().trim().trim_end_matches('.').to_owned();
    let task = task().map_err(reason)?;
    if !on {
        return task.Disable().map_err(reason);
    }
    match task.RequestEnableAsync().and_then(|asked| asked.join()).map_err(reason)? {
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Ok(()),
        StartupTaskState::DisabledByUser => {
            Err(super::words().startup_apps_off.clone())
        }
        StartupTaskState::DisabledByPolicy => Err(super::words().policy_off.clone()),
        _ => Err(lumenna_app::words::did_not_turn_it_on("Windows")),
    }
}
