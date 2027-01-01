use super::*;
use crate::{
    backend::Backend,
    store::tests::Folder,
    tvs::{tests::Fake, Source},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

pub(crate) const OLD: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 8);
// On another network, as after a change of router.
pub(crate) const NEW: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 123);
const STALE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 99);
pub(crate) const MAC: Mac = [2, 0, 0, 0, 0, 9];
pub(crate) const OTHER: Mac = [2, 0, 0, 0, 0, 7];

fn end() -> Instant {
    Instant::now() + Duration::from_secs(8)
}

/// What answers on the made-up network.
#[derive(Default)]
pub(crate) struct Network {
    // Addresses that are missing here never answer.
    pub answers: Mutex<HashMap<Ipv4Addr, Option<Mac>>>,
    pub cached: Mutex<Vec<Ipv4Addr>>,
    // In the order the search hears them, repeats included.
    pub hints: Mutex<Vec<(Ipv4Addr, &'static str)>>,
    pub slow: AtomicBool,
    pub searches: AtomicUsize,
    pub checked: Mutex<Vec<Ipv4Addr>>,
}

impl Network {
    pub(crate) fn answer(&self, ip: Ipv4Addr, mac: Option<Mac>) {
        self.answers.lock().unwrap().insert(ip, mac);
    }
    fn silent(&self, ip: Ipv4Addr) {
        self.answers.lock().unwrap().remove(&ip);
    }
    fn hint(&self, ip: Ipv4Addr) {
        self.hints.lock().unwrap().push((ip, ""));
    }
    fn searches(&self) -> usize {
        self.searches.load(Ordering::Relaxed)
    }
}

impl Lan for Arc<Network> {
    fn candidates(&self, _: &[Mac], _: Instant) -> Result<Vec<Ipv4Addr>, Failure> {
        Ok(self.cached.lock().unwrap().clone())
    }
    fn probe(&self, ip: Ipv4Addr, reply: &Sender<Seen>) {
        self.checked.lock().unwrap().push(ip);
        let Some(mac) = self.answers.lock().unwrap().get(&ip).copied() else {
            return;
        };
        let reply = reply.clone();
        let slow = self.slow.load(Ordering::Relaxed);
        std::thread::spawn(move || {
            if slow {
                // The first ARP request was lost and Windows sent another.
                std::thread::sleep(Duration::from_millis(1150));
            }
            let _ = reply.send(Seen::Mac(ip, mac));
        });
    }
    fn search(&self, _: Instant, reply: &Sender<Seen>) {
        self.searches.fetch_add(1, Ordering::Relaxed);
        for (ip, name) in self.hints.lock().unwrap().iter() {
            reply.send(Seen::Hint(*ip, name.to_string())).unwrap();
        }
        reply.send(Seen::Searched).unwrap();
    }
}

fn find(lan: &Arc<Network>, end: Instant) -> Result<Ipv4Addr, Failure> {
    locate(lan, Some(OLD), &[MAC], end)
}

#[test]
fn live_saved_address_needs_no_discovery_and_expiry_does_no_io() {
    let lan = Arc::new(Network::default());
    lan.answer(OLD, Some(MAC));
    assert_eq!(find(&lan, end()), Ok(OLD));
    assert_eq!(find(&lan, Instant::now()), Err(Failure::Timeout));
    assert_eq!(lan.searches(), 0);
    assert_eq!(*lan.checked.lock().unwrap(), [OLD]);
}

#[test]
fn recover_cold_cache_and_reassigned_lease_but_refuse_stale_or_ambiguous_matches() {
    let lan = Arc::new(Network::default());
    lan.answer(OLD, None);
    lan.answer(NEW, Some(MAC));
    lan.hint(NEW);
    assert_eq!(find(&lan, end()), Ok(NEW));
    *lan.cached.lock().unwrap() = vec![NEW, NEW, Ipv4Addr::LOCALHOST];
    lan.answer(OLD, Some(OTHER));
    assert_eq!(find(&lan, end()), Ok(NEW));
    assert_eq!(lan.searches(), 1);
    lan.answer(OLD, Some(MAC));
    assert_eq!(find(&lan, end()), Err(Failure::Unavailable));
    lan.answer(OLD, None);
    lan.answer(NEW, Some(OTHER));
    assert_eq!(find(&lan, end()), Err(Failure::Unavailable));
}

#[test]
fn stale_cached_hint_cannot_suppress_discovery() {
    let lan = Arc::new(Network::default());
    *lan.cached.lock().unwrap() = vec![STALE];
    lan.answer(NEW, Some(MAC));
    lan.hint(NEW);
    assert_eq!(find(&lan, end()), Ok(NEW));
    assert_eq!(lan.searches(), 1);
    assert_eq!(*lan.checked.lock().unwrap(), [OLD, STALE, NEW]);
}

#[test]
fn a_repeated_arp_request_still_finds_a_live_or_moved_tv() {
    let lan = Arc::new(Network::default());
    lan.slow.store(true, Ordering::Relaxed);
    lan.answer(OLD, Some(MAC));
    assert_eq!(find(&lan, limit(end(), 3000)), Ok(OLD));
    lan.silent(OLD);
    lan.answer(NEW, Some(MAC));
    lan.hint(NEW);
    assert_eq!(find(&lan, limit(end(), 3000)), Ok(NEW));
}

#[test]
fn only_webos_search_responses_can_supply_hints() {
    let reply = |rest: &str| webos_reply(format!("HTTP/1.1 200 OK\r\n{rest}").as_bytes());
    let st = "st: urn:lge-com:service:webos-second-screen:1\r\n";
    assert_eq!(reply(&format!("{st}\r\n")).as_deref(), Some(""));
    assert_eq!(reply("ST: upnp:rootdevice\r\n"), None);
    assert_eq!(reply(&format!("\r\n{st}")), None);
    assert_eq!(webos_reply(&[255]), None);
    for (sent, shown) in [
        ("%5bLG%5d%20webOS%20TV%20OLED55G5WUA", "OLED55G5WUA"),
        ("Living room", "Living room"),
        ("50%", "50%"),
        ("a%0d%0ab%zz", "ab%zz"),
        ("%ff", "\u{fffd}"),
    ] {
        let name = reply(&format!("DLNADeviceName.lge.com: {sent}\r\n{st}"));
        assert_eq!(name.as_deref(), Some(shown));
    }
    let long = reply(&format!("DLNADeviceName.lge.com: {}\r\n{st}", "x".repeat(900)));
    assert_eq!(long.unwrap().len(), 48);
}

#[derive(Clone, Default)]
struct Transport(Rc<RefCell<Calls>>);
#[derive(Default)]
struct Calls {
    opened: Vec<Ipv4Addr>,
    used: Vec<String>,
    problem: Option<Failure>,
}
impl Direct for Transport {
    fn open(&mut self, tv: &Pairing, _: Instant) -> Result<Box<dyn Tv>, Failure> {
        let mut calls = self.0.borrow_mut();
        calls.opened.push(tv.ip);
        match calls.problem {
            Some(problem) => Err(problem),
            None => Ok(Box::new(self.clone())),
        }
    }
}
impl Tv for Transport {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        self.0.borrow_mut().used.push("read".into());
        Ok(40)
    }
    fn set(&mut self, v: u8, _: Instant) -> Result<(), Failure> {
        self.0.borrow_mut().used.push(format!("set {v}"));
        Err(Failure::Timeout)
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        Err(Failure::Readback)
    }
}

