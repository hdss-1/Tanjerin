use std::{
    env, fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    slice,
};

use windows::{
    core::{implement, w, Error, BOOL, HSTRING, PCWSTR},
    ApplicationModel::DataTransfer::{DataPackage, DataRequestedEventArgs, DataTransferManager},
    Foundation::TypedEventHandler,
    Storage::{IStorageItem, StorageFile, StorageFolder},
    Win32::{
        Foundation::{
            GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HANDLE,
            HGLOBAL, HWND,
        },
        System::Registry::{
            RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            REG_SZ,
        },
        System::WinRT::RoGetActivationFactory,
        System::{
            Com::{
                CoCreateInstance, CoTaskMemFree, IDataObject, IPersistFile, CLSCTX_INPROC_SERVER,
            },
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            Ole::{
                DoDragDrop, IDropSource, IDropSource_Impl, CF_HDROP, CF_UNICODETEXT, DROPEFFECT,
                DROPEFFECT_COPY,
            },
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{
            FileOpenDialog, IDataTransferManagerInterop, IFileDialog, ILFree, IShellLinkW,
            SHCreateDataObject, SHParseDisplayName, ShellLink, DROPFILES, FOS_PICKFOLDERS,
            SIGDN_FILESYSPATH,
        },
    },
};

use windows::core::Interface;
use windows_collections::IVectorView;
use windows_future::IAsyncOperation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    CopyPath,
    Copy,
    Terminal,
    Move,
    Share,
    Shelf,
    Zip,
    Tar,
    Gzip,
}

impl FileAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CopyPath => "COPY PATH",
            Self::Copy => "COPY",
            Self::Terminal => "TERMINAL",
            Self::Move => "MOVE",
            Self::Share => "SHARE",
            Self::Shelf => "SHELF",
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::Gzip => "GZIP",
        }
    }
}

#[implement(IDropSource)]
struct ShelfDropSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for ShelfDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        escape_pressed: BOOL,
        key_state: MODIFIERKEYS_FLAGS,
    ) -> windows::core::HRESULT {
        if escape_pressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (key_state.0 & MK_LBUTTON.0) == 0 {
            DRAGDROP_S_DROP
        } else {
            windows::core::HRESULT(0)
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> windows::core::HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Starts a native OLE drag-out for the supplied local paths. The shell data
/// object owns references to the source files; this function never moves or
/// deletes them and advertises COPY only.
pub fn drag_out_paths(paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;
    let mut pidls = Vec::with_capacity(paths.len());
    for path in paths {
        let wide = wide_path(path);
        let mut pidl = std::ptr::null_mut();
        let parsed = unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None) };
        if let Err(error) = parsed {
            for previous in &pidls {
                unsafe { ILFree(Some(*previous)) };
            }
            return Err(error_text(&error));
        }
        pidls.push(pidl as *const _);
    }
    let result = unsafe {
        let data_object: IDataObject = match SHCreateDataObject(None, Some(&pidls), None) {
            Ok(data_object) => data_object,
            Err(error) => {
                for pidl in &pidls {
                    ILFree(Some(*pidl));
                }
                return Err(error_text(&error));
            }
        };
        let drop_source: IDropSource = ShelfDropSource.into();
        let mut effect = DROPEFFECT_COPY;
        let status = DoDragDrop(&data_object, &drop_source, DROPEFFECT_COPY, &mut effect);
        if status.is_ok() {
            Ok(())
        } else {
            Err(format!("OLE drag-out failed: 0x{:08X}", status.0 as u32))
        }
    };
    for pidl in pidls {
        unsafe { ILFree(Some(pidl)) };
    }
    result
}

