use super::*;

// Match the taskbar: a light mark on a dark one, and the reverse.
pub(super) unsafe fn icon() -> HICON {
    let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).max(16);
    let colors = if settings::light_taskbar() {
        logo::DARK
    } else {
        logo::LIGHT
    };
    let mut pixels = logo::draw(size as u32, colors);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2); // Windows wants blue first.
    }
    let mask = vec![0u8; ((size + 15) / 16 * 2 * size) as usize];
    CreateIcon(
        GetModuleHandleW(null()),
        size,
        size,
        1,
        32,
        mask.as_ptr(),
        pixels.as_ptr(),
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
            hIcon: self.icon.get(),
            ..zeroed()
        };
        let tip = {
            let p = self.panel.borrow();
            let alias = self.ui.get_alias();
            let name = if alias.is_empty() {
                "LGKeys".to_owned()
            } else {
                format!("LGKeys · {alias}")
            };
            match (p.status, p.confirmed) {
                (Status::Mismatch, _) => format!("{name} · {}", p.say()),
                (Status::Failed(_) | Status::Disconnected, _) => {
                    format!("{name} · {}", p.connection())
                }
                (_, Some(v)) => format!("{name} · {v}%"),
                _ => name,
            }
        };
        for (dst, c) in info.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *dst = c;
        }
        Shell_NotifyIconW(action, &info) != 0
    }

    pub(super) unsafe fn menu(&self) {
        let m = CreatePopupMenu();
        if m.is_null() {
            return;
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let check = if settings::at_sign_in() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        AppendMenuW(m, MF_STRING, 1, w!("Open LGKeys"));
        AppendMenuW(m, MF_STRING | check, 2, w!("Start when I sign in"));
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 3, w!("Exit LGKeys"));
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
            2 => self.toggle_sign_in(),
            3 => {
                DestroyWindow(self.hwnd);
            }
            _ => {}
        }
    }
}
