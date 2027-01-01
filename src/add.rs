//! Adding a TV: find it or take its address, then ask the person to accept LGKeys on
//! the TV. Nothing here starts by itself, and only `pair` and `pair_again` make the
//! TV show anything.
//!
//! Each call returns at once and replaces the one before it. Progress arrives as
//! `Event::Adding`. After `Adding::Paired` the TV is saved and selected, so the
//! window sends `Link::Renew` as after any other choice.
use crate::{
    parse_model,
    recovery::{locate, Lan, Seen, PROBE},
    short_model,
    tvs::{share, Mac, Pairing, Tvs},
    webos::{self, PairError, Wire},
    Event, Failure,
};
use std::{
    net::Ipv4Addr,
    sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub name: String,
    pub model: Option<String>,
    pub ip: Ipv4Addr,
    pub mac: Mac,
    pub known: Option<Known>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Known {
    Own,
    Companion,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Adding {
    Searching,
    /// Empty when nothing answered. Offer to enter an address then.
    Found(Vec<Found>),
    /// Not a private IPv4 address, such as 192.168.1.20.
    BadAddress,
    Connecting,
    /// The TV is showing its question now.
    Accept,
    /// Holds the TV's identity.
    Paired(String),
    Stopped(Stopped),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stopped {
    Declined,
    TimedOut,
    Cancelled,
    /// Turned down by the TV itself, without asking anyone.
    Refused,
    /// The TV is off, or something else has its address.
    NoAnswer,
    /// The TV accepted, but its key could not be written to this PC.
    NotSaved,
    CheckSaved,
}

#[cfg(test)]
impl Adding {
    /// Short enough for one line in the window.
    pub(crate) fn say(&self) -> &'static str {
        match self {
            Self::Searching => "Searching…",
            Self::Found(tvs) if tvs.is_empty() => "No TV found",
            Self::Found(_) => "Choose your TV",
            Self::BadAddress => "Enter an address like 192.168.1.20",
            Self::Connecting => "Connecting…",
            Self::Accept => "Accept LGKeys on your TV",
            Self::Paired(_) => "TV added",
            Self::Stopped(Stopped::Declined) => "Declined on the TV",
            Self::Stopped(Stopped::TimedOut) => "Nobody accepted on the TV",
            Self::Stopped(Stopped::Cancelled) => "Cancelled",
            Self::Stopped(Stopped::Refused) => "This TV refused LGKeys",
            Self::Stopped(Stopped::NoAnswer) => "TV not responding",
            Self::Stopped(Stopped::NotSaved) => "Could not save the TV",
            Self::Stopped(Stopped::CheckSaved) => "Check saved TVs in Settings",
        }
    }
}

/// Closes a connection from another thread, even while it waits for the TV.
pub(crate) type Stop = Box<dyn Fn() + Send>;

pub(crate) trait Dial {
    fn dial(&self, ip: Ipv4Addr, deadline: Instant) -> Result<(Box<dyn Wire>, Stop), Failure>;
}

#[derive(Default)]
struct Job {
    number: usize,
    running: bool,
    stop: Option<Stop>,
}

struct Shared<L, D> {
    tvs: Tvs,
    lan: L,
    dial: D,
    send: Box<dyn Fn(Event) + Send + Sync>,
    job: Mutex<Job>,
}

pub(crate) struct Adder<L, D>(Arc<Shared<L, D>>);

fn after(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

// Every TV that answers, once each, with the hardware address Windows sees.
fn search(lan: &impl Lan, listen: Instant, end: Instant) -> Vec<(Ipv4Addr, Mac, String)> {
    let (tx, rx) = mpsc::channel();
    lan.search(listen, &tx);
    let (mut names, mut found) = (Vec::new(), Vec::<(Ipv4Addr, Mac, String)>::new());
    let (mut searching, mut pending) = (true, 0);
    while searching || pending > 0 {
        let Ok(seen) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) else {
            break;
        };
        match seen {
            // Two adapters on one network both hear the same TV.
            Seen::Hint(ip, name) => {
                if !names.iter().any(|(other, _)| *other == ip) {
                    names.push((ip, name));
                    pending += 1;
                    lan.probe(ip, &tx);
                }
            }
            Seen::Mac(ip, mac) => {
                pending -= 1;
                let Some(mac) = mac.filter(|mac| !found.iter().any(|tv| tv.1 == *mac)) else {
                    continue;
                };
                let name = names.iter().find(|(other, _)| *other == ip);
                found.push((ip, mac, name.map(|n| n.1.clone()).unwrap_or_default()));
            }
            Seen::Searched => searching = false,
        }
    }
    found.sort_by_key(|tv| tv.0);
    found
}

impl<L: Lan + Send + Sync + 'static, D: Dial + Send + Sync + 'static> Adder<L, D> {
    pub(crate) fn with(
        tvs: Tvs,
        lan: L,
        dial: D,
        send: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Shared {
            tvs,
            lan,
            dial,
            send: Box::new(send),
            job: Mutex::new(Job::default()),
        }))
    }

    /// Looks for TVs on every connected network, for about four seconds.
    pub(crate) fn search(&self) {
        self.start(Adding::Searching, |shared, job| {
            let found = search(&shared.lan, after(3), after(6));
            shared.finish(job, || Adding::Found(shared.describe(found)));
        });
    }

    /// For a TV that the search did not find.
    pub(crate) fn look_up(&self, address: &str) {
        let ip = address.trim().parse().ok().filter(Ipv4Addr::is_private);
        self.start(Adding::Searching, move |shared, job| {
            let Some(ip) = ip else {
                return shared.finish(job, || Adding::BadAddress);
            };
            let (tx, rx) = mpsc::channel();
            shared.lan.probe(ip, &tx);
            let found = match rx.recv_timeout(Duration::from_millis(PROBE)) {
                Ok(Seen::Mac(ip, Some(mac))) => vec![(ip, mac, String::new())],
                _ => Vec::new(),
            };
            shared.finish(job, || Adding::Found(shared.describe(found)));
        });
    }

    /// Makes the TV ask whether to accept LGKeys.
    pub(crate) fn pair(&self, tv: &Found) {
        self.ask(tv.name.clone(), Some(tv.ip), vec![tv.mac], None);
    }

    /// Restore a lost LGKeys pairing, wherever the TV is now.
    pub(crate) fn pair_again(&self, id: &str) {
        let list = self.0.tvs.list().unwrap_or_default();
        let Some(tv) = list.into_iter().find(|tv| tv.own && tv.id == id) else {
            return self.start(Adding::Connecting, |shared, job| {
                shared.finish(job, || Adding::Stopped(Stopped::CheckSaved));
            });
        };
        self.ask(tv.name, tv.ip, tv.macs, Some(tv.id));
    }

    /// Progress may still be queued after a search finishes or the window closes.
    pub(crate) fn current(&self, number: usize) -> bool {
        self.0.job().number == number
    }

    /// A TV accepted just before cancellation stays added.
    pub(crate) fn cancel(&self) {
        let mut job = self.0.job();
        job.number += 1;
        if std::mem::take(&mut job.running) {
            if let Some(stop) = job.stop.take() {
                stop();
            }
            self.0.send(job.number, Adding::Stopped(Stopped::Cancelled));
        }
    }

    fn ask(&self, name: String, ip: Option<Ipv4Addr>, macs: Vec<Mac>, repair: Option<String>) {
        self.start(Adding::Connecting, move |shared, job| {
            if let Err(why) = shared.ask(job, &name, ip, macs, repair.as_deref()) {
                shared.finish(job, || Adding::Stopped(why));
            }
        });
    }

    fn start(&self, first: Adding, work: impl FnOnce(&Shared<L, D>, usize) + Send + 'static) {
        let mut job = self.0.job();
        if let Some(stop) = job.stop.take() {
            stop();
        }
        job.number += 1;
        job.running = true;
        self.0.send(job.number, first);
        let (shared, number) = (self.0.clone(), job.number);
        drop(job);
        let started = thread::Builder::new().spawn(move || work(&shared, number));
        if started.is_err() {
            self.0.finish(number, || Adding::Stopped(Stopped::NoAnswer));
        }
    }
}

