// The Slint window and a hidden Win32 window share one thread. The hidden window
// owns the hotkeys, the tray icon and messages from the TV worker.
use super::*;
use slint::{ComponentHandle, Image, ModelRc, PhysicalPosition, SharedPixelBuffer, VecModel};
use std::{
    cell::{Cell, RefCell},
    env,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc,
};
use windows_sys::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};

#[allow(clippy::all)]
mod ui {
    slint::include_modules!();
}
use ui::{AddStep, FoundTv, HotkeyView, Look, PanelWindow, TvOption};

mod adding;
mod display;
mod keys;
mod labels;
mod logo;
mod package;
#[cfg(test)]
mod screens;
mod settings;
mod store;
mod tray;

// packaging/installer.iss finds the running app by this class name.
const CLASS: PCWSTR = w!("LGKeys.BrightnessPanel");
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const TRAY: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const RESULT: u32 = WM_APP + 3;
// Posted by packaging/installer.iss. WM_CLOSE only hides the panel.
const QUIT: u32 = WM_APP + 5;
const COMMIT: usize = 1;
const FRONT: usize = 2;
const WATCH: usize = 3;
// These match ui/panel.slint.
const COMPACT: (i32, i32) = (448, 132);
const EXPANDED: (i32, i32) = (860, 526);

struct App {
    hwnd: HWND,
    ui: PanelWindow,
    icon: Cell<HICON>,
    taskbar_created: u32,
    has_icon: Cell<bool>,
    keys: keys::Keys,
    store: store::Store,
    panel: RefCell<Panel>,
    tx: mpsc::Sender<Request>,
    events: mpsc::Receiver<Event>,
    // Where the window was, and how far Settings pushed it up.
    position: Cell<Option<PhysicalPosition>>,
    offset: Cell<(i32, i32)>,
    tvs: tvs::Tvs,
    options: RefCell<Vec<tvs::Tv>>,
    display_scan: Cell<display::Scan>,
    adder: add::Adder<lan::Windows, direct::Unpaired>,
    adding: RefCell<adding::Search>,
    // From when the list of TVs was last shown.
    stamp: Cell<tvs::Stamp>,
}

// Never freed, so Slint is not torn down while the thread exits.
thread_local! { static APP: Cell<Option<&'static App>> = const { Cell::new(None) }; }

fn app() -> Option<&'static App> {
    APP.with(Cell::get)
}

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

fn picture(size: u32, pixels: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(pixels, size, size))
}

fn mark(size: u32, light: bool) -> Image {
    let colors = if light { logo::DARK } else { logo::LIGHT };
    picture(size, &logo::draw(size, colors))
}

unsafe fn browse(url: PCWSTR) {
    ShellExecuteW(null_mut(), w!("open"), url, null(), null(), SW_SHOWNORMAL);
}

unsafe fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    GetMonitorInfoW(monitor, &mut info);
    info.rcWork
}

fn tv_options(list: &[tvs::Tv], labels: &[String]) -> Vec<TvOption> {
    let names: Vec<_> = list
        .iter()
        .zip(labels)
        .map(|(tv, alias)| if alias.is_empty() { &tv.name } else { alias })
        .collect();
    list.iter()
        .zip(&names)
        .enumerate()
        .map(|(i, (tv, name))| {
            let duplicate = names
                .iter()
                .filter(|n| n.eq_ignore_ascii_case(name))
                .count()
                > 1;
            TvOption {
                name: if duplicate {
                    format!("{} · {}", i + 1, name).into()
                } else {
                    name.as_str().into()
                },
                available: tv.selectable(),
            }
        })
        .collect()
}

impl App {
    fn sync(&self) {
        let p = self.panel.borrow();
        let ui = &self.ui;
        ui.set_known(p.shown().is_some());
        ui.set_level(p.shown().unwrap_or(0).into());
        ui.set_connection(p.connection().into());
        ui.set_status(p.say().into());
        ui.set_failed(p.status.retry());
        ui.set_mismatch(p.status == Status::Mismatch);
        ui.set_offline(p.status == Status::Disconnected);
        self.pairing_status(&p);
    }

    unsafe fn update_tray(&self) {
        if !self.notify(NIM_MODIFY) {
            self.has_icon.set(self.notify(NIM_ADD));
        }
    }

    fn offline(&self) -> bool {
        self.panel.borrow().status == Status::Disconnected
    }

