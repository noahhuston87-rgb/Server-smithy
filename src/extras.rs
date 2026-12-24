//! Mods, mod settings (config files), quick actions, diagnostics.

use crate::app::App;
use crate::json::Json;
use crate::server::{Server, Status};
use crate::util;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------- mods
pub fn mods(server: &Server, folder: &str) -> Result<Json, String> {
    let folder = if folder.is_empty() { "mods" } else { folder };
    if !["mods", "plugins", "resourcepacks", "datapacks"].contains(&folder) {
        return Err("unknown folder".into());
    }
    let dir = if folder == "datapacks" { server.world_dir().join("datapacks") } else { server.dir().join(folder) };
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            let l = f.to_lowercase();
            let on = l.ends_with(".jar") || l.ends_with(".zip");
            let off = l.ends_with(".jar.disabled") || l.ends_with(".zip.disabled");
            if !(on || off) || !e.path().is_file() {
                continue;
            }
            let base = f.trim_end_matches(".disabled");
            let name = base.rsplit_once('.').map(|x| x.0).unwrap_or(base).replace(['_', '-'], " ");
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            v.push(Json::obj().with("file", f.as_str()).with("name", name).with("on", on).with("size", util::human_size(size)));
        }
    }
    v.sort_by_key(|j| j.str_or("name", "").to_lowercase());
    let n_on = v.iter().filter(|j| j.bool_or("on", false)).count();
    Ok(Json::obj().with("mods", Json::Arr(v)).with("exists", dir.is_dir()).with("folder", folder).with("enabled", n_on))
}

pub fn toggle_mod(server: &Server, folder: &str, file: &str, on: bool) -> Result<(), String> {
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err("bad file".into());
    }
    if !["mods", "plugins", "resourcepacks", "datapacks"].contains(&folder) {
        return Err("unknown folder".into());
    }
    let dir = if folder == "datapacks" { server.world_dir().join("datapacks") } else { server.dir().join(folder) };
    let from = dir.join(file);
    let to = if on { dir.join(file.trim_end_matches(".disabled")) } else if file.ends_with(".disabled") { from.clone() } else { dir.join(format!("{}.disabled", file)) };
    if from == to {
        return Ok(());
    }
    std::fs::rename(&from, &to).map_err(|e| format!("{} (is the server running? Stop it first)", e))
}

// ---------------------------------------------------------------- mod settings
const CONFIG_DIRS: &[&str] = &["config", "defaultconfigs", "serverconfig", "kubejs/config"];
const CONFIG_EXT: &[&str] = &[".toml", ".cfg", ".json", ".json5", ".properties", ".yml", ".yaml", ".conf", ".txt", ".ini", ".snbt"];

fn client_only(rel: &str) -> bool {
    let l = rel.to_lowercase();
    ["-client.toml", "client.cfg", "_client.", "/client/", "jei", "journeymap", "xaero", "oculus", "iris", "sodium", "embeddium", "rubidium", "optifine", "ambientsounds", "sound_physics", "presencefootsteps", "controlling", "mousetweaks", "betterf3", "appleskin-client", "inventoryhud", "minimap"]
        .iter()
        .any(|x| l.contains(x))
}

fn config_roots(server: &Server) -> Vec<(String, PathBuf)> {
    let d = server.dir();
    let mut v: Vec<(String, PathBuf)> = CONFIG_DIRS.iter().map(|c| (c.to_string(), d.join(c))).collect();
    let w = server.world_name();
    v.push((format!("{}/serverconfig", w), d.join(&w).join("serverconfig")));
    v
}

/// Put a mod/plugin/pack file from this PC into a Minecraft server.
pub fn add_mod(server: &Server, folder: &str, src: &Path) -> Result<String, String> {
    if !["mods", "plugins", "resourcepacks", "datapacks"].contains(&folder) {
        return Err("unknown folder".into());
    }
    let name = src.file_name().ok_or("Pick a file")?.to_string_lossy().into_owned();
    let l = name.to_lowercase();
    let need = if folder == "mods" || folder == "plugins" { ".jar" } else { ".zip" };
    if !src.is_file() || !l.ends_with(need) {
        return Err(format!("{} takes {} files.", folder, need));
    }
    let dir = if folder == "datapacks" { server.world_dir().join("datapacks") } else { server.dir().join(folder) };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(dir.join(&name)); // it may share its data with a safety copy
    std::fs::copy(src, dir.join(&name)).map_err(|e| format!("Couldn't copy {}: {}", name, e))?;
    Ok(format!("Added {}. Restart the server to load it.", name))
}
pub fn remove_mod(server: &Server, folder: &str, file: &str) -> Result<(), String> {
    if !["mods", "plugins", "resourcepacks", "datapacks"].contains(&folder) || file.is_empty() || file.contains(['/', '\\', ':']) || file.contains("..") {
        return Err("bad name".into());
    }
    let dir = if folder == "datapacks" { server.world_dir().join("datapacks") } else { server.dir().join(folder) };
    let p = dir.join(file);
    if crate::appops::recycle(&p).is_ok() {
        return Ok(());
    }
    let to = server.root.join("removed-mods");
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    std::fs::rename(&p, to.join(format!("{} {}", crate::util::now_secs(), file))).map_err(|e| format!("Couldn't remove it ({}). Stop the server and try again.", e))
}

