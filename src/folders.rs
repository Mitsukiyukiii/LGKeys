//! Windows' data folders. Ask Windows, because a launcher can override the environment.
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::UI::Shell::{
    SHGetFolderPathW, CSIDL_COMMON_APPDATA, CSIDL_LOCAL_APPDATA,
};

fn known(folder: u32) -> Option<PathBuf> {
    let mut dir = [0u16; 260];
    // SAFETY: SHGetFolderPathW writes at most MAX_PATH UTF-16 code units.
    let result =
        unsafe { SHGetFolderPathW(null_mut(), folder as i32, null_mut(), 0, dir.as_mut_ptr()) };
    let len = dir.iter().position(|c| *c == 0)?;
    (result == 0 && len > 0).then(|| PathBuf::from(OsString::from_wide(&dir[..len])))
}

/// For the current user, on this PC only.
pub(crate) fn local() -> Option<PathBuf> {
    known(CSIDL_LOCAL_APPDATA)
}

pub(crate) fn shared() -> Option<PathBuf> {
    known(CSIDL_COMMON_APPDATA)
}
