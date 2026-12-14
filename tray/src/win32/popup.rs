pub(super) mod paint;
pub(super) mod theme;

use super::{App, app, point, wide};
use crate::worker::{BalanceState, SettingsSnapshot, Snapshot, Status};
use ibasso_dc04_pro::dc04::{
    Balance, DacSetting, DigitalFilter, EcoMode, GainLevel, MAX_TARGET, MIN_TARGET, OutputMode,
    SettingKind,
};
use paint::{Painter, Surface, TextRole};
use std::cell::{Cell, RefCell};
use theme::{Ink, Palette};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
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
const WINDOW_RADIUS: i32 = 8;
const CARD_RADIUS: f32 = 6.0;
const BUTTON_RADIUS: f32 = 4.0;

struct GroupSpec {
    kind: SettingKind,
    title: &'static str,
    settings: &'static [DacSetting],
}

const GAIN_SETTINGS: [DacSetting; 3] = [
    DacSetting::Gain(GainLevel::Low),
    DacSetting::Gain(GainLevel::Mid),
    DacSetting::Gain(GainLevel::High),
];

const OUTPUT_SETTINGS: [DacSetting; 2] = [
    DacSetting::OutputMode(OutputMode::Normal),
    DacSetting::OutputMode(OutputMode::Boost),
];

const FILTER_SETTINGS: [DacSetting; 5] = [
    DacSetting::Filter(DigitalFilter::Fast),
    DacSetting::Filter(DigitalFilter::Slow),
    DacSetting::Filter(DigitalFilter::LowLatencyFast),
    DacSetting::Filter(DigitalFilter::LowLatencySlow),
    DacSetting::Filter(DigitalFilter::Nos),
];

const ECO_SETTINGS: [DacSetting; 2] = [
    DacSetting::EcoMode(EcoMode::Off),
    DacSetting::EcoMode(EcoMode::On),
];

const GROUP_COUNT: usize = 4;

const SETTING_GROUPS: [GroupSpec; GROUP_COUNT] = [
    GroupSpec {
        kind: SettingKind::Gain,
        title: "Gain Level",
        settings: &GAIN_SETTINGS,
    },
    GroupSpec {
        kind: SettingKind::OutputMode,
        title: "Output Mode",
        settings: &OUTPUT_SETTINGS,
    },
    GroupSpec {
        kind: SettingKind::Filter,
        title: "Digital Filter",
        settings: &FILTER_SETTINGS,
    },
    GroupSpec {
        kind: SettingKind::EcoMode,
        title: "Eco Mode",
        settings: &ECO_SETTINGS,
    },
];

const BALANCE_LABELS: [&str; 3] = ["◀ L", "Center", "R ▶"];

struct BalanceLayout {
    card: RECT,
    label: RECT,
    value: RECT,
    buttons: [RECT; 3],
    status: RECT,
}

struct GroupLayout {
    card: RECT,
    label: RECT,
    buttons: Vec<RECT>,
    status: RECT,
}

struct Layout {
    bounds: RECT,
    title: RECT,
    connection: RECT,
    volume_card: RECT,
    volume_label: RECT,
    volume_value: RECT,
    slider: RECT,
    balance: BalanceLayout,
    groups: [GroupLayout; GROUP_COUNT],
}

impl Layout {
    fn new(dpi: u32) -> Self {
        let rect = |left, top, right, bottom| RECT {
            left: px(left, dpi),
            top: px(top, dpi),
            right: px(right, dpi),
            bottom: px(bottom, dpi),
        };
        let (width, padding) = (360, 16);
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
        let value_left = inner_right - 76;

        let mut cursor = volume_bottom;
        let balance = {
            let count = BALANCE_LABELS.len() as i32;
            let card_top = cursor + card_gap;
            let label_top = card_top + card_y;
            let buttons_top = label_top + row + button_gap;
            let buttons_bottom = buttons_top + 30;
            let status_top = buttons_bottom + button_gap;
            let card_bottom = status_top + row + card_y;
            let buttons_width = inner_right - inner_left - (count - 1) * button_gap;
            cursor = card_bottom;
            BalanceLayout {
                card: rect(padding, card_top, right, card_bottom),
                label: rect(inner_left, label_top, value_left, label_top + row),
                value: rect(value_left, label_top, inner_right, label_top + row),
                buttons: std::array::from_fn(|index| {
                    let index = index as i32;
                    let start = inner_left + index * button_gap;
                    rect(
                        start + index * buttons_width / count,
                        buttons_top,
                        start + (index + 1) * buttons_width / count,
                        buttons_bottom,
                    )
                }),
                status: rect(inner_left, status_top, inner_right, status_top + row),
            }
        };
        let groups = std::array::from_fn(|group_index| {
            let count = SETTING_GROUPS[group_index].settings.len() as i32;
            let card_top = cursor + card_gap;
            let label_top = card_top + card_y;
            let buttons_top = label_top + row + button_gap;
            let buttons_bottom = buttons_top + 30;
            let status_top = buttons_bottom + button_gap;
            let card_bottom = status_top + row + card_y;
            let buttons_width = inner_right - inner_left - (count - 1) * button_gap;
            cursor = card_bottom;
            GroupLayout {
                card: rect(padding, card_top, right, card_bottom),
                label: rect(inner_left, label_top, inner_right, label_top + row),
                buttons: (0..count)
                    .map(|index| {
                        let start = inner_left + index * button_gap;
                        rect(
                            start + index * buttons_width / count,
                            buttons_top,
                            start + (index + 1) * buttons_width / count,
                            buttons_bottom,
                        )
                    })
                    .collect(),
                status: rect(inner_left, status_top, inner_right, status_top + row),
            }
        });

        Self {
            bounds: rect(0, 0, width, cursor + padding),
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
            balance,
            groups,
        }
    }
}

