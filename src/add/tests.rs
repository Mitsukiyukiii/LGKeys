use super::*;
use crate::{
    recovery::tests::{Network, MAC, NEW, OLD, OTHER},
    store::tests::Folder,
    tvs::tests::{tv, Fake},
};
use json::object;
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicUsize, Ordering},
};

const THIRD: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 30);
const LAMP: Mac = [2, 0, 0, 0, 0, 5];

/// A TV that gives these replies, then waits until it is stopped.
#[derive(Clone, Default)]
struct Phone {
    replies: Arc<Mutex<VecDeque<String>>>,
    dialed: Arc<Mutex<Vec<Ipv4Addr>>>,
    asked: Arc<AtomicUsize>,
    on_accept: Option<Arc<dyn Fn() + Send + Sync>>,
    off: bool,
}

struct Call {
    phone: Phone,
    stopped: mpsc::Receiver<()>,
}

impl Dial for Phone {
    fn dial(&self, ip: Ipv4Addr, _: Instant) -> Result<(Box<dyn Wire>, Stop), Failure> {
        self.dialed.lock().unwrap().push(ip);
        if self.off {
            return Err(Failure::Timeout);
        }
        let (tx, stopped) = mpsc::channel();
        let call = Call {
            phone: self.clone(),
            stopped,
        };
        let stop = move || {
            let _ = tx.send(());
        };
        Ok((Box::new(call), Box::new(stop)))
    }
}