/// Text settings files of any other game: the ones it ships plus the ones it writes.
fn game_configs(server: &Server) -> Vec<String> {
    let dir = server.dir();
    let mut v: Vec<String> = vec![];
    if let Some(g) = crate::games::of(server) {
        for c in crate::games::arr(&g, "cfg") {
            let p = crate::games::cfg_path(server, &g, c);
            if let Ok(r) = p.strip_prefix(&dir) {
                if p.is_file() {
                    v.push(r.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    let ext = [".ini", ".cfg", ".conf", ".config", ".json", ".json5", ".xml", ".yaml", ".yml", ".toml", ".txt", ".lua", ".properties", ".sii"];
    for f in crate::games::changed_files(server) {
        let l = f.to_lowercase();
        let deep = f.matches('/').count() > 9;
        if ext.iter().any(|e| l.ends_with(e)) && !deep && !v.contains(&f) && !l.contains("/steamapps/") && !l.contains("license") && std::fs::metadata(dir.join(&f)).map(|m| m.len() < 2 << 20).unwrap_or(false) {
            v.push(f);
        }
        if v.len() > 1500 {
            break;
        }
    }
    v
}

pub fn configs(server: &Server, q: &str, hide_client: bool) -> Json {
    let dir = server.dir();
    if !server.is_mc() {
        let q = q.trim().to_lowercase();
        return Json::Arr(
            game_configs(server)
                .into_iter()
                .filter_map(|f| {
                    let hits = if q.is_empty() || f.to_lowercase().contains(&q) { 0 } else { util::read_string(&dir.join(&f)).unwrap_or_default().to_lowercase().matches(&q).count().max(0) };
                    if !q.is_empty() && hits == 0 && !f.to_lowercase().contains(&q) { None } else { Some(Json::obj().with("path", f).with("hits", hits as i64)) }
                })
                .collect(),
        );
    }
    let q = q.trim().to_lowercase();
    let mut out = vec![];
    for (_, root) in config_roots(server) {
        let mut files = vec![];
        util::walk_files(&root, &mut files);
        for f in files {
            let rel = f.strip_prefix(&dir).unwrap_or(&f).to_string_lossy().replace('\\', "/");
            let l = rel.to_lowercase();
            if !CONFIG_EXT.iter().any(|e| l.ends_with(e)) || l.ends_with(".smithy.bak") {
                continue;
            }
            if hide_client && client_only(&rel) {
                continue;
            }
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            if size > 2 << 20 {
                continue;
            }
            let mut hits = 0;
            if !q.is_empty() && !l.contains(&q) {
                let t = util::read_string(&f).unwrap_or_default().to_lowercase();
                hits = t.matches(&q).count();
                if hits == 0 {
                    continue;
                }
            }
            out.push(Json::obj().with("path", rel).with("hits", hits as i64));
        }
    }
    Json::Arr(out)
}

fn safe_config(server: &Server, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.replace('\\', "/");
    if rel.contains("..") || rel.starts_with('/') || rel.contains(':') {
        return Err("bad path".into());
    }
    if !server.is_mc() {
        return if game_configs(server).contains(&rel) { Ok(server.dir().join(rel)) } else { Err("not a config file".into()) };
    }
    let ok = config_roots(server).iter().any(|(r, _)| rel.starts_with(&format!("{}/", r)));
    if !ok {
        return Err("not a config file".into());
    }
    Ok(server.dir().join(rel))
}

pub fn read_config(server: &Server, rel: &str) -> Result<Json, String> {
    let p = safe_config(server, rel)?;
    let t = util::read_string(&p).ok_or("can't read that file")?;
    Ok(Json::obj().with("path", rel).with("text", t).with("has_backup", Path::new(&format!("{}.smithy.bak", p.display())).exists()))
}

pub fn write_config(server: &Server, rel: &str, text: &str) -> Result<(), String> {
    let p = safe_config(server, rel)?;
    let bak = PathBuf::from(format!("{}.smithy.bak", p.display()));
    if p.exists() && !bak.exists() {
        let _ = std::fs::copy(&p, &bak);
    }
    util::write_atomic(&p, text.as_bytes())
}

// ---------------------------------------------------------------- quick actions
pub const DEFAULT_QUICK: &str = "# QUICK ACTIONS - buttons that appear above each server's command line (and on the web panel).
# One per line:   Button label | step ; step ; ... | which servers (optional, * = all)
#
# Steps you can use:
#   cmd: <server command>     run a console command, e.g.  cmd: time set day
#   say: <message>            send a chat message to everyone
#   wait: <seconds>           pause before the next step
#   start / stop / restart / restart60 / backup
#   open: <folder or file>    open something inside the server folder, e.g.  open: logs
#   run: <program or .bat>    run a program on this PC (starts in the server folder)

Day | cmd: time set day | *
Clear weather | cmd: weather clear | *
Save world | cmd: save-all | *
Back up now | backup | *
";

pub fn quick_path(app: &App) -> PathBuf {
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        let p = d.join("quick-actions.txt");
        if p.exists() {
            return p;
        }
    }
    app.home.join("quick-actions.txt")
}

pub fn quick_text(app: &App) -> String {
    util::read_string(&quick_path(app)).unwrap_or_else(|| DEFAULT_QUICK.to_string())
}

pub fn quick_list(app: &App, server: &Server) -> Json {
    let name = server.name().to_lowercase();
    let mut v = vec![];
    for (i, l) in quick_text(app).lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = l.split('|').map(|x| x.trim()).collect();
        if parts.len() < 2 {
            continue;
        }
        let who = parts.get(2).copied().unwrap_or("*");
        if who != "*" && !who.is_empty() && !who.split(',').any(|w| w.trim().to_lowercase() == name) {
            continue;
        }
        // The stock buttons are Minecraft commands: other games get the ones that fit any server,
        // and any you made for them by name.
        if !server.is_mc() && who == "*" && parts[1].contains("cmd:") {
            continue;
        }
        v.push(Json::obj().with("line", i as i64).with("label", parts[0]).with("steps", parts[1]));
    }
    Json::Arr(v)
}

pub fn quick_run(app: &Arc<App>, server: &Arc<Server>, line: usize) -> Result<(), String> {
    let text = quick_text(app);
    let l = text.lines().nth(line).ok_or("no such action")?.to_string();
    let steps = l.split('|').nth(1).ok_or("no steps")?.to_string();
    let s = server.clone();
    std::thread::spawn(move || {
        for step in steps.split(';') {
            let step = step.trim();
            let (k, v) = step.split_once(':').map(|(a, b)| (a.trim().to_lowercase(), b.trim().to_string())).unwrap_or((step.to_lowercase(), String::new()));
            match k.as_str() {
                "cmd" => {
                    s.push_line(format!("> {}", v));
                    s.send(&v);
                }
                "say" => {
                    s.send(&format!("say {}", v));
                }
                "wait" => std::thread::sleep(Duration::from_secs_f64(v.parse::<f64>().unwrap_or(1.0).clamp(0.0, 3600.0))),
                "start" => {
                    if let Err(e) = s.start() {
                        s.note(&format!("Quick action: {}", e));
                    }
                }
                "stop" => s.stop(),
                "restart" => s.restart(),
                "restart60" => {
                    s.send("say Server restarting in 60 seconds!");
                    std::thread::sleep(Duration::from_secs(50));
                    s.send("say Server restarting in 10 seconds!");
                    std::thread::sleep(Duration::from_secs(10));
                    s.restart();
                }
                "backup" => {
                    let extras = s.p().get("backup").map(|b| b.bool_or("extras", true)).unwrap_or(true);
                    if let Err(e) = crate::backups::create(&s, "manual", extras) {
                        s.note(&format!("Backup failed: {}", e));
                    }
                }
                "open" => {
                    if !v.contains("..") {
                        crate::web::open_path(&s.dir().join(&v).to_string_lossy());
                    }
                }
                "run" => {
                    let mut c = if cfg!(windows) {
                        let mut c = std::process::Command::new("cmd");
                        c.arg("/c").arg(&v);
                        c
                    } else {
                        let mut c = std::process::Command::new("sh");
                        c.arg("-c").arg(&v);
                        c
                    };
                    let _ = c.current_dir(s.dir()).spawn();
                }
                "" => {}
                other => s.note(&format!("Quick action: unknown step '{}'", other)),
            }
        }
    });
    Ok(())
}

// ---------------------------------------------------------------- diagnostics
static DISK_CACHE: std::sync::Mutex<Vec<(String, i64, Option<i64>)>> = std::sync::Mutex::new(Vec::new());

fn disk_free_cached(p: &Path) -> Option<i64> {
    let key = p.to_string_lossy().chars().take(3).collect::<String>();
    let now = util::now_secs();
    if let Some(e) = DISK_CACHE.lock().unwrap().iter().find(|e| e.0 == key && now - e.1 < 60) {
        return e.2;
    }
    let v = crate::sys::disk_free_mb(p);
    let mut c = DISK_CACHE.lock().unwrap();
    c.retain(|e| e.0 != key);
    c.push((key, now, v));
    v
}

fn newest_crash(dir: &Path) -> Option<(String, i64)> {
    let rd = std::fs::read_dir(dir.join("crash-reports")).ok()?;
    rd.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), util::mtime_secs(&e.path()))).max_by_key(|x| x.1)
}

