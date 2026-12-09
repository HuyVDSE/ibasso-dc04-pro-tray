mod paint;
mod theme;

use super::{App, app, point, wide};
use crate::worker::{SettingsSnapshot, Snapshot, Status};
use ibasso_dc04_pro::dc04::{DacSetting, GainLevel, MAX_TARGET, MIN_TARGET, SettingKind};
use paint::{Painter, TextRole};
use std::cell::Cell;
use theme::{Ink, Palette};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Accessibility::NotifyWinEvent,
            Controls::*,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const TBM_GETPOS: u32 = WM_USER;
const GAIN_LEVELS: [GainLevel; 3] = [GainLevel::Low, GainLevel::Mid, GainLevel::High];
const WINDOW_RADIUS: i32 = 8;
const CARD_RADIUS: f32 = 6.0;
const BUTTON_RADIUS: f32 = 4.0;

struct Layout {
    bounds: RECT,
    title: RECT,
    connection: RECT,
    volume_card: RECT,
    volume_label: RECT,
    volume_value: RECT,
    slider: RECT,
    gain_card: RECT,
    gain_label: RECT,
    gain_buttons: [RECT; 3],
    gain_status: RECT,
}

impl Layout {
    fn new(dpi: u32) -> Self {
        let rect = |left, top, right, bottom| RECT {
            left: px(left, dpi),
            top: px(top, dpi),
            right: px(right, dpi),
            bottom: px(bottom, dpi),
        };
        let (width, padding) = (320, 16);
        let (card_x, card_y, card_gap) = (14, 10, 3);
        let (row, button_gap) = (18, 6);
        let right = width - padding;
        let (inner_left, inner_right) = (padding + card_x, right - card_x);
        let title_bottom = padding + 26;
        let connection_bottom = title_bottom + row;
        let volume_top = connection_bottom + 12;
        let volume_label_top = volume_top + card_y;
        let slider_top = volume_label_top + row + 4;
        let slider_bottom = slider_top + 26;
        let volume_bottom = slider_bottom + card_y;
        let gain_top = volume_bottom + card_gap;
        let gain_label_top = gain_top + card_y;
        let buttons_top = gain_label_top + row + button_gap;
        let buttons_bottom = buttons_top + 30;
        let gain_status_top = buttons_bottom + button_gap;
        let gain_bottom = gain_status_top + row + card_y;
        let buttons_width = inner_right - inner_left - 2 * button_gap;
        let value_left = inner_right - 76;
        Self {
            bounds: rect(0, 0, width, gain_bottom + padding),
            title: rect(padding, padding, right, title_bottom),
            connection: rect(padding, title_bottom, right, connection_bottom),
            volume_card: rect(padding, volume_top, right, volume_bottom),
            volume_label: rect(
                inner_left,
                volume_label_top,
                value_left,
                volume_label_top + row,
            ),
            volume_value: rect(
                value_left,
                volume_label_top,
                inner_right,
                volume_label_top + row,
            ),
            slider: rect(inner_left, slider_top, inner_right, slider_bottom),
            gain_card: rect(padding, gain_top, right, gain_bottom),
            gain_label: rect(
                inner_left,
                gain_label_top,
                inner_right,
                gain_label_top + row,
            ),
            gain_buttons: std::array::from_fn(|index| {
                let index = index as i32;
                let start = inner_left + index * button_gap;
                rect(
                    start + index * buttons_width / 3,
                    buttons_top,
                    start + (index + 1) * buttons_width / 3,
                    buttons_bottom,
                )
            }),
            gain_status: rect(
                inner_left,
                gain_status_top,
                inner_right,
                gain_status_top + row,
            ),
        }
    }
}

