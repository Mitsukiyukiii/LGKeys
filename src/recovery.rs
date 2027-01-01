//! Keep the connection on the paired device when its DHCP lease changes.
use crate::{
    backend::{Connector, Tv},
    tvs::{Mac, Pairing, Route, Stamp, Tvs},
    Failure,
};
use std::{
    net::Ipv4Addr,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

#[cfg(test)]
pub(crate) mod tests;

/// Results of lookups that run in the background.
pub(crate) enum Seen {
    // A webOS reply came from this address, with the name it gave. Nothing in it is
    // checked yet.
    Hint(Ipv4Addr, String),
    Mac(Ipv4Addr, Option<Mac>),
    Searched,
}

// Windows repeats an unanswered ARP request after one second. A TV on Wi-Fi
// often misses the first, so allow for two repeats before giving up.
pub(crate) const PROBE: u64 = 2500;

pub(crate) trait Lan {
    // Only dynamic entries matching a paired MAC, on any connected network.
    fn candidates(&self, macs: &[Mac], deadline: Instant) -> Result<Vec<Ipv4Addr>, Failure>;
    // Neither call blocks. A probe sends one Mac. A search covers every connected
    // network and ends with Searched.
    fn probe(&self, ip: Ipv4Addr, reply: &Sender<Seen>);
    fn search(&self, deadline: Instant, reply: &Sender<Seen>);
}

/// The name in a TV's search reply, which may be empty. None for anything else.
pub(crate) fn webos_reply(bytes: &[u8]) -> Option<String> {
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    if !lines.next()?.starts_with("HTTP/1.1 200 ") {
        return None;
    }
    let (mut webos, mut name) = (false, String::new());
    for line in lines.take_while(|line| !line.is_empty()) {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if key.eq_ignore_ascii_case("ST") {
            webos |= value.eq_ignore_ascii_case("urn:lge-com:service:webos-second-screen:1");
        } else if key.eq_ignore_ascii_case("DLNADeviceName.lge.com") {
            name = plain(value);
        }
    }
    webos.then_some(name)
}

// Percent-decoded and safe to show.
fn plain(text: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), text.as_bytes());
    while let [first, tail @ ..] = rest {
        let code = tail
            .get(..2)
            .filter(|hex| *first == b'%' && hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim();
    let text = text.strip_prefix("[LG] webOS TV").unwrap_or(text);
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect()
}

pub(crate) trait Direct {
    fn open(&mut self, tv: &Pairing, deadline: Instant) -> Result<Box<dyn Tv>, Failure>;
}

pub(crate) fn limit(deadline: Instant, millis: u64) -> Instant {
    deadline.min(Instant::now() + Duration::from_millis(millis))
}

/// The one address that answers with a paired MAC now.
pub(crate) fn locate(
    lan: &impl Lan,
    saved: Option<Ipv4Addr>,
    macs: &[Mac],
    end: Instant,
) -> Result<Ipv4Addr, Failure> {
    if Instant::now() >= end {
        return Err(Failure::Timeout);
    }
    // Windows can retain a stale address even after a successful DHCP move,
    // and a dead lease takes seconds to fail. Check every address at once so
    // a slow answer from one neither hides it nor delays the others.
    let (tx, rx) = mpsc::channel();
    let mut tried = Vec::new();
    let mut pending = 0;
    let mut options: Vec<_> = saved.into_iter().collect();
    options.extend(lan.candidates(macs, end)?);
    let mut found = None;
    let mut until = end;
    // Known addresses get a head start before any multicast.
    let mut search_at = Some(limit(end, 300));
    let mut searching = false;
    loop {
        for ip in std::mem::take(&mut options) {
            if tried.contains(&ip) || !ip.is_private() {
                continue;
            }
            if tried.len() >= 8 {
                return Err(Failure::Unavailable);
            }
            tried.push(ip);
            pending += 1;
            lan.probe(ip, &tx);
        }
        if found.is_some() {
            search_at = None;
        } else if search_at.is_some_and(|at| pending == 0 || Instant::now() >= at) {
            search_at = None;
            searching = true;
            lan.search(limit(end, 1500), &tx);
        }
        if pending == 0 && (found.is_some() || !searching) {
            break;
        }
        let wake = search_at.unwrap_or(until).min(until);
        match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok(Seen::Mac(ip, mac)) => {
                pending -= 1;
                if mac.is_some_and(|m| macs.contains(&m)) {
                    if found.replace(ip).is_some() {
                        return Err(Failure::Unavailable);
                    }
                    // Briefly let a second match show that this is ambiguous.
                    until = limit(end, 550);
                }
            }
            Ok(Seen::Hint(ip, _)) => options.push(ip),
            Ok(Seen::Searched) => {
                searching = false;
                if found.is_none() {
                    options = lan.candidates(macs, end)?;
                }
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() < until => {}
            Err(_) => break,
        }
    }
    found.ok_or(Failure::Unavailable)
}

pub(crate) struct Dialer<L, D> {
    tvs: Tvs,
    lan: L,
    direct: D,
    stamp: Stamp,
}

impl<L: Lan, D: Direct> Dialer<L, D> {
    pub(crate) fn with(tvs: Tvs, lan: L, direct: D) -> Self {
        Self {
            tvs,
            lan,
            direct,
            stamp: Stamp::default(),
        }
    }
}

impl<L: Lan, D: Direct> Connector for Dialer<L, D> {
    fn changed(&self) -> bool {
        self.tvs.stamp() != self.stamp
    }

    fn switch(&mut self) -> bool {
        self.tvs.switch()
    }

    fn connect(&mut self, end: Instant) -> Result<Box<dyn Tv>, Failure> {
        self.stamp = self.tvs.stamp();
        let (id, route) = self.tvs.load()?;
        let saved = match route {
            Route::Direct(pairing) => pairing,
            Route::Tool(tool) => return Ok(tool),
        };
        // The key goes only to an address that has the paired hardware.
        let ip = locate(&self.lan, Some(saved.ip), &saved.macs, limit(end, 3000))?;
        if self.changed() {
            return Err(Failure::Unavailable);
        }
        let moved = ip != saved.ip;
        let session = self.direct.open(
            &Pairing {
                ip,
                ..saved.clone()
            },
            end,
        );
        if session.as_ref().err() == Some(&Failure::PairAgain) {
            self.tvs.refuse(&saved.key);
            self.stamp = self.tvs.stamp();
        }
        let session = session?;
        if self.changed() {
            return Err(Failure::Unavailable);
        }
        // The TV accepted its key there. A file that cannot be written now does not
        // matter, because the next connection looks for the TV again.
        if moved && self.tvs.moved(&id, ip).is_ok() {
            self.stamp = self.tvs.stamp();
        }
        Ok(session)
    }
}