/// Health checks for games other than Minecraft.
fn diagnostics_game(server: &Server) -> Json {
    let mut checks: Vec<Json> = vec![];
    let mut add = |level: &str, title: String, detail: String| checks.push(Json::obj().with("level", level).with("ok", level == "ok").with("title", title).with("detail", detail));
    let dir = server.dir();
    let p = server.p();
    if crate::games::installed(server) {
        let t = p.i64_or("installed_at", 0);
        add("ok", "Server installed".into(), if t > 0 { format!("Last updated {}", ago_words(util::now_secs() - t)) } else { String::new() });
    } else if p.bool_or("needs_login", false) {
        add("bad", "Needs a Steam sign-in".into(), "Steam only gives this server to accounts that own the game. Sign in to Steam, then press Update.".into());
    } else {
        add("bad", "Not installed".into(), "Press Install at the top of the server's page.".into());
    }
    let mut taken = false;
    if !server.is_running() {
        for x in server.all_ports() {
            if x.proto != "tcp" && !crate::sys::udp_free(x.port) || x.proto != "udp" && !crate::sys::port_free(x.port) {
                taken = true;
                add("bad", format!("Port {} is taken", x.port), format!("Another program (or another server) is using it for \"{}\". Change it on the Launch tab.", x.name));
            }
        }
    }
    if !taken {
        add("ok", format!("Port {}{}", server.port(), if server.is_running() { "" } else { " free" }), String::new());
    }
    if let Some(free) = disk_free_cached(&dir) {
        add(if free < 10 * 1024 { "warn" } else { "ok" }, if free < 10 * 1024 { "Low disk space".into() } else { "Disk space".into() }, format!("{:.0} GB free", free as f64 / 1024.0));
    }
    backup_check(server, &mut add);
    if let Some(m) = server.rt.lock().unwrap().last_exit.filter(|_| true).and_then(crate::doctor::exit_meaning) {
        add("warn", "Last stop wasn't clean".into(), m.into());
    }
    let (_, lines) = server.console_since(0);
    let mut errors: Vec<Json> = lines.iter().rev().filter(|l| { let u = l.to_lowercase(); (u.contains("error") || u.contains("exception") || u.contains("fatal")) && !u.contains("0 error") }).take(40).map(|l| Json::from(l.as_str())).collect();
    errors.reverse();
    let worst = if checks.iter().any(|c| c.str_or("level", "") == "bad") { "bad" } else if checks.iter().any(|c| c.str_or("level", "") == "warn") { "warn" } else { "ok" };
    Json::obj().with("id", server.id.clone()).with("name", server.name()).with("game", server.game_name()).with("mc_version", "").with("status", server.status().as_str()).with("worst", worst).with("checks", Json::Arr(checks)).with("crash", Json::Null).with("errors", Json::Arr(errors))
}

