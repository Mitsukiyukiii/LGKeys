//! The ignored tests need a real TV. They keep their own file in a temporary folder
//! or LGKEYS_TEST_DATA, never the installed app's, and never print a key or address.
use super::*;
use crate::{
    add::{Adder, Adding},
    backend::{Backend, Connector},
    companion::Companion,
    store::Store,
    tvs::Source,
    Event,
};
use std::{path::PathBuf, time::Duration};

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(8)
}

#[test]
fn each_pairing_keeps_its_first_certificate() {
    let mut webos = WebOs::default();
    assert_eq!(webos.check_pin("one", vec![1]), Ok(()));
    assert_eq!(webos.check_pin("one", vec![1]), Ok(()));
    assert_eq!(webos.check_pin("two", vec![2]), Ok(()));
    assert_eq!(webos.check_pin("one", vec![2]), Err(Failure::Unavailable));
    assert_eq!(webos.check_pin("one", vec![1]), Ok(()));
}

// Empty, so that a live test uses only LGKeys' own file.
struct Nothing;
impl Source for Nothing {
    fn stamp(&self) -> Option<std::time::SystemTime> {
        None
    }
    fn list(&self) -> Result<Vec<crate::tvs::Tv>, Failure> {
        Ok(Vec::new())
    }
    fn load(&self, _: &str) -> Result<crate::tvs::Route, Failure> {
        Err(Failure::TvGone)
    }
}

fn file() -> PathBuf {
    std::env::var_os("LGKEYS_TEST_DATA")
        .map_or_else(
            || std::env::temp_dir().join(format!("lgkeys-live-{}", std::process::id())),
            PathBuf::from,
        )
        .join("TVs.json")
}

fn companions() -> Tvs {
    Tvs::new(Store::new(file()), Companion::standard(), None, |_| {})
}

#[test]
#[ignore = "reads from a TV paired in LGTV Companion on this network"]
fn live_read_only() {
    let tvs = companions();
    let list = tvs.list().expect("list");
    println!("{} TVs in the list", list.len());
    let (tx, rx) = mpsc::channel();
    let adder = Adder::with(tvs.clone(), Windows, Unpaired, move |event| {
        let _ = tx.send(event);
    });
    for round in 1..=3 {
        let begun = Instant::now();
        adder.search();
        loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("search") {
                Event::Adding(_, Adding::Found(found)) => {
                    let listed = found.iter().filter(|tv| tv.known.is_some()).count();
                    let models: Vec<_> = found.iter().map(|tv| tv.model.clone()).collect();
                    println!(
                        "search {round}: {} found, {listed} in the list, models {models:?}, {} ms",
                        found.len(),
                        begun.elapsed().as_millis()
                    );
                    break;
                }
                event => println!("search {round}: {event:?}"),
            }
        }
    }
    let begun = Instant::now();
    let mut dialer = Dialer::new(tvs);
    let mut tv = dialer.connect(deadline()).expect("connect");
    println!("connected in {} ms", begun.elapsed().as_millis());
    println!("level {:?}", tv.read(deadline()));
    println!("model {:?}", tv.model(deadline()));
    assert!(tv.read(deadline()).is_ok());
}

// Returns what the TV reports once it matches, or its last answer.
fn settle(tv: &mut dyn Tv, want: u8) -> u8 {
    let mut level = tv.read(deadline()).expect("readback");
    for _ in 0..8 {
        if level == want {
            break;
        }
        thread::sleep(Duration::from_millis(250));
        level = tv.read(deadline()).expect("readback");
    }
    level
}

#[test]
#[ignore = "changes the OLED brightness of a real TV a little, then restores it"]
fn live_brightness_round_trip() {
    // The second connection stands in for another PC.
    let mut other = Backend::new(Dialer::new(companions()));
    let mut tv = Backend::new(Dialer::new(companions()));
    let original = tv.read(deadline()).expect("initial read");
    println!("original {original}");
    // Something else may be using the TV, so start only from a steady level.
    for _ in 0..3 {
        thread::sleep(Duration::from_secs(2));
        assert_eq!(tv.read(deadline()), Ok(original), "the level is moving");
    }
    let step = |by: u8| {
        if original <= 90 {
            original + by
        } else {
            original - by
        }
    };
    let mut last = original;
    for target in [step(3), step(6), step(1)] {
        let before = tv.read(deadline()).expect("read before a change");
        assert_eq!(before, last, "changed by something else, left alone");
        let sent = tv.set(target, deadline());
        last = settle(&mut tv, target);
        println!("set {target}: {sent:?}, TV reports {last}");
        println!("the other connection reads {:?}", other.read(deadline()));
        if last != target {
            println!("stopping early");
            break;
        }
    }
    let before = tv.read(deadline()).expect("read before restoring");
    assert_eq!(before, last, "changed by something else, left alone");
    tv.set(original, deadline()).expect("restore");
    let restored = settle(&mut tv, original);
    println!("restored: TV reports {restored}");
    assert_eq!(restored, original);
    assert_ne!(last, original, "no change reached the TV");
}

#[test]
#[ignore = "makes a real TV ask whether to accept LGKeys: someone has to be there"]
fn live_pairing() {
    assert!(
        std::env::var_os("LGKEYS_TEST_DATA").is_some(),
        "set LGKEYS_TEST_DATA to a separate folder"
    );
    let tvs = Tvs::new(Store::new(file()), Nothing, None, |_| {});
    let (tx, rx) = mpsc::channel();
    let adder = Adder::with(tvs.clone(), Windows, Unpaired, move |event| {
        let _ = tx.send(event);
    });
    adder.search();
    loop {
        match rx.recv_timeout(Duration::from_secs(140)).expect("no event") {
            Event::Adding(_, Adding::Found(found)) => {
                // Not a choice to make for someone else.
                assert_eq!(found.len(), 1, "expected exactly one TV");
                adder.pair(&found[0]);
            }
            Event::Adding(_, Adding::Paired(_)) => break println!("paired"),
            Event::Adding(_, state @ Adding::Stopped(_)) => panic!("{}", state.say()),
            Event::Adding(_, state) => println!("{}", state.say()),
            _ => {}
        }
    }
    tvs.switch();
    let mut tv = Backend::new(Dialer::new(tvs));
    println!("level {:?}", tv.read(deadline()));
    println!("model {:?}", tv.model(deadline()));
    println!("LGTV Companion's pairing still works:");
    let mut old = Backend::new(Dialer::new(Tvs::new(
        Store::new(file().with_file_name("none.json")),
        Companion::standard(),
        None,
        |_| {},
    )));
    println!("level {:?}", old.read(deadline()));
}
