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
const PRESETS: [u8; 5] = [0, 25, 50, 75, 100];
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

fn invoke(exe: &Path, level: Option<u8>) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW for the CLI only
    }
    if let Some(v) = level {
        if v > 100 {
            return Err("Brightness out of range".into());
        }
        cmd.arg("-backlight").arg(v.to_string());
    } else {
        cmd.args(["-ok", "backlight", "-get_system_settings", "picture"]);
        // Rust escapes the inner quotes when constructing the Windows command line.
        cmd.arg(r#"["backlight"]"#);
    }
    cmd.arg(DEVICE);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("LGTVcli failed to start ({e})"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(6) => {
                thread::sleep(Duration::from_millis(15))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other {
                    Err(e) => e.to_string(),
                    _ => "LGTVcli timed out. Check the TV and pairing.".into(),
                });
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // Luna writes have no useful acknowledgement. Verification always uses a separate query.
    let luna_write = level.is_some() && text.contains("Cannot relay luna response");
    if !out.status.success() && !luna_write {
        return Err(format!("LGTVcli exited with {}", out.status));
    }
    Ok(text)
}

fn read(exe: &Path) -> Result<u8, String> {
    let response = invoke(exe, None)?;
    parse_level(&response).ok_or_else(|| "No usable readback. Check Device1 and TV pairing.".into())
}

fn verify(exe: &Path, target: u8) -> Result<u8, String> {
    let mut result = Err("No readback".into());
    for delay in [120, 240, 480] {
        thread::sleep(Duration::from_millis(delay));
        result = read(exe);
        if result.as_ref().ok() == Some(&target) || result.is_err() {
            break;
        }
    }
    result
}

// The UI assigns a revision to each request. Only the latest reply can update it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    revision: usize,
    target: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Reading,
    Preview,
    Applying,
    Ready,
    Mismatch(u8),
    Unavailable,
}

struct Panel {
    revision: usize,
    level: Option<u8>,
    status: Status,
}

impl Panel {
    fn new() -> Self {
        Self {
            revision: 0,
            level: None,
            status: Status::Reading,
        }
    }

    fn preview(&mut self, level: u8) {
        self.revision = self.revision.wrapping_add(1);
        self.level = Some(level);
        self.status = Status::Preview;
    }

    fn request(&mut self, target: Option<u8>) -> Request {
        self.revision = self.revision.wrapping_add(1);
        if let Some(v) = target {
            self.level = Some(v);
            self.status = Status::Applying;
        } else {
            self.status = Status::Reading;
        }
        Request {
            revision: self.revision,
            target,
        }
    }

    fn finish(&mut self, revision: usize, actual: Option<u8>) -> bool {
        if revision != self.revision {
            return false;
        }
        self.status = match (actual, self.level, self.status) {
            (None, _, _) => Status::Unavailable,
            (Some(v), Some(wanted), Status::Applying) if v != wanted => Status::Mismatch(wanted),
            _ => Status::Ready,
        };
        self.level = actual;
        true
    }
}

fn worker(exe: &Path, queue: Receiver<Request>, reply: impl Fn(usize, Option<u8>)) {
    while let Ok(mut request) = queue.recv() {
        // Drop superseded presets. A pending refresh must never cancel a write.
        while let Ok(newer) = queue.try_recv() {
            request = Request {
                revision: newer.revision,
                target: newer.target.or(request.target),
            };
        }
        let result = match request.target {
            Some(target) => invoke(exe, Some(target)).and_then(|_| verify(exe, target)),
            None => read(exe),
        };
        reply(request.revision, result.ok());
    }
}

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
