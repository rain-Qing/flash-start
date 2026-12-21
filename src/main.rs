#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod discovery;
mod icon;
mod layout;
mod model;
mod pinyin_index;
mod platform;
mod render;
mod storage;
mod workers;

use model::{log_line, AppPaths, TriggerConfig};
use std::sync::{Arc, Mutex};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, SetTimer, TranslateMessage, MSG,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg_show = args.iter().any(|a| a == "--show");

    platform::set_dpi_awareness();

    match platform::acquire_single_instance() {
        platform::InstanceCheck::First(_guard) => {}
        platform::InstanceCheck::AlreadyRunning => {
            platform::signal_existing_instance(arg_show);
            return;
        }
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let paths = AppPaths::discover();
    paths.ensure_dirs();
    let (config, first_run) = storage::load_config(&paths);
    if first_run {
        let _ = storage::save_config(&paths, &config);
    }
    if config.autostart {
        // 每次启动同步开机启动项，保证 exe 路径变化后仍然有效
        let _ = platform::set_autostart(true);
    }
    log_line(&paths, "启动 FlashStart");

    let renderer = match render::Renderer::new() {
        Ok(r) => Some(r),
        Err(e) => {
            log_line(&paths, &format!("渲染器初始化失败: {e}"));
            platform::message_box(
                windows::Win32::Foundation::HWND::default(),
                &format!("无法初始化图形渲染组件，FlashStart 无法显示界面。\n\n{e}"),
                "FlashStart",
                true,
            );
            return;
        }
    };

    let icon = platform::create_app_icon();
    let hinst = windows::Win32::Foundation::HINSTANCE(platform::module_handle().0);
    let cursor = platform::load_cursor();
    unsafe {
        if !platform::register_window_class(hinst, icon, cursor, app::window_proc()) {
            log_line(&paths, "RegisterClassExW 失败（可能已注册或系统拒绝）");
        }
    }
    let hwnd = match platform::create_main_window(hinst, layout::W as i32, layout::H as i32) {
        Ok(h) => h,
        Err(e) => {
            log_line(&paths, &e);
            platform::message_box(
                windows::Win32::Foundation::HWND::default(),
                &format!("创建主窗口失败：{e}"),
                "FlashStart",
                true,
            );
            return;
        }
    };

    let initial = storage::load_snapshot(&paths);
    let (initial_entries, snapshot_ready, auto_count) = match initial {
        Some(s) => (s.entries, true, s.auto_count),
        None => (Vec::new(), false, 0),
    };
    if !snapshot_ready {
        log_line(&paths, "未找到索引快照，等待首次扫描");
    }

    let events: Arc<Mutex<Vec<workers::WorkerEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = workers::EventSink::new(hwnd, events.clone());
    let scan_options = discovery::DiscoverOptions {
        include_uwp: config.include_uwp,
        custom_mode: config.custom_mode,
        custom_paths: config.custom_paths.clone(),
    };
    let scan_tx = workers::spawn_scanner(
        sink.clone(),
        paths.clone(),
        config.manual.clone(),
        config.aliases.clone(),
        scan_options,
    );
    workers::spawn_watchers(scan_tx.clone(), paths.clone(), &config.custom_paths);
    let icon_tx = workers::spawn_icon_worker(sink.clone(), paths.clone());

    let tray_ok = platform::add_tray_icon(hwnd, icon);
    let mouse_hook_ok = platform::install_mouse_hook(hwnd);
    let hotkey_ok = match config.trigger {
        TriggerConfig::Hotkey(h) => platform::register_hotkey(hwnd, h.mods, h.vk),
        TriggerConfig::Click(btn) => {
            platform::set_mouse_trigger(Some(btn), false);
            true
        }
        TriggerConfig::DoubleClick(btn) => {
            platform::set_mouse_trigger(Some(btn), true);
            true
        }
    };
    if !mouse_hook_ok {
        log_line(&paths, "全局鼠标钩子安装失败");
    }
    if !hotkey_ok {
        log_line(&paths, "全局热键注册失败（可能被其他程序占用）");
    }

    let trigger_is_hotkey = matches!(config.trigger, TriggerConfig::Hotkey(_));
    let show_initial = arg_show || first_run;
    let mut app = app::App::new(
        hwnd,
        paths.clone(),
        config,
        renderer,
        initial_entries,
        snapshot_ready,
        auto_count,
        scan_tx,
        icon_tx,
        events,
        sink,
        hotkey_ok,
        mouse_hook_ok,
    );

    if show_initial {
        app.prepare_show(false);
        let info = platform::show_main_window(hwnd, layout::W, layout::H);
        app.finish_show(info);
    }

    app::install(app);
    unsafe {
        SetTimer(hwnd, app::TIMER_REFRESH, 600_000, None);
    }

    if trigger_is_hotkey && !hotkey_ok {
        platform::show_balloon(
            hwnd,
            "FlashStart",
            "全局热键注册失败，可能已被其他程序占用。请点击托盘图标进入「管理与设置」修改呼出方式。",
            true,
        );
    }
    if !trigger_is_hotkey && !mouse_hook_ok {
        platform::show_balloon(
            hwnd,
            "FlashStart",
            "鼠标呼出监听初始化失败，请在「管理与设置」中改用键盘组合键。",
            true,
        );
    }
    if !tray_ok {
        log_line(&paths, "托盘图标添加失败");
    }

    unsafe {
        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    log_line(&paths, "退出 FlashStart");
}