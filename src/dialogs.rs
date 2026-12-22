//! Native pickers: a folder, a ZIP archive, one attachment of any type, and Save As.
//!
//! The source page uses `<input type="file" webkitdirectory>` and
//! `<input type="file" accept=".zip">`. A desktop window has no browser file
//! input, so the same two choices open the Windows file dialog
//! (`IFileOpenDialog`); only the picked path comes back, the caller reads it.
//! A cancelled dialog (or any failure) is `None` — the dialog in the page stays
//! exactly where it was. The caller hands over the window's native handle so
//! `IFileOpenDialog::Show` opens a modal dialog owned by that window.

use crate::*;

/// 取 gpui 窗口的原生 HWND，交给 `IFileOpenDialog::Show` 当 owner。
///
/// `Show(None)` 开出来的是一扇无主窗口的对话框：能丢到主窗口后面、也能绕过它
/// 去点别的控件。传了 owner 之后 Windows 会禁用主窗口，把对话框压在它上面，
/// 关掉才恢复——这才是「选择文件夹」该有的模态。取不到句柄时退回 0，让原本
/// 能用的选路径流程不至于因为句柄问题整个废掉。
pub(crate) fn owner_hwnd(window: &Window) -> isize {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return 0;
        };
        match handle.as_raw() {
            RawWindowHandle::Win32(win32) => win32.hwnd.get(),
            _ => 0,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        0
    }
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        IBindCtx,
    };
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
        FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
        IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::PCWSTR;

    /// Open the folder picker, modal to `owner` (0 = no owner); `None` when cancelled.
    pub(crate) fn pick_folder(owner: isize) -> Option<String> {
        open_dialog(true, owner)
    }

    /// Open the file picker for a ZIP archive, modal to `owner`; `None` when cancelled.
    pub(crate) fn pick_zip(owner: isize) -> Option<String> {
        open_dialog(false, owner)
    }

    /// The composer's attach button: any existing file, classified by the caller.
    pub(crate) fn pick_attachment(owner: isize) -> Option<String> {
        open_dialog(false, owner)
    }

    /// The untitled editor's Save As dialog, modal to `owner`; `None` when cancelled.
    pub(crate) fn save_file(
        owner: isize,
        default_name: &str,
        default_dir: Option<&str>,
    ) -> Option<String> {
        let path = unsafe { show_save_dialog(owner, default_name, default_dir) }?;
        if path.trim().is_empty() {
            None
        } else {
            Some(path)
        }
    }

    fn open_dialog(folders: bool, owner: isize) -> Option<String> {
        let path = unsafe { show_dialog(folders, owner) }?;
        if path.trim().is_empty() {
            None
        } else {
            Some(path)
        }
    }

    unsafe fn show_dialog(folders: bool, owner: isize) -> Option<String> {
        // GPUI already initializes the UI thread as STA (`OleInitialize`); a second
        // CoInitializeEx just bumps the count and a failure means COM is usable
        // through the other apartment already.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL) }.ok()?;
        // `SetOptions` replaces the defaults, so the existing-path/file guards are
        // repeated explicitly.
        let mut options = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST;
        if folders {
            options |= FOS_PICKFOLDERS;
        }
        unsafe { dialog.SetOptions(options) }.ok()?;
        // `Show` 的 owner 决定模态：非 0 时主窗口被禁用，对话框关掉才恢复。
        let owner = (owner != 0).then_some(HWND(owner as *mut core::ffi::c_void));
        if unsafe { dialog.Show(owner) }.is_err() {
            // E_CANCELLED (0x800704C7) is the normal way out of a cancelled picker.
            return None;
        }
        let item = unsafe { dialog.GetResult() }.ok()?;
        let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let pointer = name.0;
        // SAFETY: `GetDisplayName` returned an owned, NUL-terminated wide string;
        // it is read before CoTaskMemFree releases it.
        let text = unsafe { wide_to_string(pointer) };
        unsafe { CoTaskMemFree(Some(pointer as *const core::ffi::c_void)) };
        text
    }

    unsafe fn show_save_dialog(
        owner: isize,
        default_name: &str,
        default_dir: Option<&str>,
    ) -> Option<String> {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL) }.ok()?;
        let options = FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST;
        unsafe { dialog.SetOptions(options) }.ok()?;
        let name = wide_string(default_name);
        unsafe { dialog.SetFileName(PCWSTR(name.as_ptr())) }.ok()?;
        if let Some(dir) = default_dir {
            let folder = wide_string(dir);
            if let Ok(item) = unsafe {
                SHCreateItemFromParsingName::<_, _, IShellItem>(
                    PCWSTR(folder.as_ptr()),
                    None::<&IBindCtx>,
                )
            } {
                let _ = unsafe { dialog.SetFolder(&item) };
            }
        }
        let owner = (owner != 0).then_some(HWND(owner as *mut core::ffi::c_void));
        if unsafe { dialog.Show(owner) }.is_err() {
            return None;
        }
        let item = unsafe { dialog.GetResult() }.ok()?;
        let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let pointer = name.0;
        // SAFETY: `GetDisplayName` returned an owned, NUL-terminated wide string;
        // it is read before CoTaskMemFree releases it.
        let text = unsafe { wide_to_string(pointer) };
        unsafe { CoTaskMemFree(Some(pointer as *const core::ffi::c_void)) };
        text
    }

    fn wide_string(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn wide_to_string(pointer: *const u16) -> Option<String> {
        if pointer.is_null() {
            return None;
        }
        let mut length = 0usize;
        // SAFETY: the string is NUL-terminated; the cap only guards a corrupt answer.
        while unsafe { *pointer.add(length) } != 0 {
            length += 1;
            if length > 32_768 {
                return None;
            }
        }
        // SAFETY: `length` code units were just walked, all inside the allocation.
        let units = unsafe { std::slice::from_raw_parts(pointer, length) };
        Some(String::from_utf16_lossy(units))
    }
}

#[cfg(not(windows))]
mod platform {
    pub(crate) fn pick_folder(_owner: isize) -> Option<String> {
        None
    }

    pub(crate) fn pick_zip(_owner: isize) -> Option<String> {
        None
    }

    pub(crate) fn pick_attachment(_owner: isize) -> Option<String> {
        None
    }

    pub(crate) fn save_file(
        _owner: isize,
        _default_name: &str,
        _default_dir: Option<&str>,
    ) -> Option<String> {
        None
    }
}

pub(crate) use platform::{pick_attachment, pick_folder, pick_zip, save_file};