/// Opens the Windows Share UI with the dropped files as real StorageItems.
///
/// The registration is kept on the current OLE/UI thread because the
/// DataTransferManager is apartment-bound. A new invocation replaces the
/// previous handler for this thread, so repeated drops do not accumulate
/// stale handlers or share the wrong file list.
pub fn share_paths(owner: HWND, paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;
    let storage_items = paths
        .iter()
        .map(|path| storage_item_from_path(path))
        .collect::<Result<Vec<_>, _>>()?;
    let items: IVectorView<IStorageItem> =
        IVectorView::from(storage_items.into_iter().map(Some).collect::<Vec<_>>());
    let package = DataPackage::new().map_err(|error| error_text(&error))?;
    package
        .SetStorageItems(&items, true)
        .map_err(|error| error_text(&error))?;
    package
        .Properties()
        .and_then(|properties| properties.SetTitle(&HSTRING::from("Share with Tanjerin")))
        .map_err(|error| error_text(&error))?;

    thread_local! {
        static SHARE_REGISTRATION: std::cell::RefCell<Option<(DataTransferManager, i64)>> =
            const { std::cell::RefCell::new(None) };
    }

    let manager: DataTransferManager = unsafe {
        let class_name = HSTRING::from("Windows.ApplicationModel.DataTransfer.DataTransferManager");
        let interop: IDataTransferManagerInterop =
            RoGetActivationFactory(&class_name).map_err(|error| error_text(&error))?;
        interop
            .GetForWindow(owner)
            .map_err(|error| error_text(&error))?
    };
    SHARE_REGISTRATION.with(|registration| {
        let mut registration = registration.borrow_mut();
        if let Some((old_manager, token)) = registration.take() {
            let _ = old_manager.RemoveDataRequested(token);
        }
        let package_for_handler = package.clone();
        let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
            move |_sender, args| {
                let request = args.ok()?.Request()?;
                let package = package_for_handler.clone();
                request.SetData(&package)
            },
        );
        let token = manager
            .DataRequested(&handler)
            .map_err(|error| error_text(&error))?;
        unsafe {
            let class_name =
                HSTRING::from("Windows.ApplicationModel.DataTransfer.DataTransferManager");
            let interop: IDataTransferManagerInterop =
                RoGetActivationFactory(&class_name).map_err(|error| error_text(&error))?;
            interop
                .ShowShareUIForWindow(owner)
                .map_err(|error| error_text(&error))?;
        }
        *registration = Some((manager, token));
        Ok(())
    })
}

fn storage_item_from_path(path: &Path) -> Result<IStorageItem, String> {
    if path.as_os_str().is_empty() {
        return Err("Path is empty".to_string());
    }
    let is_directory = path.is_dir();
    let path = HSTRING::from(path.as_os_str().to_string_lossy().as_ref());
    if is_directory {
        let operation: IAsyncOperation<StorageFolder> =
            StorageFolder::GetFolderFromPathAsync(&path).map_err(|error| error_text(&error))?;
        let folder = operation.join().map_err(|error| error_text(&error))?;
        folder
            .cast::<IStorageItem>()
            .map_err(|error| error_text(&error))
    } else {
        let operation: IAsyncOperation<StorageFile> =
            StorageFile::GetFileFromPathAsync(&path).map_err(|error| error_text(&error))?;
        let file = operation.join().map_err(|error| error_text(&error))?;
        file.cast::<IStorageItem>()
            .map_err(|error| error_text(&error))
    }
}

pub fn copy_paths_as_text(paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;
    let mut text = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\r\n");
    text.push_str("\r\n");
    let mut utf16 = text.encode_utf16().collect::<Vec<_>>();
    utf16.push(0);

    let hglobal = allocate_and_copy(&utf16)?;
    set_clipboard(CF_UNICODETEXT.0 as u32, hglobal)
}

pub fn copy_paths_as_files(paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;

    let mut wide_paths = paths
        .iter()
        .flat_map(|path| path.as_os_str().encode_wide().chain(std::iter::once(0)))
        .collect::<Vec<_>>();
    wide_paths.push(0);

    let header_size = std::mem::size_of::<DROPFILES>();
    let paths_size = wide_paths.len() * std::mem::size_of::<u16>();
    let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE, header_size.saturating_add(paths_size)) }
        .map_err(|error| error_text(&error))?;
    let pointer = unsafe { GlobalLock(hglobal) };
    if pointer.is_null() {
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
        return Err("GlobalLock failed".to_string());
    }

    let result = unsafe {
        let header = pointer.cast::<DROPFILES>();
        (*header).pFiles = header_size as u32;
        (*header).fWide = true.into();
        let destination = pointer.cast::<u8>().add(header_size).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide_paths.as_ptr(), destination, wide_paths.len());
        let _ = GlobalUnlock(hglobal);
        set_clipboard(CF_HDROP.0 as u32, hglobal)
    };
    if result.is_err() {
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
    }
    result
}

