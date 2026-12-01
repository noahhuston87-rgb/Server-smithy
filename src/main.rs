// Release builds on Windows run without a black console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod appops;
mod backups;
mod catalog;
mod deflate;
mod doctor;
mod extras;
mod jars;
mod json;
mod launchers;
mod nbt;
mod newsrv;
mod players;
mod props;
mod registry;
mod server;
mod sleep;
mod sys;
mod util;
mod web;
mod zip;

use app::App;
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

fn session_file(app: &App) -> std::path::PathBuf {
    app.home.join(".smithy-session")
}

/// Stop every server (waiting up to 90s), then exit.
pub fn shutdown(app: &Arc<App>) {
    app.log("Quitting: stopping servers");
    for s in app.list() {
        s.stop();
    }
    for _ in 0..360 {
        if !app.list().iter().any(|s| s.is_running()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    for s in app.list() {
        if s.is_running() {
            s.kill();
        }
    }
    let _ = std::fs::remove_file(session_file(app));
    app.quit.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(300));
    std::process::exit(0);
}

fn browser_candidates() -> Vec<String> {
    let mut v = vec![];
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Ok(p) = std::env::var(var) {
            v.push(format!("{}\\Microsoft\\Edge\\Application\\msedge.exe", p));
            v.push(format!("{}\\Google\\Chrome\\Application\\chrome.exe", p));
            v.push(format!("{}\\BraveSoftware\\Brave-Browser\\Application\\brave.exe", p));
        }
    }
    for p in ["/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/microsoft-edge"] {
        v.push(p.into());
    }
    v.into_iter().filter(|p| std::path::Path::new(p).exists()).collect()
}

/// Open the app in its own window (Edge/Chrome "app" mode). Returns the window
/// process if we could start one we can watch.
fn open_window(home: &std::path::Path, url: &str) -> Option<std::process::Child> {
    let profile = home.join(".window");
    // One-time: forget the window's saved icons so the new logo shows.
    let mark = home.join(".icon-reset-3");
    if !mark.exists() {
        for f in ["Favicons", "Favicons-journal"] {
            let _ = std::fs::remove_file(profile.join("Default").join(f));
        }
        let _ = std::fs::remove_dir_all(profile.join("Default").join("Web Applications"));
        let _ = std::fs::write(&mark, "done");
    }
    for b in browser_candidates() {
        let mut c = Command::new(&b);
        c.arg(format!("--app={}", url))
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("--window-size=1320,860")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-features=Translate");
        if let Ok(ch) = c.spawn() {
            return Some(ch);
        }
    }
    // Fallback: default browser.
    #[cfg(windows)]
    {
        let _ = Command::new("cmd").args(["/c", "start", "", url]).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
    None
}

/// Returns 0 when no copy is running (anymore), 1 if it didn't stop in time.
fn quit_running(home: &std::path::Path, port: u16) -> i32 {
    use std::io::{Read, Write};
    if TcpListener::bind(("127.0.0.1", port)).is_ok() {
        return 0; // nothing running
    }
    let tok = util::read_string(&home.join(".smithy-session")).unwrap_or_default();
    if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
        let req = format!(
            "POST /api/quit HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: smithy={}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            port,
            tok.trim()
        );
        let _ = s.write_all(req.as_bytes());
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
    }
    // Servers get up to ~95s to save and stop.
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(500));
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return 0;
        }
    }
    1
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let no_window = args.iter().any(|a| a == "--no-window" || a == "--headless");
    let home = args
        .iter()
        .position(|a| a == "--home")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(app::default_home);
    let _ = std::fs::create_dir_all(&home);

    let port: u16 = util::read_string(&home.join("smithy-rs.json"))
        .and_then(|t| json::Json::parse(&t).ok())
        .and_then(|j| j.get("app_port").and_then(|p| p.as_i64()))
        .unwrap_or(8765) as u16;

    // --quit: ask a running copy to stop its servers safely and exit (used by the installer).
    if args.iter().any(|a| a == "--quit") {
        std::process::exit(quit_running(&home, port));
    }

    // Single instance: if the app is already running, just open its window.
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(_) => {
            if let Some(tok) = util::read_string(&home.join(".smithy-session")) {
                if !no_window {
                    open_window(&home, &format!("http://127.0.0.1:{}/?k={}", port, tok.trim()));
                }
                return;
            }
            eprintln!("Port {} is in use by another program. Change app_port in smithy-rs.json.", port);
            std::process::exit(1);
        }
    };

    let app = App::load(home.clone());
    doctor::init(&app);
    app.log(&format!("Server Smithy {} started (data folder {})", app::VERSION, home.display()));
    let _ = std::fs::write(session_file(&app), &app.local_token);
    web::serve(app.clone(), listener, false);

    web::apply_remote(&app);
    if app.setting("keep_running").as_bool().unwrap_or(true) {
        appops::start_tray(&app, port);
    }
    if app.setting("overlay").bool_or("enabled", false) {
        let _ = launchers::start_overlay(&app, port);
    }

    backups::scheduler(app.clone());
    extras::restart_scheduler(app.clone());
    extras::memory_sampler(app.clone());

    for s in app.list() {
        if s.p().bool_or("start_with_app", false) {
            if let Err(e) = s.start() {
                s.note(&format!("Auto-start failed: {}", e));
            }
        }
    }

    let url = format!("http://127.0.0.1:{}/?k={}", port, app.local_token);
    println!("Server Smithy {} running at {}", app::VERSION, url);
    if no_window {
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    let win = open_window(&home, &url);
    match win {
        Some(mut ch) => {
            // Watch the window. When it closes: quit if nothing is running,
            // otherwise keep servers going (open Server Smithy again to get the window back).
            loop {
                std::thread::sleep(Duration::from_millis(1000));
                if let Ok(Some(_)) = ch.try_wait() {
                    break;
                }
            }
            // "Keep running in the tray when closed" off: closing the window stops everything.
            if !app.setting("keep_running").as_bool().unwrap_or(true) {
                std::thread::sleep(Duration::from_secs(3));
                let idle_ui = util::now_secs() - web::LAST_UI.load(std::sync::atomic::Ordering::Relaxed) > 5;
                if idle_ui {
                    shutdown(&app);
                }
            }
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        None => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
    }
}
