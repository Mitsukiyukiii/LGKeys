use super::*;
use crate::store::tests::Folder;
use json::object;

fn example() -> JsonValue {
    object! {
        "Device1": {
            "Name": "[LG] webOS TV Den",
            "IP": "10.0.0.42",
            "SessionKey": "synthetic",
            "NewSockConnect": true,
            "MAC": ["02:00:00:00:00:ab", "02-00-00-00-00-CD", "0200000000ef"]
        }
    }
}

struct Files {
    folder: Folder,
    companion: Companion,
}
impl Files {
    fn new(config: &str, tool: bool) -> Self {
        let folder = Folder::new();
        let (json, exe) = (folder.0.join("config.json"), folder.0.join("LGTVcli.exe"));
        fs::write(&json, config).unwrap();
        if tool {
            fs::write(&exe, "").unwrap();
        }
        Self {
            companion: Companion::new(json, exe),
            folder,
        }
    }
    fn problems(&self) -> Vec<Option<Failure>> {
        let list = self.companion.list().unwrap();
        list.into_iter().map(|tv| tv.problem).collect()
    }
}

#[test]
fn reads_every_tv_and_nothing_else() {
    let mut root = example();
    root["Device2"] = object! {"Name": "Hall", "SessionKey": ""};
    root["Device3"] = JsonValue::Null;
    root["LGTV Companion"] = object! {"Version": 3};
    root["Devices"] = object! {"Name": "Other"};
    let files = Files::new(&format!("\u{feff}{}", root.dump()), true);
    let list = files.companion.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "Den");
    assert_eq!(list[0].ip, Some(Ipv4Addr::new(10, 0, 0, 42)));
    assert_eq!(
        list[0].macs,
        [
            [2, 0, 0, 0, 0, 0xab],
            [2, 0, 0, 0, 0, 0xcd],
            [2, 0, 0, 0, 0, 0xef]
        ]
    );
    assert!(!list[0].own && list[0].problem.is_none());
    assert_eq!(list[1].problem, Some(Failure::NotPaired));
    let Ok(Route::Direct(pairing)) = files.companion.load(&list[0].id) else {
        panic!("expected the synthetic pairing");
    };
    assert!(pairing.key == "synthetic");
    assert_eq!(
        files.companion.load(&list[1].id).err(),
        Some(Failure::NotPaired)
    );
    assert_eq!(files.companion.load("gone").err(), Some(Failure::TvGone));
}

// Written the way each version writes its settings, with made-up values.
#[test]
fn reads_settings_from_5_7_and_6_0_without_changing_them() {
    for (version, raw) in [
        ("5.7.0", include_str!("fixtures/5.7.0.json")),
        ("6.0.0", include_str!("fixtures/6.0.0.json")),
    ] {
        let files = Files::new(raw, true);
        let list = files.companion.list().unwrap();
        assert_eq!(list.len(), 2, "{version}");
        assert_eq!(list[0].name, "Living room", "{version}");
        assert_eq!(list[0].macs.len(), 2, "{version}");
        assert_eq!(files.problems(), [None, Some(Failure::NotPaired)]);
        assert!(matches!(
            files.companion.load(&list[0].id),
            Ok(Route::Direct(_))
        ));
        let config = files.folder.0.join("config.json");
        assert_eq!(fs::read_to_string(config).unwrap(), raw, "{version}");
    }
}

#[test]
fn only_a_tv_without_encryption_uses_the_tool() {
    let mut root = example();
    root["Device1"]["NewSockConnect"] = false.into();
    let files = Files::new(&root.dump(), true);
    let id = files.companion.list().unwrap()[0].id.clone();
    assert!(matches!(files.companion.load(&id), Ok(Route::Tool(_))));
    // Companion was removed but its settings stayed.
    fs::remove_file(files.folder.0.join("LGTVcli.exe")).unwrap();
    assert_eq!(files.problems(), [Some(Failure::NoCompanion)]);
    assert_eq!(files.companion.load(&id).err(), Some(Failure::NoCompanion));
    // The tool would take this name for the other TV.
    root["Device2"] = object! {"Name": "dEvIcE1", "SessionKey": ""};
    let files = Files::new(&root.dump(), true);
    assert_eq!(files.companion.load(&id).err(), Some(Failure::Unavailable));
}

#[test]
fn a_missing_companion_has_no_tvs_and_an_unreadable_one_is_a_problem() {
    let files = Files::new("{}", false);
    assert_eq!(files.companion.list(), Ok(vec![]));
    for raw in ["", "{", "[]"] {
        fs::write(files.folder.0.join("config.json"), raw).unwrap();
        assert_eq!(files.companion.list(), Err(Failure::Unavailable));
    }
    fs::remove_file(files.folder.0.join("config.json")).unwrap();
    assert_eq!(files.companion.list(), Ok(vec![]));
    assert!(files.companion.stamp().is_none());
}

#[test]
fn incomplete_details_are_not_a_pairing() {
    for field in ["IP", "NewSockConnect", "MAC", "SessionKey"] {
        let mut root = example();
        root["Device1"].remove(field);
        let files = Files::new(&root.dump(), true);
        assert_eq!(files.problems(), [Some(Failure::NotPaired)]);
    }
    for (field, value) in [
        ("SessionKey", " ".into()),
        ("SessionKey", 7.into()),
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
        root["Device1"][field] = value;
        let files = Files::new(&root.dump(), true);
        assert_eq!(files.problems(), [Some(Failure::NotPaired)]);
    }
}
