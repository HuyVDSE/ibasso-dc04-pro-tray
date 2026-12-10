use super::{App, TRAY, hotkeys, point, show_error, startup, wide};
use crate::worker::{BalanceState, Snapshot, Status};
use ibasso_dc04_pro::dc04::Balance;
use std::{cell::Cell, fmt::Write, mem::size_of};
use windows::{
    Win32::{
        Foundation::*,
        UI::{
            Controls::{LIM_SMALL, LoadIconMetric},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const ICON_ID: u32 = 1;
const RESCAN: usize = 1;
const EXIT: usize = 2;
const STARTUP: usize = 3;
const REMOVE_OLD_STARTUP: usize = 4;
const HID_ERROR: usize = 5;
const DAC_SETTINGS: usize = 6;
const VOLUME_HOTKEYS: usize = 7;
const CHANGE_HOTKEYS: usize = 8;

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    added: Cell<bool>,
    tooltip: Cell<Snapshot>,
}

impl Tray {
    pub fn new(hwnd: HWND, module: HINSTANCE) -> windows::core::Result<Self> {
        // MAKEINTRESOURCEW(1): the icon group in assets/tray.rc.
        let resource = PCWSTR(std::ptr::without_provenance(1));
        Ok(Self {
            hwnd,
            icon: unsafe { LoadIconMetric(Some(module), resource, LIM_SMALL)? },
            added: Cell::new(false),
            tooltip: Cell::new(Snapshot {
                epoch: 0,
                status: Status::Reading,
                requested: None,
                balance: BalanceState::Unknown,
                requested_balance: None,
            }),
        })
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        }
    }

    fn tip(&self, data: &mut NOTIFYICONDATAW) {
        let tip = tooltip_text(self.tooltip.get());
        for (slot, value) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
            *slot = value;
        }
    }

    pub fn add(&self) -> bool {
        if self.added.get() {
            return true;
        }
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = TRAY;
        data.hIcon = self.icon;
        self.tip(&mut data);
        unsafe {
            self.added.set(Shell_NotifyIconW(NIM_ADD, &data).as_bool());
            if self.added.get() {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                if !Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool() {
                    self.remove();
                }
            }
        }
        self.added.get()
    }

    pub fn remove(&self) {
        if self.added.replace(false) {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
        }
    }

    pub fn update(&self, snapshot: Snapshot) {
        let previous = self.tooltip.replace(snapshot);
        if (previous.status, previous.balance) != (snapshot.status, snapshot.balance)
            && self.added.get()
        {
            let mut data = self.data();
            data.uFlags = NIF_TIP | NIF_SHOWTIP;
            self.tip(&mut data);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
    }

    fn anchor(&self, fallback: POINT) -> RECT {
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        };
        if let Ok(rect) = unsafe { Shell_NotifyIconGetRect(&ident) }
            && rect.right > rect.left
        {
            rect
        } else {
            let mut cursor = fallback;
            if fallback == (POINT { x: -1, y: -1 }) {
                unsafe {
                    let _ = GetCursorPos(&mut cursor);
                }
            }
            RECT {
                left: cursor.x,
                top: cursor.y,
                right: cursor.x + 1,
                bottom: cursor.y + 1,
            }
        }
    }

    pub fn event(&self, app: &App, wp: WPARAM, lp: LPARAM) {
        if (lp.0 >> 16) as u16 != ICON_ID as u16 {
            return;
        }
        let cursor = point(wp.0 as isize);
        match lp.0 as u16 as u32 {
            WM_LBUTTONUP | NIN_SELECT | NIN_KEYSELECT => {
                if !app.popup.visible() {
                    app.show(self.anchor(cursor));
                }
            }
            WM_CONTEXTMENU => {
                app.hide();
                self.menu(app, cursor);
            }
            _ => {}
        }
    }

    fn menu(&self, app: &App, cursor: POINT) {
        let anchor = self.anchor(cursor);
        let startup = startup::Startup::current_exe()
            .and_then(|setting| setting.state().map(|state| (setting, state)));
        let view = app.worker.view();
        let hid_error = view
            .last_error
            .or_else(|| view.settings.error.map(|(_, detail)| detail));
        let version = wide(concat!("iBasso DC04 Pro Tray v", env!("CARGO_PKG_VERSION")));
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(version.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, DAC_SETTINGS, w!("DAC Settings"));
            let _ = AppendMenuW(menu, MF_STRING, RESCAN, w!("Rescan DAC"));
            let hotkey_state = app.hotkeys.state();
            let hotkey_label = wide(&format!(
                "Volume Hotkeys ({} / {})",
                hotkey_state.config.up, hotkey_state.config.down
            ));
            let hotkey_flag = if hotkey_state.config.enabled {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING | hotkey_flag,
                VOLUME_HOTKEYS,
                PCWSTR(hotkey_label.as_ptr()),
            );
            if hotkey_state.config.enabled {
                for (key, status) in [
                    (hotkey_state.config.up, &hotkey_state.up),
                    (hotkey_state.config.down, &hotkey_state.down),
                ] {
                    let note = match status {
                        Some(hotkeys::Registration::InUse) => {
                            Some(format!("{key} is used by another app"))
                        }
                        Some(hotkeys::Registration::Failed(_)) => {
                            Some(format!("{key} could not be registered"))
                        }
                        _ => None,
                    };
                    if let Some(note) = note {
                        let text = wide(&note);
                        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(text.as_ptr()));
                    }
                }
            }
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CHANGE_HOTKEYS,
                w!("Change Hotkeys\u{2026}"),
            );
            if hid_error.is_some() {
                let _ = AppendMenuW(menu, MF_STRING, HID_ERROR, w!("DAC Error Details"));
            }
            let (flag, label) = match &startup {
                Ok((_, startup::State::Current)) => (MF_CHECKED, w!("Start with Windows")),
                Ok((_, startup::State::Other)) => {
                    (MF_UNCHECKED, w!("Start with Windows (update path)"))
                }
                Ok((_, startup::State::Off)) => (MF_UNCHECKED, w!("Start with Windows")),
                Err(_) => (
                    MF_UNCHECKED,
                    w!("Start with Windows (settings unavailable)"),
                ),
            };
            let _ = AppendMenuW(menu, MF_STRING | flag, STARTUP, label);
            if matches!(startup, Ok((_, startup::State::Other))) {
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    REMOVE_OLD_STARTUP,
                    w!("Remove old startup entry"),
                );
            }
            let _ = AppendMenuW(menu, MF_STRING, EXIT, w!("Exit"));
            let _ = SetForegroundWindow(self.hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                anchor.left,
                anchor.top,
                Some(0),
                self.hwnd,
                None,
            )
            .0 as usize;
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            if !matches!(selected, DAC_SETTINGS | CHANGE_HOTKEYS) {
                let _ = Shell_NotifyIconW(NIM_SETFOCUS, &self.data());
            }
            match selected {
                DAC_SETTINGS => app.show(anchor),
                RESCAN => app.rescan(),
                CHANGE_HOTKEYS => app.open_hotkey_dialog(),
                VOLUME_HOTKEYS => {
                    let enable = !hotkey_state.config.enabled;
                    if let Err(error) = app.hotkeys.set_enabled(enable) {
                        show_error(&format!("Could not update the hotkey setting.\n{error}"));
                    } else if enable {
                        let state = app.hotkeys.state();
                        let conflicts: Vec<String> = [
                            (state.config.up, &state.up),
                            (state.config.down, &state.down),
                        ]
                        .into_iter()
                        .filter_map(|(key, status)| match status {
                            Some(hotkeys::Registration::InUse) => {
                                Some(format!("{key} is already used by another app."))
                            }
                            _ => None,
                        })
                        .collect();
                        if !conflicts.is_empty() {
                            show_error(&conflicts.join("\n"));
                        }
                    }
                }
                HID_ERROR => {
                    if let Some(error) = hid_error {
                        let body = wide(&error);
                        MessageBoxW(
                            Some(self.hwnd),
                            PCWSTR(body.as_ptr()),
                            w!("DAC Error Details"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
                STARTUP | REMOVE_OLD_STARTUP => {
                    let result = startup.and_then(|(setting, state)| {
                        if selected == REMOVE_OLD_STARTUP || state == startup::State::Current {
                            setting.disable()
                        } else {
                            setting.enable()
                        }
                    });
                    if let Err(error) = result {
                        show_error(&format!(
                            "Could not update the Windows startup setting.\n{error}"
                        ));
                    }
                }
                EXIT => {
                    let _ = DestroyWindow(self.hwnd);
                }
                _ => {}
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        unsafe {
            let _ = DestroyIcon(self.icon);
        }
    }
}

fn tooltip_text(snapshot: Snapshot) -> String {
    match snapshot.status {
        Status::Read(reading) => {
            let mut tip = format!("iBasso DC04 Pro · {}/100", reading.step());
            if let BalanceState::Known(balance) = snapshot.balance
                && balance != Balance::CENTER
            {
                let _ = write!(tip, " · {balance}");
            }
            if !snapshot.adjustable() {
                tip.push_str(" · Volume locked");
            }
            tip
        }
        status => format!(
            "iBasso DC04 Pro · {}",
            match status {
                Status::Offline => "DAC disconnected",
                Status::Multiple => "Connect only one DAC",
                Status::Unavailable => "Unable to read DAC",
                Status::Sync => "Sync needed",
                _ => "Reading…",
            }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibasso_dc04_pro::dc04::VolumeReading;

    fn snapshot(status: Status, balance: BalanceState) -> Snapshot {
        Snapshot {
            epoch: 1,
            status,
            requested: None,
            balance,
            requested_balance: None,
        }
    }

    #[test]
    fn tooltip_text_formats_centered_balanced_locked_and_offline() {
        let centered = snapshot(
            Status::Read(VolumeReading::for_levels(30, Balance::CENTER)),
            BalanceState::Known(Balance::CENTER),
        );
        assert_eq!(tooltip_text(centered), "iBasso DC04 Pro · 30/100");

        let l3 = Balance::new(-3).unwrap();
        let balanced = snapshot(
            Status::Read(VolumeReading::for_levels(30, l3)),
            BalanceState::Known(l3),
        );
        assert_eq!(tooltip_text(balanced), "iBasso DC04 Pro · 30/100 · L3");

        let locked_unknown = snapshot(
            Status::Read(VolumeReading {
                reg_10: 0x00,
                reg_11: 0x05,
            }),
            BalanceState::Unknown,
        );
        assert_eq!(
            tooltip_text(locked_unknown),
            "iBasso DC04 Pro · 95/100 · Volume locked"
        );

        let locked_edge = snapshot(
            Status::Read(VolumeReading::for_levels(100, l3)),
            BalanceState::Known(l3),
        );
        assert_eq!(
            tooltip_text(locked_edge),
            "iBasso DC04 Pro · 100/100 · L3 · Volume locked"
        );

        let offline = snapshot(Status::Offline, BalanceState::Unknown);
        assert_eq!(tooltip_text(offline), "iBasso DC04 Pro · DAC disconnected");
    }
}
