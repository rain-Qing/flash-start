use crate::discovery;
use crate::icon::{self, IconImage};
use crate::model::{AppPaths, Entry, ManualEntry};
use crate::platform::{self, LaunchFailure, WM_APP_WORKER};
use crate::storage;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
};

#[derive(Debug)]
pub enum WorkerEvent {
    Snapshot {
        entries: Arc<Vec<Entry>>,
        auto_count: u32,
        ms: u128,
        errors: Vec<String>,
    },
    Icon {
        id: u64,
        image: Option<IconImage>,
    },
    LaunchFailed {
        name: String,
        msg: String,
    },
}

#[derive(Clone)]
pub struct EventSink {
    hwnd: isize,
    queue: Arc<Mutex<Vec<WorkerEvent>>>,
}

impl EventSink {
    pub fn new(hwnd: HWND, queue: Arc<Mutex<Vec<WorkerEvent>>>) -> Self {
        Self {
            hwnd: hwnd.0 as isize,
            queue,
        }
    }

    pub fn send(&self, ev: WorkerEvent) {
        if let Ok(mut q) = self.queue.lock() {
            q.push(ev);
        }
        let hwnd = HWND(self.hwnd as *mut c_void);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                hwnd,
                WM_APP_WORKER,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub enum ScanCmd {
    UpdateAndScan {
        manual: Vec<ManualEntry>,
        aliases: HashMap<u64, String>,
        options: discovery::DiscoverOptions,
    },
    Refresh,
    Trigger,
}

fn do_scan(
    sink: &EventSink,
    paths: &AppPaths,
    manual: &[ManualEntry],
    aliases: &HashMap<u64, String>,
    options: &discovery::DiscoverOptions,
) {
    let t0 = Instant::now();
    let res = discovery::discover_all(manual, aliases, options);
    let ms = t0.elapsed().as_millis();
    let auto_count = res.auto_count;
    let errors = res.errors;
    storage::save_snapshot(paths, &res.entries, auto_count);
    let entries = Arc::new(res.entries);
    sink.send(WorkerEvent::Snapshot {
        entries,
        auto_count,
        ms,
        errors,
    });
}

pub fn spawn_scanner(
    sink: EventSink,
    paths: AppPaths,
    manual: Vec<ManualEntry>,
    aliases: HashMap<u64, String>,
    options: discovery::DiscoverOptions,
) -> Sender<ScanCmd> {
    let (tx, rx) = mpsc::channel::<ScanCmd>();
    thread::Builder::new()
        .name("flashstart-scan".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut manual = manual;
            let mut aliases = aliases;
            let mut options = options;
            do_scan(&sink, &paths, &manual, &aliases, &options);
            loop {
                match rx.recv() {
                    Ok(ScanCmd::UpdateAndScan {
                        manual: m,
                        aliases: a,
                        options: o,
                    }) => {
                        manual = m;
                        aliases = a;
                        options = o;
                        // 合并等待期间到达的更新
                        while let Ok(cmd) = rx.try_recv() {
                            match cmd {
                                ScanCmd::UpdateAndScan {
                                    manual: m2,
                                    aliases: a2,
                                    options: o2,
                                } => {
                                    manual = m2;
                                    aliases = a2;
                                    options = o2;
                                }
                                _ => {}
                            }
                        }
                        do_scan(&sink, &paths, &manual, &aliases, &options);
                    }
                    Ok(ScanCmd::Refresh) => {
                        while let Ok(cmd) = rx.try_recv() {
                            if let ScanCmd::UpdateAndScan {
                                manual: m2,
                                aliases: a2,
                                options: o2,
                            } = cmd
                            {
                                manual = m2;
                                aliases = a2;
                                options = o2;
                            }
                        }
                        do_scan(&sink, &paths, &manual, &aliases, &options);
                    }
                    Ok(ScanCmd::Trigger) => {
                        // 650ms 防抖；期间有新的变更则继续等待
                        loop {
                            match rx.recv_timeout(Duration::from_millis(650)) {
                                Ok(ScanCmd::Trigger) => continue,
                                Ok(ScanCmd::UpdateAndScan {
                                    manual: m2,
                                    aliases: a2,
                                    options: o2,
                                }) => {
                                    manual = m2;
                                    aliases = a2;
                                    options = o2;
                                    continue;
                                }
                                Ok(ScanCmd::Refresh) => break,
                                Err(RecvTimeoutError::Timeout) => break,
                                Err(RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        // 排空队列中剩余触发，避免连续扫描
                        while let Ok(cmd) = rx.try_recv() {
                            if let ScanCmd::UpdateAndScan {
                                manual: m2,
                                aliases: a2,
                                options: o2,
                            } = cmd
                            {
                                manual = m2;
                                aliases = a2;
                                options = o2;
                            }
                        }
                        do_scan(&sink, &paths, &manual, &aliases, &options);
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("spawn scanner");
    tx
}

fn spawn_dir_watcher(dir: std::path::PathBuf, tx: Sender<ScanCmd>, paths: AppPaths) {
    thread::Builder::new()
        .name("flashstart-watch-dir".into())
        .spawn(move || {
            let wdir = platform::wide(&dir.to_string_lossy());
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wdir.as_ptr()),
                    FILE_LIST_DIRECTORY.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS,
                    None,
                )
            };
            let Ok(handle) = handle else {
                let _ = status_log(&paths, &format!("watcher open failed: {}", dir.display()));
                return;
            };
            let mut buf = [0u32; 2048];
            loop {
                let mut bytes = 0u32;
                let r = unsafe {
                    ReadDirectoryChangesW(
                        handle,
                        buf.as_mut_ptr() as *mut c_void,
                        (buf.len() * 4) as u32,
                        true,
                        FILE_NOTIFY_CHANGE_FILE_NAME
                            | FILE_NOTIFY_CHANGE_DIR_NAME
                            | FILE_NOTIFY_CHANGE_LAST_WRITE,
                        Some(&mut bytes),
                        None,
                        None,
                    )
                };
                if r.is_err() {
                    break;
                }
                let _ = tx.send(ScanCmd::Trigger);
            }
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        })
        .ok();
}

fn spawn_reg_watcher(root: HKEY, subkey: &'static str, tx: Sender<ScanCmd>, paths: AppPaths) {
    let root_addr = root.0 as usize;
    thread::Builder::new()
        .name("flashstart-watch-reg".into())
        .spawn(move || {
            let root = HKEY(root_addr as *mut c_void);
            unsafe {
                let wsub = platform::wide(subkey);
                let mut hkey = HKEY::default();
                if RegOpenKeyExW(root, PCWSTR(wsub.as_ptr()), 0, KEY_NOTIFY, &mut hkey).is_err() {
                    return;
                }
                loop {
                    let r = RegNotifyChangeKeyValue(
                        hkey,
                        true,
                        REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                        None,
                        false,
                    );
                    if r.is_err() {
                        break;
                    }
                    let _ = tx.send(ScanCmd::Trigger);
                }
                let _ = RegCloseKey(hkey);
                let _ = status_log(&paths, "registry watcher stopped");
            }
        })
        .ok();
}

fn status_log(paths: &AppPaths, msg: &str) -> std::io::Result<()> {
    crate::model::log_line(paths, msg);
    Ok(())
}

pub fn spawn_watcher_for_path(path: &str, tx: Sender<ScanCmd>, paths: AppPaths) {
    let p = std::path::Path::new(path.trim());
    if p.is_dir() {
        spawn_dir_watcher(p.to_path_buf(), tx, paths);
    } else if p.is_file() {
        if let Some(parent) = p.parent() {
            spawn_dir_watcher(parent.to_path_buf(), tx, paths);
        }
    }
}

pub fn spawn_watchers(tx: Sender<ScanCmd>, paths: AppPaths, custom_paths: &[String]) {
    for dir in discovery::all_scan_roots() {
        spawn_dir_watcher(dir, tx.clone(), paths.clone());
    }
    for p in custom_paths {
        spawn_watcher_for_path(p, tx.clone(), paths.clone());
    }
    spawn_reg_watcher(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        tx.clone(),
        paths.clone(),
    );
    spawn_reg_watcher(
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        tx.clone(),
        paths.clone(),
    );
}

// ---------- 图标线程 ----------

pub struct IconRequest {
    pub id: u64,
    pub source: String,
}

pub fn spawn_icon_worker(sink: EventSink, paths: AppPaths) -> Sender<IconRequest> {
    let (tx, rx) = mpsc::channel::<IconRequest>();
    thread::Builder::new()
        .name("flashstart-icons".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            storage::clean_old_icon_cache(&paths, 30, 24 * 1024 * 1024);
            loop {
                let Ok(first) = rx.recv() else { break };
                let mut batch = vec![first];
                while batch.len() < 8 {
                    match rx.try_recv() {
                        Ok(r) => batch.push(r),
                        Err(_) => break,
                    }
                }
                for req in batch {
                    let image = icon::get_icon(&paths, req.id, &req.source, 48);
                    sink.send(WorkerEvent::Icon {
                        id: req.id,
                        image,
                    });
                }
            }
        })
        .expect("spawn icon worker");
    tx
}

// ---------- 启动线程 ----------

pub fn spawn_launch(entry: Entry, sink: EventSink) {
    thread::Builder::new()
        .name("flashstart-launch".into())
        .spawn(move || {
            if let Err(LaunchFailure::Message(msg)) = platform::launch_target(&entry.target) {
                sink.send(WorkerEvent::LaunchFailed {
                    name: entry.name,
                    msg,
                });
            }
        })
        .ok();
}
