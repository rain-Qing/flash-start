use crate::model::{APP_VERSION, LaunchTarget, MouseButton};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU64, Ordering};
use windows::core::{w, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    BOOL, CloseHandle, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    ERROR_ALREADY_EXISTS,
};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, HBRUSH, HMONITOR, MonitorFromPoint, SetWindowRgn, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, RegisterHotKey, SetFocus, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IFileOpenDialog, ShellExecuteExW, Shell_NotifyIconW,
    IApplicationActivationManager, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BringWindowToTop, CallNextHookEx, CreateIconFromResourceEx,
    CreatePopupMenu, CreateWindowExW, DestroyMenu, FindWindowW, GetClassNameW, GetCursorPos,
    GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId, LoadCursorW,
    LoadIconW, MessageBoxW, PostMessageW, RegisterClassExW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowPos, SetWindowsHookExW, ShowWindow, TrackPopupMenu,
    UnhookWindowsHookEx, WNDCLASSEXW, WNDPROC, WINDOW_EX_STYLE, WINDOW_STYLE, CS_HREDRAW,
    CS_VREDRAW, HCURSOR, HHOOK, HICON, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, LR_DEFAULTCOLOR,
    LWA_ALPHA, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MF_CHECKED, MF_DISABLED, MF_SEPARATOR, MF_STRING,
    MSLLHOOKSTRUCT, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WH_MOUSE_LL, WM_APP, WM_NULL, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_CLIPCHILDREN,
};
pub const WINDOW_CLASS: PCWSTR = w!("FlashStartMainWindow");
pub const WM_APP_SHOW: u32 = WM_APP + 10;
pub const WM_APP_WORKER: u32 = WM_APP + 11;
pub const WM_APP_TRAY: u32 = WM_APP + 12;
pub const WM_APP_MOUSE_TRIGGER: u32 = WM_APP + 13;

const WM_MBUTTONDOWN_NUM: u32 = 0x0207;
const WM_RBUTTONDOWN_NUM: u32 = 0x0204;
const WM_XBUTTONDOWN_NUM: u32 = 0x020B;
pub const TRAY_ID: u32 = 1;
pub const HOTKEY_ID: i32 = 1;

pub const CMD_SHOW: u32 = 100;
pub const CMD_MANAGE: u32 = 101;
pub const CMD_REFRESH: u32 = 102;
pub const CMD_AUTOSTART: u32 = 103;
pub const CMD_EXIT: u32 = 104;
pub const CMD_PATH_ADD: u32 = 120;
pub const CMD_PATH_REMOVE_BASE: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Manage,
    Refresh,
    ToggleAutostart,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathMenuCommand {
    AddFolder,
    Remove(usize),
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn module_handle() -> windows::Win32::Foundation::HMODULE {
    unsafe { GetModuleHandleW(None).unwrap_or_default() }
}

pub fn set_dpi_awareness() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
}

/// 生成一个 32x32 的“闪电”应用图标（32 位带 Alpha），失败时回退系统图标。
pub fn create_app_icon() -> windows::Win32::UI::WindowsAndMessaging::HICON {
    unsafe {
        if let Ok(icon) = build_bolt_icon(32) {
            return icon;
        }
        windows::Win32::UI::WindowsAndMessaging::LoadIconW(
            None,
            windows::Win32::UI::WindowsAndMessaging::IDI_APPLICATION,
        )
        .unwrap_or_default()
    }
}

