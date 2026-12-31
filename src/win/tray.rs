use super::*;
use std::os::windows::ffi::OsStrExt;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("LGKeys");

fn command() -> Result<Vec<u16>, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = vec![b'"' as u16];
    cmd.extend(exe.as_os_str().encode_wide());
    cmd.extend(wide("\" --tray"));
    if cmd.len() > 260 {
        return Err("Move LGKeys to a shorter path before enabling sign-in.".into());
    }
    Ok(cmd)
}

unsafe fn enabled() -> bool {
    if package::packaged() {
        return package::startup_enabled();
    }
    let mut buf = [0u16; 260];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let result = RegGetValueW(
        HKEY_CURRENT_USER,
        RUN,
        NAME,
        RRF_RT_REG_SZ,
        null_mut(),
        buf.as_mut_ptr().cast(),
        &mut bytes,
    );
    result == ERROR_SUCCESS && command().is_ok_and(|cmd| buf.starts_with(&cmd))
}

unsafe fn toggle() -> Result<(), String> {
    if package::packaged() {
        return package::toggle_startup();
    }
    let code = if enabled() {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
    } else {
        let cmd = command()?;
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ,
            cmd.as_ptr().cast(),
            (cmd.len() * 2) as u32,
        )
    };
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "Could not change sign-in settings (Windows error {code})."
        ))
    }
}

// A small sun on a transparent background, generated once at startup.
pub(super) unsafe fn sun() -> HICON {
    let mut bgra = [0u32; 32 * 32];
    let mut mask = [255u8; 128];
    for (i, pixel) in bgra.iter_mut().enumerate() {
        let x = (i % 32) as f32 - 15.5;
        let y = (i / 32) as f32 - 15.5;
        let radius = x.hypot(y);
        let ray = (x * y).abs().min((x * x - y * y).abs() * 0.5);
        if radius < 8.4 || ((10.6..15.6).contains(&radius) && ray < 1.7 * radius) {
            *pixel = 0xffffc34d;
            mask[i / 8] &= !(128 >> (i % 8));
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        32,
        32,
        1,
        32,
        mask.as_ptr(),
        bgra.as_ptr().cast(),
    )
}

impl App {
    pub(super) unsafe fn notify(&self, action: NOTIFY_ICON_MESSAGE) -> bool {
        let mut info = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..zeroed()
        };
        let tip = {
            let p = self.panel.borrow();
            match (p.status, p.confirmed) {
                (Status::Failed(_), _) => "LGKeys - Readback failed. Open to retry.".to_string(),
                (Status::Mismatch, Some(v)) => {
                    format!("LGKeys - TV reports {v}. Check picture settings.")
                }
                (Status::Ready, Some(v)) => format!("LGKeys - OLED brightness {v} / 100"),
                _ => "LGKeys - OLED brightness".to_string(),
            }
        };
        for (dst, c) in info.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = c;
        }
        Shell_NotifyIconW(action, &info) != 0
    }

    pub(super) unsafe fn menu(&self, from_button: bool) {
        let m = CreatePopupMenu();
        if m.is_null() {
            return;
        }
        let mut pt: POINT = zeroed();
        if from_button {
            let mut r: RECT = zeroed();
            GetWindowRect(GetDlgItem(self.hwnd, OPTIONS as i32), &mut r);
            pt.x = r.right;
            pt.y = r.top;
        } else {
            GetCursorPos(&mut pt);
            AppendMenuW(m, MF_STRING, 1, w!("Open LGKeys"));
        }
        if self.panel.borrow().status.retry() {
            AppendMenuW(m, MF_STRING, 6, w!("Read current brightness"));
        }
        let check = if enabled() { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(m, MF_STRING | check, 2, w!("Start at sign-in"));
        AppendMenuW(m, MF_STRING, 3, w!("Keyboard shortcuts"));
        AppendMenuW(m, MF_STRING, 5, w!("Profile next drag"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 4, w!("Exit LGKeys"));
        SetForegroundWindow(self.hwnd);
        let action = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_RIGHTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            self.hwnd,
            null(),
        );
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        DestroyMenu(m);
        match action {
            1 => self.open(),
            2 => {
                if let Err(e) = toggle() {
                    error(&e);
                }
            }
            3 => {
                let mut msg = String::from(concat!(
                    "Hold Ctrl + Alt and tap a top-row key.\n\n",
                    "Grave / tilde (left of 1) sets the minimum.\n",
                    "1 through 9 set 10 through 90.\n",
                    "0 sets the maximum.\n\n",
                    "Close the panel to keep hotkeys active.\n",
                    "Choose Exit LGKeys to release them.\n"
                ));
                for i in 0..KEYS.len() {
                    if !self.keys.contains(&(BASE + i)) {
                        let key = if i == 0 {
                            "grave".to_owned()
                        } else {
                            (i % 10).to_string()
                        };
                        msg.push_str(&format!("\nUnavailable: Ctrl+Alt+{key}"));
                    }
                }
                MessageBoxW(
                    self.hwnd,
                    wide(&msg).as_ptr(),
                    w!("LGKeys shortcuts"),
                    MB_OK,
                );
            }
            6 => self.refresh(),
            5 => {
                if IsWindowVisible(self.hwnd) == 0 {
                    self.open();
                }
                MessageBoxW(self.hwnd,w!("After closing this message, drag the title bar continuously for 3–5 seconds. Release to see timings. Nothing is saved or sent."),w!("LGKeys drag profile"), MB_OK);
                self.profile.borrow_mut().armed = true;
            }
            4 => {
                DestroyWindow(self.hwnd);
            }
            _ => {}
        }
    }
}
