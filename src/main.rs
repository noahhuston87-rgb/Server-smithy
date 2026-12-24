// Release builds on Windows run without a black console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod appops;
mod backups;
mod catalog;
mod deflate;
mod doctor;
mod extras;
mod gameconf;
mod gamemods;
mod games;
mod gui;
mod jars;
mod json;
mod launchers;
mod modhub;
mod nbt;
mod newsrv;
mod players;
mod props;
mod rcon;
mod query;
mod registry;
mod router;
#[cfg(feature = "selftest")]
mod selftest;
mod server;
mod sleep;
mod depotdl;
mod steamlogin;
mod sys;
mod util;
mod web;
mod zip;

use app::App;
use std::net::TcpListener;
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

/// Ask a running copy to show its window. False when whatever is on the port isn't us.
fn show_running(port: u16, tok: &str) -> bool {
    use std::io::{Read, Write};
    let ask = |req: String| -> Option<String> {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(4)));
        s.write_all(req.as_bytes()).ok()?;
        let mut t = String::new();
        let _ = s.read_to_string(&mut t);
        Some(t)
    };
    let head = format!("Host: 127.0.0.1:{}\r\nCookie: smithy={}\r\nConnection: close\r\n", port, tok);
    if !ask(format!("GET /api/ping HTTP/1.1\r\n{}\r\n", head)).map(|t| t.contains("server-smithy")).unwrap_or(false) {
        return false;
    }
    let _ = ask(format!("POST /api/show HTTP/1.1\r\n{}Content-Length: 2\r\n\r\n{{}}", head));
    true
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
    // Started by ourselves to press Ctrl+C in a game server's console (needs its own process).
    for (name, hard) in [("--ctrl-c", false), ("--ctrl-break", true)] {
        if let Some(pid) = args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok()) {
            std::process::exit(sys::send_ctrl_c(pid, hard));
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--type") {
        let pid = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(0);
        std::process::exit(sys::press_keys(pid, args.get(i + 2).map(|x| x.as_str()).unwrap_or("")));
    }
    sys::allow_ctrl_c();
    let hidden = args.iter().any(|a| a == "--no-window");
    let headless = args.iter().any(|a| a == "--headless");
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let home = after("--home").map(std::path::PathBuf::from).unwrap_or_else(app::default_home);
    let _ = std::fs::create_dir_all(&home);
    let token = || util::read_string(&home.join(".smithy-session")).unwrap_or_default().trim().to_string();

    if let Some(p) = after("--overlay") {
        gui::run_overlay(p.parse().unwrap_or(8765), token());
        return;
    }

    let port: u16 = util::read_string(&home.join("smithy-rs.json"))
        .and_then(|t| json::Json::parse(&t).ok())
        .and_then(|j| j.get("app_port").and_then(|p| p.as_i64()))
        .unwrap_or(8765) as u16;

    // --quit: ask a running copy to stop its servers safely and exit (used by the installer).
    if args.iter().any(|a| a == "--quit") {
        std::process::exit(quit_running(&home, port));
    }

    // Single instance: if the app is already running, just bring its window up.
    // Another program on that port only means the channel moves to a free one.
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(_) => {
            if show_running(port, &token()) {
                return;
            }
            match TcpListener::bind(("127.0.0.1", 0)) {
                Ok(l) => l,
                Err(_) => std::process::exit(1),
            }
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);

    let app = App::load(home.clone());
    doctor::init(&app);
    app.log(&format!("Server Smithy {} started (data folder {})", app::VERSION, home.display()));
    let _ = std::fs::write(session_file(&app), &app.local_token);
    web::serve(app.clone(), listener, false);

    web::apply_remote(&app);
    if app.setting("overlay").bool_or("enabled", false) {
        let _ = launchers::start_overlay(&app, port);
    }
    web::CONTROL_PORT.store(port, std::sync::atomic::Ordering::Relaxed);

    #[cfg(feature = "selftest")]
    if let Some(l) = after("--selftest") {
        let l = if l == "env" { std::env::var("GAMES").unwrap_or_default() } else { l };
        std::process::exit(selftest::run(&app, &l));
    }

    query::watch(app.clone());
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

    if !headless {
        gui::run(app.clone(), hidden);
        if app.quit.load(std::sync::atomic::Ordering::Relaxed) || !app.list().iter().any(|s| s.is_running()) {
            let _ = std::fs::remove_file(session_file(&app));
            return;
        }
        // The window went away on its own while servers run: stop them properly.
        shutdown(&app);
    }
    println!("Server Smithy {} running without a window", app::VERSION);
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