/// Is the chosen backup folder there, with room left?
fn backup_folder_check(server: &Server, add: &mut dyn FnMut(&str, String, String)) {
    if let Some(m) = server.backup_base_missing() {
        return add("warn", "Backup drive not found".into(), format!("{} can't be reached. Backups are saved on the main drive until it's back.", m.display()));
    }
    if server.backup_base.lock().unwrap().0.is_some() {
        let d = server.backups_dir();
        if let Some(free) = disk_free_cached(d.parent().unwrap_or(&d)).filter(|f| *f < 10 * 1024) {
            add("warn", "Backup drive is nearly full".into(), format!("{:.1} GB free", free as f64 / 1024.0));
        }
    }
}

fn backup_check(server: &Server, add: &mut dyn FnMut(&str, String, String)) {
    backup_folder_check(server, add);
    let bl = crate::backups::list(server);
    let bks = bl.get("backups").and_then(|b| b.as_arr()).cloned().unwrap_or_default();
    match bks.first() {
        Some(b) => {
            let age = util::now_secs() - b.i64_or("time", 0);
            add(if age > 3 * 86400 { "warn" } else { "ok" }, format!("Last backup {}", ago_words(age)), format!("{} backups, {}", bks.len(), bl.str_or("total_text", "")));
        }
        None => add("warn", "No backups yet".into(), "Turn on automatic backups on the Backups page.".into()),
    }
}