pub struct Popup {
    hwnd: HWND,
    title: HWND,
    status: HWND,
    volume: HWND,
    value: HWND,
    slider: HWND,
    gain_label: HWND,
    gain_status: HWND,
    gain_buttons: [HWND; 3],
    painter: Painter,
    palette: Cell<Palette>,
    dpi: Cell<u32>,
    enabled_epoch: Cell<Option<u64>>,
    gain_epoch: Cell<Option<u64>>,
    gain_displayed: Cell<(&'static str, Option<GainLevel>, Ink)>,
    drag: Cell<Option<u64>>,
    key: Cell<Option<(usize, u64)>>,
    wheel_remainder: Cell<i32>,
    displayed: Cell<(&'static str, Option<u8>, Ink)>,
}

impl Popup {
    pub fn new(hwnd: HWND, module: HINSTANCE) -> windows::core::Result<Self> {
        let child = |class, text, style| unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                text,
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                1,
                1,
                Some(hwnd),
                None,
                Some(module),
                None,
            )
        };
        let gain_button = |level| {
            let label = wide(level_name(level));
            child(
                w!("BUTTON"),
                PCWSTR(label.as_ptr()),
                WS_TABSTOP | WS_DISABLED | WINDOW_STYLE(BS_OWNERDRAW as u32),
            )
        };
        let label = |caption| child(w!("STATIC"), caption, WINDOW_STYLE(0));
        let dpi = window_dpi(hwnd);
        let this = Self {
            hwnd,
            title: label(w!("iBasso DC04 Pro"))?,
            status: label(w!(""))?,
            value: label(w!("— / 100"))?,
            // The static immediately before the trackbar supplies its accessible name.
            volume: label(w!("DAC Volume"))?,
            slider: child(
                TRACKBAR_CLASSW,
                w!("DAC Volume"),
                WS_TABSTOP | WINDOW_STYLE(TBS_NOTICKS),
            )?,
            gain_label: label(w!("Gain Level"))?,
            gain_status: label(w!("Last sent: —"))?,
            gain_buttons: [
                gain_button(GAIN_LEVELS[0])?,
                gain_button(GAIN_LEVELS[1])?,
                gain_button(GAIN_LEVELS[2])?,
            ],
            painter: Painter::new()?,
            palette: Cell::new(Palette::system()),
            dpi: Cell::new(dpi),
            enabled_epoch: Cell::new(None),
            gain_epoch: Cell::new(None),
            gain_displayed: Cell::new(("Last sent: —", None, Ink::Secondary)),
            drag: Cell::new(None),
            key: Cell::new(None),
            wheel_remainder: Cell::new(0),
            displayed: Cell::new(("", None, Ink::Secondary)),
        };
        unsafe {
            for label in [
                this.title,
                this.status,
                this.volume,
                this.value,
                this.gain_label,
                this.gain_status,
            ] {
                SetWindowSubclass(label, Some(label_proc), 1, 0).ok()?;
            }
            SetWindowSubclass(this.slider, Some(slider_proc), 1, 0).ok()?;
            SendMessageW(
                this.slider,
                TBM_SETRANGEMIN,
                Some(WPARAM(0)),
                Some(LPARAM(MIN_TARGET.into())),
            );
            SendMessageW(
                this.slider,
                TBM_SETRANGEMAX,
                Some(WPARAM(1)),
                Some(LPARAM(MAX_TARGET.into())),
            );
            let _ = EnableWindow(this.slider, false);
        }
        this.layout(dpi);
        Ok(this)
    }

