use crate::model::{Config, Entry, SortMode};
use pinyin::ToPinyin;
use std::collections::{HashMap, HashSet};

/// 主界面可见条目的完整顺序：
/// 1. 置顶项（按配置中的自定义顺序）
/// 2. 最近打开的 3 个程序（开启时，排除已置顶项，最新在前）
/// 3. 其余条目按拼音或使用频率排序（频率相同按拼音）
pub fn ordered_visible_indices(
    entries: &[Entry],
    hidden: &HashSet<u64>,
    config: &Config,
) -> Vec<u32> {
    let by_id: HashMap<u64, u32> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id, i as u32))
        .collect();
    let mut placed: HashSet<u32> = HashSet::new();
    let mut out: Vec<u32> = Vec::with_capacity(entries.len());

    for id in &config.pinned {
        if let Some(&idx) = by_id.get(id) {
            let e = &entries[idx as usize];
            if !hidden.contains(&e.id) && placed.insert(idx) {
                out.push(idx);
            }
        }
    }
    if config.recent_top_enabled {
        let mut recent_taken = 0;
        for id in &config.recent_ids {
            if recent_taken >= 3 {
                break;
            }
            if let Some(&idx) = by_id.get(id) {
                let e = &entries[idx as usize];
                if !hidden.contains(&e.id) && placed.insert(idx) {
                    out.push(idx);
                    recent_taken += 1;
                }
            }
        }
    }
    let mut rest: Vec<u32> = (0..entries.len() as u32)
        .filter(|&idx| {
            let e = &entries[idx as usize];
            !hidden.contains(&e.id) && !placed.contains(&idx)
        })
        .collect();
    if config.sort_mode == SortMode::Frequency {
        // 稳定排序：次数相同保持原有拼音顺序
        rest.sort_by(|&a, &b| {
            let ca = config.usage.get(&entries[a as usize].id).copied().unwrap_or(0);
            let cb = config.usage.get(&entries[b as usize].id).copied().unwrap_or(0);
            cb.cmp(&ca)
        });
    }
    out.extend(rest);
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    /// 全拼（英文按字母展开）
    pub full: String,
    /// 逐字首字母（中文每字首字母，英文每字母保留）
    pub initials: String,
    /// 按词首字母（中文每字首字母，英文每个单词首字母）
    pub word_initials: String,
    /// 归一化后的原文，用于中文/英文原名包含匹配
    pub lower: String,
}

/// 归一化查询：转小写，仅保留字母数字（含汉字），去除空白和标点
pub fn normalize_search(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

pub fn make_keys(s: &str) -> Keys {
    let mut keys = Keys::default();
    keys.lower = normalize_search(s);
    let mut prev_ascii = false;
    for ch in s.chars() {
        if let Some(py) = ch.to_pinyin() {
            let plain = py.plain();
            keys.full.push_str(plain);
            let first = py.first_letter();
            keys.initials.push_str(first);
            keys.word_initials.push_str(first);
            prev_ascii = false;
        } else if ch.is_ascii_alphanumeric() {
            let lc = ch.to_ascii_lowercase();
            keys.full.push(lc);
            keys.initials.push(lc);
            if !prev_ascii {
                keys.word_initials.push(lc);
            }
            prev_ascii = true;
        } else if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                keys.full.push(lc);
                keys.initials.push(lc);
                keys.word_initials.push(lc);
            }
            prev_ascii = false;
        } else {
            prev_ascii = false;
        }
    }
    keys
}

impl Entry {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        id: u64,
        name: String,
        alias: String,
        target: crate::model::LaunchTarget,
        icon_source: String,
        source: crate::model::Source,
        manual: bool,
        available: bool,
    ) -> Self {
        let name = name.trim().to_string();
        let name = if name.is_empty() {
            "未命名".to_string()
        } else {
            name
        };
        let alias = alias.trim().to_string();
        let nk = make_keys(&name);
        let ak = make_keys(&alias);
        let sort_key = if nk.full.is_empty() {
            nk.lower.clone()
        } else {
            nk.full.clone()
        };
        Entry {
            id,
            name,
            alias,
            sort_key,
            full_pinyin: nk.full,
            initials: nk.initials,
            word_initials: nk.word_initials,
            name_lower: nk.lower,
            alias_full: ak.full,
            alias_initials: ak.initials,
            alias_word_initials: ak.word_initials,
            target,
            icon_source,
            source,
            manual,
            available,
        }
    }
}

