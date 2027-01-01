use super::*;
use crate::{
    backend::{self, Backend, Connector},
    store::tests::Folder,
    worker, Event, Link, Request,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

const A: Mac = [2, 0, 0, 0, 0, 1];
const B: Mac = [2, 0, 0, 0, 0, 2];
const C: Mac = [2, 0, 0, 0, 0, 3];
const HERE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 8);

/// A source with no file behind it, whose TVs a test can change.
#[derive(Clone, Default)]
pub(crate) struct Fake(Arc<Mutex<Option<Vec<Tv>>>>);

impl Fake {
    pub(crate) fn set(&self, tvs: &[Tv]) {
        *self.0.lock().unwrap() = Some(tvs.to_vec());
    }
    fn break_it(&self) {
        *self.0.lock().unwrap() = None;
    }
}

impl Source for Fake {
    fn stamp(&self) -> Option<SystemTime> {
        None
    }
    fn list(&self) -> Result<Vec<Tv>, Failure> {
        let list = self.0.lock().unwrap().clone();
        list.ok_or(Failure::Unavailable)
    }
    fn load(&self, id: &str) -> Result<Route, Failure> {
        let list = self.list()?;
        let tv = list.iter().find(|tv| tv.id == id).unwrap();
        Ok(Route::Direct(Pairing {
            ip: tv.ip.unwrap(),
            key: "theirs".into(),
            macs: tv.macs.clone(),
        }))
    }
}

pub(crate) fn tv(name: &str, macs: &[Mac]) -> Tv {
    Tv {
        id: identity(macs, name),
        name: name.into(),
        ip: Some(HERE),
        macs: macs.to_vec(),
        problem: None,
        own: false,
    }
}

fn unpaired(name: &str, macs: &[Mac]) -> Tv {
    Tv {
        problem: Some(Failure::NotPaired),
        ..tv(name, macs)
    }
}

// The folder has to outlive the TVs.
fn start(list: &[Tv], remembered: Option<&Tv>) -> (Fake, Tvs, Folder) {
    let (fake, folder) = (Fake::default(), Folder::new());
    fake.set(list);
    let remembered = remembered.map(|tv| tv.id.clone());
    let tvs = Tvs::new(folder.store(), fake.clone(), remembered, |_| {});
    (fake, tvs, folder)
}

fn own(key: &str, macs: &[Mac]) -> Pairing {
    Pairing {
        ip: HERE,
        key: key.into(),
        macs: macs.to_vec(),
    }
}

fn key(tvs: &Tvs) -> Result<String, Failure> {
    match tvs.load()?.1 {
        Route::Direct(pairing) => Ok(pairing.key),
        Route::Tool(_) => panic!("not a pairing"),
    }
}

fn active(tvs: &Tvs) -> Option<String> {
    tvs.active().map(|tv| tv.name)
}

fn loaded(tvs: &Tvs) -> Result<String, Failure> {
    tvs.load().map(|(id, _)| id)
}

#[test]
fn nothing_remembered_uses_the_first_usable_tv() {
    let (fake, tvs, _folder) = start(&[], None);
    assert_eq!(tvs.list(), Ok(vec![]));
    assert_eq!(
        (active(&tvs), loaded(&tvs)),
        (None, Err(Failure::NotPaired))
    );

    // Shown, so that the window can offer to pair it.
    fake.set(&[unpaired("Den", &[A])]);
    assert_eq!(active(&tvs).as_deref(), Some("Den"));
    assert_eq!(loaded(&tvs), Err(Failure::NotPaired));

    // One that was added and paired while LGKeys was running.
    let den = tv("Den", &[A]);
    fake.set(&[unpaired("Hall", &[B]), den.clone()]);
    assert_eq!(active(&tvs).as_deref(), Some("Den"));
    assert_eq!(loaded(&tvs), Ok(den.id));
}

#[test]
fn a_choice_survives_a_new_order_name_or_address() {
    let (den, hall) = (tv("TV", &[A]), tv("TV", &[B]));
    let (fake, tvs, _folder) = start(&[den.clone(), hall.clone()], Some(&hall));
    // The same name twice is fine, because names do not identify a TV.
    assert_eq!(loaded(&tvs), Ok(hall.id.clone()));
    fake.set(&[hall.clone(), den.clone()]);
    assert_eq!(loaded(&tvs), Ok(hall.id));
    let renamed = tv("Upstairs", &[C, B]);
    fake.set(&[den, renamed.clone()]);
    assert_eq!(active(&tvs).as_deref(), Some("Upstairs"));
    assert_eq!(loaded(&tvs), Ok(renamed.id));
}

