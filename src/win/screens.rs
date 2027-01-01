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
        let start = 28. + (824. - 60.) / 22.;
        let x = start + (880. - 2. * start) * at / 100.;
        click(window, x, 216.);
        assert_eq!(level.take(), Some(expected), "step {step}, position {at}");
    }
    ui.set_increment(7);
    click(window, 398., 563.);
    assert!(!ui.get_snap());
    click(window, 561., 216.);
    assert_eq!(level.take(), Some(66));
    click(window, 398., 563.);
    assert!(ui.get_snap());
    assert_eq!(ui.get_increment(), 7);
    let press = |key: &str| {
        for event in [
            WindowEvent::KeyPressed { text: key.into() },
            WindowEvent::KeyReleased { text: key.into() },
        ] {
            window.dispatch_event_with_result(event).unwrap();
        }
    };
    for (x, y) in [(85., 563.), (440., 475.), (570., 216.), (380., 518.)] {
        click(window, 340., 563.);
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
    click(window, 340., 563.);
    press("4");
    press("\n");
    press("5");
    assert_eq!(ui.get_increment(), 4, "Enter should finish editing");
    click(window, 340., 563.);
    for key in ["2", "5", "0"] {
        press(key);
    }
    // 25 is accepted. Typing an extra zero must not set a step of 250.
    assert_eq!(ui.get_increment(), 25);
}

fn check_tv_controls(ui: &PanelWindow, window: &MinimalSoftwareWindow) {
    let chosen = Rc::new(Cell::new(None));
    let result = chosen.clone();
    ui.on_choose_tv(move |i| result.set(Some(i)));
    // Switch TV, then the current row, another row and a disabled row.
    for (y, expected) in [(506., Some(0)), (538., Some(1)), (570., None)] {
        click(window, 715., 471.);
        click(window, 715., y);
        assert_eq!(chosen.take(), expected);
    }
    click(window, 440., 470.); // Dismiss the popup.
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    ui.on_search_tvs(move || count.set(count.get() + 1));
    click(window, 675., 563.);
    assert_eq!(calls.get(), 1);

    // Leave Add TV through a tab, Advanced or the Settings toggle.
    let cancellations = Rc::new(Cell::new(0));
    let count = cancellations.clone();
    ui.on_cancel_adding(move || count.set(count.get() + 1));
    for (i, (x, y)) in [(40., 385.), (790., 165.), (675., 165.)]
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

fn draw_all() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Offscreen(window.clone()))).unwrap();
    let ui = PanelWindow::new().unwrap();
    let mut custom = shortcuts::defaults();
    custom[3].amount = 35;
    for (slot, key, mods) in [(4, 0x53, 7), (11, 0x7d, 0), (12, 0x7e, 0)] {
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
        [("Living room", true), ("Bedroom", true), ("Garage", false)]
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
        ("advanced-dark", false, Status::Ready, 2, 0),
        ("advanced-light", true, Status::Ready, 2, 0),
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
            p.finish(first.revision, Ok(level));
        }
        p.status = state;
        ui.set_setup(p.help().is_some());
        ui.set_snap(!matches!(name, "free-slider" | "settings-light"));
        ui.set_increment(if name == "snap" { 7 } else { 10 });
        ui.set_first_tv(name == "first-tv");
        ui.set_paired_with(
            if name == "repair-companion" {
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
        let changed = name == "hotkeys-custom";
        let hotkeys = if changed {
            custom
        } else {
            shortcuts::defaults()
        };
        ui.set_hotkeys(keys::views(&hotkeys, !(1 << 7)));
        ui.set_hotkey(if changed { 4 } else { 7 });
        ui.set_known(p.shown().is_some());
        ui.set_level(p.shown().unwrap_or(0).into());
        ui.set_connection(p.connection().into());
        ui.set_status(p.say().into());
        ui.set_failed(p.status.retry());
        ui.set_offline(state == Status::Disconnected);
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
        let drawn = pixels.iter().filter(|&&p| p != first).count();
        assert!(drawn > width * height / 20, "{name} looks blank");
        fs::write(
            folder.join(format!("{name}.bmp")),
            bitmap(&pixels, width, height),
        )
        .unwrap();
        if name == "first-tv" {
            let started = Rc::new(Cell::new(false));
            let result = started.clone();
            ui.on_search_tvs(move || result.set(true));
            click(&window, 210., 127.);
            assert!(started.get());
            assert_eq!((ui.get_section(), ui.get_tab()), (1, 1));
        } else if name == "settings-tv" {
            check_tv_controls(&ui, &window);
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