pub fn open_terminal(paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;
    let directory = paths
        .first()
        .and_then(|path| {
            if path.is_dir() {
                Some(path.to_path_buf())
            } else {
                path.parent().map(Path::to_path_buf)
            }
        })
        .ok_or_else(|| "Could not determine a directory".to_string())?;

    Command::new("wt")
        .arg("-d")
        .arg(&directory)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not start Windows Terminal: {error}"))
}

/// Reveals a local output in Explorer without going through a shell command.
/// The path is passed as a single argument to the Windows Explorer process.
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("The output file no longer exists".to_string());
    }
    let argument = format!("/select,{}", path.display());
    Command::new("explorer.exe")
        .arg(argument)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open Explorer: {error}"))
}

/// Installs a per-user `.lnk` in Explorer's SendTo folder. Explorer appends
/// the selected paths to the shortcut invocation, which enters the same
/// capability-driven fallback radial menu as `--convert <paths>`.
pub fn install_send_to_shortcut() -> Result<(), String> {
    let app_data = env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "APPDATA is unavailable".to_string())?;
    let send_to = app_data.join("Microsoft").join("Windows").join("SendTo");
    fs::create_dir_all(&send_to)
        .map_err(|error| format!("could not create SendTo directory: {error}"))?;
    let shortcut = send_to.join("Tanjerin.lnk");
    let executable = env::current_exe()
        .map_err(|error| format!("could not resolve Tanjerin executable: {error}"))?;
    create_shortcut(
        &shortcut,
        &executable,
        "--convert",
        "Open selected files with Tanjerin",
    )
}

/// Creates (or overwrites) a `.lnk` pointing at `target`. COM must already be
/// initialised on the calling thread.
pub fn create_shortcut(
    shortcut: &Path,
    target: &Path,
    arguments: &str,
    description: &str,
) -> Result<(), String> {
    let target_wide = wide_path(target);
    let shortcut_wide = wide_path(shortcut);
    let arguments_wide = wide_string(arguments);
    let description_wide = wide_string(description);
    let working_dir = target.parent().map(wide_path);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| error_text(&error))?;
        link.SetPath(windows::core::PCWSTR(target_wide.as_ptr()))
            .map_err(|error| error_text(&error))?;
        link.SetArguments(windows::core::PCWSTR(arguments_wide.as_ptr()))
            .map_err(|error| error_text(&error))?;
        link.SetDescription(windows::core::PCWSTR(description_wide.as_ptr()))
            .map_err(|error| error_text(&error))?;
        if let Some(dir) = &working_dir {
            link.SetWorkingDirectory(windows::core::PCWSTR(dir.as_ptr()))
                .map_err(|error| error_text(&error))?;
        }
        link.SetIconLocation(windows::core::PCWSTR(target_wide.as_ptr()), 0)
            .map_err(|error| error_text(&error))?;
        let persist: IPersistFile = link.cast().map_err(|error| error_text(&error))?;
        persist
            .Save(windows::core::PCWSTR(shortcut_wide.as_ptr()), true)
            .map_err(|error| error_text(&error))?;
    }
    Ok(())
}

/// Installs a per-user Explorer context-menu command for files. The command
/// receives all selected paths through `%*` and enters the same `--convert`
/// fallback as SendTo. HKCU is intentional: no elevation or machine-wide
/// shell modification is required.
pub fn install_explorer_context_menu() -> Result<(), String> {
    let executable = env::current_exe()
        .map_err(|error| format!("could not resolve Tanjerin executable: {error}"))?;
    install_explorer_context_menu_for(&executable)
}

