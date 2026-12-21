use crate::icon::IconImage;
use crate::layout::*;
use crate::model::{Config, Entry, View};
use crate::pinyin_index::{entry_letter_index, SIDEBAR_INDEX_CHARS};
use crate::platform;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    ID2D1SolidColorBrush, D2D1_BITMAP_PROPERTIES, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1_DRAW_TEXT_OPTIONS_NONE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_HIT_TEST_METRICS,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

type Color = [f32; 4];

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

fn rgba(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    [
        a[0] * (1.0 - t) + b[0] * t,
        a[1] * (1.0 - t) + b[1] * t,
        a[2] * (1.0 - t) + b[2] * t,
        1.0,
    ]
}

/// 跟随系统浅色 / 深色主题与强调色的调色板
#[derive(Clone, Copy)]
pub struct Theme {
    dark: bool,
    bg: Color,
    border: Color,
    divider: Color,
    text: Color,
    text_dim: Color,
    text_muted: Color,
    accent: Color,
    accent_text: Color,
    selected: Color,
    selected_border: Color,
    hover: Color,
    badge_bg: Color,
    badge_sel: Color,
    btn_bg: Color,
    btn_hover: Color,
    btn_border: Color,
    chip_bg: Color,
    chip_text: Color,
    danger_bg: Color,
    danger_text: Color,
    scrollbar_track: Color,
    scrollbar_thumb: Color,
    sidebar_pill: Color,
}

impl Theme {
    pub fn system() -> Self {
        let st = platform::system_theme();
        let accent_raw = [
            st.accent_rgb[0] as f32 / 255.0,
            st.accent_rgb[1] as f32 / 255.0,
            st.accent_rgb[2] as f32 / 255.0,
            1.0,
        ];
        if st.dark {
            let bg = rgb(32, 32, 32);
            let accent = mix(accent_raw, rgb(255, 255, 255), 0.40);
            Self {
                dark: true,
                bg,
                border: rgb(62, 62, 62),
                divider: rgb(48, 48, 48),
                text: rgb(255, 255, 255),
                text_dim: rgb(205, 205, 205),
                text_muted: rgb(142, 142, 142),
                accent,
                accent_text: rgb(16, 16, 16),
                selected: mix(bg, accent, 0.28),
                selected_border: rgba(accent, 0.65),
                hover: rgb(46, 46, 46),
                badge_bg: rgb(54, 54, 54),
                badge_sel: accent,
                btn_bg: rgb(43, 43, 43),
                btn_hover: rgb(58, 58, 58),
                btn_border: rgb(72, 72, 72),
                chip_bg: rgb(74, 58, 32),
                chip_text: rgb(240, 194, 122),
                danger_bg: rgb(92, 44, 50),
                danger_text: rgb(255, 165, 165),
                scrollbar_track: rgba(rgb(160, 160, 160), 0.20),
                scrollbar_thumb: rgba(rgb(210, 210, 210), 0.45),
                sidebar_pill: accent,
            }
        } else {
            let bg = rgb(243, 243, 243);
            let accent = accent_raw;
            Self {
                dark: false,
                bg,
                border: rgb(205, 205, 205),
                divider: rgb(224, 224, 224),
                text: rgb(28, 28, 28),
                text_dim: rgb(72, 72, 72),
                text_muted: rgb(128, 128, 128),
                accent,
                accent_text: rgb(255, 255, 255),
                selected: mix(bg, accent, 0.16),
                selected_border: rgba(accent, 0.68),
                hover: rgb(232, 232, 232),
                badge_bg: rgb(226, 226, 226),
                badge_sel: accent,
                btn_bg: rgb(252, 252, 252),
                btn_hover: rgb(236, 236, 236),
                btn_border: rgb(206, 206, 206),
                chip_bg: rgb(255, 242, 220),
                chip_text: rgb(140, 86, 0),
                danger_bg: rgb(253, 230, 232),
                danger_text: rgb(190, 38, 45),
                scrollbar_track: rgba(rgb(0, 0, 0), 0.08),
                scrollbar_thumb: rgba(rgb(0, 0, 0), 0.28),
                sidebar_pill: accent,
            }
        }
    }
}

pub struct Formats {
    pub search: IDWriteTextFormat,
    pub placeholder: IDWriteTextFormat,
    pub prompt: IDWriteTextFormat,
    pub name: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_right: IDWriteTextFormat,
    pub footer: IDWriteTextFormat,
    pub footer_right: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    pub badge: IDWriteTextFormat,
    pub empty: IDWriteTextFormat,
    pub hint: IDWriteTextFormat,
    pub sidebar: IDWriteTextFormat,
    pub ellipsis_name: IDWriteInlineObject,
    pub ellipsis_small: IDWriteInlineObject,
}