struct Fixture {
    folder: Folder,
    lan: Arc<Network>,
    transport: Transport,
    other: Fake,
}
impl Fixture {
    // The TV is at NEW, and the saved address is OLD.
    fn new() -> Self {
        let lan = Arc::new(Network::default());
        lan.answer(OLD, None);
        lan.answer(NEW, Some(MAC));
        lan.hint(NEW);
        let other = Fake::default();
        other.set(&[]);
        Self {
            folder: Folder::new(),
            lan,
            transport: Transport::default(),
            other,
        }
    }
    fn tvs(&self) -> Tvs {
        Tvs::new(self.folder.store(), self.other.clone(), None, |_| {})
    }
    fn dialer(&self) -> Dialer<Arc<Network>, Transport> {
        Dialer::with(self.tvs(), self.lan.clone(), self.transport.clone())
    }
    fn save(&self) -> String {
        let pairing = Pairing {
            ip: OLD,
            key: "synthetic".into(),
            macs: vec![MAC],
        };
        self.folder.store().save("Den", &pairing).unwrap()
    }
}

#[test]
fn a_moved_tv_is_found_and_its_address_saved() {
    for own in [true, false] {
        let f = Fixture::new();
        if own {
            f.save();
        } else {
            f.other.set(&[crate::tvs::tests::tv("Den", &[MAC])]);
        }
        let mut dial = f.dialer();
        assert!(dial.connect(end()).is_ok());
        assert_eq!(f.transport.0.borrow().opened, [NEW]);
        assert!(!dial.changed());
        // The next start goes straight there, and the other source is untouched.
        assert_eq!(f.tvs().active().unwrap().ip, Some(NEW));
        assert_eq!(f.tvs().active().unwrap().own, own);
        if !own {
            assert_eq!(f.other.list().unwrap()[0].ip, Some(OLD));
        }
        assert!(f.dialer().connect(end()).is_ok());
        assert_eq!(f.lan.searches(), 1);
    }
}

