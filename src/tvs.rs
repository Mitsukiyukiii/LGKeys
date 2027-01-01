//! The TVs LGKeys can control: its own, then the ones another source knows.
//!
//! The window uses `list`, `active_in`, `select_from` and `stamp`. After a choice
//! it sends a `Link::Renew` request, and only then does the worker switch. A
//! brightness change that was already queued therefore never reaches the new TV.
//! `add` finds and pairs new TVs.
use crate::{backend, store::Store, Failure};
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
    /// Why it cannot be used yet.
    pub problem: Option<Failure>,
    /// Paired by LGKeys, so `forget` can remove it.
    pub own: bool,
}

impl Tv {
    pub(crate) fn selectable(&self) -> bool {
        self.problem.is_none() || (self.own && self.problem == Some(Failure::PairAgain))
    }
}

/// Holds a secret, so it does not implement Debug.
#[derive(Clone)]
pub(crate) struct Pairing {
    pub ip: Ipv4Addr,
    pub key: String,
    pub macs: Vec<Mac>,
}

pub(crate) enum Route {
    Direct(Pairing),
    /// Another program that knows how to reach this TV.
    Tool(Box<dyn backend::Tv>),
}

/// A place besides LGKeys' own file that TVs can come from. LGKeys only reads it.
pub(crate) trait Source: Send + Sync {
    /// Differs after the TVs may have changed. Cheap enough to call often.
    fn stamp(&self) -> Option<SystemTime>;
    fn list(&self) -> Result<Vec<Tv>, Failure>;
    fn load(&self, id: &str) -> Result<Route, Failure>;
}

pub(crate) type Stamp = [Option<SystemTime>; 2];

fn hex(mac: &Mac) -> String {
    mac.iter().map(|b| format!("{b:02x}")).collect()
}

/// For showing, such as 02:00:00:12:34:56.
pub(crate) fn mac_text(mac: &Mac) -> String {
    mac.map(|b| format!("{b:02X}")).join(":")
}

pub(crate) fn parse_mac(text: &str) -> Option<Mac> {
    if !text.is_ascii() {
        return None;
    }
    let bytes = text.as_bytes();
    let stride = match bytes.len() {
        12 => 2,
        17 if matches!(bytes[2], b':' | b'-') => 3,
        _ => return None,
    };
    let mut mac = [0; 6];
    for (index, octet) in mac.iter_mut().enumerate() {
        let start = index * stride;
        if stride == 3 && index != 0 && bytes[start - 1] != bytes[2] {
            return None;
        }
        let pair = &text[start..start + 2];
        if !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *octet = u8::from_str_radix(pair, 16).ok()?;
    }
    (mac != [0; 6] && mac[0] & 1 == 0).then_some(mac)
}

pub(crate) fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 512 && !key.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The hardware addresses, or the name for a TV saved without any.
pub(crate) fn identity(macs: &[Mac], name: &str) -> String {
    if macs.is_empty() {
        return format!("name:{name}");
    }
    let mut parts: Vec<String> = macs.iter().map(hex).collect();
    parts.sort();
    parts.dedup();
    parts.join("+")
}

pub(crate) fn share(a: &[Mac], b: &[Mac]) -> bool {
    a.iter().any(|mac| b.contains(mac))
}

// A TV keeps its identity when one of several addresses is added or removed.
fn find<'a>(list: &'a [Tv], id: &str) -> Option<&'a Tv> {
    let mut same = list.iter().filter(|tv| tv.id == id);
    if let Some(tv) = same.next() {
        return same.next().is_none().then_some(tv);
    }
    let shares = |tv: &&Tv| {
        tv.macs
            .iter()
            .any(|mac| id.split('+').any(|m| m == hex(mac)))
    };
    let mut close = list.iter().filter(shares);
    let tv = close.next()?;
    close.next().is_none().then_some(tv)
}