unsafe fn build_bolt_icon(size: i32) -> windows::core::Result<windows::Win32::UI::WindowsAndMessaging::HICON> {
    let n = size as usize;
    // 4x 超采样生成平滑边缘
    let ss = 4usize;
    let mut rgba = vec![0u8; n * n * 4];
    let bolt: [(f32, f32); 6] = [
        (18.5, 3.5),
        (8.5, 18.0),
        (14.8, 18.0),
        (13.0, 28.8),
        (23.8, 13.2),
        (17.2, 13.2),
    ];
    let in_bolt = |x: f32, y: f32| -> bool {
        let mut inside = false;
        let mut j = bolt.len() - 1;
        for i in 0..bolt.len() {
            let (xi, yi) = bolt[i];
            let (xj, yj) = bolt[j];
            if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
                inside = !inside;
            }
            j = i;
        }
        inside
    };
    let in_rounded = |x: f32, y: f32| -> bool {
        let r = 7.0f32;
        let cx = x.clamp(r, 32.0 - r);
        let cy = y.clamp(r, 32.0 - r);
        let dx = x - cx;
        let dy = y - cy;
        dx * dx + dy * dy <= r * r
    };
    for py in 0..n {
        for px in 0..n {
            let mut acc = [0.0f32; 4];
            let mut cnt = 0.0f32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = ((px * ss + sx) as f32 + 0.5) / ss as f32;
                    let y = ((py * ss + sy) as f32 + 0.5) / ss as f32;
                    if !in_rounded(x, y) {
                        continue;
                    }
                    cnt += 1.0;
                    let (r, g, b) = if in_bolt(x, y) {
                        (255.0, 255.0, 255.0)
                    } else {
                        let t = (x + y) / 64.0;
                        (
                            74.0 * (1.0 - t) + 52.0 * t,
                            140.0 * (1.0 - t) + 84.0 * t,
                            255.0 * (1.0 - t) + 220.0 * t,
                        )
                    };
                    acc[0] += r;
                    acc[1] += g;
                    acc[2] += b;
                    acc[3] += 1.0;
                }
            }
            let total = (ss * ss) as f32;
            let a = acc[3] / total;
            let idx = (py * n + px) * 4;
            if acc[3] > 0.0 {
                rgba[idx] = (acc[0] / acc[3]) as u8;
                rgba[idx + 1] = (acc[1] / acc[3]) as u8;
                rgba[idx + 2] = (acc[2] / acc[3]) as u8;
            }
            rgba[idx + 3] = (a * 255.0) as u8;
        }
    }
    // 组装 RT_ICON 资源：BITMAPINFOHEADER + 自下而上 BGRA + AND 掩码
    let mut data: Vec<u8> = Vec::with_capacity(40 + n * n * 4 + n * ((n + 31) / 32) * 4);
    let mut hdr = [0u32; 10];
    hdr[0] = 40;
    hdr[1] = size as u32;
    hdr[2] = (size * 2) as u32; // XOR + AND
    hdr[3] = 1 | (32 << 16);
    hdr[4] = 0; // BI_RGB
    hdr[5] = (size * size * 4) as u32;
    for w in hdr {
        data.extend_from_slice(&w.to_le_bytes());
    }
    for y in (0..n).rev() {
        for x in 0..n {
            let i = (y * n + x) * 4;
            data.push(rgba[i + 2]); // B
            data.push(rgba[i + 1]); // G
            data.push(rgba[i]); // R
            data.push(rgba[i + 3]); // A
        }
    }
    let mask_row = ((n + 31) / 32) * 4;
    data.extend(std::iter::repeat(0u8).take(mask_row * n));
    CreateIconFromResourceEx(&data, BOOL(1), 0x0003_0000, size, size, LR_DEFAULTCOLOR)
}

pub unsafe fn register_window_class(
    hinst: windows::Win32::Foundation::HINSTANCE,
    icon: windows::Win32::UI::WindowsAndMessaging::HICON,
    cursor: windows::Win32::UI::WindowsAndMessaging::HCURSOR,
    proc_: WNDPROC,
) -> bool {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: windows::Win32::UI::WindowsAndMessaging::CS_HREDRAW
            | windows::Win32::UI::WindowsAndMessaging::CS_VREDRAW,
        lpfnWndProc: proc_,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: WINDOW_CLASS,
        hIconSm: icon,
    };
    RegisterClassExW(&wc) != 0
}

pub fn load_cursor() -> windows::Win32::UI::WindowsAndMessaging::HCURSOR {
    unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() }
}