#[test]
fn a_tv_that_does_not_answer_keeps_its_saved_address() {
    let f = Fixture::new();
    f.save();
    f.transport.0.borrow_mut().problem = Some(Failure::Timeout);
    assert_eq!(f.dialer().connect(end()).err(), Some(Failure::Timeout));
    assert_eq!(f.tvs().active().unwrap().ip, Some(OLD));
    // Something else has the address now, so the key is not sent at all.
    f.lan.answer(NEW, Some(OTHER));
    assert_eq!(f.dialer().connect(end()).err(), Some(Failure::Unavailable));
    assert_eq!(f.transport.0.borrow().opened, [NEW]);
}

#[test]
fn a_refused_key_is_never_sent_twice() {
    for own in [true, false] {
        let f = Fixture::new();
        if own {
            f.save();
        } else {
            f.other.set(&[crate::tvs::tests::tv("Den", &[MAC])]);
        }
        f.transport.0.borrow_mut().problem = Some(Failure::PairAgain);
        let mut tv = Backend::new(f.dialer());
        for _ in 0..3 {
            assert_eq!(tv.read(end()), Err(Failure::PairAgain));
            tv.disconnect();
        }
        // Nor after starting LGKeys again.
        assert_eq!(f.dialer().connect(end()).err(), Some(Failure::PairAgain));
        assert_eq!(f.transport.0.borrow().opened, [NEW]);
    }
}

#[test]
fn uncertain_write_then_move_is_read_back_without_a_second_write() {
    let f = Fixture::new();
    f.save();
    f.lan.answer(OLD, Some(MAC));
    f.lan.answer(NEW, None);
    let mut tv = Backend::new(f.dialer());
    assert_eq!(tv.set(40, end()), Ok(()));
    f.lan.answer(OLD, Some(OTHER));
    f.lan.answer(NEW, Some(MAC));
    assert_eq!(tv.read(end()), Ok(40));
    let calls = f.transport.0.borrow();
    assert_eq!(calls.opened, [OLD, NEW]);
    assert_eq!(calls.used, ["set 40", "read"]);
}

#[test]
fn a_forgotten_tv_closes_its_open_connection() {
    let f = Fixture::new();
    let id = f.save();
    let tvs = f.tvs();
    let mut tv = Backend::new(Dialer::with(
        tvs.clone(),
        f.lan.clone(),
        f.transport.clone(),
    ));
    assert_eq!(tv.read(end()), Ok(40));
    assert_eq!(tvs.forget(&id), Ok(true));
    assert_eq!(tv.set(60, end()), Err(Failure::NotPaired));
    assert_eq!(f.transport.0.borrow().used, ["read"]);
}

#[cfg(unix)]
#[test]
fn the_mock_tool_controls_a_tv_without_encryption() {
    use crate::companion::Companion;
    use std::{fs, os::unix::fs::PermissionsExt};
    let f = Fixture::new();
    let (json, exe) = (f.folder.0.join("config.json"), f.folder.0.join("tool"));
    let raw = r#"{"Device2":{"Name":"Old","SessionKey":"synthetic","NewSockConnect":false}}"#;
    fs::write(&json, raw).unwrap();
    let code = r#"#!/bin/sh
set -eu
case "$*" in
  '-backlight 40 Device2') echo 'Cannot relay luna response';;
  '-ok backlight -get_system_settings picture ["backlight"] Device2') echo 40;;
  '-ok modelName -request system/getSystemInfo Device2') echo OLED42X1;;
  *) exit 4;;
esac
"#;
    fs::write(&exe, code).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let tvs = Tvs::new(
        f.folder.store(),
        Companion::new(json, exe),
        None,
        |_| {},
    );
    let mut tv = Backend::new(Dialer::with(tvs, f.lan.clone(), f.transport.clone()));
    assert_eq!(tv.set(40, end()), Ok(()));
    assert_eq!(tv.read(end()), Ok(40));
    assert_eq!(tv.model(end()).unwrap(), "OLED42X1");
    assert!(f.transport.0.borrow().opened.is_empty());
}
