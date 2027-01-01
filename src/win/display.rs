//! Read only the monitors on active Windows display paths. A GPU connector
//! number does not tell us which socket the cable uses on the TV.
use super::*;
use windows::{
    core::HSTRING,
    Devices::Display::{DisplayMonitor, DisplayMonitorDescriptorKind},
};
use windows_sys::Win32::Devices::Display::*;

fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    // A hotplug between sizing and reading can change either buffer size.
    for _ in 0..3 {
        let (mut count, mut modes) = (0, 0);
        // SAFETY: Both output counts are writable.
        if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut modes) }
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
        let mut info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        // SAFETY: Buffer capacities match the supplied counts. Active paths take no topology ID.
        match unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut count,
                paths.as_mut_ptr(),
                &mut modes,
                info.as_mut_ptr(),
                null_mut(),
            )
        } {
            ERROR_SUCCESS => {
                paths.truncate(count as usize);
                return Some(paths);
            }
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => return None,
        }
    }
    None
}

fn target_name(target: DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: target.adapterId,
            id: target.id,
        },
        ..Default::default()
    };
    // SAFETY: The header is the first field in the indicated target-name packet.
    (unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } == 0).then_some(name)
}

fn lg_tv(name: &[u16]) -> bool {
    let text = String::from_utf16_lossy(name.split(|&c| c == 0).next().unwrap_or_default());
    let text = text.trim().to_ascii_uppercase();
    ["LG TV", "LG OLED TV"].iter().any(|prefix| {
        text.strip_prefix(prefix)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
    })
}

// Windows often gives every LG TV the same name. Never use enumeration order
// to choose between TVs, or treat a missing display as evidence of a loose cable.
fn single_tv(
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    lookup: impl Fn(DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME>,
) -> Option<[u16; 128]> {
    let mut selected = None;
    for path in paths {
        let target = path.targetInfo;
        if target.targetAvailable == 0 {
            return None;
        }
        let name = lookup(target)?;
        if lg_tv(&name.monitorFriendlyDeviceName) {
            if selected.is_some() || target.outputTechnology != DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI
            {
                return None;
            }
            selected = Some(name.monitorDevicePath);
        }
    }
    selected
}

fn detect() -> Option<u8> {
    let path = single_tv(active_paths()?, target_name)?;
    let end = path.iter().position(|&c| c == 0)?;
    let monitor = DisplayMonitor::FromInterfaceIdAsync(&HSTRING::from_wide(&path[..end]))
        .ok()?
        .join()
        .ok()?;
    let data = monitor
        .GetDescriptor(DisplayMonitorDescriptorKind::Edid)
        .ok()?;
    hdmi::port(&data)
}

#[derive(Default, Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Scan {
    #[default]
    Idle,
    Running,
    Changed,
}

impl App {
    // Coalesce hotplug notifications. A TV or topology change invalidates
    // any result already on the way back from WinRT.
    pub(super) fn refresh_display(&self) {
        self.ui.set_display("".into());
        let eligible = self.ui.get_tv() == 0 && self.ui.get_can_label();
        if !Scan::request(&self.display_scan, self.options.borrow().len(), eligible) {
            return;
        }
        let result = thread::Builder::new().spawn(|| {
            let port = detect();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(app) = app() else { return };
                let previous = app.display_scan.replace(Scan::Idle);
                // Opening the panel always starts a fresh scan in show_tvs.
                if !app.ui.window().is_visible() {
                    return;
                }
                if previous == Scan::Changed {
                    app.refresh_display();
                } else if let Some(input) = port {
                    app.ui.set_display(format!("HDMI {input}").into());
                }
            });
        });
        if result.is_err() {
            self.display_scan.set(Scan::Idle);
        }
    }
}

impl Scan {
    fn request(state: &Cell<Self>, known: usize, eligible: bool) -> bool {
        if state.get() != Self::Idle {
            state.set(Self::Changed);
            return false;
        }
        if known != 1 || !eligible {
            return false;
        }
        state.set(Self::Running);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_invalidate_pending_reads_and_multiple_tvs_never_get_a_port() {
        let scan = Cell::new(Scan::Idle);
        assert!(!Scan::request(&scan, 0, false));
        assert!(!Scan::request(&scan, 1, false));
        assert!(!Scan::request(&scan, 2, true));
        assert!(Scan::request(&scan, 1, true));
        assert_eq!(scan.get(), Scan::Running);
        assert!(!Scan::request(&scan, 1, true));
        assert!(!Scan::request(&scan, 2, true));
        assert_eq!(scan.replace(Scan::Idle), Scan::Changed);
        assert!(!Scan::request(&scan, 2, true));
        assert_eq!(scan.get(), Scan::Idle);
    }

    #[test]
    fn only_one_active_lg_tv_on_hdmi_can_supply_a_port() {
        let lookup = |target: DISPLAYCONFIG_PATH_TARGET_INFO| {
            let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            let text = wide(if target.id == 0 {
                "Other monitor"
            } else {
                "LG TV"
            });
            name.monitorFriendlyDeviceName[..text.len()].copy_from_slice(&text);
            name.monitorDevicePath[0] = target.id as u16;
            Some(name)
        };
        let mut tv = DISPLAYCONFIG_PATH_INFO::default();
        tv.targetInfo.targetAvailable = 1;
        tv.targetInfo.id = 1;
        tv.targetInfo.outputTechnology = DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI;
        let mut other = tv;
        other.targetInfo.id = 0;
        assert!(single_tv(vec![other], lookup).is_none());
        assert_eq!(single_tv(vec![other, tv], lookup).unwrap()[0], 1);
        other.targetInfo.id = 2;
        assert!(single_tv(vec![other, tv], lookup).is_none());
        other.targetInfo.outputTechnology = DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL;
        assert!(single_tv(vec![other], lookup).is_none());
        tv.targetInfo.targetAvailable = 0;
        assert!(single_tv(vec![tv], lookup).is_none());
    }

    #[test]
    fn ignores_desktop_monitors_and_lookalikes() {
        assert!(lg_tv(&wide("LG TV SSCR2")));
        assert!(lg_tv(&wide("LG OLED TV")));
        assert!(!lg_tv(&wide("LG ULTRAGEAR")));
        assert!(!lg_tv(&wide("LG OLED Monitor")));
        assert!(!lg_tv(&wide("LG TVBox")));
        assert!(!lg_tv(&wide("Other TV")));
    }

    #[test]
    #[ignore = "reads the active Windows display configuration"]
    fn local_display() {
        let port = detect();
        println!("Detected HDMI port: {port:?}");
        if let Ok(expected) = env::var("LGKEYS_EXPECT_HDMI") {
            assert_eq!(port, Some(expected.parse::<u8>().unwrap()));
        }
    }
}
