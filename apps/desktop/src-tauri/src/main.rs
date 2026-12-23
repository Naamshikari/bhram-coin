//! BHRAM for Windows, macOS and Linux: the window, the tray and the
//! commands between them and the worker in `app.rs`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod app;
mod commands;
mod desk;
mod feed;
mod link;
mod node;
mod runner;
mod settings;
mod view;

use app::{ask, work, Core, Job};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// Passed by the login item, so signing in does not open a window.
const QUIET: &str = "--quiet";

pub struct State {
    pub jobs: Mutex<Option<Sender<Job>>>,
    pub live: std::sync::Arc<feed::Live>,
    pub signals: std::sync::Arc<node::Signals>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Closing the window keeps the node running.
    stay: AtomicBool,
    closing: AtomicBool,
}

impl State {
    pub fn sender(&self) -> Result<Sender<Job>, String> {
        let closing = || "BHRAM is closing.".to_string();
        self.jobs.lock().map_err(|_| closing())?.clone().ok_or_else(closing)
    }
    pub fn set_stay(&self, on: bool) {
        self.stay.store(on, Ordering::SeqCst);
    }
}

pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let made = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("BHRAM")
        .inner_size(1120.0, 760.0)
        .min_inner_size(720.0, 520.0)
        .background_color(tauri::window::Color(6, 6, 7, 255))
        .theme(Some(tauri::Theme::Dark))
        // The window shows this app and nothing else, ever.
        .on_navigation(|u| matches!(u.scheme(), "tauri") || u.host_str() == Some("tauri.localhost"))
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        // Nothing typed is kept to be offered again, and no key prints or
        // saves the page: it can show the 24 words.
        .general_autofill_enabled(false)
        .browser_accelerator_keys(false)
        .build();
    match made {
        Ok(w) => {
            if let Ok(jobs) = app.state::<State>().sender() {
                // Asking the worker must not block the window's own thread.
                std::thread::spawn(move || {
                    if let Ok(z) = ask(&jobs, |c| c.settings.zoom) {
                        let _ = w.set_zoom(f64::from(z) / 100.0);
                    }
                });
            }
        }
        Err(e) => eprintln!("the window could not be opened: {e}"),
    }
}

/// Finish everything, then leave. Never blocks the window's thread.
fn quit(app: &AppHandle) {
    let s = app.state::<State>();
    if s.closing.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        finish(&app);
        app.exit(0);
    });
}

fn finish(app: &AppHandle) {
    let s = app.state::<State>();
    // Not after an answer that may never come.
    s.signals.stop();
    // The worker stops the node when the last sender is gone.
    drop(s.jobs.lock().ok().and_then(|mut j| j.take()));
    if let Some(w) = s.worker.lock().ok().and_then(|mut w| w.take()) {
        let _ = w.join();
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_local_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let handle = app.handle().clone();
    let updates = view::UpdateView { configured: commands::updates_configured(app.handle()), key: commands::update_key(app.handle()), ..Default::default() };
    let shipped = app.path().resource_dir().ok().map(|d| d.join(link::GENESIS));
    let (tx, rx) = std::sync::mpsc::channel();
    let (made, ready) = std::sync::mpsc::channel();
    let window = app.handle().clone();
    let live = feed::Live::new(Box::new(move |n| {
        let _ = match n {
            feed::News::Step(payment, step) => window.emit("step", serde_json::json!({ "payment": payment, "step": step })),
            feed::News::Pulse(p) => window.emit("pulse", p),
        };
    }));
    let told = live.clone();
    // The wallet is made on the thread that owns it and never leaves it.
    let worker = std::thread::Builder::new().name("bhram-worker".into()).spawn(move || {
        // Seen once, a sign of the emergency lock opens the window: money
        // that nobody claims in time is lost.
        let warned = AtomicBool::new(false);
        let push = Box::new(move |v: &view::View| {
            // What only somebody else's node says opens no window.
            let sign = v.lock_warning.as_ref().is_some_and(|l| !l.hearsay);
            if sign != warned.swap(sign, Ordering::SeqCst) && sign {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || show(&app));
            }
            let _ = handle.emit("view", v);
        });
        match Core::new(&dir, runner::program(), shipped, updates, push, told) {
            Ok(core) => {
                let _ = made.send(Ok((core.settings.helping, core.signals())));
                work(core, rx);
            }
            Err(e) => {
                let _ = made.send(Err(e));
            }
        }
    })?;
    let (stay, signals) = ready.recv()??;
    app.manage(State {
        jobs: Mutex::new(Some(tx)),
        live,
        signals,
        worker: Mutex::new(Some(worker)),
        stay: AtomicBool::new(stay),
        closing: AtomicBool::new(false),
    });

    // Its own clock: the worker may be waiting for a node.
    let clock = app.handle().clone();
    std::thread::Builder::new().name("bhram-clock".into()).spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let s = clock.state::<State>();
        let Ok(jobs) = s.sender() else { return };
        if s.signals.idle() {
            let _ = app::lock_now(&jobs, &s.signals);
        }
    })?;

    let open = MenuItem::with_id(app, "open", "Open BHRAM", true, None::<&str>)?;
    let leave = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let tray = TrayIconBuilder::with_id("main")
        .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .tooltip("BHRAM")
        .menu(&Menu::with_items(app, &[&open, &leave])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show(app),
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(tray.app_handle());
            }
        })
        .build(app);
    if let Err(e) = tray {
        // Some Linux desktops have no tray. Closing the window then has to
        // quit, or the app would run on with no way to reach it.
        eprintln!("no tray: {e}");
        app.state::<State>().set_stay(false);
    }
    // Being asked to end by the system is an ordinary Quit.
    let handle = app.handle().clone();
    if let Err(e) = ctrlc::set_handler(move || quit(&handle)) {
        eprintln!("no stop signal: {e}");
    }
    if !std::env::args().any(|a| a == QUIET) {
        show(app.handle());
    }
    Ok(())
}

