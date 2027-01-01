//! The settings a person can change, and the JSON they are saved and shared as.
//! Nothing about the TV or its pairing belongs in that file.
use super::{value, KEYS};
use json::{object, JsonValue};

// The same bits as Windows' MOD_ values.
pub const ALT: u8 = 1;
pub const CTRL: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;
pub const DEFAULT_MODS: u8 = CTRL | ALT;
const MODS: [(u8, &str); 4] = [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")];

// Virtual key codes with the names of a US keyboard.
const NAMED: &[(u32, &str)] = &[
    (0xc0, "~"),
    (0xbd, "-"),
    (0xbb, "+"),
    (0xdb, "["),
    (0xdd, "]"),
    (0xdc, "\\"),
    (0xba, ";"),
    (0xde, "'"),
    (0xbc, ","),
    (0xbe, "."),
    (0xbf, "/"),
    (0x20, "Space"),
    (0x21, "PgUp"),
    (0x22, "PgDn"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2d, "Ins"),
    (0x2e, "Del"),
    (0x6a, "Num *"),
    (0x6b, "Num +"),
    (0x6d, "Num -"),
    (0x6e, "Num ."),
    (0x6f, "Num /"),
    (0xad, "Mute"),
    (0xae, "Volume down"),
    (0xaf, "Volume up"),
    (0xb0, "Next track"),
    (0xb1, "Previous track"),
    (0xb2, "Stop"),
    (0xb3, "Play / pause"),
];

/// The input picker puts controller buttons first. Use virtual keys, not labels,
/// as a layout-dependent label may also occur on a different key.
pub fn picker_keys() -> Vec<u32> {
    (0xad..=0xb3)
        .chain(0x7c..=0x87)
        .chain((0x20..=0xff).filter(|&k| !standalone(k) && key_name(k).is_some()))
        .collect()
}

pub fn standalone(key: u32) -> bool {
    matches!(key, 0x7c..=0x87 | 0xad..=0xb3)
}

fn key_name(key: u32) -> Option<String> {
    match key {
        0x30..=0x39 | 0x41..=0x5a => char::from_u32(key).map(String::from),
        0x60..=0x69 => Some(format!("Num {}", key - 0x60)),
        0x70..=0x87 => Some(format!("F{}", key - 0x6f)),
        _ => NAMED
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, name)| name.to_string()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Combo {
    pub mods: u8,
    pub key: u32,
}

impl Combo {
    fn mod_names(self) -> impl Iterator<Item = &'static str> {
        MODS.into_iter()
            .filter(move |(bit, _)| self.mods & bit != 0)
            .map(|(_, name)| name)
    }

    pub fn name(self) -> String {
        key_name(self.key).unwrap_or_default()
    }

    pub fn label(self, key: &str) -> String {
        let mut parts: Vec<_> = self.mod_names().collect();
        parts.push(key);
        parts.join(" + ")
    }

    fn to_text(self) -> String {
        let mut text = String::new();
        for name in self.mod_names() {
            text += name;
            text.push('+');
        }
        text + &self.name()
    }

    fn parse(text: &str) -> Option<Self> {
        let (mut rest, mut mods) = (text.trim(), 0);
        while let Some((bit, tail)) = MODS
            .iter()
            .find_map(|(bit, name)| Some((bit, rest.strip_prefix(name)?.strip_prefix('+')?)))
        {
            mods |= bit;
            rest = tail;
        }
        let key = (0x20..=0xff).find(|&key| key_name(key).as_deref() == Some(rest))?;
        Some(Self { mods, key })
    }

    /// Refuse keys that would break typing or everyday shortcuts everywhere.
    pub fn check(self) -> Result<(), &'static str> {
        let letter = (0x41..=0x5a).contains(&self.key);
        let moves = (0x20..=0x2e).contains(&self.key);
        if key_name(self.key).is_none() {
            Err("That key can’t be a hotkey. Try another.")
        } else if self.mods & !SHIFT == 0 && !standalone(self.key) {
            Err("Add Ctrl, Alt or Win to that key.")
        } else if self.mods == CTRL && (letter || moves) {
            Err("Other apps need that one. Add Alt or Shift.")
        } else if self.mods == ALT && matches!(self.key, 0x20 | 0x73) {
            Err("Windows needs that one. Try another.")
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Set,
    Lower,
    Raise,
}

impl Kind {
    fn field(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Lower => "lower",
            Self::Raise => "raise",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hotkey {
    pub kind: Kind,
    /// The level to set, or how far to move.
    pub amount: u8,
    pub combo: Combo,
    /// Whether this shortcut follows future changes to the default modifiers.
    pub linked: bool,
}

impl Hotkey {
    pub fn describe(self) -> String {
        match self.kind {
            Kind::Set => self.amount.to_string(),
            Kind::Lower => "brightness down".into(),
            Kind::Raise => "brightness up".into(),
        }
    }

    pub fn allows(self, amount: u8) -> bool {
        amount <= 100 && (amount > 0 || self.kind == Kind::Set)
    }
}

pub const COUNT: usize = KEYS.len() + 2;
/// The shades in order, then down and up.
pub type Hotkeys = [Hotkey; COUNT];

pub fn defaults() -> Hotkeys {
    std::array::from_fn(|i| {
        let (kind, amount, key) = match i.checked_sub(KEYS.len()) {
            None => (Kind::Set, value(i), KEYS[i]),
            Some(0) => (Kind::Lower, 10, 0xbd),
            Some(_) => (Kind::Raise, 10, 0xbb),
        };
        Hotkey {
            kind,
            amount,
            combo: Combo {
                mods: DEFAULT_MODS,
                key,
            },
            linked: true,
        }
    })
}

/// Give one hotkey new keys, unless they are unsuitable or already taken.
pub fn assign(
    hotkeys: &mut Hotkeys,
    index: usize,
    combo: Combo,
    linked: bool,
) -> Result<(), String> {
    combo.check()?;
    if let Some((_, other)) = hotkeys
        .iter()
        .enumerate()
        .find(|(i, h)| *i != index && h.combo == combo)
    {
        return Err(format!("Already used for {}.", other.describe()));
    }
    hotkeys[index].combo = combo;
    hotkeys[index].linked = linked;
    Ok(())
}

pub fn swap(hotkeys: &mut Hotkeys, first: usize, second: usize) {
    let other = hotkeys[second];
    hotkeys[second].combo = hotkeys[first].combo;
    hotkeys[second].linked = hotkeys[first].linked;
    hotkeys[first].combo = other.combo;
    hotkeys[first].linked = other.linked;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

const APPEARANCES: [(Appearance, &str); 3] = [
    (Appearance::System, "system"),
    (Appearance::Light, "light"),
    (Appearance::Dark, "dark"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub hotkeys: Hotkeys,
    pub default_mods: u8,
    pub appearance: Appearance,
    pub snap: bool,
    pub increment: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkeys: defaults(),
            default_mods: DEFAULT_MODS,
            appearance: Appearance::default(),
            snap: true,
            increment: 10,
        }
    }
}

impl Settings {
    /// A single reset follows the current group. Reset all restores Ctrl+Alt.
    pub fn reset_combo(&self, slot: usize) -> Combo {
        let original = defaults()[slot].combo;
        let linked = Combo {
            mods: self.default_mods,
            ..original
        };
        // A controller-only profile may have no modifiers for ordinary keys.
        if linked.check().is_ok() {
            linked
        } else {
            original
        }
    }

    pub fn with_modifiers(mut self, mods: u8) -> Result<Self, String> {
        for h in &mut self.hotkeys {
            if h.linked {
                h.combo.mods = mods;
                h.combo
                    .check()
                    .map_err(|why| format!("{} — {why}", h.combo.name()))?;
            }
        }
        for (i, h) in self.hotkeys.iter().enumerate() {
            if self.hotkeys[..i].iter().any(|other| other.combo == h.combo) {
                return Err(format!(
                    "{} is already in use. Change that shortcut first.",
                    h.combo.to_text()
                ));
            }
        }
        self.default_mods = mods;
        Ok(self)
    }
}

const FORMAT: u32 = 1;

pub fn to_json(settings: &Settings) -> String {
    let list: Vec<JsonValue> = settings
        .hotkeys
        .iter()
        .map(|h| {
            let mut entry = JsonValue::new_object();
            entry[h.kind.field()] = h.amount.into();
            entry["keys"] = h.combo.to_text().into();
            if h.linked != (h.combo.mods == settings.default_mods && !standalone(h.combo.key)) {
                entry["linked"] = h.linked.into();
            }
            entry
        })
        .collect();
    let appearance = APPEARANCES
        .iter()
        .find(|(choice, _)| *choice == settings.appearance)
        .map(|(_, name)| *name);
    // A list, so later versions can hold several sets of hotkeys.
    let mut profile = object! { name: "Default" };
    if settings.default_mods != DEFAULT_MODS {
        profile["defaultModifiers"] = settings.default_mods.into();
    }
    profile["hotkeys"] = list.into();
    let mut root = object! {
        app: "LGKeys",
        format: FORMAT,
        appearance: appearance,
        snapSlider: settings.snap,
        snapIncrement: settings.increment,
    };
    root["profiles"] = vec![profile].into();
    json::stringify_pretty(root, 2)
}

/// Accept a whole valid file or nothing, so an import can't half apply. Choices the
/// file leaves out stay as they are in `base`.
pub fn from_json(text: &str, base: &Settings) -> Result<Settings, String> {
    let foreign = || "This isn’t an LGKeys settings file.".to_string();
    let root = json::parse(text.trim_start_matches('\u{feff}')).map_err(|_| foreign())?;
    if root["app"] != "LGKeys" {
        return Err(foreign());
    }
    match root["format"].as_u32() {
        Some(FORMAT) => {}
        Some(newer) if newer > FORMAT => {
            return Err("This file is from a newer version of LGKeys.".into())
        }
        _ => return Err(foreign()),
    }
    let appearance = match &root["appearance"] {
        JsonValue::Null => base.appearance,
        v => APPEARANCES
            .iter()
            .find(|(_, name)| v == *name)
            .map(|(choice, _)| *choice)
            .ok_or("The appearance in this file isn’t light, dark or system.")?,
    };
    let snap = match &root["snapSlider"] {
        JsonValue::Null => base.snap,
        v => v
            .as_bool()
            .ok_or("The slider choice in this file isn’t true or false.")?,
    };
    let increment = match &root["snapIncrement"] {
        // Older files with snapping enabled always used a step of ten.
        JsonValue::Null if root["snapSlider"].as_bool() == Some(true) => 10,
        JsonValue::Null => base.increment,
        v => v
            .as_u8()
            .filter(|n| (1..=100).contains(n))
            .ok_or("The slider step should be a whole number from 1 to 100.")?,
    };
    if root["profiles"].len() != 1 {
        return Err("This file should hold one set of hotkeys.".into());
    }
    let profile = &root["profiles"][0];
    let default_mods = match &profile["defaultModifiers"] {
        JsonValue::Null => DEFAULT_MODS,
        v => v
            .as_u8()
            .filter(|&m| m <= 15)
            .ok_or("Invalid default modifiers.")?,
    };
    let list = &profile["hotkeys"];
    if !list.is_array() || list.len() != COUNT {
        return Err(format!("This file should list {COUNT} hotkeys."));
    }
    let mut hotkeys = defaults();
    for (i, entry) in list.members().enumerate() {
        let bad = |why: &str| format!("Hotkey {} in this file: {why}", i + 1);
        let slot = &mut hotkeys[i];
        slot.amount = entry[slot.kind.field()]
            .as_u8()
            .filter(|&v| slot.allows(v))
            .ok_or_else(|| bad("the brightness isn’t valid."))?;
        slot.combo = entry["keys"]
            .as_str()
            .and_then(Combo::parse)
            .ok_or_else(|| bad("the keys aren’t valid."))?;
        slot.combo.check().map_err(bad)?;
        slot.linked = match &entry["linked"] {
            JsonValue::Null => slot.combo.mods == default_mods && !standalone(slot.combo.key),
            v => v
                .as_bool()
                .ok_or_else(|| bad("invalid link to default modifiers."))?,
        };
        if slot.linked && slot.combo.mods != default_mods {
            return Err(bad("the default modifiers don’t match."));
        }
    }
    for (i, h) in hotkeys.iter().enumerate() {
        if hotkeys[..i].iter().any(|other| other.combo == h.combo) {
            return Err(format!("This file uses {} twice.", h.combo.to_text()));
        }
    }
    Ok(Settings {
        hotkeys,
        default_mods,
        appearance,
        snap,
        increment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(text: &str) -> Combo {
        Combo::parse(text).unwrap()
    }

    #[test]
    fn every_key_name_reads_back() {
        let mut seen = 0;
        for key in 0..=0xff {
            if key_name(key).is_some() {
                seen += 1;
                for mods in 0..16 {
                    let c = Combo { mods, key };
                    assert_eq!(Combo::parse(&c.to_text()), Some(c));
                }
            }
        }
        assert_eq!(seen, 10 + 26 + 10 + 24 + NAMED.len());
        for bad in ["", "Ctrl+", "Ctrl", "Ctrl+Alt+?", "ctrl+1", "F25"] {
            assert_eq!(Combo::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn default_hotkeys_are_valid_and_round_trip() {
        let hotkeys = defaults();
        for h in hotkeys {
            assert_eq!(h.combo.check(), Ok(()));
        }
        for (appearance, _) in APPEARANCES {
            let settings = Settings {
                hotkeys,
                default_mods: DEFAULT_MODS,
                appearance,
                snap: true,
                increment: 7,
            };
            let text = format!("\u{feff}{}", to_json(&settings));
            assert_eq!(from_json(&text, &Settings::default()), Ok(settings));
        }
    }

    #[test]
    fn choices_left_out_of_a_file_stay_as_they_are() {
        let base = Settings {
            appearance: Appearance::Dark,
            snap: true,
            increment: 25,
            ..Default::default()
        };
        let mut root = json::parse(&to_json(&Settings::default())).unwrap();
        root.remove("appearance");
        root.remove("snapSlider");
        root.remove("snapIncrement");
        assert_eq!(from_json(&root.dump(), &base), Ok(base));
        root["snapSlider"] = true.into();
        assert_eq!(from_json(&root.dump(), &base).unwrap().increment, 10);
    }

    #[test]
    fn fresh_settings_snap_to_tens_and_saved_off_stays_off() {
        let defaults = Settings::default();
        assert_eq!((defaults.snap, defaults.increment), (true, 10));
        let mut old = json::parse(&to_json(&defaults)).unwrap();
        old.remove("snapIncrement");
        old["snapSlider"] = false.into();
        let saved = from_json(&old.dump(), &defaults).unwrap();
        assert_eq!((saved.snap, saved.increment), (false, 10));
    }

    #[test]
    fn turning_snap_off_keeps_the_step_in_exports() {
        for increment in 1..=100 {
            let settings = Settings {
                snap: false,
                increment,
                ..Default::default()
            };
            assert_eq!(
                from_json(&to_json(&settings), &Settings::default()),
                Ok(settings)
            );
        }
    }

    #[test]
    fn the_file_holds_only_these_choices() {
        let root = json::parse(&to_json(&Settings::default())).unwrap();
        let names: Vec<_> = root.entries().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "app",
                "format",
                "appearance",
                "snapSlider",
                "snapIncrement",
                "profiles"
            ]
        );
        assert_eq!(root["profiles"][0].len(), 2);
        assert!(root["profiles"][0]["hotkeys"]
            .members()
            .all(|h| h.len() == 2));
    }

    #[test]
    fn unsuitable_keys_are_refused() {
        for bad in [
            "A",
            "Shift+1",
            "F5",
            "Ctrl+C",
            "Ctrl+Left",
            "Alt+F4",
            "Alt+Space",
        ] {
            assert!(combo(bad).check().is_err(), "{bad}");
        }
        for good in [
            "F14",
            "Shift+F15",
            "Ctrl+1",
            "Alt+1",
            "Ctrl+Shift+C",
            "Win+F9",
        ] {
            assert!(combo(good).check().is_ok(), "{good}");
        }
    }

    #[test]
    fn keys_cannot_be_used_twice() {
        let mut hotkeys = defaults();
        assert_eq!(
            assign(&mut hotkeys, 3, combo("Ctrl+Alt+4"), true),
            Err("Already used for 40.".into())
        );
        assert_eq!(hotkeys, defaults());
        assign(&mut hotkeys, 3, combo("Ctrl+Alt+3"), true).unwrap();
        assign(&mut hotkeys, 12, combo("F15"), false).unwrap();
        assert_eq!(hotkeys[12].combo.to_text(), "F15");
    }

    #[test]
    fn picker_includes_each_supported_key_once() {
        let mut keys = picker_keys();
        assert_eq!(keys[0], combo("Mute").key);
        keys.sort_unstable();
        let expected: Vec<_> = (0..=0xff).filter(|&k| key_name(k).is_some()).collect();
        assert_eq!(keys, expected);
    }

    #[test]
    fn media_keys_work_alone_and_survive_export() {
        let mut settings = Settings::default();
        for (index, key) in (0xad..=0xb3).enumerate() {
            let press = Combo { key, mods: 0 };
            assign(&mut settings.hotkeys, index, press, false).unwrap();
            assert_eq!(press.label(&press.name()), press.name());
        }
        assert_eq!(
            from_json(&to_json(&settings), &Settings::default()),
            Ok(settings)
        );
        assert!(combo("A").check().is_err());
        assert!(combo("Shift+Space").check().is_err());
    }

    #[test]
    fn changing_defaults_preserves_overrides_even_when_the_masks_match() {
        let mut settings = Settings::default();
        assign(&mut settings.hotkeys, 11, combo("F14"), false).unwrap();
        assign(&mut settings.hotkeys, 12, combo("Ctrl+9"), false).unwrap();
        assert!(settings.with_modifiers(CTRL).is_err());
        assert!(settings.with_modifiers(0).is_err());
        assert_eq!(settings.hotkeys[1].combo, combo("Ctrl+Alt+1"));
        assign(&mut settings.hotkeys, 12, combo("Ctrl+Alt+F15"), true).unwrap();
        let changed = settings.with_modifiers(CTRL).unwrap();
        assert_eq!(changed.hotkeys[1].combo, combo("Ctrl+1"));
        assert_eq!(changed.hotkeys[11].combo, combo("F14"));
        assert_eq!(
            from_json(&to_json(&changed), &Settings::default()),
            Ok(changed)
        );
        let mut custom = changed.with_modifiers(ALT | WIN).unwrap();
        assign(&mut custom.hotkeys, 12, combo("Alt+Win+F2"), false).unwrap();
        let restored = from_json(&to_json(&custom), &Settings::default()).unwrap();
        let next = restored.with_modifiers(DEFAULT_MODS).unwrap();
        assert_eq!(next.hotkeys[12].combo, combo("Alt+Win+F2"));
        assert!(!next.hotkeys[12].linked);
        assert_eq!(next.hotkeys[1].combo, combo("Ctrl+Alt+1"));
    }

    #[test]
    fn resetting_one_key_uses_the_current_modifiers() {
        let mut settings = Settings::default().with_modifiers(CTRL).unwrap();
        assign(&mut settings.hotkeys, 11, combo("F14"), false).unwrap();
        let reset = settings.reset_combo(11);
        assert_eq!(reset, combo("Ctrl+-"));
        assign(&mut settings.hotkeys, 11, reset, true).unwrap();
        assert_eq!(
            settings.with_modifiers(ALT).unwrap().hotkeys[11].combo,
            combo("Alt+-")
        );
        settings.default_mods = 0;
        assert_eq!(settings.reset_combo(11), combo("Ctrl+Alt+-"));
    }

    #[test]
    fn swap_moves_only_the_keys_and_their_links() {
        let mut keys = defaults();
        assign(&mut keys, 11, combo("F14"), false).unwrap();
        let original = keys;
        swap(&mut keys, 7, 11);
        assert_eq!(keys[7].combo, combo("F14"));
        assert!(!keys[7].linked);
        assert_eq!((keys[7].kind, keys[7].amount), (Kind::Set, 70));
        assert_eq!(keys[11].combo, combo("Ctrl+Alt+7"));
        assert!(keys[11].linked);
        assert_eq!((keys[11].kind, keys[11].amount), (Kind::Lower, 10));
        swap(&mut keys, 7, 11);
        assert_eq!(keys, original);
    }

    #[test]
    fn old_profiles_infer_links_and_invalid_links_are_rejected() {
        let mut file = json::parse(&to_json(&Settings::default())).unwrap();
        file["profiles"][0]["hotkeys"][11]["keys"] = "F14".into();
        let loaded = from_json(&file.dump(), &Settings::default()).unwrap();
        assert!(loaded.hotkeys[0].linked);
        assert!(!loaded.hotkeys[11].linked);
        for bad in [JsonValue::from(true), "no".into(), 1.into()] {
            file["profiles"][0]["hotkeys"][11]["linked"] = bad;
            assert!(from_json(&file.dump(), &Settings::default()).is_err());
        }
        file["profiles"][0]["hotkeys"][11].remove("linked");
        file["profiles"][0]["defaultModifiers"] = 16.into();
        assert!(from_json(&file.dump(), &Settings::default()).is_err());
    }

    #[test]
    fn bad_files_are_refused_whole() {
        let base = Settings {
            appearance: Appearance::Dark,
            ..Default::default()
        };
        let good = to_json(&base);
        for (from, to) in [
            ("LGKeys", "Other"),
            ("\"format\": 1", "\"format\": 2"),
            ("\"format\": 1", "\"format\": \"1\""),
            ("\"dark\"", "\"pink\""),
            ("\"snapSlider\": true", "\"snapSlider\": 1"),
            ("\"snapIncrement\": 10", "\"snapIncrement\": 0"),
            ("\"snapIncrement\": 10", "\"snapIncrement\": 101"),
            ("\"snapIncrement\": 10", "\"snapIncrement\": 2.5"),
            ("\"snapIncrement\": 10", "\"snapIncrement\": \"7\""),
            ("\"set\": 30", "\"set\": 101"),
            ("\"set\": 30", "\"set\": -1"),
            ("\"set\": 30", "\"set\": 30.5"),
            ("\"raise\": 10", "\"raise\": 0"),
            ("\"raise\"", "\"set\""),
            ("Ctrl+Alt+3", "Ctrl+Alt+4"),
            ("Ctrl+Alt+3", "Ctrl+C"),
            ("Ctrl+Alt+3", "nonsense"),
        ] {
            let text = good.replacen(from, to, 1);
            assert_ne!(text, good, "{from}");
            assert!(from_json(&text, &base).is_err(), "{from} -> {to}");
        }
        for bad in ["", "[]", "null", "{", r#"{"app":"LGKeys","format":1}"#] {
            assert!(from_json(bad, &base).is_err(), "{bad}");
        }
    }

    #[test]
    fn editor_shows_the_local_key_label_and_optional_modifiers() {
        assert_eq!(combo("Ctrl+Alt+3").label("3"), "Ctrl + Alt + 3");
        assert_eq!(
            combo("Ctrl+Alt+Shift+;").label("Ö"),
            "Ctrl + Alt + Shift + Ö"
        );
        assert_eq!(combo("F14").label("F14"), "F14");
    }
}
