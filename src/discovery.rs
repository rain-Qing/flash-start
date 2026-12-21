use crate::model::{
    stable_hash, AppPaths, Entry, LaunchTarget, ManualEntry, ManualKind, Source, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, MOD_WIN,
};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CoInitializeEx, CoUninitialize, IBindCtx, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{
    IEnumShellItems, IShellItem, IShellLinkW, SHGetKnownFolderItem,
    SHGetKnownFolderPath, BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms,
    FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop, KNOWN_FOLDER_FLAG, ShellLink,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let pw: PWSTR = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = pwstr_to_string(pw);
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }
}

pub fn trim_shortcut_suffix(name: &str) -> String {
    let mut s = name.trim().to_string();
    for suf in [" - 快捷方式", " - Shortcut", "快捷方式", " Shortcut"] {
        if s.len() > suf.len() && s.ends_with(suf) {
            let cut = s.len() - suf.len();
            if s.is_char_boundary(cut) {
                let candidate = s[..cut].trim().to_string();
                if !candidate.is_empty() {
                    s = candidate;
                    break;
                }
            }
        }
    }
    s
}

#[derive(Clone, Debug)]
struct Candidate {
    dedup_key: String,
    name: String,
    target: LaunchTarget,
    icon_source: String,
    source: Source,
    manual: bool,
    available: bool,
}

const EXT_SHORTCUT: &[&str] = &["lnk", "url", "appref-ms"];

/// 规范化路径用于去重：去引号、统一分隔符、去掉 `\\?\` 前缀、转小写。
fn norm_path(p: &str) -> String {
    let s = p.trim().trim_matches('"').replace('/', "\\");
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.to_ascii_lowercase()
}

/// 读取 PE 可选头中的 Subsystem：2 = Windows GUI，3 = Windows 控制台。
fn pe_subsystem(path: &str) -> Option<u16> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[0..2] != b"MZ" {
        return None;
    }
    let e_lfanew = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as u64;
    if e_lfanew < 64 || e_lfanew > 64 * 1024 * 1024 {
        return None;
    }
    f.seek(SeekFrom::Start(e_lfanew)).ok()?;
    let mut hdr = [0u8; 96];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"PE\0\0" {
        return None;
    }
    // PE 签名(4) + COFF 文件头(20) + 可选头偏移 68 处的 Subsystem(2)
    Some(u16::from_le_bytes([hdr[92], hdr[93]]))
}

fn is_console_exe(path: &str) -> bool {
    pe_subsystem(path) == Some(3)
}

fn windows_dir_lower() -> String {
    std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .trim()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn is_under_windows_dir(path: &str) -> bool {
    let n = norm_path(path);
    let w = windows_dir_lower();
    n == w || n.starts_with(&format!("{w}\\"))
}

fn is_legacy_system_path(path: &str) -> bool {
    let n = norm_path(path);
    n.contains(r"\common files\microsoft shared\ink\")
        || n.contains(r"\windows mail\")
        || n.contains(r"\internet explorer\")
}

/// Windows 目录里仍值得保留的常用系统小工具（其余系统管理工具一律过滤）。
fn is_friendly_windows_tool(exe_base_lower: &str) -> bool {
    matches!(
        exe_base_lower,
        "notepad.exe"
            | "win32calc.exe"
            | "calc.exe"
            | "mspaint.exe"
            | "snippingtool.exe"
            | "wordpad.exe"
            | "write.exe"
            | "explorer.exe"
    )
}

fn name_has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    })
}

const UNWANTED_NAME_PARTS: &[&str] = &[
    // 卸载 / 更新 / 修复
    "uninstall", "unins", "卸载", "更新程序", "升级程序", "updater", "check for update",
    "check for updates", "software update",
    // 帮助 / 文档 / 网站
    "帮助", "手册", "说明书", "使用说明", "help", "manual", "readme", "release notes",
    "faqs", "faq", "website", "get involved", "documentation", "module docs",
    // 命令行 / 终端
    "command prompt", "命令提示符", "命令行", "powershell", "git cmd", "git bash",
    "node.js command prompt", "install additional tools", "terminal", "终端",
    // 配置 / 管理工具
    "配置工具", "管理工具", "administrative tools", "windows 管理工具",
    "registry editor", "注册表", "server manager", "服务器管理器", "event viewer",
    "事件查看器", "task scheduler", "任务计划程序", "system configuration", "系统配置",
    "system information", "系统信息", "resource monitor", "资源监视器",
    "performance monitor", "性能监视器", "computer management", "计算机管理",
    "component services", "组件服务", "disk cleanup", "磁盘清理", "odbc",
    "print management", "打印管理", "iscsi", "fax service manager", "传真服务管理器",
    "security configuration", "本地安全策略", "windows defender firewall",
    "windows server backup", "windows server 备份", "服务器备份", "recoverydrive",
    "恢复驱动器", "memory diagnostics", "内存诊断", "remote desktop", "远程桌面",
    "magnify", "放大镜", "narrator", "讲述人", "on-screen keyboard", "屏幕键盘",
    "internet explorer", "math input panel", "xps viewer", "steps recorder",
    "character map", "speech recognition", "windows 语音识别", "windows 传真和扫描",
    "windows fax and scan", "host controller utility",
];

fn is_unwanted_name(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return true;
    }
    UNWANTED_NAME_PARTS.iter().any(|p| n.contains(p))
}