pub struct PaintData<'a> {
    pub view: View,
    pub query: &'a str,
    pub composition: &'a str,
    pub edit_prompt: Option<&'a str>,
    pub edit_buffer: Option<&'a str>,
    pub recording_hotkey: bool,
    pub rec_mods: u32,
    pub entries: &'a [Entry],
    pub results: &'a [u32],
    pub selected: usize,
    pub scroll: usize,
    pub manage_results: &'a [u32],
    pub manage_selected: usize,
    pub manage_scroll: usize,
    pub hidden: &'a HashSet<u64>,
    pub hover: Option<HitAction>,
    pub caret_on: bool,
    pub status: &'a str,
    pub visible_total: usize,
    pub scanning: bool,
    pub snapshot_ready: bool,
    pub config: &'a Config,
    pub icons: &'a HashMap<u64, Arc<IconImage>>,
    pub theme: Theme,
    pub sidebar_drag: bool,
    pub sidebar_hover: Option<usize>,
    pub reorder_pins: bool,
}

#[derive(Debug)]
pub enum PaintResult {
    Ok,
    Recreate,
}

pub struct Renderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    pub formats: Formats,
    bitmaps: HashMap<u64, ID2D1Bitmap>,
    dpi: f32,
    rt_px: (u32, u32),
    hwnd: HWND,
    theme: Theme,
}

fn make_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            windows::core::w!("Microsoft YaHei UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            windows::core::w!("zh-CN"),
        )?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        Ok(fmt)
    }
}