pub fn create_main_window(
    hinst: windows::Win32::Foundation::HINSTANCE,
    design_w: i32,
    design_h: i32,
) -> Result<HWND, String> {
    unsafe {
        let title = wide_null(&format!("FlashStart v{APP_VERSION}"));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(
                windows::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST.0
                    | windows::Win32::UI::WindowsAndMessaging::WS_EX_TOOLWINDOW.0
                    | windows::Win32::UI::WindowsAndMessaging::WS_EX_LAYERED.0,
            ),
            WINDOW_CLASS,
            PCWSTR(title.as_ptr()),
            WINDOW_STYLE(
                windows::Win32::UI::WindowsAndMessaging::WS_POPUP.0
                    | windows::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN.0,
            ),
            -32000,
            -32000,
            design_w,
            design_h,
            None,
            None,
            hinst,
            None,
        )
        .map_err(|e| format!("CreateWindowExW 失败: {e:?}"))?;
        // 半透明（92% 不透明），保证文字可读且能隐约看到桌面
        windows::Win32::UI::WindowsAndMessaging::SetLayeredWindowAttributes(
            hwnd,
            windows::Win32::Foundation::COLORREF(0),
            236,
            windows::Win32::UI::WindowsAndMessaging::LWA_ALPHA,
        )
        .map_err(|e| format!("SetLayeredWindowAttributes 失败: {e:?}"))?;
        Ok(hwnd)
    }
}

pub struct ShowInfo {
    pub scale: f32,
    pub width_px: i32,
    pub height_px: i32,
}

/// 计算呼出位置：水平居中于光标，垂直位于光标下方；下方空间不足时翻到光标上方，
/// 最后再按显示器工作区钳制边界。
fn popup_origin(
    cursor_x: i32,
    cursor_y: i32,
    w_px: i32,
    h_px: i32,
    work: RECT,
    gap: i32,
) -> (i32, i32) {
    let max_x = (work.right - w_px).max(work.left);
    let max_y = (work.bottom - h_px).max(work.top);
    let x = (cursor_x - w_px / 2).clamp(work.left, max_x);
    let below = cursor_y + gap;
    let above = cursor_y - gap - h_px;
    let y = if below + h_px <= work.bottom {
        below.max(work.top)
    } else if above >= work.top {
        above.min(max_y)
    } else {
        below.clamp(work.top, max_y)
    };
    (x, y)
}

/// 将主窗口显示在鼠标下方（水平居中于光标，空间不足时自动翻到上方，并限制在显示器工作区内）。
pub fn show_main_window(hwnd: HWND, design_w: f32, design_h: f32) -> ShowInfo {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon: HMONITOR = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            work = mi.rcWork;
        }
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_err() || dpi_x == 0 {
            dpi_x = 96;
        }
        let scale = (dpi_x as f32 / 96.0).clamp(0.75, 3.0);
        let w_px = (design_w * scale).round() as i32;
        let h_px = (design_h * scale).round() as i32;
        let gap = (12.0 * scale).round() as i32;
        let (x, y) = popup_origin(pt.x, pt.y, w_px, h_px, work, gap);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w_px, h_px, SWP_SHOWWINDOW);
        // Win10 圆角：使用窗口区域；半径与界面绘制保持一致
        let r = (16.0 * scale).round() as i32;
        let rgn = CreateRoundRectRgn(0, 0, w_px + 1, h_px + 1, r * 2, r * 2);
        if !rgn.is_invalid() {
            let _ = SetWindowRgn(hwnd, rgn, true);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd);
        ShowInfo {
            scale,
            width_px: w_px,
            height_px: h_px,
        }
    }
}

/// 可靠地把窗口切到前台并获得键盘焦点（鼠标钩子呼出时也生效）
pub fn force_foreground(hwnd: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if fg.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, None)
        };
        let attached = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

