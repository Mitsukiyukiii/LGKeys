// All HWNDs and UI state belong to the message thread. The worker posts only numbers.
use super::*;
use std::{
    cell::{Cell, OnceCell, RefCell},
    env,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc,
};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};

mod draw;
mod tray;

const CLASS: PCWSTR = w!("LGKeys.BrightnessPanel");
const TBM_GETPOS: u32 = WM_USER;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const TRAY: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const RESULT: u32 = WM_APP + 3;
const BASE: usize = 0x4700;
const FIRST: usize = 100;
const REFRESH: usize = 110;
const OPTIONS: usize = 111;
const SLIDER: usize = 112;
const COMMIT: usize = 1;
const WIDTH: i32 = 392;
const HEIGHT: i32 = 222;

struct App {
    hwnd: HWND,
    slider: HWND,
    icon: HICON,
    dpi: i32,
    taskbar_created: u32,
    has_icon: Cell<bool>,
    keys: Vec<usize>,
    panel: RefCell<Panel>,
    tx: mpsc::Sender<Request>,
}

thread_local! { static APP:OnceCell<App>=const{OnceCell::new()}; }
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn error(s: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            w!("LGKeys"),
            MB_OK | MB_ICONERROR,
        );
    }
}

impl App {
    fn px(&self, v: i32) -> i32 {
        (v * self.dpi + 48) / 96
    }

