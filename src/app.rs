//! App state: data folder, app settings, list of servers.

use crate::json::Json;
use crate::server::Server;
use crate::util;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct App {
    pub home: PathBuf,
    pub settings: Mutex<Json>,
    pub servers: Mutex<Vec<Arc<Server>>>,
    pub sessions: Mutex<Vec<String>>,
    pub local_token: String,
    pub quit: std::sync::atomic::AtomicBool,
}

pub fn default_home() -> PathBuf {
    if let Ok(h) = std::env::var("SMITHY_HOME") {
        return PathBuf::from(h);
    }
    let base = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("Documents").join("Server Smithy")
}

pub fn default_settings() -> Json {
    Json::obj()
        .with("app_port", 8765)
        .with("remote_enabled", false)
        .with("remote_port", 8766)
        .with("remote_password", "")
        .with("theme", "dark")
        .with("remote_lan", true)
        .with("remote_admin", false)
        .with("keep_running", true)
        .with("anthropic_api_key", "")
        .with("claude_model", "claude-sonnet-5-5")
        .with("curseforge_api_key", "")
        .with("main_launcher", "")
        .with("launcher_paths", Json::obj())
        .with("backup_dir", "")
        .with("backup_dirs_old", Json::Arr(vec![]))
        .with("overlay", Json::obj().with("enabled", false).with("mode", "auto").with("locked", false).with("opacity", 0.82).with("players", true).with("chat", true).with("chat_lines", 5).with("show_stopped", false))
}

impl App {
    pub fn load(home: PathBuf) -> Arc<App> {
        let _ = std::fs::create_dir_all(home.join("servers"));
        let mut settings = default_settings();
        if let Some(s) = util::read_string(&home.join("smithy-rs.json")).and_then(|t| Json::parse(&t).ok()) {
            if let Json::Obj(v) = s {
                for (k, x) in v {
                    settings.set(&k, x);
                }
            }
        }
        let app = Arc::new(App {
            home,
            settings: Mutex::new(settings),
            servers: Mutex::new(Vec::new()),
            sessions: Mutex::new(Vec::new()),
            local_token: util::token(),
            quit: std::sync::atomic::AtomicBool::new(false),
        });
        app.import_java_app_settings();
        if let Some(n) = import_java_config(&app.home) {
            app.log(&format!("Imported {} servers from the old Java Server Smithy settings", n));
        }
        app.rescan();
        app
    }

    /// One-time: bring over app-wide settings from the old Java app (API keys, web panel port...).
    pub fn import_java_app_settings(&self) {
        let marker = self.home.join(".imported-java-app-settings");
        if marker.exists() {
            return;
        }
        let Some(cfg) = java_config_path() else { return };
        let pr = crate::props::Props::load(&cfg);
        {
            let mut st = self.settings.lock().unwrap();
            for (old, new) in [("anthropicApiKey", "anthropic_api_key"), ("claudeModel", "claude_model"), ("curseforgeApiKey", "curseforge_api_key")] {
                if let Some(v) = pr.get(old).filter(|v| !v.trim().is_empty()) {
                    if st.str_or(new, "").is_empty() {
                        st.set(new, v.trim());
                    }
                }
            }
            if let Some(p) = pr.get("web.port").and_then(|p| p.trim().parse::<i64>().ok()) {
                st.set("remote_port", p);
            }
            if let Some(v) = pr.get("web.lan") {
                st.set("remote_lan", v.trim() == "true");
            }
            if let Some(v) = pr.get("web.admin") {
                st.set("remote_admin", v.trim() == "true");
            }
            if let Some(v) = pr.get("closeToTray") {
                st.set("keep_running", v.trim() == "true");
            }
        }
        self.save_settings();
        let _ = std::fs::write(marker, "done\n");
    }

    pub fn save_settings(&self) {
        let s = self.settings.lock().unwrap().pretty();
        let _ = util::write_atomic(&self.home.join("smithy-rs.json"), s.as_bytes());
    }

    pub fn setting(&self, k: &str) -> Json {
        self.settings.lock().unwrap().get(k).cloned().unwrap_or(Json::Null)
    }

    fn backup_base(&self) -> (Option<PathBuf>, Vec<PathBuf>) {
        let st = self.settings.lock().unwrap();
        let cur = st.str_or("backup_dir", "");
        let old = st.get("backup_dirs_old").and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
        (Some(cur).filter(|c| !c.is_empty()).map(PathBuf::from), old)
    }