#[test]
fn a_missing_or_unclear_choice_never_becomes_another_tv() {
    let (den, hall) = (tv("Den", &[A]), tv("Hall", &[B]));
    let (fake, tvs, _folder) = start(std::slice::from_ref(&den), Some(&hall));
    assert_eq!((active(&tvs), loaded(&tvs)), (None, Err(Failure::TvGone)));
    fake.set(&[den.clone(), unpaired("Hall", &[B])]);
    assert_eq!(loaded(&tvs), Err(Failure::NotPaired));
    fake.set(&[den.clone(), hall.clone(), tv("Copy", &[B])]);
    assert_eq!(loaded(&tvs), Err(Failure::TvGone));
    fake.set(&[den.clone(), tv("One", &[B, A]), tv("Two", &[B, C])]);
    assert_eq!(loaded(&tvs), Err(Failure::TvGone));
    fake.set(&[den, hall.clone()]);
    assert_eq!(loaded(&tvs), Ok(hall.id));
}

#[test]
fn the_menu_uses_displayed_ids_and_can_reconnect_the_same_tv() {
    let (den, hall) = (tv("TV", &[A]), tv("TV", &[B]));
    let (fake, tvs, _folder) = start(std::slice::from_ref(&den), Some(&den));
    let menu = tvs.list().unwrap();
    assert!(tvs.select_from(&menu, 0));
    assert!(!tvs.switch());
    fake.set(&[den.clone(), hall.clone(), unpaired("Other", &[C])]);
    let menu = tvs.list().unwrap();
    fake.set(&[hall.clone(), den]);
    for index in [-1, 2, 3] {
        assert!(!tvs.select_from(&menu, index));
    }
    assert!(tvs.select_from(&menu, 1));
    assert!(tvs.selected(&hall.id));
    assert!(tvs.switch());
    assert_eq!(loaded(&tvs), Ok(hall.id));
}

#[test]
fn adding_a_tv_never_redirects_a_pending_request() {
    let den = tv("Den", &[A]);
    for original in [&[][..], std::slice::from_ref(&den)] {
        let (_, tvs, _folder) = start(original, None);
        let before = loaded(&tvs);
        let hall = tvs.save("Hall", own("ours", &[B])).unwrap();
        tvs.select(&hall);
        assert_eq!(active(&tvs).as_deref(), Some("Hall"));
        assert_eq!(loaded(&tvs), before);
        assert!(tvs.switch());
        assert_eq!(loaded(&tvs), Ok(hall));
    }
}

#[test]
fn a_tv_in_both_places_shows_once_with_its_own_pairing() {
    let (fake, tvs, _folder) = start(&[tv("Den", &[A, B]), tv("Hall", &[C])], None);
    assert_eq!(key(&tvs).as_deref(), Ok("theirs"));
    // Chosen while it was only in the other source, and with one address less.
    let before = tvs.active().unwrap();
    tvs.select(&before.id);
    tvs.switch();
    let id = tvs.save("Den", own("ours", &[A])).unwrap();
    let list = tvs.list().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].own && !list[1].own);
    // The TV's other network adapter came along.
    assert_eq!(list[0].macs, [A, B]);
    assert_eq!(list[0].id, before.id);
    assert_eq!(key(&tvs).as_deref(), Ok("ours"));
    // It does not need the other source at all.
    for absent in [true, false] {
        if absent {
            fake.set(&[]);
        } else {
            fake.break_it();
        }
        assert_eq!(tvs.list().unwrap().len(), 1);
        assert_eq!(key(&tvs).as_deref(), Ok("ours"));
    }
    // Forgetting LGKeys' pairing leaves the other one.
    fake.set(&[tv("Den", &[A, B])]);
    assert_eq!(tvs.forget(&id), Ok(true));
    assert_eq!(key(&tvs).as_deref(), Ok("theirs"));
    assert_eq!(tvs.forget(&id), Ok(false));
}

#[test]
fn a_lost_pairing_can_use_the_same_tv_without_another_prompt() {
    let (fake, tvs, _folder) = start(&[], None);
    let id = tvs.save("Den", own("ours", &[A])).unwrap();
    tvs.select(&id);
    tvs.switch();
    let den = tv("Den", &[A, B]);
    fake.set(&[tv("Hall", &[C]), den.clone()]);
    assert_eq!(key(&tvs).as_deref(), Ok("ours"));
    tvs.refuse("ours");
    assert_eq!(tvs.active(), Some(den.clone()));
    assert_eq!(key(&tvs).as_deref(), Ok("theirs"));
    assert!(!tvs.can_pair(&[A], Some(&id)));
    assert_eq!(tvs.list().unwrap().len(), 2);
    fake.set(&[den.clone(), tv("Ambiguous", &[A])]);
    assert_eq!(loaded(&tvs), Err(Failure::PairAgain));
    fake.set(&[den]);
    tvs.refuse("theirs");
    assert_eq!(loaded(&tvs), Err(Failure::PairAgain));
    assert!(!tvs.can_pair(&[A], Some(&id)));
    fake.set(&[]);
    assert!(tvs.can_pair(&[A], Some(&id)));
}