/// Same as [`install_explorer_context_menu`] for an explicit executable (used
/// by the installer).
pub fn install_explorer_context_menu_for(executable: &Path) -> Result<(), String> {
    let executable = executable
        .to_str()
        .ok_or_else(|| "Tanjerin executable path is not valid Unicode".to_string())?;
    let command = format!("\"{executable}\" --convert %*");
    for subkey in [
        "Software\\Classes\\*\\shell\\Tanjerin",
        "Software\\Classes\\*\\shell\\Tanjerin\\command",
    ] {
        set_registry_default_string(
            subkey,
            if subkey.ends_with("\\command") {
                &command
            } else {
                "Convert with Tanjerin"
            },
        )?;
    }
    Ok(())
}

/// Enables or disables Tanjerin's optional per-user startup entry. This only
/// touches HKCU and therefore never requires elevation or a machine-wide
/// shell change.
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    let executable = env::current_exe()
        .map_err(|error| format!("could not resolve Tanjerin executable: {error}"))?;
    set_launch_at_login_for(&executable, enabled)
}

/// Same as [`set_launch_at_login`] for an explicit executable (used by the
/// installer, which is not the program that should start with Windows).
pub fn set_launch_at_login_for(executable: &Path, enabled: bool) -> Result<(), String> {
    let subkey = wide_string("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = wide_string("Tanjerin");
    let command = if enabled {
        let executable = executable
            .to_str()
            .ok_or_else(|| "Tanjerin executable path is not valid Unicode".to_string())?;
        Some(wide_string(&format!("\"{executable}\"")))
    } else {
        None
    };
    let mut key = HKEY::default();
    unsafe {
        let status = RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut key);
        if status.0 != 0 {
            return Err(format!(
                "could not open HKCU startup key: Win32 0x{:08X}",
                status.0
            ));
        }
        let result = if enabled {
            let command = command
                .as_ref()
                .expect("enabled startup command is prepared");
            let data = slice::from_raw_parts(
                command.as_ptr().cast::<u8>(),
                command.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(key, PCWSTR(value_name.as_ptr()), None, REG_SZ, Some(data))
        } else {
            let result = RegDeleteValueW(key, PCWSTR(value_name.as_ptr()));
            // ERROR_FILE_NOT_FOUND means the desired disabled state already
            // holds, so it is intentionally treated as success.
            if result.0 == 2 {
                windows::Win32::Foundation::WIN32_ERROR(0)
            } else {
                result
            }
        };
        let close_status = RegCloseKey(key);
        if result.0 != 0 {
            return Err(format!(
                "could not update HKCU startup value: Win32 0x{:08X}",
                result.0
            ));
        }
        if close_status.0 != 0 {
            return Err(format!(
                "could not close HKCU startup key: Win32 0x{:08X}",
                close_status.0
            ));
        }
    }
    Ok(())
}

fn set_registry_default_string(subkey: &str, value: &str) -> Result<(), String> {
    let subkey = wide_string(subkey);
    let value = wide_string(value);
    let data = unsafe {
        slice::from_raw_parts(
            value.as_ptr().cast::<u8>(),
            value.len() * std::mem::size_of::<u16>(),
        )
    };
    let mut key = HKEY::default();
    unsafe {
        let status = RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut key);
        if status.0 != 0 {
            return Err(format!(
                "could not create HKCU shell key {subkey:?}: Win32 0x{:08X}",
                status.0
            ));
        }
        let write_status = RegSetValueExW(key, w!(""), None, REG_SZ, Some(data));
        let close_status = RegCloseKey(key);
        if write_status.0 != 0 {
            return Err(format!(
                "could not write HKCU shell value: Win32 0x{:08X}",
                write_status.0
            ));
        }
        if close_status.0 != 0 {
            return Err(format!(
                "could not close HKCU shell key: Win32 0x{:08X}",
                close_status.0
            ));
        }
    }
    Ok(())
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn move_paths_with_picker(owner: HWND, paths: &[PathBuf]) -> Result<(), String> {
    validate_paths(paths)?;
    let destination = choose_destination(owner)?;
    let destinations = paths
        .iter()
        .map(|path| unique_destination(&destination, path))
        .collect::<Vec<_>>();

    for (source, target) in paths.iter().zip(destinations.iter()) {
        fs::rename(source, target)
            .map_err(|error| format!("Could not move {}: {error}", source.display()))?;
    }
    Ok(())
}

fn validate_paths(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("No local files were received".to_string());
    }
    if paths.iter().any(|path| !path.exists()) {
        return Err("One or more dropped paths no longer exist".to_string());
    }
    Ok(())
}

