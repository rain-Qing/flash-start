use crate::discovery::{
    hotkey_label, is_modifier_vk, normalize_url_input, trim_shortcut_suffix, url_display_name,
    DiscoverOptions,
};
use crate::icon::IconImage;
use crate::layout::*;
use crate::model::*;
use crate::pinyin_index::{entry_letter_index, ordered_visible_indices, SearchCache};
use crate::platform::{self, TrayCommand};
use crate::render::{PaintData, PaintResult, Renderer, Theme};
use crate::workers::{self, EventSink, IconRequest, ScanCmd, WorkerEvent};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow,
    CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetClientRect, KillTimer, LoadCursorW, PostQuitMessage,
    SetCursor, SetForegroundWindow, SetTimer, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE,
    WM_THEMECHANGED, WM_TIMER, WM_XBUTTONDOWN, IDC_HAND,
};

pub const TIMER_CARET: usize = 1;
pub const TIMER_REFRESH: usize = 2;

const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
const WM_IME_COMPOSITION: u32 = 0x010F;
const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_POWERBROADCAST: u32 = 0x0218;

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_HOME: u32 = 0x24;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_DELETE: u32 = 0x2E;
const VK_0: u32 = 0x30;
const VK_1: u32 = 0x31;
const VK_9: u32 = 0x39;
const VK_A: u32 = 0x41;
const VK_Z: u32 = 0x5A;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const VK_NUMPAD0: u32 = 0x60;
const VK_NUMPAD9: u32 = 0x69;
const VK_F5: u32 = 0x74;
const VK_F24: u32 = 0x87;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;
const MOD_ALT_VK: i32 = 0x12;
const MOD_CTRL_VK: i32 = 0x11;
const MOD_SHIFT_VK: i32 = 0x10;

#[derive(Clone, Debug, PartialEq, Eq)]
enum EditTarget {
    AddUrl,
    Rename { manual_id: u64 },
    Alias { entry_id: u64 },
}

struct EditState {
    target: EditTarget,
    prompt: String,
    buffer: String,
    select_all: bool,
}

#[derive(Debug)]
enum Deferred {
    None,
    Show,
    ShowManage,
    Hide,
    LaunchAndHide(usize),
    TrayMenu,
    PickFiles,
    PickCustomFolders,
    PathsMenu,
    Exit,
}

pub struct App {
    pub hwnd: HWND,
    pub paths: AppPaths,
    pub config: Config,
    hidden: HashSet<u64>,
    hotkey_ok: bool,
    entries: Arc<Vec<Entry>>,
    auto_count: u32,
    snapshot_ready: bool,
    scanning: bool,
    last_scan_ms: u128,
    all_indices: Vec<u32>,
    visible_all: Vec<u32>,
    main_cache: SearchCache,
    manage_cache: SearchCache,
    query: String,
    composition: String,
    results: Vec<u32>,
    selected: usize,
    scroll: usize,
    view: View,
    manage_results: Vec<u32>,
    manage_selected: usize,
    manage_scroll: usize,
    hits: Vec<(Rect, HitAction)>,
    hover: Option<HitAction>,
    mouse: (f32, f32),
    edit: Option<EditState>,
    recording_hotkey: bool,
    rec_mods: u32,
    rec_mouse_btn: u8,
    rec_mouse_ms: Option<Instant>,
    mouse_hook_ok: bool,
    sidebar_drag: bool,
    sidebar_hover: Option<usize>,
    reorder_pins: bool,
    theme: Theme,
    suppress_deactivate: bool,
    visible: bool,
    exiting: bool,
    status: String,
    status_until: Option<Instant>,
    caret_on: bool,
    scale: f32,
    renderer: Option<Renderer>,
    icons: HashMap<u64, Arc<IconImage>>,
    pending_icons: HashSet<u64>,
    failed_icons: HashSet<u64>,
    icon_tx: Sender<IconRequest>,
    scan_tx: Sender<ScanCmd>,
    events: Arc<Mutex<Vec<WorkerEvent>>>,
    sink: EventSink,
    suppress_digit_chars: u8,
}

thread_local! {
    static APP: RefCell<Option<Box<App>>> = RefCell::new(None);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let (result, deferred) = APP.with(|cell| {
        let ok = cell.try_borrow_mut();
        match ok {
            Ok(mut borrow) => {
                if let Some(app) = borrow.as_mut() {
                    let (r, d) = app.on_message(hwnd, msg, wparam, lparam);
                    (Some(r), d)
                } else {
                    (None, Deferred::None)
                }
            }
            Err(_) => (None, Deferred::None),
        }
    });
    let result = match result {
        Some(r) => r,
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };
    if !matches!(deferred, Deferred::None) {
        run_deferred(hwnd, deferred);
    }
    result
}

pub fn window_proc() -> windows::Win32::UI::WindowsAndMessaging::WNDPROC {
    Some(wndproc)
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut b = cell.borrow_mut();
        let app = b.as_mut()?;
        Some(f(app))
    })
}

fn run_deferred(hwnd: HWND, d: Deferred) {
    match d {
        Deferred::None => {}
        Deferred::Show => do_show(hwnd, false),
        Deferred::ShowManage => do_show(hwnd, true),
        Deferred::Hide => do_hide(hwnd),
        Deferred::LaunchAndHide(entry_idx) => {
            let entry = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .and_then(|a| a.entries.get(entry_idx).cloned())
            });
            if let Some(e) = &entry {
                let id = e.id;
                APP.with(|cell| {
                    if let Some(a) = cell.borrow_mut().as_mut() {
                        a.record_launch(id);
                    }
                });
            }
            do_hide(hwnd);
            if let Some(e) = entry {
                let sink = APP.with(|cell| cell.borrow().as_ref().map(|a| a.sink.clone()));
                if let Some(sink) = sink {
                    workers::spawn_launch(e, sink);
                }
            }
        }
        Deferred::TrayMenu => {
            let auto = APP.with(|cell| {
                let mut b = cell.borrow_mut();
                b.as_mut()
                    .map(|a| {
                        a.suppress_deactivate = true;
                        a.config.autostart
                    })
                    .unwrap_or(false)
            });
            let cmd = platform::show_tray_menu(hwnd, auto);
            let next = APP.with(|cell| {
                let mut b = cell.borrow_mut();
                let Some(a) = b.as_mut() else {
                    return Deferred::None;
                };
                a.suppress_deactivate = false;
                match cmd {
                    Some(TrayCommand::Show) => Deferred::Show,
                    Some(TrayCommand::Manage) => Deferred::ShowManage,
                    Some(TrayCommand::Refresh) => {
                        a.trigger_refresh();
                        Deferred::None
                    }
                    Some(TrayCommand::ToggleAutostart) => {
                        a.toggle_autostart();
                        Deferred::None
                    }
                    Some(TrayCommand::Exit) => {
                        a.exiting = true;
                        Deferred::Exit
                    }
                    None => Deferred::None,
                }
            });
            if !matches!(next, Deferred::None) {
                run_deferred(hwnd, next);
            }
        }
        Deferred::PickFiles => {
            APP.with(|cell| {
                if let Some(a) = cell.borrow_mut().as_mut() {
                    a.suppress_deactivate = true;
                }
            });
            let files = platform::pick_files(hwnd);
            APP.with(|cell| {
                let mut b = cell.borrow_mut();
                if let Some(a) = b.as_mut() {
                    a.suppress_deactivate = false;
                    if !files.is_empty() {
                        a.add_manual_paths(files);
                    }
                }
            });
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            APP.with(|cell| {
                if let Some(a) = cell.borrow_mut().as_mut() {
                    a.invalidate();
                }
            });
        }
        Deferred::PickCustomFolders => {
            APP.with(|cell| {
                if let Some(a) = cell.borrow_mut().as_mut() {
                    a.suppress_deactivate = true;
                }
            });
            let dirs = platform::pick_folders(hwnd);
            APP.with(|cell| {
                let mut b = cell.borrow_mut();
                if let Some(a) = b.as_mut() {
                    a.suppress_deactivate = false;
                    if !dirs.is_empty() {
                        a.add_custom_paths(dirs);
                    }
                    a.invalidate();
                }
            });
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Deferred::PathsMenu => {
            let paths = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .map(|a| a.config.custom_paths.clone())
                    .unwrap_or_default()
            });
            APP.with(|cell| {
                if let Some(a) = cell.borrow_mut().as_mut() {
                    a.suppress_deactivate = true;
                }
            });
            let cmd = platform::show_paths_menu(hwnd, &paths);
            let next = APP.with(|cell| {
                let mut b = cell.borrow_mut();
                let Some(a) = b.as_mut() else {
                    return Deferred::None;
                };
                a.suppress_deactivate = false;
                match cmd {
                    Some(platform::PathMenuCommand::AddFolder) => Deferred::PickCustomFolders,
                    Some(platform::PathMenuCommand::Remove(idx)) => {
                        a.remove_custom_path(idx);
                        Deferred::None
                    }
                    None => Deferred::None,
                }
            });
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            if !matches!(next, Deferred::None) {
                run_deferred(hwnd, next);
            }
        }
        Deferred::Exit => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
}