    /// Save backups in a folder named "Server Smithy Backups" inside `pick`
    /// (empty: back in each server's own folder). Existing backups follow by themselves.
    pub fn set_backup_dir(&self, pick: &str) -> Result<String, String> {
        const NAME: &str = "Server Smithy Backups";
        let new = if pick.trim().is_empty() {
            String::new()
        } else {
            let p = PathBuf::from(pick.trim());
            if !p.is_absolute() || !p.is_dir() {
                return Err("That folder can't be opened. Is the drive connected?".into());
            }
            if p.starts_with(&self.home) {
                return Err("Pick a folder outside Server Smithy's own data folder.".into());
            }
            let p = if p.file_name().map(|n| n == NAME).unwrap_or(false) { p } else { p.join(NAME) };
            std::fs::create_dir_all(&p).map_err(|e| format!("Can't make a folder there: {}", e))?;
            let probe = p.join(".smithy-test");
            std::fs::write(&probe, b"ok").map_err(|e| format!("Can't save files there: {}", e))?;
            let _ = std::fs::remove_file(&probe);
            p.to_string_lossy().into_owned()
        };
        {
            let mut st = self.settings.lock().unwrap();
            let cur = st.str_or("backup_dir", "");
            let mut old: Vec<String> = st.get("backup_dirs_old").and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            if !cur.is_empty() {
                old.push(cur);
            }
            old.retain(|o| *o != new);
            old.dedup();
            st.set("backup_dir", new.as_str());
            st.set("backup_dirs_old", Json::Arr(old.into_iter().map(Json::from).collect()));
        }
        self.save_settings();
        let base = self.backup_base();
        for s in self.list() {
            *s.backup_base.lock().unwrap() = base.clone();
            std::thread::spawn(move || crate::backups::gather(&s));
        }
        Ok(if new.is_empty() { "Backups go in each server's own folder again.".into() } else { format!("Backups now go to {}", new) })
    }

    /// Pick up server folders under servers/ (including ones made by the Java version).
    pub fn rescan(&self) {
        let base = self.backup_base();
        let dir = self.home.join("servers");
        let mut found: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && (p.join("server").is_dir() || p.join("smithy-rs.json").exists()) {
                    found.push(p);
                }
            }
        }
        found.sort();
        let mut list = self.servers.lock().unwrap();
        for p in found {
            let id = p.file_name().unwrap().to_string_lossy().into_owned();
            if !list.iter().any(|s| s.id == id) {
                let s = Server::open(id, p);
                *s.backup_base.lock().unwrap() = base.clone();
                list.push(s);
            }
        }
        list.retain(|s| s.root.exists() || s.is_running());
        list.sort_by_key(|s| s.order());
    }

    pub fn get(&self, id: &str) -> Option<Arc<Server>> {
        self.servers.lock().unwrap().iter().find(|s| s.id == id).cloned()
    }

    pub fn list(&self) -> Vec<Arc<Server>> {
        self.servers.lock().unwrap().clone()
    }

    /// Ports already claimed by other servers (from their server.properties).
    pub fn used_ports(&self, except: &str) -> Vec<(i64, String)> {
        self.list()
            .iter()
            .filter(|s| s.id != except)
            .map(|s| (s.port(), s.name()))
            .collect()
    }

    pub fn next_free_port(&self) -> i64 {
        let used: Vec<i64> = self.used_ports("").iter().map(|x| x.0).collect();
        (25565..26000).find(|p| !used.contains(p)).unwrap_or(25565)
    }

    pub fn custom_commands_path(&self) -> PathBuf {
        self.home.join("smithy-commands.json")
    }

    pub fn log(&self, msg: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.home.join("smithy.log")) {
            let _ = writeln!(f, "[{}] {}", util::pretty_time(util::now_secs()), msg);
        }
    }
}

/// Find the old Java app's serversmithy-config.properties (next to this program first).
fn java_config_path() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("SMITHY_JAVA_CONFIG") {
        c.push(PathBuf::from(p));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        c.push(d.join("serversmithy-config.properties"));
        if let Some(pp) = d.parent() {
            c.push(pp.join("serversmithy-config.properties"));
        }
    }
    c.push(PathBuf::from("D:\\ServerSmithy\\serversmithy-config.properties"));
    c.into_iter().find(|p| p.is_file())
}

