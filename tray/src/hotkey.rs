use std::fmt;

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

pub const HOTKEYF_SHIFT: u8 = 0x01;
pub const HOTKEYF_CONTROL: u8 = 0x02;
pub const HOTKEYF_ALT: u8 = 0x04;
pub const HOTKEYF_EXT: u8 = 0x08;

const VALID_MODIFIERS: u32 = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2D;
const VK_DELETE: u16 = 0x2E;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_LSHIFT: u16 = 0xA0;
const VK_RMENU: u16 = 0xA5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u16,
}

impl Hotkey {
    pub const VOLUME_UP_DEFAULT: Self = Self {
        modifiers: MOD_CONTROL | MOD_ALT,
        vk: VK_UP,
    };

    pub const VOLUME_DOWN_DEFAULT: Self = Self {
        modifiers: MOD_CONTROL | MOD_ALT,
        vk: VK_DOWN,
    };

    pub fn from_dword(raw: u32) -> Option<Self> {
        let modifiers = raw >> 16;
        let vk = (raw & 0xFFFF) as u16;
        if vk == 0 || modifiers == 0 || (modifiers & !VALID_MODIFIERS) != 0 || is_modifier_vk(vk) {
            return None;
        }
        Some(Self { modifiers, vk })
    }

    pub fn to_dword(self) -> u32 {
        (self.modifiers << 16) | u32::from(self.vk)
    }

    pub fn from_hotkey_control(value: u16) -> Self {
        let vk = value & 0x00FF;
        let flags = (value >> 8) as u8;
        let mut modifiers = 0;
        if flags & HOTKEYF_SHIFT != 0 {
            modifiers |= MOD_SHIFT;
        }
        if flags & HOTKEYF_CONTROL != 0 {
            modifiers |= MOD_CONTROL;
        }
        if flags & HOTKEYF_ALT != 0 {
            modifiers |= MOD_ALT;
        }
        Self { modifiers, vk }
    }

    pub fn to_hotkey_control(self) -> u16 {
        let mut flags = 0_u8;
        if self.modifiers & MOD_SHIFT != 0 {
            flags |= HOTKEYF_SHIFT;
        }
        if self.modifiers & MOD_CONTROL != 0 {
            flags |= HOTKEYF_CONTROL;
        }
        if self.modifiers & MOD_ALT != 0 {
            flags |= HOTKEYF_ALT;
        }
        if is_extended_vk(self.vk) {
            flags |= HOTKEYF_EXT;
        }
        (u16::from(flags) << 8) | (self.vk & 0x00FF)
    }
}

fn is_extended_vk(vk: u16) -> bool {
    matches!(
        vk,
        VK_UP
            | VK_DOWN
            | VK_LEFT
            | VK_RIGHT
            | VK_PRIOR
            | VK_NEXT
            | VK_HOME
            | VK_END
            | VK_INSERT
            | VK_DELETE
    )
}

fn is_modifier_vk(vk: u16) -> bool {
    matches!(
        vk,
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT..=VK_RMENU
    )
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
            (MOD_WIN, "Win"),
        ] {
            if self.modifiers & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        match self.vk {
            0x30..=0x39 | 0x41..=0x5A => write!(f, "{}", self.vk as u8 as char),
            0x70..=0x87 => write!(f, "F{}", self.vk - 0x70 + 1),
            VK_UP => f.write_str("Up"),
            VK_DOWN => f.write_str("Down"),
            VK_LEFT => f.write_str("Left"),
            VK_RIGHT => f.write_str("Right"),
            VK_PRIOR => f.write_str("Page Up"),
            VK_NEXT => f.write_str("Page Down"),
            VK_HOME => f.write_str("Home"),
            VK_END => f.write_str("End"),
            VK_INSERT => f.write_str("Insert"),
            VK_DELETE => f.write_str("Delete"),
            0x60..=0x69 => write!(f, "Num {}", self.vk - 0x60),
            VK_ADD => f.write_str("Num +"),
            VK_SUBTRACT => f.write_str("Num -"),
            other => write!(f, "Key 0x{other:02X}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyConfig {
    pub enabled: bool,
    pub up: Hotkey,
    pub down: Hotkey,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            up: Hotkey::VOLUME_UP_DEFAULT,
            down: Hotkey::VOLUME_DOWN_DEFAULT,
        }
    }
}

