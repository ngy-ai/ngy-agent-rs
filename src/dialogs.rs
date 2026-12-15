//! Native pickers for the add-skill dialog: a folder and a ZIP archive.
//!
//! The source page uses `<input type="file" webkitdirectory>` and
//! `<input type="file" accept=".zip">`. A desktop window has no browser file
//! input, so the same two choices open the Windows file dialog
//! (`IFileOpenDialog`); only the picked path comes back, the caller reads it.
//! A cancelled dialog (or any failure) is `None` — the dialog in the page stays
//! exactly where it was.

#[cfg(windows)]
mod platform {
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
        FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };

    /// Open the folder picker; `None` when cancelled.
    pub(crate) fn pick_folder() -> Option<String> {
        open_dialog(true)
    }

    /// Open the file picker for a ZIP archive; `None` when cancelled.
    pub(crate) fn pick_zip() -> Option<String> {
        open_dialog(false)
    }

    fn open_dialog(folders: bool) -> Option<String> {
        let path = unsafe { show_dialog(folders) }?;
        if path.trim().is_empty() { None } else { Some(path) }
    }

    unsafe fn show_dialog(folders: bool) -> Option<String> {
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
        if unsafe { dialog.Show(None) }.is_err() {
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
    pub(crate) fn pick_folder() -> Option<String> {
        None
    }

    pub(crate) fn pick_zip() -> Option<String> {
        None
    }
}

pub(crate) use platform::{pick_folder, pick_zip};
