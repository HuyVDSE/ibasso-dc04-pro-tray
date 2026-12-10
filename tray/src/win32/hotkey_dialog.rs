use super::{
    App, app,
    hotkeys::{Registration, SetKeysError},
    wide,
};
use crate::hotkey::{HOTKEYF_ALT, HOTKEYF_CONTROL, Hotkey};
use std::{cell::RefCell, mem::size_of};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::*,
            HiDpi::{
                AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
                SystemParametersInfoForDpi,
            },
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("IbassoDc04ProTrayHotkeyDialog");
const DIALOG_TITLE: PCWSTR = w!("Volume Hotkeys");

const ID_SAVE: i32 = IDOK.0;
const ID_CANCEL: i32 = IDCANCEL.0;
const ID_RESET: i32 = 100;
const ID_UP_HOTKEY: i32 = 101;
const ID_DOWN_HOTKEY: i32 = 102;

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_DLGMODALFRAME;

const CLIENT_WIDTH_DIP: i32 = 340;
const CLIENT_HEIGHT_DIP: i32 = 136;

struct DialogFont {
    handle: HFONT,
    owned: bool,
}

impl Drop for DialogFont {
    fn drop(&mut self) {
        if self.owned && !self.handle.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.handle.0));
            }
        }
    }
}

struct Controls {
    up_label: HWND,
    up_ctrl: HWND,
    down_label: HWND,
    down_ctrl: HWND,
    reset_btn: HWND,
    save_btn: HWND,
    cancel_btn: HWND,
}

impl Controls {
    fn all(&self) -> [HWND; 7] {
        [
            self.up_label,
            self.up_ctrl,
            self.down_label,
            self.down_ctrl,
            self.reset_btn,
            self.save_btn,
            self.cancel_btn,
        ]
    }
}

struct DialogState {
    hwnd: HWND,
    controls: Controls,
    font: DialogFont,
}

pub struct HotkeyDialog {
    module: HINSTANCE,
    state: RefCell<Option<DialogState>>,
}

impl HotkeyDialog {
    pub fn new(module: HINSTANCE) -> windows::core::Result<Self> {
        unsafe {
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as _),
                lpszClassName: CLASS,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_thread());
            }
        }
        Ok(Self {
            module,
            state: RefCell::new(None),
        })
    }

    pub fn open(&self, app: &App) {
        if let Some(hwnd) = self.hwnd() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return;
        }

        let (work, dpi) = cursor_monitor();
        let (outer_w, outer_h) = outer_size(dpi);
        let bounds = center_in(work, outer_w, outer_h);

        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                EX_STYLE,
                CLASS,
                DIALOG_TITLE,
                STYLE,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                None,
                None,
                Some(self.module),
                None,
            )
        }) else {
            return;
        };

        let Ok(controls) = create_controls(hwnd, self.module) else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };

        let font = create_dialog_font(dpi);
        apply_font(&controls, font.handle);
        apply_layout(&controls, dpi);

        let config = app.hotkeys.state().config;
        set_control_hotkey(controls.up_ctrl, config.up);
        set_control_hotkey(controls.down_ctrl, config.down);

        let up_ctrl = controls.up_ctrl;
        *self.state.borrow_mut() = Some(DialogState {
            hwnd,
            controls,
            font,
        });

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(up_ctrl));
        }
    }

    pub fn close(&self) {
        if let Some(hwnd) = self.hwnd() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    pub fn handle_message(&self, message: &MSG) -> bool {
        let Some(hwnd) = self.hwnd() else {
            return false;
        };
        unsafe { IsDialogMessageW(hwnd, message).as_bool() }
    }

    fn hwnd(&self) -> Option<HWND> {
        let hwnd = self.state.borrow().as_ref().map(|s| s.hwnd)?;
        if unsafe { IsWindow(Some(hwnd)).as_bool() } {
            Some(hwnd)
        } else {
            None
        }
    }

    fn on_command(&self, app: &App, hwnd: HWND, wp: WPARAM) {
        let id = (wp.0 & 0xFFFF) as u16 as i32;
        let code = ((wp.0 >> 16) & 0xFFFF) as u16 as u32;
        if code != BN_CLICKED {
            return;
        }
        match id {
            ID_RESET => {
                let pair = self
                    .state
                    .borrow()
                    .as_ref()
                    .map(|s| (s.controls.up_ctrl, s.controls.down_ctrl));
                if let Some((up_ctrl, down_ctrl)) = pair {
                    set_control_hotkey(up_ctrl, Hotkey::VOLUME_UP_DEFAULT);
                    set_control_hotkey(down_ctrl, Hotkey::VOLUME_DOWN_DEFAULT);
                }
            }
            ID_CANCEL => unsafe {
                let _ = DestroyWindow(hwnd);
            },
            ID_SAVE => {
                let pair = self
                    .state
                    .borrow()
                    .as_ref()
                    .map(|s| (s.controls.up_ctrl, s.controls.down_ctrl));
                let Some((up_ctrl, down_ctrl)) = pair else {
                    return;
                };
                let up_raw = get_control_hotkey(up_ctrl);
                let down_raw = get_control_hotkey(down_ctrl);
                let (up, down) = match validate_hotkeys(up_raw, down_raw) {
                    Ok(pair) => pair,
                    Err(message) => {
                        show_dialog_message(hwnd, message, MB_OK | MB_ICONWARNING);
                        return;
                    }
                };
                match app.hotkeys.set_keys(up, down) {
                    Ok(()) => unsafe {
                        let _ = DestroyWindow(hwnd);
                    },
                    Err(SetKeysError::Conflict(conflicts)) => {
                        let message = format_conflicts(&conflicts);
                        show_dialog_message(hwnd, &message, MB_OK | MB_ICONWARNING);
                    }
                    Err(SetKeysError::Save(error)) => {
                        let message = format!("Could not save the hotkeys.\n{error}");
                        show_dialog_message(hwnd, &message, MB_OK | MB_ICONERROR);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_dpi_changed(&self, hwnd: HWND, dpi: u32, lp: LPARAM) {
        let dpi = if dpi == 0 { 96 } else { dpi };
        let suggested = unsafe { *(lp.0 as *const RECT) };
        let (outer_w, outer_h) = outer_size(dpi);
        let new_font = create_dialog_font(dpi);
        {
            let mut slot = self.state.borrow_mut();
            if let Some(state) = slot.as_mut() {
                apply_font(&state.controls, new_font.handle);
                apply_layout(&state.controls, dpi);
                state.font = new_font;
            }
        }
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                outer_w,
                outer_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn on_destroy(&self) {
        *self.state.borrow_mut() = None;
    }
}

impl Drop for HotkeyDialog {
    fn drop(&mut self) {
        self.close();
    }
}

fn create_controls(parent: HWND, module: HINSTANCE) -> windows::core::Result<Controls> {
    unsafe {
        let up_label = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Volume up"),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(module),
            None,
        )?;
        let up_ctrl = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            HOTKEY_CLASSW,
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(ID_UP_HOTKEY as _)),
            Some(module),
            None,
        )?;
        let down_label = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Volume down"),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(module),
            None,
        )?;
        let down_ctrl = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            HOTKEY_CLASSW,
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(ID_DOWN_HOTKEY as _)),
            Some(module),
            None,
        )?;
        let reset_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Reset to defaults"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(ID_RESET as _)),
            Some(module),
            None,
        )?;
        let save_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Save"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(ID_SAVE as _)),
            Some(module),
            None,
        )?;
        let cancel_btn = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Cancel"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(ID_CANCEL as _)),
            Some(module),
            None,
        )?;

        let invalid = WPARAM((HKCOMB_NONE | HKCOMB_S) as usize);
        let fallback = LPARAM((HOTKEYF_CONTROL | HOTKEYF_ALT) as isize);
        SendMessageW(up_ctrl, HKM_SETRULES, Some(invalid), Some(fallback));
        SendMessageW(down_ctrl, HKM_SETRULES, Some(invalid), Some(fallback));

        Ok(Controls {
            up_label,
            up_ctrl,
            down_label,
            down_ctrl,
            reset_btn,
            save_btn,
            cancel_btn,
        })
    }
}