impl HotkeyConfig {
    pub fn from_raw(enabled: Option<u32>, up: Option<u32>, down: Option<u32>) -> Self {
        let enabled = enabled.is_none_or(|value| value != 0);
        let up = up
            .and_then(Hotkey::from_dword)
            .unwrap_or(Hotkey::VOLUME_UP_DEFAULT);
        let down = down
            .and_then(Hotkey::from_dword)
            .unwrap_or(Hotkey::VOLUME_DOWN_DEFAULT);
        let (up, down) = if up == down {
            (Hotkey::VOLUME_UP_DEFAULT, Hotkey::VOLUME_DOWN_DEFAULT)
        } else {
            (up, down)
        };
        Self { enabled, up, down }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_and_match_expected_dword() {
        assert_eq!(Hotkey::VOLUME_UP_DEFAULT.to_dword(), 0x0003_0026);
        assert_eq!(
            Hotkey::from_dword(Hotkey::VOLUME_UP_DEFAULT.to_dword()),
            Some(Hotkey::VOLUME_UP_DEFAULT)
        );
        assert_eq!(
            Hotkey::from_dword(Hotkey::VOLUME_DOWN_DEFAULT.to_dword()),
            Some(Hotkey::VOLUME_DOWN_DEFAULT)
        );
    }

    #[test]
    fn from_dword_rejects_invalid_combinations() {
        // vk == 0
        assert_eq!(Hotkey::from_dword(MOD_CONTROL << 16), None);
        // no modifier
        assert_eq!(Hotkey::from_dword(u32::from(VK_UP)), None);
        // unknown modifier bits (0x10 and MOD_NOREPEAT 0x4000)
        assert_eq!(
            Hotkey::from_dword(((MOD_CONTROL | 0x10) << 16) | u32::from(VK_UP)),
            None
        );
        assert_eq!(
            Hotkey::from_dword(((MOD_CONTROL | 0x4000) << 16) | u32::from(VK_UP)),
            None
        );
        // modifier key as vk
        for vk in [
            VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5,
        ] {
            assert_eq!(
                Hotkey::from_dword((MOD_CONTROL << 16) | u32::from(vk)),
                None,
                "expected modifier vk 0x{vk:02X} to be rejected"
            );
        }
    }

    #[test]
    fn display_formats_modifiers_and_keys() {
        assert_eq!(Hotkey::VOLUME_UP_DEFAULT.to_string(), "Ctrl+Alt+Up");
        assert_eq!(
            Hotkey {
                modifiers: MOD_CONTROL | MOD_SHIFT,
                vk: 0x7B, // F12
            }
            .to_string(),
            "Ctrl+Shift+F12"
        );
        assert_eq!(
            Hotkey {
                modifiers: MOD_WIN | MOD_ALT,
                vk: VK_ADD,
            }
            .to_string(),
            "Alt+Win+Num +"
        );
        assert_eq!(
            Hotkey {
                modifiers: MOD_CONTROL,
                vk: 0xBA,
            }
            .to_string(),
            "Ctrl+Key 0xBA"
        );
        assert_eq!(
            Hotkey {
                modifiers: MOD_WIN | MOD_SHIFT | MOD_ALT | MOD_CONTROL,
                vk: b'A' as u16,
            }
            .to_string(),
            "Ctrl+Alt+Shift+Win+A"
        );
    }

    #[test]
    fn from_raw_applies_defaults_and_rejects_duplicates() {
        assert_eq!(
            HotkeyConfig::from_raw(None, None, None),
            HotkeyConfig::default()
        );
        assert!(HotkeyConfig::from_raw(None, None, None).enabled);
        assert!(!HotkeyConfig::from_raw(Some(0), None, None).enabled);
        assert!(HotkeyConfig::from_raw(Some(2), None, None).enabled);

        let custom_down = Hotkey {
            modifiers: MOD_CONTROL | MOD_SHIFT,
            vk: 0x7B,
        };
        let cfg = HotkeyConfig::from_raw(Some(1), Some(0), Some(custom_down.to_dword()));
        assert_eq!(cfg.up, Hotkey::VOLUME_UP_DEFAULT);
        assert_eq!(cfg.down, custom_down);

        let same = custom_down.to_dword();
        let dup = HotkeyConfig::from_raw(Some(1), Some(same), Some(same));
        assert_eq!(dup.up, Hotkey::VOLUME_UP_DEFAULT);
        assert_eq!(dup.down, Hotkey::VOLUME_DOWN_DEFAULT);
    }

    #[test]
    fn hotkey_control_conversion_matches_expected_values() {
        assert_eq!(Hotkey::VOLUME_UP_DEFAULT.to_hotkey_control(), 0x0E26);
        assert_eq!(
            Hotkey::from_hotkey_control(0x0E26),
            Hotkey::VOLUME_UP_DEFAULT
        );

        let ctrl_shift_f12 = Hotkey {
            modifiers: MOD_CONTROL | MOD_SHIFT,
            vk: 0x7B,
        };
        assert_eq!(ctrl_shift_f12.to_hotkey_control(), 0x037B);
        assert_eq!(Hotkey::from_hotkey_control(0x037B), ctrl_shift_f12);

        // Reading ignores HOTKEYF_EXT regardless of whether the key is extended.
        assert_eq!(
            Hotkey::from_hotkey_control((u16::from(HOTKEYF_CONTROL | HOTKEYF_EXT) << 8) | 0x41),
            Hotkey {
                modifiers: MOD_CONTROL,
                vk: 0x41,
            }
        );

        // Extended keys set HOTKEYF_EXT on write and round-trip cleanly.
        for vk in [
            VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_PRIOR, VK_NEXT, VK_HOME, VK_END, VK_INSERT,
            VK_DELETE,
        ] {
            let hk = Hotkey {
                modifiers: MOD_ALT | MOD_SHIFT,
                vk,
            };
            let raw = hk.to_hotkey_control();
            assert_ne!(((raw >> 8) as u8) & HOTKEYF_EXT, 0);
            assert_eq!(Hotkey::from_hotkey_control(raw), hk);
        }

        // Round-trip for combinations without MOD_WIN.
        for modifiers in [
            MOD_CONTROL,
            MOD_ALT,
            MOD_SHIFT,
            MOD_CONTROL | MOD_ALT,
            MOD_CONTROL | MOD_SHIFT,
            MOD_ALT | MOD_SHIFT,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT,
        ] {
            for vk in [b'A' as u16, 0x70, VK_UP, VK_DOWN, VK_ADD, VK_DELETE] {
                let hk = Hotkey { modifiers, vk };
                assert_eq!(Hotkey::from_hotkey_control(hk.to_hotkey_control()), hk);
            }
        }
    }
}
