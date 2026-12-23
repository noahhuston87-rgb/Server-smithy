//! World backups: create, list, restore, delete, keep-forever, retention, schedule.

use crate::app::App;
use crate::json::Json;
use crate::server::{Server, Status};
use crate::util;
use crate::zip::{ZipReader, ZipWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const EXTRA_DIRS: &[&str] = &["config", "defaultconfigs", "serverconfig", "kubejs", "scripts", "plugins"];

fn world_dirs(server: &Server) -> Vec<String> {
    let dir = server.dir();
    let level = server.world_name();
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            if p.is_dir() && (n == level || (n.starts_with(&format!("{}_", level)) && (p.join("level.dat").exists() || p.join("DIM-1").exists() || p.join("DIM1").exists() || p.join("region").exists()))) {
                out.push(n);
            }
        }
    }
    out.sort();
    out
}

fn extra_files(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let l = n.to_lowercase();
            if e.path().is_file() && [".json", ".properties", ".txt", ".yml", ".yaml", ".toml"].iter().any(|x| l.ends_with(x)) && !l.starts_with(".") {
                out.push(n);
            }
        }
    }
    out
}

pub fn list(server: &Server) -> Json {
    let bd = server.backups_dir();
    let mut v: Vec<Json> = vec![];
    if let Ok(rd) = std::fs::read_dir(&bd) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.to_lowercase().ends_with(".zip") {
                continue;
            }
            let p = e.path();
            let size = p.metadata().map(|m| m.len()).unwrap_or(0);
            let kind = if n.contains("pre-restore") { "pre-restore" } else if n.contains(" before-mods") { "before-mods" } else if n.contains(" before-update") { "before-update" } else if n.contains(" auto") { "auto" } else { "manual" };
            v.push(
                Json::obj()
                    .with("file", n.clone())
                    .with("time", util::mtime_secs(&p))
                    .with("size", size)
                    .with("size_text", util::human_size(size))
                    .with("kind", kind)
                    .with("keep", keep_path(&p).exists()),
            );
        }
    }
    v.sort_by_key(|j| -j.i64_or("time", 0));
    let total: u64 = v.iter().map(|j| j.i64_or("size", 0) as u64).sum();
    let rt = server.rt.lock().unwrap();
    Json::obj()
        .with("backups", Json::Arr(v))
        .with("total_text", util::human_size(total))
        .with("running", rt.backup_running)
        .with("progress", rt.backup_progress.clone())
        .with("last_auto", rt.last_auto_backup)
}

fn keep_path(p: &Path) -> PathBuf {
    PathBuf::from(format!("{}.keep", p.display()))
}

pub fn set_keep(server: &Server, file: &str, keep: bool) -> Result<(), String> {
    let p = safe_backup(server, file)?;
    let k = keep_path(&p);
    if keep {
        std::fs::write(&k, b"keep forever").map_err(|e| e.to_string())
    } else {
        let _ = std::fs::remove_file(&k);
        Ok(())
    }
}

fn safe_backup(server: &Server, file: &str) -> Result<PathBuf, String> {
    if file.contains('/') || file.contains('\\') || file.contains("..") || !file.ends_with(".zip") {
        return Err("bad backup name".into());
    }
    let p = server.backups_dir().join(file);
    if !p.exists() {
        return Err("backup not found".into());
    }
    Ok(p)
}

pub fn delete(server: &Server, file: &str) -> Result<(), String> {
    let p = safe_backup(server, file)?;
    std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(keep_path(&p));
    let _ = std::fs::remove_dir_all(crate::modhub::undo_dir(server, file));
    Ok(())
}

/// A copy from before a game update, unless nothing was played since the last one.
pub fn before_update(s: &Arc<Server>) {
    let p = s.p();
    if !p.get("backup").map(|b| b.bool_or("safety", true)).unwrap_or(true) || p.i64_or("last_start", 0) <= p.i64_or("update_saved", 0) {
        return;
    }
    s.set_progress("Backing up before the update", -1.0);
    match create(s, "before-update", true) {
        Ok(_) => {
            s.profile.lock().unwrap().set("update_saved", util::now_secs());
            s.save_profile();
        }
        Err(e) if e.contains("start the server once") => {}
        Err(e) => s.note(&format!("Couldn't back up before the update: {}", e)),
    }
}