    unsafe fn redraw(&self) {
        InvalidateRect(self.hwnd, null(), 0);
        for i in FIRST..FIRST + PRESETS.len() {
            InvalidateRect(GetDlgItem(self.hwnd, i as i32), null(), 0);
        }
    }
    unsafe fn sync(&self) {
        let level = self.panel.borrow().level;
        if let Some(v) = level {
            SendMessageW(self.slider, TBM_SETPOS, 1, v as isize);
        }
        InvalidateRect(self.slider, null(), 0);
        self.redraw();
        if !self.notify(NIM_MODIFY) {
            self.has_icon.set(self.notify(NIM_ADD));
        }
    }
    unsafe fn send(&self, target: Option<u8>) {
        KillTimer(self.hwnd, COMMIT);
        let r = self.panel.borrow_mut().request(target);
        if self.tx.send(r).is_err() {
            self.panel.borrow_mut().finish(r.revision, None);
        }
        self.sync();
    }
    unsafe fn refresh(&self) {
        let status = self.panel.borrow().status;
        if !matches!(status, Status::Applying | Status::Preview) {
            self.send(None);
        }
    }
    unsafe fn open(&self) {
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
        SetFocus(self.slider);
        self.refresh();
    }
    unsafe fn hide(&self) {
        if self.has_icon.get() {
            ShowWindow(self.hwnd, SW_HIDE);
        } else {
            DestroyWindow(self.hwnd);
        }
    }
    unsafe fn message(&self, msg: u32, wp: usize, lp: isize) -> isize {
        let h = self.hwnd;
        match msg {
            WM_HOTKEY if self.keys.contains(&wp) => self.send(Some(value(wp - BASE))),
            WM_COMMAND if wp >> 16 == 0 => {
                let id = wp & 0xffff;
                if (FIRST..FIRST + PRESETS.len()).contains(&id) {
                    self.send(Some(PRESETS[id - FIRST]));
                } else if id == REFRESH {
                    self.refresh();
                } else if id == OPTIONS {
                    self.menu(true);
                } else if id == IDCANCEL as usize {
                    self.hide();
                }
            }
            WM_HSCROLL if lp as HWND == self.slider => {
                let v = SendMessageW(self.slider, TBM_GETPOS, 0, 0) as u8;
                let event = (wp & 0xffff) as u32;
                if event != TB_ENDTRACK {
                    self.panel.borrow_mut().preview(v);
                    self.redraw();
                    // Dragging is local. Arrow keys and track clicks use a short debounce.
                    KillTimer(h, COMMIT);
                    if event != TB_THUMBTRACK && SetTimer(h, COMMIT, 140, None) == 0 {
                        self.send(Some(v));
                    }
                } else {
                    let status = self.panel.borrow().status;
                    if status == Status::Preview {
                        self.send(Some(v));
                    }
                }
            }
            WM_TIMER if wp == COMMIT => {
                KillTimer(h, COMMIT);
                let (status, v) = {
                    let p = self.panel.borrow();
                    (p.status, p.level)
                };
                if status == Status::Preview {
                    self.send(v);
                }
            }
            RESULT => {
                let actual = u8::try_from(lp).ok().filter(|&v| v <= 100);
                let updated = self.panel.borrow_mut().finish(wp, actual);
                if updated {
                    self.sync();
                }
            }
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return 1,
            WM_DRAWITEM if wp != 0 => {
                self.button(&*(lp as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_NOTIFY if lp != 0 => {
                let hdr = &*(lp as *const NMHDR);
                if hdr.hwndFrom == self.slider && hdr.code == NM_CUSTOMDRAW {
                    let cd = &*(lp as *const NMCUSTOMDRAW);
                    if cd.dwDrawStage == CDDS_PREPAINT {
                        self.track(cd.hdc);
                        return CDRF_SKIPDEFAULT as isize;
                    }
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            SHOW => self.open(),
            TRAY => match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => self.open(),
                WM_RBUTTONUP | WM_CONTEXTMENU => self.menu(false),
                _ => {}
            },
            x if x == self.taskbar_created && x != 0 => {
                self.has_icon
                    .set(self.notify(NIM_ADD) || self.notify(NIM_MODIFY));
                if !self.has_icon.get() {
                    self.open();
                }
            }
            WM_CLOSE => self.hide(),
            WM_DESTROY => {
                self.notify(NIM_DELETE);
                for &id in &self.keys {
                    UnregisterHotKey(h, id as i32);
                }
                DestroyIcon(self.icon);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        0
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    APP.with(|slot| match slot.get() {
        Some(a) if a.hwnd == hwnd => a.message(msg, wp, lp),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    })
}

pub fn run() -> Result<(), String> {
    let exe =
        PathBuf::from(env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
            .join("LGTV Companion")
            .join("LGTVcli.exe");
    unsafe {
        SetProcessDPIAware();
        let previous = FindWindowW(CLASS, null());
        if !previous.is_null() {
            SetForegroundWindow(previous);
            PostMessageW(previous, SHOW, 0, 0);
            return Ok(());
        }
        if !exe.is_file() {
            return Err("Install LGTV Companion in its default folder and pair Device1.".into());
        }
        let dpi = GetDpiForSystem().max(96) as i32;
        let px = |v: i32| (v * dpi + 48) / 96;
        let module = GetModuleHandleW(null());
        let icon = tray::sun();
        if icon.is_null() {
            return Err("Could not create the LGKeys tray icon.".into());
        }
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: module,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0 {
            return Err("Could not register the panel.".into());
        }
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        if InitCommonControlsEx(&controls) == 0 {
            return Err("Windows common controls unavailable.".into());
        }
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut r = RECT {
            left: 0,
            top: 0,
            right: px(WIDTH),
            bottom: px(HEIGHT),
        };
        AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi as u32);
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut info);
        let area = info.rcWork;
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            w!("LGKeys"),
            style,
            (area.right - width - px(12)).max(area.left),
            (area.bottom - height - px(12)).max(area.top),
            width,
            height,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if hwnd.is_null() {
            return Err("Unable to create the LGKeys panel.".into());
        }
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&1i32 as *const i32).cast(),
            4,
        );
        let child = |id: usize,
                     kind: PCWSTR,
                     title: &str,
                     flags: u32,
                     rect: [i32; 4]|
         -> Result<HWND, String> {
            let [x, y, w, h] = rect.map(px);
            let result = CreateWindowExW(
                0,
                kind,
                wide(title).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | flags,
                x,
                y,
                w,
                h,
                hwnd,
                id as HMENU,
                module,
                null(),
            );
            if result.is_null() {
                Err(format!("Unable to create {title}."))
            } else {
                Ok(result)
            }
        };
        let slider = child(
            SLIDER,
            TRACKBAR_CLASSW,
            "OLED brightness",
            TBS_NOTICKS,
            [14, 75, 364, 34],
        )?;
        SendMessageW(slider, TBM_SETRANGE, 0, 100 << 16);
        SendMessageW(slider, TBM_SETPAGESIZE, 0, 10);
        for (i, v) in PRESETS.iter().enumerate() {
            child(
                FIRST + i,
                w!("BUTTON"),
                &v.to_string(),
                BS_OWNERDRAW as u32,
                [22 + i as i32 * 71, 119, 64, 35],
            )?;
        }
        child(
            REFRESH,
            w!("BUTTON"),
            "Refresh",
            BS_OWNERDRAW as u32,
            [209, 176, 76, 32],
        )?;
        child(
            OPTIONS,
            w!("BUTTON"),
            "Options",
            BS_OWNERDRAW as u32,
            [292, 176, 78, 32],
        )?;
        let keys: Vec<_> = KEYS
            .iter()
            .enumerate()
            .filter_map(|(i, &key)| {
                let id = BASE + i;
                (RegisterHotKey(hwnd, id as i32, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key) != 0)
                    .then_some(id)
            })
            .collect();
        let (tx, rx) = mpsc::channel();
        let address = hwnd as usize;
        thread::spawn(move || {
            worker(&exe, rx, |revision, actual| {
                PostMessageW(
                    address as HWND,
                    RESULT,
                    revision,
                    actual.map_or(-1, isize::from),
                );
            })
        });
        APP.with(|slot| {
            let a = slot.get_or_init(|| App {
                hwnd,
                slider,
                icon,
                dpi,
                keys,
                tx,
                panel: RefCell::new(Panel::new()),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                has_icon: Cell::new(false),
            });
            a.has_icon.set(a.notify(NIM_ADD));
            if !env::args_os().any(|arg| arg == "--tray")
                || !a.has_icon.get()
                || a.keys.len() != KEYS.len()
            {
                a.open();
            }
        });
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                SendMessageW(hwnd, WM_CLOSE, 0, 0);
            } else if msg.message == WM_HOTKEY || IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}