impl Wire for Call {
    fn send(&mut self, _: String, _: Instant) -> Result<(), Failure> {
        self.phone.asked.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn receive(&mut self, _: Instant) -> Result<String, Failure> {
        if let Some(reply) = self.phone.replies.lock().unwrap().pop_front() {
            if reply.contains("registered") {
                if let Some(on_accept) = &self.phone.on_accept {
                    on_accept();
                }
            }
            return Ok(reply);
        }
        let _ = self.stopped.recv_timeout(Duration::from_secs(20));
        Err(Failure::Timeout)
    }
}

fn prompt() -> String {
    object! {"id":"register_0","type":"response","payload":{"pairingType":"PROMPT"}}.dump()
}
fn accepted(key: &str) -> String {
    object! {"id":"register_0","type":"registered","payload":{"client-key":key}}.dump()
}
fn error(text: &str) -> String {
    object! {"id":"register_0","type":"error","error":text}.dump()
}

struct Room {
    folder: Folder,
    lan: Arc<Network>,
    other: Fake,
    phone: Phone,
    tvs: Tvs,
    events: mpsc::Receiver<Event>,
    adder: Adder<Arc<Network>, Phone>,
}

impl Room {
    fn new(replies: &[String], off: bool) -> Self {
        let (folder, lan, other) = (Folder::new(), Arc::new(Network::default()), Fake::default());
        other.set(&[]);
        lan.answer(OLD, Some(MAC));
        let phone = Phone {
            replies: Arc::new(Mutex::new(replies.to_vec().into())),
            off,
            ..Phone::default()
        };
        let tvs = Tvs::new(folder.store(), other.clone(), None, |_| {});
        let (tx, events) = mpsc::channel();
        let send = move |event| {
            let _ = tx.send(event);
        };
        let adder = Adder::with(tvs.clone(), lan.clone(), phone.clone(), send);
        Self {
            folder,
            lan,
            other,
            phone,
            tvs,
            events,
            adder,
        }
    }
    fn next(&self) -> Adding {
        match self.events.recv_timeout(Duration::from_secs(10)) {
            Ok(Event::Adding(_, state)) => state,
            other => panic!("unexpected {other:?}"),
        }
    }
    fn quiet(&self) {
        let event = self.events.recv_timeout(Duration::from_millis(300));
        assert!(event.is_err(), "unexpected {event:?}");
    }
}

fn found() -> Found {
    Found {
        name: "LG G5".into(),
        model: None,
        ip: OLD,
        mac: MAC,
        known: None,
    }
}

#[test]
fn search_lists_each_tv_once_from_every_adapter() {
    let room = Room::new(&[], false);
    room.other.set(&[tv("Hall", &[OTHER])]);
    room.lan.answer(NEW, Some(OTHER));
    // One TV with two addresses, and one that is gone by now.
    room.lan.answer(THIRD, Some(MAC));
    let gone = Ipv4Addr::new(10, 0, 0, 31);
    room.lan.answer(gone, None);
    *room.lan.hints.lock().unwrap() = vec![
        (NEW, "Something"),
        (OLD, "OLED55G5WUA"),
        (OLD, "OLED55G5WUA"),
        (THIRD, "OLED55G5WUA"),
        (gone, ""),
        (NEW, "Something"),
    ];
    room.adder.search();
    assert_eq!(room.next(), Adding::Searching);
    let Adding::Found(list) = room.next() else {
        panic!("expected a list");
    };
    assert_eq!(list.len(), 2);
    let g5 = list.iter().find(|tv| tv.mac == MAC).unwrap();
    assert_eq!((g5.name.as_str(), g5.known), ("LG G5", None));
    assert_eq!(g5.model.as_deref(), Some("OLED55G5WUA"));
    let hall = list.iter().find(|tv| tv.mac == OTHER).unwrap();
    assert_eq!(
        (hall.name.as_str(), hall.known),
        ("Hall", Some(Known::Companion))
    );
    assert_eq!((hall.ip, &hall.model), (NEW, &None));
    // Looking never contacts a TV.
    assert!(room.phone.dialed.lock().unwrap().is_empty());
    room.quiet();
}

#[test]
fn queued_results_expire_even_if_cancel_arrives_after_search() {
    let room = Room::new(&[], false);
    room.adder.search();
    assert_eq!(room.next(), Adding::Searching);
    let Event::Adding(job, Adding::Found(_)) =
        room.events.recv_timeout(Duration::from_secs(10)).unwrap()
    else {
        panic!("expected search results");
    };
    assert!(room.adder.current(job));
    room.adder.cancel();
    assert!(!room.adder.current(job));
    room.adder.search();
    assert_eq!(room.next(), Adding::Searching);
    assert!(!room.adder.current(job));
    assert_eq!(room.next(), Adding::Found(vec![]));
}

#[test]
fn an_address_can_be_entered_when_nothing_is_found() {
    let room = Room::new(&[], false);
    room.adder.search();
    assert_eq!(room.next(), Adding::Searching);
    assert_eq!(room.next(), Adding::Found(vec![]));
    for bad in ["", "tv", "10.0.0", "8.8.8.8", "127.0.0.1", "::1"] {
        room.adder.look_up(bad);
        assert_eq!(room.next(), Adding::Searching);
        assert_eq!(room.next(), Adding::BadAddress);
    }
    room.adder.look_up(" 10.0.0.8 ");
    assert_eq!(room.next(), Adding::Searching);
    let Adding::Found(list) = room.next() else {
        panic!("expected a list");
    };
    assert_eq!((list.len(), list[0].mac), (1, MAC));
    assert_eq!(list[0].name, "LG TV");
}

#[test]
fn an_accepted_tv_is_saved_selected_and_used() {
    let room = Room::new(&[prompt(), accepted("new-key")], false);
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    let Adding::Paired(id) = room.next() else {
        panic!("expected a pairing");
    };
    let active = room.tvs.active().unwrap();
    assert_eq!((active.id, active.own), (id, true));
    assert_eq!((active.name.as_str(), active.ip), ("LG G5", Some(OLD)));
    // The worker moves at the next Link::Renew.
    assert!(room.tvs.switch());
    assert!(room.tvs.load().is_ok());
    assert_eq!(room.phone.asked.load(Ordering::Relaxed), 1);
    // Too late to take back.
    room.adder.cancel();
    room.quiet();
    assert_eq!(room.tvs.list().unwrap().len(), 1);
}

#[test]
fn every_other_answer_saves_nothing() {
    for (replies, off, prompted, why) in [
        (
            vec![prompt(), error("403 cancelled")],
            false,
            true,
            Stopped::Declined,
        ),
        (
            vec![error(
                "403 Pairing rejected: blacklisted certificate detected",
            )],
            false,
            false,
            Stopped::Refused,
        ),
        (vec![prompt(), accepted("")], false, true, Stopped::NoAnswer),
        (vec![], true, false, Stopped::NoAnswer),
    ] {
        let room = Room::new(&replies, off);
        room.adder.pair(&found());
        assert_eq!(room.next(), Adding::Connecting);
        if prompted {
            assert_eq!(room.next(), Adding::Accept);
        }
        assert_eq!(room.next(), Adding::Stopped(why));
        room.quiet();
        assert!(!room.folder.file().exists());
    }
}

#[test]
fn nobody_answering_ends_as_timed_out() {
    let room = Room::new(&[prompt()], false);
    let shared = room.adder.0.clone();
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    // Ends the wait early, as the connection's own limit would.
    (shared.job().stop.as_ref().unwrap())();
    assert_eq!(room.next(), Adding::Stopped(Stopped::TimedOut));
    assert!(!room.folder.file().exists());
}

#[test]
fn cancelling_ends_the_wait_and_ignores_a_late_answer() {
    let room = Room::new(&[prompt()], false);
    room.adder.cancel();
    room.quiet();
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    room.phone
        .replies
        .lock()
        .unwrap()
        .push_back(accepted("late-key"));
    room.adder.cancel();
    assert_eq!(room.next(), Adding::Stopped(Stopped::Cancelled));
    room.quiet();
    assert!(!room.folder.file().exists());
}

#[test]
fn only_the_chosen_tv_is_asked_even_after_it_moved() {
    // Something else has the address.
    let room = Room::new(&[prompt(), accepted("new-key")], false);
    room.lan.answer(OLD, Some(LAMP));
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Stopped(Stopped::NoAnswer));
    assert!(room.phone.dialed.lock().unwrap().is_empty());

