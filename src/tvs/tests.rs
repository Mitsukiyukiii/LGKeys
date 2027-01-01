use super::*;
use crate::{
    backend::{self, Backend, Connector},
    worker, Event, Link, Request,
};
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Instant};

const A: Mac = [2, 0, 0, 0, 0, 1];
const B: Mac = [2, 0, 0, 0, 0, 2];
const C: Mac = [2, 0, 0, 0, 0, 3];

/// A source with no file behind it, whose TVs a test can change.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Vec<Tv>>>);

impl Fake {
    fn set(&self, tvs: &[Tv]) {
        *self.0.lock().unwrap() = tvs.to_vec();
    }
}

impl Source for Fake {
    fn stamp(&self) -> Option<SystemTime> {
        None
    }
    fn list(&self) -> Result<Vec<Tv>, Failure> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn load(&self, id: &str) -> Result<Option<Saved>, Failure> {
        let list = self.list()?;
        let tv = list.iter().find(|tv| tv.id == id).unwrap();
        Ok(Some(Saved {
            tv: Pairing {
                id: tv.id.clone(),
                ip: tv.ip.unwrap(),
                key: "synthetic".into(),
                macs: tv.macs.clone(),
            },
            raw: String::new(),
        }))
    }
    fn unchanged(&self, _: &Saved) -> bool {
        true
    }
    fn save_ip(&self, _: &Saved, _: Ipv4Addr) -> Result<(), Failure> {
        Ok(())
    }
}

fn tv(name: &str, macs: &[Mac]) -> Tv {
    Tv {
        id: identity(macs, name),
        name: name.into(),
        ip: Some(Ipv4Addr::new(10, 0, 0, 1)),
        macs: macs.to_vec(),
        usable: true,
    }
}

fn unpaired(name: &str, macs: &[Mac]) -> Tv {
    Tv {
        usable: false,
        ..tv(name, macs)
    }
}

fn start(tvs: &[Tv], remembered: Option<&Tv>) -> (Fake, Tvs) {
    let fake = Fake::default();
    fake.set(tvs);
    let all = Tvs::new(fake.clone(), remembered.map(|tv| tv.id.clone()), |_| {});
    (fake, all)
}

fn active(tvs: &Tvs) -> Option<String> {
    tvs.active().map(|tv| tv.name)
}

fn loaded(tvs: &Tvs) -> Result<String, Failure> {
    tvs.load().map(|(id, _)| id)
}

#[test]
fn nothing_remembered_uses_the_first_usable_tv() {
    let (fake, tvs) = start(&[], None);
    assert_eq!(tvs.list(), Ok(vec![]));
    assert_eq!((active(&tvs), loaded(&tvs)), (None, Err(Failure::NotPaired)));

    fake.set(&[unpaired("Den", &[A])]);
    assert_eq!((active(&tvs), loaded(&tvs)), (None, Err(Failure::NotPaired)));

    // One that was added and paired while LGKeys was running.
    let den = tv("Den", &[A]);
    fake.set(&[unpaired("Hall", &[B]), den.clone()]);
    assert_eq!(active(&tvs).as_deref(), Some("Den"));
    assert_eq!(loaded(&tvs), Ok(den.id));
    assert!(!tvs.add());
}

#[test]
fn a_choice_survives_a_new_order_name_or_address() {
    let (den, hall) = (tv("TV", &[A]), tv("TV", &[B]));
    let (fake, tvs) = start(&[den.clone(), hall.clone()], Some(&hall));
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
    let (fake, tvs) = start(&[den.clone()], Some(&hall));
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

// Every call the worker makes, with the TV it went to.
type Calls = Rc<RefCell<Vec<String>>>;

struct Dial(Tvs, Calls);
struct Wire(String, Calls);

impl Connector for Dial {
    type Session = Wire;
    fn connect(&mut self, _: Instant) -> Result<Option<Wire>, Failure> {
        let (id, _) = self.0.load()?;
        Ok(Some(Wire(id, self.1.clone())))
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

struct NoTool;
impl backend::Tv for NoTool {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        panic!("fallback used")
    }
    fn set(&mut self, _: u8, _: Instant) -> Result<(), Failure> {
        panic!("fallback used")
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        panic!("fallback used")
    }
}

#[test]
fn switching_drops_queued_changes_and_waits_for_the_worker() {
    let (den, hall) = (tv("Den", &[A]), tv("Hall", &[B]));
    let (_, tvs) = start(&[den.clone(), hall.clone()], None);
    let calls = Calls::default();
    let mut tv = Backend::new(Dial(tvs.clone(), calls.clone()), NoTool);
    let deadline = || Instant::now() + std::time::Duration::from_secs(5);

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
