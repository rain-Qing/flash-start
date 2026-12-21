use crate::icon::IconImage;
use crate::layout::*;
use crate::model::{Config, Entry, View};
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
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ANTIALIAS_MODE_ALIASED,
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

const C_BG: Color = rgb(18, 21, 29);
const C_BORDER: Color = rgb(50, 58, 78);
const C_DIVIDER: Color = rgb(40, 46, 61);
const C_TEXT: Color = rgb(242, 245, 250);
const C_TEXT_DIM: Color = rgb(160, 171, 190);
const C_TEXT_MUTED: Color = rgb(112, 123, 144);
const C_ACCENT: Color = rgb(90, 167, 255);
const C_SELECTED: Color = rgb(33, 55, 90);
const C_HOVER: Color = rgb(34, 41, 56);
const C_BADGE_BG: Color = rgb(40, 47, 63);
const C_BADGE_SEL: Color = rgb(46, 80, 126);
const C_BTN_BG: Color = rgb(33, 39, 53);
const C_BTN_HOVER: Color = rgb(47, 57, 78);
const C_BTN_BORDER: Color = rgb(56, 66, 88);
const C_CHIP_BG: Color = rgb(62, 48, 29);
const C_CHIP_TEXT: Color = rgb(232, 179, 106);
const C_DANGER_BG: Color = rgb(88, 42, 50);
const C_DANGER_TEXT: Color = rgb(255, 160, 160);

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
            let search = make_format(&dwrite, 19.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt search: {e:?}"))?;
            let placeholder = make_format(&dwrite, 17.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt placeholder: {e:?}"))?;
            let prompt = make_format(&dwrite, 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt prompt: {e:?}"))?;
            let name = make_format(&dwrite, 15.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt name: {e:?}"))?;
            let small = make_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt small: {e:?}"))?;
            let small_right = make_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)
                .map_err(|e| format!("fmt small_right: {e:?}"))?;
            let footer = make_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)
                .map_err(|e| format!("fmt footer: {e:?}"))?;
            let footer_right = make_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)
                .map_err(|e| format!("fmt footer_right: {e:?}"))?;
            let button = make_format(&dwrite, 12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt button: {e:?}"))?;
            let badge = make_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt badge: {e:?}"))?;
            let empty = make_format(&dwrite, 15.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt empty: {e:?}"))?;
            let hint = make_format(&dwrite, 12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)
                .map_err(|e| format!("fmt hint: {e:?}"))?;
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
                    ellipsis_name,
                    ellipsis_small,
                },
                bitmaps: HashMap::new(),
                dpi: 96.0,
                rt_px: (0, 0),
                hwnd: HWND::default(),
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
                let Some(brush) = &self.brush else { return true };
                let _ = brush;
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
        self.fill_round(rt, rect, radius, C_BADGE_BG);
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
            if dim { C_TEXT_MUTED } else { C_ACCENT },
            None,
        );
    }

    pub fn paint(&mut self, data: &PaintData) -> PaintResult {
        if self.rt.is_none() || self.brush.is_none() {
            return PaintResult::Recreate;
        }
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
                r: C_BG[0],
                g: C_BG[1],
                b: C_BG[2],
                a: 1.0,
            }));
        }
        // 外边框
        self.stroke_round(
            rt,
            Rect::new(0.5, 0.5, W - 1.0, H - 1.0),
            15.5,
            C_BORDER,
            1.0,
        );

        self.draw_search_bar(rt, d);
        match d.view {
            View::Main => self.draw_main_list(rt, d),
            View::Manage => self.draw_manage_list(rt, d),
        }
        self.draw_footer(rt, d);
    }

    fn draw_search_bar(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        // 搜索图标
        let active = !d.query.is_empty() || d.edit_buffer.is_some() || d.recording_hotkey;
        let icon_c = if active { C_ACCENT } else { C_TEXT_MUTED };
        if let Some(brush) = &self.brush {
            self.set_color(icon_c);
            unsafe {
                let _ = brush;
                let ellipse = D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: 29.0, y: 33.0 },
                    radiusX: 6.2,
                    radiusY: 6.2,
                };
                let _ = rt.DrawEllipse(
                    &ellipse,
                    self.brush.as_ref().unwrap(),
                    1.7,
                    None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
                );
            }
        }
        self.line(rt, 33.6, 37.8, 38.6, 42.8, icon_c, 1.8);

        let text_x = 52.0;
        let right_limit = gear_rect().x - 12.0;
        let text_w = right_limit - text_x;

        if let Some(prompt) = d.edit_prompt {
            self.draw_text(
                rt,
                prompt,
                &self.formats.prompt,
                Rect::new(text_x, 8.0, text_w, 18.0),
                C_ACCENT,
                None,
            );
            let buf = d.edit_buffer.unwrap_or("");
            let display = format!("{buf}{}", d.composition);
            let area = Rect::new(text_x, 28.0, text_w, 32.0);
            self.draw_text(rt, &display, &self.formats.search, area, C_TEXT, None);
            if !d.composition.is_empty() && !buf.is_empty() {
                let cx = text_x + self.measure_text(buf, &self.formats.search);
                let cw = self.measure_text(d.composition, &self.formats.search).min(text_x + text_w - cx);
                if cw > 0.0 {
                    self.line(rt, cx, 57.0, cx + cw, 57.0, C_ACCENT, 1.2);
                }
            }
            if d.caret_on {
                let w = self.caret_x(&display, &self.formats.search);
                let cx = (text_x + w).min(text_x + text_w - 2.0);
                self.line(rt, cx, 30.0, cx, 56.0, C_ACCENT, 1.6);
            }
        } else if d.recording_hotkey {
            self.draw_text(
                rt,
                "请按下新的全局热键…（Esc 取消）",
                &self.formats.search,
                Rect::new(text_x, 0.0, text_w, SEARCH_H),
                C_ACCENT,
                None,
            );
        } else {
            let display = format!("{}{}", d.query, d.composition);
            if display.is_empty() {
                self.draw_text(
                    rt,
                    "输入名称或拼音首字母，如 wx / weixin",
                    &self.formats.placeholder,
                    Rect::new(text_x, 0.0, text_w, SEARCH_H),
                    C_TEXT_MUTED,
                    None,
                );
            } else {
                self.draw_text(
                    rt,
                    &display,
                    &self.formats.search,
                    Rect::new(text_x, 0.0, text_w, SEARCH_H),
                    C_TEXT,
                    None,
                );
                if !d.composition.is_empty() {
                    let cx = text_x + self.measure_text(d.query, &self.formats.search);
                    let cw = self.measure_text(d.composition, &self.formats.search).min(text_x + text_w - cx);
                    if cw > 0.0 {
                        self.line(rt, cx, 48.0, cx + cw, 48.0, C_ACCENT, 1.2);
                    }
                }
            }
            if d.caret_on {
                let w = self.caret_x(&display, &self.formats.search);
                let cx = (text_x + w).min(text_x + text_w - 2.0);
                self.line(rt, cx, 21.0, cx, 47.0, C_ACCENT, 1.6);
            }
        }

        // 右上角按钮：管理 / 返回
        let gr = gear_rect();
        let hovered = d.hover == Some(if d.view == View::Main {
            HitAction::Gear
        } else {
            HitAction::Back
        });
        self.fill_round(
            rt,
            gr,
            8.0,
            if hovered { C_BTN_HOVER } else { C_BTN_BG },
        );
        self.stroke_round(rt, gr, 8.0, C_BTN_BORDER, 1.0);
        let label = match d.view {
            View::Main => "管理",
            View::Manage => "← 返回",
        };
        self.draw_text(
            rt,
            label,
            &self.formats.button,
            gr,
            if hovered { C_TEXT } else { C_TEXT_DIM },
            None,
        );

        // 分隔线
        self.fill_rect(rt, 0.0, SEARCH_H - 1.0, W, 1.0, C_DIVIDER);
    }

    fn draw_scrollbar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        top: f32,
        height: f32,
        total: usize,
        rows: usize,
        scroll: usize,
    ) {
        if total <= rows || rows == 0 {
            return;
        }
        let track_x = W - 7.0;
        self.fill_round(
            rt,
            Rect::new(track_x, top, 3.0, height),
            1.5,
            [0.18, 0.21, 0.27, 1.0],
        );
        let thumb_h = (height * rows as f32 / total as f32).max(26.0);
        let max_scroll = (total - rows) as f32;
        let frac = if max_scroll > 0.0 {
            (scroll as f32 / max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = top + (height - thumb_h) * frac;
        self.fill_round(
            rt,
            Rect::new(track_x, y, 3.0, thumb_h),
            1.5,
            [0.42, 0.48, 0.60, 1.0],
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
        let cy = top + height * 0.40;
        self.draw_text(
            rt,
            title,
            &self.formats.empty,
            Rect::new(20.0, cy, W - 40.0, 30.0),
            C_TEXT_DIM,
            None,
        );
        self.draw_text(
            rt,
            hint,
            &self.formats.hint,
            Rect::new(20.0, cy + 34.0, W - 40.0, 24.0),
            C_TEXT_MUTED,
            None,
        );
    }

    fn draw_main_list(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        if d.entries.is_empty() {
            if d.scanning || !d.snapshot_ready {
                self.draw_empty_state(
                    rt,
                    "正在建立索引…",
                    "首次启动需要扫描开始菜单与桌面快捷方式",
                    MAIN_LIST_TOP,
                    MAIN_ROWS as f32 * MAIN_ROW_H,
                );
            } else {
                self.draw_empty_state(
                    rt,
                    "没有找到任何程序",
                    "按 Ctrl+, 进入管理，手动添加程序或网址",
                    MAIN_LIST_TOP,
                    MAIN_ROWS as f32 * MAIN_ROW_H,
                );
            }
            return;
        }
        if d.results.is_empty() {
            self.draw_empty_state(
                rt,
                "没有找到匹配的程序",
                "试试更短的首字母，或按 Esc 清空搜索",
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
                self.fill_round(rt, row, 10.0, C_SELECTED);
                self.stroke_round(
                    rt,
                    row,
                    10.0,
                    [0.35, 0.56, 0.85, 0.55],
                    1.0,
                );
            } else if hovered {
                self.fill_round(rt, row, 10.0, C_HOVER);
            }
            // 序号
            if pos < 9 {
                let badge = Rect::new(20.0, y + 11.0, 22.0, 22.0);
                self.fill_round(
                    rt,
                    badge,
                    6.0,
                    if selected { C_BADGE_SEL } else { C_BADGE_BG },
                );
                self.draw_text(
                    rt,
                    &(pos + 1).to_string(),
                    &self.formats.badge,
                    badge,
                    if selected { C_TEXT } else { C_TEXT_DIM },
                    None,
                );
            }
            // 图标
            let icon_rect = Rect::new(52.0, y + 6.0, 32.0, 32.0);
            if !self.draw_icon(rt, entry, icon_rect.x, icon_rect.y, icon_rect.w, d.icons) {
                self.draw_placeholder(rt, entry, icon_rect, 7.0, !entry.available);
            }
            // 名称
            let name_color = if entry.available { C_TEXT } else { C_TEXT_MUTED };
            self.draw_text(
                rt,
                &entry.name,
                &self.formats.name,
                Rect::new(94.0, y, W - 94.0 - 118.0, MAIN_ROW_H),
                name_color,
                Some(&self.formats.ellipsis_name),
            );
            // 来源 / 状态
            let (src_text, src_color) = if !entry.available {
                ("路径失效", C_CHIP_TEXT)
            } else {
                (entry.source.label(), C_TEXT_MUTED)
            };
            self.draw_text(
                rt,
                src_text,
                &self.formats.small_right,
                Rect::new(W - 118.0, y, 96.0, MAIN_ROW_H),
                src_color,
                None,
            );
        }
        self.draw_scrollbar(
            rt,
            MAIN_LIST_TOP + 4.0,
            MAIN_ROWS as f32 * MAIN_ROW_H - 8.0,
            d.results.len(),
            MAIN_ROWS,
            d.scroll,
        );
    }

    fn draw_chip(&self, rt: &ID2D1HwndRenderTarget, rect: Rect, text: &str, bg: Color, fg: Color) {
        self.fill_round(rt, rect, 6.0, bg);
        self.draw_text(rt, text, &self.formats.small, rect, fg, None);
    }

    fn draw_manage_list(&mut self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        // 工具栏（两行）
        for (action, x, w, y) in TOOLBAR_ITEMS {
            let rect = toolbar_btn_rect(x, w, y);
            let hovered = d.hover == Some(HitAction::Toolbar(action));
            let is_rec = action == ToolbarAction::Hotkey && d.recording_hotkey;
            let is_on = match action {
                ToolbarAction::IncludeUwp => d.config.include_uwp,
                ToolbarAction::CustomMode => d.config.custom_mode,
                _ => false,
            };
            self.fill_round(
                rt,
                rect,
                8.0,
                if hovered { C_BTN_HOVER } else { C_BTN_BG },
            );
            self.stroke_round(
                rt,
                rect,
                8.0,
                if is_rec || is_on { C_ACCENT } else { C_BTN_BORDER },
                1.0,
            );
            let label = match action {
                ToolbarAction::AddProgram => "+ 添加程序".to_string(),
                ToolbarAction::AddUrl => "+ 添加网址".to_string(),
                ToolbarAction::Hotkey => {
                    if d.recording_hotkey {
                        let preview = if d.rec_mods == 0 {
                            "按下组合键…".to_string()
                        } else {
                            format!("{} + …", mods_label(d.rec_mods))
                        };
                        format!("热键: {preview}")
                    } else {
                        format!(
                            "热键: {}",
                            crate::discovery::hotkey_label(d.config.hotkey.mods, d.config.hotkey.vk)
                        )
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
            };
            let color = if is_rec || is_on {
                C_ACCENT
            } else if hovered {
                C_TEXT
            } else {
                C_TEXT_DIM
            };
            self.draw_text(rt, &label, &self.formats.button, rect, color, None);
        }
        let scan_hint = if d.config.custom_mode {
            "仅读取所选路径下的快捷方式"
        } else {
            "点击「路径」管理自定义文件夹"
        };
        self.draw_text(
            rt,
            scan_hint,
            &self.formats.small,
            Rect::new(438.0, 106.0, 226.0, 28.0),
            C_TEXT_MUTED,
            Some(&self.formats.ellipsis_small),
        );
        self.fill_rect(rt, 0.0, MANAGE_LIST_TOP - 6.0, W, 1.0, C_DIVIDER);

        if d.manage_results.is_empty() {
            let (title, hint) = if d.entries.is_empty() {
                (
                    "还没有可管理的项目",
                    "点击上方「+ 添加程序」或「+ 添加网址」，也可以等待索引完成",
                )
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
            let selected = pos == d.manage_selected;
            let hovered_row = d.hover == Some(HitAction::ManageRow(pos));
            let row = manage_row_rect(vpos);
            if selected {
                self.fill_round(rt, row, 9.0, C_SELECTED);
            } else if hovered_row {
                self.fill_round(rt, row, 9.0, C_HOVER);
            }
            // 图标 24
            let icon_rect = Rect::new(20.0, y + 9.0, 24.0, 24.0);
            if !self.draw_icon(rt, entry, icon_rect.x, icon_rect.y, 24.0, d.icons) {
                self.draw_placeholder(rt, entry, icon_rect, 6.0, hidden || !entry.available);
            }
            let manual = entry.manual;
            let (name_w, src_rect) = if manual {
                (316.0, Rect::new(374.0, y, 96.0, MANAGE_ROW_H))
            } else {
                (382.0, Rect::new(440.0, y, 92.0, MANAGE_ROW_H))
            };
            let name_color = if hidden {
                C_TEXT_MUTED
            } else if entry.available {
                C_TEXT
            } else {
                C_TEXT_MUTED
            };
            self.draw_text(
                rt,
                &entry.name,
                &self.formats.name,
                Rect::new(54.0, y, name_w, MANAGE_ROW_H),
                name_color,
                Some(&self.formats.ellipsis_name),
            );
            if hidden {
                let chip = if manual {
                    Rect::new(378.0, y + 10.0, 54.0, 22.0)
                } else {
                    Rect::new(456.0, y + 10.0, 54.0, 22.0)
                };
                self.draw_chip(rt, chip, "已隐藏", C_CHIP_BG, C_CHIP_TEXT);
            } else if !entry.available {
                let chip = if manual {
                    Rect::new(378.0, y + 10.0, 54.0, 22.0)
                } else {
                    Rect::new(456.0, y + 10.0, 54.0, 22.0)
                };
                self.draw_chip(rt, chip, "失效", C_CHIP_BG, C_CHIP_TEXT);
            } else {
                self.draw_text(
                    rt,
                    entry.source.label(),
                    &self.formats.small,
                    src_rect,
                    C_TEXT_MUTED,
                    None,
                );
            }
            // 行内按钮
            for (action, rect) in manage_row_buttons(vpos, manual) {
                let hovered = d.hover == Some(HitAction::RowButton(pos, action));
                let is_delete = action == RowAction::Delete;
                let bg = if hovered {
                    if is_delete {
                        C_DANGER_BG
                    } else {
                        C_BTN_HOVER
                    }
                } else {
                    C_BTN_BG
                };
                self.fill_round(rt, rect, 6.0, bg);
                self.stroke_round(rt, rect, 6.0, C_BTN_BORDER, 1.0);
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
                };
                let color = if is_delete {
                    if hovered {
                        C_DANGER_TEXT
                    } else {
                        C_TEXT_DIM
                    }
                } else if hovered {
                    C_TEXT
                } else {
                    C_TEXT_DIM
                };
                self.draw_text(rt, label, &self.formats.button, rect, color, None);
            }
        }
        self.draw_scrollbar(
            rt,
            MANAGE_LIST_TOP + 4.0,
            MANAGE_ROWS as f32 * MANAGE_ROW_H - 8.0,
            d.manage_results.len(),
            MANAGE_ROWS,
            d.manage_scroll,
        );
    }

    fn draw_footer(&self, rt: &ID2D1HwndRenderTarget, d: &PaintData) {
        self.fill_rect(rt, 0.0, FOOTER_TOP, W, 1.0, C_DIVIDER);
        let hint = match d.view {
            View::Main => "↑↓ 选择   Enter 启动   1–9 快速启动   Esc 收起",
            View::Manage => "↑↓ 选择   Enter 隐藏/恢复   Esc 返回   Del 删除手动项",
        };
        let hint_w = if d.status.is_empty() { W - 190.0 } else { 420.0 };
        self.draw_text(
            rt,
            hint,
            &self.formats.footer,
            Rect::new(20.0, FOOTER_TOP, hint_w, H - FOOTER_TOP),
            C_TEXT_MUTED,
            None,
        );
        if !d.status.is_empty() {
            self.draw_text(
                rt,
                d.status,
                &self.formats.footer_right,
                Rect::new(W - 300.0, FOOTER_TOP, 282.0, H - FOOTER_TOP),
                C_CHIP_TEXT,
                Some(&self.formats.ellipsis_small),
            );
            return;
        }
        let right = match d.view {
            View::Main => {
                if d.query.trim().is_empty() {
                    format!("共 {} 项", d.visible_total)
                } else {
                    format!("找到 {} 项", d.results.len())
                }
            }
            View::Manage => format!(
                "共 {} 项 · 已隐藏 {}",
                d.entries.len(),
                d.hidden.len()
            ),
        };
        self.draw_text(
            rt,
            &right,
            &self.formats.footer_right,
            Rect::new(W - 250.0, FOOTER_TOP, 232.0, H - FOOTER_TOP),
            C_TEXT_MUTED,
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