    // A TV from the list, whose key was refused, at a new address.
    let hall = tv("Hall", &[MAC, OTHER]);
    room.folder
        .store()
        .save(
            "Hall",
            &Pairing {
                ip: OLD,
                key: "old-test-key".into(),
                macs: hall.macs.clone(),
            },
        )
        .unwrap();
    room.tvs.refuse("old-test-key");
    assert_eq!(room.tvs.load().err(), Some(Failure::PairAgain));
    room.lan.answer(NEW, Some(OTHER));
    *room.lan.hints.lock().unwrap() = vec![(NEW, "")];
    room.adder.pair_again(&hall.id);
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    assert_eq!(room.next(), Adding::Paired(hall.id.clone()));
    assert_eq!(*room.phone.dialed.lock().unwrap(), [NEW]);
    let active = room.tvs.active().unwrap();
    assert_eq!((active.name.as_str(), active.ip), ("Hall", Some(NEW)));
    room.tvs.switch();
    assert!(room.tvs.load().is_ok());

    room.adder.pair_again("gone");
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Stopped(Stopped::CheckSaved));
}

#[test]
fn companion_tvs_are_protected_even_after_search_or_refusal() {
    let room = Room::new(&[prompt()], false);
    let stale = found();
    let hall = tv("Hall", &[OTHER, MAC]);
    room.other.set(std::slice::from_ref(&hall));
    room.adder.pair(&stale);
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Stopped(Stopped::CheckSaved));
    room.tvs.refuse("theirs");
    room.adder.pair_again(&hall.id);
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Stopped(Stopped::CheckSaved));
    assert!(room.phone.dialed.lock().unwrap().is_empty());
}

#[test]
fn a_pairing_added_elsewhere_during_the_prompt_is_preserved() {
    let mut room = Room::new(&[prompt(), accepted("new-key")], false);
    let other = room.other.clone();
    Arc::get_mut(&mut room.adder.0).unwrap().dial.on_accept =
        Some(Arc::new(move || other.set(&[tv("Hall", &[MAC])])));
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    assert_eq!(room.next(), Adding::Stopped(Stopped::CheckSaved));
    assert!(!room.folder.file().exists());
    assert!(!room.tvs.active().unwrap().own);
}

#[test]
fn a_working_own_pairing_cannot_be_replaced_by_retry() {
    let room = Room::new(&[prompt()], false);
    let id = room
        .folder
        .store()
        .save(
            "Hall",
            &Pairing {
                ip: OLD,
                key: "test-only".into(),
                macs: vec![MAC],
            },
        )
        .unwrap();
    room.adder.pair_again(&id);
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Stopped(Stopped::CheckSaved));
    assert!(room.phone.dialed.lock().unwrap().is_empty());
}

#[test]
fn a_key_that_cannot_be_saved_is_reported() {
    let room = Room::new(&[prompt(), accepted("new-key")], false);
    // The list can be read, but the temporary save file cannot be created.
    std::fs::create_dir_all(room.folder.file().with_extension("tmp")).unwrap();
    room.adder.pair(&found());
    assert_eq!(room.next(), Adding::Connecting);
    assert_eq!(room.next(), Adding::Accept);
    assert_eq!(room.next(), Adding::Stopped(Stopped::NotSaved));
}

#[test]
fn every_state_has_short_text() {
    for state in [
        Adding::Searching,
        Adding::Found(vec![]),
        Adding::Found(vec![found()]),
        Adding::BadAddress,
        Adding::Connecting,
        Adding::Accept,
        Adding::Paired(String::new()),
        Adding::Stopped(Stopped::Declined),
        Adding::Stopped(Stopped::TimedOut),
        Adding::Stopped(Stopped::Cancelled),
        Adding::Stopped(Stopped::Refused),
        Adding::Stopped(Stopped::NoAnswer),
        Adding::Stopped(Stopped::NotSaved),
        Adding::Stopped(Stopped::CheckSaved),
    ] {
        assert!((1..=34).contains(&state.say().chars().count()));
    }
}
