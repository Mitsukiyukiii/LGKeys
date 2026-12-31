//! Keep both transports on the paired device when its DHCP lease changes.
use crate::{
    backend::{Connector, Tv},
    companion::{self, Config, Pairing},
    Failure,
};
use std::{
    fs,
    net::Ipv4Addr,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

#[cfg(test)]
mod tests;

pub(crate) trait Lan {
    // Only dynamic entries matching a paired MAC on the saved address's LAN.
    fn candidates(
        &self,
        saved: Ipv4Addr,
        macs: &[[u8; 6]],
        deadline: Instant,
    ) -> Result<Vec<Ipv4Addr>, Failure>;
    fn mac(&self, ip: Ipv4Addr, deadline: Instant) -> Result<Option<[u8; 6]>, Failure>;
    fn refresh(&self, saved: Ipv4Addr, deadline: Instant) -> Vec<Ipv4Addr>;
}

pub(crate) fn webos_reply(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut lines = text.lines();
    lines
        .next()
        .is_some_and(|line| line.starts_with("HTTP/1.1 200 "))
        && lines.take_while(|l| !l.is_empty()).any(|line| {
            line.split_once(':').is_some_and(|(k, v)| {
                k.eq_ignore_ascii_case("ST")
                    && v.trim()
                        .eq_ignore_ascii_case("urn:lge-com:service:webos-second-screen:1")
            })
        })
}

pub(crate) trait Direct {
    type Session: Tv;
    // A certificate conflict is fatal. Transport failure permits a CLI attempt.
    fn open(&mut self, tv: &Pairing, deadline: Instant) -> Result<Option<Self::Session>, Failure>;
    fn check_peer(&self, tv: &Pairing, deadline: Instant) -> Result<(), Failure>;
}

fn limit(deadline: Instant, millis: u64) -> Instant {
    deadline.min(Instant::now() + Duration::from_millis(millis))
}

fn confirm(lan: &impl Lan, tv: &Pairing, ip: Ipv4Addr, end: Instant) -> Result<bool, Failure> {
    if Instant::now() >= end {
        return Err(Failure::Timeout);
    }
    if !ip.is_private() {
        return Ok(false);
    }
    match lan.mac(ip, limit(end, 550)) {
        Ok(mac) => Ok(mac.is_some_and(|m| tv.macs.contains(&m))),
        Err(Failure::Timeout) if Instant::now() < end => Ok(false),
        Err(e) => Err(e),
    }
}

fn locate(lan: &impl Lan, tv: &Pairing, end: Instant) -> Result<Ipv4Addr, Failure> {
    // Windows can retain a stale address even after a successful DHCP move.
    // Resolve the saved address first. A dead lease must not eat the whole budget.
    let saved = confirm(lan, tv, tv.ip, end)?;
    let mut found = saved.then_some(tv.ip);
    let mut tried = vec![tv.ip];
    for refresh in [false, true] {
        let mut options = if refresh {
            lan.refresh(tv.ip, limit(end, 1100))
        } else {
            Vec::new()
        };
        options.extend(lan.candidates(tv.ip, &tv.macs, end)?);
        for candidate in options {
            if tried.contains(&candidate) || !candidate.is_private() {
                continue;
            }
            if tried.len() >= 5 {
                return Err(Failure::Unavailable);
            }
            tried.push(candidate);
            if confirm(lan, tv, candidate, end)? && found.replace(candidate).is_some() {
                return Err(Failure::Unavailable);
            }
        }
        if let Some(live) = found {
            return Ok(live);
        }
    }
    Err(Failure::Unavailable)
}

struct Target {
    tv: Pairing,
    // Only a move needs a compare-before-write snapshot.
    previous: Option<String>,
}

pub(crate) struct Companion<L, D> {
    path: PathBuf,
    lan: L,
    direct: D,
    modified: Option<SystemTime>,
    paired: bool,
    #[cfg(test)]
    pub(crate) read_only: bool,
}

impl<L: Lan, D: Direct> Companion<L, D> {
    pub(crate) fn with(path: PathBuf, lan: L, direct: D) -> Self {
        Self {
            path,
            lan,
            direct,
            modified: None,
            paired: false,
            #[cfg(test)]
            read_only: false,
        }
    }

    fn timestamp(&self) -> Option<SystemTime> {
        fs::metadata(&self.path).and_then(|m| m.modified()).ok()
    }

    fn target(&mut self, end: Instant) -> Result<Option<Target>, Failure> {
        if Instant::now() >= end {
            return Err(Failure::Timeout);
        }
        let stamp = self.timestamp();
        let raw = fs::read_to_string(&self.path).unwrap_or_default();
        let mut tv = match companion::parse(&raw) {
            Config::Paired(tv) => tv,
            Config::CliOnly if !self.paired => return Ok(None),
            // Don't silently downgrade after a previously verified config
            // becomes unreadable or another device aliases Device1.
            _ => return Err(Failure::Unavailable),
        };
        self.paired = true;
        let live = locate(&self.lan, &tv, limit(end, 2350))?;
        if self.timestamp() != stamp {
            return Err(Failure::Unavailable);
        }
        let previous = (tv.ip != live).then_some(raw);
        tv.ip = live;
        Ok(Some(Target { tv, previous }))
    }

    fn sync(&mut self, target: &Target, end: Instant, registered: bool) -> Result<(), Failure> {
        if let Some(raw) = &target.previous {
            #[cfg(test)]
            if self.read_only {
                return if registered {
                    Ok(())
                } else {
                    Err(Failure::Unavailable)
                };
            }
            // No stale snapshot or SSDP response authorizes a config change.
            if !confirm(&self.lan, &target.tv, target.tv.ip, end)? {
                return Err(Failure::Unavailable);
            }
            if let Err(err) = companion::sync::update_ip(&self.path, raw, target.tv.ip) {
                // A locked or read-only file needn't disable a verified socket.
                // A changed snapshot or a CLI dispatch must fail closed.
                if !registered || fs::read_to_string(&self.path).as_ref().ok() != Some(raw) {
                    return Err(err);
                }
            }
            self.modified = self.timestamp();
        }
        Ok(())
    }
}

impl<L: Lan, D: Direct> Connector for Companion<L, D> {
    type Session = D::Session;

    fn changed(&self) -> bool {
        self.timestamp() != self.modified
    }

    fn connect(&mut self, end: Instant) -> Result<Option<Self::Session>, Failure> {
        self.modified = self.timestamp();
        let Some(target) = self.target(end)? else {
            return Ok(None);
        };
        let session = self.direct.open(&target.tv, end)?;
        if self.changed() {
            return Err(Failure::Unavailable);
        }
        if session.is_some() {
            self.sync(&target, end, true)?;
        }
        Ok(session)
    }

    fn before_cli(&mut self, end: Instant) -> Result<(), Failure> {
        // LGTVcli reads Device1.IP itself. It cannot take an address override.
        // A move during cooldown must also be checked before a model/read/set.
        if let Some(target) = self.target(end)? {
            if target.previous.is_some() {
                self.direct.check_peer(&target.tv, limit(end, 1500))?;
                self.sync(&target, end, false)?;
            }
        }
        Ok(())
    }
}
