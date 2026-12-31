#![windows_subsystem = "windows"]

mod config;
mod perf;
mod shortcut;
mod win_identity;

use config::{
    extract_host, load_registry, normalize_url, now_unix, pretty_name_from_host, profile_dir_for,
    root_domain, save_registry, slugify, AppEntry,
};
use serde::Deserialize;
use shortcut::{
    desktop_shortcut_path, fetch_site_metadata, open_external_url,
    remove_shortcuts, start_menu_shortcut_path,
};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, WindowBuilder};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE,
    WM_SETICON,
};
use wry::{WebContext, WebViewBuilder};

const MANAGER_HTML: &str = include_str!("manager.html");
const ADBLOCK_JS: &str = include_str!("adblock.js");
const LITEAPP_ICO: &[u8] = include_bytes!("../assets/liteapp.ico");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MANAGER_TITLE: &str = "LiteApp — Lightweight Web App Builder";

enum UserEvent {
    EvalJs(String),
    Navigate(String),
    ToggleFullscreen,
    OpenExternal(String),
    OpenManager,
}

#[derive(Debug, Deserialize)]
struct IpcMsg {
    cmd: String,
    url: Option<String>,
    name: Option<String>,
    slug: Option<String>,
    field: Option<String>,
    eco_gpu: Option<bool>,
    adblock: Option<bool>,
    desktop: Option<bool>,
    start_menu: Option<bool>,
    launch: Option<bool>,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn set_app_user_model_id(id: &str) {
    let w = to_wide(id);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w.as_ptr());
    }
}

