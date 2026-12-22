// LGKeys 0.1 - portable controls for LGTV Companion Device1.
#![cfg_attr(not(windows), allow(dead_code))]
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const DEVICE: &str = "Device1";
// US top row, left to right. VK_OEM_3 = grave/tilde, 0x30..39 = regular digits.
const KEYS: &[u32; 11] = &[
    0xc0, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30,
];
const LABELS: &[&str; 11] = &[
    "grave (~)",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "0",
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
    if !out.status.success() && !(level.is_some() && text.contains("Cannot relay luna response")) {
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

fn worker(exe: &Path, queue: Receiver<usize>, active: usize) {
    match read(exe) {
        Ok(level) => println!("Current brightness: {level} / 100. Ready."),
        Err(e) => println!("Initial check: {e} You can retry with a preset."),
    }
    let mut seen = [false; 11];
    while let Ok(mut slot) = queue.recv() {
        // Never replay old presets after slow network calls.
        while let Ok(newer) = queue.try_recv() {
            slot = newer;
        }
        let target = value(slot);
        let label = LABELS[slot];
        println!("Ctrl+Alt+{label}  ->  {target}");
        if let Err(e) = invoke(exe, Some(target)) {
            println!("  ERROR   {e}");
            continue;
        }
        match verify(exe, target) {
            Ok(v) if v == target => {
                seen[slot] = true;
                let n = seen.iter().filter(|&&b| b).count();
                println!("  OK      TV reports {v} / 100     [{n}/{active} active keys verified]");
            }
            Ok(v) => println!(
                "  CHECK   Requested {target}, TV reports {v}. Check Energy Saving and picture mode."
            ),
            Err(e) => println!("  CHECK   Sent {target}, unable to verify. {e}"),
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{env, io, path::PathBuf, ptr::null_mut};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        },
        WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
    };
    const BASE: i32 = 0x4700;
    struct Hotkeys(Vec<i32>);
    impl Drop for Hotkeys {
        fn drop(&mut self) {
            for &id in &self.0 {
                unsafe {
                    UnregisterHotKey(null_mut(), id);
                }
            }
        }
    }
    pub fn run() -> Result<(), String> {
        let path = PathBuf::from(
            env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()),
        )
        .join("LGTV Companion")
        .join("LGTVcli.exe");
        println!("LGKeys  /  LGTV Companion  /  Device1\n");
        if !path.is_file() {
            return Err(format!(
                "Missing {}. Check LGTV Companion installation.",
                path.display()
            ));
        }
        let mut registered = Hotkeys(Vec::new());
        println!("Hold Ctrl + Alt, then tap a top-row key. No Shift or Fn.");
        println!("Key          `    1    2    3    4    5    6    7    8    9    0");
        println!("Brightness   0   10   20   30   40   50   60   70   80   90  100\n");
        for (slot, &key) in KEYS.iter().enumerate() {
            let id = BASE + slot as i32;
            let ok = unsafe {
                RegisterHotKey(null_mut(), id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key)
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                println!(
                    "UNAVAILABLE: Ctrl+Alt+{} ({err}). Skipping this key.",
                    LABELS[slot]
                );
            } else {
                registered.0.push(id);
            }
        }
        let count = registered.0.len();
        if count == 0 {
            return Err("No hotkeys available. Is LGKeys already open?".into());
        }
        println!("{count}/11 keys registered. Minimize to keep running. Close or press Ctrl+C to stop.\n");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || worker(&path, rx, count));
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        loop {
            let ret = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
            if ret == 0 {
                break;
            }
            if ret < 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            if msg.message == WM_HOTKEY && registered.0.contains(&(msg.wParam as i32)) {
                tx.send(msg.wParam - BASE as usize)
                    .map_err(|_| "Control worker stopped.")?;
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        eprintln!("{e}\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
        std::process::exit(1);
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("LGKeys requires Windows.");
}

#[cfg(test)]
mod tests;