fn is_doc_or_script_target(target: &str) -> bool {
    let n = norm_path(target);
    const BAD_EXTS: &[&str] = &[
        ".msc", ".cpl", ".html", ".htm", ".chm", ".pdf", ".txt", ".md", ".url", ".bat",
        ".cmd", ".ps1", ".vbs", ".js", ".ico", ".png", ".jpg",
    ];
    BAD_EXTS.iter().any(|e| n.ends_with(e))
}

/// 判断一个文件快捷方式的目标是否属于“不需要快速启动”的条目。
fn shortcut_target_rejected(target: &str, args: &str) -> bool {
    let t = target.trim().trim_matches('"');
    if t.is_empty() {
        return false;
    }
    let tl = norm_path(t);
    if is_doc_or_script_target(t) {
        return true;
    }
    let base = Path::new(t)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let al = args.to_ascii_lowercase();
    if base == "explorer.exe"
        && (al.contains("http://") || al.contains("https://") || al.contains(".url"))
    {
        return true;
    }
    if tl.ends_with(".exe") {
        if base == "control.exe" || base == "iexplore.exe" {
            return true;
        }
        if base.starts_with("unins") || base.contains("uninstall") {
            return true;
        }
        if is_console_exe(t) {
            return true;
        }
        if is_under_windows_dir(t) && !is_friendly_windows_tool(&base) {
            return true;
        }
        if is_legacy_system_path(t) {
            return true;
        }
    }
    false
}

/// App Paths 仅作为补充来源：只要图形界面主程序，且排除组件/命令行/系统工具。
fn app_path_candidate_allowed(exe: &str) -> bool {
    let base = Path::new(exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if base.is_empty() || is_unwanted_name(&base) || is_doc_or_script_target(exe) {
        return false;
    }
    const BLOCKED: &[&str] = &[
        "control.exe", "iexplore.exe", "wab.exe", "wabmig.exe", "mip.exe", "tabtip.exe",
        "licensemanagershellext.exe", "qtwebengineprocess.exe", "bz.exe",
    ];
    if BLOCKED.contains(&base.as_str()) {
        return false;
    }
    const HELPER_MARKERS: &[&str] = &[
        "helper", "shellext", "webengine", "file-dialog", "crash", "updater", "update",
        "unins", "uninstall", "setup", "install", "service", "daemon",
    ];
    if HELPER_MARKERS.iter().any(|m| base.contains(m)) {
        return false;
    }
    if is_under_windows_dir(exe) || is_legacy_system_path(exe) {
        return false;
    }
    pe_subsystem(exe) == Some(2)
}

const SHELL_LINK_NAMES: &[&str] = &[
    "computer", "this pc", "此电脑", "control panel", "控制面板", "file explorer",
    "文件资源管理器", "run", "运行",
];

fn walk_shortcuts(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            walk_shortcuts(&path, depth + 1, out);
        } else if ft.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());
            if let Some(ext) = ext {
                if EXT_SHORTCUT.contains(&ext.as_str()) {
                    out.push(path);
                }
            }
        }
    }
}

