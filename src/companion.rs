//! Everything LGKeys knows about LGTV Companion, which pairs the TV and keeps its
//! connection details. The rest of the app only sees `Source`, `Pairing` and `Cli`,
//! so the details could come from somewhere else later.
use crate::Failure;
use json::JsonValue;
use std::{
    fs, io,
    net::Ipv4Addr,
    path::PathBuf,
    time::SystemTime,
};

mod cli;
#[cfg(windows)]
mod install;
mod sync;
pub(crate) use cli::Cli;
#[cfg(windows)]
pub(crate) use install::{open, open_downloads};

// Companion numbers its TVs from Device1.
const DEVICE: &str = "Device1";

// No type here implements Debug. A pairing contains a secret.
pub(crate) struct Pairing {
    pub ip: Ipv4Addr,
    pub key: String,
    pub macs: Vec<[u8; 6]>,
}

/// A pairing and the exact settings it came from, for compare-before-write.
pub(crate) struct Saved {
    pub tv: Pairing,
    raw: String,
}

pub(crate) struct Source {
    config: PathBuf,
    cli: PathBuf,
}

impl Source {
    pub(crate) fn new(config: PathBuf, cli: PathBuf) -> Self {
        Self { config, cli }
    }

    pub(crate) fn cli(&self) -> Cli {
        Cli(self.cli.clone())
    }

    /// Differs after the saved details may have changed.
    pub(crate) fn stamp(&self) -> Option<SystemTime> {
        fs::metadata(&self.config).and_then(|m| m.modified()).ok()
    }

    /// None when only Companion's own tool can use what is saved.
    pub(crate) fn load(&self) -> Result<Option<Saved>, Failure> {
        let config = match fs::read_to_string(&self.config) {
            Ok(raw) => match parse(&raw) {
                Config::Paired(tv) => return Ok(Some(Saved { tv, raw })),
                other => other,
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Config::Unpaired,
            Err(_) => Config::CliOnly,
        };
        // Uninstalling Companion leaves its settings behind, and a saved pairing
        // still works. Without one there is nothing to use.
        match config {
            Config::Ambiguous => Err(Failure::Unavailable),
            _ if !self.cli.is_file() => Err(Failure::NoCompanion),
            Config::Unpaired => Err(Failure::NotPaired),
            _ => Ok(None),
        }
    }

    pub(crate) fn unchanged(&self, saved: &Saved) -> bool {
        fs::read_to_string(&self.config).is_ok_and(|raw| raw == saved.raw)
    }

    /// Only after the paired TV was verified at the new address.
    pub(crate) fn save_ip(&self, saved: &Saved, ip: Ipv4Addr) -> Result<(), Failure> {
        sync::update_ip(&self.config, &saved.raw, ip)
    }
}

enum Config {
    Paired(Pairing),
    // No TV yet, or one that has not accepted the pairing request.
    Unpaired,
    CliOnly,
    Ambiguous,
}

fn parse(raw: &str) -> Config {
    let Ok(root) = json::parse(raw.trim_start_matches('\u{feff}')) else {
        return Config::CliOnly;
    };
    // Companion also targets devices by name. Check before any CLI fallback.
    if root.entries().any(|(id, entry)| {
        id != DEVICE
            && (id.eq_ignore_ascii_case(DEVICE)
                || entry["Name"].as_str().is_some_and(|name| {
                    name.trim_start_matches("[LG] webOS TV ")
                        .eq_ignore_ascii_case(DEVICE)
                }))
    }) {
        return Config::Ambiguous;
    }
    let device = &root[DEVICE];
    if root.is_object()
        && (device.is_null()
            || (device.is_object()
                && (device["SessionKey"].is_null() || device["SessionKey"] == "")))
    {
        return Config::Unpaired;
    }
    pairing(device).map_or(Config::CliOnly, Config::Paired)
}

fn pairing(device: &JsonValue) -> Option<Pairing> {
    let ip = device["IP"].as_str()?.parse::<Ipv4Addr>().ok()?;
    if !ip.is_private() || !device["NewSockConnect"].as_bool()? {
        return None;
    }
    let key = device["SessionKey"].as_str()?;
    if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let macs = device["MAC"]
        .members()
        .map(|item| parse_mac(item.as_str()?))
        .collect::<Option<Vec<_>>>()?;
    if macs.is_empty() {
        return None;
    }
    Some(Pairing {
        ip,
        key: key.to_owned(),
        macs,
    })
}

fn parse_mac(text: &str) -> Option<[u8; 6]> {
    if !text.is_ascii() {
        return None;
    }
    let bytes = text.as_bytes();
    let stride = match bytes.len() {
        12 => 2,
        17 if matches!(bytes[2], b':' | b'-') => 3,
        _ => return None,
    };
    let mut mac = [0; 6];
    for (index, octet) in mac.iter_mut().enumerate() {
        let start = index * stride;
        if stride == 3 && index != 0 && bytes[start - 1] != bytes[2] {
            return None;
        }
        let pair = &text[start..start + 2];
        if !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *octet = u8::from_str_radix(pair, 16).ok()?;
    }
    (mac != [0; 6] && mac[0] & 1 == 0).then_some(mac)
}

#[cfg(test)]
mod tests {
    use super::*;
    use json::object;

    fn example() -> JsonValue {
        object! {
            "Device1": {
                "Name": "Device1",
                "IP": "10.0.0.42",
                "SessionKey": "synthetic",
                "NewSockConnect": true,
                "MAC": ["02:00:00:00:00:ab", "02-00-00-00-00-CD", "0200000000ef"]
            }
        }
    }

