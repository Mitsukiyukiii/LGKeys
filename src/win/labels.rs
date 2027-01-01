//! Names and PC display connections belong to this user on this PC.
//! Keep them beside ActiveTV, separate from settings and pairing keys.
use super::*;
use crate::tvs::{identity, parse_mac, Mac};
use json::{object, JsonValue};

const OWN: PCWSTR = w!("Software\\LGKeys");
const LABELS: PCWSTR = w!("TVLabels");
const LIMIT: usize = 64 * 1024;
const UNAVAILABLE: &str = "Couldn’t save TV details on this PC.";

#[derive(Default)]
pub(super) struct Label {
    pub alias: String,
    // Unknown, no connection, then HDMI 1 through 4. Never changes the TV input.
    pub input: i32,
}

fn read() -> Result<JsonValue, &'static str> {
    let mut data = vec![0u8; LIMIT];
    let mut size = LIMIT as u32;
    // SAFETY: The buffer holds at most LIMIT bytes and the names are NUL-terminated.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            OWN,
            LABELS,
            RRF_RT_REG_BINARY,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match code {
        ERROR_FILE_NOT_FOUND => Ok(object! {}),
        ERROR_SUCCESS => std::str::from_utf8(&data[..size as usize])
            .ok()
            .and_then(|text| json::parse(text).ok())
            .filter(JsonValue::is_object)
            .ok_or(UNAVAILABLE),
        _ => Err(UNAVAILABLE),
    }
}

// A TV may have both Wi-Fi and Ethernet, even if only one is currently known.
fn find<'a>(data: &'a JsonValue, macs: &[Mac]) -> Result<Option<&'a str>, &'static str> {
    let mut matches = data.entries().filter(|(id, _)| {
        id.split('+')
            .any(|s| parse_mac(s).is_some_and(|mac| macs.contains(&mac)))
    });
    let first = matches.next();
    if matches.next().is_some() {
        return Err("More than one TV matches these details.");
    }
    Ok(first.map(|(id, _)| id))
}

fn check(alias: &str, input: i32) -> Result<(), &'static str> {
    if alias.chars().count() > 36 || alias.chars().any(char::is_control) {
        return Err("Use a single line of up to 36 characters.");
    }
    if !(0..=5).contains(&input) {
        return Err("Choose a PC display connection.");
    }
    Ok(())
}

fn label(data: &JsonValue, macs: &[Mac]) -> Option<Label> {
    let entry = &data[find(data, macs).ok()??];
    let alias = entry["alias"].as_str()?;
    let input = entry["input"].as_i32()?;
    check(alias, input).ok()?;
    Some(Label {
        alias: alias.into(),
        input,
    })
}

pub(super) fn load(macs: &[Mac]) -> Label {
    read()
        .ok()
        .and_then(|data| label(&data, macs))
        .unwrap_or_default()
}

fn update(data: &mut JsonValue, macs: &[Mac], alias: &str, input: i32) -> Result<(), &'static str> {
    if macs.is_empty() {
        return Err("This TV has no hardware address.");
    }
    let alias = alias.trim();
    check(alias, input)?;
    let mut known = macs.to_vec();
    if let Some(old) = find(data, macs)?.map(str::to_owned) {
        known.extend(old.split('+').filter_map(parse_mac));
        data.remove(&old);
    }
    if !alias.is_empty() || input != 0 {
        data[identity(&known, "").as_str()] = object! { "alias": alias, "input": input };
    }
    Ok(())
}

pub(super) fn save(macs: &[Mac], alias: &str, input: i32) -> Result<(), &'static str> {
    // Read again so an unavailable or unreadable value is never replaced with defaults.
    let mut data = read()?;
    update(&mut data, macs, alias, input)?;
    let text = data.dump();
    if text.len() > LIMIT {
        return Err(UNAVAILABLE);
    }
    // SAFETY: Both names and the UTF-8 bytes remain valid until the call returns.
    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            OWN,
            LABELS,
            REG_BINARY,
            text.as_ptr().cast(),
            text.len() as u32,
        )
    };
    (code == ERROR_SUCCESS).then_some(()).ok_or(UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Mac = [2, 0, 0, 0, 0, 1];
    const B: Mac = [2, 0, 0, 0, 0, 2];
    const C: Mac = [2, 0, 0, 0, 0, 3];

    #[test]
    fn labels_follow_either_adapter_and_can_be_cleared_independently() {
        let mut data = object! {};
        update(&mut data, &[A, B], "  Bedroom ☀  ", 5).unwrap();
        update(&mut data, &[C], "Living room", 1).unwrap();
        let mut data = json::parse(&data.dump()).unwrap();
        assert_eq!(label(&data, &[B]).unwrap().alias, "Bedroom ☀");
        update(&mut data, &[B], "", 5).unwrap();
        assert_eq!(label(&data, &[A]).unwrap().input, 5);
        assert!(label(&data, &[A]).unwrap().alias.is_empty());
        update(&mut data, &[A], "", 0).unwrap();
        assert!(label(&data, &[B]).is_none());
        assert_eq!(label(&data, &[C]).unwrap().alias, "Living room");
    }

    #[test]
    fn invalid_edits_and_ambiguous_tvs_do_not_change_labels() {
        let mut data = object! {};
        update(&mut data, &[A], "TV", 0).unwrap();
        update(&mut data, &[B], "TV", 3).unwrap();
        let before = data.clone();
        assert!(label(&data, &[A, B]).is_none());
        assert!(update(&mut data, &[A, B], "TV", 4).is_err());
        assert!(update(&mut data, &[], "TV", 0).is_err());
        assert!(update(&mut data, &[A], "TV", 6).is_err());
        assert!(update(&mut data, &[B], "TV\nTV", 0).is_err());
        assert!(update(&mut data, &[B], &"a".repeat(37), 0).is_err());
        assert_eq!(data, before);
    }
}