pub fn diagnostics(server: &Server) -> Json {
    if !server.is_mc() {
        return diagnostics_game(server);
    }
    let dir = server.dir();
    let p = server.p();
    let mut checks: Vec<Json> = vec![];
    let mut add = |level: &str, title: String, detail: String| checks.push(Json::obj().with("level", level).with("ok", level == "ok").with("title", title).with("detail", detail));
    if !dir.is_dir() {
        add("bad", "Server folder missing".into(), dir.to_string_lossy().into_owned());
    }
    // Java
    let mc = server.mc_version();
    let java = crate::jars::resolve_java(&p.str_or("java", "auto"), &mc);
    let jv = crate::jars::java_version(&java);
    let need = if mc.is_empty() { 0 } else { crate::jars::java_needed(&mc) };
    match &jv {
        None => add("bad", "No Java found".into(), format!("Open the Java page in the sidebar and click Download Java {}.", if need > 0 { need } else { 17 })),
        Some(v) => {
            let major = crate::jars::java_major(v);
            if need > 0 && major != need && !(need > 8 && major > need) {
                add("bad", format!("Wrong Java ({})", major), format!("Minecraft {} needs Java {}. Pick it on the Launch & RAM tab or download it on the Java page.", mc, need));
            } else {
                add("ok", format!("Java {}", major), java.clone());
            }
        }
    }
    // RAM
    let total = crate::sys::total_ram_mb();
    let maxr = p.i64_or("max_ram_mb", 4096);
    if total > 0 && maxr > total - 3072 {
        add("bad", "Too much RAM assigned".into(), format!("Max {:.1} GB of {:.1} GB in this PC. Leave 3-4 GB for Windows.", maxr as f64 / 1024.0, total as f64 / 1024.0));
    } else if total > 0 {
        add("ok", "RAM".into(), format!("{:.1} GB max of {:.1} GB in this PC", maxr as f64 / 1024.0, total as f64 / 1024.0));
    }
    // EULA
    let eula = util::read_string(&dir.join("eula.txt")).map(|t| t.lines().any(|l| l.trim().eq_ignore_ascii_case("eula=true"))).unwrap_or(false);
    if eula {
        add("ok", "EULA accepted".into(), String::new());
    } else {
        add("bad", "EULA not accepted".into(), "Press Start and accept it when asked.".into());
    }
    // Launch
    let lt = p.str_or("launch_type", "auto");
    let det = crate::jars::detect_server(&dir);
    if lt == "script" {
        let sc = p.str_or("jar", "run.bat");
        if dir.join(&sc).exists() {
            add("ok", "Start script found".into(), sc);
        } else {
            add("bad", "Start script missing".into(), format!("{} isn't in the server folder", sc));
        }
    } else if let Some(j) = det.get("jar").and_then(|j| j.as_str()) {
        add("ok", "Server jar found".into(), j.to_string());
    } else if let Some(a) = det.get("args_file").and_then(|j| j.as_str()) {
        add("ok", "Forge/NeoForge install found".into(), a.to_string());
    } else {
        add("bad", "No server jar".into(), "Press Add missing mod loader below.".into());
    }
    // Port
    let port = server.port();
    if server.is_running() {
        add("ok", format!("Port {}", port), "in use by this server".into());
    } else if crate::sys::port_free(port) {
        add("ok", format!("Port {} free", port), String::new());
    } else {
        add("bad", format!("Port {} is taken", port), "Another program (or another server) is using it. Change it on the Launch & RAM tab.".into());
    }
    // Disk
    if let Some(free) = disk_free_cached(&dir) {
        if free < 5 * 1024 {
            add("warn", "Low disk space".into(), format!("{:.1} GB free", free as f64 / 1024.0));
        } else {
            add("ok", "Disk space".into(), format!("{:.0} GB free", free as f64 / 1024.0));
        }
    }
    // Backups
    backup_folder_check(server, &mut add);
    let bl = crate::backups::list(server);
    let bks = bl.get("backups").and_then(|b| b.as_arr()).cloned().unwrap_or_default();
    match bks.first() {
        Some(b) => {
            let age = util::now_secs() - b.i64_or("time", 0);
            let lvl = if age > 3 * 86400 { "warn" } else { "ok" };
            add(lvl, format!("Last backup {}", ago_words(age)), format!("{} backups, {}", bks.len(), bl.str_or("total_text", "")));
        }
        None => add("warn", "No backups yet".into(), if p.get("backup").map(|b| b.bool_or("enabled", false)).unwrap_or(false) { "The first automatic backup runs after the server has been running a while.".into() } else { "Turn on automatic backups on the Backups page.".into() }),
    }
    // Crashes
    let crash = newest_crash(&dir);
    if let Some((f, t)) = &crash {
        if util::now_secs() - t < 86400 {
            add("warn", "Crashed recently".into(), format!("{} ({})", f, ago_words(util::now_secs() - t)));
        }
    }
    let mut errors = vec![];
    if let Some(t) = util::read_string(&dir.join("logs").join("latest.log")) {
        let lines: Vec<&str> = t.lines().filter(|l| l.contains("/ERROR]") || l.contains("/FATAL]") || l.contains("ERROR]:") || l.contains("Exception")).collect();
        for l in lines.iter().rev().take(60).rev() {
            errors.push(Json::from(*l));
        }
    }
    let worst = if checks.iter().any(|c| c.str_or("level", "") == "bad") { "bad" } else if checks.iter().any(|c| c.str_or("level", "") == "warn") { "warn" } else { "ok" };
    Json::obj()
        .with("id", server.id.clone())
        .with("name", server.name())
        .with("mc_version", mc)
        .with("minecraft", true)
        .with("game", server.game_name())
        .with("status", server.status().as_str())
        .with("worst", worst)
        .with("checks", Json::Arr(checks))
        .with("crash", crash.map(|c| c.0))
        .with("errors", Json::Arr(errors))
}

