//! LGTVcli.exe, the fallback when LGKeys cannot reach the TV itself. It reads
//! Companion's settings on every launch.
use super::DEVICE;
use crate::{backend::Tv, parse_level, parse_model, Failure};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

enum Action {
    Read,
    Set(u8),
    Model,
}

pub(crate) struct Cli(pub PathBuf);

impl Tv for Cli {
    fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        parse_level(&self.run(Action::Read, deadline)?).ok_or(Failure::Readback)
    }
    fn set(&mut self, target: u8, deadline: Instant) -> Result<(), Failure> {
        self.run(Action::Set(target), deadline).map(drop)
    }
    fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        parse_model(&self.run(Action::Model, deadline)?).ok_or(Failure::Readback)
    }
}

impl Cli {
    fn run(&self, action: Action, deadline: Instant) -> Result<String, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        let mut cmd = Command::new(&self.0);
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
        let mut child = cmd.arg(DEVICE).spawn().map_err(|_| {
            if self.0.is_file() {
                Failure::Start
            } else {
                // Companion was removed, so the TV had only the direct route.
                Failure::Unavailable
            }
        })?;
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
}
