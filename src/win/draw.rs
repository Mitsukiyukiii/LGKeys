use super::*;

// GDI colors use 0x00BBGGRR.
const BG: u32 = 0x211e1b;
const FACE: u32 = 0x38332f;
const RAIL: u32 = 0x514941;
const INK: u32 = 0xf9f7f5;
const MUTED: u32 = 0xc4bdb6;
const GOLD: u32 = 0x4dc3ff;
const OK: u32 = 0xaadb78;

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
        let (status, color) = match p.status {
            Status::Ready => ("Device 1  ·  Verified".to_string(), OK),
            Status::Reading => ("Reading TV…".to_string(), MUTED),
            Status::Preview => ("Release to apply".to_string(), GOLD),
            Status::Applying => ("Applying…".to_string(), GOLD),
            Status::Mismatch(wanted) => {
                (format!("TV kept a different level (sent {wanted})"), GOLD)
            }
            Status::Unavailable => ("Check device pairing, then refresh".to_string(), GOLD),
        };
        self.text(
            dc,
            self.area(22, 13, 250, 32),
            "OLED brightness",
            (22, 600),
            INK,
            DT_LEFT,
        );
        self.text(
            dc,
            self.area(22, 43, 257, 23),
            &status,
            (14, 400),
            color,
            DT_LEFT,
        );
        let number = p.level.map(|v| v.to_string()).unwrap_or("—".into());
        self.text(
            dc,
            self.area(279, 7, 91, 60),
            &number,
            (44, 600),
            GOLD,
            DT_RIGHT,
        );
        fill(dc, self.area(22, 167, 348, 1), FACE, 0);
        let count = self.keys.len();
        let keys = if count == 11 {
            "11 hotkeys active".into()
        } else {
            format!("{count} of 11 hotkeys active")
        };
        self.text(
            dc,
            self.area(22, 176, 182, 32),
            &keys,
            (14, 400),
            if count == 11 { MUTED } else { GOLD },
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
            REFRESH => ("Refresh".into(), false),
            OPTIONS => ("Options".into(), false),
            _ => {
                let Some(&v) = PRESETS.get(id.wrapping_sub(FIRST)) else {
                    return;
                };
                (v.to_string(), self.panel.borrow().level == Some(v))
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
            (if id >= REFRESH { 14 } else { 16 }, 600),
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
        if self.panel.borrow().level.is_some() {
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
