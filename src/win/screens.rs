//! Draws each state of the window to target/screens, so a change can be looked at
//! without a TV.
use super::*;
use slint::{
    platform::{
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        Platform, WindowAdapter, WindowEvent,
    },
    PhysicalSize, PlatformError, Rgb8Pixel,
};
use std::{fs, path::PathBuf, rc::Rc};

struct Offscreen(Rc<MinimalSoftwareWindow>);
impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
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
    ui.set_free(ModelRc::new(VecModel::from(
        (0..11).map(|i| i != 7).collect::<Vec<_>>(),
    )));
    ui.set_name("LG G5".into());
    ui.set_model("OLED55G5WUA".into());
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_last_checked("1:58 PM".into());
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
    for (name, light, state, section, tab) in [
        ("simple-dark", false, Status::Ready, 0, 0),
        ("simple-light", true, Status::Ready, 0, 0),
        (
            "not-responding",
            false,
            Status::Failed(Failure::Timeout),
            0,
            0,
        ),
        (
            "not-installed",
            false,
            Status::Failed(Failure::NoCompanion),
            0,
            0,
        ),
        (
            "not-paired",
            true,
            Status::Failed(Failure::NotPaired),
            0,
            0,
        ),
        ("disconnected", false, Status::Disconnected, 1, 1),
        ("settings-dark", false, Status::Ready, 1, 0),
        ("settings-light", true, Status::Ready, 1, 0),
        ("settings-tv", false, Status::Ready, 1, 1),
        ("advanced-dark", false, Status::Ready, 2, 0),
        ("advanced-light", true, Status::Ready, 2, 0),
    ] {
        let mut p = Panel::new();
        let first = p.request(None);
        p.finish(first.revision, Ok(40));
        p.status = state;
        let (title, button) = p.setup().unwrap_or_default();
        ui.set_setup(title.into());
        ui.set_setup_button(button.into());
        ui.set_known(title.is_empty());
        ui.set_level(p.shown().unwrap().into());
        ui.set_connection(p.connection().into());
        ui.set_status(p.say().into());
        ui.set_failed(p.status.retry());
        ui.set_offline(state == Status::Disconnected);
        ui.set_appearance(if light { 1 } else { 2 });
        ui.set_section(section);
        ui.set_tab(tab);
        ui.global::<Look>().set_light(light);
        ui.set_logo(mark((22. * scale) as u32, light));
        let logical = if section > 0 { SETTINGS_HEIGHT } else { HEIGHT };
        let size = PhysicalSize::new(
            (WIDTH as f32 * scale) as u32,
            (logical as f32 * scale) as u32,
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
