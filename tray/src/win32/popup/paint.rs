use super::theme::Palette;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::{D2DERR_RECREATE_TARGET, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::{BOOL, Result, w},
};

#[derive(Clone, Copy)]
pub(in crate::win32) enum TextRole {
    Title,
    Body,
    Value,
    Status,
    Button,
}

struct Formats {
    factory: IDWriteFactory,
    title: IDWriteTextFormat,
    body: IDWriteTextFormat,
    value: IDWriteTextFormat,
    status: IDWriteTextFormat,
    button: IDWriteTextFormat,
}

impl Formats {
    fn new() -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            let mut found = BOOL(0);
            if let Some(collection) = &collection {
                let mut index = 0;
                collection.FindFamilyName(w!("Segoe UI Variable Text"), &mut index, &mut found)?;
            }
            let family = if found.as_bool() {
                w!("Segoe UI Variable Text")
            } else {
                w!("Segoe UI")
            };
            let format = |size, weight, align| -> Result<IDWriteTextFormat> {
                let format = factory.CreateTextFormat(
                    family,
                    collection.as_ref(),
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-US"),
                )?;
                format.SetTextAlignment(align)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
                Ok(format)
            };
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            let semibold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
            let start = DWRITE_TEXT_ALIGNMENT_LEADING;
            Ok(Self {
                title: format(20.0, semibold, start)?,
                body: format(13.0, normal, start)?,
                value: format(13.0, semibold, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                status: format(11.5, normal, start)?,
                button: format(13.0, normal, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                factory,
            })
        }
    }

    fn get(&self, role: TextRole) -> &IDWriteTextFormat {
        match role {
            TextRole::Title => &self.title,
            TextRole::Body => &self.body,
            TextRole::Value => &self.value,
            TextRole::Status => &self.status,
            TextRole::Button => &self.button,
        }
    }
}

/// How a paint pass treats pixels it leaves uncovered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::win32) enum Surface {
    /// Every pixel is painted opaque; text keeps ClearType.
    Opaque,
    /// Alpha reaches the window, so cleared pixels show the DWM backdrop; text is grayscale.
    Backdrop,
}

pub(in crate::win32) struct Painter {
    factory: ID2D1Factory,
    opaque: Cell<Option<ID2D1DCRenderTarget>>,
    backdrop: Cell<Option<ID2D1DCRenderTarget>>,
    formats: Formats,
}

impl Painter {
    pub fn new() -> Result<Self> {
        let factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        Ok(Self {
            opaque: Cell::new(Some(Self::create_target(&factory, Surface::Opaque)?)),
            backdrop: Cell::new(None),
            factory,
            formats: Formats::new()?,
        })
    }