struct BalanceControls {
    label: HWND,
    value: HWND,
    buttons: [HWND; 3],
    status: HWND,
    displayed: RefCell<(String, String, Ink)>,
    targets: Cell<[Option<Balance>; 3]>,
}

struct SettingGroup {
    kind: SettingKind,
    label: HWND,
    status: HWND,
    buttons: Vec<HWND>,
    settings: &'static [DacSetting],
    displayed: RefCell<(String, Ink)>,
}

pub struct Popup {
    hwnd: HWND,
    title: HWND,
    status: HWND,
    volume: HWND,
    value: HWND,
    slider: HWND,
    balance: BalanceControls,
    groups: [SettingGroup; GROUP_COUNT],
    painter: Painter,
    palette: Cell<Palette>,
    /// DWM accepted the Acrylic backdrop for the current palette.
    acrylic: Cell<bool>,
    dpi: Cell<u32>,
    enabled_epoch: Cell<Option<u64>>,
    balance_epoch: Cell<Option<u64>>,
    settings_epoch: Cell<Option<u64>>,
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
        let owner_button = |caption: &str| {
            let label = wide(caption);
            child(
                w!("BUTTON"),
                PCWSTR(label.as_ptr()),
                WS_TABSTOP | WS_DISABLED | WINDOW_STYLE(BS_OWNERDRAW as u32),
            )
        };
        let setting_button = |setting| owner_button(setting_label(setting));
        let label = |caption| child(w!("STATIC"), caption, WINDOW_STYLE(0));
        let dpi = window_dpi(hwnd);
        let title = label(w!("iBasso DC04 Pro"))?;
        let status = label(w!(""))?;
        let value = label(w!("— / 100"))?;
        // The static immediately before the trackbar supplies its accessible name.
        let volume = label(w!("DAC Volume"))?;
        let slider = child(
            TRACKBAR_CLASSW,
            w!("DAC Volume"),
            WS_TABSTOP | WINDOW_STYLE(TBS_NOTICKS),
        )?;
        let balance_value = label(w!("—"))?;
        let balance_label = label(w!("Channel Balance"))?;
        let balance_buttons = [
            owner_button(BALANCE_LABELS[0])?,
            owner_button(BALANCE_LABELS[1])?,
            owner_button(BALANCE_LABELS[2])?,
        ];
        let balance_status = label(w!("—"))?;
        let balance = BalanceControls {
            label: balance_label,
            value: balance_value,
            buttons: balance_buttons,
            status: balance_status,
            displayed: RefCell::new(("—".into(), "—".into(), Ink::Secondary)),
            targets: Cell::new([None, None, None]),
        };
        let mut groups = Vec::with_capacity(SETTING_GROUPS.len());
        for spec in &SETTING_GROUPS {
            let group_title = wide(spec.title);
            let group_label = label(PCWSTR(group_title.as_ptr()))?;
            let group_status = label(w!("Last sent: —"))?;
            let mut buttons = Vec::with_capacity(spec.settings.len());
            for &setting in spec.settings {
                buttons.push(setting_button(setting)?);
            }
            groups.push(SettingGroup {
                kind: spec.kind,
                label: group_label,
                status: group_status,
                buttons,
                settings: spec.settings,
                displayed: RefCell::new(("Last sent: —".into(), Ink::Secondary)),
            });
        }
        let groups: [SettingGroup; GROUP_COUNT] = groups
            .try_into()
            .unwrap_or_else(|_| unreachable!("SETTING_GROUPS has {GROUP_COUNT} entries"));
        let this = Self {
            hwnd,
            title,
            status,
            volume,
            value,
            slider,
            balance,
            groups,
            painter: Painter::new()?,
            palette: Cell::new(Palette::system()),
            acrylic: Cell::new(false),
            dpi: Cell::new(dpi),
            enabled_epoch: Cell::new(None),
            balance_epoch: Cell::new(None),
            settings_epoch: Cell::new(None),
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
                this.balance.label,
                this.balance.value,
                this.balance.status,
            ]
            .into_iter()
            .chain(
                this.groups
                    .iter()
                    .flat_map(|group| [group.label, group.status]),
            ) {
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
        this.apply_backdrop();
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
            (self.balance.label, layout.balance.label),
            (self.balance.value, layout.balance.value),
            (self.balance.status, layout.balance.status),
        ]
        .into_iter()
        .chain(self.balance.buttons.into_iter().zip(layout.balance.buttons))
        .chain(
            self.groups
                .iter()
                .zip(layout.groups.iter())
                .flat_map(|(group, layout)| {
                    [(group.label, layout.label), (group.status, layout.status)]
                        .into_iter()
                        .chain(
                            group
                                .buttons
                                .iter()
                                .copied()
                                .zip(layout.buttons.iter().copied()),
                        )
                }),
        ) {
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
        self.update_region(&layout, dpi);
        self.invalidate();
    }

