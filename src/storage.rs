use crate::model::{
    AppPaths, Config, Entry, SnapshotFile, CONFIG_VERSION, SNAPSHOT_VERSION,
};
use std::io;

pub fn load_config(paths: &AppPaths) -> (Config, bool) {
    match std::fs::read(&paths.config_file) {
        Ok(bytes) => match serde_json::from_slice::<Config>(&bytes) {
            Ok(mut cfg) => {
                let old_version = cfg.version;
                cfg.sanitize();
                if old_version != cfg.version {
                    let _ = save_config(paths, &cfg);
                }
                (cfg, false)
            }
            Err(e) => {
                let _ = crate::model::log_line(paths, &format!("config parse error: {e}"));
                let bak = paths.config_file.with_extension("json.bak");
                let _ = std::fs::copy(&paths.config_file, bak);
                (Config::default(), true)
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Config::default(), true),
        Err(e) => {
            let _ = crate::model::log_line(paths, &format!("config read error: {e}"));
            (Config::default(), true)
        }
    }
}

pub fn save_config(paths: &AppPaths, cfg: &Config) -> io::Result<()> {
    let _ = paths.ensure_dirs();
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    let tmp = paths.config_file.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &paths.config_file)?;
    Ok(())
}

pub fn load_snapshot(paths: &AppPaths) -> Option<SnapshotFile> {
    let bytes = std::fs::read(&paths.snapshot_file).ok()?;
    let snap: SnapshotFile = bincode::deserialize(&bytes).ok()?;
    if snap.version != SNAPSHOT_VERSION {
        return None;
    }
    Some(snap)
}

pub fn save_snapshot(paths: &AppPaths, entries: &[Entry], auto_count: u32) {
    let _ = paths.ensure_dirs();
    let snap = SnapshotFile {
        version: SNAPSHOT_VERSION,
        entries: entries.to_vec(),
        auto_count,
        built_at_unix: crate::model::now_unix(),
    };
    if let Ok(bytes) = bincode::serialize(&snap) {
        let tmp = paths.snapshot_file.with_extension("bin.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &paths.snapshot_file);
        }
    }
}

/// 图标磁盘缓存：16 字节头 + 预乘 BGRA 像素
pub const ICON_MAGIC: &[u8; 4] = b"FSI1";

pub fn icon_cache_path(paths: &AppPaths, id: u64) -> std::path::PathBuf {
    paths.icons_dir.join(format!("{id:016x}.bin"))
}

pub fn gc_icon_cache(paths: &AppPaths, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(&paths.icons_dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = Vec::new();
    let mut total: u64 = 0;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("bin") {
            continue;
        }
        if let Ok(meta) = ent.metadata() {
            if !meta.is_file() {
                continue;
            }
            total += meta.len();
            files.push((
                meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                meta.len(),
                p,
            ));
        }
    }
    const HARD_CAP: u64 = 64 * 1024 * 1024;
    const SOFT_CAP: u64 = 48 * 1024 * 1024;
    if total <= HARD_CAP {
        return;
    }
    files.sort_by_key(|f| f.0);
    let mut removed = 0u64;
    for (_, len, p) in files {
        if total <= SOFT_CAP {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            total = total.saturating_sub(len);
            removed += len;
        }
    }
    let _ = crate::model::log_line(
        paths,
        &format!("icon cache gc removed {} bytes", removed),
    );
}

pub fn remove_icons_not_in(paths: &AppPaths, valid_ids: &std::collections::HashSet<u64>) {
    let Ok(rd) = std::fs::read_dir(&paths.icons_dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Ok(id) = u64::from_str_radix(stem, 16) {
            if !valid_ids.contains(&id) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

pub fn clean_old_icon_cache(paths: &AppPaths, max_age_days: u64, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(&paths.icons_dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let max_age = std::time::Duration::from_secs(max_age_days * 86400);
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = Vec::new();
    let mut total = 0u64;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("bin") {
            continue;
        }
        if let Ok(meta) = ent.metadata() {
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            if now.duration_since(modified).unwrap_or_default() > max_age {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            total += meta.len();
            files.push((modified, meta.len(), p));
        }
    }
    if total > max_bytes {
        files.sort_by_key(|f| f.0);
        for (_, len, p) in files {
            if total <= max_bytes * 3 / 4 {
                break;
            }
            if std::fs::remove_file(p).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

pub fn default_config_version_ok(cfg: &Config) -> bool {
    cfg.version == CONFIG_VERSION
}