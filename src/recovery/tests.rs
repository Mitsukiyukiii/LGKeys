use super::*;
use crate::backend::Backend;
use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

const OLD: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 8);
const NEW: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 123);
const STALE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 99);
const MAC: [u8; 6] = [2, 0, 0, 0, 0, 9];
const OTHER: [u8; 6] = [2, 0, 0, 0, 0, 7];

fn config(ip: Ipv4Addr) -> String {
    format!(
        r#"{{"Device1":{{"IP":"{ip}","SessionKey":"synthetic","MAC":["020000000009"],"NewSockConnect":true}}}}"#
    )
}

fn pairing(ip: Ipv4Addr) -> Pairing {
    Pairing {
        ip,
        key: "synthetic".into(),
        macs: vec![MAC],
    }
}

fn end() -> Instant {
    Instant::now() + Duration::from_secs(8)
}

#[derive(Default)]
struct Network {
    old: Cell<Option<[u8; 6]>>,
    new: Cell<Option<[u8; 6]>>,
    cached: Cell<bool>,
    old_timeout: Cell<bool>,
    stale_hint: Cell<bool>,
    slow: Cell<bool>,
    refreshes: Cell<usize>,
    checked: RefCell<Vec<Ipv4Addr>>,
}

impl Lan for Rc<Network> {
    fn probe(&self, ip: Ipv4Addr, reply: &Sender<Seen>) {
        self.checked.borrow_mut().push(ip);
        let mac = match ip {
            OLD if self.old_timeout.get() => return,
            OLD => self.old.get(),
            STALE => return,
            NEW => self.new.get(),
            _ => panic!("unexpected destination"),
        };
        let reply = reply.clone();
        let slow = self.slow.get();
        std::thread::spawn(move || {
            if slow {
                // The first ARP request was lost and Windows sent another.
                std::thread::sleep(Duration::from_millis(1150));
            }
            let _ = reply.send(Seen::Mac(ip, mac));
        });
    }
    fn candidates(
        &self,
        _: Ipv4Addr,
        macs: &[[u8; 6]],
        _: Instant,
    ) -> Result<Vec<Ipv4Addr>, Failure> {
        assert_eq!(macs, [MAC]);
        Ok(if self.stale_hint.get() {
            vec![STALE]
        } else if self.cached.get() && self.new.get().is_some() {
            vec![NEW, NEW, Ipv4Addr::LOCALHOST]
        } else {
            vec![]
        })
    }
    fn search(&self, _: Ipv4Addr, _: Instant, reply: &Sender<Seen>) {
        self.refreshes.set(self.refreshes.get() + 1);
        reply.send(Seen::Hint(NEW)).unwrap();
        reply.send(Seen::Searched).unwrap();
    }
}

#[test]
fn live_saved_address_needs_no_discovery_and_expiry_does_no_io() {
    let tv = pairing(OLD);
    let lan = Rc::new(Network::default());
    lan.old.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, end()), Ok(OLD));
    assert_eq!(locate(&lan, &tv, Instant::now()), Err(Failure::Timeout));
    assert_eq!(lan.refreshes.get(), 0);
    assert_eq!(*lan.checked.borrow(), [OLD]);
}

#[test]
fn recover_cold_cache_and_reassigned_lease_but_refuse_stale_or_ambiguous_matches() {
    let tv = pairing(OLD);
    let lan = Rc::new(Network::default());
    lan.new.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, end()), Ok(NEW));
    lan.cached.set(true);
    lan.old.set(Some(OTHER));
    assert_eq!(locate(&lan, &tv, end()), Ok(NEW));
    assert_eq!(lan.refreshes.get(), 1);
    lan.old.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, end()), Err(Failure::Unavailable));
    lan.old.set(None);
    lan.new.set(Some(OTHER));
    assert_eq!(locate(&lan, &tv, end()), Err(Failure::Unavailable));
}

#[test]
fn stale_cached_hint_cannot_suppress_discovery() {
    let tv = pairing(OLD);
    let lan = Rc::new(Network::default());
    lan.old_timeout.set(true);
    lan.stale_hint.set(true);
    lan.new.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, end()), Ok(NEW));
    assert_eq!(lan.refreshes.get(), 1);
    assert_eq!(*lan.checked.borrow(), [OLD, STALE, NEW]);
}