unsafe fn resolve_lnk(path: &Path) -> (String, String) {
    let link: IShellLinkW = match CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) {
        Ok(l) => l,
        Err(_) => return (String::new(), String::new()),
    };
    let pf: IPersistFile = match link.cast() {
        Ok(p) => p,
        Err(_) => return (String::new(), String::new()),
    };
    let wpath = wide(&path.to_string_lossy());
    if pf.Load(PCWSTR(wpath.as_ptr()), STGM_READ).is_err() {
        return (String::new(), String::new());
    }
    let mut buf = vec![0u16; 2048];
    let target = if link
        .GetPath(&mut buf, std::ptr::null_mut(), 0)
        .is_ok()
    {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    } else {
        String::new()
    };
    let mut abuf = vec![0u16; 2048];
    let args = if link.GetArguments(&mut abuf).is_ok() {
        let end = abuf.iter().position(|&c| c == 0).unwrap_or(abuf.len());
        String::from_utf16_lossy(&abuf[..end])
    } else {
        String::new()
    };
    (target, args)
}

fn parse_url_file(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let text: String = if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    for line in text.lines() {
        let line = line.trim();
        if line.len() >= 4 && line[..4].eq_ignore_ascii_case("url=") {
            return line[4..].trim().to_string();
        }
    }
    String::new()
}

fn scan_shortcut_file(path: &Path, source: Source, out: &mut Vec<Candidate>) {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let name = trim_shortcut_suffix(stem);
    if name.is_empty() {
        return;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let path_str = path.to_string_lossy().into_owned();
    match ext.as_str() {
        "lnk" => {
            let (target, args) = unsafe { resolve_lnk(path) };
            let t = target.trim().trim_matches('"').to_string();
            let a = args.trim().to_string();
            if is_unwanted_name(&name) {
                return;
            }
            if t.is_empty() {
                // 控制面板/文件资源管理器/运行等壳快捷方式目标为空：交给 AppsFolder 提供本地化条目
                let nl = name.to_lowercase();
                if SHELL_LINK_NAMES.contains(&nl.as_str()) {
                    return;
                }
                out.push(Candidate {
                    dedup_key: format!("lnk:{}", norm_path(&path_str)),
                    name,
                    target: LaunchTarget::File(path_str.clone()),
                    icon_source: path_str,
                    source,
                    manual: false,
                    available: true,
                });
                return;
            }
            if shortcut_target_rejected(&t, &a) {
                return;
            }
            let p = Path::new(&t);
            let available = p.exists();
            let tl = norm_path(&t);
            // 同一可执行文件视为同一应用：忽略不同位置快捷方式的参数差异（如 --scene=desktop/startmenu）
            let dedup_key = if tl.ends_with(".exe") {
                format!("exe:{}", tl)
            } else {
                format!(
                    "file:{}|{}",
                    tl,
                    a.to_ascii_lowercase()
                )
            };
            out.push(Candidate {
                dedup_key,
                name,
                target: LaunchTarget::File(path_str.clone()),
                icon_source: path_str,
                source,
                manual: false,
                available,
            });
        }
        "url" => {
            let url = parse_url_file(path);
            let url = url.trim();
            if url.is_empty() || is_unwanted_name(&name) {
                return;
            }
            let ul = url.to_ascii_lowercase();
            // 开始菜单/桌面的网页文档型 .url 不进入启动列表；保留自定义协议（如游戏启动器）
            if ul.starts_with("http://")
                || ul.starts_with("https://")
                || ul.starts_with("mailto:")
                || ul.starts_with("ftp://")
            {
                return;
            }
            out.push(Candidate {
                dedup_key: format!("url:{}", ul),
                name,
                target: LaunchTarget::File(path_str.clone()),
                icon_source: path_str,
                source,
                manual: false,
                available: true,
            });
        }
        "appref-ms" => {
            if is_unwanted_name(&name) {
                return;
            }
            out.push(Candidate {
                dedup_key: format!("appref:{}", norm_path(&path_str)),
                name,
                target: LaunchTarget::File(path_str.clone()),
                icon_source: path_str,
                source,
                manual: false,
                available: true,
            });
        }
        _ => {}
    }
}

fn discover_shortcut_roots(out: &mut Vec<Candidate>) -> Vec<String> {
    let mut errors = Vec::new();
    let roots = [
        (&FOLDERID_Programs, Source::UserStartMenu),
        (&FOLDERID_CommonPrograms, Source::CommonStartMenu),
        (&FOLDERID_Desktop, Source::Desktop),
        (&FOLDERID_PublicDesktop, Source::Desktop),
    ];
    for (fid, source) in roots {
        let Some(dir) = known_folder(fid) else {
            errors.push(format!("无法定位已知文件夹 {fid:?}"));
            continue;
        };
        if !dir.exists() {
            continue;
        }
        let mut files = Vec::new();
        walk_shortcuts(&dir, 0, &mut files);
        for f in files {
            scan_shortcut_file(&f, source, out);
        }
    }
    errors
}

unsafe fn query_default_value(hkey: HKEY) -> Option<String> {
    let mut ty = REG_VALUE_TYPE(0);
    let mut cb: u32 = 0;
    let name = [0u16; 1];
    let r = RegQueryValueExW(
        hkey,
        PCWSTR(name.as_ptr()),
        None,
        Some(&mut ty),
        None,
        Some(&mut cb),
    );
    if r.is_err() || cb == 0 || cb > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; cb as usize + 2];
    let mut cb2 = cb;
    let r = RegQueryValueExW(
        hkey,
        PCWSTR(name.as_ptr()),
        None,
        Some(&mut ty),
        Some(buf.as_mut_ptr()),
        Some(&mut cb2),
    );
    if r.is_err() {
        return None;
    }
    if ty != REG_SZ && ty != windows::Win32::System::Registry::REG_EXPAND_SZ {
        return None;
    }
    let u16s: Vec<u16> = buf[..cb2 as usize]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
    let s = String::from_utf16_lossy(&u16s[..end]);
    let expanded = expand_env(&s);
    Some(expanded)
}

fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(j) = after.find('%') {
            let var = &after[..j];
            if var.is_empty() {
                out.push('%');
            } else if let Ok(v) = std::env::var(var) {
                out.push_str(&v);
            } else {
                out.push('%');
                out.push_str(var);
                out.push('%');
            }
            rest = &after[j + 1..];
        } else {
            out.push('%');
            rest = after;
            break;
        }
    }
    out.push_str(rest);
    out
}

fn clean_exe_value(v: &str) -> String {
    let t = v.trim();
    let t = if let Some(stripped) = t.strip_prefix('"') {
        match stripped.find('"') {
            Some(i) => &stripped[..i],
            None => stripped,
        }
    } else if let Some(pos) = t.to_ascii_lowercase().find(".exe") {
        &t[..pos + 4]
    } else {
        t
    };
    t.trim().to_string()
}

unsafe fn enum_app_paths(root: HKEY, subkey: &str, out: &mut Vec<Candidate>) {
    let wsub = wide(subkey);
    let mut hkey = HKEY::default();
    if RegOpenKeyExW(root, PCWSTR(wsub.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
        return;
    }
    let mut index = 0u32;
    loop {
        let mut namebuf = vec![0u16; 512];
        let mut namelen = namebuf.len() as u32;
        let r = RegEnumKeyExW(
            hkey,
            index,
            PWSTR(namebuf.as_mut_ptr()),
            &mut namelen,
            None,
            PWSTR::null(),
            None,
            None,
        );
        if r.is_err() {
            break;
        }
        index += 1;
        let name = String::from_utf16_lossy(&namebuf[..namelen as usize]);
        let wname = wide(&name);
        let mut sub = HKEY::default();
        if RegOpenKeyExW(hkey, PCWSTR(wname.as_ptr()), 0, KEY_READ, &mut sub).is_ok() {
            if let Some(val) = query_default_value(sub) {
                let exe = clean_exe_value(&val);
                if !exe.is_empty()
                    && exe.to_ascii_lowercase().ends_with(".exe")
                    && app_path_candidate_allowed(&exe)
                {
                    let p = Path::new(&exe);
                    if p.is_file() {
                        let stem = p
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&name)
                            .to_string();
                        out.push(Candidate {
                            dedup_key: format!("exe:{}", norm_path(&exe)),
                            name: stem,
                            target: LaunchTarget::File(exe.clone()),
                            icon_source: exe.clone(),
                            source: Source::AppPaths,
                            manual: false,
                            available: true,
                        });
                    }
                }
            }
            let _ = RegCloseKey(sub);
        }
    }
    let _ = RegCloseKey(hkey);
}

fn discover_app_paths(out: &mut Vec<Candidate>) {
    unsafe {
        let base = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
        enum_app_paths(HKEY_LOCAL_MACHINE, base, out);
        enum_app_paths(HKEY_CURRENT_USER, base, out);
        enum_app_paths(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
            out,
        );
        enum_app_paths(
            HKEY_CURRENT_USER,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
            out,
        );
    }
}

