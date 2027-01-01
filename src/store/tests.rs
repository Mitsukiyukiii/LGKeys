use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const A: Mac = [2, 0, 0, 0, 0, 1];
const B: Mac = [2, 0, 0, 0, 0, 2];
const IP: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 8);
const NEW: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 123);

/// A folder of its own, removed afterwards.
pub(crate) struct Folder(pub PathBuf);
impl Folder {
    pub(crate) fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "lgkeys-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    // In a folder that is not there yet, as on a new PC.
    pub(crate) fn file(&self) -> PathBuf {
        self.0.join("LGKeys").join("TVs.json")
    }
    pub(crate) fn store(&self) -> Store {
        Store::new(self.file())
    }
    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.join("LGKeys"))
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pairing(key: &str, macs: &[Mac]) -> Pairing {
    Pairing {
        ip: IP,
        key: key.into(),
        macs: macs.to_vec(),
    }
}

fn key(store: &Store, id: &str) -> Result<String, Failure> {
    match store.load(id)? {
        Route::Direct(pairing) => Ok(pairing.key),
        Route::Tool(_) => panic!("not a pairing"),
    }
}

#[test]
fn a_saved_tv_comes_back() {
    let folder = Folder::new();
    let store = folder.store();
    assert_eq!(store.list(), Ok(vec![]));
    assert!(store.stamp().is_none());
    let den = store.save("Den", &pairing("first-key", &[A])).unwrap();
    let hall = store.save("Hall", &pairing("other-key", &[B])).unwrap();

    // As after starting again.
    let store = folder.store();
    let list = store.list().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].name.as_str(), list[0].ip), ("Den", Some(IP)));
    assert_eq!((list[0].macs.as_slice(), list[0].own), (&[A][..], true));
    assert_eq!(list[0].problem, None);
    assert_eq!(key(&store, &den).as_deref(), Ok("first-key"));
    assert_eq!(key(&store, &hall).as_deref(), Ok("other-key"));
    assert_eq!(folder.names(), ["TVs.json"]);

    // Pairing again replaces the same TV, in the same place.
    assert_eq!(
        store.save("Den", &pairing("new-key", &[A])),
        Ok(den.clone())
    );
    assert_eq!(store.list().unwrap()[0].id, den);
    assert_eq!(key(&store, &den).as_deref(), Ok("new-key"));

    assert_eq!(store.forget(&den), Ok(true));
    assert_eq!(store.forget(&den), Ok(false));
    assert_eq!(key(&store, &den), Err(Failure::TvGone));
    assert_eq!(key(&store, &hall).as_deref(), Ok("other-key"));
}

// Real encryption, which only Windows has.
#[cfg(windows)]
#[test]
fn the_key_is_not_readable_in_the_file() {
    let folder = Folder::new();
    let store = folder.store();
    let den = store.save("Den", &pairing("first-key", &[A])).unwrap();
    let raw = fs::read_to_string(folder.file()).unwrap();
    assert!(raw.contains("Den"));
    assert!(!raw.contains("first-key") && !raw.contains(&hex(b"first-key")));
    assert_eq!(key(&folder.store(), &den).as_deref(), Ok("first-key"));
}

#[test]
fn a_damaged_file_is_kept_when_a_tv_is_paired_again() {
    for raw in [
        &b"{"[..],
        b"",
        b"[]",
        b"\xff\xfe",
        br#"{"version":2,"tvs":[]}"#,
        br#"{"version":1,"tvs":[{"name":"Den"}]}"#,
        br#"{"version":1,"tvs":[{"name":"Den","ip":"8.8.8.8","macs":["020000000001"],"key":""}]}"#,
    ] {
        let folder = Folder::new();
        fs::create_dir(folder.0.join("LGKeys")).unwrap();
        fs::write(folder.file(), raw).unwrap();
        let store = folder.store();
        assert_eq!(store.list(), Err(Failure::Damaged));
        // Nothing but a new pairing replaces it.
        assert!(store.set_address("x", NEW).is_err());
        assert!(store.forget("x").is_err());
        store.refuse("old-key");
        assert!(store.refused("old-key"));
        assert_eq!(fs::read(folder.file()).unwrap(), raw);

        let id = store.save("Den", &pairing("new-key", &[A])).unwrap();
        assert_eq!(key(&store, &id).as_deref(), Ok("new-key"));
        assert_eq!(folder.names(), ["TVs.json", "TVs.old1.json"]);
        let copy = folder.file().with_file_name("TVs.old1.json");
        assert_eq!(fs::read(copy).unwrap(), raw);
    }
}

