//! `--selftest valheim,rust,...`: make each server, install it, start it, wait until it's
//! up, stop it. Prints one RESULT line per game.

use crate::app::App;
use crate::json::Json;
use crate::server::Status;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn run(app: &Arc<App>, list: &str) -> i32 {
    let mut bad = 0;
    for id in list.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
        let t = Instant::now();
        let r = one(app, id);
        let s = t.elapsed().as_secs();
        match r {
            Ok(m) => println!("RESULT {id} OK {s}s {m}"),
            Err(m) => {
                bad += 1;
                println!("RESULT {id} FAIL {s}s {m}")
            }
        }
    }
    bad
}

fn one(app: &Arc<App>, id: &str) -> Result<String, String> {
    println!("::group::{id}");
    let s = crate::games::create(app, &Json::obj().with("game", id).with("name", format!("test {id}")))?;
    s.profile.lock().unwrap().set("auto_restart", false);
    let mut seen = 0;
    let mut show = || {
        let (n, l) = s.console_since(seen);
        seen = n;
        for x in l {
            println!("{}", x.chars().take(300).collect::<String>());
        }
    };
    let r = (|| {
        crate::games::install_now(app, &s).map_err(|e| format!("install: {e}"))?;
        show();
        let need = crate::games::missing(&s);
        if !need.is_empty() {
            return Ok(format!("installed; needs {} from you to start", need.join(", ")));
        }
        s.start().map_err(|e| format!("start: {e}"))?;
        let t = Instant::now();
        let mut up = None;
        while t.elapsed() < Duration::from_secs(420) {
            std::thread::sleep(Duration::from_millis(500));
            show();
            match s.status() {
                Status::Running => {
                    up = Some(t.elapsed().as_secs());
                    break;
                }
                Status::Starting | Status::Installing => {}
                st => return Err(format!("start: ended as {} (exit {:?})", st.as_str(), s.rt.lock().unwrap().last_exit)),
            }
        }
        let Some(up) = up else { return Err("start: not up after 7 minutes".into()) };
        std::thread::sleep(Duration::from_secs(8));
        show();
        if s.status() != Status::Running {
            return Err("came up, then stopped by itself".into());
        }
        let open: Vec<String> = crate::sys::listening().into_iter().filter(|l| s.all_ports().iter().any(|p| p.port == l.1)).map(|l| format!("{}/{}", l.0, l.1)).collect();
        let t = Instant::now();
        s.stop();
        while s.is_running() && t.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(300));
        }
        let how = if s.is_running() { "did NOT stop".to_string() } else { format!("stopped in {}s", t.elapsed().as_secs()) };
        show();
        let ch = crate::games::changed_files(&s).len();
        Ok(format!("up in {up}s, ports {:?}, {how}, {ch} files to back up", open))
    })();
    show();
    if s.is_running() {
        s.kill();
        std::thread::sleep(Duration::from_secs(3));
    }
    println!("::endgroup::");
    let _ = std::fs::remove_dir_all(s.dir());
    r
}
