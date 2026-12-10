use super::{
    app,
    popup::{
        paint::{Painter, TextRole},
        theme::{Ink, Palette},
    },
    wide,
};
use crate::worker::{NudgeFeedback, NudgeOutcome, Status};
use ibasso_dc04_pro::dc04::MAX_TARGET;
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Accessibility::NotifyWinEvent,
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("IbassoDc04ProTrayOsd");
const HIDE_TIMER: usize = 1;
const HIDE_DELAY_MS: u32 = 1500;
const WINDOW_RADIUS: i32 = 8;
const MARGIN_DIP: i32 = 24;
const HEIGHT_DIP: i32 = 48;
const PAD_X_DIP: i32 = 20;
const MIN_WIDTH_DIP: i32 = 160;
const ROLE: TextRole = TextRole::Button;

#[derive(Clone, Copy)]
enum Notice<'a> {
    Outcome(&'a NudgeOutcome),
    Rejected(Status),
}

struct Display {
    text: String,
    ink: Ink,
}

pub struct Osd {
    hwnd: HWND,
    painter: Painter,
    palette: Cell<Palette>,
    dpi: Cell<u32>,
    last_seq: Cell<Option<u64>>,
    display: RefCell<Display>,
}

impl Osd {
    pub fn new(module: HINSTANCE) -> windows::core::Result<Self> {
        unsafe {
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                lpszClassName: CLASS,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            Ok(Self {
                hwnd,
                painter: Painter::new()?,
                palette: Cell::new(Palette::system()),
                dpi: Cell::new(window_dpi(hwnd)),
                last_seq: Cell::new(None),
                display: RefCell::new(Display {
                    text: String::new(),
                    ink: Ink::Text,
                }),
            })
        }
    }

    pub fn sync(&self, nudge: Option<&NudgeFeedback>) {
        let mut last = self.last_seq.get();
        let show = should_show(&mut last, nudge.map(|feedback| feedback.seq));
        self.last_seq.set(last);
        if show && let Some(feedback) = nudge {
            self.show_notice(Notice::Outcome(&feedback.outcome));
        }
    }

    pub fn show_rejected(&self, status: Status) {
        self.show_notice(Notice::Rejected(status));
    }

