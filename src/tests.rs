use super::*;
#[test]
fn all_us_keys_map_to_the_requested_levels() {
    for (slot, (vk, target)) in [
        (192, 0),
        (49, 10),
        (50, 20),
        (51, 30),
        (52, 40),
        (53, 50),
        (54, 60),
        (55, 70),
        (56, 80),
        (57, 90),
        (48, 100),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!((KEYS[slot], value(slot)), (vk, target));
    }
    assert_eq!(KEYS.len(), 11);
}

#[test]
fn accept_only_valid_readback() {
    for v in 0..=100 {
        assert_eq!(parse_level(&format!(" \"{v}\"\r\n")), Some(v));
        assert_eq!(parse_level(&v.to_string()), Some(v));
    }
    for bad in [
        "",
        "-5",
        "101",
        "\"25",
        "25.0",
        "null",
        "401",
        r#"{"Device1":{"info":"Cannot relay luna response."}}"#,
    ] {
        assert_eq!(parse_level(bad), None);
    }
}

#[cfg(unix)]
#[test]
fn mock_cli_round_trip_and_mismatch() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!(
        "LGKeys-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("LGTVcli mock");
    fs::write(&exe,r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "$1" = "-backlight" ] && [ "$#" -eq 3 ] && [ "$3" = Device1 ]; then
    echo "$2" > level
    echo '{"Device1":{"info":"Cannot relay luna response."}}'
elif [ "$#" -eq 6 ] && [ "$1" = "-ok" ] && [ "$2" = "backlight" ] && [ "$3" = "-get_system_settings" ] && [ "$4" = "picture" ] && [ "$5" = '["backlight"]' ] && [ "$6" = Device1 ]; then
    printf '"%s"\r\n' "$(cat level)"
else
    exit 10
fi
"#).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.join("level"), "25").unwrap();
    assert_eq!(read(&exe).unwrap(), 25);
    for i in 0..KEYS.len() {
        let v = value(i);
        assert!(invoke(&exe, Some(v))
            .unwrap()
            .contains("Cannot relay luna response"));
        assert_eq!(verify(&exe, v).unwrap(), v);
    }
    assert!(invoke(&exe, Some(101)).is_err());
    assert_eq!(verify(&exe, 50).unwrap(), 100);
    fs::write(dir.join("level"), "invalid").unwrap();
    assert!(read(&exe).is_err());
    // A backlog of rapid keypresses should apply only the newest choice.
    fs::write(dir.join("level"), "25").unwrap();
    let (tx, rx) = mpsc::channel();
    for i in [0, 10, 3] {
        tx.send(i).unwrap();
    }
    drop(tx);
    worker(&exe, rx, 11);
    assert_eq!(read(&exe).unwrap(), 30);
    fs::remove_dir_all(dir).unwrap();
}
