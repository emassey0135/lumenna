//! A Claude Desktop extension (`.mcpb`): a zip with a manifest that says how to run `lum mcp`,
//! which Claude Desktop adds, asking first, as the file is opened. The format is MCPB's
//! (github.com/modelcontextprotocol/mcpb, `MANIFEST.md`), manifest version 0.3.
//!
//! Made here for everyone: the Mac and Windows apps' button and `lum mcp bundle` make one that runs
//! the `lum` installed, so it is updated with it, and the release one that carries `lum` itself.
//! Claude Desktop knows an extension by its name and author, so either takes the other's place.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use lumenna_records::claude_desktop as words;
use lumenna_records::{LumennaError, Result};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

/// What tells `lum mcp` to offer the tools that change the store, as `--writes` does: the format
/// passes a check box's value but cannot add a flag only when it is on.
pub const WRITES: &str = "LUMENNA_MCP_WRITES";

/// The extension's file, as Claude Desktop knows it by its ending.
pub const FILE: &str = "Lumenna.mcpb";

/// The check box's name in the manifest.
const ALLOW_CHANGES: &str = "allow_changes";

/// The icon Claude Desktop shows beside it.
const ICON: &[u8] = include_bytes!("../../../apps/gtk/data/icons/hicolor/256x256/apps/dev.emassey0135.Lumenna.png");

/// The `lum` an extension runs.
pub enum Runs {
    /// One already on this computer, by its whole path.
    Installed(PathBuf),
    /// One of its own, inside it: the program for macOS (universal) and the one for Windows. The
    /// format chooses by system and not by processor, so Windows on ARM runs the x64 one.
    Carried {
        /// macOS's `lum`.
        macos: Vec<u8>,
        /// Windows' `lum.exe`.
        windows: Vec<u8>,
    },
}

/// Whether [`WRITES`], as set, allows changes: only by saying so. What a client left as it found it
/// (`${user_config.allow_changes}`, from one that fills in no setting) allows none.
#[must_use]
pub fn allows_changes(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("true" | "1"))
}

/// The `lum` that comes with the program running: beside it, or for a package, its alias. A
/// package's own files are in a folder named for its version, gone at the next update, and only
/// through the alias does `lum` run in the package, over its store.
///
/// # Errors
///
/// If there is none.
pub fn installed_lum() -> Result<PathBuf> {
    let name = format!("lum{}", std::env::consts::EXE_SUFFIX);
    lum_of(|running| running.with_file_name(name))
}

/// [`installed_lum`], for `lum` itself, whatever it was called where it was put.
///
/// # Errors
///
/// If it will not stay where it is.
pub fn this_lum() -> Result<PathBuf> {
    lum_of(|running| running)
}

fn lum_of(beside: impl FnOnce(PathBuf) -> PathBuf) -> Result<PathBuf> {
    let lum = match crate::profile::package_alias(&format!("lum{}", std::env::consts::EXE_SUFFIX)) {
        Some(alias) => alias,
        None => beside(std::env::current_exe().map_err(|error| LumennaError::new(error.to_string()))?),
    };
    staying(lum)
}

/// `lum`, if it is there and will be: an extension names it for good.
fn staying(lum: PathBuf) -> Result<PathBuf> {
    // Where macOS runs an app straight from its download, until the person moves it: a copy gone once
    // the app quits.
    if lum.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Err(LumennaError::new(words::MOVE_THE_APP_FIRST));
    }
    // Not `exists`, which follows an alias to nowhere: it is a link only Windows reads.
    if lum.symlink_metadata().is_err() {
        return Err(LumennaError::new(words::no_lum(&lum.display().to_string())));
    }
    Ok(lum)
}

/// Writes an extension that runs the `lum` installed where another program can read it, for the
/// shell to open with Claude Desktop, and says where. It is left there: Claude Desktop reads it once
/// the person has agreed.
///
/// # Errors
///
/// If there is no `lum`, or it cannot be written.
pub fn write_for_the_app() -> Result<PathBuf> {
    let file = crate::profile::shared_temporary_directory().join(FILE);
    write(&file, &Runs::Installed(installed_lum()?))?;
    Ok(file)
}

/// Writes an extension that runs `runs` to `file`.
///
/// # Errors
///
/// If it cannot be written.
pub fn write(file: &Path, runs: &Runs) -> Result<()> {
    let failed = |error: std::io::Error| LumennaError::new(format!("cannot write {}: {error}", file.display()));
    let made = bundle(runs).map_err(failed)?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    crate::write_whole(file, &made).map_err(failed)
}