fn enable_dark_titlebar(hwnd: isize) {
    let dark: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as _,
            20,
            &dark as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn ensure_effective_icon(icon_path: &str) -> String {
    if !icon_path.is_empty() && Path::new(icon_path).exists() {
        return icon_path.to_string();
    }
    let fallback = config::icons_dir().join("_liteapp.ico");
    if !fallback.exists() {
        let _ = fs::write(&fallback, LITEAPP_ICO);
    }
    fallback.to_string_lossy().to_string()
}

fn apply_window_icon(hwnd: isize, ico_path: &str) {
    if ico_path.is_empty() || !Path::new(ico_path).exists() {
        return;
    }
    let w = to_wide(ico_path);
    unsafe {
        let h_big = LoadImageW(
            std::ptr::null_mut(),
            w.as_ptr(),
            IMAGE_ICON,
            48,
            48,
            LR_LOADFROMFILE,
        );
        let h_small = LoadImageW(
            std::ptr::null_mut(),
            w.as_ptr(),
            IMAGE_ICON,
            16,
            16,
            LR_LOADFROMFILE | LR_DEFAULTSIZE,
        );
        if !h_big.is_null() {
            SendMessageW(hwnd as _, WM_SETICON, ICON_BIG as usize, h_big as isize);
        }
        if !h_small.is_null() {
            SendMessageW(hwnd as _, WM_SETICON, ICON_SMALL as usize, h_small as isize);
        }
        win_identity::apply_class_icons(hwnd, h_big as isize, h_small as isize);
    }
}

fn configure_webview_env(force_no_gpu: bool) {
    // Dynamic V8 heap ceiling scaled to installed RAM (1024–4096 MB) — zero OOM crashes on WASM sites,
    // while preventing runaway leaks + stripping Chrome telemetry/sync/extensions.
    let v8_max_mb = perf::dynamic_v8_heap_mb();
    let mut args = format!(
        "--disable-background-networking \
         --disable-sync \
         --disable-default-apps \
         --disable-extensions \
         --disable-component-update \
         --disable-breakpad \
         --disable-domain-reliability \
         --no-first-run \
         --disable-features=Translate,OptimizationHints,MediaRouter \
         --js-flags=--max-old-space-size={}",
        v8_max_mb
    );
    if force_no_gpu {
        args.push_str(" --disable-gpu --disable-gpu-compositing");
    }
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
}

fn spawn_app_process(slug: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .args(["--app", slug])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

fn spawn_manager_process() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

fn create_or_update_app(
    raw_url: &str,
    custom_name: Option<&str>,
    eco_gpu: bool,
    adblock: bool,
    make_desktop: bool,
    make_start_menu: bool,
) -> Result<AppEntry, String> {
    let (url, host) = normalize_url(raw_url);
    if host.is_empty() || !host.contains('.') {
        return Err("Invalid website URL".to_string());
    }
    let slug = slugify(&host.strip_prefix("www.").unwrap_or(&host));
    let meta = fetch_site_metadata(&slug, &url, &host);
    let name = match custom_name.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(n) => n.to_string(),
        None => meta.title.unwrap_or_else(|| pretty_name_from_host(&host)),
    };
    let (icon_path, icon_data_url) = (meta.icon_path, meta.icon_data_url);

    let mut reg = load_registry();
    let existing_dims = reg
        .apps
        .iter()
        .find(|a| a.slug == slug)
        .map(|a| (a.width, a.height, a.maximized));

    let entry = AppEntry {
        slug: slug.clone(),
        name: name.clone(),
        url: url.clone(),
        host: host.clone(),
        eco_gpu,
        adblock,
        width: existing_dims.map(|d| d.0).unwrap_or(1240),
        height: existing_dims.map(|d| d.1).unwrap_or(820),
        maximized: existing_dims.map(|d| d.2).unwrap_or(false),
        icon_path: icon_path.clone(),
        icon_data_url,
        created_at: now_unix(),
    };

    reg.apps.retain(|a| a.slug != slug);
    reg.apps.insert(0, entry.clone());
    save_registry(&reg);

    let effective_ico = ensure_effective_icon(&icon_path);
    let app_id = format!("LiteApp.WebApp.{}", slug);
    win_identity::register_app_id(&app_id, &name, &effective_ico);

    if let Ok(exe) = std::env::current_exe() {
        let args = format!("--app {}", slug);
        let desc = format!("{} (LiteApp)", name);
        if make_desktop {
            let _ = win_identity::create_shortcut_with_aumid(
                &desktop_shortcut_path(&name),
                &exe,
                &args,
                &effective_ico,
                &desc,
                &app_id,
            );
        }
        if make_start_menu {
            let _ = win_identity::create_shortcut_with_aumid(
                &start_menu_shortcut_path(&name),
                &exe,
                &args,
                &effective_ico,
                &desc,
                &app_id,
            );
        }
    }

    Ok(entry)
}

fn run_webapp(entry: AppEntry) {
    // Single-instance lock per app: if already open, focus existing window instead of opening a duplicate
    let _mutex_guard = match perf::acquire_single_instance(&entry.slug, &entry.name) {
        Some(h) => h,
        None => return,
    };

    let app_id = format!("LiteApp.WebApp.{}", entry.slug);
    let effective_ico = ensure_effective_icon(&entry.icon_path);
    win_identity::register_app_id(&app_id, &entry.name, &effective_ico);

    set_app_user_model_id(&app_id);
    configure_webview_env(entry.eco_gpu);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(&entry.name)
        .with_inner_size(LogicalSize::new(entry.width as f64, entry.height as f64))
        .with_maximized(entry.maximized)
        .build(&event_loop)
        .expect("Failed to create window");

    let hwnd = window.hwnd();
    let relaunch_cmd = std::env::current_exe()
        .map(|p| format!("\"{}\" --app {}", p.display(), entry.slug))
        .unwrap_or_default();
    win_identity::apply_hwnd_app_identity(hwnd, &app_id, &entry.name, &effective_ico, &relaunch_cmd);
    enable_dark_titlebar(hwnd);
    apply_window_icon(hwnd, &effective_ico);

    let profile = profile_dir_for(&entry.slug);
    let mut web_ctx = WebContext::new(Some(profile));
    let init_js = ADBLOCK_JS.replace(
        "__LITEAPP_ADBLOCK__",
        if entry.adblock { "true" } else { "false" },
    );
    let app_root = root_domain(&entry.host);

    let proxy_nav = proxy.clone();
    let proxy_ipc = proxy.clone();
    let webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_background_color((11, 14, 20, 255))
        .with_url(&entry.url)
        .with_initialization_script(&init_js)
        .with_new_window_req_handler(move |target_url| {
            // Never let WebView2 spawn an unmanaged blank white popup window.
            // Same-site & OAuth flows navigate smoothly inside this window; external links open in default browser.
            let target_host = extract_host(&target_url);
            let target_root = root_domain(&target_host);
            let is_auth = target_host.contains("accounts.google.com")
                || target_host.contains("appleid.apple.com")
                || target_host.contains("login.microsoftonline.com")
                || target_host.contains("auth0.com");
            if target_root == app_root || is_auth {
                let _ = proxy_nav.send_event(UserEvent::Navigate(target_url));
            } else if target_url.starts_with("http://") || target_url.starts_with("https://") {
                open_external_url(&target_url);
            }
            false
        })
        .with_ipc_handler(move |req| {
            if let Ok(msg) = serde_json::from_str::<IpcMsg>(req.body()) {
                match msg.cmd.as_str() {
                    "toggle_fullscreen" => {
                        let _ = proxy_ipc.send_event(UserEvent::ToggleFullscreen);
                    }
                    "open_external" => {
                        if let Some(u) = msg.url {
                            let _ = proxy_ipc.send_event(UserEvent::OpenExternal(u));
                        }
                    }
                    "open_manager" => {
                        let _ = proxy_ipc.send_event(UserEvent::OpenManager);
                    }
                    _ => {}
                }
            }
        })
        .build(&window)
        .expect("Failed to build WebView");

    let slug_save = entry.slug.clone();
    let is_focused = Arc::new(AtomicBool::new(true));
    let focus_gen = Arc::new(AtomicU64::new(0));

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Navigate(url)) => {
                let _ = webview.load_url(&url);
            }
            Event::UserEvent(UserEvent::ToggleFullscreen) => {
                if window.fullscreen().is_some() {
                    window.set_fullscreen(None);
                } else {
                    window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
            Event::UserEvent(UserEvent::OpenExternal(u)) => {
                open_external_url(&u);
            }
            Event::UserEvent(UserEvent::OpenManager) => {
                spawn_manager_process();
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => {
                is_focused.store(focused, Ordering::SeqCst);
                let gen = focus_gen.fetch_add(1, Ordering::SeqCst) + 1;
                perf::set_host_background_priority(!focused);
                if !focused {
                    // After 20s idle in background, gently apply a soft RAM ceiling scaled to available system RAM.
                    let f_flag = is_focused.clone();
                    let f_gen = focus_gen.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(20));
                        if !f_flag.load(Ordering::SeqCst) && f_gen.load(Ordering::SeqCst) == gen {
                            perf::apply_dynamic_idle_soft_cap();
                        }
                    });
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let mut reg = load_registry();
                if let Some(a) = reg.apps.iter_mut().find(|x| x.slug == slug_save) {
                    let scale = window.scale_factor();
                    let size = window.inner_size().to_logical::<u32>(scale);
                    a.maximized = window.is_maximized();
                    if !a.maximized && size.width >= 320 && size.height >= 240 {
                        a.width = size.width;
                        a.height = size.height;
                    }
                    save_registry(&reg);
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

fn run_manager() {
    let _mutex_guard = match perf::acquire_single_instance("_manager", MANAGER_TITLE) {
        Some(h) => h,
        None => return,
    };

    let mgr_id = "LiteApp.Manager";
    let mgr_ico = ensure_effective_icon("");
    win_identity::register_app_id(mgr_id, "LiteApp", &mgr_ico);

    set_app_user_model_id(mgr_id);
    // Manager UI itself stays at 0% GPU
    configure_webview_env(true);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title(MANAGER_TITLE)
        .with_inner_size(LogicalSize::new(640.0, 680.0))
        .with_min_inner_size(LogicalSize::new(480.0, 520.0))
        .build(&event_loop)
        .expect("Failed to create manager window");

    let hwnd = window.hwnd();
    let relaunch_cmd = std::env::current_exe()
        .map(|p| format!("\"{}\"", p.display()))
        .unwrap_or_default();
    win_identity::apply_hwnd_app_identity(hwnd, mgr_id, "LiteApp", &mgr_ico, &relaunch_cmd);
    enable_dark_titlebar(hwnd);
    apply_window_icon(hwnd, &mgr_ico);

    let profile = profile_dir_for("_manager");
    let mut web_ctx = WebContext::new(Some(profile));
    let busy = Arc::new(Mutex::new(false));

    let proxy_ipc = proxy.clone();
    let webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_background_color((11, 14, 20, 255))
        .with_html(MANAGER_HTML)
        .with_ipc_handler(move |req| {
            let Ok(msg) = serde_json::from_str::<IpcMsg>(req.body()) else {
                return;
            };
            let proxy_bg = proxy_ipc.clone();
            let busy_bg = busy.clone();

            match msg.cmd.as_str() {
                "list" => {
                    let reg = load_registry();
                    let json = serde_json::to_string(&reg.apps).unwrap_or_else(|_| "[]".into());
                    let _ = proxy_bg.send_event(UserEvent::EvalJs(format!(
                        "window.__onAppsUpdate({}, null);",
                        json
                    )));
                }
                "launch" => {
                    if let Some(slug) = msg.slug {
                        spawn_app_process(&slug);
                    }
                }
                "toggle" => {
                    if let (Some(slug), Some(field)) = (msg.slug, msg.field) {
                        let mut reg = load_registry();
                        if let Some(a) = reg.apps.iter_mut().find(|x| x.slug == slug) {
                            match field.as_str() {
                                "eco" => a.eco_gpu = !a.eco_gpu,
                                "adblock" => a.adblock = !a.adblock,
                                _ => {}
                            }
                            save_registry(&reg);
                        }
                        let json =
                            serde_json::to_string(&reg.apps).unwrap_or_else(|_| "[]".into());
                        let _ = proxy_bg.send_event(UserEvent::EvalJs(format!(
                            "window.__onAppsUpdate({}, 'Updated setting (applies on next launch)');",
                            json
                        )));
                    }
                }
                "delete" => {
                    if let Some(slug) = msg.slug {
                        let mut reg = load_registry();
                        if let Some(pos) = reg.apps.iter().position(|x| x.slug == slug) {
                            let removed = reg.apps.remove(pos);
                            remove_shortcuts(&removed.name);
                            win_identity::unregister_app_id(&format!(
                                "LiteApp.WebApp.{}",
                                removed.slug
                            ));
                            if !removed.icon_path.is_empty() {
                                let _ = fs::remove_file(&removed.icon_path);
                            }
                            let _ = fs::remove_dir_all(profile_dir_for(&removed.slug));
                            save_registry(&reg);
                        }
                        let json =
                            serde_json::to_string(&reg.apps).unwrap_or_else(|_| "[]".into());
                        let _ = proxy_bg.send_event(UserEvent::EvalJs(format!(
                            "window.__onAppsUpdate({}, 'App removed');",
                            json
                        )));
                    }
                }
                "create" => {
                    if let Ok(mut guard) = busy_bg.lock() {
                        if *guard {
                            return;
                        }
                        *guard = true;
                    }
                    std::thread::spawn(move || {
                        let res = create_or_update_app(
                            msg.url.as_deref().unwrap_or(""),
                            msg.name.as_deref(),
                            msg.eco_gpu.unwrap_or(false),
                            msg.adblock.unwrap_or(true),
                            msg.desktop.unwrap_or(true),
                            msg.start_menu.unwrap_or(true),
                        );
                        if let Ok(mut guard) = busy_bg.lock() {
                            *guard = false;
                        }
                        let reg = load_registry();
                        let json =
                            serde_json::to_string(&reg.apps).unwrap_or_else(|_| "[]".into());
                        match res {
                            Ok(entry) => {
                                if msg.launch.unwrap_or(true) {
                                    spawn_app_process(&entry.slug);
                                }
                                let notice = serde_json::to_string(&format!(
                                    "Created & launched {} (Dynamic RAM governor)",
                                    entry.name
                                ))
                                .unwrap_or_else(|_| "\"Created\"".into());
                                let _ = proxy_bg.send_event(UserEvent::EvalJs(format!(
                                    "window.__onAppsUpdate({}, {});",
                                    json, notice
                                )));
                            }
                            Err(e) => {
                                let notice = serde_json::to_string(&format!("Error: {}", e))
                                    .unwrap_or_else(|_| "\"Error\"".into());
                                let _ = proxy_bg.send_event(UserEvent::EvalJs(format!(
                                    "window.__onAppsUpdate({}, {});",
                                    json, notice
                                )));
                            }
                        }
                    });
                }
                _ => {}
            }
        })
        .build(&window)
        .expect("Failed to build manager WebView");

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::EvalJs(script)) => {
                let _ = webview.evaluate_script(&script);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // CLI mode: --refresh-icons (re-scrapes crisp icons directly from every saved site)
    if args.iter().any(|a| a == "--refresh-icons") {
        let mut reg = load_registry();
        for a in reg.apps.iter_mut() {
            let meta = fetch_site_metadata(&a.slug, &a.url, &a.host);
            if !meta.icon_path.is_empty() {
                a.icon_path = meta.icon_path;
                a.icon_data_url = meta.icon_data_url;
            }
        }
        save_registry(&reg);
        return;
    }

    // CLI mode: --create <url> [--name <name>] [--no-gpu] [--no-adblock] [--launch]
    if let Some(pos) = args.iter().position(|a| a == "--create") {
        if let Some(url) = args.get(pos + 1) {
            let name = args
                .iter()
                .position(|a| a == "--name")
                .and_then(|i| args.get(i + 1))
                .map(|s| s.as_str());
            let no_gpu = args.iter().any(|a| a == "--no-gpu");
            let adblock = !args.iter().any(|a| a == "--no-adblock");
            let launch = args.iter().any(|a| a == "--launch");
            if let Ok(entry) = create_or_update_app(url, name, no_gpu, adblock, true, true) {
                if launch {
                    run_webapp(entry);
                }
            }
            return;
        }
    }

    // Standalone App mode: --app <slug>
    if let Some(pos) = args.iter().position(|a| a == "--app") {
        if let Some(slug) = args.get(pos + 1) {
            let reg = load_registry();
            if let Some(entry) = reg.apps.into_iter().find(|a| a.slug == *slug) {
                run_webapp(entry);
                return;
            }
        }
    }

    // Direct URL mode: --url <url> [--name <name>]
    if let Some(pos) = args.iter().position(|a| a == "--url") {
        if let Some(raw) = args.get(pos + 1) {
            let (url, host) = normalize_url(raw);
            let slug = slugify(&host.strip_prefix("www.").unwrap_or(&host));
            let name = args
                .iter()
                .position(|a| a == "--name")
                .and_then(|i| args.get(i + 1))
                .cloned()
                .unwrap_or_else(|| pretty_name_from_host(&host));
            let entry = AppEntry {
                slug,
                name,
                url,
                host,
                eco_gpu: args.iter().any(|a| a == "--no-gpu"),
                adblock: !args.iter().any(|a| a == "--no-adblock"),
                width: 1240,
                height: 820,
                maximized: false,
                icon_path: String::new(),
                icon_data_url: String::new(),
                created_at: now_unix(),
            };
            run_webapp(entry);
            return;
        }
    }

    run_manager();
}