impl Renderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory: {e:?}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e:?}"))?;
            let search = make_format(&dwrite, 14.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt search: {e:?}"))?;
            let placeholder = make_format(&dwrite, 12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt placeholder: {e:?}"))?;
            let prompt = make_format(&dwrite, 10.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt prompt: {e:?}"))?;
            let name = make_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt name: {e:?}"))?;
            let small = make_format(&dwrite, 9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt small: {e:?}"))?;
            let small_right = make_format(&dwrite, 9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)
                .map_err(|e| format!("fmt small_right: {e:?}"))?;
            let footer = make_format(&dwrite, 9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt footer: {e:?}"))?;
            let footer_right = make_format(&dwrite, 9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)
                .map_err(|e| format!("fmt footer_right: {e:?}"))?;
            let button = make_format(&dwrite, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt button: {e:?}"))?;
            let badge = make_format(&dwrite, 9.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt badge: {e:?}"))?;
            let empty = make_format(&dwrite, 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt empty: {e:?}"))?;
            let hint = make_format(&dwrite, 10.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt hint: {e:?}"))?;
            let sidebar = make_format(&dwrite, 8.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt sidebar: {e:?}"))?;
            let ellipsis_name = dwrite
                .CreateEllipsisTrimmingSign(&name)
                .map_err(|e| format!("ellipsis name: {e:?}"))?;
            let ellipsis_small = dwrite
                .CreateEllipsisTrimmingSign(&small)
                .map_err(|e| format!("ellipsis small: {e:?}"))?;
            Ok(Self {
                factory,
                dwrite,
                rt: None,
                brush: None,
                formats: Formats {
                    search,
                    placeholder,
                    prompt,
                    name,
                    small,
                    small_right,
                    footer,
                    footer_right,
                    button,
                    badge,
                    empty,
                    hint,
                    sidebar,
                    ellipsis_name,
                    ellipsis_small,
                },
                bitmaps: HashMap::new(),
                dpi: 96.0,
                rt_px: (0, 0),
                hwnd: HWND::default(),
                theme: Theme::system(),
            })
        }
    }

    pub fn ensure_target(&mut self, hwnd: HWND, px_w: u32, px_h: u32, scale: f32) -> bool {
        let dpi = 96.0 * scale;
        let need_recreate = self.rt.is_none();
        if need_recreate {
            unsafe {
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: px_w.max(1),
                        height: px_h.max(1),
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                match self.factory.CreateHwndRenderTarget(&props, &hwnd_props) {
                    Ok(rt) => {
                        let _ = rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                        let base_rt: &ID2D1RenderTarget = &rt;
                        let brush = base_rt
                            .CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 1.0,
                                },
                                None,
                            )
                            .ok();
                        self.rt = Some(rt);
                        self.brush = brush;
                        self.bitmaps.clear();
                        self.dpi = dpi;
                        self.rt_px = (px_w, px_h);
                        self.hwnd = hwnd;
                        return true;
                    }
                    Err(e) => {
                        let _ = crate::model::log_line(
                            &crate::model::AppPaths::discover(),
                            &format!("CreateHwndRenderTarget failed: {e:?}"),
                        );
                        return false;
                    }
                }
            }
        }
        if self.rt_px != (px_w, px_h) || (self.dpi - dpi).abs() > 0.01 {
            if let Some(rt) = &self.rt {
                unsafe {
                    rt.SetDpi(dpi, dpi);
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: px_w.max(1),
                        height: px_h.max(1),
                    });
                }
            }
            self.dpi = dpi;
            self.rt_px = (px_w, px_h);
        }
        self.hwnd = hwnd;
        true
    }

    fn set_color(&self, c: Color) {
        if let Some(b) = &self.brush {
            unsafe {
                b.SetColor(&D2D1_COLOR_F {
                    r: c[0],
                    g: c[1],
                    b: c[2],
                    a: c[3],
                });
            }
        }
    }

    fn fill_rect(&self, rt: &ID2D1HwndRenderTarget, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let Some(brush) = &self.brush else { return };
        self.set_color(c);
        let r = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            rt.FillRectangle(&r, brush);
        }
    }

    fn fill_round(&self, rt: &ID2D1HwndRenderTarget, rect: Rect, radius: f32, c: Color) {
        let Some(brush) = &self.brush else { return };
        self.set_color(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.right(),
                bottom: rect.bottom(),
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            rt.FillRoundedRectangle(&rr, brush);
        }
    }

    fn stroke_round(&self, rt: &ID2D1HwndRenderTarget, rect: Rect, radius: f32, c: Color, width: f32) {
        let Some(brush) = &self.brush else { return };
        self.set_color(c);
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x,
                top: rect.y,
                right: rect.right(),
                bottom: rect.bottom(),
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            rt.DrawRoundedRectangle(&rr, brush, width, None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>);
        }
    }

    fn line(&self, rt: &ID2D1HwndRenderTarget, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, width: f32) {
        let Some(brush) = &self.brush else { return };
        self.set_color(c);
        unsafe {
            let _ = rt.DrawLine(
                D2D_POINT_2F { x: x0, y: y0 },
                D2D_POINT_2F { x: x1, y: y1 },
                brush,
                width,
                None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
            );
        }
    }

    fn draw_text(
        &self,
        rt: &ID2D1HwndRenderTarget,
        text: &str,
        fmt: &IDWriteTextFormat,
        area: Rect,
        color: Color,
        ellipsis: Option<&IDWriteInlineObject>,
    ) {
        if text.is_empty() || area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        let Some(brush) = &self.brush else { return };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.dwrite
                .CreateTextLayout(&utf16, fmt, area.w, area.h)
        }) else {
            return;
        };
        if let Some(sign) = ellipsis {
            unsafe {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = layout.SetTrimming(&trimming, sign);
            }
        }
        self.set_color(color);
        unsafe {
            let _ = rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: area.x,
                    y: area.y,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    fn measure_text(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) =
                self.dwrite
                    .CreateTextLayout(&utf16, fmt, 2000.0, 100.0)
            else {
                return 0.0;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.widthIncludingTrailingWhitespace
            } else {
                0.0
            }
        }
    }

    fn caret_x(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) =
                self.dwrite
                    .CreateTextLayout(&utf16, fmt, 2000.0, 100.0)
            else {
                return 0.0;
            };
            let mut x = 0.0f32;
            let mut y = 0.0f32;
            let mut htm = DWRITE_HIT_TEST_METRICS::default();
            let pos = utf16.len() as u32;
            if layout
                .HitTestTextPosition(pos, false, &mut x, &mut y, &mut htm)
                .is_ok()
            {
                x
            } else {
                0.0
            }
        }
    }

    fn draw_icon(
        &mut self,
        rt: &ID2D1HwndRenderTarget,
        entry: &Entry,
        x: f32,
        y: f32,
        size: f32,
        icons: &HashMap<u64, Arc<IconImage>>,
    ) -> bool {
        if let Some(img) = icons.get(&entry.id) {
            if !self.bitmaps.contains_key(&entry.id) {
                if self.bitmaps.len() > 420 {
                    self.bitmaps.clear();
                }
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let created = unsafe {
                    rt.CreateBitmap(
                        D2D_SIZE_U {
                            width: img.width,
                            height: img.height,
                        },
                        Some(img.pixels.as_ptr() as *const std::ffi::c_void),
                        img.width * 4,
                        &props,
                    )
                };
                if let Ok(bmp) = created {
                    self.bitmaps.insert(entry.id, bmp);
                }
            }
            if let Some(bmp) = self.bitmaps.get(&entry.id) {
                let dest = D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + size,
                    bottom: y + size,
                };
                unsafe {
                    let _ = rt.DrawBitmap(
                        bmp,
                        Some(&dest),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
                return true;
            }
        }
        false
    }

    fn draw_placeholder(
        &self,
        rt: &ID2D1HwndRenderTarget,
        entry: &Entry,
        rect: Rect,
        radius: f32,
        dim: bool,
    ) {
        self.fill_round(rt, rect, radius, self.theme.badge_bg);
        let ch = entry
            .name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "?".into());
        self.draw_text(
            rt,
            &ch,
            &self.formats.badge,
            rect,
            if dim {
                self.theme.text_muted
            } else {
                self.theme.accent
            },
            None,
        );
    }

    pub fn paint(&mut self, data: &PaintData) -> PaintResult {
        if self.rt.is_none() || self.brush.is_none() {
            return PaintResult::Recreate;
        }
        self.theme = data.theme;
        let rt = self.rt.as_ref().unwrap().clone();
        unsafe {
            rt.BeginDraw();
        }
        self.draw_all(&rt, data);
        let end = unsafe { rt.EndDraw(None, None) };
        match end {
            Ok(()) => PaintResult::Ok,
            Err(e) => {
                if e.code().0 as u32 == 0x8899_000C {
                    self.rt = None;
                    self.brush = None;
                    self.bitmaps.clear();
                    PaintResult::Recreate
                } else {
                    let _ = crate::model::log_line(
                        &crate::model::AppPaths::discover(),
                        &format!("EndDraw error: {e:?}"),
                    );
                    PaintResult::Ok
                }
            }
        }
    }

    fn draw_all(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        unsafe {
            rt.Clear(Some(&D2D1_COLOR_F {
                r: self.theme.bg[0],
                g: self.theme.bg[1],
                b: self.theme.bg[2],
                a: 1.0,
            }));
        }
        self.stroke_round(
            rt,
            Rect::new(0.5, 0.5, W - 1.0, H - 1.0),
            11.0,
            self.theme.border,
            1.0,
        );

        self.draw_search_bar(rt, d);
        match d.view {
            View::Main => {
                self.draw_main_list(rt, d);
                self.draw_pinyin_sidebar(rt, d);
            }
            View::Manage => self.draw_manage_list(rt, d),
        }
        self.draw_footer(rt, d);
    }

    fn draw_search_bar(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        let active = !d.query.is_empty() || d.edit_buffer.is_some() || d.recording_hotkey;
        let icon_c = if active {
            self.theme.accent
        } else {
            self.theme.text_muted
        };
        if let Some(brush) = &self.brush {
            self.set_color(icon_c);
            unsafe {
                let ellipse = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: 17.0, y: 28.0 },
                    radiusX: 5.0,
                    radiusY: 5.0,
                };
                let _ = rt.DrawEllipse(
                    &ellipse,
                    brush,
                    1.5,
                    None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
                );
            }
        }
        self.line(rt, 20.8, 31.8, 25.0, 36.0, icon_c, 1.6);

        let text_x = 31.0;
        let right_limit = gear_rect().x - 5.0;
        let text_w = right_limit - text_x;

        if let Some(prompt) = d.edit_prompt {
            self.draw_text(
                rt,
                prompt,
                &self.formats.prompt,
                Rect::new(text_x, 5.0, text_w, 15.0),
                self.theme.accent,
                Some(&self.formats.ellipsis_small),
            );
            let buf = d.edit_buffer.unwrap_or("");
            let display = format!("{buf}{}", d.composition);
            let area = Rect::new(text_x, 20.0, text_w, 33.0);
            self.draw_text(rt, &display, &self.formats.search, area, self.theme.text, None);
            if !d.composition.is_empty() && !buf.is_empty() {
                let cx = text_x + self.measure_text(buf, &self.formats.search);
                let cw = self
                    .measure_text(d.composition, &self.formats.search)
                    .min(text_x + text_w - cx);
                if cw > 0.0 {
                    self.line(rt, cx, 52.0, cx + cw, 52.0, self.theme.accent, 1.2);
                }
            }
            if d.caret_on {
                let w = self.caret_x(&display, &self.formats.search);
                let cx = (text_x + w).min(text_x + text_w - 2.0);
                self.line(rt, cx, 22.0, cx, 52.0, self.theme.accent, 1.5);
            }
        } else if d.recording_hotkey {
            self.draw_text(
                rt,
                "设置呼出方式",
                &self.formats.prompt,
                Rect::new(text_x, 6.0, text_w, 15.0),
                self.theme.accent,
                None,
            );
            let hint = if d.rec_mods != 0 {
                format!("{} + …", mods_label(d.rec_mods))
            } else {
                "按组合键或双击鼠标键".to_string()
            };
            self.draw_text(
                rt,
                &hint,
                &self.formats.small,
                Rect::new(text_x, 23.0, text_w, 24.0),
                self.theme.text_dim,
                Some(&self.formats.ellipsis_small),
            );
        } else {
            let display = format!("{}{}", d.query, d.composition);
            if display.is_empty() {
                self.draw_text(
                    rt,
                    "搜索 / 拼音首字母",
                    &self.formats.placeholder,
                    Rect::new(text_x, 0.0, text_w, SEARCH_H),
                    self.theme.text_muted,
                    Some(&self.formats.ellipsis_small),
                );
            } else {
                self.draw_text(
                    rt,
                    &display,
                    &self.formats.search,
                    Rect::new(text_x, 0.0, text_w, SEARCH_H),
                    self.theme.text,
                    None,
                );
                if !d.composition.is_empty() {
                    let cx = text_x + self.measure_text(d.query, &self.formats.search);
                    let cw = self
                        .measure_text(d.composition, &self.formats.search)
                        .min(text_x + text_w - cx);
                    if cw > 0.0 {
                        self.line(rt, cx, 42.0, cx + cw, 42.0, self.theme.accent, 1.2);
                    }
                }
            }
            if d.caret_on {
                let w = self.caret_x(&display, &self.formats.search);
                let cx = (text_x + w).min(text_x + text_w - 2.0);
                self.line(rt, cx, 19.0, cx, 45.0, self.theme.accent, 1.5);
            }
        }

        // 右上角按钮：管理 / 返回
        let gr = gear_rect();
        let hovered = d.hover
            == Some(if d.view == View::Main {
                HitAction::Gear
            } else {
                HitAction::Back
            });
        self.fill_round(
            rt,
            gr,
            7.0,
            if hovered {
                self.theme.btn_hover
            } else {
                self.theme.btn_bg
            },
        );
        self.stroke_round(rt, gr, 7.0, self.theme.btn_border, 1.0);
        let label = match d.view {
            View::Main => "管理",
            View::Manage => "返回",
        };
        self.draw_text(
            rt,
            label,
            &self.formats.button,
            gr,
            if hovered {
                self.theme.text
            } else {
                self.theme.text_dim
            },
            None,
        );

        self.fill_rect(rt, 0.0, SEARCH_H - 1.0, W, 1.0, self.theme.divider);
    }

    fn draw_scrollbar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        track_x: f32,
        top: f32,
        height: f32,
        total: usize,
        rows: usize,
        scroll: usize,
    ) {
        if total <= rows || rows == 0 {
            return;
        }
        self.fill_round(
            rt,
            Rect::new(track_x, top, 2.5, height),
            1.25,
            self.theme.scrollbar_track,
        );
        let thumb_h = (height * rows as f32 / total as f32).max(24.0);
        let max_scroll = (total - rows) as f32;
        let frac = if max_scroll > 0.0 {
            (scroll as f32 / max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = top + (height - thumb_h) * frac;
        self.fill_round(
            rt,
            Rect::new(track_x, y, 2.5, thumb_h),
            1.25,
            self.theme.scrollbar_thumb,
        );
    }

    fn draw_empty_state(
        &self,
        rt: &ID2D1HwndRenderTarget,
        title: &str,
        hint: &str,
        top: f32,
        height: f32,
    ) {
        let cy = top + height * 0.38;
        self.draw_text(
            rt,
            title,
            &self.formats.empty,
            Rect::new(10.0, cy, W - 20.0, 26.0),
            self.theme.text_dim,
            None,
        );
        self.draw_text(
            rt,
            hint,
            &self.formats.hint,
            Rect::new(10.0, cy + 28.0, W - 20.0, 22.0),
            self.theme.text_muted,
            Some(&self.formats.ellipsis_small),
        );
    }

    fn draw_main_list(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        if d.entries.is_empty() {
            if d.scanning || !d.snapshot_ready {
                self.draw_empty_state(
                    rt,
                    "正在建立索引…",
                    "首次启动正在扫描快捷方式",
                    MAIN_LIST_TOP,
                    MAIN_ROWS as f32 * MAIN_ROW_H,
                );
            } else {
                self.draw_empty_state(
                    rt,
                    "没有找到程序",
                    "按 Ctrl+, 进入管理添加",
                    MAIN_LIST_TOP,
                    MAIN_ROWS as f32 * MAIN_ROW_H,
                );
            }
            return;
        }
        if d.results.is_empty() {
            self.draw_empty_state(
                rt,
                "没有匹配项",
                "试试更短的首字母或 Esc 清空",
                MAIN_LIST_TOP,
                MAIN_ROWS as f32 * MAIN_ROW_H,
            );
            return;
        }
        let start = d.scroll;
        let end = (d.scroll + MAIN_ROWS).min(d.results.len());
        for pos in start..end {
            let vpos = pos - d.scroll;
            let y = MAIN_LIST_TOP + vpos as f32 * MAIN_ROW_H;
            let entry_idx = d.results[pos] as usize;
            let Some(entry) = d.entries.get(entry_idx) else {
                continue;
            };
            let selected = pos == d.selected;
            let hovered = d.hover == Some(HitAction::MainRow(pos));
            let row = main_row_rect(vpos);
            if selected {
                self.fill_round(rt, row, 8.0, self.theme.selected);
                self.stroke_round(rt, row, 8.0, self.theme.selected_border, 1.0);
            } else if hovered {
                self.fill_round(rt, row, 8.0, self.theme.hover);
            }
            // 序号（1–9）
            if pos < 9 {
                let badge = Rect::new(10.0, y + 12.0, 15.0, 18.0);
                self.fill_round(
                    rt,
                    badge,
                    4.0,
                    if selected {
                        self.theme.badge_sel
                    } else {
                        self.theme.badge_bg
                    },
                );
                self.draw_text(
                    rt,
                    &(pos + 1).to_string(),
                    &self.formats.badge,
                    badge,
                    if selected {
                        self.theme.accent_text
                    } else {
                        self.theme.text_dim
                    },
                    None,
                );
            }
            // 图标
            let icon_rect = Rect::new(29.0, y + 8.0, 26.0, 26.0);
            if !self.draw_icon(rt, entry, icon_rect.x, icon_rect.y, icon_rect.w, d.icons) {
                self.draw_placeholder(rt, entry, icon_rect, 6.0, !entry.available);
            }
            // 名称
            let row_right = row.right();
            let name_x = 60.0;
            let avail = entry.available;
            let name_w = if avail {
                row_right - name_x - 4.0
            } else {
                row_right - name_x - 30.0
            };
            self.draw_text(
                rt,
                &entry.name,
                &self.formats.name,
                Rect::new(name_x, y, name_w, MAIN_ROW_H),
                if avail {
                    self.theme.text
                } else {
                    self.theme.text_muted
                },
                Some(&self.formats.ellipsis_name),
            );
            if !avail {
                self.draw_text(
                    rt,
                    "失效",
                    &self.formats.small_right,
                    Rect::new(row_right - 30.0, y, 26.0, MAIN_ROW_H),
                    self.theme.chip_text,
                    None,
                );
            }
        }
        self.draw_scrollbar(
            rt,
            W - 25.0,
            MAIN_LIST_TOP + 4.0,
            MAIN_ROWS as f32 * MAIN_ROW_H - 8.0,
            d.results.len(),
            MAIN_ROWS,
            d.scroll,
        );
    }

    fn draw_pinyin_sidebar(&self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        if d.results.is_empty() {
            return;
        }
        let mut avail = [false; SIDEBAR_LETTERS];
        for &i in d.results {
            if let Some(e) = d.entries.get(i as usize) {
                avail[entry_letter_index(e)] = true;
            }
        }
        let current = d
            .results
            .get(d.selected)
            .and_then(|&i| d.entries.get(i as usize))
            .map(entry_letter_index);
        for i in 0..SIDEBAR_LETTERS {
            let r = sidebar_letter_rect(i);
            let active = if d.sidebar_drag {
                d.sidebar_hover == Some(i)
            } else {
                current == Some(i) && avail[i]
            };
            let hovered = d.hover == Some(HitAction::SidebarLetter(i));
            if active {
                let pill = Rect::new(r.x + 0.5, r.y + 0.8, r.w - 1.0, r.h - 1.6);
                self.fill_round(rt, pill, 4.5, self.theme.sidebar_pill);
            } else if hovered {
                let pill = Rect::new(r.x + 0.5, r.y + 0.8, r.w - 1.0, r.h - 1.6);
                self.fill_round(rt, pill, 4.5, self.theme.hover);
            }
            let color = if active {
                self.theme.accent_text
            } else if avail[i] {
                self.theme.text_dim
            } else {
                rgba(self.theme.text_muted, 0.55)
            };
            let label = SIDEBAR_INDEX_CHARS[i].to_string();
            self.draw_text(rt, &label, &self.formats.sidebar, r, color, None);
        }
    }

    fn draw_manage_list(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        // 工具栏（窄版网格）
        for (action, x, w, y) in TOOLBAR_ITEMS {
            let rect = toolbar_btn_rect(x, w, y);
            let hovered = d.hover == Some(HitAction::Toolbar(action));
            let is_rec = action == ToolbarAction::Hotkey && d.recording_hotkey;
            let is_on = match action {
                ToolbarAction::IncludeUwp => d.config.include_uwp,
                ToolbarAction::CustomMode => d.config.custom_mode,
                ToolbarAction::RecentTop => d.config.recent_top_enabled,
                ToolbarAction::SortMode => d.config.sort_mode == crate::model::SortMode::Frequency,
                ToolbarAction::PinReorder => d.reorder_pins,
                _ => false,
            };
            self.fill_round(
                rt,
                rect,
                6.0,
                if hovered {
                    self.theme.btn_hover
                } else {
                    self.theme.btn_bg
                },
            );
            self.stroke_round(
                rt,
                rect,
                6.0,
                if is_rec || is_on {
                    self.theme.accent
                } else {
                    self.theme.btn_border
                },
                1.0,
            );
            let label = match action {
                ToolbarAction::AddProgram => "+ 添加程序".to_string(),
                ToolbarAction::AddUrl => "+ 添加网址".to_string(),
                ToolbarAction::Hotkey => {
                    if d.recording_hotkey {
                        if d.rec_mods == 0 {
                            "呼出: 请按…".to_string()
                        } else {
                            format!("呼出: {} + …", mods_label(d.rec_mods))
                        }
                    } else {
                        format!("呼出: {}", d.config.trigger.label())
                    }
                }
                ToolbarAction::Autostart => {
                    if d.config.autostart {
                        "开机启动: 开".to_string()
                    } else {
                        "开机启动: 关".to_string()
                    }
                }
                ToolbarAction::Refresh => "刷新索引".to_string(),
                ToolbarAction::IncludeUwp => {
                    if d.config.include_uwp {
                        "UWP 版: 开".to_string()
                    } else {
                        "UWP 版: 关".to_string()
                    }
                }
                ToolbarAction::CustomMode => {
                    if d.config.custom_mode {
                        "自定义模式: 开".to_string()
                    } else {
                        "自定义模式: 关".to_string()
                    }
                }
                ToolbarAction::CustomPaths => {
                    format!("路径: {} 个", d.config.custom_paths.len())
                }
                ToolbarAction::RecentTop => {
                    if d.config.recent_top_enabled {
                        "最近: 开".to_string()
                    } else {
                        "最近: 关".to_string()
                    }
                }
                ToolbarAction::SortMode => match d.config.sort_mode {
                    crate::model::SortMode::Pinyin => "排序: 拼音".to_string(),
                    crate::model::SortMode::Frequency => "排序: 频率".to_string(),
                },
                ToolbarAction::PinReorder => {
                    if d.reorder_pins {
                        "完成排序".to_string()
                    } else {
                        "置顶排序".to_string()
                    }
                }
            };
            let color = if is_rec || is_on {
                self.theme.accent
            } else if hovered {
                self.theme.text
            } else {
                self.theme.text_dim
            };
            self.draw_text(rt, &label, &self.formats.button, rect, color, None);
        }
        self.fill_rect(rt, 0.0, MANAGE_LIST_TOP - 4.0, W, 1.0, self.theme.divider);

        if d.manage_results.is_empty() {
            let (title, hint) = if d.entries.is_empty() {
                ("还没有可管理的项目", "点击上方「+ 添加程序」")
            } else {
                ("没有匹配的项目", "按 Esc 清空搜索条件")
            };
            self.draw_empty_state(
                rt,
                title,
                hint,
                MANAGE_LIST_TOP,
                MANAGE_ROWS as f32 * MANAGE_ROW_H,
            );
            return;
        }

        let start = d.manage_scroll;
        let end = (d.manage_scroll + MANAGE_ROWS).min(d.manage_results.len());
        for pos in start..end {
            let vpos = pos - d.manage_scroll;
            let y = MANAGE_LIST_TOP + vpos as f32 * MANAGE_ROW_H;
            let entry_idx = d.manage_results[pos] as usize;
            let Some(entry) = d.entries.get(entry_idx) else {
                continue;
            };
            let hidden = d.hidden.contains(&entry.id);
            let pinned = d.config.pinned.contains(&entry.id);
            let selected = pos == d.manage_selected;
            let hovered_row = d.hover == Some(HitAction::ManageRow(pos));
            let row = manage_row_rect(vpos);
            if selected {
                self.fill_round(rt, row, 8.0, self.theme.selected);
            } else if hovered_row {
                self.fill_round(rt, row, 8.0, self.theme.hover);
            }
            let icon_rect = Rect::new(11.0, y + 4.0, 21.0, 21.0);
            if !self.draw_icon(rt, entry, icon_rect.x, icon_rect.y, 21.0, d.icons) {
                self.draw_placeholder(rt, entry, icon_rect, 5.0, hidden || !entry.available);
            }
            let name_color = if hidden || !entry.available {
                self.theme.text_muted
            } else {
                self.theme.text
            };
            self.draw_text(
                rt,
                &entry.name,
                &self.formats.name,
                Rect::new(39.0, y + 2.0, W - 47.0, 22.0),
                name_color,
                Some(&self.formats.ellipsis_name),
            );
            let buttons = manage_row_buttons(vpos, entry.manual, d.reorder_pins);
            let status_right = buttons
                .first()
                .map(|(_, r)| r.x - 3.0)
                .unwrap_or(W - 8.0);
            let status_text = if d.reorder_pins {
                let rank = d
                    .config
                    .pinned
                    .iter()
                    .position(|x| *x == entry.id)
                    .map(|i| i + 1)
                    .unwrap_or(0);
                format!("第 {rank} 位")
            } else if hidden {
                "已隐藏".to_string()
            } else if !entry.available {
                "失效".to_string()
            } else if pinned {
                "已置顶".to_string()
            } else {
                entry.source.label().to_string()
            };
            let status_color = if d.reorder_pins || hidden || !entry.available {
                self.theme.chip_text
            } else if pinned {
                self.theme.accent
            } else {
                self.theme.text_muted
            };
            self.draw_text(
                rt,
                &status_text,
                &self.formats.small,
                Rect::new(39.0, y + 25.0, (status_right - 39.0).max(20.0), 18.0),
                status_color,
                Some(&self.formats.ellipsis_small),
            );
            // 行内按钮
            for (action, rect) in buttons {
                let hovered = d.hover == Some(HitAction::RowButton(pos, action));
                let is_delete = action == RowAction::Delete;
                let is_accent = (action == RowAction::Pin && pinned && !d.reorder_pins)
                    || (action == RowAction::Pin && d.reorder_pins);
                let bg = if hovered {
                    if is_delete {
                        self.theme.danger_bg
                    } else {
                        self.theme.btn_hover
                    }
                } else {
                    self.theme.btn_bg
                };
                self.fill_round(rt, rect, 5.0, bg);
                self.stroke_round(
                    rt,
                    rect,
                    5.0,
                    if is_accent {
                        self.theme.accent
                    } else {
                        self.theme.btn_border
                    },
                    1.0,
                );
                let label = match action {
                    RowAction::Alias => "别名",
                    RowAction::ToggleHide => {
                        if hidden {
                            "恢复"
                        } else {
                            "隐藏"
                        }
                    }
                    RowAction::Rename => "改名",
                    RowAction::Delete => "删除",
                    RowAction::Pin => {
                        if d.reorder_pins || pinned {
                            "取消"
                        } else {
                            "置顶"
                        }
                    }
                    RowAction::MoveUp => "上移",
                    RowAction::MoveDown => "下移",
                };
                let color = if is_delete {
                    if hovered {
                        self.theme.danger_text
                    } else {
                        self.theme.text_dim
                    }
                } else if is_accent {
                    self.theme.accent
                } else if hovered {
                    self.theme.text
                } else {
                    self.theme.text_dim
                };
                self.draw_text(rt, label, &self.formats.button, rect, color, None);
            }
        }
        self.draw_scrollbar(
            rt,
            W - 5.0,
            MANAGE_LIST_TOP + 4.0,
            MANAGE_ROWS as f32 * MANAGE_ROW_H - 8.0,
            d.manage_results.len(),
            MANAGE_ROWS,
            d.manage_scroll,
        );
    }

    fn draw_footer(&self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        self.fill_rect(rt, 0.0, FOOTER_TOP, W, 1.0, self.theme.divider);
        if !d.status.is_empty() {
            self.draw_text(
                rt,
                d.status,
                &self.formats.footer,
                Rect::new(8.0, FOOTER_TOP, W - 16.0, H - FOOTER_TOP),
                self.theme.chip_text,
                Some(&self.formats.ellipsis_small),
            );
            return;
        }
        let hint = match d.view {
            View::Main => "↑↓ 选择 · Enter 启动 · Esc 收起",
            View::Manage => {
                if d.reorder_pins {
                    "上移/下移调整顺序 · Esc 返回"
                } else {
                    "Enter 隐藏/恢复 · Esc 返回"
                }
            }
        };
        self.draw_text(
            rt,
            hint,
            &self.formats.footer,
            Rect::new(8.0, FOOTER_TOP, W - 64.0, H - FOOTER_TOP),
            self.theme.text_muted,
            Some(&self.formats.ellipsis_small),
        );
        let right = match d.view {
            View::Main => {
                if d.query.trim().is_empty() {
                    format!("共 {} 项", d.visible_total)
                } else {
                    format!("找到 {} 项", d.results.len())
                }
            }
            View::Manage => {
                if d.reorder_pins {
                    format!("{} 项", d.manage_results.len())
                } else {
                    format!("{} 项", d.entries.len())
                }
            }
        };
        self.draw_text(
            rt,
            &right,
            &self.formats.footer_right,
            Rect::new(W - 58.0, FOOTER_TOP, 50.0, H - FOOTER_TOP),
            self.theme.text_muted,
            None,
        );
    }
}

pub fn mods_label(mods: u32) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if mods & crate::model::MOD_CONTROL != 0 {
        parts.push("Ctrl");
    }
    if mods & crate::model::MOD_ALT != 0 {
        parts.push("Alt");
    }
    if mods & crate::model::MOD_SHIFT != 0 {
        parts.push("Shift");
    }
    if mods & crate::model::MOD_WIN != 0 {
        parts.push("Win");
    }
    if parts.is_empty() {
        "无修饰键".to_string()
    } else {
        parts.join(" + ")
    }
}

// 供以后调试：避免未使用告警
#[allow(dead_code)]
fn _keep_types(_: &RECT, _: D2D_SIZE_F, _: PCWSTR) {}