//! Draws each state of the window to target/screens, so a change can be looked at
//! without a TV.
use super::*;
use slint::{
    platform::{
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        Platform, PointerEventButton, WindowAdapter, WindowEvent,
    },
    LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel,
};
use std::{fs, rc::Rc};

struct Offscreen(Rc<MinimalSoftwareWindow>);
impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn click(window: &MinimalSoftwareWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        window.dispatch_event_with_result(event).unwrap();
    }
}

fn press_key(window: &MinimalSoftwareWindow, key: &str) {
    for event in [
        WindowEvent::KeyPressed { text: key.into() },
        WindowEvent::KeyReleased { text: key.into() },
    ] {
        window.dispatch_event_with_result(event).unwrap();
    }
}

fn check_snap(ui: &PanelWindow, window: &MinimalSoftwareWindow) {
    let weak = ui.as_weak();
    ui.on_toggle_snap(move || {
        let ui = weak.unwrap();
        ui.set_snap(!ui.get_snap());
    });
    let weak = ui.as_weak();
    ui.on_change_increment(move |n| weak.unwrap().set_increment(n));
    let level = Rc::new(Cell::new(None));
    let result = level.clone();
    ui.on_nudge(move |n| result.set(Some(n)));
    // The same position moves freely or to the chosen step.
    for (step, at, expected) in [
        (10, 66., 70),
        (7, 66., 63),
        (7, 98.5, 98),
        (7, 99.5, 100),
        (30, 94., 90),
        (30, 96., 100),
        (100, 30., 0),
        (1, 66., 66),
    ] {
        ui.set_increment(step);
        let start = 194.;
        let x = start + (824. - start) * at / 100.;
        click(window, x, 97.);
        assert_eq!(level.take(), Some(expected), "step {step}, position {at}");
    }
    ui.set_increment(7);
    click(window, 390., 340.);
    assert!(!ui.get_snap());
    click(window, 194. + (824. - 194.) * 0.66, 97.);
    assert_eq!(level.take(), Some(66));
    click(window, 390., 340.);
    assert!(ui.get_snap());
    assert_eq!(ui.get_increment(), 7);
    let press = |key: &str| press_key(window, key);
    for (x, y) in [(85., 340.), (430., 288.), (570., 97.), (380., 294.)] {
        click(window, 330., 340.);
        press("3");
        assert_eq!(ui.get_increment(), 3);
        click(window, x, y);
        press("5");
        assert_eq!(
            ui.get_increment(),
            3,
            "increment still focused after {x}, {y}"
        );
    }
    click(window, 330., 340.);
    press("4");
    press("\n");
    press("5");
    assert_eq!(ui.get_increment(), 4, "Enter should finish editing");
    click(window, 330., 340.);
    for key in ["2", "5", "0"] {
        press(key);
    }
    // 25 is accepted. Typing an extra zero must not set a step of 250.
    assert_eq!(ui.get_increment(), 25);
}

fn check_tv_controls(ui: &PanelWindow, window: &MinimalSoftwareWindow) {
    ui.set_display("HDMI 3".into());
    // Alias changes go only to the local label callback. No TV or registry writes.
    let weak = ui.as_weak();
    ui.on_label_tv(move |name| weak.unwrap().set_alias(name));
    click(window, 250., 294.);
    press_key(window, "D");
    click(window, 430., 294.);
    assert_eq!(ui.get_alias().as_str(), "D");
    click(window, 250., 294.);
    press_key(window, "Z");
    press_key(
        window,
        &slint::SharedString::from(slint::platform::Key::Escape),
    );
    assert_eq!(ui.get_alias().as_str(), "D");
    assert_eq!(ui.get_header_state().as_str(), "HDMI 3");
    assert_eq!(ui.get_alias().as_str(), "D");

    let chosen = Rc::new(Cell::new(None));
    let result = chosen.clone();
    ui.on_choose_tv(move |i| result.set(Some(i)));
    // Switch TV, then the current row, another row and a disabled row.
    for (y, expected) in [(284., Some(0)), (316., Some(1)), (348., None)] {
        click(window, 320., 248.);
        click(window, 320., y);
        assert_eq!(chosen.take(), expected);
    }
    click(window, 440., 470.); // Dismiss the popup.
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    ui.on_search_tvs(move || count.set(count.get() + 1));
    click(window, 480., 386.);
    assert_eq!(calls.get(), 1);

    // Leave Add TV through a tab or the Settings toggle.
    let cancellations = Rc::new(Cell::new(0));
    let count = cancellations.clone();
    ui.on_cancel_adding(move || count.set(count.get() + 1));
    for (i, (x, y)) in [(40., 158.), (260., 158.), (796., 22.)]
        .into_iter()
        .enumerate()
    {
        ui.set_section(1);
        ui.set_tab(1);
        ui.set_add_step(AddStep::Searching);
        click(window, x, y);
        assert_eq!(cancellations.get(), i + 1);
    }
}