impl<L: Lan, D: Dial> Shared<L, D> {
    fn job(&self) -> MutexGuard<'_, Job> {
        self.job.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, number: usize, state: Adding) {
        (self.send)(Event::Adding(number, state));
    }

    // Nothing from a replaced or cancelled job reaches the window or the saved TVs.
    fn finish(&self, number: usize, state: impl FnOnce() -> Adding) {
        let mut job = self.job();
        if job.number == number && job.running {
            job.running = false;
            job.stop = None;
            self.send(number, state());
        }
    }

    fn describe(&self, found: Vec<(Ipv4Addr, Mac, String)>) -> Vec<Found> {
        let list = self.tvs.list().unwrap_or_default();
        found
            .into_iter()
            .map(|(ip, mac, name)| {
                let model = parse_model(&name).filter(|_| name.starts_with("OLED"));
                let known = list.iter().find(|tv| share(&tv.macs, &[mac]));
                Found {
                    name: match (&known, &model) {
                        (Some(tv), _) => tv.name.clone(),
                        (_, Some(model)) => format!("LG {}", short_model(model)),
                        _ if name.is_empty() => "LG TV".into(),
                        _ => name,
                    },
                    model,
                    ip,
                    mac,
                    known: known.map(|tv| if tv.own { Known::Own } else { Known::Companion }),
                }
            })
            .collect()
    }

    fn ask(
        &self,
        number: usize,
        name: &str,
        ip: Option<Ipv4Addr>,
        macs: Vec<Mac>,
        repair: Option<&str>,
    ) -> Result<(), Stopped> {
        // Ask only the TV that was chosen, not whatever has its address now.
        let ip = locate(&self.lan, ip, &macs, after(5)).map_err(|_| Stopped::NoAnswer)?;
        if !self.tvs.can_pair(&macs, repair) {
            return Err(Stopped::CheckSaved);
        }
        let connected = self.dial.dial(ip, after(5));
        let (mut wire, stop) = connected.map_err(|_| Stopped::NoAnswer)?;
        {
            let mut job = self.job();
            if job.number != number {
                return Err(Stopped::Cancelled);
            }
            job.stop = Some(stop);
        }
        let prompted = || {
            let job = self.job();
            if job.number == number {
                self.send(number, Adding::Accept);
            }
        };
        // Longer than the TV waits, so that it answers first.
        let key = webos::pair(wire.as_mut(), prompted, after(130)).map_err(|e| match e {
            PairError::Declined => Stopped::Declined,
            PairError::TimedOut => Stopped::TimedOut,
            PairError::Refused => Stopped::Refused,
            PairError::Failed => Stopped::NoAnswer,
        })?;
        self.finish(number, || {
            // The saved TVs can change while the prompt is on screen.
            if !self.tvs.can_pair(&macs, repair) {
                return Adding::Stopped(Stopped::CheckSaved);
            }
            match self.tvs.save(name, Pairing { ip, key, macs }) {
                Ok(id) => {
                    self.tvs.select(&id);
                    Adding::Paired(id)
                }
                Err(_) => Adding::Stopped(Stopped::NotSaved),
            }
        });
        Ok(())
    }
}