    fn create_target(factory: &ID2D1Factory, surface: Surface) -> Result<ID2D1DCRenderTarget> {
        let alpha_mode = match surface {
            Surface::Opaque => D2D1_ALPHA_MODE_IGNORE,
            Surface::Backdrop => D2D1_ALPHA_MODE_PREMULTIPLIED,
        };
        unsafe {
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: alpha_mode,
                },
                ..Default::default()
            })?;
            if surface == Surface::Backdrop {
                // ClearType needs an opaque destination.
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            Ok(target)
        }
    }

    pub fn text_width(&self, text: &[u16], role: TextRole) -> f32 {
        unsafe {
            let Ok(layout) =
                self.formats
                    .factory
                    .CreateTextLayout(text, self.formats.get(role), 4096.0, 4096.0)
            else {
                return 0.0;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.width.max(metrics.widthIncludingTrailingWhitespace)
            } else {
                0.0
            }
        }
    }

    pub fn draw(&self, dc: HDC, rect: RECT, dpi: u32, paint: impl Fn(&Canvas<'_>)) -> Result<()> {
        self.draw_on(Surface::Opaque, dc, rect, dpi, paint)
    }

    pub fn draw_on(
        &self,
        surface: Surface,
        dc: HDC,
        rect: RECT,
        dpi: u32,
        paint: impl Fn(&Canvas<'_>),
    ) -> Result<()> {
        let result = self.draw_once(surface, dc, rect, dpi, &paint);
        if result
            .as_ref()
            .is_err_and(|error| error.code() == D2DERR_RECREATE_TARGET)
        {
            return self.draw_once(surface, dc, rect, dpi, paint);
        }
        result
    }

    // The paint DC is borrowed only for this pass; a failed target is dropped.
    fn draw_once(
        &self,
        surface: Surface,
        dc: HDC,
        rect: RECT,
        dpi: u32,
        paint: impl FnOnce(&Canvas<'_>),
    ) -> Result<()> {
        let slot = match surface {
            Surface::Opaque => &self.opaque,
            Surface::Backdrop => &self.backdrop,
        };
        let target = match slot.take() {
            Some(target) => target,
            None => Self::create_target(&self.factory, surface)?,
        };
        unsafe {
            target.BindDC(dc, &rect)?;
            target.SetDpi(dpi as f32, dpi as f32);
            let brush = target.CreateSolidColorBrush(&color(0), None)?;
            target.BeginDraw();
            paint(&Canvas {
                target: &target,
                brush: &brush,
                formats: &self.formats,
                pixel: 96.0 / dpi as f32,
            });
            target.EndDraw(None, None)?;
        }
        slot.set(Some(target));
        Ok(())
    }
}

pub(in crate::win32) struct Canvas<'a> {
    target: &'a ID2D1DCRenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    formats: &'a Formats,
    pixel: f32,
}

impl Canvas<'_> {
    pub fn rect(&self, rect: RECT) -> D2D_RECT_F {
        D2D_RECT_F {
            left: rect.left as f32 * self.pixel,
            top: rect.top as f32 * self.pixel,
            right: rect.right as f32 * self.pixel,
            bottom: rect.bottom as f32 * self.pixel,
        }
    }

    pub fn clear(&self, rgb: u32) {
        unsafe { self.target.Clear(Some(&color(rgb))) };
    }

    /// Clears to fully transparent; only meaningful on a `Surface::Backdrop` pass.
    pub fn clear_transparent(&self) {
        unsafe { self.target.Clear(Some(&D2D1_COLOR_F::default())) };
    }

    pub fn text(&self, text: &[u16], role: TextRole, rect: RECT, rgb: u32) {
        unsafe {
            self.brush.SetColor(&color(rgb));
            self.target.DrawText(
                text,
                self.formats.get(role),
                &self.rect(rect),
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn panel(&self, rect: RECT, radius: f32, fill: u32, border: u32) {
        let rect = inset(self.rect(rect), self.pixel / 2.0);
        self.fill(rect, radius, fill);
        self.stroke(rect, radius, self.pixel, border);
    }

    pub fn focus(&self, rect: RECT, radius: f32, rgb: u32) {
        self.stroke(inset(self.rect(rect), 1.5), radius, 2.0, rgb);
    }

    pub fn slider(&self, channel: RECT, thumb: RECT, active: Option<u32>, palette: Palette) {
        let channel = self.rect(channel);
        let thumb = self.rect(thumb);
        let x = (thumb.left + thumb.right) / 2.0;
        let y = (thumb.top + thumb.bottom) / 2.0;
        let rail = D2D_RECT_F {
            top: (channel.top + channel.bottom) / 2.0 - 2.0,
            bottom: (channel.top + channel.bottom) / 2.0 + 2.0,
            ..channel
        };
        self.fill(rail, 2.0, palette.outline);

        if let Some(active) = active {
            self.fill(D2D_RECT_F { right: x, ..rail }, 2.0, active);
            let radius = 7.0f32
                .min((thumb.right - thumb.left) / 2.0)
                .min((thumb.bottom - thumb.top) / 2.0);
            let knob = D2D_RECT_F {
                left: x - radius,
                top: y - radius,
                right: x + radius,
                bottom: y + radius,
            };
            self.fill(knob, radius, palette.field);
            self.stroke(knob, radius, self.pixel, active);
            self.fill(inset(knob, 2.0), radius - 2.0, active);
        }
    }

    fn fill(&self, rect: D2D_RECT_F, radius: f32, rgb: u32) {
        if rect.left < rect.right && rect.top < rect.bottom {
            unsafe {
                self.brush.SetColor(&color(rgb));
                self.target
                    .FillRoundedRectangle(&rounded(rect, radius), self.brush);
            }
        }
    }

    fn stroke(&self, rect: D2D_RECT_F, radius: f32, width: f32, rgb: u32) {
        unsafe {
            self.brush.SetColor(&color(rgb));
            self.target
                .DrawRoundedRectangle(&rounded(rect, radius), self.brush, width, None);
        }
    }
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

fn inset(rect: D2D_RECT_F, amount: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.left + amount,
        top: rect.top + amount,
        right: rect.right - amount,
        bottom: rect.bottom - amount,
    }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius
        .min((rect.right - rect.left) / 2.0)
        .min((rect.bottom - rect.top) / 2.0)
        .max(0.0);
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}
