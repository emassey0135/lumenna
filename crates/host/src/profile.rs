//! Where the store lives, for `lum` and the resident apps alike, and how a resident app was
//! started.

use std::path::PathBuf;

/// What the app was started with.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// `--profile <directory>`: a store other than the usual one, as `lum --profile` takes.
    pub profile: Option<PathBuf>,
    /// `--background`: start in the notification area without showing the window — how it is
    /// started at sign-in.
    pub background: bool,
    /// `--no-shortcuts`: leave the shortcuts from anywhere to another copy — one open on
    /// another profile, or the UI tests', which must not take the person's keys.
    pub no_shortcuts: bool,
    /// `--launch <id>`: a launch shortcut chosen from outside (`lumenna_records::launch`): a
    /// desktop entry's action, a Jump List's task. The app does it as it opens, or a copy already
    /// running does. Or a link into Lumenna (`lumenna_records::links`), as the platform gives one: an
    /// argument by itself. Or a file to open, its whole path ([`file`]).
    pub launch: Option<String>,
}

/// Reads the arguments after the program's name. Anything not understood is ignored, so an
/// older shortcut with an option since removed still starts the app.
pub fn arguments(args: impl IntoIterator<Item = String>) -> Arguments {
    let mut parsed = Arguments::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--background" => parsed.background = true,
            "--no-shortcuts" => parsed.no_shortcuts = true,
            "--profile" => parsed.profile = args.next().map(PathBuf::from),
            "--launch" => parsed.launch = args.next(),
            // Whatever a page put in its link, nothing after it is an argument of ours: Windows makes
            // the command line by pasting the link in, quotation marks and all.
            link if lumenna_records::links::is_link(link) => {
                parsed.launch = Some(link.to_owned());
                break;
            }
            other => {
                if let Some(path) = other.strip_prefix("--profile=") {
                    parsed.profile = Some(PathBuf::from(path));
                } else if let Some(id) = other.strip_prefix("--launch=") {
                    parsed.launch = Some(id.to_owned());
                } else if !other.starts_with('-') && parsed.launch.is_none() {
                    parsed.launch = file(other);
                }
            }
        }
    }
    parsed
}

/// The file `argument` names, by its whole path: one the app was started to open, handed on as a launch
/// is, since a copy already running has a working directory of its own. A desktop may give it as a
/// `file:` address.
fn file(argument: &str) -> Option<String> {
    let path = match argument.get(..5).filter(|scheme| scheme.eq_ignore_ascii_case("file:")) {
        Some(_) => url_path(argument)?,
        None => std::path::absolute(argument).ok()?,
    };
    path.into_os_string().into_string().ok()
}

/// The path a `file:` address on this computer names.
fn url_path(address: &str) -> Option<PathBuf> {
    let rest = &address[5..];
    let path = match rest.strip_prefix("//") {
        Some(rest) => &rest[rest.find('/')?..],
        None => rest,
    };
    let path = lumenna_records::links::decoded(path);
    // "/C:/Users/…"
    let path = if cfg!(windows) { path.trim_start_matches('/').to_owned() } else { path };
    Some(PathBuf::from(path)).filter(|path| path.is_absolute())
}

/// The profile directory: the one named on the command line, else `LUMENNA_PROFILE`, else
/// where `lum` keeps it — the same order of precedence as `lum`'s.
pub fn directory(explicit: Option<PathBuf>) -> Option<PathBuf> {
    explicit
        .or_else(|| std::env::var_os("LUMENNA_PROFILE").filter(|v| !v.is_empty()).map(PathBuf::from))
        .or_else(default_directory)
}

/// Where the store lives when nothing names another: one place for `lum` and the apps, so the
/// app and `lum` on one computer are one device with one store rather than two that would have
/// to pair with each other. The *local* data directory: on Windows the other, Roaming AppData,
/// is copied to a server at every logon on a domain with roaming profiles, carrying the store
/// and its backups off the machine.
pub fn default_directory() -> Option<PathBuf> {
    if let Some(family) = package_family() {
        return packaged_directory(&family);
    }
    directories::ProjectDirs::from("", "", "lumenna").map(|dirs| dirs.data_local_dir().to_path_buf())
}

/// A packaged install's store (the Microsoft Store's MSIX): the package's own folder, named
/// outright. Its writes to AppData land there anyway, while it still believes it writes the
/// usual path; named, the app's one-instance lock and the profile's pipe, which are named from
/// the path, are its own, and an install from the installer beside it on the same PC is
/// another device rather than one fighting this one for a name. `lum`, run through the
/// package's alias, is in the package too, and opens the same store.
fn packaged_directory(family: &str) -> Option<PathBuf> {
    Some(packaged_local(family)?.join("lumenna").join("data"))
}

/// Where a package's writes to the local AppData land, named outright.
fn packaged_local(family: &str) -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.data_local_dir().join("Packages").join(family).join("LocalCache").join("Local"))
}