fn looks_like_path_or_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("\\\\")
        || lower.starts_with("shell:")
        || lower.starts_with("::")
        || lower.starts_with("ms-")
        || lower.starts_with("mailto:")
        || lower.starts_with("steam:")
    {
        return true;
    }
    let bytes = lower.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    // 常见文档/程序扩展名，这些都不是“应用”
    for ext in [
        ".exe", ".html", ".htm", ".url", ".pdf", ".chm", ".txt", ".md", ".lnk", ".ico", ".png",
        ".jpg",
    ] {
        if lower.ends_with(ext) {
            return true;
        }
    }
    false
}

fn discover_uwp_like(out: &mut Vec<Candidate>) -> Vec<String> {
    let mut errors = Vec::new();
    unsafe {
        let item: IShellItem =
            match SHGetKnownFolderItem(&FOLDERID_AppsFolder, KNOWN_FOLDER_FLAG(0), None) {
                Ok(i) => i,
                Err(e) => {
                    errors.push(format!("无法枚举 AppsFolder: {e:?}"));
                    return errors;
                }
            };
        let en: IEnumShellItems = match item.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) {
            Ok(e) => e,
            Err(e) => {
                errors.push(format!("无法枚举 AppsFolder 子项: {e:?}"));
                return errors;
            }
        };
        let mut seen: HashSet<String> = HashSet::new();
        loop {
            let mut buf: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if en.Next(&mut buf, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(it) = buf[0].take() else { continue };
            let name = match it.GetDisplayName(SIGDN_NORMALDISPLAY) {
                Ok(p) => pwstr_to_string(p),
                Err(_) => continue,
            };
            let parse = match it.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) {
                Ok(p) => pwstr_to_string(p),
                Err(_) => continue,
            };
            let name = name.trim().to_string();
            let parse = parse.trim().to_string();
            if name.is_empty() || parse.is_empty() {
                continue;
            }
            if looks_like_path_or_url(&parse) {
                continue;
            }
            let lower_parse = parse.to_ascii_lowercase();
            // 自动生成 ID 多为系统管理工具/旧式快捷方式（事件查看器、本地安全策略、注册表等），全部跳过；
            // 真正的应用快捷方式已由开始菜单/桌面发现。
            if lower_parse.starts_with("microsoft.autogenerated.{") {
                continue;
            }
            if lower_parse.contains('\\') || is_unwanted_name(&name) {
                continue;
            }
            // 系统壳项：保留 文件资源管理器、控制面板、设置，过滤其余管理/旧版入口
            const SKIP_UWP: &[&str] = &[
                "microsoft.windows.computer",
                "microsoft.windows.shell.rundialog",
                "microsoft.windows.administrativetools",
                "microsoft.windows.remotedesktop",
                "microsoft.windows.mediaplayer32",
                "microsoft.windows.cortana",
                "microsoft.windows.sechealthui",
                "microsoft.internetexplorer.default",
            ];
            if SKIP_UWP.iter().any(|p| lower_parse.starts_with(p)) {
                continue;
            }
            if !seen.insert(lower_parse.clone()) {
                continue;
            }
            let key = format!("uwp:{}", lower_parse);
            out.push(Candidate {
                dedup_key: key,
                name,
                target: LaunchTarget::Uwp(parse.clone()),
                icon_source: format!("uwp:{parse}"),
                source: Source::Uwp,
                manual: false,
                available: true,
            });
        }
    }
    errors
}

fn manual_to_candidate(m: &ManualEntry) -> Option<Candidate> {
    let path = m.path.trim();
    if path.is_empty() {
        return None;
    }
    match m.kind {
        ManualKind::Url => {
            let name = if m.name.trim().is_empty() {
                url_display_name(path)
            } else {
                m.name.trim().to_string()
            };
            Some(Candidate {
                dedup_key: format!("manual:{}", m.id),
                name,
                target: LaunchTarget::Url(path.to_string()),
                icon_source: String::new(),
                source: Source::Manual,
                manual: true,
                available: true,
            })
        }
        ManualKind::Path => {
            let p = Path::new(path);
            let name = if m.name.trim().is_empty() {
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(trim_shortcut_suffix)
                    .unwrap_or_else(|| path.to_string());
                stem
            } else {
                m.name.trim().to_string()
            };
            Some(Candidate {
                dedup_key: format!("manual:{}", m.id),
                name,
                target: LaunchTarget::File(path.to_string()),
                icon_source: path.to_string(),
                source: Source::Manual,
                manual: true,
                available: p.exists(),
            })
        }
    }
}