fn ago_words(secs: i64) -> String {
    if secs < 60 { "just now".into() } else if secs < 3600 { format!("{} min ago", secs / 60) } else if secs < 86400 { format!("{} h {} min ago", secs / 3600, secs % 3600 / 60) } else { format!("{} day{} ago", secs / 86400, if secs < 172800 { "" } else { "s" }) }
}

pub fn diagnostics_all(app: &App) -> Json {
    Json::Arr(app.list().iter().map(|s| diagnostics(s)).collect())
}

/// Text report about one server for Ask Claude.
fn report(server: &Server) -> String {
    let d = diagnostics(server);
    let p = server.p();
    let mut r = format!(
        "Server: {}\nGame: {}\nMinecraft: {}  Loader: {}  Launch: {} ({})\nRAM: {}-{} MB  Java args: {}\nStatus: {}  Last exit code: {:?}\n\nChecks:\n",
        server.name(),
        server.game_name(),
        server.mc_version(),
        p.str_or("loader", "?"),
        p.str_or("launch_type", "auto"),
        p.str_or("jar", ""),
        p.i64_or("min_ram_mb", 0),
        p.i64_or("max_ram_mb", 0),
        p.str_or("jvm_args", ""),
        server.status().as_str(),
        server.rt.lock().unwrap().last_exit
    );
    for c in d.get("checks").and_then(|c| c.as_arr()).cloned().unwrap_or_default() {
        r.push_str(&format!("- [{}] {} {}\n", c.str_or("level", ""), c.str_or("title", ""), c.str_or("detail", "")));
    }
    let mods = mods(server, "mods").ok().and_then(|m| m.get("mods").and_then(|x| x.as_arr()).map(|a| a.iter().filter(|j| j.bool_or("on", false)).map(|j| j.str_or("file", "")).collect::<Vec<_>>()));
    if let Some(m) = mods {
        if !m.is_empty() {
            r.push_str(&format!("\nMods ({}): {}\n", m.len(), m.join(", ").chars().take(6000).collect::<String>()));
        }
    }
    let (_, lines) = server.console_since(0);
    let tail: Vec<String> = lines.iter().rev().take(150).rev().map(|l| l.chars().take(400).collect()).collect();
    r.push_str(&format!("\nLast console lines:\n{}\n", tail.join("\n")));
    if let Some(c) = d.get("crash").and_then(|c| c.as_str()) {
        if let Some(t) = util::read_string(&server.dir().join("crash-reports").join(c)) {
            r.push_str(&format!("\nNewest crash report ({}):\n{}\n", c, t.lines().take(120).collect::<Vec<_>>().join("\n")));
        }
    }
    r
}