/// A folder for a file another program is about to read. The usual temporary one, but in a package
/// its own, named outright: it writes there anyway, and another program would look for the file
/// where the package only believes it to be.
#[must_use]
pub fn shared_temporary_directory() -> PathBuf {
    package_family().and_then(|family| packaged_local(&family)).map_or_else(std::env::temp_dir, |local| local.join("Temp"))
}

/// The alias `name` (`lum.exe`) of the package this process runs in, in the folder that holds that
/// package's alone, so no other program's of the same name is run for it; `None` for an ordinary
/// install.
#[must_use]
pub fn package_alias(name: &str) -> Option<PathBuf> {
    let family = package_family()?;
    Some(directories::BaseDirs::new()?.data_local_dir().join("Microsoft").join("WindowsApps").join(family).join(name))
}

/// The package this process runs in (an MSIX's, as the Microsoft Store installs), by its family
/// name; `None` for an ordinary install.
#[cfg(windows)]
#[must_use]
pub fn package_family() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
    let mut length = 0u32;
    // Asked with no buffer, a packaged process is told the length; any other, that it has none.
    if unsafe { GetCurrentPackageFamilyName(&mut length, std::ptr::null_mut()) } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut name = vec![0u16; length as usize];
    if unsafe { GetCurrentPackageFamilyName(&mut length, name.as_mut_ptr()) } != 0 {
        return None;
    }
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]))
}

/// No other system packages an app this way.
#[cfg(not(windows))]
#[must_use]
pub fn package_family() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Arguments {
        arguments(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn nothing_given_is_the_usual_profile_shown() {
        assert_eq!(parse(&[]), Arguments::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_to_open_is_handed_on_by_its_whole_path() {
        assert_eq!(parse(&["/tmp/an invite.ics"]).launch.as_deref(), Some("/tmp/an invite.ics"));
        assert_eq!(parse(&["file:///tmp/an%20invite.ics"]).launch.as_deref(), Some("/tmp/an invite.ics"));
        assert_eq!(parse(&["file://this.computer/tmp/a.ics"]).launch.as_deref(), Some("/tmp/a.ics"));
        let here = std::env::current_dir().unwrap().join("invite.ics");
        assert_eq!(parse(&["--background", "invite.ics"]).launch.as_deref(), here.to_str());
        assert_eq!(parse(&["--since-removed", "--launch", "today", "x.ics"]).launch.as_deref(), Some("today"));
    }

    #[test]
    fn a_profile_can_be_named_either_way() {
        assert_eq!(parse(&["--profile", "D:\\work"]).profile, Some(PathBuf::from("D:\\work")));
        assert_eq!(parse(&["--profile=D:\\work"]).profile, Some(PathBuf::from("D:\\work")));
    }

    #[test]
    fn starting_at_sign_in_is_in_the_background() {
        let parsed = parse(&["--background", "--profile", "D:\\work"]);
        assert!(parsed.background);
        assert_eq!(parsed.profile, Some(PathBuf::from("D:\\work")));
    }

    #[test]
    fn a_copy_can_leave_the_shortcuts_to_another() {
        assert!(parse(&["--no-shortcuts"]).no_shortcuts);
        assert!(!parse(&[]).no_shortcuts, "the shortcuts are taken unless asked not to");
    }

    #[test]
    fn a_launch_shortcut_can_be_named_either_way() {
        assert_eq!(parse(&["--launch", "new-task"]).launch.as_deref(), Some("new-task"));
        assert_eq!(parse(&["--launch=today", "--no-shortcuts"]).launch.as_deref(), Some("today"));
        assert_eq!(parse(&[]).launch, None);
        let link = parse(&["--background", "lumenna://add?text=Buy", "--profile", "elsewhere"]);
        assert_eq!((link.launch.as_deref(), link.background), (Some("lumenna://add?text=Buy"), true));
        assert_eq!(link.profile, None, "a link brings no argument with it");
    }

    #[test]
    fn an_option_not_understood_is_ignored() {
        assert_eq!(parse(&["--minimised"]), Arguments::default());
    }

    #[test]
    fn a_profile_on_the_command_line_wins() {
        assert_eq!(directory(Some(PathBuf::from("D:\\work"))), Some(PathBuf::from("D:\\work")));
    }

    #[test]
    fn a_packaged_install_keeps_its_store_in_its_own_package_folder() {
        let path = packaged_directory("dev.emassey0135.Lumenna_8wekyb3d8bbwe").unwrap();
        assert!(
            path.ends_with(std::path::Path::new("Packages/dev.emassey0135.Lumenna_8wekyb3d8bbwe/LocalCache/Local/lumenna/data")),
            "{}",
            path.display()
        );
    }

    #[test]
    fn a_process_run_outside_a_package_has_no_package() {
        assert_eq!(package_family(), None);
    }
}