/// The keys and the 24 words are in this program's memory. If it ends badly,
/// the system must not write that memory to a disk.
fn keep_memory_here() {
    #[cfg(unix)]
    {
        use rustix::process::{setrlimit, Resource, Rlimit};
        let _ = setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) });
    }
    // Also not when another program of this person asks for it.
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
}

fn main() {
    keep_memory_here();
    let app = tauri::Builder::default()
        // First, so a second start ends before it touches any file.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![QUIET])))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(setup)
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                if w.state::<State>().stay.load(Ordering::SeqCst) {
                    let _ = w.hide();
                } else {
                    quit(w.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::view,
            commands::settings,
            commands::settings_save,
            commands::words_shown,
            commands::wallet_words,
            commands::wallet_check,
            commands::wallet_create,
            commands::wallet_cancel,
            commands::wallet_restore,
            commands::wallet_join,
            commands::wallet_import,
            commands::wallet_unlock,
            commands::wallet_lock,
            commands::wallet_switch,
            commands::wallet_reveal,
            commands::wallet_password,
            commands::wallet_split,
            commands::wallet_backup,
            commands::prepare,
            commands::recovery_prepare,
            commands::confirm,
            commands::validator_key,
            commands::lock_vote,
            commands::joint_text,
            commands::joint_look,
            commands::joint_sign,
            commands::receive_code,
            commands::offline_invite,
            commands::offline_message,
            commands::offline_answer,
            commands::offline_give,
            commands::offline_stop,
            commands::history,
            commands::faucet,
            commands::island_look,
            commands::island_approve,
            commands::island_key,
            commands::island_admit,
            commands::island_sell,
            commands::island_pay,
            commands::island_meet,
            commands::island_round,
            commands::island_accept,
            commands::island_message,
            commands::program_look,
            commands::code_look,
            commands::code_open,
            commands::live_steps,
            commands::live_pulse,
            commands::node_help,
            commands::watch,
            commands::node_retry,
            commands::network_start,
            commands::network_join,
            commands::network_look,
            commands::network_invite,
            commands::network_invite_save,
            commands::open_data_dir,
            commands::update_check,
            commands::pocket_set,
            commands::wait_start,
            commands::wait_stop,
            commands::wait_send,
            commands::safe_words,
            commands::safe_words_check,
            commands::safe_follow,
            commands::armed_ask,
            commands::armed_promise,
            commands::armed_show,
            commands::armed_check,
            commands::update_install,
            commands::touch,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(a) => a,
        Err(e) => {
            eprintln!("BHRAM could not start: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app, e| match e {
        RunEvent::ExitRequested { api, code: None, .. } => {
            // The last window went away; only Quit ends the app.
            api.prevent_exit();
        }
        // Signing out or shutting down: no time for the polite way.
        RunEvent::Exit => finish(app),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show(app),
        _ => {}
    });
}