pub fn ask_claude(app: &App, server: &Server, question: &str) -> Result<String, String> {
    let key = app.setting("anthropic_api_key").as_str().unwrap_or("").trim().to_string();
    if key.is_empty() {
        return Err("NO_KEY".into());
    }
    let model = app.setting("claude_model").as_str().filter(|m| !m.trim().is_empty()).unwrap_or("claude-sonnet-5-5").trim().to_string();
    let system = "You are an expert game server administrator helping someone run game servers (Minecraft and about 200 others) on a Windows PC with an app called Server Smithy. The report names the game. Servers for games other than Minecraft have tabs: Console, Launch (ports, start options, Update, Repair), Settings, Mods, Config files, Restarts. Minecraft servers have tabs: Console, Launch & RAM (Java, RAM, launch type, server jar), Restarts, Mods (turn mods on/off), Mod Settings (config files), Game Rules, Players, Settings (server.properties), plus Backups, Diagnostics and Java pages in the sidebar. Explain in plain, friendly English for a non-expert, point to exact buttons in the app, keep it short, and give the single most likely fix first.";
    let q = if question.trim().is_empty() { "What's wrong with this server and how do I fix it?" } else { question.trim() };
    let content = format!("{}\n\nDiagnostic report:\n{}", q, report(server));
    let body = Json::obj()
        .with("model", model.clone())
        .with("max_tokens", 1500)
        .with("system", system)
        .with("messages", Json::Arr(vec![Json::obj().with("role", "user").with("content", content)]));
    let tmp = std::env::temp_dir().join(format!("smithy-claude-{}.json", util::now_ms()));
    let hdr = std::env::temp_dir().join(format!("smithy-claude-{}.hdr", util::now_ms()));
    std::fs::write(&tmp, body.to_string()).map_err(|e| e.to_string())?;
    std::fs::write(&hdr, format!("x-api-key: {}\nanthropic-version: 2023-06-01\ncontent-type: application/json\n", key)).map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new("curl");
    c.args(["-sS", "--max-time", "120", "-H"]).arg(format!("@{}", hdr.display())).arg("--data-binary").arg(format!("@{}", tmp.display())).arg("https://api.anthropic.com/v1/messages");
    crate::server::hide_window(&mut c);
    let out = c.output();
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&hdr);
    let o = out.map_err(|e| format!("Couldn't run curl: {}", e))?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let j = Json::parse(&text).map_err(|_| format!("Couldn't reach Claude: {}", String::from_utf8_lossy(&o.stderr).trim()))?;
    if let Some(e) = j.get("error") {
        let msg = e.str_or("message", "");
        let ty = e.str_or("type", "");
        return Err(if ty == "authentication_error" {
            "The Claude API key was rejected. Check it at platform.claude.com/settings/keys.".into()
        } else if msg.to_lowercase().contains("credit") {
            "Your Claude API account has no credit. Add some at platform.claude.com (billing).".into()
        } else if ty == "not_found_error" {
            format!("The model \"{}\" wasn't found. Try another model name in Settings.", model)
        } else {
            format!("Claude: {}", msg)
        });
    }
    let txt: String = j
        .get("content")
        .and_then(|c| c.as_arr())
        .map(|a| a.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    if txt.is_empty() {
        return Err("(Claude returned no text)".into());
    }
    Ok(txt)
}

/// Every 10 s: how much memory each running server uses.
pub fn memory_sampler(app: Arc<App>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        let running: Vec<(Arc<Server>, u32)> = app.list().into_iter().filter_map(|s| {
            let pid = s.rt.lock().unwrap().pid;
            if pid > 0 { Some((s, pid)) } else { None }
        }).collect();
        if running.is_empty() {
            continue;
        }
        let pids: Vec<u32> = running.iter().map(|x| x.1).collect();
        let m = crate::sys::process_mem_mb(&pids);
        for (s, pid) in running {
            if let Some(v) = m.get(&pid) {
                let mut rt = s.rt.lock().unwrap();
                if rt.pid == pid {
                    rt.mem_mb = *v;
                }
            }
        }
    });
}

pub fn crash_report(server: &Server, file: &str) -> Result<String, String> {
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err("bad file".into());
    }
    util::read_string(&server.dir().join("crash-reports").join(file)).ok_or("not found".into())
}

/// Background: restart warnings / scheduled restarts.
pub fn restart_scheduler(app: Arc<App>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        for s in app.list() {
            if s.status() == Status::Running {
                s.restart_tick();
                crate::sleep::tick(&s);
            }
        }
    });
}

// ---------------------------------------------------------------- spawns (bukkit.yml / spigot.yml)
/// Find the line of a nested YAML key like ["spawn-limits","monsters"].
fn yaml_line(lines: &[String], path: &[&str]) -> Option<usize> {
    let mut start = 0;
    let mut end = lines.len();
    let mut parent_indent: i64 = -1;
    let mut found = None;
    for seg in path {
        found = None;
        for (i, l) in lines.iter().enumerate().take(end).skip(start) {
            let t = l.trim_start();
            if t.starts_with('#') || t.is_empty() {
                continue;
            }
            let ind = (l.len() - t.len()) as i64;
            if ind <= parent_indent {
                break;
            }
            let key = t.split(':').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"');
            if key == *seg && t.contains(':') {
                found = Some(i);
                parent_indent = ind;
                start = i + 1;
                end = lines.len();
                break;
            }
        }
        found?;
    }
    found
}

