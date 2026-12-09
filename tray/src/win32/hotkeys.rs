use crate::hotkey::{Hotkey, HotkeyConfig};
use std::{cell::RefCell, mem::size_of};
use windows::{
    Win32::{
        Foundation::*,
        System::Registry::*,
        UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey},
    },
    core::{PCWSTR, Result, w},
};

const KEY_PATH: PCWSTR = w!("Software\\IbassoDc04ProTray");
const VOLUME_UP_VALUE: PCWSTR = w!("VolumeUpHotkey");
const VOLUME_DOWN_VALUE: PCWSTR = w!("VolumeDownHotkey");
const HOTKEYS_ENABLED_VALUE: PCWSTR = w!("HotkeysEnabled");

pub const ID_VOLUME_UP: i32 = 1;
pub const ID_VOLUME_DOWN: i32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registration {
    Registered,
    InUse,
    Failed(#[allow(dead_code)] String),
}

#[derive(Debug)]
pub enum SetKeysError {
    Conflict(Vec<(Hotkey, Registration)>),
    Save(windows::core::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyState {
    pub config: HotkeyConfig,
    pub up: Option<Registration>,
    pub down: Option<Registration>,
}

pub fn load() -> HotkeyConfig {
    let enabled = read_dword(HOTKEYS_ENABLED_VALUE);
    let up = read_dword(VOLUME_UP_VALUE);
    let down = read_dword(VOLUME_DOWN_VALUE);
    HotkeyConfig::from_raw(enabled, up, down)
}

pub fn save_enabled(enabled: bool) -> Result<()> {
    let mut key = Key(HKEY::default());
    let value: u32 = u32::from(enabled);
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            KEY_PATH,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key.0,
            None,
        )
        .ok()?;
        RegSetValueExW(
            key.0,
            HOTKEYS_ENABLED_VALUE,
            None,
            REG_DWORD,
            Some(&value.to_le_bytes()),
        )
        .ok()
    }
}

pub fn save_keys(up: Hotkey, down: Hotkey) -> Result<()> {
    let mut key = Key(HKEY::default());
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            KEY_PATH,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key.0,
            None,
        )
        .ok()?;
        RegSetValueExW(
            key.0,
            VOLUME_UP_VALUE,
            None,
            REG_DWORD,
            Some(&up.to_dword().to_le_bytes()),
        )
        .ok()?;
        RegSetValueExW(
            key.0,
            VOLUME_DOWN_VALUE,
            None,
            REG_DWORD,
            Some(&down.to_dword().to_le_bytes()),
        )
        .ok()
    }
}

fn read_dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY_PATH,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    if result == ERROR_SUCCESS && size == size_of::<u32>() as u32 {
        Some(value)
    } else {
        None
    }
}

pub struct Hotkeys {
    hwnd: HWND,
    state: RefCell<HotkeyState>,
}

impl Hotkeys {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            state: RefCell::new(HotkeyState {
                config: load(),
                up: None,
                down: None,
            }),
        }
    }

    pub fn state(&self) -> HotkeyState {
        self.state.borrow().clone()
    }

    pub fn apply(&self) {
        self.unregister();
        let config = self.state.borrow().config;
        let (up, down) = if config.enabled {
            (
                Some(self.register_one(ID_VOLUME_UP, config.up)),
                Some(self.register_one(ID_VOLUME_DOWN, config.down)),
            )
        } else {
            (None, None)
        };
        let mut state = self.state.borrow_mut();
        state.up = up;
        state.down = down;
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<()> {
        save_enabled(enabled)?;
        self.state.borrow_mut().config.enabled = enabled;
        self.apply();
        Ok(())
    }

    pub fn set_keys(&self, up: Hotkey, down: Hotkey) -> std::result::Result<(), SetKeysError> {
        let enabled = self.state.borrow().config.enabled;
        if !enabled {
            save_keys(up, down).map_err(SetKeysError::Save)?;
            let mut state = self.state.borrow_mut();
            state.config.up = up;
            state.config.down = down;
            return Ok(());
        }

        self.unregister();
        let up_reg = self.register_one(ID_VOLUME_UP, up);
        let down_reg = self.register_one(ID_VOLUME_DOWN, down);
        let mut conflicts = Vec::new();
        if up_reg != Registration::Registered {
            conflicts.push((up, up_reg));
        }
        if down_reg != Registration::Registered {
            conflicts.push((down, down_reg));
        }
        if !conflicts.is_empty() {
            self.apply();
            return Err(SetKeysError::Conflict(conflicts));
        }

        if let Err(error) = save_keys(up, down) {
            self.apply();
            return Err(SetKeysError::Save(error));
        }

        let mut state = self.state.borrow_mut();
        state.config.up = up;
        state.config.down = down;
        state.up = Some(Registration::Registered);
        state.down = Some(Registration::Registered);
        Ok(())
    }

    pub fn unregister(&self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.hwnd), ID_VOLUME_UP);
            let _ = UnregisterHotKey(Some(self.hwnd), ID_VOLUME_DOWN);
        }
    }

    fn register_one(&self, id: i32, hotkey: Hotkey) -> Registration {
        let result = unsafe {
            RegisterHotKey(
                Some(self.hwnd),
                id,
                HOT_KEY_MODIFIERS(hotkey.modifiers),
                u32::from(hotkey.vk),
            )
        };
        match result {
            Ok(()) => Registration::Registered,
            Err(error) if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => {
                Registration::InUse
            }
            Err(error) => Registration::Failed(error.to_string()),
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.unregister();
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}