pub fn hide_main_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn is_foreground(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

pub fn register_hotkey(hwnd: HWND, mods: u32, vk: u32) -> bool {
    unsafe {
        RegisterHotKey(
            hwnd,
            HOTKEY_ID,
            HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
            vk,
        )
        .is_ok()
    }
}

pub fn unregister_hotkey(hwnd: HWND) {
    unsafe {
        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
    }
}

// ---------- 鼠标双击呼出 ----------

static MOUSE_HOOK_HWND: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static MOUSE_TRIGGER_BTN: AtomicU8 = AtomicU8::new(0);
static MOUSE_TRIGGER_DOUBLE: AtomicBool = AtomicBool::new(false);
static MOUSE_LAST_BTN: AtomicU8 = AtomicU8::new(0);
static MOUSE_LAST_MS: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let want = MOUSE_TRIGGER_BTN.load(Ordering::Relaxed);
        if want != 0 {
            let msg = wparam.0 as u32;
            let clicked = if msg == WM_MBUTTONDOWN_NUM {
                1u8
            } else if msg == WM_RBUTTONDOWN_NUM {
                4u8
            } else if msg == WM_XBUTTONDOWN_NUM {
                let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                match (ms.mouseData >> 16) & 0xFFFF {
                    1 => 2u8,
                    2 => 3u8,
                    _ => 0u8,
                }
            } else {
                0u8
            };
            if clicked != 0 && clicked == want {
                // 仅在桌面为前台时响应并吞掉触发点击，避免同时弹出桌面右键菜单等副作用
                if !is_desktop_foreground() {
                    MOUSE_LAST_BTN.store(0, Ordering::Relaxed);
                    MOUSE_LAST_MS.store(0, Ordering::Relaxed);
                    return CallNextHookEx(None, code, wparam, lparam);
                }
                let double_click = MOUSE_TRIGGER_DOUBLE.load(Ordering::Relaxed);
                let mut trigger = !double_click;
                if double_click {
                    let now = GetTickCount64();
                    let last = MOUSE_LAST_MS.load(Ordering::Relaxed);
                    let last_btn = MOUSE_LAST_BTN.load(Ordering::Relaxed);
                    let interval = GetDoubleClickTime().max(150) as u64;
                    if last_btn == clicked && now.saturating_sub(last) <= interval {
                        trigger = true;
                    }
                    MOUSE_LAST_BTN.store(0, Ordering::Relaxed);
                    MOUSE_LAST_MS.store(0, Ordering::Relaxed);
                    if !trigger {
                        MOUSE_LAST_BTN.store(clicked, Ordering::Relaxed);
                        MOUSE_LAST_MS.store(now, Ordering::Relaxed);
                    }
                }
                if trigger {
                    let h = MOUSE_HOOK_HWND.load(Ordering::Relaxed);
                    if h != 0 {
                        let _ = PostMessageW(
                            HWND(h as *mut _),
                            WM_APP_MOUSE_TRIGGER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

pub fn install_mouse_hook(hwnd: HWND) -> bool {
    unsafe {
        MOUSE_HOOK_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), module_handle(), 0) {
            Ok(h) => {
                let prev = MOUSE_HOOK_HANDLE.swap(h.0 as isize, Ordering::Relaxed);
                if prev != 0 {
                    let _ = UnhookWindowsHookEx(HHOOK(prev as *mut _));
                }
                true
            }
            Err(_) => false,
        }
    }
}

pub fn uninstall_mouse_hook() {
    let h = MOUSE_HOOK_HANDLE.swap(0, Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(h as *mut _));
        }
    }
}

/// 设置触发按键；None 表示禁用鼠标呼出。`double_click` 仅用于兼容旧配置。
pub fn set_mouse_trigger(button: Option<MouseButton>, double_click: bool) {
    MOUSE_TRIGGER_BTN.store(button.map(|b| b.code()).unwrap_or(0), Ordering::Relaxed);
    MOUSE_TRIGGER_DOUBLE.store(double_click, Ordering::Relaxed);
    MOUSE_LAST_BTN.store(0, Ordering::Relaxed);
    MOUSE_LAST_MS.store(0, Ordering::Relaxed);
}

/// 当前前台窗口是否为桌面（Progman / WorkerW 等）
pub fn is_desktop_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        if fg == GetShellWindow() || fg == GetDesktopWindow() {
            return true;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(fg, &mut buf);
        if n <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&buf[..n as usize]);
        matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "SHELLDLL_DefView" | "SysListView32"
        )
    }
}

// ---------- 系统主题 ----------

pub struct SystemTheme {
    pub dark: bool,
    pub accent_rgb: [u8; 3],
}

