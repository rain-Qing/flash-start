use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const CONFIG_VERSION: u32 = 2;
pub const SNAPSHOT_VERSION: u32 = 5;

// 全局热键修饰键（与 Win32 MOD_* 一致，不含 MOD_NOREPEAT）
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

pub const VK_SPACE: u32 = 0x20;
pub const VK_BACKTICK: u32 = 0xC0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Main,
    Manage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    UserStartMenu,
    CommonStartMenu,
    Desktop,
    AppPaths,
    Uwp,
    Manual,
    Custom,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::UserStartMenu | Source::CommonStartMenu => "开始菜单",
            Source::Desktop => "桌面",
            Source::AppPaths => "注册表",
            Source::Uwp => "应用商店",
            Source::Manual => "手动",
            Source::Custom => "自定义路径",
        }
    }

    pub fn priority(self) -> u8 {
        match self {
            Source::Manual => 0,
            Source::UserStartMenu => 1,
            Source::CommonStartMenu => 2,
            Source::Desktop | Source::Custom => 3,
            Source::AppPaths => 4,
            Source::Uwp => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchTarget {
    /// 可执行文件、快捷方式（.lnk/.url/.appref-ms）、批处理等本地路径
    File(String),
    /// 手动添加的网址
    Url(String),
    /// UWP / 商店应用的 AUMID
    Uwp(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub alias: String,
    pub sort_key: String,
    pub full_pinyin: String,
    pub initials: String,
    pub word_initials: String,
    pub name_lower: String,
    pub alias_full: String,
    pub alias_initials: String,
    pub alias_word_initials: String,
    pub target: LaunchTarget,
    /// 用于向 Shell 请求图标的路径；UWP 为 `uwp:<AUMID>`；网址为空
    pub icon_source: String,
    pub source: Source,
    pub manual: bool,
    pub available: bool,
}

pub fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if h == 0 {
        1
    } else {
        h
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotkeyConfig {
    pub mods: u32,
    pub vk: u32,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            mods: MOD_ALT,
            vk: VK_BACKTICK,
        }
    }
}

/// 支持双击呼出的鼠标按键
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum MouseButton {
    Middle,
    Back,
    Forward,
    Right,
}

impl MouseButton {
    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Middle => "鼠标中键",
            MouseButton::Back => "侧键 1",
            MouseButton::Forward => "侧键 2",
            MouseButton::Right => "鼠标右键",
        }
    }

    /// 与平台层钩子使用的按键编号一致（0 表示禁用）
    pub fn code(self) -> u8 {
        match self {
            MouseButton::Middle => 1,
            MouseButton::Back => 2,
            MouseButton::Forward => 3,
            MouseButton::Right => 4,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(MouseButton::Middle),
            2 => Some(MouseButton::Back),
            3 => Some(MouseButton::Forward),
            4 => Some(MouseButton::Right),
            _ => None,
        }
    }
}

/// 快捷呼出方式：全局热键、单击鼠标按键（桌面），或旧版双击鼠标按键（桌面）。
/// 默认是全局热键 `Alt + \``。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TriggerConfig {
    Hotkey(HotkeyConfig),
    Click(MouseButton),
    DoubleClick(MouseButton),
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self::Hotkey(HotkeyConfig::default())
    }
}