// A 24-bit bitmap, bottom row first.
fn bitmap(pixels: &[Rgb8Pixel], width: usize, height: usize) -> Vec<u8> {
    let stride = (width * 3).next_multiple_of(4);
    let mut out = b"BM".to_vec();
    for v in [54 + stride * height, 0, 54, 40, width, height] {
        out.extend((v as u32).to_le_bytes());
    }
    out.extend([1, 0, 24, 0]);
    out.resize(54, 0);
    for row in pixels.chunks_exact(width).rev() {
        let start = out.len();
        out.extend(row.iter().flat_map(|p| [p.b, p.g, p.r]));
        out.resize(start + stride, 0);
    }
    out
}

#[test]
fn toggling_settings_keeps_the_same_top_right_corner() {
    let area = RECT {
        left: -2560,
        top: -240,
        right: 0,
        bottom: 1160,
    };
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let compact = panel_position(area, scale, false, None);
        let expanded = panel_position(area, scale, true, Some(compact));
        assert_eq!(expanded, panel_position(area, scale, true, None));
        assert_eq!(panel_position(area, scale, false, Some(expanded)), compact);
        // Drag the expanded window, then collapse and reopen at its new corner.
        let dragged = PhysicalPosition::new(-2000, -120);
        let closed = panel_position(area, scale, false, Some(dragged));
        assert_eq!(closed.y, dragged.y);
        assert_eq!(closed.x - dragged.x, (412. * scale).round() as i32);
        assert_eq!(panel_position(area, scale, true, Some(closed)), dragged);
    }
}

#[test]
fn opening_near_an_edge_fits_once_without_jumping_back() {
    let area = RECT {
        left: 0,
        top: 40,
        right: 1920,
        bottom: 1080,
    };
    assert_eq!(
        panel_position(area, 1., false, None),
        PhysicalPosition::new(1460, 52)
    );
    let start = PhysicalPosition::new(10, 900);
    let open = panel_position(area, 1., true, Some(start));
    assert_eq!(open, PhysicalPosition::new(0, 554));
    let close = panel_position(area, 1., false, Some(open));
    assert_eq!(close, PhysicalPosition::new(412, 554));
    assert_eq!(panel_position(area, 1., true, Some(close)), open);
}