fn pick<'a>(list: &'a [Tv], wanted: Option<&str>) -> Result<&'a Tv, Failure> {
    match wanted {
        // Never fall back to another TV than the one that was chosen.
        Some(id) if !list.is_empty() => find(list, id).ok_or(Failure::TvGone),
        _ => list
            .iter()
            .find(|tv| tv.problem.is_none())
            .or(list.first())
            .ok_or(Failure::NotPaired),
    }
}

#[derive(Default)]
struct Choice {
    // What the window shows, and what the worker's connection uses.
    selected: Option<String>,
    connected: Option<String>,
    // No earlier TV existed. Don't send old requests to the first one just added.
    first_pending: bool,
}

struct Inner {
    store: Store,
    other: Box<dyn Source>,
    choice: Mutex<Choice>,
    remember: fn(&str),
}

/// Cheap to clone. The window and the worker share one choice.
#[derive(Clone)]
pub(crate) struct Tvs(Arc<Inner>);

impl Tvs {
    pub(crate) fn new(
        store: Store,
        other: impl Source + 'static,
        remembered: Option<String>,
        remember: fn(&str),
    ) -> Self {
        Self(Arc::new(Inner {
            store,
            other: Box::new(other),
            choice: Mutex::new(Choice {
                selected: remembered.clone(),
                connected: remembered,
                first_pending: false,
            }),
            remember,
        }))
    }

    fn choice(&self) -> MutexGuard<'_, Choice> {
        self.0.choice.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // One unreadable source must not hide the other one's TVs.
    fn read(&self) -> (Vec<Tv>, Option<Failure>) {
        let (mut list, mut problem) = match self.0.store.list() {
            Ok(list) => (list, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        match self.0.other.list() {
            Ok(mut others) => {
                for tv in &mut others {
                    tv.ip = self.0.store.address(&tv.id).or(tv.ip);
                }
                let (known, more): (Vec<_>, Vec<_>) = others
                    .into_iter()
                    .partition(|tv| list.iter().any(|own| share(&own.macs, &tv.macs)));
                // Keep the TV in its original slot. Use an existing alternative
                // only for a lost pairing and an unambiguous match both ways.
                let mut replacements = Vec::new();
                for (index, own) in list.iter().enumerate() {
                    let mut matches = known.iter().filter(|tv| share(&own.macs, &tv.macs));
                    let Some(tv) = matches.next() else { continue };
                    if matches.next().is_none()
                        && tv.problem.is_none()
                        && list
                            .iter()
                            .filter(|other| share(&other.macs, &tv.macs))
                            .count()
                            == 1
                        && self.own_pairing_lost(&own.id)
                    {
                        replacements.push((index, tv.clone()));
                    }
                }
                for (index, tv) in replacements {
                    list[index] = tv;
                }
                list.extend(more);
            }
            Err(e) => problem = problem.or(Some(e)),
        }
        (list, problem)
    }

    /// Each TV once. An empty list with a reason is an error.
    pub(crate) fn list(&self) -> Result<Vec<Tv>, Failure> {
        match self.read() {
            (list, Some(problem)) if list.is_empty() => Err(problem),
            (list, _) => Ok(list),
        }
    }

    /// The selected TV, or the first usable one when none was ever selected.
    #[cfg(test)]
    pub(crate) fn active(&self) -> Option<Tv> {
        self.active_in(&self.read().0).cloned()
    }

    pub(crate) fn active_in<'a>(&self, list: &'a [Tv]) -> Option<&'a Tv> {
        pick(list, self.choice().selected.as_deref()).ok()
    }

    pub(crate) fn selected(&self, id: &str) -> bool {
        self.choice().selected.as_deref() == Some(id)
    }

    /// Use the IDs displayed in the menu, even if a source has since reordered them.
    pub(crate) fn select_from(&self, options: &[Tv], index: i32) -> bool {
        let Some(tv) = usize::try_from(index).ok().and_then(|i| options.get(i)) else {
            return false;
        };
        if !tv.selectable() {
            return false;
        }
        self.select(&tv.id);
        true
    }

    /// Takes effect at the next `Link::Renew` and is remembered.
    pub(crate) fn select(&self, id: &str) {
        self.choice().selected = Some(id.to_owned());
        (self.0.remember)(id);
    }

