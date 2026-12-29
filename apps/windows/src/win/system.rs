//! What the app asks of Windows beyond its own window: the registry, the clipboard, and the
//! shell's own file dialogs.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW,
    RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
    FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog,
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

/// What Windows starts at sign-in.
pub const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn read_u32(key: &str, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

pub fn write_u32(key: &str, name: &str, value: u32) -> bool {
    let bytes = value.to_le_bytes();
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_DWORD.0,
            Some(bytes.as_ptr().cast()),
            bytes.len() as u32,
        )
    };
    status.is_ok()
}

pub fn read_string(key: &str, name: &str) -> Option<String> {
    let mut size = 0u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().ok()?;
        let mut buffer = vec![0u16; size as usize / 2 + 1];
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
            .ok()
            .ok()?;
        let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..length]))
    }
}

/// Writes a string value, or says why Windows would not.
pub fn write_string(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    };
    status.ok()
}

/// Deletes a value, or says why Windows would not; one that was not there is gone already.
pub fn delete_value(key: &str, name: &str) -> windows::core::Result<()> {
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if status == ERROR_FILE_NOT_FOUND { Ok(()) } else { status.ok() }
}

/// The names of a key's values, none where it is missing.
pub fn value_names(key: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut opened = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_READ, &mut opened) }.is_err() {
        return names;
    }
    // A value's name is at most 16,383 characters.
    let mut buffer = vec![0u16; 16_384];
    for index in 0.. {
        let mut length = buffer.len() as u32;
        let status = unsafe { RegEnumValueW(opened, index, Some(PWSTR(buffer.as_mut_ptr())), &mut length, None, None, None, None) };
        if status.is_err() {
            break;
        }
        names.push(String::from_utf16_lossy(&buffer[..length as usize]));
    }
    unsafe {
        let _ = RegCloseKey(opened);
    }
    names
}

/// Puts text on the clipboard.
pub fn copy(owner: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let copied = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok().is_some_and(|memory| {
            let target = GlobalLock(memory).cast::<u16>();
            if target.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            let _ = GlobalUnlock(memory);
            // The clipboard owns the memory from here.
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))).is_ok()
        });
        let _ = CloseClipboard();
        copied
    }
}

/// The path a dialog chose.
fn chosen(dialog: &IFileDialog, owner: HWND) -> Option<PathBuf> {
    unsafe {
        // Cancelled is an error here, and so is anything else that stopped it: no path.
        dialog.Show(Some(owner)).ok()?;
        let item: IShellItem = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        path.map(PathBuf::from)
    }
}

/// Starts a dialog in `folder`, when there is one.
fn start_in(dialog: &IFileDialog, folder: Option<&Path>) {
    if let Some(folder) = folder {
        unsafe {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder.as_os_str()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
    }
}

/// Opens `address` with what the person has for it, their browser or the app that calls: whether
/// Windows had something. The core made it, a web address or a number, never a file or a program.
pub fn open_outside(address: &str) -> bool {
    let address = HSTRING::from(address);
    let done = unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL) };
    // Its answer is a handle in name alone: more than 32 is done.
    done.0 as usize > 32
}

/// Opens `file` with Claude Desktop: whether it is here. By its program, since it registers no file
/// type: its package's alias, in the folder of that package's alone, or the installed one's, which is
/// what opens its `claude:` links.
pub fn open_with_claude_desktop(file: &str) -> bool {
    let alias = std::env::var_os("LOCALAPPDATA")
        .map(|local| Path::new(&local).join(r"Microsoft\WindowsApps\Claude_pzs8sxrjxfjjc\claude-desktop.exe"))
        // A link only Windows reads, so not `exists`, which follows it.
        .filter(|alias| alias.symlink_metadata().is_ok());
    let Some(program) = alias.or_else(|| opens_links(w!("claude"))) else { return false };
    let (program, file) = (HSTRING::from(program.as_path()), HSTRING::from(format!("\"{file}\"")));
    let done = unsafe { ShellExecuteW(None, w!("open"), &program, &file, None, SW_SHOWNORMAL) };
    done.0 as usize > 32
}

/// The program that opens links of `scheme`, if one does.
fn opens_links(scheme: PCWSTR) -> Option<PathBuf> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    let found = unsafe {
        AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, scheme, w!("open"), Some(PWSTR(path.as_mut_ptr())), &mut length)
    };
    // Its length counts the null at its end.
    found.is_ok().then(|| PathBuf::from(String::from_utf16_lossy(&path[..(length as usize).saturating_sub(1)])))
}

/// Asks for a folder: where backups go.
pub fn choose_folder(owner: HWND, title: &str, start: Option<&Path>) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let dialog: IFileDialog = dialog.cast().ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        start_in(&dialog, start);
        chosen(&dialog, owner)
    }
}

/// Asks for a file to open. `types` are `(name, pattern)`: `("Lumenna exports and backups",
/// "*.json;*.lumbak")`.
pub fn open_file(owner: HWND, title: &str, types: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let dialog: IFileDialog = dialog.cast().ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        set_types(&dialog, types)?;
        chosen(&dialog, owner)
    }
}

/// Asks where to save a file, offering `name`; the dialog asks before replacing one.
pub fn save_file(owner: HWND, title: &str, name: &str, types: &[(&str, &str)]) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let dialog: IFileDialog = dialog.cast().ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        set_types(&dialog, types)?;
        chosen(&dialog, owner)
    }
}

fn set_types(dialog: &IFileDialog, types: &[(&str, &str)]) -> Option<()> {
    if types.is_empty() {
        return Some(());
    }
    let strings: Vec<(HSTRING, HSTRING)> = types.iter().map(|(n, p)| (HSTRING::from(*n), HSTRING::from(*p))).collect();
    let specs: Vec<COMDLG_FILTERSPEC> = strings
        .iter()
        .map(|(name, pattern)| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) })
        .collect();
    unsafe { dialog.SetFileTypes(&specs).ok() }
}

/// What this PC is called, to name it to another device when pairing.
pub fn computer_name() -> String {
    lumenna_app::words::device_named(&std::env::var("COMPUTERNAME").unwrap_or_default(), lumenna_app::words::ThisDevice::Pc)
}
