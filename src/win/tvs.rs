//! The TVs saved in LGTV Companion, which owns pairing. Session keys stay out of here.
use super::*;
use std::net::Ipv4Addr;

pub(super) struct Tv {
    pub id: String,
    pub name: String,
    pub ip: Option<Ipv4Addr>,
    pub macs: Vec<[u8; 6]>,
    pub paired: bool,
}

pub(super) fn mac(mac: &[u8; 6]) -> String {
    mac.map(|b| format!("{b:02X}")).join(":")
}

// Stand-in until the Companion module lists every TV.
pub(super) fn list() -> Vec<Tv> {
    let Some(raw) = direct::config_path().and_then(|path| std::fs::read_to_string(path).ok())
    else {
        return Vec::new();
    };
    let Ok(root) = json::parse(raw.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let Some(name) = root[DEVICE]["Name"].as_str() else {
        return Vec::new();
    };
    let pairing = match companion::parse(&raw) {
        companion::Config::Paired(pairing) => Some(pairing),
        _ => None,
    };
    vec![Tv {
        id: DEVICE.into(),
        name: name.into(),
        ip: pairing.as_ref().map(|p| p.ip),
        paired: pairing.is_some(),
        macs: pairing.map_or(Vec::new(), |p| p.macs),
    }]
}

pub(super) fn active() -> String {
    DEVICE.into()
}

pub(super) fn choose(_id: &str) {}

// Companion finds and pairs TVs. Its window opens on the device list.
pub(super) unsafe fn add() {
    let exe = PathBuf::from(env::var_os("ProgramFiles").unwrap_or_default())
        .join("LGTV Companion")
        .join("LGTV Companion.exe");
    let path = wide(&exe.to_string_lossy());
    ShellExecuteW(
        null_mut(),
        w!("open"),
        path.as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
}