    /// Removes LGKeys' own pairing. False when it has none for this TV.
    #[cfg_attr(not(test), allow(dead_code))] // Not in the window yet.
    pub(crate) fn forget(&self, id: &str) -> Result<bool, Failure> {
        self.0.store.forget(id)
    }

    /// Compare with an earlier stamp to see whether to read the list again.
    pub(crate) fn stamp(&self) -> Stamp {
        [self.0.store.stamp(), self.0.other.stamp()]
    }

    // Recheck both sources after discovery. A stale search or a retry must
    // never start a second pairing for a TV already known to Companion.
    pub(crate) fn can_pair(&self, macs: &[Mac], repair: Option<&str>) -> bool {
        let Ok(others) = self.0.other.list() else {
            return false;
        };
        if others.iter().any(|tv| share(&tv.macs, macs)) {
            return false;
        }
        let Ok(own) = self.0.store.list() else {
            return false;
        };
        let mut matches = own.iter().filter(|tv| share(&tv.macs, macs));
        let Some(tv) = matches.next() else {
            return repair.is_none();
        };
        if Some(tv.id.as_str()) != repair || matches.next().is_some() {
            return false;
        }
        self.own_pairing_lost(&tv.id)
    }

    fn own_pairing_lost(&self, id: &str) -> bool {
        match self.0.store.load(id) {
            Err(Failure::PairAgain) => true,
            Ok(Route::Direct(pairing)) => self.0.store.refused(&pairing.key),
            _ => false,
        }
    }

    /// Keeps a new pairing and returns the TV's identity.
    pub(crate) fn save(&self, name: &str, mut pairing: Pairing) -> Result<String, Failure> {
        let mut choice = self.choice();
        let list = self.read().0;
        // Another source may know the TV's other network adapter as well.
        for tv in &list {
            if share(&tv.macs, &pairing.macs) {
                for &mac in &tv.macs {
                    if !pairing.macs.contains(&mac) {
                        pairing.macs.push(mac);
                    }
                }
            }
        }
        let id = self.0.store.save(name, &pairing)?;
        // A new pairing can displace the default TV at the top of the list.
        if choice.connected.is_none() && !choice.first_pending {
            choice.connected = pick(&list, None).ok().map(|tv| tv.id.clone());
            choice.first_pending = choice.connected.is_none();
        }
        Ok(id)
    }

    /// The worker's side of `select`. True when the next connection is to another TV.
    pub(crate) fn switch(&self) -> bool {
        let mut choice = self.choice();
        let changed = choice.connected != choice.selected;
        choice.connected = choice.selected.clone();
        choice.first_pending = false;
        changed
    }

    /// The TV to connect to, by identity, and how to reach it.
    pub(crate) fn load(&self) -> Result<(String, Route), Failure> {
        let choice = self.choice();
        if choice.first_pending {
            return Err(Failure::NotPaired);
        }
        let (list, unread) = self.read();
        let tv = pick(&list, choice.connected.as_deref()).map_err(|e| unread.unwrap_or(e))?;
        drop(choice);
        if let Some(problem) = tv.problem {
            return Err(problem);
        }
        let mut route = if tv.own {
            self.0.store.load(&tv.id)
        } else {
            self.0.other.load(&tv.id)
        }?;
        if let Route::Direct(pairing) = &mut route {
            if self.0.store.refused(&pairing.key) {
                return Err(Failure::PairAgain);
            }
            pairing.ip = tv.ip.unwrap_or(pairing.ip);
        }
        Ok((tv.id.clone(), route))
    }

    /// Only after the paired TV answered at the new address.
    pub(crate) fn moved(&self, id: &str, ip: Ipv4Addr) -> Result<(), Failure> {
        self.0.store.set_address(id, ip)
    }

    /// The TV no longer accepts this key. Sending it again would bring up its prompt.
    pub(crate) fn refuse(&self, key: &str) {
        self.0.store.refuse(key);
    }
}

#[cfg(test)]
pub(crate) mod tests;
