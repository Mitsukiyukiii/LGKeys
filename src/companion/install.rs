//! Where LGTV Companion's installer puts things. It offers no other folder.
use super::Source;
use std::{
    env,
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::UI::{
        Shell::{SHGetFolderPathW, ShellExecuteW, CSIDL_COMMON_APPDATA},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

fn folder() -> PathBuf {
    PathBuf::from(env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
        .join("LGTV Companion")
}

fn config_path() -> Option<PathBuf> {
    // Match LGTVcli's shared folder even when a launcher overrides ProgramData.
    let mut dir = [0u16; 260];
    // SAFETY: SHGetFolderPathW writes at most MAX_PATH UTF-16 code units.
    let result = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_COMMON_APPDATA as i32,
            null_mut(),
            0,
            dir.as_mut_ptr(),
        )
    };
    let len = dir.iter().position(|c| *c == 0)?;
    if result != 0 || len == 0 {
        return None;
    }
    Some(
        PathBuf::from(OsString::from_wide(&dir[..len]))
            .join("LGTV Companion")
            .join("config.json"),
    )
}

impl Source {
    /// The standard folders, whether or not Companion is there yet.
    pub(crate) fn standard() -> Option<Self> {
        Some(Self::new(config_path()?, folder().join("LGTVcli.exe")))
    }
}

fn launch(target: &OsStr) {
    let target: Vec<u16> = target.encode_wide().chain(Some(0)).collect();
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Opens Companion's settings, where TVs are added and paired.
pub(crate) fn open() {
    launch(folder().join("LGTV Companion.exe").as_os_str());
}

pub(crate) fn open_downloads() {
    launch(OsStr::new(
        "https://github.com/JPersson77/LGTVCompanion/releases/latest",
    ));
}
