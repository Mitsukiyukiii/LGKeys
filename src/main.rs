#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]
use std::{
    sync::mpsc::Receiver,
    thread,
    time::{Duration, Instant},
};

// US top row, left to right. VK_OEM_3 = grave/tilde, 0x30..39 = regular digits.
const KEYS: &[u32; 11] = &[
    0xc0, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30,
];
fn value(slot: usize) -> u8 {
    (slot * 10) as u8
}

fn parse_level(text: &str) -> Option<u8> {
    let s = text.trim().trim_start_matches('\u{feff}').trim();
    let s = s
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(s);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u8>().ok().filter(|&v| v <= 100)
}

const BUDGET: Duration = Duration::from_secs(8);
#[derive(Debug, Copy, Clone, PartialEq)]
enum Failure {
    Timeout,
    Start,
    Unavailable,
    Readback,
    Range,
    // This TV has no encrypted connection, which only LGTV Companion can use.
    NoCompanion,
    NotPaired,
    TvGone,
    // The TV forgot LGKeys, or this Windows account cannot read the key.
    PairAgain,
    // The file with the TVs cannot be understood.
    Damaged,
}
impl Failure {
    // Nothing is wrong with the TV. The person has to set something up first.
    fn setup(self) -> bool {
        matches!(
            self,
            Self::NoCompanion | Self::NotPaired | Self::TvGone | Self::PairAgain | Self::Damaged
        )
    }
}
fn parse_model(raw: &str) -> Option<String> {
    let name = raw.trim().trim_matches('"').trim();
    // Only a model label belongs in the panel, never raw CLI output.
    (name.len() <= 36
        && name.contains(|c: char| c.is_ascii_digit())
        && name.contains(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .-_".contains(c)))
    .then(|| name.to_string())
}

// OLED55G5WUA.DUSQDJR is the G5 to everyone but LG.
fn short_model(name: &str) -> &str {
    let Some(rest) = name.strip_prefix("OLED") else {
        return name;
    };
    let series = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    match series.as_bytes() {
        [letter, digit, ..] if letter.is_ascii_uppercase() && digit.is_ascii_digit() => {
            &series[..2]
        }
        _ => name,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    Keep,
    Renew,
    Drop,
}

#[derive(Clone, Copy, Debug)]
struct Request {
    revision: usize,
    target: Option<u8>,
    link: Link,
    at: Instant,
}
impl Request {
    fn new(revision: usize, target: Option<u8>) -> Self {
        Self {
            revision,
            target,
            link: Link::Keep,
            at: Instant::now(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Reading,
    Preview,
    Applying,
    Verifying,
    Ready,
    Mismatch,
    Failed(Failure),
    Disconnected,
}
impl Status {
    fn retry(self) -> bool {
        matches!(self, Self::Failed(_) | Self::Mismatch)
    }
}

/// A button to show beside the problem.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(test), allow(dead_code))]
enum Help {
    GetCompanion,
    AddTv,
    PairAgain,
}

#[derive(Debug, PartialEq)]
enum Step {
    Read,
    Wait,
    Hold,
}

struct Panel {
    revision: usize,
    // Up and down taps waiting for the TV to say where it is.
    steps: i32,
    requested: Option<u8>,
    confirmed: Option<u8>,
    status: Status,
    // A background read is on its way.
    watching: bool,
}
impl Panel {
    fn new() -> Self {
        Self {
            revision: 0,
            steps: 0,
            requested: None,
            confirmed: None,
            status: Status::Reading,
            watching: false,
        }
    }
    fn level(&self) -> Option<u8> {
        self.requested.or(self.confirmed)
    }
    // After a problem, show what the TV last reported instead of the request.
    fn shown(&self) -> Option<u8> {
        match self.status {
            Status::Disconnected => None,
            s if s.retry() => self.confirmed,
            _ => self.level(),
        }
    }
    fn preview(&mut self, v: u8) {
        self.revision = self.revision.wrapping_add(1);
        self.watching = false;
        self.steps = 0;
        self.requested = Some(v);
        self.status = Status::Preview;
    }
    fn request(&mut self, target: Option<u8>) -> Request {
        self.revision = self.revision.wrapping_add(1);
        self.watching = false;
        self.steps = 0;
        self.requested = target;
        self.status = if target.is_some() {
            Status::Applying
        } else {
            Status::Reading
        };
        Request::new(self.revision, target)
    }
    // Another PC or the remote may have changed the TV. This read keeps the current
    // revision, so its answer is ignored once the person touches anything.
    fn watch(&mut self) -> Option<Request> {
        if self.watching || self.status != Status::Ready {
            return None;
        }
        self.watching = true;
        Some(Request::new(self.revision, None))
    }
    // Move from a level that is already on its way, or ask for a fresh one first.
    fn step(&mut self, by: i32) -> Step {
        match (self.status, self.level()) {
            (Status::Reading, _) if self.revision > 0 => {
                self.steps += by;
                Step::Wait
            }
            (Status::Preview | Status::Applying | Status::Verifying, Some(v)) => {
                self.move_from(v, by);
                Step::Hold
            }
            _ => Step::Read,
        }
    }
    fn move_from(&mut self, level: u8, by: i32) {
        self.preview((i32::from(level) + by).clamp(0, 100) as u8);
    }
    fn disconnect(&mut self) -> Request {
        let mut r = self.request(None);
        r.link = Link::Drop;
        self.status = Status::Disconnected;
        r
    }
    fn reconnect(&mut self) -> Request {
        let mut r = self.request(None);
        r.link = Link::Renew;
        self.confirmed = None;
        r
    }
    fn finish(&mut self, revision: usize, result: Result<u8, Failure>) -> bool {
        if revision != self.revision {
            return false;
        }
        self.watching = false;
        let steps = std::mem::take(&mut self.steps);
        match result {
            Ok(actual) => {
                // A level that is neither the old one nor the requested one was set
                // by someone else meanwhile. Theirs was last, so it stands.
                let theirs = self.confirmed.is_some_and(|old| old != actual);
                let missed = self.requested.is_some_and(|wanted| wanted != actual);
                self.confirmed = Some(actual);
                if steps != 0 {
                    self.move_from(actual, steps);
                } else if missed && !theirs {
                    self.status = Status::Mismatch;
                } else {
                    self.status = Status::Ready;
                    self.requested = None;
                }
            }
            Err(e) => self.status = Status::Failed(e),
        }
        true
    }
    // The short state beside the TV name.
    fn connection(&self) -> &'static str {
        match (self.status, self.confirmed) {
            (Status::Failed(e), _) if e.setup() => "Not set up",
            (Status::Failed(_), _) => "Not responding",
            (Status::Disconnected, _) => "Disconnected",
            (_, None) => "Connecting…",
            _ => "Connected",
        }
    }
    // What the window can offer to put it right.
    #[cfg_attr(not(test), allow(dead_code))] // Not in the window yet.
    fn help(&self) -> Option<Help> {
        let Status::Failed(e) = self.status else {
            return None;
        };
        match e {
            Failure::NoCompanion => Some(Help::GetCompanion),
            Failure::NotPaired => Some(Help::AddTv),
            Failure::PairAgain | Failure::Damaged => Some(Help::PairAgain),
            _ => None,
        }
    }
    // What went wrong, shown in place of the heading. Empty when all is well.
    fn say(&self) -> String {
        match (self.status, self.confirmed) {
            (Status::Failed(Failure::Start), _) => "LGTV Companion can’t start".into(),
            (Status::Failed(Failure::NoCompanion), _) => "Needs LGTV Companion".into(),
            (Status::Failed(Failure::NotPaired), _) => "Add your TV".into(),
            (Status::Failed(Failure::TvGone), _) => "TV gone. Choose another.".into(),
            (Status::Failed(Failure::PairAgain), _) => "Pair this TV again".into(),
            (Status::Failed(Failure::Damaged), _) => "Saved TVs are damaged".into(),
            (Status::Failed(_), _) => "TV not responding".into(),
            (Status::Mismatch, Some(v)) => format!("TV stayed at {v}"),
            (Status::Mismatch, None) => "TV kept another value".into(),
            _ => String::new(),
        }
    }
}

#[derive(Debug)]
enum Event {
    Checking(usize),
    Done(usize, Result<u8, Failure>),
    // Empty after switching to another TV.
    Model(String),
    // Progress of finding or pairing a TV.
    #[cfg_attr(not(test), allow(dead_code))]
    Adding(add::Adding),
}

// Keep only the final value of a burst. Bound the quiet period for sustained input.
fn coalesce(mut r: Request, queue: &Receiver<Request>) -> Request {
    let until = Instant::now() + Duration::from_millis(160);
    loop {
        let wait = if r.target.is_some() {
            Duration::from_millis(48)
        } else {
            Duration::ZERO
        };
        let Ok(newer) =
            queue.recv_timeout(wait.min(until.saturating_duration_since(Instant::now())))
        else {
            return r;
        };
        r = if newer.link == Link::Keep {
            Request {
                target: newer.target.or(r.target),
                link: r.link,
                ..newer
            }
        } else {
            newer
        };
    }
}

fn worker(mut tv: impl backend::Tv, queue: Receiver<Request>, reply: impl Fn(Event)) {
    let mut pending = None;
    let mut model_pending = false;
    let mut model_attempted = false;
    'next: loop {
        // Query the model once after a successful read, giving user input priority.
        // The model shares this worker's registered connection.
        let first = if let Some(next) = pending.take() {
            next
        } else if model_pending {
            match queue.recv_timeout(Duration::from_millis(200)) {
                Ok(next) => next,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    model_attempted = true;
                    model_pending = false;
                    if let Ok(name) = tv.model(Instant::now() + Duration::from_secs(3)) {
                        reply(Event::Model(name));
                    }
                    continue;
                }
            }
        } else {
            let Ok(next) = queue.recv() else { return };
            next
        };
        let req = coalesce(first, &queue);
        let deadline = req.at + BUDGET;
        if req.link != Link::Keep && tv.disconnect() {
            // Forget the other TV's model and ask this one.
            model_attempted = false;
            model_pending = false;
            reply(Event::Model(String::new()));
        }
        if req.link == Link::Drop {
            model_pending = false;
            continue;
        }
        let mut done = |r: Result<u8, Failure>| {
            model_pending |= r.is_ok() && !model_attempted;
            reply(Event::Done(req.revision, r));
        };
        let Some(target) = req.target else {
            done(tv.read(deadline));
            continue;
        };
        if let Err(err) = tv.set(target, deadline) {
            done(Err(err));
            continue;
        }
        reply(Event::Checking(req.revision));
        for ms in [120, 240, 480] {
            let delay = Duration::from_millis(ms);
            if let Ok(newer) =
                queue.recv_timeout(delay.min(deadline.saturating_duration_since(Instant::now())))
            {
                pending = Some(newer);
                continue 'next;
            }
            if Instant::now() >= deadline {
                done(Err(Failure::Timeout));
                continue 'next;
            }
            let result = tv.read(deadline);
            if result.is_err() || result == Ok(target) || ms == 480 {
                done(result);
                continue 'next;
            }
        }
    }
}
mod add;
mod backend;
mod companion;
#[cfg(windows)]
mod direct;
#[cfg(windows)]
mod folders;
#[cfg(windows)]
mod lan;
mod recovery;
mod shortcuts;
mod store;
mod tvs;
mod webos;
#[cfg(windows)]
mod win;
#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        win::error(&e);
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("LGKeys requires Windows.");
}

#[cfg(test)]
mod tests;
