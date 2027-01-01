//! The TVs LGKeys can control, whoever supplies them.
//!
//! The window uses `Tvs`: `list`, `active`, `select`, `stamp` and `add`. After
//! `select` it sends a `Link::Renew` request, and only then does the worker switch.
//! A brightness change that was already queued therefore never reaches the new TV.
//! Each `Source` is one place that TVs and their pairings can come from.
use crate::Failure;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

pub(crate) type Mac = [u8; 6];

/// What may be shown. It never holds the pairing key.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tv {
    /// Stays the same when a source renumbers or renames its TVs. See `identity`.
    pub id: String,
    pub name: String,
    pub ip: Option<Ipv4Addr>,
    pub macs: Vec<Mac>,
    /// False until the TV is paired.
    pub usable: bool,
}

/// For the connection code only, so it does not implement Debug.
pub(crate) struct Pairing {
    pub id: String,
    pub ip: Ipv4Addr,
    pub key: String,
    pub macs: Vec<Mac>,
}

/// A pairing and the exact text it came from, for compare-before-write.
pub(crate) struct Saved {
    pub tv: Pairing,
    pub raw: String,
}

pub(crate) trait Source: Send + Sync {
    /// Differs after the TVs may have changed. Cheap enough to call often.
    fn stamp(&self) -> Option<SystemTime>;
    fn list(&self) -> Result<Vec<Tv>, Failure>;
    /// None when only the source's own tool can reach this TV.
    fn load(&self, id: &str) -> Result<Option<Saved>, Failure>;
    fn unchanged(&self, saved: &Saved) -> bool;
    /// Called only after the paired TV was verified at the new address.
    fn save_ip(&self, saved: &Saved, ip: Ipv4Addr) -> Result<(), Failure>;
}

/// The hardware addresses, or the name for a TV saved without any.
pub(crate) fn identity(macs: &[Mac], name: &str) -> String {
    if macs.is_empty() {
        return format!("name:{name}");
    }
    let mut parts: Vec<String> = macs
        .iter()
        .map(|mac| mac.iter().map(|b| format!("{b:02x}")).collect())
        .collect();
    parts.sort();
    parts.dedup();
    parts.join("+")
}

// A TV keeps its identity when one of several addresses is added or removed.
fn find<'a>(list: &'a [Tv], id: &str) -> Option<&'a Tv> {
    let mut same = list.iter().filter(|tv| tv.id == id);
    if let Some(tv) = same.next() {
        return same.next().is_none().then_some(tv);
    }
    let shares = |tv: &&Tv| {
        !tv.macs.is_empty() && tv.id.split('+').any(|mac| id.split('+').any(|m| m == mac))
    };
    let mut close = list.iter().filter(shares);
    let tv = close.next()?;
    close.next().is_none().then_some(tv)
}

fn pick<'a>(list: &'a [Tv], wanted: Option<&str>) -> Result<&'a Tv, Failure> {
    match wanted {
        // Never fall back to another TV than the one that was chosen.
        Some(id) if !list.is_empty() => find(list, id).ok_or(Failure::TvGone),
        _ => list.iter().find(|tv| tv.usable).ok_or(Failure::NotPaired),
    }
}

#[derive(Default)]
struct Choice {
    // What the window shows, and what the worker's connection uses.
    selected: Option<String>,
    connected: Option<String>,
}

struct Inner {
    source: Box<dyn Source>,
    choice: Mutex<Choice>,
    remember: fn(&str),
}

/// Cheap to clone. The window and the worker share one choice.
#[derive(Clone)]
pub(crate) struct Tvs(Arc<Inner>);

// The window does not use all of this yet.
#[cfg_attr(not(test), allow(dead_code))]
impl Tvs {
    pub(crate) fn list(&self) -> Result<Vec<Tv>, Failure> {
        self.0.source.list()
    }

    /// The selected TV, or the first usable one when none was ever selected.
    pub(crate) fn active(&self) -> Option<Tv> {
        let selected = self.choice().selected.clone();
        pick(&self.list().ok()?, selected.as_deref()).ok().cloned()
    }

    /// Takes effect at the next `Link::Renew` and is remembered.
    pub(crate) fn select(&self, id: &str) {
        self.choice().selected = Some(id.to_owned());
        (self.0.remember)(id);
    }

    /// Undecided: how a TV gets added. False means nothing was started.
    pub(crate) fn add(&self) -> bool {
        false
    }
}

impl Tvs {
    pub(crate) fn new(
        source: impl Source + 'static,
        remembered: Option<String>,
        remember: fn(&str),
    ) -> Self {
        Self(Arc::new(Inner {
            source: Box::new(source),
            choice: Mutex::new(Choice {
                selected: remembered.clone(),
                connected: remembered,
            }),
            remember,
        }))
    }

    fn choice(&self) -> MutexGuard<'_, Choice> {
        self.0.choice.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Compare with an earlier stamp to see whether to read the list again.
    pub(crate) fn stamp(&self) -> Option<SystemTime> {
        self.0.source.stamp()
    }

    /// The worker's side of `select`. True when the next connection is to another TV.
    pub(crate) fn switch(&self) -> bool {
        let mut choice = self.choice();
        let changed = choice.connected != choice.selected;
        choice.connected = choice.selected.clone();
        changed
    }

    /// The TV to connect to, by identity, and its pairing.
    pub(crate) fn load(&self) -> Result<(String, Option<Saved>), Failure> {
        let connected = self.choice().connected.clone();
        let list = self.list()?;
        let tv = pick(&list, connected.as_deref())?;
        if !tv.usable {
            return Err(Failure::NotPaired);
        }
        Ok((tv.id.clone(), self.0.source.load(&tv.id)?))
    }

    pub(crate) fn unchanged(&self, saved: &Saved) -> bool {
        self.0.source.unchanged(saved)
    }

    pub(crate) fn save_ip(&self, saved: &Saved, ip: Ipv4Addr) -> Result<(), Failure> {
        self.0.source.save_ip(saved, ip)
    }
}

#[cfg(test)]
mod tests;