    #[test]
    fn reads_only_the_selected_pairing() {
        let mut root = example();
        root["Device2"] = object! {"Name":"Other", "SessionKey":"ignored"};
        let Config::Paired(device) = parse(&format!("\u{feff}{}", root.dump())) else {
            panic!("expected the synthetic pairing");
        };
        assert_eq!(device.ip, Ipv4Addr::new(10, 0, 0, 42));
        assert!(device.key == "synthetic");
        assert_eq!(
            device.macs,
            [
                [2, 0, 0, 0, 0, 0xab],
                [2, 0, 0, 0, 0, 0xcd],
                [2, 0, 0, 0, 0, 0xef]
            ]
        );
    }

    #[test]
    fn alias_blocks_both_routes_even_when_direct_is_unavailable() {
        let mut root = example();
        root["Device2"] = object! {"Name":"dEvIcE1"};
        assert!(matches!(parse(&root.dump()), Config::Ambiguous));
        root.remove(DEVICE);
        assert!(matches!(parse(&root.dump()), Config::Ambiguous));
    }

    #[test]
    fn malformed_or_incompatible_settings_are_cli_only() {
        for raw in ["", "{", "[]", r#"{"Device1":[]}"#] {
            assert!(matches!(parse(raw), Config::CliOnly));
        }
        for field in ["IP", "NewSockConnect", "MAC"] {
            let mut root = example();
            root[DEVICE].remove(field);
            assert!(matches!(parse(&root.dump()), Config::CliOnly));
        }
        for (field, value) in [
            ("SessionKey", " ".into()),
            ("SessionKey", 7.into()),
            ("NewSockConnect", false.into()),
            ("NewSockConnect", "true".into()),
            ("IP", "localhost".into()),
            ("IP", "127.0.0.1".into()),
            ("IP", "192.0.2.1".into()),
            ("IP", "224.0.0.1".into()),
            ("IP", "::1".into()),
            ("MAC", "020000000001".into()),
            ("MAC", json::array![]),
            ("MAC", json::array!["020000000001", null]),
        ] {
            let mut root = example();
            root[DEVICE][field] = value;
            assert!(matches!(parse(&root.dump()), Config::CliOnly));
        }
    }

    #[test]
    fn a_tv_without_a_key_is_not_paired() {
        let mut waiting = example();
        waiting[DEVICE]["SessionKey"] = "".into();
        let mut missing = example();
        missing[DEVICE].remove("SessionKey");
        for raw in [
            "{}".to_owned(),
            r#"{"Device1":null}"#.to_owned(),
            waiting.dump(),
            missing.dump(),
        ] {
            assert!(matches!(parse(&raw), Config::Unpaired));
        }
    }

    // Written the way each version writes its settings, with made-up values.
    #[test]
    fn reads_and_updates_settings_from_5_7_and_6_0() {
        let new = Ipv4Addr::new(10, 0, 0, 123);
        for (version, raw) in [
            ("5.7.0", include_str!("companion/fixtures/5.7.0.json")),
            ("6.0.0", include_str!("companion/fixtures/6.0.0.json")),
        ] {
            let Config::Paired(tv) = parse(raw) else {
                panic!("{version}: expected a pairing");
            };
            assert_eq!(tv.ip, Ipv4Addr::new(10, 0, 0, 42), "{version}");
            assert!(tv.key == "synthetic-key", "{version}");
            assert_eq!(tv.macs.len(), 2, "{version}");

            let files = Files::new();
            fs::write(&files.config, raw).unwrap();
            let source = files.source();
            let Ok(Some(saved)) = source.load() else {
                panic!("{version}: could not load");
            };
            source.save_ip(&saved, new).unwrap();
            assert!(!source.unchanged(&saved), "{version}");
            // Everything else stays as it was, 64-bit numbers included.
            assert_eq!(
                fs::read_to_string(&files.config).unwrap(),
                raw.replacen("10.0.0.42", "10.0.0.123", 1),
                "{version}"
            );

            let unpaired = raw.replacen("synthetic-key", "", 1);
            assert!(matches!(parse(&unpaired), Config::Unpaired), "{version}");
        }
    }

    struct Files {
        dir: PathBuf,
        config: PathBuf,
        cli: PathBuf,
    }
    impl Files {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static ID: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "lgkeys-companion-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self {
                config: dir.join("config.json"),
                cli: dir.join("LGTVcli.exe"),
                dir,
            }
        }
        fn source(&self) -> Source {
            Source::new(self.config.clone(), self.cli.clone())
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn tells_a_missing_app_from_a_missing_pairing() {
        let files = Files::new();
        let source = files.source();
        let problem = || source.load().err();
        assert_eq!(problem(), Some(Failure::NoCompanion));
        fs::write(&files.config, "{}").unwrap();
        assert_eq!(problem(), Some(Failure::NoCompanion));
        // Saved details outlive the app and still work.
        fs::write(&files.config, example().dump()).unwrap();
        assert!(matches!(source.load(), Ok(Some(_))));

        fs::write(&files.cli, "").unwrap();
        assert!(matches!(source.load(), Ok(Some(_))));
        fs::write(&files.config, "{}").unwrap();
        assert_eq!(problem(), Some(Failure::NotPaired));
        fs::remove_file(&files.config).unwrap();
        assert_eq!(problem(), Some(Failure::NotPaired));
        // A half-written file is not proof that the pairing is gone.
        fs::write(&files.config, "{").unwrap();
        assert!(matches!(source.load(), Ok(None)));
    }

    #[test]
    fn rejects_unusable_or_malformed_hardware_addresses() {
        for invalid in [
            "000000000000",
            "ffffffffffff",
            "010000000000",
            "0200000000",
            "02:00-00:00:00:00",
            "02_00_00_00_00_00",
            "02:00:00:00:00:xx",
            "02:00:00:00:00:+1",
            "0200000000é",
        ] {
            assert!(parse_mac(invalid).is_none());
        }
    }
}