fn apply_font(controls: &Controls, font: HFONT) {
    for child in controls.all() {
        unsafe {
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }
}

fn apply_layout(controls: &Controls, dpi: u32) {
    let place = |hwnd: HWND, x: i32, y: i32, w: i32, h: i32| unsafe {
        let _ = MoveWindow(hwnd, px(x, dpi), px(y, dpi), px(w, dpi), px(h, dpi), true);
    };
    place(controls.up_label, 16, 19, 90, 20);
    place(controls.up_ctrl, 114, 16, 210, 24);
    place(controls.down_label, 16, 55, 90, 20);
    place(controls.down_ctrl, 114, 52, 210, 24);
    place(controls.reset_btn, 16, 94, 122, 26);
    place(controls.save_btn, 160, 94, 78, 26);
    place(controls.cancel_btn, 246, 94, 78, 26);
}

fn create_dialog_font(dpi: u32) -> DialogFont {
    unsafe {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(std::ptr::from_mut(&mut metrics).cast()),
            0,
            dpi,
        )
        .is_ok()
        {
            let font = CreateFontIndirectW(&metrics.lfMessageFont);
            if !font.is_invalid() {
                return DialogFont {
                    handle: font,
                    owned: true,
                };
            }
        }
        DialogFont {
            handle: HFONT(GetStockObject(DEFAULT_GUI_FONT).0),
            owned: false,
        }
    }
}

fn set_control_hotkey(ctrl: HWND, hotkey: Hotkey) {
    unsafe {
        SendMessageW(
            ctrl,
            HKM_SETHOTKEY,
            Some(WPARAM(usize::from(hotkey.to_hotkey_control()))),
            Some(LPARAM(0)),
        );
    }
}

fn get_control_hotkey(ctrl: HWND) -> u16 {
    let result = unsafe { SendMessageW(ctrl, HKM_GETHOTKEY, None, None) };
    (result.0 & 0xFFFF) as u16
}

