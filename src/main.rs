#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::Receiver,
    thread,
    time::{Duration, Instant},
};

const DEVICE: &str = "Device1";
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
}

enum Action {
    Read,
    Set(u8),
    Model,
}

fn run_cli(exe: &Path, action: Action, deadline: Instant) -> Result<String, Failure> {
    if Instant::now() >= deadline {
        return Err(Failure::Timeout);
    }
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    match action {
        Action::Set(v) if v > 100 => return Err(Failure::Range),
        Action::Set(v) => {
            cmd.arg("-backlight").arg(v.to_string());
        }
        Action::Read => {
            cmd.args([
                "-ok",
                "backlight",
                "-get_system_settings",
                "picture",
                r#"["backlight"]"#,
            ]);
        }
        Action::Model => {
            cmd.args(["-ok", "modelName", "-request", "system/getSystemInfo"]);
        }
    }
    let mut child = cmd.arg(DEVICE).spawn().map_err(|_| Failure::Start)?;
    let limit = deadline.min(Instant::now() + Duration::from_secs(6));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < limit => thread::sleep(Duration::from_millis(15)),
            event => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if event.is_err() {
                    Failure::Unavailable
                } else {
                    Failure::Timeout
                });
            }
        }
    }
    let out = child.wait_with_output().map_err(|_| Failure::Unavailable)?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let luna = matches!(action, Action::Set(_)) && text.contains("Cannot relay luna response");
    if !luna && (!out.status.success() || text.contains("\"error\"")) {
        return Err(Failure::Unavailable);
    }
    Ok(text)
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

fn read(exe: &Path, deadline: Instant) -> Result<u8, Failure> {
    parse_level(&run_cli(exe, Action::Read, deadline)?).ok_or(Failure::Readback)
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
}
impl Panel {
    fn new() -> Self {
        Self {
            revision: 0,
            steps: 0,
            requested: None,
            confirmed: None,
            status: Status::Reading,
        }
    }
    fn level(&self) -> Option<u8> {
        self.requested.or(self.confirmed)
    }
    // After a problem, show what the TV last reported instead of the request.
    fn shown(&self) -> Option<u8> {
        if self.status.retry() {
            self.confirmed
        } else {
            self.level()
        }
    }
    fn preview(&mut self, v: u8) {
        self.revision = self.revision.wrapping_add(1);
        self.steps = 0;
        self.requested = Some(v);
        self.status = Status::Preview;
    }
    fn request(&mut self, target: Option<u8>) -> Request {
        self.revision = self.revision.wrapping_add(1);
        self.steps = 0;
        self.requested = target;
        self.status = if target.is_some() {
            Status::Applying
        } else {
            Status::Reading
        };
        Request::new(self.revision, target)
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
        let steps = std::mem::take(&mut self.steps);
        match result {
            Ok(actual) => {
                self.confirmed = Some(actual);
                if steps != 0 {
                    self.move_from(actual, steps);
                } else if self.requested.is_some_and(|v| v != actual) {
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
            (Status::Failed(_), _) => "Not responding",
            (Status::Disconnected, _) => "Disconnected",
            (_, None) => "Connecting…",
            _ => "Connected",
        }
    }
    // The line under the brightness heading.
    fn say(&self) -> String {
        match (self.status, self.confirmed) {
            (Status::Failed(Failure::Start), _) => "LGTV Companion can’t start".into(),
            (Status::Failed(_), _) => "TV not responding".into(),
            (Status::Mismatch, Some(v)) => format!("TV stayed at {v}"),
            (Status::Mismatch, None) => "TV kept another value".into(),
            (Status::Reading, _) => "Checking the TV…".into(),
            (Status::Preview | Status::Applying | Status::Verifying, _) => "Setting…".into(),
            (Status::Disconnected, _) => "Brightness control is paused".into(),
            (Status::Ready, _) => "Set on the TV".into(),
        }
    }
}

#[derive(Debug)]
enum Event {
    Checking(usize),
    Done(usize, Result<u8, Failure>),
    Model(String),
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
        if req.link != Link::Keep {
            tv.disconnect();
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
mod backend;
mod companion;
#[cfg(windows)]
mod direct;
#[cfg(windows)]
mod lan;
mod recovery;
mod shortcuts;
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
