//! LGTVcli loads the shared config on every launch. Only change Device1.IP
//! after discovery has verified the paired MAC on the same link.
use super::{parse, Config};
use crate::{Failure, DEVICE};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    net::Ipv4Addr,
    path::Path,
    str::CharIndices,
};

// The JSON parser has already validated the document. Locate the original
// token to preserve formatting, unknown fields and exact number spellings.
fn string_end(chars: &mut CharIndices<'_>) -> Option<usize> {
    loop {
        match chars.next()? {
            (pos, '"') => return Some(pos + 1),
            (_, '\\') => {
                chars.next()?;
            }
            _ => {}
        }
    }
}

fn member<'a>(object: &'a str, name: &str) -> Option<&'a str> {
    let mut chars = object.char_indices();
    let mut depth = 0usize;
    let mut keys = HashSet::new();
    let mut found = None;
    while let Some((start, ch)) = chars.next() {
        match ch {
            '{' | '[' => depth += 1,
            '}' | ']' if depth == 1 => break,
            '}' | ']' => depth = depth.checked_sub(1)?,
            '"' => {
                let end = string_end(&mut chars)?;
                if depth != 1 {
                    continue;
                }
                let Some(value) = object[end..].trim_start().strip_prefix(':') else {
                    continue;
                };
                // Reject duplicate keys even when escaped differently.
                let key = json::parse(&object[start..end]).ok()?;
                let key = key.as_str()?;
                if !keys.insert(key.to_owned()) {
                    return None;
                }
                if key == name {
                    found = Some(value.trim_start());
                }
            }
            _ => {}
        }
    }
    found
}

fn patch(snapshot: &str, new_ip: Ipv4Addr) -> Option<(usize, String)> {
    if !new_ip.is_private() || !matches!(parse(snapshot), Config::Paired(_)) {
        return None;
    }
    let value = member(member(snapshot, DEVICE)?, "IP")?;
    let mut chars = value.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let start = snapshot.len() - value.len();
    let end = start + string_end(&mut chars)?;
    let mut updated = snapshot.to_owned();
    updated.replace_range(start..end, &format!("\"{new_ip}\""));
    Some((start, updated))
}

fn check(file: &mut File, expected: &[u8]) -> io::Result<()> {
    if file.metadata()?.len() == expected.len() as u64 {
        file.rewind()?;
        let mut actual = vec![0; expected.len()];
        file.read_exact(&mut actual)?;
        if actual == expected {
            return Ok(());
        }
    }
    Err(io::Error::other("Companion configuration changed"))
}

fn write_from(file: &mut File, offset: usize, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset as u64))?;
    file.write_all(&bytes[offset..])?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()?;
    check(file, bytes)
}

fn commit(path: &Path, offset: usize, before: &[u8], after: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    // Keep the original file and its ACL. Never create a second pairing file.
    let mut file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular configuration file"));
    }
    check(&mut file, before)?;
    if before == after {
        return Ok(());
    }
    if let Err(err) = write_from(&mut file, offset, after) {
        write_from(&mut file, offset, before)?;
        return Err(err);
    }
    Ok(())
}

pub(crate) fn update_ip(path: &Path, snapshot: &str, new_ip: Ipv4Addr) -> Result<(), Failure> {
    let (offset, updated) = patch(snapshot, new_ip).ok_or(Failure::Unavailable)?;
    commit(path, offset, snapshot.as_bytes(), updated.as_bytes()).map_err(|_| Failure::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ip: &str) -> String {
        concat!(
            "\u{feff}{\r\n",
            r#" "Device2":{"IP":"10.0.0.2","Name":"Other"},"#,
            r#" "Device1":{"MAC":["02:00:00:00:00:ab"], "SessionKey":"synthetic","#,
            r#" "extra":[{"IP":"10.0.0.2"},"\"}:",1.2300e+02],"NewSockConnect":true,"#,
            r#" "I\u0050" : "#,
            "\r\n \"ADDRESS\", \"Name\":\"Écran\"}}\r\n"
        )
        .replace("ADDRESS", ip)
    }

    #[test]
    fn only_the_verified_ip_changes_and_stale_snapshots_are_rejected() {
        let path = std::env::temp_dir().join(format!("lgkeys-ip-{}.json", std::process::id()));
        let old = sample("10.0.0.2");
        let new = sample("10.0.0.123");
        File::create_new(&path)
            .unwrap()
            .write_all(old.as_bytes())
            .unwrap();
        let replacement = Ipv4Addr::new(10, 0, 0, 123);
        #[cfg(windows)]
        {
            let _reader = File::open(&path).unwrap();
            assert_eq!(
                update_ip(&path, &old, replacement),
                Err(Failure::Unavailable)
            );
        }
        update_ip(&path, &old, replacement).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        let stale = new.replace("Other", "Stale");
        let previous = Ipv4Addr::new(10, 0, 0, 2);
        assert_eq!(
            update_ip(&path, &stale, previous),
            Err(Failure::Unavailable)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        update_ip(&path, &new, previous).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn refuses_invalid_or_ambiguous_configuration() {
        let raw = sample("10.0.0.2");
        assert!(patch(&raw, Ipv4Addr::LOCALHOST).is_none());
        for invalid in [
            "{".to_owned(),
            raw.replace("Other", "device1"),
            raw.replace("synthetic", ""),
            raw.replace("\"Device2\"", "\"Device1\""),
            raw.replace("\"extra\"", r#""IP":"10.0.0.9","extra""#),
        ] {
            assert!(patch(&invalid, Ipv4Addr::new(10, 0, 0, 123)).is_none());
        }
    }
}
