//! LGKeys' own TVs, in one file for the current Windows user. Windows encrypts the
//! pairing keys, so they cannot be read from another account or PC. The keys never
//! go into the settings file, an export or a message.
use crate::{
    tvs::{identity, parse_mac, share, valid_key, Mac, Pairing, Route, Tv},
    Failure,
};
use json::{object, JsonValue};
use std::{
    fs::{self, File},
    io::{self, Write},
    net::Ipv4Addr,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

mod seal;
#[cfg(test)]
pub(crate) mod tests;

const VERSION: u8 = 1;
const REFUSED: usize = 8;

struct Entry {
    name: String,
    ip: Ipv4Addr,
    macs: Vec<Mac>,
    // Encrypted.
    key: String,
}

impl Entry {
    fn id(&self) -> String {
        identity(&self.macs, &self.name)
    }
}

#[derive(Default)]
struct Data {
    tvs: Vec<Entry>,
    // Newer addresses of TVs that another source knows.
    addresses: Vec<(String, Ipv4Addr)>,
    // Encrypted keys that a TV turned down.
    refused: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn seal(key: &str) -> Result<String, Failure> {
    seal::close(key.as_bytes())
        .map(|bytes| hex(&bytes))
        .ok_or(Failure::Unavailable)
}

fn unseal(text: &str) -> Option<String> {
    let key = String::from_utf8(seal::open(&unhex(text)?)?).ok()?;
    valid_key(&key).then_some(key)
}

fn parse(raw: &str) -> Option<Data> {
    let root = json::parse(raw).ok()?;
    let address = |value: &JsonValue| {
        let ip: Ipv4Addr = value.as_str()?.parse().ok()?;
        ip.is_private().then_some(ip)
    };
    if root["version"].as_u8()? != VERSION || !root["tvs"].is_array() {
        return None;
    }
    let tvs = root["tvs"].members().map(|tv| {
        let macs = tv["macs"]
            .members()
            .map(|mac| parse_mac(mac.as_str()?))
            .collect::<Option<Vec<_>>>()?;
        Some(Entry {
            name: tv["name"].as_str()?.to_owned(),
            ip: address(&tv["ip"])?,
            macs: (!macs.is_empty()).then_some(macs)?,
            key: tv["key"].as_str()?.to_owned(),
        })
    });
    Some(Data {
        tvs: tvs.collect::<Option<_>>()?,
        addresses: root["addresses"]
            .entries()
            .map(|(id, ip)| Some((id.to_owned(), address(ip)?)))
            .collect::<Option<_>>()?,
        refused: root["refused"]
            .members()
            .map(|key| key.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
    })
}

fn dump(data: &Data) -> String {
    let mut addresses = object! {};
    for (id, ip) in &data.addresses {
        addresses[id.as_str()] = ip.to_string().into();
    }
    let tvs: Vec<JsonValue> = data
        .tvs
        .iter()
        .map(|tv| {
            let macs: Vec<JsonValue> = tv.macs.iter().map(|mac| hex(mac).into()).collect();
            object! {
                "name": tv.name.as_str(),
                "ip": tv.ip.to_string(),
                "macs": macs,
                "key": tv.key.as_str(),
            }
        })
        .collect();
    object! {
        "version": VERSION,
        "tvs": tvs,
        "addresses": addresses,
        "refused": data.refused.clone(),
    }
    .pretty(2)
}

pub(crate) struct Store {
    path: PathBuf,
    // Also holds refused keys that could not be written to the file.
    lock: Mutex<Vec<String>>,
}

impl Store {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(Vec::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<String>> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self) -> Result<Data, Failure> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => parse(&raw).ok_or(Failure::Damaged),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Data::default()),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(Failure::Damaged),
            Err(_) => Err(Failure::Unavailable),
        }
    }

    // The old file stays whole until the new one is complete.
    fn write(&self, data: &Data) -> Result<(), Failure> {
        let part = self.path.with_extension("tmp");
        let written = (|| {
            if let Some(folder) = self.path.parent() {
                fs::create_dir_all(folder)?;
            }
            let mut file = File::create(&part)?;
            file.write_all(dump(data).as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&part, &self.path)
        })();
        written.map_err(|_| {
            let _ = fs::remove_file(&part);
            Failure::Unavailable
        })
    }

    // The uninstaller knows these names too.
    fn keep_copy(&self) -> Result<(), Failure> {
        let copy = (1..100)
            .map(|n| self.path.with_extension(format!("old{n}.json")))
            .find(|path| !path.exists())
            .ok_or(Failure::Unavailable)?;
        fs::copy(&self.path, copy)
            .map(drop)
            .map_err(|_| Failure::Unavailable)
    }

    pub(crate) fn stamp(&self) -> Option<SystemTime> {
        fs::metadata(&self.path).and_then(|m| m.modified()).ok()
    }

    pub(crate) fn list(&self) -> Result<Vec<Tv>, Failure> {
        let _lock = self.lock();
        let data = self.read()?;
        Ok(data
            .tvs
            .iter()
            .map(|tv| Tv {
                id: tv.id(),
                name: tv.name.clone(),
                ip: Some(tv.ip),
                macs: tv.macs.clone(),
                // Encrypted by another Windows account, for example.
                problem: unseal(&tv.key).is_none().then_some(Failure::PairAgain),
                own: true,
            })
            .collect())
    }

    pub(crate) fn load(&self, id: &str) -> Result<Route, Failure> {
        let _lock = self.lock();
        let data = self.read()?;
        let tv = data.tvs.iter().find(|tv| tv.id() == id);
        let tv = tv.ok_or(Failure::TvGone)?;
        Ok(Route::Direct(Pairing {
            ip: tv.ip,
            key: unseal(&tv.key).ok_or(Failure::PairAgain)?,
            macs: tv.macs.clone(),
        }))
    }

    /// Replaces an earlier pairing of the same TV.
    pub(crate) fn save(&self, name: &str, new: &Pairing) -> Result<String, Failure> {
        let mut refused = self.lock();
        if !valid_key(&new.key) || new.macs.is_empty() || !new.ip.is_private() {
            return Err(Failure::Unavailable);
        }
        let key = seal(&new.key)?;
        let (mut data, mut keep) = match self.read() {
            Ok(data) => (data, false),
            Err(Failure::Damaged) => (Data::default(), true),
            Err(e) => return Err(e),
        };
        let entry = Entry {
            name: name.to_owned(),
            ip: new.ip,
            macs: new.macs.clone(),
            key,
        };
        let id = entry.id();
        // Whoever can read the old key may still want it.
        let old = |tv: &Entry| share(&tv.macs, &new.macs);
        keep |= data
            .tvs
            .iter()
            .any(|tv| old(tv) && unseal(&tv.key).is_none());
        let place = data.tvs.iter().position(old).unwrap_or(data.tvs.len());
        data.tvs.retain(|tv| !old(tv));
        data.tvs.insert(place.min(data.tvs.len()), entry);
        data.addresses.retain(|(other, _)| {
            !other
                .split('+')
                .any(|mac| parse_mac(mac).is_some_and(|mac| new.macs.contains(&mac)))
        });
        // A TV may give out the same key again.
        data.refused
            .retain(|key| unseal(key).is_none_or(|key| key != new.key));
        if keep {
            self.keep_copy()?;
        }
        self.write(&data)?;
        refused.retain(|key| *key != new.key);
        Ok(id)
    }

    pub(crate) fn forget(&self, id: &str) -> Result<bool, Failure> {
        let _lock = self.lock();
        let mut data = self.read()?;
        let before = data.tvs.len();
        data.tvs.retain(|tv| tv.id() != id);
        if data.tvs.len() == before {
            return Ok(false);
        }
        self.write(&data).map(|()| true)
    }

    /// A newer address for a TV from another source.
    pub(crate) fn address(&self, id: &str) -> Option<Ipv4Addr> {
        let _lock = self.lock();
        let data = self.read().ok()?;
        data.addresses.iter().find(|(i, _)| i == id).map(|a| a.1)
    }

    pub(crate) fn set_address(&self, id: &str, ip: Ipv4Addr) -> Result<(), Failure> {
        let _lock = self.lock();
        if !ip.is_private() {
            return Err(Failure::Unavailable);
        }
        let mut data = self.read()?;
        if let Some(tv) = data.tvs.iter_mut().find(|tv| tv.id() == id) {
            tv.ip = ip;
        } else {
            data.addresses.retain(|(other, _)| other != id);
            data.addresses.push((id.to_owned(), ip));
        }
        self.write(&data)
    }

    pub(crate) fn refused(&self, key: &str) -> bool {
        let refused = self.lock();
        refused.iter().any(|old| old == key)
            || self.read().is_ok_and(|data| {
                data.refused
                    .iter()
                    .any(|old| unseal(old).is_some_and(|old| old == key))
            })
    }

    pub(crate) fn refuse(&self, key: &str) {
        if self.refused(key) {
            return;
        }
        self.lock().push(key.to_owned());
        let _lock = self.lock();
        if let (Ok(mut data), Ok(key)) = (self.read(), seal(key)) {
            data.refused.push(key);
            let extra = data.refused.len().saturating_sub(REFUSED);
            data.refused.drain(..extra);
            let _ = self.write(&data);
        }
    }
}