fn yaml_get(text: &str, path: &[&str]) -> Option<String> {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let i = yaml_line(&lines, path)?;
    let v = lines[i].splitn(2, ':').nth(1)?.trim();
    let v = v.split(" #").next().unwrap_or(v).trim();
    if v.is_empty() { None } else { Some(v.trim_matches(|c| c == '\'' || c == '"').to_string()) }
}

fn yaml_set(text: &str, path: &[&str], value: &str) -> Option<String> {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let i = yaml_line(&lines, path)?;
    let l = &lines[i];
    let ind = l.len() - l.trim_start().len();
    let key = l.trim_start().split(':').next().unwrap_or("").to_string();
    lines[i] = format!("{}{}: {}", " ".repeat(ind), key, value);
    let mut out = lines.join(nl);
    out.push_str(nl);
    Some(out)
}

const SPAWN_KEYS: &[(&str, &str, &str)] = &[
    ("bukkit.yml", "spawn-limits.monsters", "Monsters per player (default 70)"),
    ("bukkit.yml", "spawn-limits.animals", "Animals per player (default 10)"),
    ("bukkit.yml", "spawn-limits.water-animals", "Water animals (default 5)"),
    ("bukkit.yml", "spawn-limits.water-ambient", "Fish (default 20)"),
    ("bukkit.yml", "spawn-limits.ambient", "Bats (default 15)"),
    ("bukkit.yml", "ticks-per.monster-spawns", "Ticks between monster spawns (default 1)"),
    ("bukkit.yml", "ticks-per.animal-spawns", "Ticks between animal spawns (default 400)"),
    ("spigot.yml", "world-settings.default.mob-spawn-range", "Mob spawn range in chunks (default 8)"),
    ("spigot.yml", "world-settings.default.item-despawn-rate", "Item despawn time in ticks (default 6000 = 5 min)"),
    ("spigot.yml", "world-settings.default.entity-activation-range.monsters", "Monster activation range (default 32)"),
    ("spigot.yml", "world-settings.default.entity-activation-range.animals", "Animal activation range (default 32)"),
];

pub fn spawns(server: &Server) -> Json {
    let dir = server.dir();
    let props = server.props();
    let mut pv = vec![];
    for k in ["spawn-monsters", "spawn-animals", "spawn-npcs"] {
        if let Some(v) = props.get(k) {
            pv.push(Json::obj().with("key", k).with("value", v));
        }
    }
    let mut yv = vec![];
    for (f, k, d) in SPAWN_KEYS {
        if let Some(t) = util::read_string(&dir.join(f)) {
            let path: Vec<&str> = k.split('.').collect();
            if let Some(v) = yaml_get(&t, &path) {
                yv.push(Json::obj().with("file", *f).with("key", *k).with("desc", *d).with("value", v));
            }
        }
    }
    Json::obj().with("props", Json::Arr(pv)).with("yaml", Json::Arr(yv)).with("has_bukkit", dir.join("bukkit.yml").exists() || dir.join("spigot.yml").exists())
}

pub fn set_spawn(server: &Server, file: &str, key: &str, value: &str) -> Result<(), String> {
    if !SPAWN_KEYS.iter().any(|(f, k, _)| *f == file && *k == key) {
        return Err("unknown setting".into());
    }
    let v = value.trim();
    if v.parse::<f64>().is_err() {
        return Err("enter a number".into());
    }
    let p = server.dir().join(file);
    let t = util::read_string(&p).ok_or("file not found")?;
    let path: Vec<&str> = key.split('.').collect();
    let n = yaml_set(&t, &path, v).ok_or("setting not found in the file")?;
    let bak = p.with_extension("yml.smithy.bak");
    if !bak.exists() {
        let _ = std::fs::copy(&p, &bak);
    }
    util::write_atomic(&p, n.as_bytes())
}

#[cfg(test)]
mod yaml_tests {
    #[test]
    fn yaml() {
        let t = "settings:\n  x: 1\nspawn-limits:\n  monsters: 70\n  animals: 10 # comment\nworld-settings:\n  default:\n    mob-spawn-range: 8\n";
        assert_eq!(super::yaml_get(t, &["spawn-limits", "animals"]).as_deref(), Some("10"));
        assert_eq!(super::yaml_get(t, &["world-settings", "default", "mob-spawn-range"]).as_deref(), Some("8"));
        let n = super::yaml_set(t, &["spawn-limits", "monsters"], "40").unwrap();
        assert!(n.contains("  monsters: 40\n") && n.contains("animals: 10 # comment"));
        assert!(super::yaml_get(t, &["settings", "monsters"]).is_none());
    }
}