#[test]
fn a_repeated_arp_request_still_finds_a_live_or_moved_tv() {
    let tv = pairing(OLD);
    let lan = Rc::new(Network::default());
    lan.slow.set(true);
    lan.old.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, limit(end(), 3000)), Ok(OLD));
    assert_eq!(confirm(&lan, &tv, OLD, end()), Ok(true));
    lan.old.set(None);
    lan.old_timeout.set(true);
    lan.new.set(Some(MAC));
    assert_eq!(locate(&lan, &tv, limit(end(), 3000)), Ok(NEW));
}

#[test]
fn only_webos_search_responses_can_supply_hints() {
    assert!(webos_reply(
        b"HTTP/1.1 200 OK\r\nst: urn:lge-com:service:webos-second-screen:1\r\n\r\n"
    ));
    assert!(!webos_reply(b"HTTP/1.1 200 OK\r\nST: upnp:rootdevice\r\n"));
    assert!(!webos_reply(
        b"HTTP/1.1 200 OK\r\n\r\nST: urn:lge-com:service:webos-second-screen:1"
    ));
    assert!(!webos_reply(&[255]));
}

struct Settings(PathBuf);
impl Settings {
    fn new() -> Self {
        use std::io::Write;
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "lgkeys-lease-{}-{}.sh.json",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::File::create_new(&path)
            .unwrap()
            .write_all(config(OLD).as_bytes())
            .unwrap();
        Self(path)
    }
    // The mock tool on Unix sits beside its settings.
    fn source(&self) -> Source {
        Source::new(self.0.clone(), self.0.with_extension(""))
    }
    fn check(&self, ip: Ipv4Addr) {
        assert!(fs::read_to_string(&self.0).unwrap() == config(ip));
    }
}
impl Drop for Settings {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Default)]
struct Transport {
    opened: Vec<Ipv4Addr>,
    offline: bool,
    reject: bool,
    session: Calls,
}
impl Direct for Transport {
    type Session = Calls;
    fn open(&mut self, tv: &Pairing, _: Instant) -> Result<Option<Calls>, Failure> {
        self.opened.push(tv.ip);
        Ok((!self.offline).then(|| self.session.clone()))
    }
    fn check_peer(&self, _: &Pairing, _: Instant) -> Result<(), Failure> {
        if self.reject {
            Err(Failure::Unavailable)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Default)]
struct Calls(Rc<RefCell<Vec<String>>>);
impl Tv for Calls {
    fn read(&mut self, _: Instant) -> Result<u8, Failure> {
        self.0.borrow_mut().push("read".into());
        Ok(40)
    }
    fn set(&mut self, v: u8, _: Instant) -> Result<(), Failure> {
        self.0.borrow_mut().push(format!("set {v}"));
        Err(Failure::Timeout)
    }
    fn model(&mut self, _: Instant) -> Result<String, Failure> {
        self.0.borrow_mut().push("model".into());
        Ok("OLED42X1".into())
    }
}

#[test]
fn registration_updates_the_address_and_preserves_the_socket() {
    let settings = Settings::new();
    let lan = Rc::new(Network::default());
    lan.new.set(Some(MAC));
    let mut dial = Dialer::with(settings.source(), lan, Transport::default());
    assert!(dial.connect(end()).unwrap().is_some());
    assert_eq!(dial.direct.opened, [NEW]);
    settings.check(NEW);
    assert!(!dial.changed());
}

#[test]
fn read_only_validation_does_not_persist_a_move() {
    let settings = Settings::new();
    let lan = Rc::new(Network::default());
    lan.new.set(Some(MAC));
    let mut dial = Dialer::with(settings.source(), lan, Transport::default());
    dial.read_only = true;
    assert!(dial.connect(end()).unwrap().is_some());
    assert_eq!(dial.before_cli(end()), Err(Failure::Unavailable));
    settings.check(OLD);
}

#[test]
fn uncertain_write_then_move_verifies_by_cli_without_a_second_write() {
    let settings = Settings::new();
    let lan = Rc::new(Network::default());
    lan.old.set(Some(MAC));
    let direct = Transport::default();
    let calls = direct.session.clone();
    let cli = Calls::default();
    let mut backend = Backend::new(
        Dialer::with(settings.source(), lan.clone(), direct),
        cli.clone(),
    );
    assert_eq!(backend.set(40, end()), Ok(()));
    lan.old.set(Some(OTHER));
    lan.new.set(Some(MAC));
    assert_eq!(backend.read(end()), Ok(40));
    settings.check(NEW);
    assert_eq!(*calls.0.borrow(), ["set 40"]);
    assert_eq!(*cli.0.borrow(), ["read"]);
    lan.new.set(Some(OTHER));
    assert_eq!(backend.model(end()), Err(Failure::Unavailable));
    assert_eq!(backend.set(80, end()), Err(Failure::Unavailable));
    assert_eq!(*cli.0.borrow(), ["read"]);
}

#[test]
fn failed_endpoint_check_blocks_both_config_mutation_and_cli() {
    let settings = Settings::new();
    let lan = Rc::new(Network::default());
    lan.new.set(Some(MAC));
    let direct = Transport {
        offline: true,
        reject: true,
        ..Transport::default()
    };
    let cli = Calls::default();
    let mut backend = Backend::new(
        Dialer::with(settings.source(), lan, direct),
        cli.clone(),
    );
    assert_eq!(backend.set(40, end()), Err(Failure::Unavailable));
    settings.check(OLD);
    assert!(cli.0.borrow().is_empty());
}

#[test]
fn a_removed_pairing_stops_both_routes_until_it_is_back() {
    let settings = Settings::new();
    let exe = settings.0.with_extension("");
    fs::write(&exe, "").unwrap();
    let lan = Rc::new(Network::default());
    lan.old.set(Some(MAC));
    let direct = Transport::default();
    let calls = direct.session.clone();
    let cli = Calls::default();
    let mut backend = Backend::new(Dialer::with(settings.source(), lan, direct), cli.clone());
    assert_eq!(backend.read(end()), Ok(40));
    fs::write(&settings.0, "{}").unwrap();
    backend.disconnect();
    assert_eq!(backend.set(60, end()), Err(Failure::NotPaired));
    fs::remove_file(&exe).unwrap();
    assert_eq!(backend.read(end()), Err(Failure::NoCompanion));
    fs::write(&settings.0, config(OLD)).unwrap();
    assert_eq!(backend.read(end()), Ok(40));
    assert_eq!(*calls.0.borrow(), ["read", "read"]);
    assert!(cli.0.borrow().is_empty());
}

#[cfg(unix)]
#[test]
fn mock_companion_reopens_the_updated_config_on_each_fallback() {
    use std::os::unix::fs::PermissionsExt;
    let settings = Settings::new();
    let exe = settings.0.with_extension("");
    let code = r#"#!/bin/sh
set -eu
grep -Fq '"IP":"10.0.0.123"' "$0.json" || exit 3
case "$*" in
  '-backlight 40 Device1') echo 'Cannot relay luna response';;
  '-ok backlight -get_system_settings picture ["backlight"] Device1') echo 40;;
  '-ok modelName -request system/getSystemInfo Device1') echo OLED42X1;;
  *) exit 4;;
esac
"#;
    fs::write(&exe, code).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let lan = Rc::new(Network::default());
    lan.old_timeout.set(true);
    lan.cached.set(true);
    lan.new.set(Some(MAC));
    let direct = Transport {
        offline: true,
        ..Transport::default()
    };
    let mut backend = Backend::new(
        Dialer::with(settings.source(), lan, direct),
        settings.source().cli(),
    );
    assert_eq!(backend.set(40, end()), Ok(()));
    assert_eq!(backend.read(end()), Ok(40));
    assert_eq!(backend.model(end()).unwrap(), "OLED42X1");
    settings.check(NEW);
    fs::remove_file(exe).unwrap();
}
