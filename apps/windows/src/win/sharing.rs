//! Windows' own Share sheet, for a file for somebody else: an event, which an email or a message
//! carries and every calendar opens. An ordinary window has it through an interface of its own
//! (`IDataTransferManagerInterop`), packaged or not.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::Collections::{IIterable, IVectorView};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFolder};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{AgileReference, HSTRING, Interface};

thread_local! {
    /// What answers the sheet now, so that the next file's takes its place.
    static ANSWERING: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

/// Shows the Share sheet over `owner` with `file`, or says that it could not.
pub fn share(owner: HWND, file: &lumenna_app::SaveFile) -> windows::core::Result<()> {
    let path = written(file)?;
    let held = held_in(path.parent().unwrap_or(&path))?;
    let title = HSTRING::from(path.file_stem().unwrap_or_default());

    let interop: IDataTransferManagerInterop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    let manager: DataTransferManager = unsafe { interop.GetForWindow(owner)? };
    let answer = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_, asked| {
        if let Some(asked) = asked.as_ref() {
            let data = asked.Request()?.Data()?;
            data.Properties()?.SetTitle(&title)?;
            data.SetStorageItemsReadOnly(&held.resolve()?.cast::<IIterable<IStorageItem>>()?)?;
        }
        Ok(())
    });
    let token = manager.DataRequested(&answer)?;
    if let Some((before, token)) = ANSWERING.replace(Some((manager, token))) {
        before.RemoveDataRequested(token)?;
    }
    unsafe { interop.ShowShareUIForWindow(owner) }
}

/// Writes `file` in a folder of its own, to go by its own name. Whoever takes it reads it when they like, so
/// it is left for Windows to clear with the rest of the temporary files.
pub fn written(file: &lumenna_app::SaveFile) -> std::io::Result<PathBuf> {
    let began = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let folder = std::env::temp_dir().join("Lumenna").join(began.as_nanos().to_string());
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(&file.name);
    std::fs::write(&path, &file.bytes)?;
    Ok(path)
}

/// What `folder` holds, as the sheet takes files. Waited for on a thread of its own, as this one has the
/// window.
fn held_in(folder: &Path) -> windows::core::Result<AgileReference<IVectorView<IStorageItem>>> {
    let folder = HSTRING::from(folder);
    let found = std::thread::spawn(move || {
        let _apartment = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        AgileReference::new(&StorageFolder::GetFolderFromPathAsync(&folder)?.join()?.GetItemsAsyncOverloadDefaultStartAndCount()?.join()?)
    });
    found.join().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_FAIL.into()))
}