fn reg_dword(subkey: &str, value: &str) -> Option<u32> {
    unsafe {
        let wsub = wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(wsub.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let wval = wide(value);
        let mut data: u32 = 0;
        let mut cb = 4u32;
        let mut ty = REG_VALUE_TYPE::default();
        let r = RegQueryValueExW(
            hkey,
            PCWSTR(wval.as_ptr()),
            None,
            Some(&mut ty),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut cb),
        );
        let _ = RegCloseKey(hkey);
        if r.is_ok() && ty == REG_DWORD && cb == 4 {
            Some(data)
        } else {
            None
        }
    }
}

/// 读取系统浅色/深色主题与强调色（默认 Windows 蓝 #0078D7）
pub fn system_theme() -> SystemTheme {
    let apps_light = reg_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    );
    let dark = apps_light == Some(0);
    let accent = reg_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor")
        .or_else(|| {
            reg_dword(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
                "AccentColorMenu",
            )
        })
        .filter(|v| (*v & 0x00FF_FFFF) != 0)
        .map(|v| {
            [
                (v & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                ((v >> 16) & 0xFF) as u8,
            ]
        })
        .unwrap_or([0, 120, 215]);
    SystemTheme {
        dark,
        accent_rgb: accent,
    }
}

// ---------- 托盘 ----------

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn fill_notify_icon(hwnd: HWND, icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = icon;
    let tip = wide_null(&format!("FlashStart 快速启动 v{APP_VERSION}"));
    let n = (tip.len() - 1).min(nid.szTip.len() - 1);
    nid.szTip[..n].copy_from_slice(&tip[..n]);
    nid
}