pub fn url_display_name(url: &str) -> String {
    let s = url.trim();
    let after = match s.find("://") {
        Some(i) => &s[i + 3..],
        None => s,
    };
    let host = after.split('/').next().unwrap_or(after);
    let host = host.split('?').next().unwrap_or(host);
    let host = host.split('#').next().unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() {
        s.to_string()
    } else {
        host.to_string()
    }
}

pub fn normalize_url_input(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(t.to_string())
    } else if t.contains('.') && !t.contains(' ') {
        Some(format!("https://{t}"))
    } else {
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiscoverOptions {
    /// 是否纳入 UWP / 应用商店条目（默认关闭）
    pub include_uwp: bool,
    /// 自定义模式：只扫描 custom_paths，不读取开始菜单 / 桌面 / App Paths / UWP
    pub custom_mode: bool,
    pub custom_paths: Vec<String>,
}

fn discover_custom_paths(paths: &[String], out: &mut Vec<Candidate>) {
    for raw in paths {
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        let p = PathBuf::from(s);
        if p.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|x| x.to_ascii_lowercase())
                .unwrap_or_default();
            if EXT_SHORTCUT.contains(&ext.as_str()) {
                scan_shortcut_file(&p, Source::Custom, out);
            }
        } else if p.is_dir() {
            let mut files = Vec::new();
            walk_shortcuts(&p, 0, &mut files);
            for f in files {
                scan_shortcut_file(&f, Source::Custom, out);
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct DiscoverResult {
    pub entries: Vec<Entry>,
    pub auto_count: u32,
    pub errors: Vec<String>,
}

pub fn discover_all(
    manual: &[ManualEntry],
    aliases: &HashMap<u64, String>,
    opts: &DiscoverOptions,
) -> DiscoverResult {
    let mut errors = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();

    if opts.custom_mode {
        discover_custom_paths(&opts.custom_paths, &mut candidates);
    } else {
        errors.extend(discover_shortcut_roots(&mut candidates));
        discover_app_paths(&mut candidates);
        if opts.include_uwp {
            errors.extend(discover_uwp_like(&mut candidates));
        }
    }

    for m in manual {
        if let Some(c) = manual_to_candidate(m) {
            candidates.push(c);
        }
    }

    // 第一步：同一可执行文件/同一 UWP 合并为一条。
    // 多个候选时优先带中文的显示名（如「QQ音乐」优于「QQMusic」），再按来源优先级。
    candidates.sort_by(|a, b| {
        a.dedup_key
            .cmp(&b.dedup_key)
            .then_with(|| (!name_has_cjk(&a.name)).cmp(&(!name_has_cjk(&b.name))))
            .then(a.source.priority().cmp(&b.source.priority()))
            .then(a.name.cmp(&b.name))
    });
    let mut by_key: Vec<Candidate> = Vec::with_capacity(candidates.len());
    let mut last_key: Option<String> = None;
    for c in candidates {
        if last_key.as_deref() == Some(c.dedup_key.as_str()) {
            continue;
        }
        last_key = Some(c.dedup_key.clone());
        by_key.push(c);
    }

    // App Paths 补充项若位于已发现快捷方式的安装目录子目录内（例如 WPS 的 wps.exe 之于
    // WPS Office 启动器），视为同一软件的冗余入口，剔除。
    let shortcut_dirs: Vec<String> = by_key
        .iter()
        .filter(|c| {
            !matches!(c.source, Source::AppPaths | Source::Uwp | Source::Manual)
        })
        .filter_map(|c| c.dedup_key.strip_prefix("exe:"))
        .filter_map(|p| Path::new(p).parent().map(|d| norm_path(&d.to_string_lossy())))
        .collect();
    by_key.retain(|c| {
        if c.source != Source::AppPaths {
            return true;
        }
        let Some(exe) = c.dedup_key.strip_prefix("exe:") else {
            return true;
        };
        let Some(dir) = Path::new(exe).parent() else {
            return true;
        };
        let d = norm_path(&dir.to_string_lossy());
        !shortcut_dirs
            .iter()
            .any(|root| d.starts_with(&format!("{root}\\")))
    });

    // 第二步：同名条目（例如 UWP 版与桌面版同名）只保留来源优先级最高的一条；
    // 手动添加的条目始终保留，并让同名自动项让位。
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut manual_cands: Vec<Candidate> = Vec::new();
    let mut auto_cands: Vec<Candidate> = Vec::new();
    for c in by_key {
        if c.manual {
            seen_names.insert(c.name.trim().to_lowercase());
            manual_cands.push(c);
        } else {
            auto_cands.push(c);
        }
    }
    auto_cands.sort_by(|a, b| {
        a.name
            .trim()
            .to_lowercase()
            .cmp(&b.name.trim().to_lowercase())
            .then(a.source.priority().cmp(&b.source.priority()))
            .then(a.name.cmp(&b.name))
    });
    let mut deduped: Vec<Candidate> = manual_cands;
    for c in auto_cands {
        if !seen_names.insert(c.name.trim().to_lowercase()) {
            continue;
        }
        deduped.push(c);
    }

    let mut entries: Vec<Entry> = Vec::with_capacity(deduped.len());
    let mut auto_count = 0u32;
    for c in deduped {
        let id = stable_hash(&c.dedup_key);
        let alias = aliases.get(&id).cloned().unwrap_or_else(|| {
            if c.manual {
                manual
                    .iter()
                    .find(|m| stable_hash(&format!("manual:{}", m.id)) == id)
                    .map(|m| m.alias.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            }
        });
        if !c.manual {
            auto_count += 1;
        }
        entries.push(Entry::build(
            id,
            c.name,
            alias,
            c.target,
            c.icon_source,
            c.source,
            c.manual,
            c.available,
        ));
    }
    entries.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then(a.name_lower.cmp(&b.name_lower))
            .then(a.name.cmp(&b.name))
            .then(a.id.cmp(&b.id))
    });

    DiscoverResult {
        entries,
        auto_count,
        errors,
    }
}

// ---------- 用于测试与调试的辅助 ----------

pub fn all_scan_roots() -> Vec<PathBuf> {
    [&FOLDERID_Programs, &FOLDERID_CommonPrograms, &FOLDERID_Desktop, &FOLDERID_PublicDesktop]
        .iter()
        .filter_map(|id| known_folder(id))
        .filter(|p| p.exists())
        .collect()
}

pub fn install_dirs_snapshot() -> Vec<String> {
    all_scan_roots()
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

pub fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

pub fn vk_label(vk: u32) -> String {
    let s = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5B => "Win",
        0x5C => "Win",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0x60..=0x69 => return format!("Num{}", vk - 0x60),
        0x6A => "Num*",
        0x6B => "Num+",
        0x6D => "Num-",
        0x6E => "Num.",
        0x6F => "Num/",
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        vk if (0x30..=0x39).contains(&vk) => {
            return ((vk as u8) as char).to_string();
        }
        vk if (0x41..=0x5A).contains(&vk) => {
            return ((vk as u8) as char).to_string();
        }
        _ => return format!("VK{vk:02X}"),
    };
    s.to_string()
}

pub fn hotkey_label(mods: u32, vk: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if mods & MOD_CONTROL != 0 {
        parts.push("Ctrl".into());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".into());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".into());
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win".into());
    }
    parts.push(vk_label(vk));
    parts.join(" + ")
}

/// 仅用于探测，测试用：返回 UWP 条目数量等。
pub fn probe_appsfolder_parse_names() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let _hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(item) = SHGetKnownFolderItem::<_, IShellItem>(
            &FOLDERID_AppsFolder,
            KNOWN_FOLDER_FLAG(0),
            None,
        ) {
            if let Ok(en) = item.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems) {
                loop {
                    let mut buf: [Option<IShellItem>; 1] = [None];
                    let mut fetched = 0u32;
                    if en.Next(&mut buf, Some(&mut fetched)).is_err() || fetched == 0 {
                        break;
                    }
                    if let Some(it) = buf[0].take() {
                        let n = it
                            .GetDisplayName(SIGDN_NORMALDISPLAY)
                            .map(|p| pwstr_to_string(p))
                            .unwrap_or_default();
                        let p = it
                            .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                            .map(|p| pwstr_to_string(p))
                            .unwrap_or_default();
                        out.push((n, p));
                    }
                }
            }
        }
        CoUninitialize();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_labels() {
        assert_eq!(hotkey_label(MOD_CONTROL | MOD_ALT, 0x20), "Ctrl + Alt + Space");
        assert_eq!(hotkey_label(MOD_CONTROL | MOD_SHIFT, 0x57), "Ctrl + Shift + W");
        assert_eq!(hotkey_label(MOD_WIN, 0x7B), "Win + F12");
    }

    #[test]
    fn url_name_and_normalize() {
        assert_eq!(url_display_name("https://www.example.com/a/b"), "example.com");
        assert_eq!(normalize_url_input("example.com").as_deref(), Some("https://example.com"));
        assert!(normalize_url_input("not a url").is_none());
    }

    #[test]
    fn expand_env_works() {
        let v = expand_env("%WINDIR%\\System32");
        assert!(!v.contains("%WINDIR%"), "got {v}");
    }

    #[test]
    fn shortcut_suffix_trimmed() {
        assert_eq!(trim_shortcut_suffix("微信 - 快捷方式"), "微信");
        assert_eq!(trim_shortcut_suffix("Google Chrome"), "Google Chrome");
        assert_eq!(trim_shortcut_suffix("快捷方式"), "快捷方式");
    }

    #[test]
    fn unwanted_shortcut_names_filtered() {
        for bad in [
            "卸载微信",
            "Uninstall Node.js",
            "更新程序",
            "配置工具",
            "Registry Editor",
            "注册表编辑器",
            "Command Prompt",
            "Windows PowerShell",
            "Git CMD",
            "Git Bash",
            "Administrative Tools",
            "Server Manager",
            "Windows Server Backup",
            "Python 3.15 Manuals (64-bit)",
            "天翼云电脑（政企版）帮助手册",
            "事件查看器",
            "本地安全策略",
        ] {
            assert!(is_unwanted_name(bad), "应过滤：{bad}");
        }
        for good in [
            "微信",
            "微信输入法",
            "QQ音乐",
            "Notepad++",
            "WPS Office",
            "豆包工作",
            "轻文档 LiteDoc",
            "DeepSeek Harness",
            "Koodo Reader",
            "Read133",
            "Git GUI",
            "Windows Media Player",
        ] {
            assert!(!is_unwanted_name(good), "应保留：{good}");
        }
    }

    #[test]
    fn path_normalization_for_dedup() {
        assert_eq!(
            norm_path(r#""C:\Program Files\Tencent\Weixin\Weixin.exe""#),
            r"c:\program files\tencent\weixin\weixin.exe"
        );
        assert_eq!(
            norm_path(r"\\?\C:/Program Files/App/App.exe"),
            r"c:\program files\app\app.exe"
        );
    }

    #[test]
    fn doc_and_script_targets_rejected() {
        assert!(is_doc_or_script_target(r"C:\Windows\System32\services.msc"));
        assert!(is_doc_or_script_target(r"C:\Program Files\Git\ReleaseNotes.html"));
        assert!(is_doc_or_script_target(r"C:\Program Files\nodejs\nodevars.bat"));
        assert!(!is_doc_or_script_target(r"C:\Program Files\Tencent\Weixin\Weixin.exe"));
    }

    #[test]
    fn custom_mode_only_reads_custom_paths() {
        let dir = std::env::temp_dir().join(format!(
            "flashstart_custom_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let url = dir.join("MyGame.url");
        std::fs::write(&url, "[InternetShortcut]\r\nURL=mygame://launch\r\n").unwrap();
        // 无关文件不应被识别为快捷方式
        std::fs::write(dir.join("readme.txt"), "hello").unwrap();

        let opts = DiscoverOptions {
            include_uwp: true,
            custom_mode: true,
            custom_paths: vec![dir.to_string_lossy().to_string()],
        };
        let res = discover_all(&[], &HashMap::new(), &opts);
        assert_eq!(res.entries.len(), 1, "自定义模式应只包含指定路径下的快捷方式");
        assert_eq!(res.entries[0].name, "MyGame");
        assert_eq!(res.entries[0].source, Source::Custom);
        assert!(matches!(
            &res.entries[0].target,
            LaunchTarget::File(p) if p.ends_with("MyGame.url")
        ));

        // 自定义模式关闭时，不应扫描该临时目录
        let normal = DiscoverOptions::default();
        let res2 = discover_all(&[], &HashMap::new(), &normal);
        assert!(!res2.entries.iter().any(|e| e.source == Source::Custom));
        assert!(res2.entries.iter().all(|e| e.source != Source::Uwp));

        let _ = std::fs::remove_dir_all(&dir);
    }
}