    fn update_region(&self, layout: &Layout, dpi: u32) {
        unsafe {
            if self.acrylic.get() {
                // DWM rounds, borders and shadows the window; a region would clip the backdrop.
                let _ = SetWindowRgn(self.hwnd, None, false);
                return;
            }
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
    }

    /// Applies the palette's DWM look; falls back to the opaque look when DWM refuses Acrylic
    /// (Windows 11 before 22H2, or Windows 10).
    fn apply_backdrop(&self) {
        let palette = self.palette.get();
        let set = |attribute: DWMWINDOWATTRIBUTE, value: i32| unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                attribute,
                std::ptr::from_ref(&value).cast(),
                size_of::<i32>() as u32,
            )
        };
        let _ = set(DWMWA_USE_IMMERSIVE_DARK_MODE, palette.dark.into());
        let _ = set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
        let acrylic = palette.acrylic
            && set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0).is_ok()
            && unsafe {
                DwmExtendFrameIntoClientArea(
                    self.hwnd,
                    &MARGINS {
                        cxLeftWidth: -1,
                        cxRightWidth: -1,
                        cyTopHeight: -1,
                        cyBottomHeight: -1,
                    },
                )
            }
            .is_ok();
        if !acrylic {
            let _ = set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE.0);
            let _ = unsafe { DwmExtendFrameIntoClientArea(self.hwnd, &MARGINS::default()) };
        }
        self.acrylic.set(acrylic);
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
            self.apply_backdrop();
            let dpi = self.dpi.get();
            self.update_region(&Layout::new(dpi), dpi);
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
            let acrylic = self.acrylic.get();
            let surface = if acrylic {
                Surface::Backdrop
            } else {
                Surface::Opaque
            };
            let _ = self
                .painter
                .draw_on(surface, dc, layout.bounds, dpi, |canvas| {
                    if acrylic {
                        // The backdrop shows around the cards; DWM draws the window border.
                        canvas.clear_transparent();
                    } else {
                        canvas.clear(palette.background);
                        canvas.panel(
                            layout.bounds,
                            WINDOW_RADIUS as f32,
                            palette.background,
                            palette.border,
                        );
                    }
                    for card in [layout.volume_card, layout.balance.card]
                        .into_iter()
                        .chain(layout.groups.iter().map(|group| group.card))
                    {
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
        if !self.balance.buttons.contains(&hwnd)
            && !self
                .groups
                .iter()
                .any(|group| group.buttons.contains(&hwnd))
        {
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
        let (role, background, ink) = if hwnd == self.title {
            (TextRole::Title, palette.background, Ink::Text)
        } else if hwnd == self.status {
            (TextRole::Status, palette.background, self.displayed.get().2)
        } else if hwnd == self.value || hwnd == self.balance.value {
            (TextRole::Value, palette.card, Ink::Text)
        } else if hwnd == self.volume
            || hwnd == self.balance.label
            || self.groups.iter().any(|group| group.label == hwnd)
        {
            (TextRole::Body, palette.card, Ink::Text)
        } else if hwnd == self.balance.status {
            (
                TextRole::Status,
                palette.card,
                self.balance.displayed.borrow().2,
            )
        } else if let Some(group) = self.groups.iter().find(|group| group.status == hwnd) {
            (TextRole::Status, palette.card, group.displayed.borrow().1)
        } else {
            return;
        };
        let mut client = RECT::default();
        let mut label = [0u16; 96];
        let len = unsafe {
            if GetClientRect(hwnd, &mut client).is_err() {
                return;
            }
            GetWindowTextW(hwnd, &mut label)
        } as usize;
        // Labels outside the cards sit on the backdrop when Acrylic is on.
        let on_backdrop = self.acrylic.get() && (hwnd == self.title || hwnd == self.status);
        let surface = if on_backdrop {
            Surface::Backdrop
        } else {
            Surface::Opaque
        };
        let _ = self
            .painter
            .draw_on(surface, dc, client, self.dpi.get(), |canvas| {
                if on_backdrop {
                    canvas.clear_transparent();
                } else {
                    canvas.clear(background);
                }
                canvas.text(&label[..len], role, client, palette.ink(ink));
            });
    }

    pub fn render_settings(&self, snapshot: SettingsSnapshot) {
        let epoch = snapshot.can_set().then_some(snapshot.epoch);
        if self.settings_epoch.replace(epoch).is_some() != epoch.is_some() {
            for group in &self.groups {
                for &button in &group.buttons {
                    unsafe {
                        let _ = EnableWindow(button, epoch.is_some());
                    }
                }
            }
        }
        for group in &self.groups {
            let status = setting_status(&snapshot, group.kind);
            let changed = {
                let mut displayed = group.displayed.borrow_mut();
                if *displayed != status {
                    *displayed = status.clone();
                    true
                } else {
                    false
                }
            };
            if changed {
                set_label(group.status, &status.0);
            }
        }
    }

    pub fn command(&self, app: &App, wp: WPARAM, lp: LPARAM) {
        if (wp.0 >> 16) as u16 != BN_CLICKED as u16 || !self.visible() {
            return;
        }
        if let Some(epoch) = self.balance_epoch.get()
            && let Some(index) = self
                .balance
                .buttons
                .iter()
                .position(|&button| button.0 as isize == lp.0)
            && let Some(balance) = self.balance.targets.get()[index]
        {
            app.worker.submit_balance(epoch, balance);
            self.render(app.worker.view().volume);
            return;
        }
        if let Some(epoch) = self.settings_epoch.get()
            && let Some(setting) = self.groups.iter().find_map(|group| {
                group
                    .buttons
                    .iter()
                    .position(|&button| button.0 as isize == lp.0)
                    .map(|index| group.settings[index])
            })
        {
            app.worker.submit_setting(epoch, setting);
            self.render_settings(app.worker.view().settings);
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
        let (status, confirmed, ink) = volume_status(&snapshot);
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
        self.render_balance(snapshot);
    }

    fn render_balance(&self, snapshot: Snapshot) {
        let balance_epoch = snapshot.balance_adjustable().then_some(snapshot.epoch);
        self.balance_epoch.set(balance_epoch);
        let targets = balance_targets(&snapshot);
        let old_targets = self.balance.targets.replace(targets);
        for ((&button, old), next) in self.balance.buttons.iter().zip(old_targets).zip(targets) {
            if old.is_some() != next.is_some() {
                unsafe {
                    let _ = EnableWindow(button, next.is_some());
                }
            }
        }
        let next = balance_status(&snapshot);
        let (value_changed, status_changed, ink_changed) = {
            let mut displayed = self.balance.displayed.borrow_mut();
            let value_changed = displayed.0 != next.0;
            let status_changed = displayed.1 != next.1;
            let ink_changed = displayed.2 != next.2;
            if value_changed || status_changed || ink_changed {
                *displayed = next.clone();
            }
            (value_changed, status_changed, ink_changed)
        };
        if value_changed {
            set_label(self.balance.value, &next.0);
        }
        if status_changed {
            set_label(self.balance.status, &next.1);
        } else if ink_changed {
            unsafe {
                let _ = InvalidateRect(Some(self.balance.status), None, false);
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
            self.render(app.worker.view().volume);
        } else {
            self.render(app.worker.view().volume);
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

fn volume_status(snapshot: &Snapshot) -> (&'static str, Option<u8>, Ink) {
    match snapshot.status {
        Status::Reading => ("Reading volume…", None, Ink::Secondary),
        Status::Offline => ("DAC disconnected", None, Ink::Secondary),
        Status::Multiple => ("Connect only one DC04 Pro", None, Ink::Warning),
        Status::Unavailable => ("Unable to read DAC · Retrying", None, Ink::Warning),
        Status::Sync => ("Sync needed · Reading DAC again…", None, Ink::Warning),
        Status::Read(reading) => {
            let (status, ink) = match snapshot.balance {
                BalanceState::NeedsSync => ("Sync needed · Choose a balance", Ink::Warning),
                BalanceState::Unknown => ("Balance unknown · Choose a balance", Ink::Warning),
                BalanceState::Known(_) if !snapshot.adjustable() => {
                    ("Volume limit unverified", Ink::Warning)
                }
                BalanceState::Known(_) if snapshot.requested_balance.is_some() => {
                    ("Adjusting balance…", Ink::Secondary)
                }
                BalanceState::Known(_) if snapshot.requested.is_some() => {
                    ("Adjusting volume…", Ink::Secondary)
                }
                BalanceState::Known(_) => ("Connected via USB", Ink::Success),
            };
            (status, Some(reading.step()), ink)
        }
    }
}

fn balance_status(snapshot: &Snapshot) -> (String, String, Ink) {
    let value = if let Some(balance) = snapshot.requested_balance {
        balance.to_string()
    } else {
        match (snapshot.status, snapshot.balance) {
            (Status::Read(_), BalanceState::Known(balance)) => balance.to_string(),
            (Status::Read(_), BalanceState::Unknown | BalanceState::NeedsSync) => "Unknown".into(),
            _ => "—".into(),
        }
    };
    let (status, ink) = if let Some(balance) = snapshot.requested_balance {
        (format!("Sending {balance}…"), Ink::Secondary)
    } else {
        match (snapshot.status, snapshot.balance) {
            (Status::Read(_), BalanceState::Known(_)) => ("Read from DAC".into(), Ink::Secondary),
            (Status::Read(_), BalanceState::Unknown) => (
                "Cannot read balance · Choose Center to sync".into(),
                Ink::Warning,
            ),
            (Status::Read(_), BalanceState::NeedsSync) => (
                "Write interrupted · Choose Center to sync".into(),
                Ink::Warning,
            ),
            _ => ("—".into(), Ink::Secondary),
        }
    };
    (value, status, ink)
}

fn balance_targets(snapshot: &Snapshot) -> [Option<Balance>; 3] {
    if !snapshot.balance_adjustable() {
        return [None, None, None];
    }
    let (left, right) = match snapshot.balance {
        BalanceState::Known(balance) => (
            Balance::new(balance.offset() - 1),
            Balance::new(balance.offset() + 1),
        ),
        BalanceState::Unknown | BalanceState::NeedsSync => (None, None),
    };
    [left, Some(Balance::CENTER), right]
}

fn setting_label(setting: DacSetting) -> &'static str {
    match setting {
        DacSetting::Gain(GainLevel::Low) => "Low",
        DacSetting::Gain(GainLevel::Mid) => "Mid",
        DacSetting::Gain(GainLevel::High) => "High",
        DacSetting::OutputMode(OutputMode::Normal) => "Normal",
        DacSetting::OutputMode(OutputMode::Boost) => "Boost",
        DacSetting::Filter(DigitalFilter::Fast) => "Fast",
        DacSetting::Filter(DigitalFilter::Slow) => "Slow",
        DacSetting::Filter(DigitalFilter::LowLatencyFast) => "LD Fast",
        DacSetting::Filter(DigitalFilter::LowLatencySlow) => "LD Slow",
        DacSetting::Filter(DigitalFilter::Nos) => "NOS",
        DacSetting::EcoMode(EcoMode::Off) => "Off",
        DacSetting::EcoMode(EcoMode::On) => "On",
    }
}

fn setting_status(snapshot: &SettingsSnapshot, kind: SettingKind) -> (String, Ink) {
    let requested = snapshot.requested.filter(|setting| setting.kind() == kind);
    let last = snapshot.last_sent.get(kind);
    let has_error = matches!(snapshot.error, Some((error_kind, _)) if error_kind == kind);
    match (requested, last, snapshot.status) {
        (Some(setting), _, _) => (
            format!("Sending {}…", setting_label(setting)),
            Ink::Secondary,
        ),
        (_, Some(setting), Status::Read(_)) => (
            format!("Last sent: {}", setting_label(setting)),
            Ink::Secondary,
        ),
        (_, _, Status::Offline) if has_error => (
            format!("{} write failed · DAC disconnected", kind.name()),
            Ink::Warning,
        ),
        (_, _, Status::Read(_)) if has_error => (
            format!("{} write failed · Ready to retry", kind.name()),
            Ink::Warning,
        ),
        (_, _, _) if has_error => (
            format!("{} write failed · Waiting for DAC", kind.name()),
            Ink::Warning,
        ),
        _ => ("Last sent: —".into(), Ink::Secondary),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::LastSent;
    use ibasso_dc04_pro::dc04::VolumeReading;

    fn read_status() -> Status {
        Status::Read(VolumeReading {
            reg_10: 0x32,
            reg_11: 0x32,
        })
    }

    fn base_snapshot(status: Status) -> SettingsSnapshot {
        SettingsSnapshot {
            epoch: 1,
            status,
            requested: None,
            last_sent: LastSent::default(),
            error: None,
        }
    }

    #[test]
    fn setting_status_covers_all_six_cases_for_each_group() {
        let cases = [
            (
                SettingKind::Gain,
                DacSetting::Gain(GainLevel::Mid),
                "Mid",
                "Gain",
            ),
            (
                SettingKind::OutputMode,
                DacSetting::OutputMode(OutputMode::Boost),
                "Boost",
                "Output mode",
            ),
            (
                SettingKind::Filter,
                DacSetting::Filter(DigitalFilter::LowLatencySlow),
                "LD Slow",
                "Digital filter",
            ),
            (
                SettingKind::EcoMode,
                DacSetting::EcoMode(EcoMode::On),
                "On",
                "Eco mode",
            ),
        ];

        for (kind, setting, label, prefix) in cases {
            let mut sending = base_snapshot(read_status());
            sending.requested = Some(setting);
            assert_eq!(
                setting_status(&sending, kind),
                (format!("Sending {label}…"), Ink::Secondary)
            );

            let mut last_sent = base_snapshot(read_status());
            last_sent.last_sent.record(setting);
            assert_eq!(
                setting_status(&last_sent, kind),
                (format!("Last sent: {label}"), Ink::Secondary)
            );

            let mut err_offline = base_snapshot(Status::Offline);
            err_offline.error = Some((kind, "disconnected".into()));
            assert_eq!(
                setting_status(&err_offline, kind),
                (
                    format!("{prefix} write failed · DAC disconnected"),
                    Ink::Warning
                )
            );

            let mut err_ready = base_snapshot(read_status());
            err_ready.error = Some((kind, "failed".into()));
            assert_eq!(
                setting_status(&err_ready, kind),
                (
                    format!("{prefix} write failed · Ready to retry"),
                    Ink::Warning
                )
            );

            for waiting_status in [
                Status::Reading,
                Status::Multiple,
                Status::Unavailable,
                Status::Sync,
            ] {
                let mut err_waiting = base_snapshot(waiting_status);
                err_waiting.error = Some((kind, "failed".into()));
                assert_eq!(
                    setting_status(&err_waiting, kind),
                    (
                        format!("{prefix} write failed · Waiting for DAC"),
                        Ink::Warning
                    )
                );
            }

            let empty = base_snapshot(read_status());
            assert_eq!(
                setting_status(&empty, kind),
                ("Last sent: —".into(), Ink::Secondary)
            );
        }
    }

    #[test]
    fn sending_output_mode_preserves_gain_last_sent() {
        let mut snapshot = base_snapshot(read_status());
        snapshot.requested = Some(DacSetting::OutputMode(OutputMode::Boost));
        snapshot.last_sent.record(DacSetting::Gain(GainLevel::High));
        snapshot
            .last_sent
            .record(DacSetting::OutputMode(OutputMode::Normal));
        snapshot
            .last_sent
            .record(DacSetting::Filter(DigitalFilter::Nos));

        assert_eq!(
            setting_status(&snapshot, SettingKind::Gain),
            ("Last sent: High".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&snapshot, SettingKind::OutputMode),
            ("Sending Boost…".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&snapshot, SettingKind::Filter),
            ("Last sent: NOS".into(), Ink::Secondary)
        );
    }

    #[test]
    fn error_in_one_group_does_not_leak_to_other_groups() {
        let mut snapshot = base_snapshot(read_status());
        snapshot.last_sent.record(DacSetting::Gain(GainLevel::Low));
        snapshot.error = Some((SettingKind::OutputMode, "io error".into()));

        assert_eq!(
            setting_status(&snapshot, SettingKind::Gain),
            ("Last sent: Low".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&snapshot, SettingKind::OutputMode),
            (
                "Output mode write failed · Ready to retry".into(),
                Ink::Warning
            )
        );
        assert_eq!(
            setting_status(&snapshot, SettingKind::Filter),
            ("Last sent: —".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&snapshot, SettingKind::EcoMode),
            ("Last sent: —".into(), Ink::Secondary)
        );

        let mut eco_error = base_snapshot(read_status());
        eco_error.last_sent.record(DacSetting::Gain(GainLevel::Low));
        eco_error
            .last_sent
            .record(DacSetting::OutputMode(OutputMode::Boost));
        eco_error
            .last_sent
            .record(DacSetting::Filter(DigitalFilter::Fast));
        eco_error.error = Some((SettingKind::EcoMode, "io error".into()));

        assert_eq!(
            setting_status(&eco_error, SettingKind::Gain),
            ("Last sent: Low".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&eco_error, SettingKind::OutputMode),
            ("Last sent: Boost".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&eco_error, SettingKind::Filter),
            ("Last sent: Fast".into(), Ink::Secondary)
        );
        assert_eq!(
            setting_status(&eco_error, SettingKind::EcoMode),
            (
                "Eco mode write failed · Ready to retry".into(),
                Ink::Warning
            )
        );
    }

    fn volume_snapshot(status: Status, balance: BalanceState) -> Snapshot {
        Snapshot {
            epoch: 1,
            status,
            requested: None,
            balance,
            requested_balance: None,
        }
    }

    #[test]
    fn balance_status_covers_all_cases() {
        let mut requested = volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        requested.requested_balance = Balance::new(-3);
        assert_eq!(
            balance_status(&requested),
            ("L3".into(), "Sending L3…".into(), Ink::Secondary)
        );

        let known_center = volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        assert_eq!(
            balance_status(&known_center),
            ("Center".into(), "Read from DAC".into(), Ink::Secondary)
        );

        let known_right =
            volume_snapshot(read_status(), BalanceState::Known(Balance::new(3).unwrap()));
        assert_eq!(
            balance_status(&known_right),
            ("R3".into(), "Read from DAC".into(), Ink::Secondary)
        );

        let unknown = volume_snapshot(read_status(), BalanceState::Unknown);
        assert_eq!(
            balance_status(&unknown),
            (
                "Unknown".into(),
                "Cannot read balance · Choose Center to sync".into(),
                Ink::Warning
            )
        );

        let needs_sync = volume_snapshot(read_status(), BalanceState::NeedsSync);
        assert_eq!(
            balance_status(&needs_sync),
            (
                "Unknown".into(),
                "Write interrupted · Choose Center to sync".into(),
                Ink::Warning
            )
        );

        for status in [
            Status::Offline,
            Status::Reading,
            Status::Multiple,
            Status::Unavailable,
            Status::Sync,
        ] {
            let offline = volume_snapshot(status, BalanceState::Unknown);
            assert_eq!(
                balance_status(&offline),
                ("—".into(), "—".into(), Ink::Secondary)
            );
        }
    }

    #[test]
    fn balance_targets_enables_and_computes_expected_buttons() {
        let l10 = volume_snapshot(
            read_status(),
            BalanceState::Known(Balance::new(-10).unwrap()),
        );
        assert_eq!(
            balance_targets(&l10),
            [None, Some(Balance::CENTER), Balance::new(-9)]
        );

        let r10 = volume_snapshot(
            read_status(),
            BalanceState::Known(Balance::new(10).unwrap()),
        );
        assert_eq!(
            balance_targets(&r10),
            [Balance::new(9), Some(Balance::CENTER), None]
        );

        let unknown = volume_snapshot(read_status(), BalanceState::Unknown);
        assert_eq!(
            balance_targets(&unknown),
            [None, Some(Balance::CENTER), None]
        );

        let needs_sync = volume_snapshot(read_status(), BalanceState::NeedsSync);
        assert_eq!(
            balance_targets(&needs_sync),
            [None, Some(Balance::CENTER), None]
        );

        let mut sending = volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        sending.requested_balance = Balance::new(1);
        assert_eq!(balance_targets(&sending), [None, None, None]);

        let offline = volume_snapshot(Status::Offline, BalanceState::Unknown);
        assert_eq!(balance_targets(&offline), [None, None, None]);

        let r3 = volume_snapshot(read_status(), BalanceState::Known(Balance::new(3).unwrap()));
        assert_eq!(
            balance_targets(&r3),
            [Balance::new(2), Some(Balance::CENTER), Balance::new(4)]
        );
    }

    #[test]
    fn volume_status_covers_all_read_branches() {
        let step = match read_status() {
            Status::Read(reading) => reading.step(),
            _ => unreachable!(),
        };

        let needs_sync = volume_snapshot(read_status(), BalanceState::NeedsSync);
        assert_eq!(
            volume_status(&needs_sync),
            ("Sync needed · Choose a balance", Some(step), Ink::Warning)
        );

        let unknown = volume_snapshot(read_status(), BalanceState::Unknown);
        assert_eq!(
            volume_status(&unknown),
            (
                "Balance unknown · Choose a balance",
                Some(step),
                Ink::Warning
            )
        );

        let max_step = Status::Read(VolumeReading::for_levels(100, Balance::CENTER));
        let limit_unverified = volume_snapshot(max_step, BalanceState::Known(Balance::CENTER));
        assert_eq!(
            volume_status(&limit_unverified),
            ("Volume limit unverified", Some(100), Ink::Warning)
        );

        let mut adjusting_balance =
            volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        adjusting_balance.requested_balance = Balance::new(-1);
        assert_eq!(
            volume_status(&adjusting_balance),
            ("Adjusting balance…", Some(step), Ink::Secondary)
        );

        let mut adjusting_volume =
            volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        adjusting_volume.requested = Some(30);
        assert_eq!(
            volume_status(&adjusting_volume),
            ("Adjusting volume…", Some(step), Ink::Secondary)
        );

        let connected = volume_snapshot(read_status(), BalanceState::Known(Balance::CENTER));
        assert_eq!(
            volume_status(&connected),
            ("Connected via USB", Some(step), Ink::Success)
        );
    }

    #[test]
    fn layout_geometry_at_96_and_144_dpi() {
        for dpi in [96, 144] {
            let layout = Layout::new(dpi);
            assert_eq!(layout.bounds.right, px(360, dpi));

            let cards = [
                layout.volume_card,
                layout.balance.card,
                layout.groups[0].card,
                layout.groups[1].card,
                layout.groups[2].card,
                layout.groups[3].card,
            ];
            for card in cards {
                assert!(card.left < card.right);
                assert!(card.top < card.bottom);
                assert!(layout.bounds.left <= card.left && card.right <= layout.bounds.right);
                assert!(layout.bounds.top <= card.top && card.bottom <= layout.bounds.bottom);
            }
            for pair in cards.windows(2) {
                assert!(
                    pair[0].bottom < pair[1].top,
                    "cards overlap at {dpi} DPI: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            }

            let balance = &layout.balance;
            assert!(
                balance.card.left <= balance.label.left
                    && balance.label.right <= balance.value.left
                    && balance.value.right <= balance.card.right
            );
            assert!(
                balance.card.top <= balance.label.top
                    && balance.label.bottom <= balance.card.bottom
            );
            assert!(
                balance.card.top <= balance.value.top
                    && balance.value.bottom <= balance.card.bottom
            );
            assert!(
                balance.card.left <= balance.status.left
                    && balance.status.right <= balance.card.right
            );
            assert!(
                balance.card.top <= balance.status.top
                    && balance.status.bottom <= balance.card.bottom
            );
            for button in &balance.buttons {
                assert!(button.left < button.right);
                assert!(button.top < button.bottom);
                assert!(balance.card.left <= button.left && button.right <= balance.card.right);
                assert!(balance.card.top <= button.top && button.bottom <= balance.card.bottom);
                assert!(balance.label.bottom <= button.top);
                assert!(button.bottom <= balance.status.top);
            }
            for pair in balance.buttons.windows(2) {
                assert!(
                    pair[0].right < pair[1].left,
                    "balance buttons overlap at {dpi} DPI: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            }

            for (group, spec) in layout.groups.iter().zip(SETTING_GROUPS.iter()) {
                assert_eq!(group.buttons.len(), spec.settings.len());
                assert!(
                    group.card.left <= group.label.left && group.label.right <= group.card.right
                );
                assert!(
                    group.card.top <= group.label.top && group.label.bottom <= group.card.bottom
                );
                assert!(
                    group.card.left <= group.status.left && group.status.right <= group.card.right
                );
                assert!(
                    group.card.top <= group.status.top && group.status.bottom <= group.card.bottom
                );

                for button in &group.buttons {
                    assert!(button.left < button.right);
                    assert!(button.top < button.bottom);
                    assert!(group.card.left <= button.left && button.right <= group.card.right);
                    assert!(group.card.top <= button.top && button.bottom <= group.card.bottom);
                    assert!(group.label.bottom <= button.top);
                    assert!(button.bottom <= group.status.top);
                }
                for pair in group.buttons.windows(2) {
                    assert!(
                        pair[0].right < pair[1].left,
                        "buttons overlap at {dpi} DPI: {:?} vs {:?}",
                        pair[0],
                        pair[1]
                    );
                }
            }

            let last_card = layout.groups[3].card;
            assert!(last_card.bottom < layout.bounds.bottom);
            assert!(layout.bounds.bottom <= px(672, dpi));
        }
    }

    #[test]
    fn setting_groups_include_eco_mode_and_match_kinds() {
        assert_eq!(SETTING_GROUPS[3].kind, SettingKind::EcoMode);
        assert_eq!(
            SETTING_GROUPS[3].settings,
            &[
                DacSetting::EcoMode(EcoMode::Off),
                DacSetting::EcoMode(EcoMode::On),
            ]
        );
        for spec in &SETTING_GROUPS {
            for &setting in spec.settings {
                assert_eq!(setting.kind(), spec.kind);
            }
        }
    }
}