pub const SIDEBAR_INDEX_CHARS: [char; 27] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R',
    'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '#',
];

/// 条目在拼音侧栏中的分组：A–Z 对应 0–25，其余（数字/符号）归入 `#`（26）
pub fn entry_letter_index(e: &Entry) -> usize {
    let ch = e
        .initials
        .chars()
        .next()
        .or_else(|| e.full_pinyin.chars().next())
        .or_else(|| e.name_lower.chars().next());
    match ch.map(|c| c.to_ascii_uppercase()) {
        Some(c) if c.is_ascii_uppercase() => (c as u8 - b'A') as usize,
        _ => 26,
    }
}

fn key_matches(full: &str, initials: &str, word_initials: &str, lower: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    full.starts_with(q)
        || initials.starts_with(q)
        || word_initials.starts_with(q)
        || lower.starts_with(q)
        || lower.contains(q)
}

pub fn entry_matches(e: &Entry, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    if key_matches(
        &e.full_pinyin,
        &e.initials,
        &e.word_initials,
        &e.name_lower,
        q,
    ) {
        return true;
    }
    !e.alias_full.is_empty()
        && key_matches(
            &e.alias_full,
            &e.alias_initials,
            &e.alias_word_initials,
            &e.alias_full,
            q,
        )
}

/// 增量搜索缓存：查询扩展时只在上次结果内继续过滤。
#[derive(Default)]
pub struct SearchCache {
    last_query: String,
    last_indices: Vec<u32>,
}

impl SearchCache {
    pub fn invalidate(&mut self) {
        self.last_query.clear();
        self.last_indices.clear();
    }