    unsafe fn send(&self, target: Option<u8>) {
        if self.offline() || (target.is_some() && self.panel.borrow().help().is_some()) {
            // Show why the shortcut did nothing.
            return self.open();
        }
        KillTimer(self.hwnd, COMMIT);
        let r = self.panel.borrow_mut().request(target);
        self.queue(r);
    }

    unsafe fn disconnect(&self) {
        KillTimer(self.hwnd, COMMIT);
        let r = self.panel.borrow_mut().disconnect();
        self.queue(r);
        self.update_tray();
    }

    unsafe fn reconnect(&self) {
        KillTimer(self.hwnd, COMMIT);
        let r = self.panel.borrow_mut().reconnect();
        self.queue(r);
        self.update_tray();
    }

    unsafe fn queue(&self, r: Request) {
        if self.tx.send(r).is_err() {
            self.panel
                .borrow_mut()
                .finish(r.revision, Err(Failure::Unavailable));
            self.update_tray();
        }
        self.sync();
    }

    unsafe fn refresh(&self) {
        let status = self.panel.borrow().status;
        if !matches!(
            status,
            Status::Applying | Status::Preview | Status::Verifying | Status::Disconnected
        ) {
            self.send(None);
        }
    }

    // Arrow keys and dragging send once they pause.
    unsafe fn nudge(&self, level: i32) {
        if self.offline() {
            return self.open();
        }
        self.panel.borrow_mut().preview(level.clamp(0, 100) as u8);
        self.sync();
        if SetTimer(self.hwnd, COMMIT, 140, None) == 0 {
            self.commit();
        }
    }

    unsafe fn commit(&self) {
        KillTimer(self.hwnd, COMMIT);
        let (status, level) = {
            let p = self.panel.borrow();
            (p.status, p.level())
        };
        if status == Status::Preview {
            self.send(level);
        }
    }

    unsafe fn retry(&self) {
        let (status, target) = {
            let p = self.panel.borrow();
            (p.status, p.requested)
        };
        if status.retry() {
            self.send(target);
        }
    }

    unsafe fn toggle_sign_in(&self) {
        if let Err(e) = settings::toggle_sign_in() {
            error(&e);
        }
        self.ui.set_at_sign_in(settings::at_sign_in());
    }

    unsafe fn restyle(&self) {
        let choices = self.store.get();
        self.ui.set_appearance(choices.appearance as i32);
        self.ui.set_snap(choices.snap);
        self.ui.set_increment(choices.increment.into());
        self.look(settings::light(choices.appearance));
    }

    unsafe fn show_tvs(&self) {
        self.stamp.set(self.tvs.stamp());
        let list = self.tvs.list().unwrap_or_default();
        let tv = self.tvs.active_in(&list);
        let current = list.iter().position(|other| Some(other) == tv);
        let known = |text: Option<String>| text.unwrap_or_else(|| "Unknown".into()).into();
        let previous = self.options.borrow();
        if previous.get(self.ui.get_tv() as usize).map(|t| &t.id) != tv.map(|t| &t.id) {
            self.ui.set_model("Unknown".into());
            self.ui.set_name("LG TV".into());
        }
        drop(previous);
        self.ui.set_tv_name(known(tv.map(|tv| tv.name.clone())));
        self.ui.set_paired_with(
            match tv {
                None => "",
                Some(tv) if tv.problem == Some(Failure::NotPaired) => "",
                Some(tv) if tv.own => "LGKeys",
                Some(_) => "LGTV Companion",
            }
            .into(),
        );
        self.ui
            .set_ip(known(tv.and_then(|tv| tv.ip).map(|ip| ip.to_string())));
        self.ui
            .set_mac(known(tv.and_then(|tv| tv.macs.first()).map(tvs::mac_text)));
        self.ui.set_tv(current.map_or(-1, |i| i as i32));
        self.options.replace(list);
        self.show_labels();
        self.refresh_display();
    }

    fn show_labels(&self) {
        let list = self.options.borrow();
        let labels: Vec<_> = list.iter().map(|tv| labels::load(&tv.macs)).collect();
        let current = self.ui.get_tv() as usize;
        let selected = labels.get(current);
        self.ui
            .set_can_label(list.get(current).is_some_and(|tv| !tv.macs.is_empty()));
        self.ui
            .set_alias(selected.map_or("", String::as_str).into());
        let options = tv_options(&list, &labels);
        self.ui.set_tvs(ModelRc::new(VecModel::from(options)));
    }

