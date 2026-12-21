use crate::model::{
    stable_hash, AppPaths, Entry, LaunchTarget, ManualEntry, ManualKind, Source, MOD_ALT,
    MOD_CONTROL, MOD_SHIFT, MOD_WIN,
};
use std::collections::{HashMap, HashSet};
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
            let (dedup_key, available) = if !t.is_empty() {
                let p = Path::new(&t);
                let exists = p.exists() || t.to_ascii_lowercase().contains("windows\\");
                let key = format!("file:{}|{}", t.to_ascii_lowercase(), a.to_ascii_lowercase());
                (key, exists)
            } else {
                (format!("lnk:{}", path_str.to_ascii_lowercase()), true)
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
            let key = if url.is_empty() {
                format!("urlfile:{}", path_str.to_ascii_lowercase())
            } else {
                format!("url:{}", url.to_ascii_lowercase())
            };
            out.push(Candidate {
                dedup_key: key,
                name,
                target: LaunchTarget::File(path_str.clone()),
                icon_source: path_str,
                source,
                manual: false,
                available: true,
            });
        }
        "appref-ms" => {
            out.push(Candidate {
                dedup_key: format!("appref:{}", path_str.to_ascii_lowercase()),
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
                if !exe.is_empty() && exe.to_ascii_lowercase().ends_with(".exe") {
                    let p = Path::new(&exe);
                    if p.is_file() {
                        let stem = p
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&name)
                            .to_string();
                        out.push(Candidate {
                            dedup_key: format!("file:{}|", exe.to_ascii_lowercase()),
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

fn discover_uwp_like(candidates: &[Candidate], out: &mut Vec<Candidate>) -> Vec<String> {
    let mut errors = Vec::new();
    let existing_names: HashSet<String> = candidates
        .iter()
        .map(|c| c.name.trim().to_lowercase())
        .collect();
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
            // Win32 开始菜单应用的自动生成 ID：若同名的文件快捷方式已发现则跳过，
            // 否则作为系统内置工具（任务管理器、事件查看器等）补入。
            if lower_parse.starts_with("microsoft.autogenerated.{") {
                if existing_names.contains(&name.to_lowercase()) {
                    continue;
                }
                // 去掉明显的卸载/帮助类条目
                let nl = name.to_lowercase();
                if nl.contains("uninstall") || nl.contains("卸载") || nl.contains("help") {
                    continue;
                }
            }
            if lower_parse.contains('\\') {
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

#[derive(Debug, Default)]
pub struct DiscoverResult {
    pub entries: Vec<Entry>,
    pub auto_count: u32,
    pub errors: Vec<String>,
}

pub fn discover_all(
    manual: &[ManualEntry],
    aliases: &HashMap<u64, String>,
) -> DiscoverResult {
    let mut errors = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();

    errors.extend(discover_shortcut_roots(&mut candidates));
    discover_app_paths(&mut candidates);
    let auto_snapshot = candidates.clone();
    errors.extend(discover_uwp_like(&auto_snapshot, &mut candidates));

    for m in manual {
        if let Some(c) = manual_to_candidate(m) {
            candidates.push(c);
        }
    }

    // 去重：同一 dedup_key 保留优先级最高（Manual > 用户开始菜单 > ...）
    candidates.sort_by(|a, b| {
        a.dedup_key
            .cmp(&b.dedup_key)
            .then(a.source.priority().cmp(&b.source.priority()))
            .then(a.name.len().cmp(&b.name.len()))
            .then(a.name.cmp(&b.name))
    });
    let mut deduped: Vec<Candidate> = Vec::with_capacity(candidates.len());
    let mut last_key: Option<String> = None;
    for c in candidates {
        if last_key.as_deref() == Some(c.dedup_key.as_str()) {
            continue;
        }
        last_key = Some(c.dedup_key.clone());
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
}