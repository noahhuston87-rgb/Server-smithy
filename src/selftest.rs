//! `--selftest valheim,rust,...`: make each server, install it, start it, wait until it's
//! up, stop it. Prints one RESULT line per game.

use crate::app::App;
use crate::json::Json;
use crate::server::Status;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn run(app: &Arc<App>, list: &str) -> i32 {
    let mut bad = 0;
    for id in list.split('|').map(|x| x.trim()).filter(|x| !x.is_empty()) {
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

/// "minecraft:fabric": make the server, get its files, and start Java up to the point where
/// Minecraft asks for its licence to be accepted. Tests don't accept it for anyone.
fn minecraft(app: &Arc<App>, loader: &str) -> Result<String, String> {
    let v = crate::newsrv::mc_versions(false)?;
    let mc = std::env::var("SMITHY_MC").ok().filter(|x| !x.is_empty()).or_else(|| v.get("versions").or(Some(&v)).and_then(|a| a.as_arr()).and_then(|a| a.first()).map(|x| x.as_str().map(|t| t.to_string()).unwrap_or_else(|| x.str_or("id", "")))).ok_or("no versions")?;
    println!("::group::minecraft {loader} {mc}");
    let s = crate::newsrv::create(app, &Json::obj().with("name", format!("test mc {loader}")))?;
    crate::newsrv::start_loader(s.clone(), loader.into(), mc.clone(), String::new());
    let t = Instant::now();
    while s.status() == Status::Installing && t.elapsed() < Duration::from_secs(600) {
        std::thread::sleep(Duration::from_millis(500));
    }
    for l in s.console_since(0).1 {
        println!("{}", l.chars().take(300).collect::<String>());
    }
    if s.start().err().as_deref() != Some("EULA_NEEDED") {
        return Err("start didn't ask for the licence first".into());
    }
    let (mut c, shown) = s.build_command()?;
    println!("{shown}");
    let o = c.output().map_err(|e| format!("Java: {e}"))?;
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    println!("{}\n::endgroup::", out.chars().take(6000).collect::<String>());
    if out.to_lowercase().contains("eula") { Ok(format!("{mc} installed and Java starts it; waits for the licence")) } else { Err("didn't get as far as the licence".into()) }
}

/// "hub:valheim:Jotunn": search the game's mod site, install a result into an empty server,
/// look for updates of an old copy, and take it out again.
fn hub(app: &Arc<App>, what: &str) -> Result<String, String> {
    let (game, q) = what.split_once(':').unwrap_or((what, ""));
    let s = if game == "minecraft" {
        let s = crate::newsrv::create(app, &Json::obj().with("name", "hub mc"))?;
        let mut p = s.profile.lock().unwrap();
        p.set("loader", "fabric");
        p.set("mc_version", "1.20.1");
        drop(p);
        s
    } else {
        crate::games::create(app, &Json::obj().with("game", game).with("name", format!("hub {game}")))?
    };
    let top = crate::modhub::search(&s, "", 1)?;
    let n = top.get("list").and_then(|l| l.as_arr()).map(|l| l.len()).unwrap_or(0);
    let r = crate::modhub::search(&s, q, 1)?;
    let l = r.get("list").and_then(|l| l.as_arr()).cloned().unwrap_or_default();
    for x in l.iter().take(4) {
        println!("  {}", x.to_string().chars().take(420).collect::<String>());
    }
    let first = l.first().ok_or("nothing found")?;
    let m = crate::modhub::install(app, &s, &first.str_or("id", ""))?;
    let rec = crate::modhub::records(&s);
    println!("  {m}\n  {}", Json::Arr(rec.clone()).to_string().chars().take(900).collect::<String>());
    if r.str_or("site", "").contains("Workshop") {
        return Ok(format!("{n} popular, {} found, {m}", l.len()));
    }
    if rec.is_empty() {
        return Err("installed, but not in the list".into());
    }
    // Pretend it's an old version
    let f = s.root.join("smithy-mods.json");
    let t = crate::util::read_string(&f).unwrap_or_default();
    let v = rec[rec.len() - 1].str_or("version", "");
    std::fs::write(&f, t.replace(&format!("\"{}\"", v), "\"0.0.1\"")).map_err(|e| e.to_string())?;
    let up = crate::modhub::updates(&s)?.as_arr().map(|a| a.len()).unwrap_or(0);
    while s.status() == Status::Installing {
        std::thread::sleep(Duration::from_millis(500));
    }
    let done = crate::modhub::update_all(&s)?;
    let after = crate::modhub::updates(&s)?.as_arr().map(|a| a.len()).unwrap_or(9);
    if up == 0 || after != 0 {
        return Err(format!("updates: {up} before, {after} after ({done})"));
    }
    Ok(format!("{n} popular, {} found, {} installed, {done}", l.len(), rec.len()))
}

/// What the "Can friends join?" check says on this machine.
fn friends(app: &Arc<App>) -> Result<String, String> {
    let s = crate::newsrv::create(app, &Json::obj().with("name", "friends"))?;
    let j = crate::router::check(app, &s);
    println!("{}", j.pretty());
    crate::sys::open_firewall(&s.name(), &crate::router::public_ports(&s))?;
    let k = crate::router::check(app, &s);
    println!("{}", k.pretty());
    if k.to_string().contains("Windows Firewall lets players in") { Ok(k.str_or("summary", "")) } else { Err("the firewall rule wasn't seen".into()) }
}

fn one(app: &Arc<App>, id: &str) -> Result<String, String> {
    if let Some(l) = id.strip_prefix("hub:") {
        return hub(app, l);
    }
    if id == "friends" {
        return friends(app);
    }
    if let Some(l) = id.strip_prefix("minecraft:") {
        return minecraft(app, l);
    }
    // "rust;ModFramework=oxide;file=0:Hello.cs:<text>;want=Hello loaded": with settings, a mod, and a line to look for
    let mut parts = id.split(';');
    let (full, id) = (id, parts.next().unwrap_or(""));
    let extra: Vec<(&str, &str)> = parts.filter_map(|p| p.split_once('=')).collect();
    println!("::group::{full}");
    let s = crate::games::create(app, &Json::obj().with("game", id).with("name", format!("test {id}")))?;
    s.profile.lock().unwrap().set("auto_restart", false);
    let set = extra.iter().filter(|(k, _)| !["file", "want", "ws"].contains(k)).fold(Json::obj(), |j, (k, v)| j.with(k, *v));
    crate::games::save_settings(&s, &set)?;
    for (_, v) in extra.iter().filter(|(k, _)| *k == "ws") {
        println!("{}", crate::gamemods::ws_add(&s, v)?);
    }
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
        for (_, v) in extra.iter().filter(|(k, _)| *k == "file") {
            let mut p = v.splitn(3, ':');
            let (dir, name, text) = (p.next().unwrap_or("0").parse().unwrap_or(0), p.next().unwrap_or(""), p.next().unwrap_or(""));
            // "Folder/file" becomes a mod folder, a plain name a single file
            let tmp = std::env::temp_dir().join(format!("smithy-mod-{}", crate::util::now_ms()));
            let f = tmp.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&f, text.replace('`', "\"").replace('~', ";")).map_err(|e| e.to_string())?;
            println!("{}", crate::gamemods::add(&s, dir, &tmp.join(name.split('/').next().unwrap_or("")))?);
        }
        let need = crate::games::missing(&s);
        if !need.is_empty() {
            return Ok(format!("installed; needs {} from you to start", need.join(", ")));
        }
        s.start().map_err(|e| format!("start: {e}"))?;
        let t = Instant::now();
        let mut up = None;
        let mut fixing = false;
        while t.elapsed() < Duration::from_secs(420) {
            std::thread::sleep(Duration::from_millis(500));
            show();
            match s.status() {
                Status::Running => {
                    up = Some(t.elapsed().as_secs());
                    break;
                }
                Status::Starting | Status::Installing => {}
                // Server Smithy may be getting missing Windows parts and starting it again
                _ if !fixing && { std::thread::sleep(Duration::from_secs(5)); s.p().bool_or("parts_tried", false) } => fixing = true,
                // ... and reads as stopped for a moment between the two
                _ if fixing && { std::thread::sleep(Duration::from_secs(5)); matches!(s.status(), Status::Starting | Status::Installing | Status::Running) } => {}
                st => return Err(format!("start: ended as {} (exit {:?})", st.as_str(), s.rt.lock().unwrap().last_exit)),
            }
        }
        let Some(up) = up else { return Err("start: not up after 7 minutes".into()) };
        std::thread::sleep(Duration::from_secs(8));
        show();
        if s.status() != Status::Running {
            return Err("came up, then stopped by itself".into());
        }
        for (_, w) in extra.iter().filter(|(k, _)| *k == "want") {
            let t = Instant::now();
            while !s.console_since(0).1.iter().any(|l| l.contains(w)) {
                if t.elapsed() > Duration::from_secs(90) {
                    return Err(format!("running, but never said \"{w}\""));
                }
                std::thread::sleep(Duration::from_secs(1));
                show();
            }
            println!("[found] {w}");
        }
        // Ask it who's on, like a game's server browser does
        let mut live = None;
        for _ in 0..8 {
            live = crate::query::of(&s, 700);
            if live.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let live = live.map(|l| format!("answers players on {}: \"{}\" {}/{} {}", l.port, l.name, l.players, l.max, l.map)).unwrap_or("no answer to a player query".into());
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
        Ok(format!("up in {up}s, ports {:?}, {how}, {ch} files to back up, {live}", open))
    })();
    show();
    if r.is_err() {
        if let Some(g) = crate::games::of(&s) {
            let b = crate::games::base_dir(&s, &g);
            let l: Vec<String> = std::fs::read_dir(&b).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).take(60).collect();
            println!("[files] {}", l.join(" | "));
            let mut dirs = vec![b.clone(), b.join(id), b.join("logs")];
            // Unreal games: <Project>/Saved/Logs
            dirs.extend(std::fs::read_dir(&b).into_iter().flatten().flatten().map(|e| e.path().join("Saved").join("Logs")));
            for d in dirs {
                for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if n.ends_with(".log") || n == "log.txt" {
                        let t = crate::util::read_string(&e.path()).unwrap_or_default();
                        let v: Vec<&str> = t.lines().collect();
                        println!("[{n}]\n{}", v[v.len().saturating_sub(25)..].join("\n"));
                    }
                }
            }
        }
    }
    if s.is_running() {
        s.kill();
        std::thread::sleep(Duration::from_secs(3));
    }
    println!("::endgroup::");
    let _ = std::fs::remove_dir_all(s.dir());
    r
}