    fn label_tv(&self, alias: &str) {
        let index = self.ui.get_tv() as usize;
        let result = {
            let options = self.options.borrow();
            let Some(tv) = options.get(index) else { return };
            labels::save(&tv.macs, alias)
        };
        match result {
            Ok(()) => {
                self.show_labels();
                unsafe {
                    self.update_tray();
                }
            }
            Err(why) => error(why),
        }
    }

    unsafe fn choose_tv(&self, index: i32) {
        if self.tvs.select_from(&self.options.borrow(), index) {
            self.show_tvs();
            self.reconnect();
        }
    }

    fn look(&self, light: bool) {
        self.ui.global::<Look>().set_light(light);
        let size = (22. * self.ui.window().scale_factor()).round() as u32;
        self.ui.set_logo(mark(size.max(16), light));
    }

    fn panel_window(&self) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = self.ui.window().window_handle();
        let raw = handle.window_handle().ok()?.as_raw();
        match raw {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    // The bottom right corner of the screen the pointer is on.
    unsafe fn corner(&self) -> PhysicalPosition {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dpi, mut unused) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
        let px = |v: i32| v * dpi as i32 / 96;
        let area = work_area(monitor);
        let (width, height) = if self.ui.get_section() > 0 {
            EXPANDED
        } else {
            COMPACT
        };
        PhysicalPosition::new(
            (area.right - px(width + 12)).max(area.left),
            (area.bottom - px(height + 12)).max(area.top),
        )
    }