impl TriggerConfig {
    pub fn label(&self) -> String {
        match self {
            TriggerConfig::Hotkey(h) => crate::discovery::hotkey_label(h.mods, h.vk),
            TriggerConfig::Click(b) => format!("单击{}", b.label()),
            TriggerConfig::DoubleClick(b) => format!("双击{}", b.label()),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ManualKind {
    Path,
    Url,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManualEntry {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub alias: String,
    pub path: String,
    pub kind: ManualKind,
}

/// 主界面默认排序方式（置顶项始终在最上方）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortMode {
    #[default]
    Pinyin,
    Frequency,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    pub hotkey: HotkeyConfig,
    /// 当前呼出方式（旧配置缺少该字段时默认双击鼠标中键）
    #[serde(default)]
    pub trigger: TriggerConfig,
    pub autostart: bool,
    #[serde(default)]
    pub hidden_ids: Vec<u64>,
    #[serde(default)]
    pub manual: Vec<ManualEntry>,
    #[serde(default)]
    pub aliases: HashMap<u64, String>,
    /// 是否纳入 UWP / 应用商店条目（默认关闭）
    #[serde(default)]
    pub include_uwp: bool,
    /// 自定义模式：开启后只扫描 custom_paths 下的快捷方式
    #[serde(default)]
    pub custom_mode: bool,
    /// 自定义扫描路径（文件夹）
    #[serde(default)]
    pub custom_paths: Vec<String>,
    /// 置顶条目 ID，顺序即显示顺序（自定义排序）
    #[serde(default)]
    pub pinned: Vec<u64>,
    /// 最近打开的条目 ID（最新在前）
    #[serde(default)]
    pub recent_ids: Vec<u64>,
    /// 是否把最近打开的 3 个程序放在主界面最上方（默认开启）
    #[serde(default = "default_true")]
    pub recent_top_enabled: bool,
    /// 主界面排序方式（默认拼音；可选使用频率）
    #[serde(default)]
    pub sort_mode: SortMode,
    /// 启动次数（条目 ID → 次数）
    #[serde(default)]
    pub usage: HashMap<u64, u64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            hotkey: HotkeyConfig::default(),
            trigger: TriggerConfig::default(),
            autostart: true,
            hidden_ids: Vec::new(),
            manual: Vec::new(),
            aliases: HashMap::new(),
            include_uwp: false,
            custom_mode: false,
            custom_paths: Vec::new(),
            pinned: Vec::new(),
            recent_ids: Vec::new(),
            recent_top_enabled: true,
            sort_mode: SortMode::Pinyin,
            usage: HashMap::new(),
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        // v2：默认呼出方式由“桌面双击鼠标中键”改为全局热键 Alt + `。
        // 仅迁移仍在使用旧默认值的配置，用户自定义的呼出方式保持不变。
        if self.version < 2 {
            if self.trigger == TriggerConfig::DoubleClick(MouseButton::Middle) {
                let h = HotkeyConfig::default();
                self.hotkey = h;
                self.trigger = TriggerConfig::Hotkey(h);
            }
            self.version = CONFIG_VERSION;
        }
        if self.version == 0 {
            self.version = CONFIG_VERSION;
        }
        if self.hotkey.vk == 0 {
            self.hotkey = HotkeyConfig::default();
        }
        self.hotkey.mods &= MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;
        if let TriggerConfig::Hotkey(h) = &mut self.trigger {
            if h.vk == 0 {
                h.vk = VK_SPACE;
            }
            h.mods &= MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;
        }
        let mut seen = std::collections::HashSet::new();
        self.hidden_ids.retain(|id| seen.insert(*id));
        // 手动项 ID 必须非零且唯一
        let mut ids = std::collections::HashSet::new();
        for m in &mut self.manual {
            if m.id == 0 || !ids.insert(m.id) {
                m.id = stable_hash(&format!("manual:{}:{}:{}", m.id, m.path, m.name));
                ids.insert(m.id);
            }
        }
        // 自定义路径：去空白、去重、去掉末尾多余分隔符
        let mut cleaned: Vec<String> = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();
        for raw in self.custom_paths.drain(..) {
            let trimmed = raw.trim().trim_end_matches(['\\', '/']).to_string();
            let p = if trimmed.is_empty() {
                raw.trim().to_string()
            } else if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
                format!("{trimmed}\\")
            } else {
                trimmed
            };
            if p.is_empty() {
                continue;
            }
            if seen_paths.insert(p.to_lowercase()) {
                cleaned.push(p);
            }
        }
        self.custom_paths = cleaned;
        // 置顶顺序：去重保序
        let mut seen_pinned = std::collections::HashSet::new();
        self.pinned.retain(|id| *id != 0 && seen_pinned.insert(*id));
        // 最近记录：去重保序，限制保留长度
        let mut seen_recent = std::collections::HashSet::new();
        self.recent_ids.retain(|id| *id != 0 && seen_recent.insert(*id));
        self.recent_ids.truncate(32);
        // 使用频率表限制规模，避免配置无限增长
        if self.usage.len() > 1024 {
            let mut pairs: Vec<(u64, u64)> = self.usage.iter().map(|(k, v)| (*k, *v)).collect();
            pairs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            pairs.truncate(1024);
            self.usage = pairs.into_iter().collect();
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub version: u32,
    pub entries: Vec<Entry>,
    pub auto_count: u32,
    pub built_at_unix: u64,
}

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub cache_dir: PathBuf,
    pub snapshot_file: PathBuf,
    pub icons_dir: PathBuf,
    pub log_file: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Self {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir());
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir());
        let config_dir = appdata.join("FlashStart");
        let cache_dir = local.join("FlashStart").join("cache");
        let icons_dir = cache_dir.join("icons");
        let log_file = local.join("FlashStart").join("flashstart.log");
        Self {
            config_file: config_dir.join("config.json"),
            snapshot_file: cache_dir.join("index.bin"),
            config_dir,
            cache_dir,
            icons_dir,
            log_file,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.icons_dir)?;
        if let Some(parent) = self.log_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        Ok(())
    }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn log_line(paths: &AppPaths, msg: &str) {
    use std::io::Write;
    let _ = paths.ensure_dirs();
    if let Ok(meta) = std::fs::metadata(&paths.log_file) {
        if meta.len() > 512 * 1024 {
            let _ = std::fs::write(&paths.log_file, b"");
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.log_file)
    {
        let _ = writeln!(f, "[{}] {}", now_unix(), msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_trigger_is_alt_backtick() {
        let cfg = Config::default();
        assert_eq!(
            cfg.trigger,
            TriggerConfig::Hotkey(HotkeyConfig {
                mods: MOD_ALT,
                vk: VK_BACKTICK
            })
        );
        assert_eq!(cfg.trigger.label(), "Alt + `");
    }

    #[test]
    fn legacy_default_mouse_trigger_migrates_to_hotkey() {
        let legacy = r#"{
            "version": 1,
            "hotkey": {"mods": 3, "vk": 32},
            "trigger": {"DoubleClick": "Middle"},
            "autostart": true
        }"#;
        let mut cfg: Config = serde_json::from_str(legacy).unwrap();
        cfg.sanitize();
        assert_eq!(cfg.version, CONFIG_VERSION);
        assert_eq!(
            cfg.trigger,
            TriggerConfig::Hotkey(HotkeyConfig {
                mods: MOD_ALT,
                vk: VK_BACKTICK
            })
        );
        assert_eq!(cfg.hotkey, HotkeyConfig::default());
    }

    #[test]
    fn custom_trigger_is_preserved_on_migration() {
        let legacy = r#"{
            "version": 1,
            "hotkey": {"mods": 3, "vk": 32},
            "trigger": {"Click": "Back"},
            "autostart": true
        }"#;
        let mut cfg: Config = serde_json::from_str(legacy).unwrap();
        cfg.sanitize();
        assert_eq!(cfg.trigger, TriggerConfig::Click(MouseButton::Back));
        assert_eq!(cfg.trigger.label(), "单击侧键 1");
    }
}