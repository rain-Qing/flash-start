use crate::model::AppPaths;
use crate::storage::{icon_cache_path, ICON_MAGIC};
use std::ffi::c_void;
use std::path::Path;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, DIBSECTION, HBITMAP, HGDIOBJ, RGBQUAD,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Shell::{
    SHCreateItemFromParsingName, SHGetFileInfoW, IShellItemImageFactory, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Clone, Debug)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    /// 预乘 Alpha 的 BGRA，自上而下
    pub pixels: Vec<u8>,
}

impl IconImage {
    fn from_bgra(mut bgra: Vec<u8>, width: u32, height: u32) -> Self {
        // 若全部 alpha 为 0，则视为不透明
        let any_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
        if !any_alpha {
            for p in bgra.chunks_exact_mut(4) {
                p[3] = 255;
            }
        } else {
            for p in bgra.chunks_exact_mut(4) {
                let a = p[3] as u32;
                p[0] = ((p[0] as u32 * a) / 255) as u8;
                p[1] = ((p[1] as u32 * a) / 255) as u8;
                p[2] = ((p[2] as u32 * a) / 255) as u8;
            }
        }
        IconImage {
            width,
            height,
            pixels: bgra,
        }
    }
}

pub fn load_cached_icon(paths: &AppPaths, id: u64) -> Option<IconImage> {
    let p = icon_cache_path(paths, id);
    let bytes = std::fs::read(p).ok()?;
    if bytes.len() < 16 || &bytes[0..4] != ICON_MAGIC {
        return None;
    }
    let w = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let flags = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    if flags != 0 {
        return None;
    }
    let need = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bytes.len() != 16 + need || w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    Some(IconImage {
        width: w,
        height: h,
        pixels: bytes[16..].to_vec(),
    })
}

pub fn save_cached_icon(paths: &AppPaths, id: u64, img: &IconImage) {
    let _ = paths.ensure_dirs();
    let p = icon_cache_path(paths, id);
    let mut out = Vec::with_capacity(16 + img.pixels.len());
    out.extend_from_slice(ICON_MAGIC);
    out.extend_from_slice(&img.width.to_le_bytes());
    out.extend_from_slice(&img.height.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&img.pixels);
    let tmp = p.with_extension("bin.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

struct HbmpGuard(HBITMAP);
impl Drop for HbmpGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0 .0));
            }
        }
    }
}

struct IconGuard(HICON);
impl Drop for IconGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}

unsafe fn hbitmap_to_image(hbmp: HBITMAP) -> Option<IconImage> {
    if hbmp.is_invalid() {
        return None;
    }
    let _guard = HbmpGuard(hbmp);
    // 优先直接读取 DIB section 的像素，alpha 保留最完整
    let mut ds = DIBSECTION::default();
    let got = GetObjectW(
        HGDIOBJ(hbmp.0),
        std::mem::size_of::<DIBSECTION>() as i32,
        Some(&mut ds as *mut _ as *mut c_void),
    );
    if got > 0
        && !ds.dsBm.bmBits.is_null()
        && ds.dsBm.bmBitsPixel == 32
        && ds.dsBm.bmWidth > 0
        && ds.dsBm.bmHeight != 0
    {
        let w = ds.dsBm.bmWidth as u32;
        let h = ds.dsBm.bmHeight.unsigned_abs();
        if w <= 512 && h <= 512 {
            let stride = (ds.dsBm.bmWidthBytes.max((w * 4) as i32)) as usize;
            let top_down = ds.dsBmih.biHeight < 0;
            let src = std::slice::from_raw_parts(ds.dsBm.bmBits as *const u8, stride * h as usize);
            let mut out = vec![0u8; (w * h * 4) as usize];
            for y in 0..h as usize {
                let sy = if top_down { y } else { h as usize - 1 - y };
                out[y * w as usize * 4..(y + 1) * w as usize * 4]
                    .copy_from_slice(&src[sy * stride..sy * stride + w as usize * 4]);
            }
            return Some(IconImage::from_bgra(out, w, h));
        }
    }
    // 回退：GetDIBits
    let mut bm = windows::Win32::Graphics::Gdi::BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(hbmp.0),
        std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    );
    if got <= 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    let w = bm.bmWidth as u32;
    let h = bm.bmHeight as u32;
    hbitmap_region_to_image(hbmp, w, h)
}