    // Expand from the tray corner. Keep both views inside the work area,
    // including when the user drags the expanded window before closing it.
    unsafe fn resized(&self, settings: bool) {
        let window = self.ui.window();
        let position = window.position();
        let Some(hwnd) = self.panel_window() else {
            return;
        };
        let area = work_area(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
        let px = |n: i32| (n as f32 * window.scale_factor()).ceil() as i32;
        let ((width, height), (dx, dy)) = if settings {
            (
                EXPANDED,
                (px(COMPACT.0 - EXPANDED.0), px(COMPACT.1 - EXPANDED.1)),
            )
        } else {
            (COMPACT, self.offset.take())
        };
        let x = (position.x + dx).min(area.right - px(width)).max(area.left);
        let y = (position.y + dy)
            .min(area.bottom - px(height))
            .max(area.top);
        if settings {
            self.offset.set((position.x - x, position.y - y));
        }
        if x != position.x || y != position.y {
            window.set_position(PhysicalPosition::new(x, y));
        }
    }

    unsafe fn open(&self) {
        if self.store.recover() {
            self.apply_settings();
            self.note("Your saved settings are back", false);
        }
        let window = self.ui.window();
        if !window.is_visible() {
            self.ui.set_at_sign_in(settings::at_sign_in());
            self.show_tvs();
            window.set_position(self.position.get().unwrap_or_else(|| self.corner()));
            if let Err(e) = self.ui.show() {
                return error(&format!("Could not open the LGKeys window: {e}"));
            }
        }
        window.set_minimized(false);
        // Slint creates the native window a moment later.
        SetTimer(self.hwnd, FRONT, 15, None);
        SetTimer(self.hwnd, WATCH, 2000, None);
        // Keep a change that did not work, for Retry. Read again after anything else.
        let keep = {
            let p = self.panel.borrow();
            p.status.retry() && p.requested.is_some() && p.help().is_none()
        };
        if !keep {
            self.refresh();
        }
    }

    // Only while the window can be seen. Nothing is read from the tray.
    unsafe fn watch(&self) {
        let window = self.ui.window();
        if !window.is_visible() {
            KillTimer(self.hwnd, WATCH);
        } else if !window.is_minimized() {
            let next = self.panel.borrow_mut().watch();
            if let Some(r) = next {
                let _ = self.tx.send(r);
            }
        }
    }

    unsafe fn bring_to_front(&self) {
        let Some(hwnd) = self.panel_window() else {
            return;
        };
        KillTimer(self.hwnd, FRONT);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&DWMWCP_ROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        self.look(self.ui.global::<Look>().get_light());
        SetForegroundWindow(hwnd);
    }

    unsafe fn hide(&self) {
        self.cancel_edit();
        self.cancel_adding();
        if !self.has_icon.get() {
            DestroyWindow(self.hwnd);
        } else if self.ui.window().is_visible() {
            self.position.set(Some(self.ui.window().position()));
            let _ = self.ui.hide();
        }
    }

    unsafe fn message(&self, msg: u32, wp: usize, lp: isize) -> isize {
        let h = self.hwnd;
        match msg {
            WM_HOTKEY => self.hotkey(wp),
            keys::CAUGHT => self.key_caught(wp, lp),
            keys::DIALOG => self.dialog(wp),
            WM_TIMER if wp == keys::CAPTURE => self.watch_capture(),
            WM_TIMER if wp == COMMIT => self.commit(),
            WM_TIMER if wp == FRONT => self.bring_to_front(),
            WM_TIMER if wp == WATCH => self.watch(),
            RESULT => {
                while let Ok(event) = self.events.try_recv() {
                    match event {
                        Event::Model(label) if label.is_empty() => {
                            self.ui.set_name("LG TV".into());
                            self.ui.set_model("Unknown".into());
                        }
                        Event::Model(label) => {
                            self.ui
                                .set_name(format!("LG {}", short_model(&label)).into());
                            self.ui.set_model(label.into());
                        }
                        Event::Adding(job, state) => self.progress(job, state),
                        Event::Checking(id) => {
                            let mut p = self.panel.borrow_mut();
                            if id == p.revision {
                                p.status = Status::Verifying;
                            }
                        }
                        Event::Done(id, result) => {
                            let updated = {
                                let mut p = self.panel.borrow_mut();
                                let before = (p.status, p.shown());
                                p.finish(id, result) && before != (p.status, p.shown())
                            };
                            if updated {
                                // The worker may have found the TV at a new address.
                                if self.tvs.stamp() != self.stamp.get()
                                    || self.panel.borrow().status
                                        == Status::Failed(Failure::PairAgain)
                                {
                                    self.show_tvs();
                                }
                                self.sync();
                                self.update_tray();
                                if self.panel.borrow().status == Status::Preview {
                                    self.pause_then_commit();
                                }
                            }
                        }
                    }
                }
            }
            SHOW => self.open(),
            QUIT => {
                DestroyWindow(h);
            }
            TRAY => match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => self.open(),
                WM_RBUTTONUP | WM_CONTEXTMENU => self.menu(),
                _ => {}
            },
            x if x == self.taskbar_created && x != 0 => {
                self.has_icon
                    .set(self.notify(NIM_ADD) || self.notify(NIM_MODIFY));
                if !self.has_icon.get() {
                    self.open();
                }
            }
            WM_SETTINGCHANGE => {
                let old = self.icon.replace(tray::icon());
                self.update_tray();
                DestroyIcon(old);
                self.restyle();
            }
            WM_DISPLAYCHANGE | WM_DEVICECHANGE
                if (msg == WM_DISPLAYCHANGE || wp == DBT_DEVNODES_CHANGED as usize)
                    && self.ui.window().is_visible() =>
            {
                self.refresh_display();
            }
            WM_CLOSE => self.hide(),
            WM_DESTROY => {
                self.adder.cancel();
                self.notify(NIM_DELETE);
                self.release_keys();
                DestroyIcon(self.icon.get());
                let _ = slint::quit_event_loop();
            }
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        0
    }

    fn connect(&'static self) {
        self.connect_keys();
        self.connect_adding();
        let ui = &self.ui;
        unsafe {
            ui.on_commit(|| self.commit());
            ui.on_nudge(|level| self.nudge(level));
            ui.on_cancel_edit(|| self.cancel_edit());
            ui.on_label_tv(|alias| self.label_tv(&alias));
            ui.on_retry(|| self.retry());
            ui.on_disconnect(|| self.disconnect());
            ui.on_reconnect(|| self.reconnect());
            ui.on_resized(|settings| self.resized(settings));
            ui.on_toggle_sign_in(|| self.toggle_sign_in());
            ui.on_choose_appearance(|choice| {
                let mut choices = self.store.get();
                choices.appearance = match choice {
                    1 => shortcuts::Appearance::Light,
                    2 => shortcuts::Appearance::Dark,
                    _ => shortcuts::Appearance::System,
                };
                self.use_settings(choices, "");
            });
            ui.on_toggle_snap(|| {
                let mut choices = self.store.get();
                choices.snap = !choices.snap;
                self.use_settings(choices, "");
            });
            ui.on_change_increment(|step| {
                let mut choices = self.store.get();
                if (1..=100).contains(&step) && step != i32::from(choices.increment) {
                    choices.increment = step as u8;
                    self.use_settings(choices, "");
                }
            });
            ui.on_open_companion_page(|| {
                browse(w!("https://github.com/JPersson77/LGTVCompanion"));
            });
            ui.on_choose_tv(|i| self.choose_tv(i));
            ui.on_feedback(|| {
                browse(w!("https://github.com/Mitsukiyukiii/LGKeys/issues"));
            });
            ui.on_close_panel(|| self.hide());
            ui.on_exit(|| {
                DestroyWindow(self.hwnd);
            });
            ui.window().on_close_requested(|| {
                self.hide();
                slint::CloseRequestResponse::KeepWindowShown
            });
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match app() {
        Some(a) if a.hwnd == hwnd => a.message(msg, wp, lp),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn run() -> Result<(), String> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let previous = FindWindowW(CLASS, null());
        if !previous.is_null() {
            let mut process = 0;
            GetWindowThreadProcessId(previous, &mut process);
            AllowSetForegroundWindow(process);
            PostMessageW(previous, SHOW, 0, 0);
            return Ok(());
        }
        let folder = folders::local().ok_or("Windows’ app data folder is unavailable.")?;
        let tvs = tvs::Tvs::new(
            crate::store::Store::new(folder.join("LGKeys").join("TVs.json")),
            companion::Companion::standard(),
            settings::tv(),
            settings::set_tv,
        );
        let icon = tray::icon();
        if icon.is_null() {
            return Err("Could not create the LGKeys tray icon.".into());
        }
        let module = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: module,
            lpszClassName: CLASS,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0 {
            return Err("Could not register LGKeys with Windows.".into());
        }
        // Not message-only: it has to hear about taskbar restarts and theme changes.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("LGKeys background"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if hwnd.is_null() {
            return Err("Could not start LGKeys.".into());
        }
        let ui = PanelWindow::new().map_err(|e| format!("Could not create the window: {e}"))?;
        ui.set_app_icon(picture(64, &logo::tile(64)));
        ui.set_name("LG TV".into());
        ui.set_model("Unknown".into());
        ui.set_version(env!("CARGO_PKG_VERSION").into());
        ui.set_tv(-1);
        ui.set_hotkey(11);

        let (tx, rx) = mpsc::channel();
        let address = hwnd as usize;
        let (out, events) = mpsc::channel();
        let post = move |event: Event| {
            if out.send(event).is_ok() {
                PostMessageW(address as HWND, RESULT, 0, 0);
            }
        };
        let adder = add::Adder::with(tvs.clone(), lan::Windows, direct::Unpaired, post.clone());
        let shared = tvs.clone();
        thread::spawn(move || {
            let tv = backend::Backend::new(direct::Dialer::new(shared));
            worker(tv, rx, post);
        });
        let (store, problem) = store::Store::open();
        let a: &'static App = Box::leak(Box::new(App {
            hwnd,
            ui,
            icon: Cell::new(icon),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            has_icon: Cell::new(false),
            keys: keys::Keys::default(),
            store,
            panel: RefCell::new(Panel::new()),
            tx,
            events,
            position: Cell::new(None),
            offset: Cell::new((0, 0)),
            tvs,
            options: RefCell::default(),
            display_scan: Cell::default(),
            adder,
            adding: RefCell::default(),
            stamp: Cell::default(),
        }));
        APP.with(|slot| slot.set(Some(a)));
        a.connect();
        a.apply_settings();
        a.sync();
        a.has_icon.set(a.notify(NIM_ADD));
        let quiet = env::args_os().any(|arg| arg == "--tray") || package::started_at_sign_in();
        let unavailable = a.keys.first_unavailable();
        if let Some(index) = unavailable {
            a.ui.set_section(1);
            a.ui.set_tab(keys::HOTKEYS_TAB);
            a.ui.set_hotkey(index);
        }
        if let Some(why) = &problem {
            a.ui.set_section(1);
            a.ui.set_tab(keys::HOTKEYS_TAB);
            a.note(why, true);
        }
        if !quiet || !a.has_icon.get() || unavailable.is_some() || problem.is_some() {
            a.open();
        }
        slint::run_event_loop_until_quit().map_err(|e| format!("The LGKeys window stopped: {e}"))
    }
}
