//! Per-user choices: start at sign-in, appearance and the slider.
use super::*;
use std::os::windows::ffi::OsStrExt;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("LGKeys");
const OWN: PCWSTR = w!("Software\\LGKeys");
const LIGHT: PCWSTR = w!("LightAppearance");
const SNAP: PCWSTR = w!("SnapSlider");
const WINDOWS: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

unsafe fn flag(key: PCWSTR, name: PCWSTR) -> Option<bool> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let code = RegGetValueW(
        HKEY_CURRENT_USER,
        key,
        name,
        RRF_RT_REG_DWORD,
        null_mut(),
        (&mut value as *mut u32).cast(),
        &mut bytes,
    );
    (code == ERROR_SUCCESS).then_some(value != 0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Appearance {
    System,
    Light,
    Dark,
}

pub(super) unsafe fn appearance() -> Appearance {
    match flag(OWN, LIGHT) {
        None => Appearance::System,
        Some(true) => Appearance::Light,
        Some(false) => Appearance::Dark,
    }
}

unsafe fn set_flag(name: PCWSTR, on: bool) {
    let value = u32::from(on);
    RegSetKeyValueW(
        HKEY_CURRENT_USER,
        OWN,
        name,
        REG_DWORD,
        (&value as *const u32).cast(),
        size_of::<u32>() as u32,
    );
}

pub(super) unsafe fn snap() -> bool {
    flag(OWN, SNAP).unwrap_or(false)
}

pub(super) unsafe fn set_snap(on: bool) {
    set_flag(SNAP, on);
}

// What the window shows now.
pub(super) unsafe fn light() -> bool {
    match appearance() {
        Appearance::System => flag(WINDOWS, w!("AppsUseLightTheme")).unwrap_or(false),
        choice => choice == Appearance::Light,
    }
}

pub(super) unsafe fn set_appearance(choice: Appearance) {
    if choice == Appearance::System {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, OWN, LIGHT);
    } else {
        set_flag(LIGHT, choice == Appearance::Light);
    }
}

pub(super) unsafe fn light_taskbar() -> bool {
    flag(WINDOWS, w!("SystemUsesLightTheme")).unwrap_or(false)
}

fn command() -> Result<Vec<u16>, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = vec![b'"' as u16];
    cmd.extend(exe.as_os_str().encode_wide());
    cmd.extend(wide("\" --tray"));
    if cmd.len() > 260 {
        return Err("Move LGKeys to a shorter path before enabling sign-in.".into());
    }
    Ok(cmd)
}

pub(super) unsafe fn at_sign_in() -> bool {
    if package::packaged() {
        return package::startup_enabled();
    }
    let mut buf = [0u16; 260];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let result = RegGetValueW(
        HKEY_CURRENT_USER,
        RUN,
        NAME,
        RRF_RT_REG_SZ,
        null_mut(),
        buf.as_mut_ptr().cast(),
        &mut bytes,
    );
    result == ERROR_SUCCESS && command().is_ok_and(|cmd| buf.starts_with(&cmd))
}

pub(super) unsafe fn toggle_sign_in() -> Result<(), String> {
    if package::packaged() {
        return package::toggle_startup();
    }
    let code = if at_sign_in() {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
    } else {
        let cmd = command()?;
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ,
            cmd.as_ptr().cast(),
            (cmd.len() * 2) as u32,
        )
    };
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "Could not change sign-in settings (Windows error {code})."
        ))
    }
}

const TV: PCWSTR = w!("ActiveTV");

/// The TV chosen in the window. It stays on this PC, out of the exported settings.
pub(super) fn tv() -> Option<String> {
    let mut buf = [0u16; 512];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    // SAFETY: Windows writes at most `bytes` bytes and ends the text with a NUL.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            OWN,
            TV,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let end = buf.iter().position(|c| *c == 0)?;
    (code == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

pub(super) fn set_tv(id: &str) {
    let value = wide(id);
    // SAFETY: the value is NUL-terminated and outlives the call.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            OWN,
            TV,
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        );
    }
}