#[test]
fn a_key_from_another_windows_account_asks_to_pair_again() {
    let folder = Folder::new();
    let store = folder.store();
    let den = store.save("Den", &pairing("den-key", &[A])).unwrap();
    store.save("Hall", &pairing("hall-key", &[B])).unwrap();
    // Encrypted bytes that this account cannot open look like this.
    let mut root = json::parse(&fs::read_to_string(folder.file()).unwrap()).unwrap();
    root["tvs"][0]["key"] = "00112233".into();
    fs::write(folder.file(), root.dump()).unwrap();

    let list = store.list().unwrap();
    assert_eq!(list[0].problem, Some(Failure::PairAgain));
    assert_eq!(list[1].problem, None);
    assert_eq!(key(&store, &den), Err(Failure::PairAgain));
    store.save("Den", &pairing("new-key", &[A])).unwrap();
    assert_eq!(key(&store, &den).as_deref(), Ok("new-key"));
    assert_eq!(folder.names(), ["TVs.json", "TVs.old1.json"]);
    store.save("Den", &pairing("newer-key", &[A])).unwrap();
    assert_eq!(folder.names(), ["TVs.json", "TVs.old1.json"]);
}

#[test]
fn addresses_are_kept_for_own_and_other_tvs() {
    let folder = Folder::new();
    let store = folder.store();
    let den = store.save("Den", &pairing("den-key", &[A])).unwrap();
    store.set_address(&den, NEW).unwrap();
    assert_eq!(store.list().unwrap()[0].ip, Some(NEW));
    assert_eq!(store.address(&den), None);

    let hall = identity(&[B], "Hall");
    store.set_address(&hall, IP).unwrap();
    store.set_address(&hall, NEW).unwrap();
    assert_eq!(folder.store().address(&hall), Some(NEW));
    assert!(store.set_address(&hall, Ipv4Addr::LOCALHOST).is_err());
    // LGKeys' own entry takes over.
    store.save("Hall", &pairing("hall-key", &[B])).unwrap();
    assert_eq!(store.address(&hall), None);
}

#[test]
fn a_refused_key_stays_refused_until_the_tv_gives_it_out_again() {
    let folder = Folder::new();
    let store = folder.store();
    store.refuse("old-key");
    store.refuse("old-key");
    assert!(store.refused("old-key") && !store.refused("new-key"));
    let store = folder.store();
    assert!(store.refused("old-key"));
    let raw = fs::read_to_string(folder.file()).unwrap();
    assert!(!raw.contains("old-key"));
    store.save("Den", &pairing("old-key", &[A])).unwrap();
    assert!(!store.refused("old-key"));
    for n in 0..20 {
        store.refuse(&format!("key-{n}"));
    }
    let data = store.read().unwrap();
    assert_eq!(data.refused.len(), REFUSED);
    assert!(store.refused("key-19"));
}

#[test]
fn unusable_pairings_are_not_saved() {
    let folder = Folder::new();
    let store = folder.store();
    assert!(store.save("Den", &pairing("", &[A])).is_err());
    assert!(store.save("Den", &pairing("a b", &[A])).is_err());
    assert!(store.save("Den", &pairing("key", &[])).is_err());
    assert!(!folder.file().exists());
}
