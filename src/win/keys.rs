//! Registers the hotkeys with Windows, lets a person change them, and exports and
//! imports the settings.
use super::ui::ShortcutEditor;
use super::*;
use crate::shortcuts::{self, Combo, Hotkeys, Kind, Settings, ALT, CTRL, SHIFT, WIN};
use std::fs;
use windows_sys::Win32::{System::Threading::GetCurrentThreadId, UI::Controls::Dialogs::*};

const BASE: i32 = 0x4700;

// Separate taps of up and down are slower than arrow keys or a drag.
pub(super) const STEP_PAUSE: u32 = 400;
// The window hears these after Slint is done with the click that caused them.
pub(super) const CAUGHT: u32 = WM_APP + 20;
pub(super) const DIALOG: u32 = WM_APP + 21;
pub(super) const CAPTURE: usize = 20;
const EXPORT: usize = 1;
const IMPORT: usize = 2;
const RESET: usize = 3;
pub(super) const HOTKEYS_TAB: i32 = 2;

#[derive(Default)]
pub(super) struct Keys {
    // One bit for each hotkey Windows gave us.
    held: Cell<u32>,
    hook: Cell<Option<HHOOK>>,
    conflict: Cell<Option<usize>>,
    undo: RefCell<Vec<(Hotkeys, u8, i32)>>,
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
    let label = unsafe { key_label(hotkey.combo) };
    let short = match hotkey.combo.key {
        0xae => "Vol−",
        0xaf => "Vol+",
        0xb0 => "Next",
        0xb1 => "Prev",
        0xb3 => "Play",
        _ => &label,
    };
    HotkeyView {
        amount: hotkey.amount.into(),
        direction: match hotkey.kind {
            Kind::Set => 0,
            Kind::Lower => -1,
            Kind::Raise => 1,
        },
        keys: hotkey.combo.label(&label).into(),
        linked: hotkey.linked,
        legend: short.into(),
        free,
        amount_changed: hotkey.amount != normal.amount,
        keys_changed: !hotkey.linked || hotkey.combo.key != normal.combo.key,
    }
}