unsafe fn hbitmap_region_to_image(hbmp: HBITMAP, w: u32, h: u32) -> Option<IconImage> {
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let hdc = GetDC(None);
    if hdc.is_invalid() {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: -(h as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    bmi.bmiColors = [RGBQUAD::default(); 1];
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(
        hdc,
        hbmp,
        0,
        h,
        Some(buf.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let _ = ReleaseDC(None, hdc);
    if lines <= 0 {
        return None;
    }
    Some(IconImage::from_bgra(buf, w, h))
}

unsafe fn via_shell_item(source: &str, size: u32) -> Option<IconImage> {
    let path = if let Some(aumid) = source.strip_prefix("uwp:") {
        format!("shell:AppsFolder\\{aumid}")
    } else {
        source.to_string()
    };
    let wpath = wide(&path);
    let item: windows::Win32::UI::Shell::IShellItem = SHCreateItemFromParsingName(
        PCWSTR(wpath.as_ptr()),
        None::<&windows::Win32::System::Com::IBindCtx>,
    )
    .ok()?;
    let factory: IShellItemImageFactory = item.cast().ok()?;
    let hbmp = factory
        .GetImage(
            windows::Win32::Foundation::SIZE {
                cx: size as i32,
                cy: size as i32,
            },
            windows::Win32::UI::Shell::SIIGBF(
                windows::Win32::UI::Shell::SIIGBF_ICONONLY.0
                    | windows::Win32::UI::Shell::SIIGBF_BIGGERSIZEOK.0,
            ),
        )
        .ok()?;
    hbitmap_to_image(hbmp)
}

unsafe fn via_shgetfileinfo(source: &str) -> Option<IconImage> {
    let path = if let Some(aumid) = source.strip_prefix("uwp:") {
        format!("shell:AppsFolder\\{aumid}")
    } else {
        source.to_string()
    };
    let wpath = wide(&path);
    let mut shfi = SHFILEINFOW::default();
    let r = SHGetFileInfoW(
        PCWSTR(wpath.as_ptr()),
        FILE_ATTRIBUTE_NORMAL,
        Some(&mut shfi),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if r == 0 || shfi.hIcon.is_invalid() {
        return None;
    }
    let _guard = IconGuard(shfi.hIcon);
    let mut ii = ICONINFO::default();
    if GetIconInfo(shfi.hIcon, &mut ii).is_err() {
        return None;
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    }
    if ii.hbmColor.is_invalid() {
        return None;
    }
    let _bguard = HbmpGuard(ii.hbmColor);
    let mut bm = windows::Win32::Graphics::Gdi::BITMAP::default();
    let got = GetObjectW(
        HGDIOBJ(ii.hbmColor.0),
        std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    );
    if got <= 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    hbitmap_region_to_image(ii.hbmColor, bm.bmWidth as u32, bm.bmHeight as u32)
}

/// 通过 Shell 提取图标（需要调用线程已初始化 COM）。
pub fn extract_icon(source: &str, size: u32) -> Option<IconImage> {
    if source.trim().is_empty() {
        return None;
    }
    unsafe {
        if let Some(img) = via_shell_item(source, size) {
            return Some(img);
        }
        via_shgetfileinfo(source)
    }
}

/// 获取条目的图标：优先内存/磁盘缓存，否则提取并写入磁盘缓存。
pub fn get_icon(paths: &AppPaths, id: u64, source: &str, size: u32) -> Option<IconImage> {
    if let Some(img) = load_cached_icon(paths, id) {
        return Some(img);
    }
    let img = extract_icon(source, size)?;
    save_cached_icon(paths, id, &img);
    Some(img)
}

pub fn icon_source_is_extractable(src: &str) -> bool {
    if src.trim().is_empty() {
        return false;
    }
    if let Some(aumid) = src.strip_prefix("uwp:") {
        return !aumid.is_empty();
    }
    Path::new(src).exists() || src.len() > 3
}