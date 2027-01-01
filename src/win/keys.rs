//! Registers the hotkeys with Windows, lets a person change them, and exports and
//! imports the settings.
use super::*;
use crate::shortcuts::{self, Combo, Hotkeys, Kind, ALT, CTRL, SHIFT, WIN};
use std::fs;
use windows_sys::Win32::{System::Threading::GetCurrentThreadId, UI::Controls::Dialogs::*};

const BASE: i32 = 0x4700;
const OWN: PCWSTR = w!("Software\\LGKeys");
const SAVED: PCWSTR = w!("Hotkeys");
// Separate taps of up and down are slower than arrow keys or a drag.
pub(super) const STEP_PAUSE: u32 = 400;
// The window hears these after Slint is done with the click that caused them.
pub(super) const CAUGHT: u32 = WM_APP + 20;
pub(super) const DIALOG: u32 = WM_APP + 21;
pub(super) const CAPTURE: usize = 20;
const EXPORT: usize = 1;
const IMPORT: usize = 2;
const RESET: usize = 3;
const HOTKEYS_TAB: i32 = 2;
const LARGEST_FILE: u64 = 64 * 1024;

pub(super) struct Keys {
    hotkeys: Cell<Hotkeys>,
    // One bit for each hotkey Windows gave us.
    held: Cell<u32>,
    hook: Cell<HHOOK>,
}

unsafe fn load() -> Hotkeys {
    let mut text = vec![0u16; 16 * 1024];
    let mut bytes = (text.len() * 2) as u32;
    let code = RegGetValueW(
        HKEY_CURRENT_USER,
        OWN,
        SAVED,
        RRF_RT_REG_SZ,
        null_mut(),
        text.as_mut_ptr().cast(),
        &mut bytes,
    );
    if code != ERROR_SUCCESS {
        return shortcuts::defaults();
    }
    let length = (bytes as usize / 2).saturating_sub(1);
    shortcuts::from_json(&String::from_utf16_lossy(&text[..length]))
        .map_or_else(|_| shortcuts::defaults(), |saved| saved.hotkeys)
}

unsafe fn save(hotkeys: &Hotkeys) -> bool {
    let text = wide(&shortcuts::to_json(hotkeys, None));
    RegSetKeyValueW(
        HKEY_CURRENT_USER,
        OWN,
        SAVED,
        REG_SZ,
        text.as_ptr().cast(),
        (text.len() * 2) as u32,
    ) == ERROR_SUCCESS
}

// What this keyboard prints on a key whose place depends on the language.
unsafe fn key_label(combo: Combo) -> String {
    if matches!(combo.key, 0xba | 0xbf | 0xc0 | 0xdb..=0xde) {
        let c = MapVirtualKeyW(combo.key, MAPVK_VK_TO_CHAR) & 0xffff;
        if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && *c != '`') {
            return c.to_uppercase().collect();
        }
    }
    combo.name()
}

fn view(hotkeys: &Hotkeys, index: usize, free: bool) -> HotkeyView {
    let hotkey = hotkeys[index];
    let normal = shortcuts::defaults()[index];
    let (top, bottom) = hotkey.combo.lines(&unsafe { key_label(hotkey.combo) });
    HotkeyView {
        amount: hotkey.amount.into(),
        direction: match hotkey.kind {
            Kind::Set => 0,
            Kind::Lower => -1,
            Kind::Raise => 1,
        },
        keys: format!("{top} {bottom}").trim().into(),
        top: top.into(),
        bottom: bottom.into(),
        free,
        amount_changed: hotkey.amount != normal.amount,
        keys_changed: hotkey.combo != normal.combo,
    }
}

pub(super) fn views(hotkeys: &Hotkeys, held: u32) -> ModelRc<HotkeyView> {
    let list: Vec<_> = (0..hotkeys.len())
        .map(|i| view(hotkeys, i, held & (1 << i) != 0))
        .collect();
    ModelRc::new(VecModel::from(list))
}

// Sees key presses for our own windows only, and only while choosing new keys.
unsafe extern "system" fn caught(code: i32, key: usize, state: isize) -> isize {
    let Some(a) = app().filter(|_| code == HC_ACTION as i32) else {
        return CallNextHookEx(null_mut(), code, key, state);
    };
    let released = state & (1 << 31) != 0;
    let modifier = matches!(
        key as u16,
        VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK
    );
    if !released && !modifier {
        let down = |key: VIRTUAL_KEY| GetKeyState(key.into()) < 0;
        let mut mods = 0;
        for (bit, pressed) in [
            (CTRL, down(VK_CONTROL)),
            (ALT, down(VK_MENU)),
            (SHIFT, down(VK_SHIFT)),
            (WIN, down(VK_LWIN) || down(VK_RWIN)),
        ] {
            if pressed {
                mods |= bit;
            }
        }
        PostMessageW(a.hwnd, CAUGHT, key, mods.into());
    }
    1
}