fn do_show(hwnd: HWND, manage: bool) {
    APP.with(|cell| {
        if let Some(a) = cell.borrow_mut().as_mut() {
            a.prepare_show(manage);
        }
    });
    let info = platform::show_main_window(hwnd, W, H);
    APP.with(|cell| {
        if let Some(a) = cell.borrow_mut().as_mut() {
            a.finish_show(info);
        }
    });
}

fn do_hide(hwnd: HWND) {
    APP.with(|cell| {
        if let Some(a) = cell.borrow_mut().as_mut() {
            a.prepare_hide();
        }
    });
    platform::hide_main_window(hwnd);
    APP.with(|cell| {
        if let Some(a) = cell.borrow_mut().as_mut() {
            a.finish_hide();
        }
    });
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hwnd: HWND,
        paths: AppPaths,
        config: Config,
        renderer: Option<Renderer>,
        initial_entries: Vec<Entry>,
        snapshot_ready: bool,
        auto_count: u32,
        scan_tx: Sender<ScanCmd>,
        icon_tx: Sender<IconRequest>,
        events: Arc<Mutex<Vec<WorkerEvent>>>,
        sink: EventSink,
        hotkey_ok: bool,
        mouse_hook_ok: bool,
    ) -> Box<Self> {
        let hidden: HashSet<u64> = config.hidden_ids.iter().copied().collect();
        let entries = Arc::new(initial_entries);
        let mut app = Box::new(Self {
            hwnd,
            paths,
            config,
            hidden,
            hotkey_ok,
            entries,
            auto_count,
            snapshot_ready,
            scanning: !snapshot_ready,
            last_scan_ms: 0,
            all_indices: Vec::new(),
            visible_all: Vec::new(),
            main_cache: SearchCache::default(),
            manage_cache: SearchCache::default(),
            query: String::new(),
            composition: String::new(),
            results: Vec::new(),
            selected: 0,
            scroll: 0,
            view: View::Main,
            manage_results: Vec::new(),
            manage_selected: 0,
            manage_scroll: 0,
            hits: Vec::new(),
            hover: None,
            mouse: (-1.0, -1.0),
            edit: None,
            recording_hotkey: false,
            rec_mods: 0,
            rec_mouse_btn: 0,
            rec_mouse_ms: None,
            mouse_hook_ok,
            sidebar_drag: false,
            sidebar_hover: None,
            reorder_pins: false,
            theme: Theme::system(),
            suppress_deactivate: false,
            visible: false,
            exiting: false,
            status: String::new(),
            status_until: None,
            caret_on: true,
            scale: 1.0,
            renderer,
            icons: HashMap::new(),
            pending_icons: HashSet::new(),
            failed_icons: HashSet::new(),
            icon_tx,
            scan_tx,
            events,
            sink,
            suppress_digit_chars: 0,
        });
        app.rebuild_base();
        app.refresh_lists(true);
        app
    }

    pub fn prepare_show(&mut self, manage: bool) {
        self.visible = true;
        self.suppress_deactivate = false;
        self.suppress_digit_chars = 0;
        if self.recording_hotkey {
            self.cancel_recording(false);
        }
        self.edit = None;
        self.composition.clear();
        self.query.clear();
        self.status.clear();
        self.status_until = None;
        self.selected = 0;
        self.scroll = 0;
        self.manage_selected = 0;
        self.manage_scroll = 0;
        self.view = if manage { View::Manage } else { View::Main };
        self.main_cache.invalidate();
        self.manage_cache.invalidate();
        self.hover = None;
        self.mouse = (-1.0, -1.0);
        self.caret_on = true;
        self.sidebar_drag = false;
        self.sidebar_hover = None;
        self.reorder_pins = false;
        self.theme = Theme::system();
        self.refresh_lists(true);
    }

    pub fn finish_show(&mut self, info: platform::ShowInfo) {
        self.scale = info.scale.clamp(0.5, 4.0);
        self.visible = true;
        self.caret_on = true;
        unsafe {
            SetTimer(self.hwnd, TIMER_CARET, 530, None);
        }
        self.invalidate();
    }

    pub fn prepare_hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.suppress_deactivate = false;
        if self.recording_hotkey {
            self.cancel_recording(false);
        }
        self.edit = None;
        self.composition.clear();
        self.caret_on = false;
        self.reorder_pins = false;
        if self.sidebar_drag {
            self.sidebar_drag = false;
            self.sidebar_hover = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        unsafe {
            KillTimer(self.hwnd, TIMER_CARET);
        }
    }

    pub fn finish_hide(&mut self) {
        self.query.clear();
        self.view = View::Main;
        self.main_cache.invalidate();
        self.manage_cache.invalidate();
        self.hover = None;
        self.refresh_lists(true);
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_until = Some(Instant::now() + Duration::from_secs(4));
    }

    fn active_status(&self) -> &str {
        if let Some(t) = self.status_until {
            if Instant::now() >= t {
                return "";
            }
        }
        &self.status
    }

    fn save_config(&mut self) {
        if let Err(e) = crate::storage::save_config(&self.paths, &self.config) {
            self.set_status(format!("保存配置失败：{e}"));
        }
    }

    fn sync_hidden(&mut self) {
        self.hidden = self.config.hidden_ids.iter().copied().collect();
    }

    fn trigger_rescan_update(&mut self) {
        self.scanning = true;
        let options = DiscoverOptions {
            include_uwp: self.config.include_uwp,
            custom_mode: self.config.custom_mode,
            custom_paths: self.config.custom_paths.clone(),
        };
        let _ = self.scan_tx.send(ScanCmd::UpdateAndScan {
            manual: self.config.manual.clone(),
            aliases: self.config.aliases.clone(),
            options,
        });
    }

    fn trigger_refresh(&mut self) {
        self.scanning = true;
        let _ = self.scan_tx.send(ScanCmd::Refresh);
        self.set_status("正在刷新索引…");
        self.invalidate();
    }

    fn rebuild_base(&mut self) {
        let n = self.entries.len() as u32;
        let all: Vec<u32> = (0..n).collect();
        let visible = ordered_visible_indices(&self.entries, &self.hidden, &self.config);
        for e in self.entries.iter() {
            if e.icon_source.trim().is_empty() {
                self.failed_icons.insert(e.id);
            }
        }
        self.all_indices = all;
        self.visible_all = visible;
        self.main_cache.invalidate();
        self.manage_cache.invalidate();
    }

    /// 置顶项（按自定义顺序）在当前条目数组中的下标
    fn pinned_indices(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for id in &self.config.pinned {
            if !seen.insert(*id) {
                continue;
            }
            if let Some(idx) = self.entries.iter().position(|e| e.id == *id) {
                out.push(idx as u32);
            }
        }
        out
    }

    fn record_launch(&mut self, id: u64) {
        self.config.recent_ids.retain(|x| *x != id);
        self.config.recent_ids.insert(0, id);
        self.config.recent_ids.truncate(32);
        let count = self.config.usage.entry(id).or_insert(0);
        *count += 1;
        self.save_config();
        self.rebuild_base();
    }

    fn fix_manage_scroll(&mut self) {
        let total = self.manage_results.len();
        if total == 0 {
            self.manage_selected = 0;
            self.manage_scroll = 0;
            return;
        }
        self.manage_selected = self.manage_selected.min(total - 1);
        if self.manage_selected < self.manage_scroll {
            self.manage_scroll = self.manage_selected;
        }
        if self.manage_selected >= self.manage_scroll + MANAGE_ROWS {
            self.manage_scroll = self.manage_selected + 1 - MANAGE_ROWS;
        }
        let max_scroll = total.saturating_sub(MANAGE_ROWS);
        if self.manage_scroll > max_scroll {
            self.manage_scroll = max_scroll;
        }
    }

    fn exit_reorder(&mut self) {
        if !self.reorder_pins {
            return;
        }
        self.reorder_pins = false;
        self.query.clear();
        self.manage_selected = 0;
        self.manage_scroll = 0;
        self.manage_cache.invalidate();
        self.refresh_lists(true);
        self.invalidate();
    }

    fn fix_scroll(&mut self, rows: usize, total: usize) {
        if total == 0 {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        self.selected = self.selected.min(total - 1);
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        if self.selected >= self.scroll + rows {
            self.scroll = self.selected + 1 - rows;
        }
        let max_scroll = total.saturating_sub(rows);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
    }

    fn refresh_lists(&mut self, reset: bool) {
        match self.view {
            View::Main => {
                let entries = self.entries.clone();
                self.results = self.main_cache.search(&entries, &self.visible_all, &self.query);
                if reset {
                    self.selected = 0;
                    self.scroll = 0;
                }
                let total = self.results.len();
                self.fix_scroll(MAIN_ROWS, total);
            }
            View::Manage => {
                let entries = self.entries.clone();
                let base = if self.reorder_pins {
                    self.pinned_indices()
                } else {
                    self.all_indices.clone()
                };
                self.manage_results =
                    self.manage_cache.search(&entries, &base, &self.query);
                if reset {
                    self.manage_selected = 0;
                    self.manage_scroll = 0;
                }
                self.fix_manage_scroll();
            }
        }
        self.rebuild_hits();
    }

    fn rebuild_hits(&mut self) {
        self.hits.clear();
        if self.view == View::Main {
            self.hits.push((gear_rect(), HitAction::Gear));
            let end = (self.scroll + MAIN_ROWS).min(self.results.len());
            for pos in self.scroll..end {
                let vpos = pos - self.scroll;
                self.hits.push((main_row_rect(vpos), HitAction::MainRow(pos)));
            }
            if !self.results.is_empty() {
                for i in 0..SIDEBAR_LETTERS {
                    self.hits
                        .push((sidebar_letter_rect(i), HitAction::SidebarLetter(i)));
                }
            }
        } else {
            self.hits.push((gear_rect(), HitAction::Back));
            for (action, x, w, y) in TOOLBAR_ITEMS {
                self.hits
                    .push((toolbar_btn_rect(x, w, y), HitAction::Toolbar(action)));
            }
            let end = (self.manage_scroll + MANAGE_ROWS).min(self.manage_results.len());
            for pos in self.manage_scroll..end {
                let vpos = pos - self.manage_scroll;
                self.hits
                    .push((manage_row_rect(vpos), HitAction::ManageRow(pos)));
                if let Some(&eidx) = self.manage_results.get(pos) {
                    if let Some(entry) = self.entries.get(eidx as usize) {
                        for (action, rect) in
                            manage_row_buttons(vpos, entry.manual, self.reorder_pins)
                        {
                            self.hits
                                .push((rect, HitAction::RowButton(pos, action)));
                        }
                    }
                }
            }
        }
        self.hover = self.hit_at(self.mouse.0, self.mouse.1);
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<HitAction> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| *a)
    }

    fn lp_to_design(&self, lparam: LPARAM) -> (f32, f32) {
        let x = (lparam.0 & 0xFFFF) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        let s = if self.scale > 0.1 { self.scale } else { 1.0 };
        (x / s, y / s)
    }

    fn ensure_visible_icons(&mut self) {
        let mut cands: Vec<(u64, String)> = Vec::new();
        match self.view {
            View::Main => {
                let end = (self.scroll + MAIN_ROWS).min(self.results.len());
                for pos in self.scroll..end {
                    if let Some(&ei) = self.results.get(pos) {
                        if let Some(e) = self.entries.get(ei as usize) {
                            cands.push((e.id, e.icon_source.clone()));
                        }
                    }
                }
            }
            View::Manage => {
                let end = (self.manage_scroll + MANAGE_ROWS).min(self.manage_results.len());
                for pos in self.manage_scroll..end {
                    if let Some(&ei) = self.manage_results.get(pos) {
                        if let Some(e) = self.entries.get(ei as usize) {
                            cands.push((e.id, e.icon_source.clone()));
                        }
                    }
                }
            }
        }
        for (id, source) in cands {
            if self.icons.contains_key(&id)
                || self.pending_icons.contains(&id)
                || self.failed_icons.contains(&id)
            {
                continue;
            }
            if source.trim().is_empty() {
                self.failed_icons.insert(id);
                continue;
            }
            self.pending_icons.insert(id);
            let _ = self.icon_tx.send(IconRequest { id, source });
        }
    }

    fn enter_manage(&mut self) {
        if self.recording_hotkey {
            self.cancel_recording(false);
        }
        self.edit = None;
        self.composition.clear();
        self.query.clear();
        self.view = View::Manage;
        self.reorder_pins = false;
        self.manage_selected = 0;
        self.manage_scroll = 0;
        self.main_cache.invalidate();
        self.manage_cache.invalidate();
        self.refresh_lists(true);
        self.invalidate();
    }

    fn back_to_main(&mut self) {
        self.edit = None;
        self.composition.clear();
        self.query.clear();
        self.view = View::Main;
        self.reorder_pins = false;
        self.selected = 0;
        self.scroll = 0;
        self.main_cache.invalidate();
        self.refresh_lists(true);
        self.invalidate();
    }

    fn start_edit(&mut self, target: EditTarget, prompt: String, initial: String) {
        if self.recording_hotkey {
            self.cancel_recording(false);
        }
        self.edit = Some(EditState {
            target,
            prompt,
            buffer: initial,
            select_all: true,
        });
        self.composition.clear();
        self.caret_on = true;
        self.invalidate();
    }

    fn commit_edit(&mut self) {
        let Some(ed) = self.edit.take() else {
            return;
        };
        let val = ed.buffer.trim().to_string();
        match ed.target {
            EditTarget::AddUrl => {
                if let Some(url) = normalize_url_input(&val) {
                    let name = url_display_name(&url);
                    if self.config.manual.iter().any(|m| m.path == url) {
                        self.set_status("该网址已在列表中");
                    } else {
                        let id = new_manual_id(&url);
                        self.config.manual.push(ManualEntry {
                            id,
                            name: name.clone(),
                            alias: String::new(),
                            path: url,
                            kind: ManualKind::Url,
                        });
                        self.save_config();
                        self.trigger_rescan_update();
                        self.set_status(format!("已添加网址「{name}」，正在更新索引…"));
                    }
                    self.composition.clear();
                    self.query.clear();
                    self.manage_selected = 0;
                    self.manage_scroll = 0;
                    self.manage_cache.invalidate();
                    self.refresh_lists(true);
                } else {
                    self.set_status("网址格式无效，请输入如 https://example.com");
                    self.edit = Some(EditState {
                        target: EditTarget::AddUrl,
                        prompt: ed.prompt,
                        buffer: val,
                        select_all: true,
                    });
                }
            }
            EditTarget::Rename { manual_id } => {
                if val.is_empty() {
                    self.set_status("名称不能为空");
                    self.edit = Some(EditState {
                        target: EditTarget::Rename { manual_id },
                        prompt: ed.prompt,
                        buffer: ed.buffer,
                        select_all: true,
                    });
                } else if let Some(m) = self.config.manual.iter_mut().find(|m| m.id == manual_id) {
                    m.name = val;
                    self.save_config();
                    self.trigger_rescan_update();
                    self.set_status("名称已更新，正在更新索引…");
                }
            }
            EditTarget::Alias { entry_id } => {
                if val.is_empty() {
                    self.config.aliases.remove(&entry_id);
                    self.set_status("已清除搜索别名");
                } else {
                    self.config.aliases.insert(entry_id, val);
                    self.set_status("搜索别名已更新");
                }
                self.save_config();
                self.trigger_rescan_update();
                self.composition.clear();
            }
        }
        if self.edit.is_some() {
            self.caret_on = true;
        }
        self.invalidate();
    }

    fn cancel_edit(&mut self) {
        self.edit = None;
        self.composition.clear();
        self.invalidate();
    }

    fn start_recording(&mut self) {
        self.edit = None;
        self.composition.clear();
        self.rec_mods = 0;
        self.rec_mouse_btn = 0;
        self.rec_mouse_ms = None;
        self.recording_hotkey = true;
        self.caret_on = false;
        // 录制期间停用当前呼出方式，避免误触发
        platform::unregister_hotkey(self.hwnd);
        platform::set_mouse_trigger(None);
        self.set_status("按下组合键，或双击鼠标中键/侧键，Esc 取消");
        self.invalidate();
    }

    fn apply_trigger_registration(&mut self, trigger: TriggerConfig) {
        match trigger {
            TriggerConfig::Hotkey(h) => {
                platform::set_mouse_trigger(None);
                self.hotkey_ok = platform::register_hotkey(self.hwnd, h.mods, h.vk);
            }
            TriggerConfig::DoubleClick(b) => {
                platform::unregister_hotkey(self.hwnd);
                platform::set_mouse_trigger(Some(b));
                self.hotkey_ok = true;
            }
        }
    }

    fn cancel_recording(&mut self, show_status: bool) {
        if !self.recording_hotkey {
            return;
        }
        self.recording_hotkey = false;
        self.rec_mods = 0;
        self.rec_mouse_btn = 0;
        self.rec_mouse_ms = None;
        self.apply_trigger_registration(self.config.trigger);
        self.caret_on = true;
        if show_status {
            self.set_status("已取消修改呼出方式");
        }
        self.invalidate();
    }

    fn apply_new_hotkey(&mut self, mods: u32, vk: u32) {
        if platform::register_hotkey(self.hwnd, mods, vk) {
            platform::set_mouse_trigger(None);
            self.config.hotkey = HotkeyConfig { mods, vk };
            self.config.trigger = TriggerConfig::Hotkey(self.config.hotkey);
            self.save_config();
            self.recording_hotkey = false;
            self.rec_mods = 0;
            self.rec_mouse_btn = 0;
            self.rec_mouse_ms = None;
            self.hotkey_ok = true;
            self.caret_on = true;
            let label = hotkey_label(mods, vk);
            self.set_status(format!("呼出方式已更新为：{label}"));
        } else {
            self.recording_hotkey = false;
            self.rec_mods = 0;
            self.rec_mouse_btn = 0;
            self.rec_mouse_ms = None;
            self.caret_on = true;
            self.apply_trigger_registration(self.config.trigger);
            self.set_status("该组合键已被系统或其他程序占用，请换一个");
        }
        self.invalidate();
    }

    fn apply_new_mouse_trigger(&mut self, button: MouseButton) {
        if !self.mouse_hook_ok {
            self.set_status("鼠标呼出监听不可用，请改用组合键");
            self.invalidate();
            return;
        }
        platform::unregister_hotkey(self.hwnd);
        platform::set_mouse_trigger(Some(button));
        self.config.trigger = TriggerConfig::DoubleClick(button);
        self.save_config();
        self.recording_hotkey = false;
        self.rec_mods = 0;
        self.rec_mouse_btn = 0;
        self.rec_mouse_ms = None;
        self.hotkey_ok = true;
        self.caret_on = true;
        self.set_status(format!("呼出方式已更新为：双击{}", button.label()));
        self.invalidate();
    }

    fn record_mouse_click(&mut self, button: u8) {
        let interval = unsafe { GetDoubleClickTime().max(150) } as u64;
        let now = Instant::now();
        if self.rec_mouse_btn == button {
            if let Some(t) = self.rec_mouse_ms {
                if now.duration_since(t).as_millis() as u64 <= interval {
                    self.rec_mouse_btn = 0;
                    self.rec_mouse_ms = None;
                    if let Some(b) = MouseButton::from_code(button) {
                        self.apply_new_mouse_trigger(b);
                    }
                    return;
                }
            }
        }
        self.rec_mouse_btn = button;
        self.rec_mouse_ms = Some(now);
        let name = MouseButton::from_code(button)
            .map(|b| b.label())
            .unwrap_or("鼠标键");
        self.set_status(format!("再次双击{}确认（Esc 取消）", name));
        self.invalidate();
    }

    fn jump_to_letter(&mut self, idx: usize) {
        let Some(first) = self.results.iter().position(|&ei| {
            self.entries
                .get(ei as usize)
                .map(|e| entry_letter_index(e) == idx)
                .unwrap_or(false)
        }) else {
            return;
        };
        let max_scroll = self.results.len().saturating_sub(MAIN_ROWS);
        self.selected = first;
        self.scroll = first.min(max_scroll);
        self.rebuild_hits();
        self.invalidate();
    }

    fn toggle_autostart(&mut self) {
        let want = !self.config.autostart;
        if platform::set_autostart(want) {
            self.config.autostart = want;
            self.save_config();
            self.set_status(if want {
                "已开启开机启动"
            } else {
                "已关闭开机启动"
            });
        } else {
            self.set_status("修改开机启动失败（注册表写入被拒绝）");
        }
        self.invalidate();
    }

    fn toggle_include_uwp(&mut self) {
        self.config.include_uwp = !self.config.include_uwp;
        self.save_config();
        self.trigger_rescan_update();
        if self.config.include_uwp {
            if self.config.custom_mode {
                self.set_status("UWP 版已开启（自定义模式下暂不读取 UWP）");
            } else {
                self.set_status("已开启 UWP 版发现，正在更新索引…");
            }
        } else {
            self.set_status("已关闭 UWP 版发现，正在更新索引…");
        }
        self.invalidate();
    }

    fn toggle_custom_mode(&mut self) {
        self.config.custom_mode = !self.config.custom_mode;
        self.save_config();
        self.trigger_rescan_update();
        if self.config.custom_mode {
            if self.config.custom_paths.is_empty() {
                self.set_status("自定义模式已开启：请点击「路径」添加文件夹");
            } else {
                self.set_status("自定义模式已开启，仅扫描所选路径…");
            }
        } else {
            self.set_status("已切回正常模式，正在刷新索引…");
        }
        self.invalidate();
    }

    fn normalize_custom_path(p: &std::path::Path) -> String {
        let s = p.to_string_lossy().trim().to_string();
        let trimmed = s.trim_end_matches(|c| c == '\\' || c == '/');
        if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
            format!("{trimmed}\\")
        } else if trimmed.is_empty() {
            s
        } else {
            trimmed.to_string()
        }
    }

    fn add_custom_paths(&mut self, dirs: Vec<PathBuf>) {
        let mut added = 0usize;
        let mut newly: Vec<String> = Vec::new();
        for p in dirs {
            let s = Self::normalize_custom_path(&p);
            if s.is_empty() {
                continue;
            }
            if self
                .config
                .custom_paths
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&s))
            {
                continue;
            }
            if !p.exists() {
                continue;
            }
            self.config.custom_paths.push(s.clone());
            newly.push(s);
            added += 1;
        }
        if added > 0 {
            self.save_config();
            for p in newly {
                workers::spawn_watcher_for_path(&p, self.scan_tx.clone(), self.paths.clone());
            }
            self.trigger_rescan_update();
            if self.config.custom_mode {
                self.set_status(format!("已添加 {added} 个路径，正在扫描所选路径…"));
            } else {
                self.set_status(format!("已添加 {added} 个路径（开启自定义模式后生效）"));
            }
        } else {
            self.set_status("没有新增路径（可能已存在或已取消）");
        }
        self.invalidate();
    }

    fn remove_custom_path(&mut self, idx: usize) {
        if idx >= self.config.custom_paths.len() {
            return;
        }
        let removed = self.config.custom_paths.remove(idx);
        self.save_config();
        if self.config.custom_mode {
            self.trigger_rescan_update();
        }
        self.set_status(format!("已移除路径：{removed}"));
        self.invalidate();
    }

    fn add_manual_paths(&mut self, files: Vec<PathBuf>) {
        let mut added = 0;
        for p in files {
            let s = p.to_string_lossy().to_string();
            if self
                .config
                .manual
                .iter()
                .any(|m| m.path.eq_ignore_ascii_case(&s))
            {
                continue;
            }
            if !p.exists() {
                continue;
            }
            let stem = p
                .file_stem()
                .and_then(|x| x.to_str())
                .map(trim_shortcut_suffix)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| s.clone());
            let id = new_manual_id(&s);
            self.config.manual.push(ManualEntry {
                id,
                name: stem,
                alias: String::new(),
                path: s,
                kind: ManualKind::Path,
            });
            added += 1;
        }
        if added > 0 {
            self.save_config();
            self.trigger_rescan_update();
            self.set_status(format!("已添加 {added} 项，正在更新索引…"));
        } else {
            self.set_status("没有新增项目（可能已存在或已取消）");
        }
        self.invalidate();
    }

    fn toggle_hide_entry(&mut self, id: u64, name: &str) {
        if self.hidden.contains(&id) {
            self.hidden.remove(&id);
            self.config.hidden_ids.retain(|x| *x != id);
            self.set_status(format!("已恢复「{name}」"));
        } else {
            self.hidden.insert(id);
            self.config.hidden_ids.push(id);
            self.set_status(format!("已隐藏「{name}」，可在管理页恢复"));
        }
        self.save_config();
        self.rebuild_base();
        self.refresh_lists(false);
        self.invalidate();
    }

    fn manual_index_for_entry(&self, entry: &Entry) -> Option<usize> {
        if !entry.manual {
            return None;
        }
        self.config
            .manual
            .iter()
            .position(|m| stable_hash(&format!("manual:{}", m.id)) == entry.id)
    }

    fn toggle_pin(&mut self, entry: &Entry) {
        if let Some(pos) = self.config.pinned.iter().position(|x| *x == entry.id) {
            self.config.pinned.remove(pos);
            self.set_status(format!("已取消置顶「{}」", entry.name));
        } else {
            self.config.pinned.push(entry.id);
            self.set_status(format!(
                "已置顶「{}」，可在「置顶排序」中调整顺序",
                entry.name
            ));
        }
        self.save_config();
        self.rebuild_base();
        self.refresh_lists(false);
        self.invalidate();
    }

    fn move_pinned(&mut self, entry: &Entry, delta: i32) {
        let Some(pos) = self.config.pinned.iter().position(|x| *x == entry.id) else {
            return;
        };
        let target = pos as i32 + delta;
        if target < 0 || target as usize >= self.config.pinned.len() {
            self.set_status(if delta < 0 {
                "已经在最前面"
            } else {
                "已经在最后面"
            });
            self.invalidate();
            return;
        }
        let np = target as usize;
        self.config.pinned.swap(pos, np);
        self.save_config();
        self.rebuild_base();
        self.refresh_lists(false);
        if self.reorder_pins {
            if let Some(ei) = self.entries.iter().position(|e| e.id == entry.id) {
                if let Some(mp) = self
                    .manage_results
                    .iter()
                    .position(|&i| i as usize == ei)
                {
                    self.manage_selected = mp;
                    self.fix_manage_scroll();
                    self.rebuild_hits();
                }
            }
        }
        self.set_status(format!(
            "「{}」已{}（第 {} 位）",
            entry.name,
            if delta < 0 { "上移" } else { "下移" },
            np + 1
        ));
        self.invalidate();
    }

    fn toggle_recent_top(&mut self) {
        self.config.recent_top_enabled = !self.config.recent_top_enabled;
        self.save_config();
        self.rebuild_base();
        self.refresh_lists(false);
        self.set_status(if self.config.recent_top_enabled {
            "最近打开置顶：开（最多 3 个）"
        } else {
            "最近打开置顶：关"
        });
        self.invalidate();
    }

    fn toggle_sort_mode(&mut self) {
        self.config.sort_mode = match self.config.sort_mode {
            SortMode::Pinyin => SortMode::Frequency,
            SortMode::Frequency => SortMode::Pinyin,
        };
        self.save_config();
        self.rebuild_base();
        self.refresh_lists(false);
        self.set_status(match self.config.sort_mode {
            SortMode::Pinyin => "排序方式：拼音",
            SortMode::Frequency => "排序方式：使用频率（置顶与最近仍在最上方）",
        });
        self.invalidate();
    }

    fn toggle_reorder_pins(&mut self) {
        if self.reorder_pins {
            self.exit_reorder();
            self.set_status("已完成置顶排序");
            self.invalidate();
            return;
        }
        if self.pinned_indices().is_empty() {
            self.set_status("还没有置顶项目：先在列表行点击「置顶」");
            self.invalidate();
            return;
        }
        self.reorder_pins = true;
        self.edit = None;
        self.composition.clear();
        self.query.clear();
        self.manage_selected = 0;
        self.manage_scroll = 0;
        self.manage_cache.invalidate();
        self.refresh_lists(true);
        self.set_status("置顶排序：用「上移/下移」调整顺序，Esc 返回");
        self.invalidate();
    }

    fn handle_row_action(&mut self, pos: usize, action: RowAction) {
        let Some(&ei) = self.manage_results.get(pos) else {
            return;
        };
        let Some(entry) = self.entries.get(ei as usize).cloned() else {
            return;
        };
        match action {
            RowAction::Pin => self.toggle_pin(&entry),
            RowAction::MoveUp => self.move_pinned(&entry, -1),
            RowAction::MoveDown => self.move_pinned(&entry, 1),
            RowAction::Alias => {
                let cur = self
                    .config
                    .aliases
                    .get(&entry.id)
                    .cloned()
                    .unwrap_or_default();
                self.start_edit(
                    EditTarget::Alias { entry_id: entry.id },
                    "搜索别名（留空清除）".to_string(),
                    cur,
                );
            }
            RowAction::ToggleHide => self.toggle_hide_entry(entry.id, &entry.name),
            RowAction::Rename => {
                if let Some(idx) = self.manual_index_for_entry(&entry) {
                    let cur = self.config.manual[idx].name.clone();
                    let manual_id = self.config.manual[idx].id;
                    self.start_edit(
                        EditTarget::Rename { manual_id },
                        "新的显示名称（Enter 保存）".to_string(),
                        cur,
                    );
                }
            }
            RowAction::Delete => {
                if let Some(idx) = self.manual_index_for_entry(&entry) {
                    let removed = self.config.manual.remove(idx);
                    self.save_config();
                    self.trigger_rescan_update();
                    self.set_status(format!("已删除「{}」，正在更新索引…", removed.name));
                    self.invalidate();
                }
            }
        }
    }

    fn current_mods() -> u32 {
        unsafe {
            let down = |vk: i32| GetKeyState(vk) < 0;
            let mut m = 0u32;
            if down(MOD_CTRL_VK) {
                m |= MOD_CONTROL;
            }
            if down(MOD_ALT_VK) {
                m |= MOD_ALT;
            }
            if down(MOD_SHIFT_VK) {
                m |= MOD_SHIFT;
            }
            if down(VK_LWIN as i32) || down(VK_RWIN as i32) {
                m |= MOD_WIN;
            }
            m
        }
    }

    fn ctrl_down() -> bool {
        unsafe { (GetKeyState(MOD_CTRL_VK) as u16 & 0x8000) != 0 }
    }

    fn alt_down() -> bool {
        unsafe { (GetKeyState(MOD_ALT_VK) as u16 & 0x8000) != 0 }
    }

    fn move_selection(&mut self, delta: i32) {
        match self.view {
            View::Main => {
                let total = self.results.len();
                if total == 0 {
                    return;
                }
                let cur = self.selected as i32;
                let next = (cur + delta).clamp(0, total as i32 - 1) as usize;
                self.selected = next;
                self.fix_scroll(MAIN_ROWS, total);
            }
            View::Manage => {
                let total = self.manage_results.len();
                if total == 0 {
                    return;
                }
                let cur = self.manage_selected as i32;
                let next = (cur + delta).clamp(0, total as i32 - 1) as usize;
                self.manage_selected = next;
                if self.manage_selected < self.manage_scroll {
                    self.manage_scroll = self.manage_selected;
                }
                if self.manage_selected >= self.manage_scroll + MANAGE_ROWS {
                    self.manage_scroll = self.manage_selected + 1 - MANAGE_ROWS;
                }
            }
        }
        self.rebuild_hits();
        self.invalidate();
    }

    fn scroll_by(&mut self, delta: i32) {
        match self.view {
            View::Main => {
                let total = self.results.len();
                let max_scroll = total.saturating_sub(MAIN_ROWS) as i32;
                let ns = (self.scroll as i32 + delta).clamp(0, max_scroll.max(0)) as usize;
                self.scroll = ns;
                self.selected = self
                    .selected
                    .clamp(self.scroll, (self.scroll + MAIN_ROWS - 1).min(total.saturating_sub(1)));
            }
            View::Manage => {
                let total = self.manage_results.len();
                let max_scroll = total.saturating_sub(MANAGE_ROWS) as i32;
                let ns = (self.manage_scroll as i32 + delta).clamp(0, max_scroll.max(0)) as usize;
                self.manage_scroll = ns;
                self.manage_selected = self.manage_selected.clamp(
                    self.manage_scroll,
                    (self.manage_scroll + MANAGE_ROWS - 1).min(total.saturating_sub(1)),
                );
            }
        }
        self.rebuild_hits();
        self.invalidate();
    }

    fn pop_text_char(s: &mut String) {
        s.pop();
    }

    fn append_active_text(&mut self, ch: char) {
        if self.recording_hotkey {
            return;
        }
        if let Some(ed) = self.edit.as_mut() {
            if ed.select_all {
                ed.buffer.clear();
                ed.select_all = false;
            }
            if ed.buffer.chars().count() < 300 {
                ed.buffer.push(ch);
            }
            self.invalidate();
            return;
        }
        if self.query.chars().count() < 80 {
            self.query.push(ch);
        }
        self.selected = 0;
        self.scroll = 0;
        self.refresh_lists(true);
        self.invalidate();
    }

    fn backspace_active(&mut self) {
        if self.recording_hotkey {
            return;
        }
        if let Some(ed) = self.edit.as_mut() {
            if ed.select_all {
                ed.buffer.clear();
                ed.select_all = false;
            } else {
                Self::pop_text_char(&mut ed.buffer);
            }
            self.invalidate();
            return;
        }
        if !self.query.is_empty() {
            Self::pop_text_char(&mut self.query);
            self.selected = 0;
            self.scroll = 0;
            self.refresh_lists(true);
            self.invalidate();
        }
    }

    fn clear_query(&mut self) {
        if !self.query.is_empty() {
            self.query.clear();
            self.selected = 0;
            self.scroll = 0;
            if self.view == View::Manage {
                self.manage_selected = 0;
                self.manage_scroll = 0;
            }
            self.refresh_lists(true);
            self.invalidate();
        }
    }

    fn handle_escape(&mut self) -> Deferred {
        if self.edit.is_some() {
            self.cancel_edit();
            return Deferred::None;
        }
        if self.recording_hotkey {
            self.cancel_recording(true);
            return Deferred::None;
        }
        if !self.composition.is_empty() {
            self.composition.clear();
            self.invalidate();
            return Deferred::None;
        }
        if !self.query.is_empty() {
            self.clear_query();
            return Deferred::None;
        }
        if self.view == View::Manage {
            if self.reorder_pins {
                self.exit_reorder();
                self.set_status("已退出置顶排序");
                self.invalidate();
            } else {
                self.back_to_main();
            }
            return Deferred::None;
        }
        Deferred::Hide
    }

    fn handle_ime_string(&mut self, himc: HIMC, flag: IME_COMPOSITION_STRING) -> Option<String> {
        unsafe {
            let len = ImmGetCompositionStringW(himc, flag, None, 0);
            if len <= 0 {
                return Some(String::new());
            }
            let bytes = len as usize;
            let mut buf = vec![0u16; (bytes + 1) / 2 + 1];
            let got = ImmGetCompositionStringW(
                himc,
                flag,
                Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
                bytes as u32,
            );
            if got < 0 {
                return None;
            }
            let units = (got as usize) / 2;
            let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
            Some(String::from_utf16_lossy(&buf[..end]))
        }
    }

    fn on_paint(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let _hdc = BeginPaint(self.hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let px_w = (rc.right - rc.left).max(1) as u32;
            let px_h = (rc.bottom - rc.top).max(1) as u32;

            if let Some(t) = self.status_until {
                if Instant::now() >= t {
                    self.status.clear();
                    self.status_until = None;
                }
            }
            self.ensure_visible_icons();

            let mut recreate = false;
            if let Some(mut r) = self.renderer.take() {
                if r.ensure_target(self.hwnd, px_w, px_h, self.scale) {
                    let status = self.active_status().to_string();
                    let data = PaintData {
                        view: self.view,
                        query: &self.query,
                        composition: &self.composition,
                        edit_prompt: self.edit.as_ref().map(|e| e.prompt.as_str()),
                        edit_buffer: self.edit.as_ref().map(|e| e.buffer.as_str()),
                        recording_hotkey: self.recording_hotkey,
                        rec_mods: self.rec_mods,
                        entries: &self.entries,
                        results: &self.results,
                        selected: self.selected,
                        scroll: self.scroll,
                        manage_results: &self.manage_results,
                        manage_selected: self.manage_selected,
                        manage_scroll: self.manage_scroll,
                        hidden: &self.hidden,
                        hover: self.hover,
                        caret_on: self.caret_on,
                        status: &status,
                        visible_total: self.visible_all.len(),
                        scanning: self.scanning,
                        snapshot_ready: self.snapshot_ready,
                        config: &self.config,
                        icons: &self.icons,
                        theme: self.theme,
                        sidebar_drag: self.sidebar_drag,
                        sidebar_hover: self.sidebar_hover,
                        reorder_pins: self.reorder_pins,
                    };
                    match r.paint(&data) {
                        PaintResult::Ok => {}
                        PaintResult::Recreate => {
                            recreate = true;
                        }
                    }
                }
                self.renderer = Some(r);
            }
            let _ = EndPaint(self.hwnd, &ps);
            if recreate {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn drain_worker_events(&mut self) {
        let events: Vec<WorkerEvent> = {
            let mut q = match self.events.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            std::mem::take(&mut *q)
        };
        if events.is_empty() {
            return;
        }
        let mut dirty = false;
        for ev in events {
            match ev {
                WorkerEvent::Snapshot {
                    entries,
                    auto_count,
                    ms,
                    errors,
                } => {
                    for e in &errors {
                        crate::model::log_line(&self.paths, &format!("scan: {e}"));
                    }
                    self.entries = entries;
                    self.auto_count = auto_count;
                    self.last_scan_ms = ms;
                    self.snapshot_ready = true;
                    self.scanning = false;
                    self.rebuild_base();
                    self.refresh_lists(false);
                    dirty = true;
                }
                WorkerEvent::Icon { id, image } => {
                    self.pending_icons.remove(&id);
                    match image {
                        Some(img) => {
                            if self.icons.len() > 600 {
                                self.icons.clear();
                            }
                            self.icons.insert(id, Arc::new(img));
                            dirty = true;
                        }
                        None => {
                            self.failed_icons.insert(id);
                        }
                    }
                }
                WorkerEvent::LaunchFailed { name, msg } => {
                    let text = format!("启动失败：{name} — {msg}");
                    self.set_status(text.clone());
                    platform::show_balloon(self.hwnd, "启动失败", &text, true);
                    dirty = true;
                }
            }
        }
        if dirty {
            self.caret_on = true;
            self.invalidate();
        }
    }

    fn on_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> (LRESULT, Deferred) {
        let mut dirty = false;
        let mut deferred = Deferred::None;
        let mut result = LRESULT(0);

        match msg {
            WM_ERASEBKGND => {
                result = LRESULT(1);
            }
            WM_PAINT => {
                self.on_paint();
            }
            WM_SIZE | WM_MOVE | WM_SHOWWINDOW | WM_DISPLAYCHANGE => {}
            WM_TIMER => {
                if wparam.0 == TIMER_CARET {
                    if self.visible {
                        self.caret_on = !self.caret_on;
                        if let Some(t) = self.status_until {
                            if Instant::now() >= t {
                                self.status.clear();
                                self.status_until = None;
                            }
                        }
                        dirty = true;
                    }
                } else if wparam.0 == TIMER_REFRESH {
                    let _ = self.scan_tx.send(ScanCmd::Refresh);
                }
            }
            WM_MOUSEMOVE => {
                let (x, y) = self.lp_to_design(lparam);
                self.mouse = (x, y);
                if self.sidebar_drag {
                    let idx = sidebar_letter_at(y);
                    if self.sidebar_hover != Some(idx) {
                        self.sidebar_hover = Some(idx);
                        self.jump_to_letter(idx);
                    }
                    self.hover = Some(HitAction::SidebarLetter(idx));
                    dirty = true;
                } else {
                    let new_hover = self.hit_at(x, y);
                    if let Some(HitAction::MainRow(pos)) = new_hover {
                        if self.view == View::Main && self.selected != pos {
                            self.selected = pos;
                            dirty = true;
                        }
                    }
                    if self.hover != new_hover {
                        self.hover = new_hover;
                        dirty = true;
                    }
                }
            }
            WM_MOUSELEAVE => {
                if self.hover.is_some() {
                    self.hover = None;
                    dirty = true;
                }
                self.mouse = (-1.0, -1.0);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = self.lp_to_design(lparam);
                self.mouse = (x, y);
                if self.view == View::Main
                    && pinyin_sidebar_rect().contains(x, y)
                    && !self.results.is_empty()
                {
                    let idx = sidebar_letter_at(y);
                    self.sidebar_drag = true;
                    self.sidebar_hover = Some(idx);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.jump_to_letter(idx);
                    self.hover = Some(HitAction::SidebarLetter(idx));
                    self.invalidate();
                    return (LRESULT(0), Deferred::None);
                }
                let hit = self.hit_at(x, y);
                self.hover = hit;
                match hit {
                    Some(HitAction::Gear) => {
                        self.enter_manage();
                    }
                    Some(HitAction::Back) => {
                        if self.edit.is_some() {
                            self.cancel_edit();
                        } else if self.recording_hotkey {
                            self.cancel_recording(true);
                            self.back_to_main();
                        } else if !self.query.is_empty() {
                            self.clear_query();
                        } else if self.reorder_pins {
                            self.exit_reorder();
                            self.set_status("已退出置顶排序");
                        } else {
                            self.back_to_main();
                        }
                    }
                    Some(HitAction::MainRow(pos)) => {
                        if pos < self.results.len() {
                            self.selected = pos;
                            let ei = self.results[pos] as usize;
                            deferred = Deferred::LaunchAndHide(ei);
                        }
                    }
                    Some(HitAction::SidebarLetter(_)) => {}
                    Some(HitAction::ManageRow(pos)) => {
                        self.manage_selected = pos;
                        dirty = true;
                    }
                    Some(HitAction::RowButton(pos, action)) => {
                        self.manage_selected = pos;
                        self.handle_row_action(pos, action);
                        dirty = true;
                    }
                    Some(HitAction::Toolbar(action)) => {
                        if self.recording_hotkey && action != ToolbarAction::Hotkey {
                            self.cancel_recording(false);
                        }
                        match action {
                            ToolbarAction::AddProgram => deferred = Deferred::PickFiles,
                            ToolbarAction::AddUrl => {
                                self.start_edit(
                    EditTarget::AddUrl,
                    "输入网址（Enter 保存）".to_string(),
                    String::new(),
                );
                            }
                            ToolbarAction::Hotkey => {
                                if self.recording_hotkey {
                                    self.cancel_recording(true);
                                } else {
                                    self.start_recording();
                                }
                            }
                            ToolbarAction::Autostart => self.toggle_autostart(),
                            ToolbarAction::Refresh => self.trigger_refresh(),
                            ToolbarAction::IncludeUwp => self.toggle_include_uwp(),
                            ToolbarAction::CustomMode => self.toggle_custom_mode(),
                            ToolbarAction::CustomPaths => deferred = Deferred::PathsMenu,
                            ToolbarAction::RecentTop => self.toggle_recent_top(),
                            ToolbarAction::SortMode => self.toggle_sort_mode(),
                            ToolbarAction::PinReorder => self.toggle_reorder_pins(),
                        }
                    }
                    None => {
                        dirty = true;
                    }
                }
            }
            WM_LBUTTONUP => {
                if self.sidebar_drag {
                    self.sidebar_drag = false;
                    self.sidebar_hover = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.hover = self.hit_at(self.mouse.0, self.mouse.1);
                    dirty = true;
                }
            }
            WM_CAPTURECHANGED => {
                if self.sidebar_drag {
                    self.sidebar_drag = false;
                    self.sidebar_hover = None;
                    dirty = true;
                }
            }
            WM_MBUTTONDOWN => {
                if self.recording_hotkey {
                    self.record_mouse_click(MouseButton::Middle.code());
                    result = LRESULT(0);
                }
            }
            WM_RBUTTONDOWN => {
                if self.recording_hotkey {
                    self.record_mouse_click(MouseButton::Right.code());
                    result = LRESULT(0);
                }
            }
            WM_XBUTTONDOWN => {
                if self.recording_hotkey {
                    let xb = ((wparam.0 >> 16) & 0xFFFF) as u32;
                    let code = if xb == 1 {
                        MouseButton::Back.code()
                    } else if xb == 2 {
                        MouseButton::Forward.code()
                    } else {
                        0
                    };
                    if code != 0 {
                        self.record_mouse_click(code);
                    }
                    result = LRESULT(0);
                }
            }
            WM_RBUTTONUP => {}
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                if delta != 0 {
                    let steps = if delta.abs() >= 120 {
                        delta / 120
                    } else if delta > 0 {
                        1
                    } else {
                        -1
                    };
                    self.scroll_by(-steps);
                }
            }
            WM_KEYDOWN => {
                let vk = (wparam.0 & 0xFFFF) as u32;
                if self.recording_hotkey {
                    if vk == VK_ESCAPE {
                        self.cancel_recording(true);
                    } else if is_modifier_vk(vk) {
                        self.rec_mods = Self::current_mods();
                        dirty = true;
                    } else if vk <= 6 {
                        // 鼠标按键等，忽略
                    } else {
                        let mods = Self::current_mods();
                        let is_fn = (0x70..=VK_F24).contains(&vk);
                        if mods == 0 && !is_fn {
                            self.set_status("热键需要包含 Ctrl / Alt / Shift / Win 修饰键");
                            dirty = true;
                        } else {
                            self.apply_new_hotkey(mods, vk);
                        }
                    }
                    result = LRESULT(0);
                    if dirty {
                        self.invalidate();
                    }
                    return (result, deferred);
                }

                let ctrl = Self::ctrl_down();
                let alt = Self::alt_down();
                match vk {
                    VK_ESCAPE => {
                        deferred = self.handle_escape();
                    }
                    VK_RETURN => {
                        if self.edit.is_some() {
                            self.commit_edit();
                        } else if self.view == View::Main {
                            if let Some(&ei) = self.results.get(self.selected) {
                                deferred = Deferred::LaunchAndHide(ei as usize);
                            }
                        } else if self.view == View::Manage {
                            if !self.reorder_pins {
                                if let Some(&ei) = self.manage_results.get(self.manage_selected) {
                                    if let Some(e) = self.entries.get(ei as usize).cloned() {
                                        self.toggle_hide_entry(e.id, &e.name);
                                        dirty = true;
                                    }
                                }
                            }
                        }
                    }
                    VK_UP => {
                        if self.edit.is_none() && self.composition.is_empty() {
                            self.move_selection(-1);
                        }
                    }
                    VK_DOWN => {
                        if self.edit.is_none() && self.composition.is_empty() {
                            self.move_selection(1);
                        }
                    }
                    VK_PRIOR => {
                        if self.edit.is_none() {
                            self.move_selection(-(MAIN_ROWS as i32));
                        }
                    }
                    VK_NEXT => {
                        if self.edit.is_none() {
                            self.move_selection(MAIN_ROWS as i32);
                        }
                    }
                    VK_HOME | VK_END if self.edit.is_none() && !self.query.is_empty() => {
                        // 文本输入模式下 Home/End 不做光标移动（当前为追加输入）
                    }
                    VK_HOME | VK_END if self.edit.is_none() => {
                        let delta = if vk == VK_HOME {
                            -(self.selected as i32)
                        } else {
                            match self.view {
                                View::Main => self.results.len() as i32 - 1 - self.selected as i32,
                                View::Manage => {
                                    self.manage_results.len() as i32 - 1 - self.manage_selected as i32
                                }
                            }
                        };
                        self.move_selection(delta);
                    }
                    VK_BACK => {
                        if self.composition.is_empty() {
                            self.backspace_active();
                        }
                    }
                    VK_DELETE => {
                        if self.view == View::Manage && self.edit.is_none() && !self.reorder_pins {
                            if let Some(&ei) = self.manage_results.get(self.manage_selected) {
                                if let Some(e) = self.entries.get(ei as usize).cloned() {
                                    if e.manual {
                                        if let Some(idx) = self.manual_index_for_entry(&e) {
                                            let removed = self.config.manual.remove(idx);
                                            self.save_config();
                                            self.trigger_rescan_update();
                                            self.set_status(format!(
                                                "已删除「{}」，正在更新索引…",
                                                removed.name
                                            ));
                                            dirty = true;
                                        }
                                    } else {
                                        self.set_status("自动发现的项目请使用「隐藏」按钮");
                                        dirty = true;
                                    }
                                }
                            }
                        }
                    }
                    VK_TAB => {
                        if self.view == View::Main && self.edit.is_none() {
                            self.move_selection(1);
                        }
                    }
                    VK_F5 => {
                        self.trigger_refresh();
                    }
                    VK_OEM_COMMA if ctrl => {
                        if self.view == View::Main {
                            self.enter_manage();
                        } else {
                            self.back_to_main();
                        }
                    }
                    VK_OEM_PLUS if ctrl => {
                        // Ctrl+= 留给系统/输入法
                    }
                    VK_OEM_MINUS if ctrl => {}
                    VK_1..=VK_9 if self.view == View::Main && !ctrl && !alt => {
                        if self.edit.is_none() {
                            // 数字键作为快速启动；吞掉随后产生的 WM_CHAR
                            self.suppress_digit_chars = self.suppress_digit_chars.saturating_add(1);
                            let idx = (vk - VK_0 - 1) as usize;
                            if let Some(&ei) = self.results.get(idx) {
                                self.selected = idx;
                                deferred = Deferred::LaunchAndHide(ei as usize);
                            }
                        }
                    }
                    VK_NUMPAD0..=VK_NUMPAD9 if self.view == View::Main && !ctrl && !alt => {
                        if self.edit.is_none() {
                            self.suppress_digit_chars = self.suppress_digit_chars.saturating_add(1);
                            if vk > VK_NUMPAD0 {
                                let idx = (vk - VK_NUMPAD0 - 1) as usize;
                                if let Some(&ei) = self.results.get(idx) {
                                    self.selected = idx;
                                    deferred = Deferred::LaunchAndHide(ei as usize);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                result = LRESULT(0);
            }
            WM_CHAR => {
                let code = wparam.0 as u32;
                if code < 0x20 || code == 0x7F {
                    return (LRESULT(0), Deferred::None);
                }
                if self.recording_hotkey || !self.visible {
                    return (LRESULT(0), Deferred::None);
                }
                let ch = char::from_u32(code).unwrap_or('\0');
                if ch == '\0' {
                    return (LRESULT(0), Deferred::None);
                }
                if '1' <= ch && ch <= '9' && self.suppress_digit_chars > 0 {
                    self.suppress_digit_chars -= 1;
                    return (LRESULT(0), Deferred::None);
                }
                if Self::ctrl_down() || Self::alt_down() {
                    return (LRESULT(0), Deferred::None);
                }
                self.append_active_text(ch);
                result = LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION => {
                unsafe {
                    let himc = ImmGetContext(hwnd);
                    if !himc.is_invalid() {
                        let s = if self.scale > 0.1 { self.scale } else { 1.0 };
                        let mut form = COMPOSITIONFORM {
                            dwStyle: CFS_POINT,
                            ptCurrentPos: windows::Win32::Foundation::POINT {
                                x: (64.0 * s) as i32,
                                y: (60.0 * s) as i32,
                            },
                            rcArea: RECT::default(),
                        };
                        let _ = ImmSetCompositionWindow(himc, &mut form);
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                }
                self.composition.clear();
                result = LRESULT(0);
                dirty = true;
            }
            WM_IME_COMPOSITION => {
                let flags = lparam.0 as u32;
                let gcs_result = GCS_RESULTSTR.0;
                let gcs_comp = GCS_COMPSTR.0;
                unsafe {
                    let himc = ImmGetContext(hwnd);
                    if flags & gcs_result != 0 {
                        if let Some(s) = self.handle_ime_string(himc, GCS_RESULTSTR) {
                            self.composition.clear();
                            for ch in s.chars() {
                                if ch >= ' ' {
                                    self.append_active_text(ch);
                                }
                            }
                        }
                        dirty = true;
                    } else if flags & gcs_comp != 0 {
                        if let Some(s) = self.handle_ime_string(himc, GCS_COMPSTR) {
                            self.composition = s;
                            dirty = true;
                        }
                    }
                    if !himc.is_invalid() {
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                }
                result = LRESULT(0);
            }
            WM_IME_ENDCOMPOSITION => {
                if !self.composition.is_empty() {
                    self.composition.clear();
                }
                result = LRESULT(0);
                dirty = true;
            }
            WM_SETCURSOR => {
                let ht = (lparam.0 & 0xFFFF) as u32;
                if ht == 1 && self.visible {
                    if self.hover.is_some() {
                        unsafe {
                            if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                                SetCursor(cur);
                            }
                        }
                        return (LRESULT(1), Deferred::None);
                    }
                }
                result = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            WM_ACTIVATE => {
                let low = (wparam.0 & 0xFFFF) as u32;
                if low == 0 && self.visible && !self.suppress_deactivate {
                    deferred = Deferred::Hide;
                }
            }
            WM_HOTKEY => {
                if (wparam.0 & 0xFFFF) as i32 == platform::HOTKEY_ID {
                    if !self.recording_hotkey {
                        deferred = if self.visible {
                            Deferred::Hide
                        } else {
                            Deferred::Show
                        };
                    }
                }
            }
            platform::WM_APP_MOUSE_TRIGGER => {
                if !self.recording_hotkey && platform::is_desktop_foreground() {
                    deferred = if self.visible {
                        Deferred::Hide
                    } else {
                        Deferred::Show
                    };
                }
            }
            platform::WM_APP_SHOW => {
                if !self.visible {
                    deferred = Deferred::Show;
                } else {
                    unsafe {
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
            }
            platform::WM_APP_TRAY => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_RBUTTONUP || ev == 0x007B {
                    deferred = Deferred::TrayMenu;
                } else if ev == 0x0202 || ev == 0x0203 {
                    deferred = Deferred::Show;
                }
            }
            platform::WM_APP_WORKER => {
                self.drain_worker_events();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.theme = Theme::system();
                dirty = true;
            }
            WM_POWERBROADCAST => {
                let ev = wparam.0 as u32;
                if ev == 0x0012 || ev == 0x0007 {
                    let _ = self.scan_tx.send(ScanCmd::Refresh);
                }
                result = LRESULT(1);
            }
            WM_KILLFOCUS => {}
            WM_CLOSE => {
                if self.exiting {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                } else {
                    deferred = Deferred::Hide;
                }
            }
            WM_DESTROY => {
                unsafe {
                    KillTimer(hwnd, TIMER_CARET);
                    KillTimer(hwnd, TIMER_REFRESH);
                    platform::remove_tray_icon(hwnd);
                    platform::uninstall_mouse_hook();
                    PostQuitMessage(0);
                }
            }
            _ => {
                result = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        if dirty {
            self.invalidate();
        }
        (result, deferred)
    }
}

fn new_manual_id(key: &str) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    stable_hash(&format!("manual:{key}:{nanos}"))
}

// 导出供 main 使用
pub fn install(app: Box<App>) {
    APP.with(|cell| {
        *cell.borrow_mut() = Some(app);
    });
}