fn choose_destination(owner: HWND) -> Result<PathBuf, String> {
    let dialog: IFileDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| error_text(&error))?;
    unsafe {
        dialog
            .SetOptions(FOS_PICKFOLDERS)
            .map_err(|error| error_text(&error))?;
        dialog
            .SetTitle(w!("Move selected files to"))
            .map_err(|error| error_text(&error))?;
        dialog
            .Show(Some(owner))
            .map_err(|error| error_text(&error))?;
        let item = dialog.GetResult().map_err(|error| error_text(&error))?;
        let display_name = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|error| error_text(&error))?;
        let path = display_name
            .to_string()
            .map_err(|error| format!("Could not read destination path: {error}"))?;
        CoTaskMemFree(Some(display_name.0 as *const _));
        Ok(PathBuf::from(path))
    }
}

fn unique_destination(directory: &Path, source: &Path) -> PathBuf {
    let file_name = source
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| "moved-file".into());
    let first = directory.join(&file_name);
    if !first.exists() {
        return first;
    }
    let stem = source
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "moved-file".to_string());
    let extension = source
        .extension()
        .map(|value| value.to_string_lossy().into_owned());
    for index in 2..=10_000 {
        let candidate_name = match &extension {
            Some(extension) => format!("{stem} (moved {index}).{extension}"),
            None => format!("{stem} (moved {index})"),
        };
        let candidate = directory.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    directory.join(file_name)
}

fn allocate_and_copy(values: &[u16]) -> Result<HGLOBAL, String> {
    let size = values
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(|| "Clipboard payload is too large".to_string())?;
    let hglobal =
        unsafe { GlobalAlloc(GMEM_MOVEABLE, size) }.map_err(|error| error_text(&error))?;
    let pointer = unsafe { GlobalLock(hglobal) };
    if pointer.is_null() {
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
        return Err("GlobalLock failed".to_string());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(values.as_ptr(), pointer.cast::<u16>(), values.len());
        let _ = GlobalUnlock(hglobal);
    }
    Ok(hglobal)
}

fn set_clipboard(format: u32, hglobal: HGLOBAL) -> Result<(), String> {
    if let Err(error) = unsafe { OpenClipboard(None) } {
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
        return Err(error_text(&error));
    }
    let result = unsafe {
        let result =
            EmptyClipboard().and_then(|_| SetClipboardData(format, Some(HANDLE(hglobal.0))));
        let _ = CloseClipboard();
        result.map(|_| ())
    };
    if result.is_err() {
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
    }
    result.map_err(|error| error_text(&error))
}

fn error_text(error: &Error) -> String {
    format!("0x{:08X}: {}", error.code().0 as u32, error.message())
}

#[cfg(test)]
mod tests {
    use super::{copy_paths_as_files, drag_out_paths, FileAction};

    #[test]
    fn action_labels_are_stable() {
        assert_eq!(FileAction::CopyPath.label(), "COPY PATH");
        assert_eq!(FileAction::Copy.label(), "COPY");
        assert_eq!(FileAction::Terminal.label(), "TERMINAL");
        assert_eq!(FileAction::Move.label(), "MOVE");
        assert_eq!(FileAction::Share.label(), "SHARE");
        assert_eq!(FileAction::Shelf.label(), "SHELF");
        assert_eq!(FileAction::Zip.label(), "ZIP");
        assert_eq!(FileAction::Tar.label(), "TAR");
        assert_eq!(FileAction::Gzip.label(), "GZIP");
    }

    #[test]
    fn empty_clipboard_action_is_rejected() {
        let error = copy_paths_as_files(&[]).expect_err("empty paths must not touch clipboard");
        assert!(error.contains("No local files"));
    }

    #[test]
    fn empty_shelf_drag_is_rejected_before_ole() {
        let error = drag_out_paths(&[]).expect_err("empty shelf must not start OLE drag");
        assert!(error.contains("No local files"));
    }
}