/// One-time import of servers and their settings from the Java version.
/// Writes smithy-rs.json for servers that don't have one yet; never touches server files.
pub fn import_java_config(home: &std::path::Path) -> Option<usize> {
    let marker = home.join(".imported-java-config-v3");
    if marker.exists() {
        return None;
    }
    let cfg = java_config_path()?;
    let pr = crate::props::Props::load(&cfg);
    let get = |k: &str| pr.get(k).unwrap_or_default();
    let count: usize = get("servers.count").trim().parse().unwrap_or(0);
    let mut n = 0;
    for i in 0..count {
        let k = |x: &str| get(&format!("server.{}.{}", i, x));
        let name = k("name");
        if name.trim().is_empty() {
            continue;
        }
        let root = if k("home").trim().is_empty() { home.join("servers").join(util::safe_name(&name)) } else { PathBuf::from(k("home")) };
        let dir = PathBuf::from(k("dir"));
        let mut p = crate::server::default_profile(&name);
        p.set("order", (i as i64 + 1) * 10);
        if !k("dir").is_empty() && dir != root.join("server") {
            p.set("dir", dir.to_string_lossy().into_owned());
        }
        let num = |x: &str, d: i64| k(x).trim().parse::<f64>().map(|v| v as i64).unwrap_or(d);
        let flag = |x: &str, d: bool| match k(x).trim() { "true" => true, "false" => false, _ => d };
        p.set("max_ram_mb", num("maxRamMB", 4096));
        p.set("min_ram_mb", num("minRamMB", 1024).min(num("maxRamMB", 4096)));
        p.set("jvm_args", k("jvmArgs"));
        if !k("serverArgs").is_empty() {
            p.set("server_args", k("serverArgs"));
        }
        p.set("mc_version", k("mcVersion"));
        let java = k("java");
        p.set("java", if java.trim().is_empty() { "auto".to_string() } else { java });
        match k("launchType").as_str() {
            "script" => {
                p.set("launch_type", "script");
                p.set("jar", if k("script").is_empty() { "run.bat".to_string() } else { k("script") });
            }
            "jar" => {
                p.set("launch_type", "jar");
                p.set("jar", k("jar"));
            }
            _ => {
                p.set("launch_type", "auto");
                p.set("jar", k("jar"));
            }
        }
        p.set("auto_restart", flag("crashRestart", true));
        p.set("start_with_app", flag("autoStart", false));
        let b = p.get_mut("backup").unwrap();
        b.set("enabled", flag("backup.auto", false));
        b.set("interval_min", num("backup.minutes", 60).max(5));
        b.set("keep", num("backup.keep", 24).max(1));
        b.set("skip_idle", flag("backup.skipIdle", true));
        b.set("extras", flag("backup.extras", true));
        b.set("announce", flag("backup.announce", true));
        b.set("during_downtime", !flag("backup.onlyRunning", true));
        b.set("retention_days", num("backup.days", 10));
        p.set("crash_delay", num("crashDelay", 10));
        p.set("crash_max", num("crashMax", 3));
        p.set("ingame_stop_restart", flag("ingameStopRestart", false));
        p.set("stop_timeout", num("stopTimeout", 90));
        p.set("rules", k("rules"));
        p.set("rules_on_start", flag("rulesOnStart", false));
        let r = p.get_mut("restart").unwrap();
        let mode = k("schedMode");
        r.set("mode", if mode == "interval" || mode == "daily" { mode.as_str() } else { "off" });
        r.set("interval_hours", k("intervalHours").trim().parse::<f64>().unwrap_or(12.0));
        if !k("dailyTimes").is_empty() {
            r.set("daily_times", k("dailyTimes"));
        }
        if !k("warnings").is_empty() {
            r.set("warnings", k("warnings"));
        }
        if !k("warnMsg").is_empty() {
            r.set("warn_msg", k("warnMsg"));
        }
        r.set("downtime_min", num("downtimeMin", 0));
        r.set("backup_while_offline", flag("backupDuringDowntime", false));
        p.set("low_priority", flag("power.lowPriority", false));
        p.set("sleep", Json::obj().with("enabled", flag("power.sleep", false)).with("minutes", num("power.sleepMinutes", 15).max(1)));
        let file = root.join("smithy-rs.json");
        // Already set up by this version? Only fill in settings it doesn't have yet.
        if let Some(Json::Obj(mut have)) = util::read_string(&file).and_then(|t| Json::parse(&t).ok()) {
            if let Json::Obj(newv) = p {
                for (key, val) in newv {
                    if !have.iter().any(|(hk, _)| *hk == key) {
                        have.push((key, val));
                    }
                }
            }
            p = Json::Obj(have);
        }
        if std::fs::create_dir_all(&root).is_ok() && util::write_atomic(&file, p.pretty().as_bytes()).is_ok() {
            n += 1;
        }
    }
    let _ = std::fs::write(&marker, format!("Imported from {}\n", cfg.display()));
    Some(n)
}