pub fn add_tray_icon(hwnd: HWND, icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> bool {
    unsafe {
        let nid = fill_notify_icon(hwnd, icon);
        Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = fill_notify_icon(hwnd, windows::Win32::UI::WindowsAndMessaging::HICON::default());
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn show_balloon(hwnd: HWND, title: &str, msg: &str, warning: bool) {
    unsafe {
        let mut nid = fill_notify_icon(hwnd, windows::Win32::UI::WindowsAndMessaging::HICON::default());
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        let t: Vec<u16> = title.encode_utf16().collect();
        let m: Vec<u16> = msg.encode_utf16().collect();
        let tn = t.len().min(nid.szInfoTitle.len() - 1);
        nid.szInfoTitle[..tn].copy_from_slice(&t[..tn]);
        let mn = m.len().min(nid.szInfo.len() - 1);
        nid.szInfo[..mn].copy_from_slice(&m[..mn]);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn show_tray_menu(hwnd: HWND, autostart: bool) -> Option<TrayCommand> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let version_label = wide_null(&format!("FlashStart v{APP_VERSION}"));
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_DISABLED,
            0,
            PCWSTR(version_label.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW as usize, w!("显示主窗口"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_MANAGE as usize, w!("管理与设置"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_REFRESH as usize, w!("刷新索引"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let flags = if autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(menu, flags, CMD_AUTOSTART as usize, w!("开机启动"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("退出 FlashStart"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let r = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let cmd = r.0 as u32;
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match cmd {
            CMD_SHOW => Some(TrayCommand::Show),
            CMD_MANAGE => Some(TrayCommand::Manage),
            CMD_REFRESH => Some(TrayCommand::Refresh),
            CMD_AUTOSTART => Some(TrayCommand::ToggleAutostart),
            CMD_EXIT => Some(TrayCommand::Exit),
            _ => None,
        }
    }
}

/// 自定义路径管理菜单：添加文件夹 / 移除已有路径
pub fn show_paths_menu(hwnd: HWND, paths: &[String]) -> Option<PathMenuCommand> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, CMD_PATH_ADD as usize, w!("添加文件夹…"));
        if !paths.is_empty() {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            for (i, p) in paths.iter().enumerate() {
                let mut label = format!("移除：{p}");
                if label.chars().count() > 64 {
                    let short: String = label.chars().take(60).collect();
                    label = format!("{short}…");
                }
                let wlabel = wide(&label);
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    (CMD_PATH_REMOVE_BASE + i as u32) as usize,
                    PCWSTR(wlabel.as_ptr()),
                );
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let r = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let cmd = r.0 as u32;
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if cmd == CMD_PATH_ADD {
            Some(PathMenuCommand::AddFolder)
        } else if cmd >= CMD_PATH_REMOVE_BASE {
            let idx = (cmd - CMD_PATH_REMOVE_BASE) as usize;
            if idx < paths.len() {
                Some(PathMenuCommand::Remove(idx))
            } else {
                None
            }
        } else {
            None
        }
    }
}

// ---------- 单实例 ----------

pub enum InstanceCheck {
    First(HANDLE),
    AlreadyRunning,
}

pub fn acquire_single_instance() -> InstanceCheck {
    unsafe {
        match CreateMutexW(None, false, w!("Local\\FlashStart_SingleInstance")) {
            Ok(h) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(h);
                    InstanceCheck::AlreadyRunning
                } else {
                    InstanceCheck::First(h)
                }
            }
            Err(_) => InstanceCheck::AlreadyRunning,
        }
    }
}

pub fn signal_existing_instance(show: bool) {
    unsafe {
        if let Ok(hwnd) = FindWindowW(WINDOW_CLASS, None) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(
                    hwnd,
                    if show { WM_APP_SHOW } else { WM_APP_TRAY },
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

// ---------- 开机启动 ----------

pub fn exe_path_string() -> String {
    let mut buf = vec![0u16; 32768];
    let n = unsafe {
        windows::Win32::System::LibraryLoader::GetModuleFileNameW(None, &mut buf)
    };
    String::from_utf16_lossy(&buf[..n as usize])
}

pub fn set_autostart(enabled: bool) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if r.is_err() {
            return false;
        }
        let ok = if enabled {
            let exe = exe_path_string();
            let cmd = format!("\"{exe}\" --autostart");
            let wcmd = wide(&cmd);
            let bytes: Vec<u8> = wcmd.iter().flat_map(|u| u.to_le_bytes()).collect();
            RegSetValueExW(hkey, w!("FlashStart"), 0, REG_SZ, Some(&bytes)).is_ok()
        } else {
            let r = RegDeleteValueW(hkey, w!("FlashStart"));
            r.is_ok() || r.0 == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.0
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

// ---------- 文件选择对话框 ----------

pub fn pick_files(hwnd: HWND) -> Vec<PathBuf> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        let filter: Vec<u16> = "程序与快捷方式\0*.exe;*.lnk;*.url;*.appref-ms;*.bat;*.cmd\0所有文件\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "选择要添加的程序或快捷方式\0".encode_utf16().collect();
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = PCWSTR(filter.as_ptr());
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = PWSTR(buf.as_mut_ptr());
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = PCWSTR(title.as_ptr());
        ofn.Flags = OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_ALLOWMULTISELECT
            | OFN_NOCHANGEDIR;
        let ok = GetOpenFileNameW(&mut ofn);
        if !ok.as_bool() {
            return Vec::new();
        }
        let mut parts: Vec<String> = Vec::new();
        let mut i = 0usize;
        while i < buf.len() {
            let start = i;
            while i < buf.len() && buf[i] != 0 {
                i += 1;
            }
            if i == start {
                break;
            }
            parts.push(String::from_utf16_lossy(&buf[start..i]));
            i += 1;
        }
        if parts.is_empty() {
            return Vec::new();
        }
        if parts.len() == 1 {
            return vec![PathBuf::from(&parts[0])];
        }
        let dir = PathBuf::from(&parts[0]);
        parts[1..].iter().map(|p| dir.join(p)).collect()
    }
}

/// 使用系统文件对话框选择文件夹（支持多选）
pub fn pick_folders(hwnd: HWND) -> Vec<PathBuf> {
    const CLSID_FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
    unsafe {
        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(
            &CLSID_FILE_OPEN_DIALOG,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return Vec::new();
        };
        let opts = dialog.GetOptions().unwrap_or_default();
        let _ = dialog.SetOptions(
            opts | FOS_PICKFOLDERS
                | FOS_ALLOWMULTISELECT
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST,
        );
        let title = wide("选择自定义快捷方式文件夹");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        if dialog.Show(hwnd).is_err() {
            return Vec::new();
        }
        let Ok(items) = dialog.GetResults() else {
            return Vec::new();
        };
        let count = items.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            if let Ok(item) = items.GetItemAt(i) {
                if let Ok(pw) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as _));
                    if !s.is_empty() {
                        out.push(PathBuf::from(s));
                    }
                }
            }
        }
        out
    }
}

// ---------- 启动程序 ----------

#[derive(Debug, Clone)]
pub enum LaunchFailure {
    Cancelled,
    Message(String),
}

fn win32_code(e: &windows::core::Error) -> u32 {
    let c = e.code().0 as u32;
    if c & 0xFFFF_0000 == 0x8007_0000 {
        c & 0xFFFF
    } else {
        c
    }
}

fn shell_error(e: windows::core::Error) -> LaunchFailure {
    let code = win32_code(&e);
    if code == 1223 {
        return LaunchFailure::Cancelled;
    }
    let msg = match code {
        2 | 3 => "找不到目标程序或快捷方式".to_string(),
        5 => "访问被拒绝".to_string(),
        1155 => "没有关联的应用程序".to_string(),
        193 => "不是有效的 Win32 应用程序".to_string(),
        _ => format!("启动失败（错误码 {code}）"),
    };
    LaunchFailure::Message(msg)
}

unsafe fn shell_exec(file: &str, params: Option<&str>, verb: PCWSTR) -> Result<(), LaunchFailure> {
    let wfile = wide(file);
    let wparams = params.map(wide);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: HWND::default(),
        lpVerb: verb,
        lpFile: PCWSTR(wfile.as_ptr()),
        lpParameters: match &wparams {
            Some(v) => PCWSTR(v.as_ptr()),
            None => PCWSTR::null(),
        },
        lpDirectory: PCWSTR::null(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    ShellExecuteExW(&mut sei).map_err(shell_error)
}

pub fn launch_target(target: &LaunchTarget) -> Result<(), LaunchFailure> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = match target {
            LaunchTarget::File(path) => shell_exec(path, None, w!("open")),
            LaunchTarget::Url(url) => shell_exec(url, None, w!("open")),
            LaunchTarget::Uwp(aumid) => activate_uwp(aumid),
        };
        if hr.is_ok() {
            CoUninitialize();
        }
        result
    }
}

unsafe fn activate_uwp(aumid: &str) -> Result<(), LaunchFailure> {
    let try_com = (|| -> windows::core::Result<u32> {
        let mgr: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        let wa = wide(aumid);
        mgr.ActivateApplication(PCWSTR(wa.as_ptr()), w!(""), windows::Win32::UI::Shell::ACTIVATEOPTIONS(0))
    })();
    match try_com {
        Ok(_) => Ok(()),
        Err(_) => {
            // 回退：通过 Explorer 打开 AppsFolder 下的 AUMID（兼容稀疏包与自动生成 ID）
            let params = format!("shell:AppsFolder\\{aumid}");
            shell_exec("explorer.exe", Some(&params), w!("open"))
        }
    }
}

// ---------- 消息框 ----------

pub fn message_box(hwnd: HWND, text: &str, title: &str, warning: bool) {
    unsafe {
        let wt = wide(text);
        let wc = wide(title);
        MessageBoxW(
            hwnd,
            PCWSTR(wt.as_ptr()),
            PCWSTR(wc.as_ptr()),
            MB_OK | if warning { MB_ICONWARNING } else { MB_ICONINFORMATION },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }

    #[test]
    fn popup_appears_below_cursor_centered_horizontally() {
        let (x, y) = popup_origin(960, 300, 227, 480, work(), 12);
        assert_eq!(x, 847);
        assert_eq!(y, 312);
    }

    #[test]
    fn popup_flips_above_when_not_enough_space_below() {
        let (x, y) = popup_origin(960, 900, 227, 480, work(), 12);
        assert_eq!(x, 847);
        assert_eq!(y, 408);
    }

    #[test]
    fn popup_is_clamped_to_work_area_edges() {
        let (x0, y0) = popup_origin(10, 5, 227, 480, work(), 12);
        assert_eq!((x0, y0), (0, 17));
        let (x1, y1) = popup_origin(1915, 20, 227, 480, work(), 12);
        assert_eq!(x1, 1693);
        assert_eq!(y1, 32);
    }
}