    pub fn theme_changed(&self) {
        let palette = Palette::system();
        if self.palette.replace(palette) != palette {
            unsafe {
                if IsWindowVisible(self.hwnd).as_bool() {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    fn show_notice(&self, notice: Notice<'_>) {
        let Some(text) = notice_text(notice) else {
            return;
        };
        let ink = notice_ink(notice);
        let Some((work, dpi)) = cursor_monitor(self.hwnd) else {
            return;
        };

        self.palette.set(Palette::system());
        self.dpi.set(dpi);

        let utf16: Vec<u16> = text.encode_utf16().collect();
        let text_width = self.painter.text_width(&utf16, ROLE);
        let rect = place(work, dpi, text_width);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;

        let changed = {
            let mut display = self.display.borrow_mut();
            let changed = display.text != text;
            display.text = text.clone();
            display.ink = ink;
            changed
        };

        unsafe {
            if changed {
                let wide_text = wide(&text);
                SendMessageW(
                    self.hwnd,
                    WM_SETTEXT,
                    None,
                    Some(LPARAM(wide_text.as_ptr() as isize)),
                );
                NotifyWinEvent(EVENT_OBJECT_NAMECHANGE, self.hwnd, OBJID_CLIENT.0, 0);
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                width,
                height,
                SWP_NOACTIVATE,
            );
            apply_round_region(self.hwnd, width, height, dpi);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            SetTimer(Some(self.hwnd), HIDE_TIMER, HIDE_DELAY_MS, None);
        }
    }

    fn hide(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), HIDE_TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// `show_notice` already sized the window for the target monitor. Windows sends
    /// WM_DPICHANGED from inside that SetWindowPos, so its suggested rect is ignored.
    fn dpi_changed(&self, dpi: u32) {
        self.dpi.set(if dpi == 0 { 96 } else { dpi });
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn paint(&self) {
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut paint);
            let mut client = RECT::default();
            if GetClientRect(self.hwnd, &mut client).is_ok() {
                let dpi = self.dpi.get();
                let palette = self.palette.get();
                let pad_x = px(PAD_X_DIP, dpi);
                let text_rect = RECT {
                    left: (client.left + pad_x).min(client.right),
                    top: client.top,
                    right: (client.right - pad_x).max(client.left),
                    bottom: client.bottom,
                };
                let display = self.display.borrow();
                let utf16: Vec<u16> = display.text.encode_utf16().collect();
                let _ = self.painter.draw(dc, client, dpi, |canvas| {
                    canvas.clear(palette.background);
                    canvas.panel(
                        client,
                        WINDOW_RADIUS as f32,
                        palette.background,
                        palette.border,
                    );
                    canvas.text(&utf16, ROLE, text_rect, palette.ink(display.ink));
                });
            }
            let _ = EndPaint(self.hwnd, &paint);
        }
    }
}

impl Drop for Osd {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), HIDE_TIMER);
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn notice_text(notice: Notice<'_>) -> Option<String> {
    match notice {
        Notice::Outcome(NudgeOutcome::Confirmed(step)) => {
            Some(format!("DC04 Pro \u{00B7} {step}/{MAX_TARGET}"))
        }
        Notice::Outcome(NudgeOutcome::Button(0)) => Some("DC04 Pro \u{00B7} Muted".into()),
        Notice::Outcome(NudgeOutcome::Button(100)) => Some("DC04 Pro \u{00B7} Max".into()),
        Notice::Outcome(NudgeOutcome::Button(step)) => {
            Some(format!("DC04 Pro \u{00B7} {step}/{MAX_TARGET}"))
        }
        Notice::Outcome(NudgeOutcome::Locked) => {
            Some("DC04 Pro \u{00B7} Volume locked: balance unknown".into())
        }
        Notice::Outcome(NudgeOutcome::Failed(_)) => {
            Some("DC04 Pro \u{00B7} Volume change failed".into())
        }
        Notice::Rejected(Status::Offline) => Some("DC04 Pro \u{00B7} Not connected".into()),
        Notice::Rejected(Status::Multiple) => {
            Some("DC04 Pro \u{00B7} More than one DAC connected".into())
        }
        Notice::Rejected(Status::Unavailable) => Some("DC04 Pro \u{00B7} DAC unavailable".into()),
        Notice::Rejected(Status::Reading | Status::Sync) => {
            Some("DC04 Pro \u{00B7} Reading DAC\u{2026}".into())
        }
        Notice::Rejected(Status::Read(_)) => None,
    }
}

fn notice_ink(notice: Notice<'_>) -> Ink {
    match notice {
        Notice::Outcome(NudgeOutcome::Confirmed(_) | NudgeOutcome::Button(_)) => Ink::Text,
        Notice::Outcome(NudgeOutcome::Locked | NudgeOutcome::Failed(_)) => Ink::Warning,
        Notice::Rejected(Status::Multiple | Status::Unavailable | Status::Sync) => Ink::Warning,
        Notice::Rejected(Status::Offline | Status::Reading | Status::Read(_)) => Ink::Secondary,
    }
}

fn should_show(last: &mut Option<u64>, seq: Option<u64>) -> bool {
    match (*last, seq) {
        (None, seq) => {
            *last = Some(seq.unwrap_or(0));
            false
        }
        (Some(seen), Some(current)) if current > seen => {
            *last = Some(current);
            true
        }
        _ => false,
    }
}

fn place(work: RECT, dpi: u32, text_width_dip: f32) -> RECT {
    let dpi = if dpi == 0 { 96 } else { dpi };
    let text_width = if text_width_dip.is_finite() && text_width_dip > 0.0 {
        text_width_dip
    } else {
        0.0
    };
    let width_dip = (text_width.ceil() as i32 + 2 * PAD_X_DIP).max(MIN_WIDTH_DIP);
    let work_width = (work.right - work.left).max(0);
    let work_height = (work.bottom - work.top).max(0);
    let width = px(width_dip, dpi).min(work_width);
    let height = px(HEIGHT_DIP, dpi).min(work_height);
    let margin = px(MARGIN_DIP, dpi);
    let right = (work.right - margin).clamp(work.left + width, work.right);
    let bottom = (work.bottom - margin).clamp(work.top + height, work.bottom);
    RECT {
        left: right - width,
        top: bottom - height,
        right,
        bottom,
    }
}

fn px(dip: i32, dpi: u32) -> i32 {
    (dip * dpi as i32 + 48) / 96
}

fn window_dpi(hwnd: HWND) -> u32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

fn cursor_monitor(hwnd: HWND) -> Option<(RECT, u32)> {
    unsafe {
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x != 0
        {
            dpi_x
        } else {
            window_dpi(hwnd)
        };
        Some((info.rcWork, dpi))
    }
}

unsafe fn apply_round_region(hwnd: HWND, width: i32, height: i32, dpi: u32) {
    unsafe {
        let diameter = px(2 * WINDOW_RADIUS, dpi);
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), false) == 0 {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        _ => {}
    }
    if let Some(app) = app() {
        match msg {
            WM_PAINT => {
                app.osd.paint();
                return LRESULT(0);
            }
            WM_TIMER if wp.0 == HIDE_TIMER => {
                app.osd.hide();
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                app.osd.dpi_changed(wp.0 as u16 as u32);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibasso_dc04_pro::dc04::VolumeReading;

    #[test]
    fn notice_text_covers_all_cases() {
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Confirmed(1))).as_deref(),
            Some("DC04 Pro \u{00B7} 1/99")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Confirmed(24))).as_deref(),
            Some("DC04 Pro \u{00B7} 24/99")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Confirmed(99))).as_deref(),
            Some("DC04 Pro \u{00B7} 99/99")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Button(0))).as_deref(),
            Some("DC04 Pro \u{00B7} Muted")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Button(24))).as_deref(),
            Some("DC04 Pro \u{00B7} 24/99")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Button(99))).as_deref(),
            Some("DC04 Pro \u{00B7} 99/99")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Button(100))).as_deref(),
            Some("DC04 Pro \u{00B7} Max")
        );
        for step in [0, 24, 99, 100] {
            assert_eq!(
                notice_ink(Notice::Outcome(&NudgeOutcome::Button(step))),
                Ink::Text
            );
        }
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Locked)).as_deref(),
            Some("DC04 Pro \u{00B7} Volume locked: balance unknown")
        );
        assert_eq!(
            notice_text(Notice::Outcome(&NudgeOutcome::Failed("hid error".into()))).as_deref(),
            Some("DC04 Pro \u{00B7} Volume change failed")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Offline)).as_deref(),
            Some("DC04 Pro \u{00B7} Not connected")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Multiple)).as_deref(),
            Some("DC04 Pro \u{00B7} More than one DAC connected")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Unavailable)).as_deref(),
            Some("DC04 Pro \u{00B7} DAC unavailable")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Reading)).as_deref(),
            Some("DC04 Pro \u{00B7} Reading DAC\u{2026}")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Sync)).as_deref(),
            Some("DC04 Pro \u{00B7} Reading DAC\u{2026}")
        );
        assert_eq!(
            notice_text(Notice::Rejected(Status::Read(VolumeReading {
                reg_10: 0x33,
                reg_11: 0x33,
            }))),
            None
        );
    }

    #[test]
    fn should_show_suppresses_initial_and_stale_sequences() {
        let mut last = None;
        assert!(!should_show(&mut last, None));
        assert_eq!(last, Some(0));
        assert!(!should_show(&mut last, None));
        assert!(should_show(&mut last, Some(1)));
        assert_eq!(last, Some(1));
        assert!(!should_show(&mut last, Some(1)));
        assert!(!should_show(&mut last, Some(0)));
        assert!(!should_show(&mut last, None));
        assert!(should_show(&mut last, Some(2)));
        assert_eq!(last, Some(2));
    }

    #[test]
    fn should_show_treats_existing_startup_seq_as_seen() {
        let mut last = None;
        assert!(!should_show(&mut last, Some(5)));
        assert_eq!(last, Some(5));
        assert!(!should_show(&mut last, Some(5)));
        assert!(!should_show(&mut last, Some(4)));
        assert!(should_show(&mut last, Some(6)));
        assert_eq!(last, Some(6));
    }

    #[test]
    fn place_uses_bottom_right_and_min_width_at_96_and_144_dpi() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };

        let r96 = place(work, 96, 80.0);
        assert_eq!(r96.right - r96.left, 160);
        assert_eq!(r96.bottom - r96.top, 48);
        assert_eq!(work.right - r96.right, 24);
        assert_eq!(work.bottom - r96.bottom, 24);
        assert!(r96.left >= work.left && r96.top >= work.top);

        let r144 = place(work, 144, 80.0);
        assert_eq!(r144.right - r144.left, 240);
        assert_eq!(r144.bottom - r144.top, 72);
        assert_eq!(work.right - r144.right, 36);
        assert_eq!(work.bottom - r144.bottom, 36);
        assert!(r144.left >= work.left && r144.top >= work.top);
    }

    #[test]
    fn place_expands_for_wider_text_and_stays_within_work() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        let wide = place(work, 96, 210.4);
        // ceil(210.4) + 40 = 251
        assert_eq!(wide.right - wide.left, 251);
        assert_eq!(wide.bottom - wide.top, 48);
        assert_eq!(wide.right, -24);
        assert_eq!(wide.bottom, 1016);
        assert!(wide.left >= work.left && wide.right <= work.right);
        assert!(wide.top >= work.top && wide.bottom <= work.bottom);

        let small = RECT {
            left: 10,
            top: 20,
            right: 110,
            bottom: 50,
        };
        let clamped = place(small, 144, 300.0);
        assert!(clamped.left >= small.left);
        assert!(clamped.top >= small.top);
        assert!(clamped.right <= small.right);
        assert!(clamped.bottom <= small.bottom);
        assert_eq!(clamped, small);
    }
}