/// Make a backup now (blocking). kind: "manual" | "auto" | "pre-restore"
pub fn create(server: &Arc<Server>, kind: &str, extras: bool) -> Result<String, String> {
    {
        let mut rt = server.rt.lock().unwrap();
        if rt.backup_running {
            return Err("A backup is already running".into());
        }
        rt.backup_running = true;
        rt.backup_progress = "Saving...".into();
    }
    let r = create_inner(server, kind, extras);
    {
        let mut rt = server.rt.lock().unwrap();
        rt.backup_running = false;
        rt.backup_progress.clear();
    }
    if r.is_ok() {
        cleanup(server);
    }
    r
}

fn create_inner(server: &Arc<Server>, kind: &str, extras: bool) -> Result<String, String> {
    if !server.is_mc() {
        return create_game(server, kind);
    }
    let dir = server.dir();
    let worlds = world_dirs(server);
    if worlds.is_empty() {
        return Err("No world folder yet (start the server once first).".into());
    }
    let live = server.status() == Status::Running;
    if live {
        server.send("save-off");
        let ok = server.send_wait("save-all flush", |m| m.contains("Saved the game") || m.contains("Saved the world"), 120_000);
        if ok.is_none() {
            server.note("Save didn't confirm within 2 minutes; backing up anyway.");
        }
    }
    let bd = server.backups_dir();
    std::fs::create_dir_all(&bd).map_err(|e| e.to_string())?;
    let name = format!("{} {}.zip", util::stamp(util::now_secs()), kind);
    let path = bd.join(&name);
    let tmp = bd.join(format!(".{}.partial", name));
    let res = (|| -> Result<u64, String> {
        let mut files: Vec<PathBuf> = Vec::new();
        for w in &worlds {
            util::walk_files(&dir.join(w), &mut files);
        }
        if extras {
            for d in EXTRA_DIRS {
                let p = dir.join(d);
                if p.is_dir() {
                    util::walk_files(&p, &mut files);
                }
            }
            for f in extra_files(&dir) {
                files.push(dir.join(f));
            }
        }
        let mut z = ZipWriter::create(&tmp)?;
        let n = files.len();
        let mut skipped = 0;
        for (i, f) in files.iter().enumerate() {
            let rel = f.strip_prefix(&dir).unwrap_or(f).to_string_lossy().replace('\\', "/");
            if rel.ends_with("session.lock") {
                continue;
            }
            if i % 50 == 0 {
                server.rt.lock().unwrap().backup_progress = format!("Backing up {} of {} files", i, n);
            }
            if let Err(e) = z.add_file(&rel, f) {
                skipped += 1;
                server.note(&format!("Backup skipped {}: {}", rel, e));
            }
        }
        let size = z.finish()?;
        if skipped > 0 {
            server.note(&format!("{} files couldn't be read and were skipped.", skipped));
        }
        Ok(size)
    })();
    if live {
        server.send("save-on");
    }
    match res {
        Ok(size) => {
            std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
            server.note(&format!("Backup saved: {} ({})", name, util::human_size(size)));
            Ok(name)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Other games: everything the game and the user added or changed since the install
/// (saves, settings, mods) - never the game's own files.
fn create_game(server: &Arc<Server>, kind: &str) -> Result<String, String> {
    let dir = server.dir();
    let files = crate::games::changed_files(server);
    if files.is_empty() {
        return Err("Nothing to back up yet (start the server once first).".into());
    }
    if server.status() == Status::Running {
        if let Some(c) = crate::games::save_command(&server.game()) {
            server.send(c);
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    let bd = server.backups_dir();
    std::fs::create_dir_all(&bd).map_err(|e| e.to_string())?;
    let name = format!("{} {}.zip", util::stamp(util::now_secs()), kind);
    let tmp = bd.join(format!(".{}.partial", name));
    let res = (|| -> Result<(u64, usize), String> {
        let mut z = ZipWriter::create(&tmp)?;
        let mut skipped = 0;
        for (i, rel) in files.iter().enumerate() {
            if i % 25 == 0 {
                server.rt.lock().unwrap().backup_progress = format!("Backing up {} of {} files", i, files.len());
            }
            if let Err(e) = z.add_file(rel, &dir.join(rel)) {
                skipped += 1;
                if skipped <= 5 {
                    server.note(&format!("Backup skipped {}: {}", rel, e));
                }
            }
        }
        if skipped == files.len() {
            return Err("none of the files could be read".into());
        }
        Ok((z.finish()?, skipped))
    })();
    match res {
        Ok((size, skipped)) => {
            std::fs::rename(&tmp, bd.join(&name)).map_err(|e| e.to_string())?;
            server.note(&format!("Backup saved: {} ({}, {} files{})", name, util::human_size(size), files.len() - skipped, if skipped > 0 { format!("; {} were locked by the game - stop the server for a complete backup", skipped) } else { String::new() }));
            Ok(name)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn restore_game(server: &Arc<Server>, file: &str) -> Result<String, String> {
    let p = safe_backup(server, file)?;
    let mut z = ZipReader::open(&p)?;
    let old = crate::games::changed_files(server);
    if !old.is_empty() {
        server.note("Making a pre-restore backup of what's there now first...");
        create(server, "pre-restore", true)?;
    }
    server.rt.lock().unwrap().backup_running = true;
    let dir = server.dir();
    let r = (|| -> Result<usize, String> {
        let entries: Vec<_> = z.entries.iter().filter(|e| !e.name.ends_with('/') && !e.name.split('/').any(|x| x == "..") && !e.name.starts_with('/') && !e.name.contains(':')).cloned().collect();
        for f in &old {
            let _ = std::fs::remove_file(dir.join(f));
        }
        for (i, e) in entries.iter().enumerate() {
            if i % 25 == 0 {
                server.rt.lock().unwrap().backup_progress = format!("Restoring {} of {} files", i, entries.len());
            }
            z.extract_to(e, &dir.join(&e.name))?;
        }
        Ok(entries.len())
    })();
    {
        let mut rt = server.rt.lock().unwrap();
        rt.backup_running = false;
        rt.backup_progress.clear();
    }
    let msg = format!("Restored {} files from {}", r?, file);
    server.note(&msg);
    Ok(msg)
}

pub fn restore(server: &Arc<Server>, file: &str, with_settings: bool) -> Result<String, String> {
    if server.is_running() {
        return Err("Stop the server before restoring a backup.".into());
    }
    if !server.is_mc() {
        return restore_game(server, file);
    }
    let p = safe_backup(server, file)?;
    let mut z = ZipReader::open(&p)?;
    // pre-restore backup of what's there now
    if !world_dirs(server).is_empty() {
        server.note("Making a pre-restore backup of the current world first...");
        create(server, "pre-restore", true)?;
    }
    server.rt.lock().unwrap().backup_running = true;
    let dir = server.dir();
    let r = (|| -> Result<usize, String> {
        let tops: Vec<String> = {
            let mut t: Vec<String> = z.entries.iter().filter_map(|e| e.name.split('/').next().map(|s| s.to_string())).collect();
            t.sort();
            t.dedup();
            t
        };
        // remove world folders that the backup contains
        for t in &tops {
            let tp = dir.join(t);
            if tp.is_dir() && (z.entries.iter().any(|e| e.name == format!("{}/level.dat", t)) || t.starts_with(&server.world_name())) {
                std::fs::remove_dir_all(&tp).map_err(|e| format!("couldn't clear {}: {}", t, e))?;
            }
        }
        let is_world = |name: &str| {
            let top = name.split('/').next().unwrap_or("");
            name.contains('/') && tops.iter().any(|t| t == top) && (z_has_level(&z, top) || top.starts_with(&server.world_name()))
        };
        let entries: Vec<_> = z.entries.iter().filter(|e| with_settings || is_world(&e.name)).cloned().collect();
        let mut n = 0;
        for (i, e) in entries.iter().enumerate() {
            if e.name.ends_with('/') || e.name.contains("..") || e.name.starts_with('/') || e.name.contains(':') {
                continue;
            }
            if i % 50 == 0 {
                server.rt.lock().unwrap().backup_progress = format!("Restoring {} of {} files", i, entries.len());
            }
            z.extract_to(e, &dir.join(&e.name))?;
            n += 1;
        }
        Ok(n)
    })();
    {
        let mut rt = server.rt.lock().unwrap();
        rt.backup_running = false;
        rt.backup_progress.clear();
    }
    let n = r? + if with_settings { crate::modhub::restore_mods(server, file)? } else { 0 };
    let msg = format!("Restored {} files from {}", n, file);
    server.note(&msg);
    Ok(msg)
}

fn z_has_level(z: &ZipReader, top: &str) -> bool {
    z.entries.iter().any(|e| e.name == format!("{}/level.dat", top))
}

/// Delete backups more than `retention_days` older than the newest one, and old
/// auto backups beyond the keep count. "Keep forever" backups are never touched.
pub fn cleanup(server: &Server) {
    let p = server.p();
    let b = p.get("backup").cloned().unwrap_or_else(Json::obj);
    let days = b.i64_or("retention_days", 10);
    let keep_n = b.i64_or("keep", 24).max(1) as usize;
    let l = list(server);
    let all: Vec<Json> = l.get("backups").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
    let newest = all.iter().map(|j| j.i64_or("time", 0)).max().unwrap_or(0);
    let mut removed: Vec<String> = vec![];
    let mut auto_seen = 0usize;
    let mut safe_seen = std::collections::HashMap::<String, usize>::new();
    for j in &all {
        if j.bool_or("keep", false) {
            continue;
        }
        let f = j.str_or("file", "");
        let too_old = days > 0 && newest - j.i64_or("time", 0) > days * 86400;
        let mut over_count = false;
        if j.str_or("kind", "") == "auto" {
            auto_seen += 1;
            over_count = auto_seen > keep_n;
        }
        let kind = j.str_or("kind", "");
        if kind.starts_with("before-") {
            let n = safe_seen.entry(kind).or_default();
            *n += 1;
            over_count = *n > 5;
        }
        if too_old || over_count {
            if delete(server, &f).is_ok() {
                removed.push(format!("{} ({})", f, if too_old { format!("more than {} days older than newest", days) } else { format!("over the keep-{} limit", if j.str_or("kind", "") == "auto" { keep_n } else { 5 }) }));
            }
        }
    }
    if !removed.is_empty() {
        use std::io::Write;
        let log = server.backups_dir().join("backup-cleanup.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            for r in &removed {
                let _ = writeln!(f, "[{}] deleted {}", util::pretty_time(util::now_secs()), r);
            }
        }
        server.note(&format!("Cleaned up {} old backups (see backups/backup-cleanup.log).", removed.len()));
    }
}

/// Background scheduler for automatic backups.
pub fn scheduler(app: Arc<App>) {
    std::thread::spawn(move || {
        for s in app.list() {
            cleanup(&s);
        }
        loop {
            std::thread::sleep(Duration::from_secs(20));
            if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            for s in app.list() {
                let b = s.p().get("backup").cloned().unwrap_or_else(Json::obj);
                if !b.bool_or("enabled", false) {
                    continue;
                }
                let interval = b.i64_or("interval_min", 60).max(5) * 60;
                let (due, running, had_players, busy) = {
                    let rt = s.rt.lock().unwrap();
                    (util::now_secs() - rt.last_auto_backup >= interval, rt.status == Status::Running, rt.players_since_backup || !rt.online.is_empty(), rt.backup_running)
                };
                if !due || busy {
                    continue;
                }
                if !running && !b.bool_or("during_downtime", false) {
                    continue;
                }
                {
                    let mut rt = s.rt.lock().unwrap();
                    rt.last_auto_backup = util::now_secs();
                    if b.bool_or("skip_idle", true) && !had_players && s.tracks_players() {
                        drop(rt);
                        s.note("Auto backup skipped: nobody has played since the last one.");
                        continue;
                    }
                    rt.players_since_backup = false;
                }
                let announce = running && b.bool_or("announce", true);
                let s2 = s.clone();
                let extras = b.bool_or("extras", true);
                std::thread::spawn(move || {
                    if announce {
                        s2.broadcast("Backing up the world...");
                    }
                    match create(&s2, "auto", extras) {
                        Ok(_) => {
                            if announce {
                                s2.broadcast("Backup complete.");
                            }
                        }
                        Err(e) => s2.note(&format!("Auto backup failed: {}", e)),
                    }
                });
            }
        }
    });
}
