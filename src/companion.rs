//! LGTV Companion, if it is installed. LGKeys reads the TVs that were paired there
//! and never changes its files. TVs without an encrypted connection are reached
//! through its tool.
use crate::{
    tvs::{identity, parse_mac, valid_key, Mac, Pairing, Route, Source, Tv},
    Failure,
};
use json::JsonValue;
use std::{fs, io, net::Ipv4Addr, path::PathBuf, time::SystemTime};

mod cli;
pub(crate) use cli::Cli;

pub(crate) struct Companion {
    config: PathBuf,
    cli: PathBuf,
}

// No Debug here. A pairing contains a secret.
enum Link {
    Direct(Pairing),
    Tool,
    Unusable,
}

struct Entry {
    device: String,
    name: String,
    ip: Option<Ipv4Addr>,
    macs: Vec<Mac>,
    link: Link,
}

impl Entry {
    fn id(&self) -> String {
        identity(&self.macs, &self.name)
    }
}

impl Companion {
    pub(crate) fn new(config: PathBuf, cli: PathBuf) -> Self {
        Self { config, cli }
    }

    /// Where its installer puts things, whether or not it is there.
    #[cfg(windows)]
    pub(crate) fn standard() -> Self {
        let programs =
            std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
        Self::new(
            crate::folders::shared()
                .unwrap_or_default()
                .join("LGTV Companion")
                .join("config.json"),
            PathBuf::from(programs)
                .join("LGTV Companion")
                .join("LGTVcli.exe"),
        )
    }

    fn entries(&self) -> Result<Vec<Entry>, Failure> {
        match fs::read_to_string(&self.config) {
            // A half-written file is not proof that a pairing is gone.
            Ok(raw) => parse(&raw).ok_or(Failure::Unavailable),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(_) => Err(Failure::Unavailable),
        }
    }

    // Uninstalling Companion leaves its settings, and a direct pairing still works.
    fn problem(&self, link: &Link) -> Option<Failure> {
        match link {
            Link::Direct(_) => None,
            Link::Tool => (!self.cli.is_file()).then_some(Failure::NoCompanion),
            Link::Unusable => Some(Failure::NotPaired),
        }
    }
}

impl Source for Companion {
    fn stamp(&self) -> Option<SystemTime> {
        fs::metadata(&self.config).and_then(|m| m.modified()).ok()
    }

    fn list(&self) -> Result<Vec<Tv>, Failure> {
        let entries = self.entries()?;
        Ok(entries
            .into_iter()
            .map(|entry| Tv {
                id: entry.id(),
                problem: self.problem(&entry.link),
                name: entry.name,
                ip: entry.ip,
                macs: entry.macs,
                own: false,
            })
            .collect())
    }

    fn load(&self, id: &str) -> Result<Route, Failure> {
        let mut entries = self.entries()?;
        let at = entries.iter().position(|entry| entry.id() == id);
        let entry = entries.swap_remove(at.ok_or(Failure::TvGone)?);
        if let Some(problem) = self.problem(&entry.link) {
            return Err(problem);
        }
        match entry.link {
            Link::Direct(pairing) => Ok(Route::Direct(pairing)),
            // The tool also takes names, so it could address another TV.
            _ if entries.iter().any(|other| {
                other.device.eq_ignore_ascii_case(&entry.device)
                    || other.name.eq_ignore_ascii_case(&entry.device)
            }) =>
            {
                Err(Failure::Unavailable)
            }
            _ => Ok(Route::Tool(Box::new(Cli {
                exe: self.cli.clone(),
                device: entry.device,
            }))),
        }
    }
}

fn parse(raw: &str) -> Option<Vec<Entry>> {
    let root = json::parse(raw.trim_start_matches('\u{feff}')).ok()?;
    if !root.is_object() {
        return None;
    }
    // Its own settings are in the same object as the TVs: Device1, Device2 and so on.
    let tvs = root.entries().filter(|(device, tv)| {
        tv.is_object()
            && device
                .get(..6)
                .is_some_and(|d| d.eq_ignore_ascii_case("Device"))
            && device[6..].bytes().all(|b| b.is_ascii_digit())
    });
    Some(tvs.map(|(device, tv)| entry(device, tv)).collect())
}

fn entry(device: &str, tv: &JsonValue) -> Entry {
    let name = tv["Name"].as_str().unwrap_or_default();
    let name = name.strip_prefix("[LG] webOS TV ").unwrap_or(name).trim();
    let ip: Option<Ipv4Addr> = tv["IP"].as_str().and_then(|ip| ip.parse().ok());
    let ip = ip.filter(Ipv4Addr::is_private);
    let macs: Option<Vec<Mac>> = tv["MAC"]
        .members()
        .map(|mac| parse_mac(mac.as_str()?))
        .collect();
    let macs = macs.unwrap_or_default();
    let key = tv["SessionKey"].as_str().filter(|key| valid_key(key));
    let link = match (key, tv["NewSockConnect"].as_bool(), ip) {
        (Some(_), Some(false), _) => Link::Tool,
        (Some(key), Some(true), Some(ip)) if !macs.is_empty() => Link::Direct(Pairing {
            ip,
            key: key.to_owned(),
            macs: macs.clone(),
        }),
        _ => Link::Unusable,
    };
    Entry {
        device: device.to_owned(),
        name: if name.is_empty() { "LG TV" } else { name }.to_owned(),
        ip,
        macs,
        link,
    }
}

#[cfg(test)]
mod tests;
