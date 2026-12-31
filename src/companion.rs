//! Read only the fields needed to reach the existing Companion pairing.
use crate::DEVICE;
use json::JsonValue;
use std::net::Ipv4Addr;
pub(crate) mod sync;

// Neither type implements Debug. A pairing contains a secret.
pub(crate) struct Pairing {
    pub ip: Ipv4Addr,
    pub key: String,
    pub macs: Vec<[u8; 6]>,
}

pub(crate) enum Config {
    Paired(Pairing),
    CliOnly,
    Ambiguous,
}

pub(crate) fn parse(raw: &str) -> Config {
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
    pairing(&root[DEVICE]).map_or(Config::CliOnly, Config::Paired)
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
        for raw in ["", "{", "[]", "{}", r#"{"Device1":null}"#] {
            assert!(matches!(parse(raw), Config::CliOnly));
        }
        for field in ["IP", "SessionKey", "NewSockConnect", "MAC"] {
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