/// The extension itself: the zip.
fn bundle(runs: &Runs) -> std::io::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, mode: u32, bytes: &[u8]| -> std::io::Result<()> {
        zip.start_file(name, SimpleFileOptions::default().unix_permissions(mode))?;
        zip.write_all(bytes)
    };
    add("manifest.json", 0o644, &serde_json::to_vec_pretty(&manifest(runs))?)?;
    add("icon.png", 0o644, ICON)?;
    if let Runs::Carried { macos, windows } = runs {
        // Its mode is what makes it a program again once unpacked.
        add("server/lum", 0o755, macos)?;
        add("server/lum.exe", 0o755, windows)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn manifest(runs: &Runs) -> Value {
    let lumenna = lumenna_records::words::metadata();
    let (entry_point, command, platforms) = match runs {
        // Named by its whole path: nothing is in the extension to run.
        Runs::Installed(lum) => {
            let here = if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" };
            let lum = lum.display().to_string();
            (lum.clone(), lum, vec![here])
        }
        Runs::Carried { .. } => ("server/lum".to_owned(), "${__dirname}/server/lum".to_owned(), vec!["darwin", "win32"]),
    };
    let mut config = json!({
        "command": command,
        "args": ["mcp"],
        "env": { WRITES: format!("${{user_config.{ALLOW_CHANGES}}}") },
    });
    if matches!(runs, Runs::Carried { .. }) {
        // The command alone: Claude Desktop takes an override's `env` in place of the whole of it.
        config["platform_overrides"] = json!({ "win32": { "command": "${__dirname}/server/lum.exe" } });
    }
    let tools: Vec<Value> = lumenna_records::assistant::operations()
        .into_iter()
        .filter(|operation| !operation.writes)
        .map(|operation| json!({ "name": operation.id, "description": operation.description }))
        .collect();
    json!({
        "manifest_version": "0.3",
        "name": lumenna.name.to_lowercase(),
        "display_name": lumenna.name,
        "version": lumenna.version,
        "description": lumenna.description,
        "long_description": words::about_the_extension(matches!(runs, Runs::Carried { .. })),
        "author": { "name": lumenna.publisher },
        "homepage": lumenna.homepage,
        "support": lumenna.issues,
        "license": lumenna.licence,
        "icon": "icon.png",
        "server": { "type": "binary", "entry_point": entry_point, "mcp_config": config },
        // What it always has; the rest come once changes are allowed.
        "tools": tools,
        "tools_generated": true,
        "compatibility": { "platforms": platforms },
        "user_config": {
            ALLOW_CHANGES: {
                "type": "boolean",
                "title": words::ALLOW_CHANGES,
                "description": words::ALLOW_CHANGES_HINT,
                "default": false,
                "required": false,
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_allowed_only_by_saying_so() {
        assert!(allows_changes(Some("true")));
        assert!(allows_changes(Some("1")));
        for not in [None, Some(""), Some("false"), Some("0"), Some("${user_config.allow_changes}")] {
            assert!(!allows_changes(not), "{not:?}");
        }
    }

    #[test]
    fn an_extension_that_runs_the_installed_lum_carries_none() {
        let made = bundle(&Runs::Installed(PathBuf::from("/Applications/Lumenna.app/Contents/MacOS/lum"))).unwrap();
        let zip = zip::ZipArchive::new(Cursor::new(made)).unwrap();
        assert_eq!(zip.file_names().filter_map(|name| name.ok()).collect::<Vec<_>>(), ["manifest.json", "icon.png"]);
    }

    #[test]
    fn an_app_run_from_its_download_makes_no_extension_until_it_is_moved() {
        let folder = tempfile::tempdir().unwrap();
        let lum = folder.path().join("AppTranslocation").join("lum");
        std::fs::create_dir_all(lum.parent().unwrap()).unwrap();
        std::fs::write(&lum, "").unwrap();
        assert_eq!(staying(lum).unwrap_err().message(), words::MOVE_THE_APP_FIRST);
        let moved = folder.path().join("lum");
        std::fs::write(&moved, "").unwrap();
        assert_eq!(staying(moved.clone()).unwrap(), moved);
    }

    #[test]
    fn a_program_with_no_lum_beside_it_makes_no_extension() {
        // The tests' own: nothing puts a `lum` in the folder Cargo builds them into.
        let refused = installed_lum().unwrap_err();
        assert!(refused.message().contains("for Claude Desktop to run"), "{}", refused.message());
    }
}