fn show_dialog_message(hwnd: HWND, text: &str, flags: MESSAGEBOX_STYLE) {
    let body = wide(text);
    unsafe {
        MessageBoxW(Some(hwnd), PCWSTR(body.as_ptr()), DIALOG_TITLE, flags);
    }
}

fn outer_size(dpi: u32) -> (i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: px(CLIENT_WIDTH_DIP, dpi),
        bottom: px(CLIENT_HEIGHT_DIP, dpi),
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut rect, STYLE, false, EX_STYLE, dpi);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn center_in(work: RECT, width: i32, height: i32) -> RECT {
    let work_w = (work.right - work.left).max(0);
    let work_h = (work.bottom - work.top).max(0);
    let left = work.left + ((work_w - width) / 2).max(0);
    let top = work.top + ((work_h - height) / 2).max(0);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn cursor_monitor() -> (RECT, u32) {
    unsafe {
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x != 0
        {
            dpi_x
        } else {
            let desktop_dpi = GetDpiForWindow(GetDesktopWindow());
            if desktop_dpi == 0 { 96 } else { desktop_dpi }
        };
        (work, dpi)
    }
}

fn px(dip: i32, dpi: u32) -> i32 {
    (dip * dpi as i32 + 48) / 96
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(app) = app() {
        match msg {
            WM_COMMAND => {
                app.hotkey_dialog.on_command(&app, hwnd, wp);
                return LRESULT(0);
            }
            DM_GETDEFID => {
                return LRESULT(((DC_HASDEFID as isize) << 16) | (ID_SAVE as isize));
            }
            WM_DPICHANGED => {
                app.hotkey_dialog
                    .on_dpi_changed(hwnd, wp.0 as u16 as u32, lp);
                return LRESULT(0);
            }
            WM_CLOSE => unsafe {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            },
            WM_DESTROY => {
                app.hotkey_dialog.on_destroy();
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn validate_hotkeys(up_raw: u16, down_raw: u16) -> Result<(Hotkey, Hotkey), &'static str> {
    let up_candidate = Hotkey::from_hotkey_control(up_raw);
    let Some(up) = Hotkey::from_dword(up_candidate.to_dword()) else {
        return Err("Choose a key with Ctrl, Alt or Shift for volume up.");
    };
    let down_candidate = Hotkey::from_hotkey_control(down_raw);
    let Some(down) = Hotkey::from_dword(down_candidate.to_dword()) else {
        return Err("Choose a key with Ctrl, Alt or Shift for volume down.");
    };
    if up == down {
        return Err("Volume up and volume down need different keys.");
    }
    Ok((up, down))
}

fn format_conflicts(conflicts: &[(Hotkey, Registration)]) -> String {
    conflicts
        .iter()
        .filter_map(|(hotkey, registration)| match registration {
            Registration::InUse => Some(format!("{hotkey} is already used by another app.")),
            Registration::Failed(_) => Some(format!("{hotkey} could not be registered.")),
            Registration::Registered => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};

    #[test]
    fn validate_hotkeys_rejects_empty_unmodified_and_duplicate() {
        let valid_up = Hotkey::VOLUME_UP_DEFAULT.to_hotkey_control();
        let valid_down = Hotkey::VOLUME_DOWN_DEFAULT.to_hotkey_control();

        assert_eq!(
            validate_hotkeys(0, valid_down),
            Err("Choose a key with Ctrl, Alt or Shift for volume up.")
        );
        assert_eq!(
            validate_hotkeys(valid_up, 0),
            Err("Choose a key with Ctrl, Alt or Shift for volume down.")
        );
        // Key with no modifier (e.g. 'A' = 0x0041)
        assert_eq!(
            validate_hotkeys(0x0041, valid_down),
            Err("Choose a key with Ctrl, Alt or Shift for volume up.")
        );
        assert_eq!(
            validate_hotkeys(valid_up, 0x0041),
            Err("Choose a key with Ctrl, Alt or Shift for volume down.")
        );
        // Duplicate
        assert_eq!(
            validate_hotkeys(valid_up, valid_up),
            Err("Volume up and volume down need different keys.")
        );
        // Valid pair
        assert_eq!(
            validate_hotkeys(valid_up, valid_down),
            Ok((Hotkey::VOLUME_UP_DEFAULT, Hotkey::VOLUME_DOWN_DEFAULT))
        );
    }

    #[test]
    fn format_conflicts_formats_in_use_and_failed_lines() {
        let up = Hotkey::VOLUME_UP_DEFAULT;
        let down = Hotkey {
            modifiers: MOD_CONTROL | MOD_SHIFT,
            vk: 0x7B,
        };
        assert_eq!(
            format_conflicts(&[(up, Registration::InUse)]),
            "Ctrl+Alt+Up is already used by another app."
        );
        assert_eq!(
            format_conflicts(&[
                (up, Registration::InUse),
                (down, Registration::Failed("access denied".into())),
            ]),
            "Ctrl+Alt+Up is already used by another app.\nCtrl+Shift+F12 could not be registered."
        );
        assert_eq!(
            format_conflicts(&[(
                Hotkey {
                    modifiers: MOD_ALT,
                    vk: b'K' as u16,
                },
                Registration::Registered,
            )]),
            ""
        );
    }
}