fn draw_all() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen(window.clone()))).unwrap();
    let ui = PanelWindow::new().unwrap();
    let mut custom = shortcuts::defaults();
    custom[3].amount = 35;
    for (slot, key, mods) in [(4, 0x53, 7), (11, 0x7d, 0), (12, 0x7e, 0)] {
        custom[slot].linked = false;
        custom[slot].combo = shortcuts::Combo { mods, key };
    }
    ui.set_name("LG G5".into());
    ui.set_model("OLED55G5WUA.DUSQDJR".into());
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    // Made-up addresses: these pictures are public.
    ui.set_tv_name("Living room".into());
    ui.set_ip("192.168.1.50".into());
    ui.set_mac("02:00:00:12:34:56".into());
    ui.set_tvs(ModelRc::new(VecModel::from(
        [
            ("Bedroom LG G5", true),
            ("Living Room LG 7SB", true),
            ("Garage", false),
        ]
        .map(|(name, available)| TvOption {
            name: name.into(),
            available,
        })
        .to_vec(),
    )));
    ui.set_tv(0);
    ui.set_at_sign_in(true);
    ui.show().unwrap();
    let scale = 1.5;
    window
        .dispatch_event_with_result(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        })
        .unwrap();
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/screens");
    fs::create_dir_all(&folder).unwrap();
    ui.set_can_add(true);
    ui.set_adding("Bedroom".into());
    ui.set_found(ModelRc::new(VecModel::from(
        [
            ("Living room", "192.168.1.50", "Added"),
            ("Bedroom", "192.168.1.51", ""),
            ("Office", "192.168.1.52", "Via Companion"),
        ]
        .map(|(name, ip, status)| FoundTv {
            name: name.into(),
            ip: ip.into(),
            status: status.into(),
        })
        .to_vec(),
    )));
    for (name, light, state, section, tab) in [
        ("simple-dark", false, Status::Ready, 0, 0),
        ("connecting", false, Status::Reading, 0, 0),
        ("simple-light", true, Status::Ready, 0, 0),
        ("free-slider", false, Status::Ready, 0, 0),
        ("maximum", false, Status::Ready, 0, 0),
        ("first-tv", false, Status::Failed(Failure::NotPaired), 0, 0),
        (
            "repair-own",
            false,
            Status::Failed(Failure::PairAgain),
            1,
            1,
        ),
        (
            "repair-companion",
            true,
            Status::Failed(Failure::PairAgain),
            1,
            1,
        ),
        (
            "not-responding",
            false,
            Status::Failed(Failure::Timeout),
            0,
            0,
        ),
        ("disconnected", false, Status::Disconnected, 1, 1),
        ("settings-dark", false, Status::Ready, 1, 0),
        ("snap", false, Status::Ready, 1, 0),
        ("settings-light", true, Status::Ready, 1, 0),
        ("settings-tv", false, Status::Ready, 1, 1),
        ("hotkeys-dark", false, Status::Ready, 1, 2),
        ("hotkeys-light", true, Status::Ready, 1, 2),
        ("hotkeys-custom", false, Status::Ready, 1, 2),
        ("add-searching", false, Status::Ready, 1, 1),
        ("add-found", false, Status::Ready, 1, 1),
        ("add-none", false, Status::Ready, 1, 1),
        ("add-connecting", false, Status::Ready, 1, 1),
        ("add-accept", false, Status::Ready, 1, 1),
        ("add-declined", false, Status::Ready, 1, 1),
        ("add-no-answer", true, Status::Ready, 1, 1),
        ("add-bad-address", false, Status::Ready, 1, 1),
        ("add-timed-out", false, Status::Ready, 1, 1),
        ("add-refused", false, Status::Ready, 1, 1),
        ("add-not-saved", false, Status::Ready, 1, 1),
        ("add-check-saved", false, Status::Ready, 1, 1),
        ("horizon", false, Status::Ready, 1, 0),
        ("network-only", true, Status::Ready, 1, 1),
        ("mismatch", false, Status::Mismatch, 0, 0),
        ("picker", false, Status::Ready, 1, 2),
        ("conflict", true, Status::Ready, 1, 2),
    ] {
        let mut p = Panel::new();
        let first = p.request(None);
        if matches!(state, Status::Failed(e) if e.setup()) {
            ui.set_name("LG TV".into());
        } else {
            ui.set_name("LG G5".into());
            let level = if matches!(name, "maximum" | "not-responding") {
                100
            } else {
                40
            };
            if name != "connecting" {
                p.finish(first.revision, Ok(level));
            }
        }
        p.status = state;
        if state == Status::Mismatch {
            p.requested = Some(80);
        }
        ui.set_mismatch(state == Status::Mismatch);
        ui.set_horizon(name == "horizon");
        ui.set_network(name == "network-only");
        ui.set_tv(if name == "network-only" { 1 } else { 0 });
        ui.set_can_label(name != "first-tv");
        ui.set_alias(
            if name == "network-only" {
                "Living Room LG 7SB"
            } else {
                "Bedroom LG G5"
            }
            .into(),
        );
        ui.set_display(if name == "network-only" { "" } else { "HDMI 3" }.into());
        let editor = ui.global::<ui::ShortcutEditor>();
        editor.set_picker(false);
        editor.set_conflict("".into());
        if name == "picker" {
            keys::prepare_picker(&ui, custom[11].combo, 3);
        }
        if name == "conflict" {
            editor.set_conflict("Ctrl + Alt + 1 already controls 10%. Swap shortcuts?".into());
        }
        ui.set_setup(p.help().is_some());
        ui.set_snap(!matches!(name, "free-slider" | "settings-light"));
        ui.set_increment(if name == "snap" { 7 } else { 10 });
        ui.set_first_tv(name == "first-tv");
        ui.set_paired_with(
            if matches!(name, "repair-companion" | "network-only") {
                "LGTV Companion"
            } else {
                "LGKeys"
            }
            .into(),
        );
        ui.set_can_repair(name == "repair-own");
        ui.set_pairing_note(
            match name {
                "repair-own" => "Pairing lost",
                "repair-companion" => "Check this TV in LGTV Companion",
                _ => "",
            }
            .into(),
        );
        let changed = matches!(name, "hotkeys-custom" | "picker");
        let hotkeys = if changed {
            custom
        } else {
            shortcuts::defaults()
        };
        editor.set_linked_count(if changed { 10 } else { 13 });
        ui.set_hotkeys(keys::views(
            &hotkeys,
            if name == "hotkeys-light" {
                !(1 << 7)
            } else {
                u32::MAX
            },
        ));
        ui.set_hotkey(if name == "hotkeys-custom" {
            4
        } else if name == "hotkeys-light" {
            7
        } else {
            11
        });
        ui.set_known(p.shown().is_some());
        ui.set_level(p.shown().unwrap_or(0).into());
        ui.set_connection(p.connection().into());
        ui.set_status(p.say().into());
        ui.set_failed(p.status.retry());
        ui.set_offline(state == Status::Disconnected);
        if matches!(
            name,
            "connecting" | "disconnected" | "mismatch" | "network-only"
        ) {
            assert_eq!(ui.get_header_state().as_str(), p.connection());
        }
        ui.set_appearance(if light { 1 } else { 2 });
        ui.set_section(section);
        ui.set_add_step(match name {
            "add-searching" => AddStep::Searching,
            "add-found" => AddStep::Found,
            "add-none" => AddStep::None,
            "add-connecting" => AddStep::Connecting,
            "add-accept" => AddStep::Accept,
            "add-declined" => AddStep::Declined,
            "add-no-answer" => AddStep::NoAnswer,
            "add-bad-address" => AddStep::BadAddress,
            "add-timed-out" => AddStep::TimedOut,
            "add-refused" => AddStep::Refused,
            "add-not-saved" => AddStep::NotSaved,
            "add-check-saved" => AddStep::CheckSaved,
            _ => AddStep::Closed,
        });
        ui.set_tab(tab);
        ui.global::<Look>().set_light(light);
        ui.set_logo(mark((22. * scale) as u32, light));
        let (width, height) = if section > 0 { EXPANDED } else { COMPACT };
        let size = PhysicalSize::new(
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
        );
        window.set_size(size);
        window.request_redraw();
        let (width, height) = (size.width as usize, size.height as usize);
        let mut pixels = vec![Rgb8Pixel::default(); width * height];
        assert!(window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width);
        }));
        // A blank picture means the window or its fonts did not load.
        let first = pixels[width * 20 + 4];
        // The flat layout leaves most of the window empty. Check each region
        // separately so a title alone can't make an empty panel pass.
        let has_content = |start: usize, end: usize| {
            pixels[width * start..width * end]
                .chunks_exact(width)
                .filter(|line| line[20..width - 20].iter().filter(|&&p| p != first).count() > 14)
                .count()
                >= 6
        };
        assert!(has_content(5, 62), "{name} has no title");
        assert!(has_content(68, 190), "{name} has no brightness controls");
        if section == 1 {
            assert!(has_content(286, height - 4), "{name} has no settings");
        }
        fs::write(
            folder.join(format!("{name}.bmp")),
            bitmap(&pixels, width, height),
        )
        .unwrap();
        if name == "settings-dark" {
            let clicked = Rc::new(Cell::new(false));
            let result = clicked.clone();
            ui.on_feedback(move || result.set(true));
            click(&window, 610., 425.);
            assert!(clicked.get(), "Feedback should open the issue list");
        } else if name == "first-tv" {
            let started = Rc::new(Cell::new(false));
            let result = started.clone();
            ui.on_search_tvs(move || result.set(true));
            click(&window, 165., 79.);
            assert!(started.get());
            assert_eq!((ui.get_section(), ui.get_tab()), (1, 1));
        } else if name == "settings-tv" {
            check_tv_controls(&ui, &window);
        } else if name == "hotkeys-dark" {
            let selected = Rc::new(Cell::new(-1));
            let result = selected.clone();
            ui.on_select_hotkey(move |id| result.set(id));
            for i in 0..13 {
                click(&window, 55. + 62.3 * i as f32, 270.);
                assert_eq!(selected.take(), i);
            }
            let picker = Rc::new(Cell::new(false));
            let result = picker.clone();
            editor.on_choose_input(move || result.set(true));
            click(&window, 775., 336.);
            assert!(picker.get());
        } else if name == "snap" {
            check_snap(&ui, &window);
        }
    }
}

#[test]
fn every_state_of_the_window_draws() {
    // Debug builds need more stack than a test thread gets.
    thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(draw_all)
        .unwrap()
        .join()
        .unwrap();
}