// Returns None when the person cancels.
unsafe fn ask_file(owner: HWND, saving: bool) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = [0u16; 1024];
    if saving {
        for (to, from) in path.iter_mut().zip("LGKeys settings.json".encode_utf16()) {
            *to = from;
        }
    }
    let filter = wide("LGKeys settings (*.json)\0*.json\0All files (*.*)\0*.*\0");
    let mut ask = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrDefExt: w!("json"),
        Flags: OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST
            | if saving {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..zeroed()
    };
    let chosen = if saving {
        GetSaveFileNameW(&mut ask)
    } else {
        GetOpenFileNameW(&mut ask)
    };
    let length = path.iter().position(|&c| c == 0)?;
    (chosen != 0).then(|| std::ffi::OsString::from_wide(&path[..length]).into())
}

fn read_settings(path: &Path) -> Result<shortcuts::Saved, String> {
    let unreadable = |_| "Couldn’t read that file.".to_string();
    if fs::metadata(path).map_err(unreadable)?.len() > LARGEST_FILE {
        return Err("This isn’t an LGKeys settings file.".into());
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    shortcuts::from_json(&String::from_utf8_lossy(&bytes))
}

impl Keys {
    pub(super) unsafe fn new() -> Self {
        Self {
            hotkeys: Cell::new(load()),
            held: Cell::new(0),
            hook: Cell::new(null_mut()),
        }
    }

    pub(super) fn all_free(&self) -> bool {
        self.held.get().count_ones() as usize == shortcuts::COUNT
    }
}

impl App {
    pub(super) unsafe fn release_keys(&self) {
        for i in 0..shortcuts::COUNT {
            if self.keys.held.get() & (1 << i) != 0 {
                UnregisterHotKey(self.hwnd, BASE + i as i32);
            }
        }
        self.keys.held.set(0);
    }

    pub(super) unsafe fn hold_keys(&self) {
        self.release_keys();
        let mut held = 0;
        for (i, hotkey) in self.keys.hotkeys.get().iter().enumerate() {
            let mods = u32::from(hotkey.combo.mods) | MOD_NOREPEAT;
            if RegisterHotKey(self.hwnd, BASE + i as i32, mods, hotkey.combo.key) != 0 {
                held |= 1 << i;
            }
        }
        self.keys.held.set(held);
        self.show_keys();
    }

    fn show_keys(&self) {
        let keys = &self.keys;
        self.ui
            .set_hotkeys(views(&keys.hotkeys.get(), keys.held.get()));
    }

    pub(super) unsafe fn hotkey(&self, id: usize) {
        let index = id.wrapping_sub(BASE as usize);
        let Some(hotkey) = self.keys.hotkeys.get().get(index).copied() else {
            return;
        };
        match hotkey.kind {
            Kind::Set => self.send(Some(hotkey.amount)),
            Kind::Lower => self.step(-i32::from(hotkey.amount)),
            Kind::Raise => self.step(hotkey.amount.into()),
        }
    }

    // Quick taps add up, and the TV only gets the last value.
    unsafe fn step(&self, by: i32) {
        let mut step = self.panel.borrow_mut().step(by);
        if step == Step::Read {
            // The remote may have changed the level since the last check.
            self.send(None);
            if self.offline() {
                return;
            }
            step = self.panel.borrow_mut().step(by);
        }
        if step == Step::Hold {
            self.pause_then_commit();
        }
    }

    pub(super) unsafe fn pause_then_commit(&self) {
        self.sync();
        if SetTimer(self.hwnd, COMMIT, STEP_PAUSE, None) == 0 {
            self.commit();
        }
    }

    fn note(&self, text: &str, bad: bool) {
        self.ui.set_hotkey_note(text.into());
        self.ui.set_hotkey_note_bad(bad);
    }

    fn selected(&self) -> usize {
        (self.ui.get_hotkey().max(0) as usize).min(shortcuts::COUNT - 1)
    }

    unsafe fn use_hotkeys(&self, hotkeys: Hotkeys, note: &str) {
        self.keys.hotkeys.set(hotkeys);
        self.hold_keys();
        if save(&hotkeys) {
            self.note(note, false);
        } else {
            self.note("This works now, but Windows couldn’t save it.", true);
        }
    }

    unsafe fn change_amount(&self, amount: i32) {
        self.stop_capture();
        let mut hotkeys = self.keys.hotkeys.get();
        let hotkey = &mut hotkeys[self.selected()];
        let Some(amount) = u8::try_from(amount).ok().filter(|&v| hotkey.allows(v)) else {
            return;
        };
        if hotkey.amount != amount {
            hotkey.amount = amount;
            self.use_hotkeys(hotkeys, "");
        }
    }

    unsafe fn change_keys(&self, combo: Combo) {
        let mut hotkeys = self.keys.hotkeys.get();
        match shortcuts::assign(&mut hotkeys, self.selected(), combo) {
            Ok(()) => self.use_hotkeys(hotkeys, ""),
            Err(why) => self.note(&why, true),
        }
    }

    unsafe fn capture(&self) {
        if self.capturing() {
            return self.stop_capture();
        }
        // Our own hotkeys would not reach the window as key presses.
        self.release_keys();
        let hook = SetWindowsHookExW(
            WH_KEYBOARD,
            Some(caught),
            null_mut(),
            GetCurrentThreadId(),
        );
        if hook.is_null() {
            self.hold_keys();
            return self.note("Windows wouldn’t let LGKeys listen for keys.", true);
        }
        self.keys.hook.set(hook);
        self.ui.set_capturing(true);
        self.note("Hold Ctrl or Alt and press a key. Esc cancels.", false);
        SetTimer(self.hwnd, CAPTURE, 200, None);
    }

    fn capturing(&self) -> bool {
        !self.keys.hook.get().is_null()
    }

    pub(super) unsafe fn stop_capture(&self) {
        KillTimer(self.hwnd, CAPTURE);
        let hook = self.keys.hook.replace(null_mut());
        if !hook.is_null() {
            UnhookWindowsHookEx(hook);
            self.ui.set_capturing(false);
            self.note("", false);
            self.hold_keys();
        }
    }

    // Leaving the window or the tab cancels, so the hotkeys come back.
    pub(super) unsafe fn watch_capture(&self) {
        let front = self.ui.window().is_visible()
            && self
                .panel_window()
                .is_some_and(|h| h == GetForegroundWindow());
        if !front || self.ui.get_section() != 1 || self.ui.get_tab() != HOTKEYS_TAB {
            self.stop_capture();
        }
    }

    pub(super) unsafe fn key_caught(&self, key: usize, mods: isize) {
        if !self.capturing() {
            return;
        }
        let combo = Combo {
            mods: mods as u8,
            key: key as u32,
        };
        if combo.mods == 0 && combo.key == u32::from(VK_ESCAPE) {
            return self.stop_capture();
        }
        // Keep listening after keys that can't work.
        if let Err(why) = combo.check() {
            return self.note(why, true);
        }
        self.stop_capture();
        self.change_keys(combo);
    }

    pub(super) unsafe fn dialog(&self, which: usize) {
        self.stop_capture();
        let owner = self.panel_window().unwrap_or(null_mut());
        match which {
            EXPORT => {
                let Some(path) = ask_file(owner, true) else {
                    return;
                };
                let appearance = match settings::appearance() {
                    settings::Appearance::System => "system",
                    settings::Appearance::Light => "light",
                    settings::Appearance::Dark => "dark",
                };
                let text = shortcuts::to_json(&self.keys.hotkeys.get(), Some(appearance));
                match fs::write(path, text) {
                    Ok(()) => self.note("Settings exported.", false),
                    Err(_) => self.note("Couldn’t save the file there.", true),
                }
            }
            IMPORT => {
                let Some(path) = ask_file(owner, false) else {
                    return;
                };
                match read_settings(&path) {
                    Ok(saved) => {
                        if let Some(name) = saved.appearance {
                            settings::set_appearance(match name.as_str() {
                                "light" => settings::Appearance::Light,
                                "dark" => settings::Appearance::Dark,
                                _ => settings::Appearance::System,
                            });
                            self.restyle();
                        }
                        self.use_hotkeys(saved.hotkeys, "Settings imported.");
                    }
                    Err(why) => self.note(&why, true),
                }
            }
            RESET => {
                let answer = MessageBoxW(
                    owner,
                    w!("Put every hotkey back to its default brightness and keys?"),
                    w!("LGKeys"),
                    MB_OKCANCEL | MB_ICONQUESTION,
                );
                if answer == IDOK {
                    self.use_hotkeys(shortcuts::defaults(), "All hotkeys are back to default.");
                }
            }
            _ => {}
        }
    }

    pub(super) fn connect_keys(&'static self) {
        let ui = &self.ui;
        unsafe {
            ui.on_select_hotkey(|index| {
                self.stop_capture();
                self.note("", false);
                self.ui.set_hotkey(index);
            });
            ui.on_change_amount(|amount| self.change_amount(amount));
            ui.on_reset_amount(|| {
                let normal = shortcuts::defaults()[self.selected()].amount;
                self.change_amount(normal.into());
            });
            ui.on_capture(|| self.capture());
            ui.on_reset_keys(|| {
                self.stop_capture();
                self.change_keys(shortcuts::defaults()[self.selected()].combo);
            });
            let ask = |which: usize| {
                move || {
                    PostMessageW(self.hwnd, DIALOG, which, 0);
                }
            };
            ui.on_export_file(ask(EXPORT));
            ui.on_import_file(ask(IMPORT));
            ui.on_reset_hotkeys(ask(RESET));
        }
    }
}