    /// `base` 为允许参与搜索的条目下标（已排序）。
    pub fn search(&mut self, entries: &[Entry], base: &[u32], raw_query: &str) -> Vec<u32> {
        let q = normalize_search(raw_query);
        if q.is_empty() {
            self.last_query.clear();
            self.last_indices = base.to_vec();
            return base.to_vec();
        }
        let result: Vec<u32> =
            if !self.last_query.is_empty() && q.starts_with(&self.last_query) {
                self.last_indices
                    .iter()
                    .copied()
                    .filter(|&i| entry_matches(&entries[i as usize], &q))
                    .collect()
            } else {
                base.iter()
                    .copied()
                    .filter(|&i| entry_matches(&entries[i as usize], &q))
                    .collect()
            };
        self.last_query = q;
        self.last_indices = result.clone();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinyin_keys_for_chinese_and_english() {
        let k = make_keys("微信");
        assert_eq!(k.full, "weixin");
        assert_eq!(k.initials, "wx");
        assert_eq!(k.word_initials, "wx");
        assert_eq!(k.lower, "微信");

        let k = make_keys("Google Chrome");
        assert_eq!(k.full, "googlechrome");
        assert_eq!(k.initials, "googlechrome");
        assert_eq!(k.word_initials, "gc");
        assert_eq!(k.lower, "googlechrome");

        let k = make_keys("抖音直播伴侣");
        assert_eq!(k.initials, "dyzbbl");

        let k = make_keys("Visual Studio Code");
        assert_eq!(k.word_initials, "vsc");
        assert!(k.full.starts_with("visualstudiocode"));
    }

    #[test]
    fn search_matches_initials_full_and_contains() {
        use crate::model::{LaunchTarget, Source};
        let mk = |name: &str, id: u64| {
            Entry::build(
                id,
                name.to_string(),
                String::new(),
                LaunchTarget::File("x".into()),
                String::new(),
                Source::UserStartMenu,
                false,
                true,
            )
        };
        let mut entries = vec![
            mk("微信", 1),
            mk("网易云音乐", 2),
            mk("Google Chrome", 3),
            mk("Visual Studio Code", 4),
            mk("文件资源管理器", 5),
        ];
        entries.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        let base: Vec<u32> = (0..entries.len() as u32).collect();
        let mut cache = SearchCache::default();
        let r = cache.search(&entries, &base, "wx");
        assert_eq!(r.len(), 1);
        assert_eq!(entries[r[0] as usize].name, "微信");
        let r = cache.search(&entries, &base, "wyyy");
        assert_eq!(r.len(), 1);
        assert_eq!(entries[r[0] as usize].name, "网易云音乐");
        let r = cache.search(&entries, &base, "vsc");
        assert_eq!(entries[r[0] as usize].name, "Visual Studio Code");
        let r = cache.search(&entries, &base, "chrome");
        assert_eq!(entries[r[0] as usize].name, "Google Chrome");
        let r = cache.search(&entries, &base, "文件");
        assert_eq!(entries[r[0] as usize].name, "文件资源管理器");
        let r = cache.search(&entries, &base, "");
        assert_eq!(r.len(), entries.len());
    }

    #[test]
    fn sorting_is_by_pinyin() {
        let a = make_keys("微信");
        let b = make_keys("钉钉");
        let c = make_keys("Visual Studio Code");
        let mut v = vec![a, b, c];
        v.sort_by(|x, y| x.full.cmp(&y.full));
        assert_eq!(v[0].full, "dingding");
        assert_eq!(v[1].full, "visualstudiocode");
        assert_eq!(v[2].full, "weixin");
    }

    #[test]
    fn ordering_pinned_recent_and_frequency() {
        use crate::model::{LaunchTarget, ManualEntry, ManualKind, Source};
        let mk = |name: &str, id: u64| {
            Entry::build(
                id,
                name.to_string(),
                String::new(),
                LaunchTarget::File("x".into()),
                String::new(),
                Source::UserStartMenu,
                false,
                true,
            )
        };
        let mut entries = vec![
            mk("钉钉", 10),
            mk("微信", 20),
            mk("网易云音乐", 30),
            mk("Google Chrome", 40),
            mk("Visual Studio Code", 50),
        ];
        entries.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        let name_order = |v: &[u32]| -> Vec<String> {
            v.iter().map(|&i| entries[i as usize].name.clone()).collect()
        };
        let hidden = HashSet::new();
        let mut cfg = Config::default();
        // 默认：纯拼音
        let names = name_order(&ordered_visible_indices(&entries, &hidden, &cfg));
        assert_eq!(
            names,
            vec!["钉钉", "Google Chrome", "Visual Studio Code", "网易云音乐", "微信"]
        );
        // 置顶自定义顺序：微信、钉钉排最前且顺序可自定义
        cfg.pinned = vec![20, 10];
        // 最近 3 个（微信已置顶被跳过）：Chrome、钉钉？钉钉已置顶跳过，取网易、VSCode
        cfg.recent_ids = vec![40, 20, 10, 30, 50];
        let names = name_order(&ordered_visible_indices(&entries, &hidden, &cfg));
        assert_eq!(
            names,
            vec![
                "微信",
                "钉钉",
                "Google Chrome",
                "网易云音乐",
                "Visual Studio Code"
            ]
        );
        // 关闭最近置顶后，其余按拼音
        cfg.recent_top_enabled = false;
        let names = name_order(&ordered_visible_indices(&entries, &hidden, &cfg));
        assert_eq!(
            names,
            vec!["微信", "钉钉", "Google Chrome", "Visual Studio Code", "网易云音乐"]
        );
        // 使用频率排序：网易 3 次、VSCode 1 次，其余 0 次按拼音
        cfg.pinned.clear();
        cfg.recent_top_enabled = false;
        cfg.sort_mode = SortMode::Frequency;
        cfg.usage.insert(30, 3);
        cfg.usage.insert(50, 1);
        let names = name_order(&ordered_visible_indices(&entries, &hidden, &cfg));
        assert_eq!(
            names,
            vec!["网易云音乐", "Visual Studio Code", "钉钉", "Google Chrome", "微信"]
        );
        // 旧配置没有新字段时：最近置顶默认开启
        let legacy = r#"{"version":1,"hotkey":{"mods":3,"vk":32},"autostart":true}"#;
        let parsed: Config = serde_json::from_str(legacy).unwrap();
        assert!(parsed.recent_top_enabled);
        assert_eq!(parsed.sort_mode, SortMode::Pinyin);
        let _ = ManualEntry {
            id: 1,
            name: String::new(),
            alias: String::new(),
            path: String::new(),
            kind: ManualKind::Path,
        };
    }
}