#[test]
fn one_unreadable_source_does_not_hide_the_other() {
    let (fake, tvs, folder) = start(&[tv("Den", &[A])], None);
    std::fs::create_dir(folder.0.join("LGKeys")).unwrap();
    std::fs::write(folder.file(), "{").unwrap();
    assert_eq!(active(&tvs).as_deref(), Some("Den"));
    assert_eq!(key(&tvs).as_deref(), Ok("theirs"));
    // The chosen TV may be in the damaged file, so say that and not that it is gone.
    tvs.select("020000000002");
    tvs.switch();
    assert_eq!(key(&tvs), Err(Failure::Damaged));
    fake.set(&[]);
    assert_eq!(tvs.list(), Err(Failure::Damaged));
    fake.break_it();
    std::fs::remove_file(folder.file()).unwrap();
    assert_eq!(tvs.list(), Err(Failure::Unavailable));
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
    assert_eq!(parse_mac("02-00-00-00-00-Ab"), Some([2, 0, 0, 0, 0, 0xab]));
    assert_eq!(mac_text(&[2, 0, 0, 0, 0, 0xab]), "02:00:00:00:00:AB");
}

// Every call the worker makes, with the TV it went to.
type Calls = Rc<RefCell<Vec<String>>>;

struct Dial(Tvs, Calls);
struct Wire(String, Calls);

impl Connector for Dial {
    fn connect(&mut self, _: Instant) -> Result<Box<dyn backend::Tv>, Failure> {
        let (id, _) = self.0.load()?;
        Ok(Box::new(Wire(id, self.1.clone())))
    }
    fn switch(&mut self) -> bool {
        self.0.switch()
    }
}

impl backend::Tv for Wire {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        self.1.borrow_mut().push(format!("read {}", self.0));
        Ok(40)
    }
    fn set(&mut self, level: u8, _: Instant) -> Result<(), Failure> {
        self.1.borrow_mut().push(format!("set {level} {}", self.0));
        Ok(())
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        Err(Failure::Readback)
    }
}

struct Lent<'a>(&'a mut dyn backend::Tv);
impl backend::Tv for Lent<'_> {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        self.0.read(deadline)
    }
    fn set(&mut self, level: u8, deadline: Instant) -> Result<(), Failure> {
        self.0.set(level, deadline)
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        self.0.model(deadline)
    }
    fn disconnect(&mut self) -> bool {
        self.0.disconnect()
    }
}

#[test]
fn choosing_the_current_tv_reopens_the_connection() {
    let den = tv("Den", &[A]);
    let (fake, tvs, _folder) = start(std::slice::from_ref(&den), Some(&den));
    let calls = Calls::default();
    let mut tv = Backend::new(Dial(tvs.clone(), calls.clone()));
    let deadline = Instant::now() + Duration::from_secs(5);
    assert_eq!(backend::Tv::read(&mut tv, deadline), Ok(40));

    assert!(tvs.select_from(&tvs.list().unwrap(), 0));
    // The cached connection would still work. Only a fresh lookup can fail.
    fake.break_it();
    let (tx, rx) = mpsc::channel();
    tx.send(crate::Panel::new().reconnect()).unwrap();
    drop(tx);
    let events = RefCell::new(Vec::new());
    worker(Lent(&mut tv), rx, |e| events.borrow_mut().push(e));
    assert_eq!(calls.borrow().len(), 1);
    assert!(matches!(
        events.into_inner().as_slice(),
        [Event::Done(_, Err(Failure::Unavailable))]
    ));
}

#[test]
fn switching_drops_queued_changes_and_waits_for_the_worker() {
    let (den, hall) = (tv("Den", &[A]), tv("Hall", &[B]));
    let (_, tvs, _folder) = start(&[den.clone(), hall.clone()], None);
    let calls = Calls::default();
    let mut tv = Backend::new(Dial(tvs.clone(), calls.clone()));
    let deadline = || Instant::now() + Duration::from_secs(5);

    // Choosing alone changes nothing for a request that is already on its way.
    tvs.select(&hall.id);
    assert_eq!(active(&tvs).as_deref(), Some("Hall"));
    backend::Tv::read(&mut tv, deadline()).unwrap();
    assert_eq!(*calls.borrow(), [format!("read {}", den.id)]);
    calls.borrow_mut().clear();

    let (tx, rx) = mpsc::channel();
    tx.send(Request::new(1, Some(70))).unwrap();
    tx.send(Request {
        link: Link::Renew,
        ..Request::new(2, None)
    })
    .unwrap();
    drop(tx);
    let events = RefCell::new(Vec::new());
    worker(Lent(&mut tv), rx, |e| events.borrow_mut().push(e));
    assert_eq!(*calls.borrow(), [format!("read {}", hall.id)]);
    // The old model name goes before anything from the new TV arrives.
    let events = events.into_inner();
    assert!(matches!(&events[0], Event::Model(name) if name.is_empty()));
    assert!(matches!(events[1], Event::Done(2, Ok(40))));
    assert_eq!(events.len(), 2);

    // Reconnecting to the same TV is not a switch.
    assert!(!backend::Tv::disconnect(&mut tv));
}