    pub fn slider(&self) -> HWND {
        self.slider
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn show(&self, anchor: RECT) {
        self.theme_changed();
        let monitor = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            // Move to the icon's monitor first so the window uses that monitor's DPI.
            let _ = SetWindowPos(
                self.hwnd,
                None,
                anchor.left,
                anchor.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let dpi = window_dpi(self.hwnd);
            if dpi != self.dpi.get() {
                self.layout(dpi);
            }
            let bounds = Layout::new(dpi).bounds;
            let (width, height) = (bounds.right, bounds.bottom);
            let gap = px(6, dpi);
            let work = info.rcWork;
            let center_x = (anchor.left + anchor.right) / 2;
            let center_y = (anchor.top + anchor.bottom) / 2;
            let (x, y) = if center_x <= work.left {
                (anchor.right + gap, center_y - height / 2)
            } else if center_x >= work.right {
                (anchor.left - gap - width, center_y - height / 2)
            } else if anchor.top - gap - height >= work.top {
                (center_x - width / 2, anchor.top - gap - height)
            } else {
                (center_x - width / 2, anchor.bottom + gap)
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x.clamp(work.left, (work.right - width).max(work.left)),
                y.clamp(work.top, (work.bottom - height).max(work.top)),
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            SendMessageW(
                self.hwnd,
                WM_CHANGEUISTATE,
                Some(WPARAM(UIS_INITIALIZE as usize)),
                None,
            );
            if let Ok(first) = GetNextDlgTabItem(self.hwnd, None, false) {
                let _ = SetFocus(Some(first));
            }
        }
    }

    pub fn handle_message(&self, app: &App, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN
            || !self.visible()
            || (message.hwnd != self.hwnd && unsafe { !IsChild(self.hwnd, message.hwnd).as_bool() })
        {
            return false;
        }
        match VIRTUAL_KEY(message.wParam.0 as u16) {
            VK_ESCAPE => app.hide(),
            VK_TAB => unsafe {
                SendMessageW(
                    self.hwnd,
                    WM_CHANGEUISTATE,
                    Some(WPARAM((UIS_CLEAR | (UISF_HIDEFOCUS << 16)) as usize)),
                    None,
                );
                let current = (message.hwnd != self.hwnd).then_some(message.hwnd);
                let reverse = GetKeyState(VK_SHIFT.0.into()) < 0;
                if let Ok(next) = GetNextDlgTabItem(self.hwnd, current, reverse) {
                    let _ = SetFocus(Some(next));
                }
            },
            _ => return false,
        }
        true
    }

    pub fn hide(&self) {
        if self.visible() {
            self.cancel_input();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    fn cancel_input(&self) {
        self.drag.set(None);
        self.key.set(None);
        self.wheel_remainder.set(0);
        unsafe {
            if GetCapture() == self.slider {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn dpi_changed(&self, dpi: u32, lp: LPARAM) {
        // Use the suggested position with dimensions rounded from the current layout.
        let suggested = unsafe { &*(lp.0 as *const RECT) };
        let bounds = Layout::new(dpi).bounds;
        self.layout(dpi);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                suggested.left,
                suggested.top,
                bounds.right,
                bounds.bottom,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }

    fn layout(&self, dpi: u32) {
        self.dpi.set(dpi);
        let layout = Layout::new(dpi);
        for (child, rect) in [
            (self.title, layout.title),
            (self.status, layout.connection),
            (self.volume, layout.volume_label),
            (self.value, layout.volume_value),
            (self.slider, layout.slider),
            (self.gain_label, layout.gain_label),
            (self.gain_status, layout.gain_status),
        ]
        .into_iter()
        .chain(self.gain_buttons.into_iter().zip(layout.gain_buttons))
        {
            unsafe {
                let _ = MoveWindow(
                    child,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    false,
                );
            }
        }
        unsafe {
            // This region clips the top-level window; Direct2D paints the visible border.
            let diameter = px(2 * WINDOW_RADIUS, dpi);
            let region = CreateRoundRectRgn(
                0,
                0,
                layout.bounds.right + 1,
                layout.bounds.bottom + 1,
                diameter,
                diameter,
            );
            if !region.is_invalid() && SetWindowRgn(self.hwnd, Some(region), false) == 0 {
                let _ = DeleteObject(HGDIOBJ(region.0));
            }
        }
        self.invalidate();
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
    }

    pub fn theme_changed(&self) {
        let palette = Palette::system();
        if self.palette.replace(palette) != palette {
            self.invalidate();
        }
    }

    fn focus_visible(&self, control: HWND) -> bool {
        unsafe {
            GetFocus() == control
                && (SendMessageW(self.hwnd, WM_QUERYUISTATE, None, None).0 as u32 & UISF_HIDEFOCUS)
                    == 0
        }
    }

    pub fn paint(&self) {
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut paint);
            let dpi = self.dpi.get();
            let layout = Layout::new(dpi);
            let palette = self.palette.get();
            let _ = self.painter.draw(dc, layout.bounds, dpi, |canvas| {
                canvas.clear(palette.background);
                canvas.panel(
                    layout.bounds,
                    WINDOW_RADIUS as f32,
                    palette.background,
                    palette.border,
                );
                for card in [layout.volume_card, layout.gain_card] {
                    canvas.panel(card, CARD_RADIUS, palette.card, palette.border);
                }
            });
            let _ = EndPaint(self.hwnd, &paint);
        }
    }

    pub unsafe fn draw_item(&self, lp: LPARAM) -> bool {
        // WM_DRAWITEM owns this structure and its device context during the call.
        let Some(draw) = (unsafe { (lp.0 as *const DRAWITEMSTRUCT).as_ref() }) else {
            return false;
        };
        let hwnd = draw.hwndItem;
        if !self.gain_buttons.contains(&hwnd) {
            return false;
        }
        let rect = draw.rcItem;
        let client = RECT {
            right: rect.right - rect.left,
            bottom: rect.bottom - rect.top,
            ..Default::default()
        };
        let palette = self.palette.get();
        let dpi = self.dpi.get();
        let mut label = [0u16; 96];
        let len = unsafe { GetWindowTextW(hwnd, &mut label) } as usize;

        let state = draw.itemState.0;
        let disabled = state & ODS_DISABLED.0 != 0;
        let pressed = !disabled && state & ODS_SELECTED.0 != 0;
        let (fill, text) = if pressed {
            (palette.accent, palette.on_accent)
        } else if disabled {
            (palette.field, palette.disabled)
        } else {
            (palette.field, palette.text)
        };
        let focus = !disabled && self.focus_visible(hwnd);
        self.painter
            .draw(draw.hDC, rect, dpi, |canvas| {
                canvas.clear(palette.card);
                canvas.panel(client, BUTTON_RADIUS, fill, palette.border);
                canvas.text(&label[..len], TextRole::Button, client, text);
                if focus {
                    canvas.focus(
                        client,
                        BUTTON_RADIUS,
                        if pressed { text } else { palette.text },
                    );
                }
            })
            .is_ok()
    }

    fn draw_label(&self, hwnd: HWND, dc: HDC) {
        let palette = self.palette.get();
        let (role, background, ink) = match hwnd {
            h if h == self.title => (TextRole::Title, palette.background, Ink::Text),
            h if h == self.status => (TextRole::Status, palette.background, self.displayed.get().2),
            h if h == self.value => (TextRole::Value, palette.card, Ink::Text),
            h if h == self.volume || h == self.gain_label => {
                (TextRole::Body, palette.card, Ink::Text)
            }
            h if h == self.gain_status => {
                (TextRole::Status, palette.card, self.gain_displayed.get().2)
            }
            _ => return,
        };
        let mut client = RECT::default();
        let mut label = [0u16; 96];
        let len = unsafe {
            if GetClientRect(hwnd, &mut client).is_err() {
                return;
            }
            GetWindowTextW(hwnd, &mut label)
        } as usize;
        let _ = self.painter.draw(dc, client, self.dpi.get(), |canvas| {
            canvas.clear(background);
            canvas.text(&label[..len], role, client, palette.ink(ink));
        });
    }

    pub fn render_gain(&self, snapshot: SettingsSnapshot) {
        let epoch = snapshot.can_set().then_some(snapshot.epoch);
        if self.gain_epoch.replace(epoch).is_some() != epoch.is_some() {
            for button in self.gain_buttons {
                unsafe {
                    let _ = EnableWindow(button, epoch.is_some());
                }
            }
        }
        let requested = match snapshot.requested {
            Some(DacSetting::Gain(level)) => Some(level),
            _ => None,
        };
        let gain_error = matches!(snapshot.error, Some((SettingKind::Gain, _)));
        let status = match (requested, snapshot.last_gain, snapshot.status) {
            (Some(level), _, _) => ("Sending ", Some(level), Ink::Secondary),
            (_, Some(level), Status::Read(_)) => ("Last sent: ", Some(level), Ink::Secondary),
            (_, _, Status::Offline) if gain_error => {
                ("Gain write failed · DAC disconnected", None, Ink::Warning)
            }
            (_, _, Status::Read(_)) if gain_error => {
                ("Gain write failed · Ready to retry", None, Ink::Warning)
            }
            (_, _, _) if gain_error => ("Gain write failed · Waiting for DAC", None, Ink::Warning),
            _ => ("Last sent: —", None, Ink::Secondary),
        };
        if self.gain_displayed.replace(status) != status {
            let (prefix, level, _) = status;
            let label = match level {
                Some(level) => {
                    let suffix = if requested.is_some() { "…" } else { "" };
                    format!("{prefix}{}{suffix}", level_name(level))
                }
                None => prefix.into(),
            };
            set_label(self.gain_status, &label);
        }
    }

    pub fn command(&self, app: &App, wp: WPARAM, lp: LPARAM) {
        if (wp.0 >> 16) as u16 == BN_CLICKED as u16
            && self.visible()
            && let Some(epoch) = self.gain_epoch.get()
            && let Some(index) = self
                .gain_buttons
                .iter()
                .position(|&button| button.0 as isize == lp.0)
        {
            app.worker
                .submit_setting(epoch, DacSetting::Gain(GAIN_LEVELS[index]));
            self.render_gain(app.worker.settings_snapshot());
        }
    }

    pub unsafe fn custom_draw(&self, lp: LPARAM) -> Option<LRESULT> {
        // Trackbar notifications borrow an NMHDR (or NMCUSTOMDRAW for NM_CUSTOMDRAW).
        let header = unsafe { (lp.0 as *const NMHDR).as_ref()? };
        if header.hwndFrom != self.slider || header.code != NM_CUSTOMDRAW {
            return None;
        }
        let draw = unsafe { &*(lp.0 as *const NMCUSTOMDRAW) };
        if draw.dwDrawStage != CDDS_PREPAINT {
            return None;
        }
        let slider_rect = |message| {
            let mut rect = RECT::default();
            unsafe {
                SendMessageW(
                    self.slider,
                    message,
                    None,
                    Some(LPARAM(std::ptr::from_mut(&mut rect) as isize)),
                );
            }
            rect
        };
        let channel = slider_rect(TBM_GETCHANNELRECT);
        let thumb = slider_rect(TBM_GETTHUMBRECT);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.slider, &mut client);
        }
        let palette = self.palette.get();
        let active = self.displayed.get().1.map(|_| {
            if self.enabled_epoch.get().is_some() {
                palette.accent
            } else {
                palette.disabled
            }
        });
        let focus = self.focus_visible(self.slider);
        self.painter
            .draw(draw.hdc, client, self.dpi.get(), |canvas| {
                canvas.clear(palette.card);
                canvas.slider(channel, thumb, active, palette);
                if focus {
                    canvas.focus(client, BUTTON_RADIUS, palette.text);
                }
            })
            .ok()?;
        Some(LRESULT(CDRF_SKIPDEFAULT as isize))
    }

    pub fn render(&self, snapshot: Snapshot) {
        let enabled = snapshot.adjustable().then_some(snapshot.epoch);
        if self.enabled_epoch.replace(enabled) != enabled {
            self.cancel_input();
            unsafe {
                let _ = EnableWindow(self.slider, enabled.is_some());
                let _ = InvalidateRect(Some(self.slider), None, false);
                if enabled.is_some() && GetForegroundWindow() == self.hwnd {
                    let _ = SetFocus(Some(self.slider));
                }
            }
        }
        let (status, confirmed, ink) = match snapshot.status {
            Status::Reading => ("Reading volume…", None, Ink::Secondary),
            Status::Offline => ("DAC disconnected", None, Ink::Secondary),
            Status::Multiple => ("Connect only one DC04 Pro", None, Ink::Warning),
            Status::Unavailable => ("Unable to read DAC · Retrying", None, Ink::Warning),
            Status::Sync => ("Sync needed · Reading DAC again…", None, Ink::Warning),
            Status::Read(reading) => {
                let (status, ink) = if !reading.centered() {
                    ("Center balance unconfirmed", Ink::Warning)
                } else if !reading.adjustable() {
                    ("Volume limit unverified", Ink::Warning)
                } else if snapshot.requested.is_some() {
                    ("Adjusting volume…", Ink::Secondary)
                } else {
                    ("Connected via USB", Ink::Success)
                };
                (status, Some(reading.step()), ink)
            }
        };
        let step = if self.drag.get().is_some() {
            Some(self.position())
        } else {
            snapshot.requested.or(confirmed)
        };
        if let Some(step) = step {
            self.set_position(step.clamp(MIN_TARGET, MAX_TARGET));
        }
        let (old_status, old_step, _) = self.displayed.replace((status, step, ink));
        if old_status != status {
            set_label(self.status, status);
        }
        if old_step != step {
            set_label(
                self.value,
                &step.map_or_else(|| "— / 100".into(), |step| format!("{step} / 100")),
            );
            unsafe {
                let _ = InvalidateRect(Some(self.slider), None, false);
            }
        }
    }

    fn position(&self) -> u8 {
        unsafe { SendMessageW(self.slider, TBM_GETPOS, None, None).0 as u8 }
    }

    fn set_position(&self, step: u8) {
        if self.position() != step {
            unsafe {
                SendMessageW(
                    self.slider,
                    TBM_SETPOS,
                    Some(WPARAM(1)),
                    Some(LPARAM(step.into())),
                );
            }
        }
    }

    fn submit(&self, app: &App, epoch: u64, step: u8) {
        if self.visible() && app.worker.submit(epoch, step) {
            self.set_position(step);
            self.render(app.worker.snapshot());
        } else {
            self.render(app.worker.snapshot());
        }
    }

    fn adjust(&self, app: &App, epoch: u64, delta: i32) {
        let position = i32::from(self.position());
        let step = (position + delta).clamp(MIN_TARGET.into(), MAX_TARGET.into());
        if self.drag.get().is_none() && step != position {
            self.submit(app, epoch, step as u8);
        }
    }

    pub fn drag_update(&self, app: &App) {
        if let Some(epoch) = self.drag.get() {
            self.submit(app, epoch, self.position());
        }
    }

    pub fn wheel(&self, app: &App, wp: WPARAM, lp: LPARAM) {
        let mut rect = RECT::default();
        if let Some(epoch) = self.enabled_epoch.get()
            && unsafe {
                GetWindowRect(self.slider, &mut rect).is_ok()
                    && PtInRect(&rect, point(lp.0)).as_bool()
            }
        {
            let amount = self.wheel_remainder.get() + ((wp.0 >> 16) as i16 as i32);
            self.wheel_remainder.set(amount % WHEEL_DELTA as i32);
            self.adjust(app, epoch, amount / WHEEL_DELTA as i32);
        }
    }
}

fn set_label(hwnd: HWND, label: &str) {
    let label = wide(label);
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETTEXT,
            None,
            Some(LPARAM(label.as_ptr() as isize)),
        );
    }
}

fn window_dpi(hwnd: HWND) -> u32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

fn level_name(level: GainLevel) -> &'static str {
    match level {
        GainLevel::Low => "Low",
        GainLevel::Mid => "Mid",
        GainLevel::High => "High",
    }
}

