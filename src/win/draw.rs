use super::*;

// GDI colors use 0x00BBGGRR.
const BG: u32 = 0x211e1b;
const FACE: u32 = 0x38332f;
const RAIL: u32 = 0x514941;
const INK: u32 = 0xf9f7f5;
const MUTED: u32 = 0xe7e1da;
const GOLD: u32 = 0x4dc3ff;
const OK: u32 = 0xb9eb87;

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

unsafe fn fill(dc: HDC, r: RECT, color: u32, corner: i32) {
    let saved = SaveDC(dc);
    let brush = GetStockObject(DC_BRUSH);
    SetDCBrushColor(dc, color);
    if corner == 0 {
        FillRect(dc, &r, brush);
    } else {
        SelectObject(dc, brush);
        SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, corner, corner);
    }
    RestoreDC(dc, saved);
}

impl App {
    fn area(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        rect(self.px(x), self.px(y), self.px(w), self.px(h))
    }

    unsafe fn text(&self, dc: HDC, mut r: RECT, s: &str, font: (i32, i32), color: u32, align: u32) {
        let f = CreateFontW(
            -self.px(font.0),
            0,
            0,
            0,
            font.1,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            w!("Segoe UI"),
        );
        let saved = SaveDC(dc);
        SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            wide(s).as_ptr(),
            -1,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | align,
        );
        RestoreDC(dc, saved);
        DeleteObject(f);
    }

    pub(super) unsafe fn paint(&self) {
        let mut ps: PAINTSTRUCT = zeroed();
        let output = BeginPaint(self.hwnd, &mut ps);
        let dc = CreateCompatibleDC(output);
        let (width, height) = (self.px(WIDTH), self.px(HEIGHT));
        let bitmap = CreateCompatibleBitmap(output, width, height);
        let old = SelectObject(dc, bitmap);
        fill(dc, rect(0, 0, width, height), BG, 0);
        let p = self.panel.borrow();
        let secs = p.started.elapsed().as_secs_f32();
        let (status, color) = match p.status {
            Status::Reading => (format!("Reading TV…  {secs:.1} s"), MUTED),
            Status::Preview => ("Release to apply".into(), GOLD),
            Status::Applying => (format!("Sending…  {secs:.1} s"), GOLD),
            Status::Verifying => (format!("Verifying…  {secs:.1} s"), GOLD),
            Status::Ready => (format!("Verified  ·  {:.1} s", p.elapsed.as_secs_f32()), OK),
            Status::Mismatch => ("Different TV value".into(), GOLD),
            Status::Failed(reason) => (
                match reason {
                    Failure::Timeout => "Timed out",
                    Failure::Start => "CLI unavailable",
                    Failure::Range => "Invalid brightness",
                    Failure::Unavailable => "Check TV connection",
                    Failure::Readback => "No TV readback",
                }
                .into(),
                GOLD,
            ),
        };
        let device = self.model.borrow();
        let label = device
            .as_ref()
            .map(|m| format!("LG  ·  {m}"))
            .unwrap_or_else(|| "LGTV Companion  ·  Device 1".into());
        self.text(
            dc,
            self.area(22, 11, 280, 32),
            "OLED brightness",
            (23, 600),
            INK,
            DT_LEFT,
        );
        self.text(
            dc,
            self.area(22, 43, 292, 25),
            &label,
            (17, 400),
            MUTED,
            DT_LEFT,
        );
        let number = p.level().map(|v| v.to_string()).unwrap_or("—".into());
        self.text(
            dc,
            self.area(312, 1, 114, 53),
            &number,
            (44, 600),
            GOLD,
            DT_RIGHT,
        );
        let last = p.confirmed.map(|v| v.to_string()).unwrap_or("—".into());
        let caption = if p.requested.is_some() {
            "Requested"
        } else if p.status == Status::Ready {
            "Confirmed"
        } else {
            "Last known"
        };
        self.text(
            dc,
            self.area(312, 50, 114, 23),
            caption,
            (16, 600),
            MUTED,
            DT_RIGHT,
        );
        let summary = format!("Last confirmed   {last}");
        self.text(
            dc,
            self.area(22, 166, 185, 32),
            &summary,
            (17, 600),
            INK,
            DT_LEFT,
        );
        self.text(
            dc,
            self.area(211, 166, 215, 32),
            &status,
            (17, 600),
            color,
            DT_RIGHT,
        );
        fill(dc, self.area(22, 207, 404, 1), RAIL, 0);
        self.text(
            dc,
            self.area(22, 216, 91, 27),
            "Ctrl + Alt",
            (16, 600),
            MUTED,
            DT_LEFT,
        );
        self.text(
            dc,
            self.area(22, 244, 91, 27),
            "Brightness",
            (16, 400),
            MUTED,
            DT_LEFT,
        );
        for i in 0..KEYS.len() {
            let x = 116 + i as i32 * 28;
            let key = if i == 0 {
                "`".to_string()
            } else {
                (i % 10).to_string()
            };
            let on = self.keys.contains(&(BASE + i));
            self.text(
                dc,
                self.area(x, 216, 29, 27),
                &key,
                (17, 600),
                if on { INK } else { GOLD },
                DT_CENTER,
            );
            let level = if on {
                value(i).to_string()
            } else {
                "–".into()
            };
            self.text(
                dc,
                self.area(x, 244, 29, 27),
                &level,
                (15, 600),
                if on { MUTED } else { GOLD },
                DT_CENTER,
            );
        }
        fill(dc, self.area(22, 280, 404, 1), RAIL, 0);
        let count = self.keys.len();
        self.text(
            dc,
            self.area(22, 297, 211, 37),
            &format!("{count} / 11 hotkeys active"),
            (17, 600),
            if count == 11 { INK } else { GOLD },
            DT_LEFT,
        );
        BitBlt(output, 0, 0, width, height, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(self.hwnd, &ps);
    }

    pub(super) unsafe fn button(&self, b: &DRAWITEMSTRUCT) {
        let id = b.CtlID as usize;
        let (label, selected) = match id {
            REFRESH => {
                if self.panel.borrow().status.retry() {
                    ("Retry".into(), true)
                } else {
                    ("Refresh".into(), false)
                }
            }
            OPTIONS => ("Options".into(), false),
            _ => {
                let Some(&v) = PRESETS.get(id.wrapping_sub(FIRST)) else {
                    return;
                };
                (v.to_string(), self.panel.borrow().level() == Some(v))
            }
        };
        let r = b.rcItem;
        fill(b.hDC, r, BG, 0);
        let face = if b.itemState & ODS_SELECTED != 0 {
            RAIL
        } else if selected {
            GOLD
        } else {
            FACE
        };
        fill(b.hDC, r, face, self.px(14));
        self.text(
            b.hDC,
            r,
            &label,
            (if id >= REFRESH { 16 } else { 17 }, 600),
            if face == GOLD { BG } else { INK },
            DT_CENTER,
        );
        if b.itemState & ODS_FOCUS != 0 && b.itemState & ODS_NOFOCUSRECT == 0 {
            let mut focus = r;
            InflateRect(&mut focus, -self.px(3), -self.px(3));
            DrawFocusRect(b.hDC, &focus);
        }
    }

    pub(super) unsafe fn track(&self, dc: HDC) {
        // Let the native trackbar handle keyboard input, dragging and thumb geometry.
        let mut r: RECT = zeroed();
        let mut thumb: RECT = zeroed();
        GetClientRect(self.slider, &mut r);
        SendMessageW(
            self.slider,
            TBM_GETTHUMBRECT,
            0,
            (&mut thumb as *mut RECT) as isize,
        );
        let cx = (thumb.left + thumb.right) / 2;
        let cy = (thumb.top + thumb.bottom) / 2;
        let margin = self.px(8).min(cx).min(r.right - cx).max(0);
        let half = self.px(3);
        let radius = self.px(8);
        fill(dc, r, BG, 0);
        fill(
            dc,
            rect(margin, cy - half, r.right - 2 * margin, half * 2),
            RAIL,
            half * 2,
        );
        if self.panel.borrow().level().is_some() {
            fill(
                dc,
                rect(margin, cy - half, (cx - margin).max(1), half * 2),
                GOLD,
                half * 2,
            );
        }
        fill(
            dc,
            rect(cx - radius, cy - radius, 2 * radius, 2 * radius),
            INK,
            2 * radius,
        );
        let dot = self.px(if GetFocus() == self.slider { 5 } else { 4 });
        fill(
            dc,
            rect(cx - dot, cy - dot, 2 * dot, 2 * dot),
            GOLD,
            2 * dot,
        );
    }
}