pub(super) fn prepare_picker(ui: &PanelWindow, combo: Combo, defaults: u8) {
    let editor = ui.global::<ShortcutEditor>();
    let codes = shortcuts::picker_keys();
    let labels: Vec<slint::SharedString> = codes
        .iter()
        .map(|&key| {
            let name = unsafe { key_label(Combo { key, mods: 0 }) };
            name.into()
        })
        .collect();
    editor.set_ordered_keys(ModelRc::new(VecModel::from(labels)));
    editor.set_key_index(
        codes
            .iter()
            .position(|k| *k == combo.key)
            .unwrap_or_default() as i32,
    );
    editor.set_defaults(defaults.into());
    editor.set_key_mods(combo.mods.into());
    editor.set_chosen(combo.label(&unsafe { key_label(combo) }).into());
    editor.set_picker(true);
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
    if !released && !modifier && state & (1 << 30) == 0 {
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

impl Keys {
    pub(super) fn first_unavailable(&self) -> Option<i32> {
        (0..shortcuts::COUNT as i32).find(|&i| self.held.get() & (1 << i) == 0)
    }
}

fn import_prompt(settings: &Settings) -> String {
    let appearance = match settings.appearance {
        shortcuts::Appearance::System => "System",
        shortcuts::Appearance::Dark => "Dark",
        shortcuts::Appearance::Light => "Light",
    };
    let snap = if settings.snap {
        format!("Steps of {}", settings.increment)
    } else {
        "Off".into()
    };
    format!(
        "Replace the current settings and all {} shortcuts?\n\nAppearance: {appearance}\nSnap slider: {snap}\n\nYour TVs and sign-in choice will stay the same.",
        settings.hotkeys.len()
    )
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
        let settings = self.store.get();
        let editor = self.ui.global::<ShortcutEditor>();
        editor.set_defaults(settings.default_mods.into());
        editor.set_linked_count(settings.hotkeys.iter().filter(|h| h.linked).count() as i32);
        let mut held = 0;
        for (i, hotkey) in settings.hotkeys.iter().enumerate() {
            let mods = u32::from(hotkey.combo.mods) | MOD_NOREPEAT;
            if RegisterHotKey(self.hwnd, BASE + i as i32, mods, hotkey.combo.key) != 0 {
                held |= 1 << i;
            }
        }
        self.keys.held.set(held);
        self.ui.set_hotkeys(views(&settings.hotkeys, held));
    }

    pub(super) unsafe fn hotkey(&self, id: usize) {
        if self.capturing() {
            return;
        }
        if self.panel.borrow().help().is_some() {
            return self.open();
        }
        let index = id.wrapping_sub(BASE as usize);
        let Some(hotkey) = self.store.get().hotkeys.get(index).copied() else {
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

    pub(super) fn note(&self, text: &str, bad: bool) {
        self.ui.set_hotkey_note(text.into());
        self.ui.set_hotkey_note_bad(bad);
    }

    fn selected(&self) -> usize {
        (self.ui.get_hotkey().max(0) as usize).min(shortcuts::COUNT - 1)
    }

    pub(super) unsafe fn apply_settings(&self) {
        self.cancel_edit();
        self.keys.undo.borrow_mut().clear();
        self.ui.global::<ShortcutEditor>().set_can_undo(false);
        self.hold_keys();
        self.restyle();
    }

    pub(super) unsafe fn use_settings(&self, settings: Settings, note: &str) {
        self.cancel_edit();
        let result = self.store.change(settings);
        self.hold_keys();
        self.restyle();
        match result {
            Ok(store::Change::Saved) => self.note(note, false),
            Ok(store::Change::Recovered) => {
                self.keys.undo.borrow_mut().clear();
                self.ui.global::<ShortcutEditor>().set_can_undo(false);
                self.warn("Your saved settings are back. This change wasn’t kept.")
            }
            Err(why) => self.warn(&why),
        }
    }

    unsafe fn edit(&self, settings: Settings, note: &str) {
        let previous = self.store.get();
        if settings == previous {
            return self.cancel_edit();
        }
        {
            let mut history = self.keys.undo.borrow_mut();
            if history.len() == 32 {
                history.remove(0);
            }
            history.push((
                previous.hotkeys,
                previous.default_mods,
                self.ui.get_hotkey(),
            ));
        }
        self.ui.global::<ShortcutEditor>().set_can_undo(true);
        self.use_settings(settings, note);
    }

    unsafe fn undo(&self) {
        self.cancel_edit();
        let previous = self.keys.undo.borrow_mut().pop();
        if let Some((hotkeys, default_mods, index)) = previous {
            self.ui.set_hotkey(index);
            self.ui
                .global::<ShortcutEditor>()
                .set_can_undo(!self.keys.undo.borrow().is_empty());
            self.use_settings(
                Settings {
                    hotkeys,
                    default_mods,
                    ..self.store.get()
                },
                "Last edit undone.",
            );
        }
    }

    // The note is on the Hotkeys tab, so say it in a box anywhere else.
    unsafe fn warn(&self, why: &str) {
        self.note(why, true);
        if self.ui.get_tab() != HOTKEYS_TAB {
            error(why);
        }
    }

    unsafe fn change_amount(&self, amount: i32) {
        self.cancel_edit();
        let mut settings = self.store.get();
        let hotkey = &mut settings.hotkeys[self.selected()];
        let Some(amount) = u8::try_from(amount).ok().filter(|&v| hotkey.allows(v)) else {
            return;
        };
        if hotkey.amount != amount {
            hotkey.amount = amount;
            self.edit(settings, "");
        }
    }

    unsafe fn change_keys(&self, combo: Combo, linked: bool) {
        let mut settings = self.store.get();
        let index = self.selected();
        if let Some(other) = settings
            .hotkeys
            .iter()
            .position(|h| h.combo == combo)
            .filter(|&i| i != index)
        {
            self.cancel_edit();
            self.keys.conflict.set(Some(other));
            let key = settings.hotkeys[other];
            let label = if key.kind == Kind::Set {
                format!("{}%", key.amount)
            } else {
                key.describe()
            };
            self.ui.global::<ShortcutEditor>().set_conflict(
                format!(
                    "{} already controls {label}. Swap shortcuts?",
                    combo.label(&key_label(combo))
                )
                .into(),
            );
            return;
        }
        match shortcuts::assign(&mut settings.hotkeys, index, combo, linked) {
            Ok(()) => self.edit(settings, ""),
            Err(why) => self.note(&why, true),
        }
    }

    unsafe fn assign_combo(&self, combo: Combo) {
        let linked =
            combo.mods == self.store.get().default_mods && !shortcuts::standalone(combo.key);
        self.change_keys(combo, linked);
    }

    unsafe fn picked(&self, apply: bool) {
        let editor = self.ui.global::<ShortcutEditor>();
        if !editor.get_picker() {
            return;
        }
        let Some(&key) = shortcuts::picker_keys().get(editor.get_key_index() as usize) else {
            return;
        };
        let combo = Combo {
            mods: editor.get_key_mods() as u8,
            key,
        };
        if apply {
            self.assign_combo(combo);
        } else {
            editor.set_chosen(combo.label(&key_label(combo)).into());
            self.note("Media buttons and F13–F24 can work on their own.", false);
        }
    }

    unsafe fn capture(&self) {
        if self.capturing() {
            return self.stop_capture();
        }
        self.cancel_edit();
        // Our own hotkeys would not reach the window as key presses.
        self.release_keys();
        let hook = SetWindowsHookExW(WH_KEYBOARD, Some(caught), null_mut(), GetCurrentThreadId());
        if hook.is_null() {
            self.hold_keys();
            return self.note("Windows wouldn’t let LGKeys listen for keys.", true);
        }
        self.keys.hook.set(Some(hook));
        self.ui.set_capturing(true);
        self.note("Esc cancels", false);
        if SetTimer(self.hwnd, CAPTURE, 200, None) == 0 {
            self.stop_capture();
            self.note("Windows wouldn’t let LGKeys listen for keys.", true);
        }
    }

    fn capturing(&self) -> bool {
        self.keys.hook.get().is_some()
    }

    pub(super) unsafe fn cancel_edit(&self) {
        self.stop_capture();
        let editor = self.ui.global::<ShortcutEditor>();
        self.keys.conflict.set(None);
        editor.set_conflict("".into());
        editor.set_picker(false);
        self.note("", false);
    }

    pub(super) unsafe fn stop_capture(&self) {
        KillTimer(self.hwnd, CAPTURE);
        if let Some(hook) = self.keys.hook.take() {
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
        self.assign_combo(combo);
    }

    pub(super) unsafe fn dialog(&self, which: usize) {
        self.cancel_edit();
        let owner = self.panel_window().unwrap_or(null_mut());
        match which {
            EXPORT => {
                let Some(path) = ask_file(owner, true) else {
                    return;
                };
                match fs::write(path, shortcuts::to_json(&self.store.get())) {
                    Ok(()) => self.note("Settings exported", false),
                    Err(_) => self.note("Couldn’t save the file there.", true),
                }
            }
            IMPORT => {
                let Some(path) = ask_file(owner, false) else {
                    return;
                };
                match store::read_file(&path, &self.store.get()) {
                    Ok(settings) => {
                        let confirm = MessageBoxW(
                            owner,
                            wide(&import_prompt(&settings)).as_ptr(),
                            w!("Import settings"),
                            MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                        );
                        if confirm != IDOK {
                            return;
                        }
                        self.keys.undo.borrow_mut().clear();
                        self.ui.global::<ShortcutEditor>().set_can_undo(false);
                        self.use_settings(settings, "Settings imported");
                    }
                    Err(why) => self.note(&why, true),
                }
            }
            RESET => {
                let answer = MessageBoxW(
                    owner,
                    w!("Restore all 13 shortcuts and brightness values to their defaults?"),
                    w!("LGKeys"),
                    MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                );
                if answer == IDOK {
                    self.edit(
                        Settings {
                            hotkeys: shortcuts::defaults(),
                            default_mods: shortcuts::DEFAULT_MODS,
                            ..self.store.get()
                        },
                        "Shortcuts reset.",
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn connect_keys(&'static self) {
        let ui = &self.ui;
        unsafe {
            ui.on_select_hotkey(|index| {
                self.cancel_edit();
                self.ui.set_hotkey(index);
            });
            ui.on_change_amount(|amount| self.change_amount(amount));
            ui.on_reset_amount(|| {
                let normal = shortcuts::defaults()[self.selected()].amount;
                self.change_amount(normal.into());
            });
            ui.on_capture(|| self.capture());
            ui.on_reset_keys(|| {
                self.cancel_edit();
                self.assign_combo(self.store.get().reset_combo(self.selected()));
            });
            let ask = |which: usize| {
                move || {
                    PostMessageW(self.hwnd, DIALOG, which, 0);
                }
            };
            ui.on_export_file(ask(EXPORT));
            ui.on_import_file(ask(IMPORT));
            ui.on_reset_hotkeys(ask(RESET));
            let editor = ui.global::<ShortcutEditor>();
            editor.on_set_defaults(|mods| {
                self.cancel_edit();
                match self.store.get().with_modifiers(mods as u8) {
                    Ok(next) => self.edit(next, "Linked shortcuts updated."),
                    Err(why) => self.note(&why, true),
                }
            });
            editor.on_choose_input(|| {
                let open = self.ui.global::<ShortcutEditor>().get_picker();
                self.cancel_edit();
                if !open {
                    let settings = self.store.get();
                    prepare_picker(
                        &self.ui,
                        settings.hotkeys[self.selected()].combo,
                        settings.default_mods,
                    );
                    self.picked(false);
                }
            });
            editor.on_pick_key(|i| {
                let editor = self.ui.global::<ShortcutEditor>();
                if let Some(&key) = shortcuts::picker_keys().get(i as usize) {
                    editor.set_key_index(i);
                    editor.set_key_mods(if shortcuts::standalone(key) {
                        0
                    } else {
                        editor.get_defaults()
                    });
                    self.picked(false);
                }
            });
            editor.on_pick_mods(|mods| {
                self.ui.global::<ShortcutEditor>().set_key_mods(mods);
                self.picked(false);
            });
            editor.on_apply(|| self.picked(true));
            editor.on_cancel(|| self.cancel_edit());
            editor.on_swap(|| {
                if let Some(other) = self.keys.conflict.take() {
                    let mut next = self.store.get();
                    shortcuts::swap(&mut next.hotkeys, self.selected(), other);
                    self.edit(next, "Shortcuts swapped.");
                }
            });
            editor.on_link(|| {
                let settings = self.store.get();
                let key = settings.hotkeys[self.selected()].combo.key;
                self.change_keys(
                    Combo {
                        key,
                        mods: settings.default_mods,
                    },
                    true,
                );
            });
            editor.on_undo(|| self.undo());
            editor.on_test(|| {
                let index = self.selected();
                if self.keys.held.get() & (1 << index) != 0 && !self.offline() {
                    self.hotkey(BASE as usize + index);
                }
            });
        }
    }
}