fn px(dip: i32, dpi: u32) -> i32 {
    (dip * dpi as i32 + 48) / 96
}

unsafe extern "system" fn label_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if let Some(app) = app() {
            match msg {
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    app.popup.draw_label(hwnd, dc);
                    let _ = EndPaint(hwnd, &paint);
                    return LRESULT(0);
                }
                WM_PRINTCLIENT => {
                    app.popup.draw_label(hwnd, HDC(wp.0 as _));
                    return LRESULT(0);
                }
                WM_SETTEXT => {
                    // Keep the native text and its accessibility name, then use our paint pass.
                    let result = DefWindowProcW(hwnd, msg, wp, lp);
                    if result.0 != 0 {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        NotifyWinEvent(EVENT_OBJECT_NAMECHANGE, hwnd, OBJID_CLIENT.0, 0);
                    }
                    return result;
                }
                _ => {}
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

unsafe extern "system" fn slider_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if let Some(app) = app() {
        let popup = &app.popup;
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => popup.drag.set(popup.enabled_epoch.get()),
            WM_LBUTTONUP => {
                let epoch = popup.drag.take();
                let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                if let Some(epoch) = epoch {
                    popup.submit(&app, epoch, popup.position());
                }
                return result;
            }
            WM_SETFOCUS | WM_KILLFOCUS | WM_UPDATEUISTATE => unsafe {
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                let _ = InvalidateRect(Some(hwnd), None, false);
                return result;
            },
            WM_CAPTURECHANGED | WM_CANCELMODE => popup.drag.set(None),
            WM_MOUSEWHEEL => {
                popup.wheel(&app, wp, lp);
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wp.0 as u16);
                let delta = match key {
                    VK_LEFT | VK_DOWN => -1,
                    VK_RIGHT | VK_UP => 1,
                    _ => 0,
                };
                if delta != 0 {
                    if let Some(epoch) = popup.enabled_epoch.get() {
                        if lp.0 & (1 << 30) == 0 {
                            popup.key.set(Some((wp.0, epoch)));
                        }
                        if popup.key.get() == Some((wp.0, epoch)) {
                            popup.adjust(&app, epoch, delta);
                        }
                    }
                    return LRESULT(0);
                }
                if matches!(key, VK_HOME | VK_END | VK_PRIOR | VK_NEXT) {
                    return LRESULT(0);
                }
            }
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
