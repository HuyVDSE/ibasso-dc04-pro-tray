use windows::{
    Win32::{
        Graphics::{Dwm::DwmGetColorizationColor, Gdi::*},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    },
    core::w,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::win32) enum Ink {
    Text,
    Secondary,
    Success,
    Warning,
}

// Colors are 0xRRGGBB, using the CCT Settings surface and text colors.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::win32) struct Palette {
    pub background: u32,
    pub card: u32,
    pub border: u32,
    pub field: u32,
    pub outline: u32,
    pub text: u32,
    pub disabled: u32,
    pub accent: u32,
    pub on_accent: u32,
    secondary: u32,
    success: u32,
    warning: u32,
}

const LIGHT: Palette = Palette {
    background: 0xf3f3f3,
    card: 0xfbfbfb,
    border: 0xe5e5e5,
    field: 0xffffff,
    outline: 0x858585,
    text: 0x1b1b1b,
    disabled: 0x767676,
    accent: 0x005fb8,
    on_accent: 0xffffff,
    secondary: 0x5f5f5f,
    success: 0x0f7b0f,
    warning: 0x9d5d00,
};

const DARK: Palette = Palette {
    background: 0x202020,
    card: 0x2b2b2b,
    border: 0x1d1d1d,
    field: 0x1f1f1f,
    outline: 0xcfcfcf,
    text: 0xffffff,
    disabled: 0x969696,
    accent: 0x4cc2ff,
    on_accent: 0x000000,
    secondary: 0xc5c5c5,
    success: 0x6ccb5f,
    warning: 0xfce100,
};

impl Palette {
    pub fn system() -> Self {
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let high_contrast = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some(std::ptr::from_mut(&mut contrast).cast()),
                Default::default(),
            )
        }
        .is_ok()
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
        if high_contrast {
            let window = system_rgb(COLOR_WINDOW);
            let text = system_rgb(COLOR_WINDOWTEXT);
            return Self {
                background: window,
                card: window,
                border: text,
                field: window,
                outline: text,
                text,
                disabled: system_rgb(COLOR_GRAYTEXT),
                accent: system_rgb(COLOR_HIGHLIGHT),
                on_accent: system_rgb(COLOR_HIGHLIGHTTEXT),
                secondary: text,
                success: text,
                warning: text,
            };
        }

        let mut light = 1u32;
        let mut size = size_of::<u32>() as u32;
        let _ = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(std::ptr::from_mut(&mut light).cast()),
                Some(&mut size),
            )
        };
        let mut palette = if light != 0 { LIGHT } else { DARK };
        let (mut argb, mut opaque) = (0, Default::default());
        if unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.is_ok() {
            palette.accent = if light != 0 {
                argb & 0xffffff
            } else {
                // CCT mixes the system accent 40% toward white on dark surfaces.
                let channel = |shift: u32| (((argb >> shift) & 0xffu32) * 3 + 255 * 2) / 5;
                (channel(16) << 16) | (channel(8) << 8) | channel(0)
            };
            palette.on_accent = contrasting_text(palette.accent);
        }
        palette
    }

    pub fn ink(self, ink: Ink) -> u32 {
        match ink {
            Ink::Text => self.text,
            Ink::Secondary => self.secondary,
            Ink::Success => self.success,
            Ink::Warning => self.warning,
        }
    }
}

fn system_rgb(index: SYS_COLOR_INDEX) -> u32 {
    let bgr = unsafe { GetSysColor(index) };
    ((bgr & 0xff) << 16) | (bgr & 0xff00) | ((bgr >> 16) & 0xff)
}

fn contrasting_text(rgb: u32) -> u32 {
    let linear = |shift: u32| {
        let channel = ((rgb >> shift) & 0xff) as f32 / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
    if luminance > 0.179 { 0 } else { 0xffffff }
}
