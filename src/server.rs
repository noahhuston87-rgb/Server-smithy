//! One game server: profile, process, console, log events, chat teleports.

use crate::json::Json;
use crate::props::Props;
use crate::util;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CONSOLE_MAX: usize = 5000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
    Installing,
}
impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Stopped => "stopped",
            Status::Starting => "starting",
            Status::Running => "running",
            Status::Stopping => "stopping",
            Status::Crashed => "crashed",
            Status::Installing => "installing",
        }
    }
}

struct Waiter {
    id: u64,
    pred: Box<dyn Fn(&str) -> bool + Send>,
    tx: mpsc::Sender<String>,
}

pub struct TpaReq {
    pub from: String,
    pub to: String,
    pub at: i64,
}

pub struct Runtime {
    pub status: Status,
    stdin: Option<ChildStdin>,
    child: Option<Arc<Mutex<Child>>>,
    pub console: VecDeque<(u64, String)>,
    pub seq: u64,
    pub online: BTreeMap<String, i64>,
    pub started_at: i64,
    pub stop_requested: bool,
    pub restart_requested: bool,
    waiters: Vec<Waiter>,
    next_waiter: u64,
    pub tpa: Vec<TpaReq>,
    pub cooldown: BTreeMap<String, i64>,
    pub crash_times: Vec<i64>,
    pub players_since_backup: bool,
    pub backup_running: bool,
    pub backup_progress: String,
    pub last_auto_backup: i64,
    pub last_exit: Option<i32>,
    pub pid: u32,
    pub mem_mb: i64,
    pub empty_since: i64,
    pub sleeping: bool,
    pub sleep_requested: bool,
    pub scheduled_restart: bool,
    pub warned: Vec<i64>,
    /// Locked-in restart time and the settings it was planned from.
    pub restart_target: Option<(i64, String)>,
    /// What an install is doing right now, and how far (0-1, or below 0 when unknown).
    pub progress: Option<(String, f32)>,
    /// "Step 1 of 3: Steam download"
    pub step: String,
    /// What the server itself says about who is on.
    pub live: Option<crate::query::Live>,
    pub live_miss: u32,
    /// Remote console of a non-Minecraft game.
    rcon: Option<mpsc::Sender<String>>,
    pub rcon_up: bool,
    /// Commands are typed into its console window, not sent down a pipe.
    typed: bool,
}

pub struct Server {
    pub id: String,
    pub root: PathBuf,
    pub profile: Mutex<Json>,
    pub rt: Mutex<Runtime>,
    /// players store: homes, deaths, back, last_seen, uuids
    pub store: Mutex<Json>,
    /// Log patterns of a non-Minecraft game: ready, join, leave.
    pats: Mutex<Pats>,
    /// Where backups go when it isn't this server's own folder, then folders used before that.
    pub backup_base: Mutex<(Option<PathBuf>, Vec<PathBuf>)>,
}
type Pats = [Option<Arc<fancy_regex::Regex>>; 3];

pub fn default_profile(name: &str) -> Json {
    Json::obj()
        .with("name", name)
        .with("game", "minecraft")
        .with("order", 100)
        .with("dir", "")
        .with("jar", "")
        .with("launch_type", "auto")
        .with("java", "auto")
        .with("min_ram_mb", 1024)
        .with("max_ram_mb", 4096)
        .with("jvm_args", "")
        .with("server_args", "nogui")
        .with("mc_version", "")
        .with("loader", "")
        .with("auto_restart", true)
        .with("start_with_app", false)
        .with("teleport_commands", true)
        .with("crash_delay", 10)
        .with("crash_max", 3)
        .with("ingame_stop_restart", false)
        .with("stop_timeout", 90)
        .with("rules", "")
        .with("rules_on_start", false)
        .with("low_priority", false)
        .with("sleep", Json::obj().with("enabled", false).with("minutes", 15))
        .with(
            "restart",
            Json::obj()
                .with("mode", "off")
                .with("interval_hours", 12.0)
                .with("daily_times", "04:00")
                .with("warnings", "900,600,300,60,30,10,5")
                .with("warn_msg", "Server restarting in {time}! It will be offline for about {down} minutes.")
                .with("downtime_min", 0)
                .with("backup_while_offline", false),
        )
        .with(
            "backup",
            Json::obj()
                .with("enabled", false)
                .with("interval_min", 60)
                .with("keep", 24)
                .with("skip_idle", true)
                .with("extras", true)
                .with("announce", true)
                .with("during_downtime", false)
                .with("retention_days", 10),
        )
}

/// Strip ANSI colour codes Paper/Forge put in the console.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                while let Some(&n) = it.peek() {
                    it.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The message part of a log line: text after the first "]: ".
pub fn log_message(line: &str) -> &str {
    match line.find("]: ") {
        Some(i) => &line[i + 3..],
        None => line,
    }
}

/// Parse "1.20.1" -> (1, 20, 1).
/// Since 2026 versions start with the year ("26.1"): those count as newer than any "1.x".
pub fn mc_minor(v: &str) -> u32 {
    if let Some(y) = v.split('.').next().and_then(|x| x.parse::<u32>().ok()).filter(|y| *y >= 26) {
        return y;
    }
    v.split('.').nth(1).and_then(|x| x.split(|c: char| !c.is_ascii_digit()).next()).and_then(|x| x.parse().ok()).unwrap_or(20)
}

/// The difficulty in "The difficulty has been set to Peaceful", also when a player did it:
/// "[Name: The difficulty has been set to Peaceful]". Chat never looks like either.
fn difficulty_set(msg: &str) -> Option<&'static str> {
    let m = msg.trim();
    let m = match m.strip_prefix('[') {
        Some(x) => x.strip_suffix(']')?.split_once(": ").filter(|(n, _)| !n.contains(' '))?.1,
        None => m,
    };
    let d = m.strip_prefix("The difficulty has been set to ").or_else(|| m.strip_prefix("Set game difficulty to "))?;
    ["peaceful", "easy", "normal", "hard"].into_iter().find(|x| d.trim().eq_ignore_ascii_case(x))
}

const DEATH_WORDS: &[&str] = &[
    "was slain", "was shot", "was killed", "was blown up", "blew up", "was fireballed", "was pummeled", "was squashed",
    "was squished", "was impaled", "was stung", "was poked", "was pricked", "was struck by lightning", "was burnt",
    "was frozen", "was roasted", "was obliterated", "was skewered", "was doomed", "was spitted", "was stabbed",
    "was knocked into the void", "was smashed", "was speared", "drowned", "died", "starved", "suffocated", "fell ",
    "hit the ground", "burned to death", "went up in flames", "walked into", "tried to swim in lava", "froze to death",
    "experienced kinetic energy", "withered away", "discovered the floor was lava", "didn't want to live",
    "left the confines of this world", "went off with a bang", "was impaled", "was killed by", "fell out of the world",
    "was destroyed", "bled out", "was eviscerated", "was mauled", "was devoured",
];

fn is_death_message(rest: &str) -> bool {
    let r = rest.to_ascii_lowercase();
    if r.starts_with("joined") || r.starts_with("left") || r.starts_with("has made") || r.starts_with("has completed")
        || r.starts_with("has reached") || r.starts_with("lost connection") || r.starts_with("has the following")
        || r.starts_with("issued") || r.starts_with("moved")
    {
        return false;
    }
    DEATH_WORDS.iter().any(|w| r.starts_with(w) || r.contains(&format!(" {}", w)) && r.len() < 160 && r.starts_with("was"))
}

#[derive(Clone, Debug)]
pub struct Loc {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub dim: String,
}
impl Loc {
    pub fn to_json(&self) -> Json {
        Json::obj().with("x", self.x).with("y", self.y).with("z", self.z).with("dim", self.dim.clone())
    }
    pub fn from_json(j: &Json) -> Option<Loc> {
        Some(Loc {
            x: j.get("x")?.as_f64()?,
            y: j.get("y")?.as_f64()?,
            z: j.get("z")?.as_f64()?,
            dim: j.str_or("dim", "minecraft:overworld"),
        })
    }
    pub fn short(&self) -> String {
        format!("{:.0}, {:.0}, {:.0}", self.x, self.y, self.z)
    }
}

fn parse_nums(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c == '[' || c == ']' || c.is_whitespace())
        .filter_map(|t| t.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<f64>().ok())
        .collect()
}

impl Server {
    pub fn open(id: String, root: PathBuf) -> Arc<Server> {
        let pfile = root.join("smithy-rs.json");
        let mut profile = default_profile(&id);
        let existing = util::read_string(&pfile).and_then(|t| Json::parse(&t).ok());
        let fresh = existing.is_none();
        if let Some(Json::Obj(v)) = existing {
            for (k, x) in v {
                if k == "backup" || k == "restart" || k == "sleep" {
                    if let (Some(Json::Obj(bv)), Json::Obj(_)) = (Some(x.clone()), &x) {
                        let b = profile.get_mut(&k).unwrap();
                        for (bk, bx) in bv {
                            b.set(&bk, bx);
                        }
                    }
                } else {
                    profile.set(&k, x);
                }
            }
        }
        let store = util::read_string(&root.join("smithy-players.json"))
            .and_then(|t| Json::parse(&t).ok())
            .unwrap_or_else(Json::obj);
        let s = Arc::new(Server {
            id,
            root,
            profile: Mutex::new(profile),
            rt: Mutex::new(Runtime {
                status: Status::Stopped,
                stdin: None,
                child: None,
                console: VecDeque::new(),
                seq: 0,
                online: BTreeMap::new(),
                started_at: 0,
                stop_requested: false,
                restart_requested: false,
                waiters: Vec::new(),
                next_waiter: 1,
                tpa: Vec::new(),
                cooldown: BTreeMap::new(),
                crash_times: Vec::new(),
                players_since_backup: false,
                backup_running: false,
                backup_progress: String::new(),
                last_auto_backup: util::now_secs(),
                last_exit: None,
                pid: 0,
                mem_mb: 0,
                empty_since: 0,
                sleeping: false,
                sleep_requested: false,
                scheduled_restart: false,
                warned: Vec::new(),
                restart_target: None,
                progress: None,
                rcon: None,
                rcon_up: false,
                step: String::new(),
                live: None,
                live_miss: 0,
                typed: false,
            }),
            pats: Mutex::new(Default::default()),
            backup_base: Mutex::new((None, vec![])),
            store: Mutex::new(store),
        });
        if fresh && s.is_mc() {
            s.autodetect();
            s.save_profile();
        }
        s
    }

    // ------------------------------------------------------------ which game
    pub fn game(&self) -> String {
        let g = self.profile.lock().unwrap().str_or("game", "minecraft");
        if g.is_empty() { "minecraft".into() } else { g }
    }
    pub fn is_mc(&self) -> bool {
        self.game() == "minecraft"
    }
    pub fn game_name(&self) -> String {
        crate::games::info(&self.game()).map(|g| g.str_or("name", "")).unwrap_or_else(|| "Unknown game".into())
    }
    /// Every port this server uses.
    pub fn all_ports(&self) -> Vec<crate::games::Port> {
        if self.is_mc() {
            return vec![crate::games::Port { key: "server-port".into(), name: "Game Port".into(), proto: "both".into(), port: self.port(), follows: None }];
        }
        crate::games::ports(self)
    }
    pub fn set_progress(&self, m: &str, part: f32) {
        self.rt.lock().unwrap().progress = Some((m.into(), part));
    }
    pub fn clear_progress(&self) {
        self.rt.lock().unwrap().step.clear();
        self.rt.lock().unwrap().progress = None;
    }

    // ------------------------------------------------------------ profile
    pub fn p(&self) -> Json {
        self.profile.lock().unwrap().clone()
    }
    pub fn name(&self) -> String {
        self.profile.lock().unwrap().str_or("name", &self.id)
    }
    pub fn order(&self) -> (i64, String) {
        let p = self.profile.lock().unwrap();
        (p.i64_or("order", 100), p.str_or("name", &self.id).to_lowercase())
    }
    pub fn save_profile(&self) {
        let t = self.profile.lock().unwrap().pretty();
        let _ = util::write_atomic(&self.root.join("smithy-rs.json"), t.as_bytes());
    }
    pub fn save_store(&self) {
        let t = self.store.lock().unwrap().pretty();
        let _ = util::write_atomic(&self.root.join("smithy-players.json"), t.as_bytes());
    }
    pub fn dir(&self) -> PathBuf {
        let d = self.profile.lock().unwrap().str_or("dir", "");
        if d.is_empty() {
            self.root.join("server")
        } else {
            PathBuf::from(d)
        }
    }
    pub fn props_path(&self) -> PathBuf {
        self.dir().join("server.properties")
    }
    pub fn props(&self) -> Props {
        Props::load(&self.props_path())
    }
    pub fn port(&self) -> i64 {
        if !self.is_mc() {
            return crate::games::main_port(self);
        }
        self.props().get("server-port").and_then(|p| p.trim().parse().ok()).unwrap_or(25565)
    }
    pub fn world_name(&self) -> String {
        self.props().get("level-name").filter(|s| !s.is_empty()).unwrap_or_else(|| "world".into())
    }
    pub fn world_dir(&self) -> PathBuf {
        self.dir().join(self.world_name())
    }
    pub fn mc_version(&self) -> String {
        self.profile.lock().unwrap().str_or("mc_version", "")
    }
    pub fn modern(&self) -> bool {
        mc_minor(&self.mc_version()) >= 13
    }
    /// Where new backups are written: the chosen backup folder, or the server's own
    /// folder when none is chosen or its drive isn't there.
    pub fn backups_dir(&self) -> PathBuf {
        match &self.backup_base.lock().unwrap().0 {
            Some(b) if b.is_dir() => b.join(&self.id),
            _ => self.root.join("backups"),
        }
    }
    /// Every folder that may hold backups of this server, the current one first.
    pub fn backup_places(&self) -> Vec<PathBuf> {
        let mut v = vec![self.backups_dir(), self.root.join("backups")];
        let b = self.backup_base.lock().unwrap();
        v.extend(b.0.iter().chain(b.1.iter()).map(|x| x.join(&self.id)));
        let mut out: Vec<PathBuf> = vec![];
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }
    /// The chosen backup folder, when it can't be reached right now.
    pub fn backup_base_missing(&self) -> Option<PathBuf> {
        self.backup_base.lock().unwrap().0.clone().filter(|b| !b.is_dir())
    }

    /// Fill in jar / version / loader from the folder contents.
    pub fn autodetect(&self) {
        if !self.is_mc() {
            return;
        }
        let dir = self.dir();
        let det = crate::jars::detect_server(&dir);
        let mut p = self.profile.lock().unwrap();
        if p.str_or("jar", "").is_empty() {
            if let Some(j) = det.get("jar").and_then(|x| x.as_str()) {
                p.set("jar", j);
            }
        }
        if p.str_or("mc_version", "").is_empty() {
            if let Some(v) = det.get("mc_version").and_then(|x| x.as_str()) {
                p.set("mc_version", v);
            }
        }
        if p.str_or("loader", "").is_empty() {
            if let Some(v) = det.get("loader").and_then(|x| x.as_str()) {
                p.set("loader", v);
            }
        }
    }

    // ------------------------------------------------------------ console
    pub fn push_line(&self, line: String) {
        let mut rt = self.rt.lock().unwrap();
        rt.seq += 1;
        let s = rt.seq;
        rt.console.push_back((s, line));
        while rt.console.len() > CONSOLE_MAX {
            rt.console.pop_front();
        }
    }
    pub fn note(&self, msg: &str) {
        self.push_line(format!("[Server Smithy] {}", msg));
    }
    pub fn console_since(&self, since: u64) -> (u64, Vec<String>) {
        let rt = self.rt.lock().unwrap();
        let lines = rt.console.iter().filter(|(s, _)| *s > since).map(|(_, l)| l.clone()).collect();
        (rt.seq, lines)
    }
    pub fn status(&self) -> Status {
        self.rt.lock().unwrap().status
    }
    pub fn is_running(&self) -> bool {
        matches!(self.status(), Status::Starting | Status::Running | Status::Stopping)
    }
    pub fn online(&self) -> Vec<String> {
        self.rt.lock().unwrap().online.keys().cloned().collect()
    }

    /// Send a console command. Returns false if the server isn't running.
    pub fn send(&self, cmd: &str) -> bool {
        let mut rt = self.rt.lock().unwrap();
        let cmd = cmd.trim();
        if let Some(tx) = &rt.rcon {
            return tx.send(cmd.to_string()).is_ok();
        }
        let cmd = if self.is_mc() { cmd.trim_start_matches('/') } else { cmd };
        if rt.typed {
            let pid = rt.pid;
            drop(rt);
            return crate::sys::type_line(pid, cmd);
        }
        if let Some(stdin) = rt.stdin.as_mut() {
            let ok = stdin.write_all(format!("{}\n", cmd).as_bytes()).is_ok() && stdin.flush().is_ok();
            ok
        } else {
            false
        }
    }

    /// Send a command and wait for a console line matching `pred`.
    pub fn send_wait(&self, cmd: &str, pred: impl Fn(&str) -> bool + Send + 'static, timeout_ms: u64) -> Option<String> {
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut rt = self.rt.lock().unwrap();
            let id = rt.next_waiter;
            rt.next_waiter += 1;
            rt.waiters.push(Waiter { id, pred: Box::new(pred), tx });
            id
        };
        let r = if self.send(cmd) { rx.recv_timeout(Duration::from_millis(timeout_ms)).ok() } else { None };
        self.rt.lock().unwrap().waiters.retain(|w| w.id != id);
        r
    }

    /// Chat message to everyone, if this game can.
    pub fn broadcast(&self, msg: &str) {
        if let Some(c) = if self.is_mc() { Some(format!("say {}", msg)) } else { crate::games::say_command(&self.game(), msg) } {
            self.send(&c);
        }
    }
    /// Can we see who joins and leaves?
    pub fn tracks_players(&self) -> bool {
        self.is_mc() || self.rt.lock().unwrap().live.is_some() || crate::games::of(self).map(|g| !g.str_or("join", "").is_empty()).unwrap_or(false)
    }

    pub fn tell(&self, player: &str, msg: &str, color: &str) {
        let mut text = String::new();
        crate::json::escape(&format!("[Smithy] {}", msg), &mut text);
        self.send(&format!("tellraw {} {{\"text\":{},\"color\":\"{}\"}}", player, text, color));
    }

    // ------------------------------------------------------------ start/stop
    pub fn build_command(&self) -> Result<(Command, String), String> {
        if !self.is_mc() {
            let g = crate::games::of(self).ok_or("Server Smithy doesn't know this game anymore.")?;
            return crate::games::command(self, &g);
        }
        let p = self.p();
        let dir = self.dir();
        if !dir.is_dir() {
            return Err(format!("Server folder is missing: {}", dir.display()));
        }
        let java = crate::jars::resolve_java(&p.str_or("java", "auto"), &p.str_or("mc_version", ""));
        let minr = p.i64_or("min_ram_mb", 1024).max(256);
        let maxr = p.i64_or("max_ram_mb", 4096).max(minr);
        let mut args: Vec<String> = vec![format!("-Xms{}M", minr), format!("-Xmx{}M", maxr)];
        args.extend(p.str_or("jvm_args", "").split_whitespace().map(|s| s.to_string()));
        let lt = p.str_or("launch_type", "auto");
        let argsfile = crate::jars::find_args_file(&dir);
        let jar = p.str_or("jar", "");
        if lt == "script" {
            let script = if jar.is_empty() { "run.bat".to_string() } else { jar.clone() };
            let path = dir.join(&script);
            if !path.exists() {
                return Err(format!("Start script {} not found", script));
            }
            let mut c = if cfg!(windows) {
                let mut c = Command::new("cmd");
                c.arg("/c").arg(&script);
                c
            } else {
                let mut c = Command::new("sh");
                c.arg(&script);
                c
            };
            c.current_dir(&dir);
            // Let the script's "java" be the one chosen for this server.
            let jp = std::path::Path::new(&java);
            if let Some(bin) = jp.parent().filter(|b| !b.as_os_str().is_empty()) {
                let path = std::env::var("PATH").unwrap_or_default();
                let sep = if cfg!(windows) { ";" } else { ":" };
                c.env("PATH", format!("{}{}{}", bin.display(), sep, path));
                if let Some(home) = bin.parent() {
                    c.env("JAVA_HOME", home);
                }
            }
            return Ok((c, format!("{} (script, Java: {})", script, java)));
        }
        if (lt == "auto" || lt == "forge_args") && argsfile.is_some() && (jar.is_empty() || lt == "forge_args" || !dir.join(&jar).exists()) {
            let af = argsfile.unwrap();
            args.push(format!("@{}", af));
        } else {
            let jar = if jar.is_empty() || !dir.join(&jar).exists() {
                crate::jars::detect_server(&dir).get("jar").and_then(|j| j.as_str()).map(|s| s.to_string()).unwrap_or_default()
            } else {
                jar
            };
            if jar.is_empty() {
                return Err("No server .jar found. Press \"Add missing mod loader\" on the Launch & RAM tab or the Diagnostics page.".into());
            }
            args.push("-jar".into());
            args.push(jar);
        }
        args.extend(p.str_or("server_args", "nogui").split_whitespace().map(|s| s.to_string()));
        let shown = format!("{} {}", java, args.join(" "));
        let mut c = Command::new(&java);
        c.args(&args).current_dir(&dir);
        Ok((c, shown))
    }

    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        let was_sleeping = {
            let mut rt = self.rt.lock().unwrap();
            let w = rt.sleeping;
            rt.sleeping = false;
            w
        };
        if was_sleeping {
            std::thread::sleep(Duration::from_millis(600)); // let the sleep listener let go of the port
        }
        {
            let rt = self.rt.lock().unwrap();
            if matches!(rt.status, Status::Starting | Status::Running | Status::Stopping | Status::Installing) {
                return Err("Server is already running".into());
            }
            if rt.backup_running {
                return Err("A backup restore/backup is in progress".into());
            }
        }
        if !self.is_mc() {
            return self.start_game();
        }
        let dir = self.dir();
        // Accept the EULA marker only if the user already did; otherwise tell them.
        let eula = util::read_string(&dir.join("eula.txt")).unwrap_or_default();
        if !eula.lines().any(|l| l.trim().eq_ignore_ascii_case("eula=true")) {
            return Err("EULA_NEEDED".into());
        }
        // Self-check: files, Java, client-only/broken mods, shared ports. May start a repair.
        if let Err(e) = crate::doctor::preflight(self) {
            self.note(&e);
            return Err(e);
        }
        self.launch()
    }

    /// Checks and per-start jobs for games other than Minecraft, then launch.
    fn start_game(self: &Arc<Self>) -> Result<(), String> {
        let app = crate::doctor::app().ok_or("not ready")?;
        if let Err(e) = crate::doctor::preflight_game(self) {
            self.note(&e);
            return Err(e);
        }
        if !crate::games::installed(self) || self.p().bool_or("update_on_start", false) && !self.profile.lock().unwrap().bool_or("skip_update_once", false) {
            self.profile.lock().unwrap().set("skip_update_once", true);
            return crate::games::install(app, self, true);
        }
        self.profile.lock().unwrap().remove("skip_update_once");
        crate::games::before_start(app, self).inspect_err(|e| self.note(e))?;
        self.launch()
    }

    fn launch(self: &Arc<Self>) -> Result<(), String> {
        let (mut cmd, shown) = self.build_command()?;
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        hide_window(&mut cmd);
        self.note(&format!("Starting: {}", shown));
        let mut child = cmd.spawn().map_err(|e| {
            let m = if self.is_mc() { format!("Could not start Java ({}). Check the Java path on the Launch tab.", e) } else { format!("Could not start the server ({}).", e) };
            self.note(&m);
            m
        })?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let stdin = child.stdin.take();
        let mut pid = child.id();
        // Started through cmd: follow the server itself
        let typed = cfg!(windows) && !self.is_mc() && crate::games::of(self).map(|g| g.get("con").is_some()).unwrap_or(false);
        if typed {
            for _ in 0..40 {
                if let Some(p) = crate::sys::child_of(pid) {
                    pid = p;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let child = Arc::new(Mutex::new(child));
        {
            let mut rt = self.rt.lock().unwrap();
            rt.status = Status::Starting;
            rt.stdin = stdin;
            rt.child = Some(child.clone());
            rt.pid = pid;
            rt.typed = typed;
            rt.mem_mb = 0;
            rt.empty_since = util::now_secs();
            rt.started_at = util::now_secs();
            rt.stop_requested = false;
            rt.online.clear();
            rt.tpa.clear();
            rt.rcon = None;
            rt.rcon_up = false;
            rt.live = None;
            rt.live_miss = 0;
        }
        self.profile.lock().unwrap().set("last_start", util::now_secs());
        self.save_profile();
        crate::router::follow(self, true);
        if !self.is_mc() {
            self.watch_game();
        }
        if self.p().bool_or("low_priority", false) {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                crate::sys::set_low_priority(pid);
            });
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = strip_ansi(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']));
                        me.on_line(line);
                    }
                }
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = strip_ansi(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']));
                        me.on_line(line);
                    }
                }
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let code = loop {
                std::thread::sleep(Duration::from_millis(300));
                let st = child.lock().unwrap().try_wait();
                match st {
                    Ok(Some(s)) => break s.code(),
                    Ok(None) => {}
                    Err(_) => break None,
                }
            };
            me.on_exit(code);
        });
        Ok(())
    }

    fn on_exit(self: &Arc<Self>, code: Option<i32>) {
        std::thread::sleep(Duration::from_millis(300)); // let readers drain
        let p = self.p();
        let crash_max = p.i64_or("crash_max", 3).max(0) as usize;
        let started_at = self.rt.lock().unwrap().started_at;
        let (requested, restart, scheduled, crashed, can_retry) = {
            let mut rt = self.rt.lock().unwrap();
            rt.stdin = None;
            rt.child = None;
            rt.rcon = None;
            rt.rcon_up = false;
            rt.last_exit = code;
            rt.pid = 0;
            rt.mem_mb = 0;
            let requested = rt.stop_requested;
            let restart = rt.restart_requested;
            let scheduled = rt.scheduled_restart;
            rt.restart_requested = false;
            rt.scheduled_restart = false;
            rt.warned.clear();
            rt.restart_target = None;
            // Ctrl+C ends many games with a non-zero code: only unasked-for exits are crashes.
            let crashed = !requested && code != Some(0);
            rt.status = if crashed { Status::Crashed } else { Status::Stopped };
            rt.online.clear();
            rt.live = None;
            let now = util::now_secs();
            rt.crash_times.retain(|t| now - t < 600);
            if crashed {
                rt.crash_times.push(now);
            }
            (requested, restart, scheduled, crashed, rt.crash_times.len() <= crash_max)
        };
        self.note(&format!("Server stopped (exit code {}).", code.map(|c| c.to_string()).unwrap_or("?".into())));
        if let (true, Some(m)) = (crashed && !self.is_mc(), code.and_then(crate::doctor::exit_meaning)) {
            self.note(m);
        }
        if crashed && !self.is_mc() && code == Some(0xC000_0135u32 as i32) && crate::doctor::install_parts(self) {
            return;
        }
        if !restart && !scheduled {
            crate::router::follow(self, false);
        }
        let sleep_now = {
            let mut rt = self.rt.lock().unwrap();
            let s = rt.sleep_requested;
            rt.sleep_requested = false;
            if s {
                rt.sleeping = true;
                rt.status = Status::Stopped;
            }
            s
        };
        if sleep_now {
            crate::sleep::start_listener(self.clone());
            return;
        }
        let me = self.clone();
        if restart {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                if let Err(e) = me.start() {
                    me.note(&format!("Restart failed: {}", e));
                }
            });
        } else if scheduled {
            let r = p.get("restart").cloned().unwrap_or_else(Json::obj);
            let down = r.i64_or("downtime_min", 0).max(0);
            std::thread::spawn(move || {
                let until = util::now_secs() + down * 60;
                if r.bool_or("backup_while_offline", false) {
                    me.note("Scheduled restart: making a backup while the server is offline...");
                    let extras = me.p().get("backup").map(|b| b.bool_or("extras", true)).unwrap_or(true);
                    if let Err(e) = crate::backups::create(&me, "auto", extras) {
                        me.note(&format!("Backup failed: {}", e));
                    }
                }
                if down > 0 {
                    me.note(&format!("Scheduled restart: staying offline for {} minutes.", down));
                }
                while util::now_secs() < until {
                    std::thread::sleep(Duration::from_secs(1));
                    if me.is_running() {
                        return; // someone started it by hand
                    }
                }
                if !me.is_running() {
                    if let Err(e) = me.start() {
                        me.note(&format!("Restart failed: {}", e));
                    }
                }
            });
        } else if crashed && self.is_mc() && crate::doctor::fix_crash(self, started_at) {
            self.note("[Self-check] Fixed the cause of the crash - starting again.");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                if me.status() == Status::Crashed {
                    if let Err(e) = me.start() {
                        me.note(&format!("Restart failed: {}", e));
                    }
                }
            });
        } else if crashed && can_retry && p.bool_or("auto_restart", true) {
            let delay = p.i64_or("crash_delay", 10).max(0) as u64;
            self.note(&format!("The server crashed. Restarting in {} seconds.", delay));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(delay));
                if me.status() == Status::Crashed {
                    if let Err(e) = me.start() {
                        me.note(&format!("Restart failed: {}", e));
                    }
                }
            });
        } else if crashed && !can_retry && p.bool_or("auto_restart", true) {
            self.note(&format!("Crashed more than {} times in 10 minutes; not restarting again. Check the log above.", crash_max));
        } else if !requested && !crashed && p.bool_or("ingame_stop_restart", false) {
            self.note("Stopped from in-game; restarting.");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                if !me.is_running() {
                    if let Err(e) = me.start() {
                        me.note(&format!("Restart failed: {}", e));
                    }
                }
            });
        }
    }

    /// When the next scheduled restart happens (unix secs), if one is set and the server runs.
    pub fn next_restart(&self) -> Option<i64> {
        let (status, started) = {
            let rt = self.rt.lock().unwrap();
            (rt.status, rt.started_at)
        };
        if !matches!(status, Status::Running | Status::Starting) {
            return None;
        }
        let r = self.p().get("restart").cloned()?;
        match r.str_or("mode", "off").as_str() {
            "interval" => {
                let h = r.get("interval_hours").and_then(|v| v.as_f64()).unwrap_or(12.0).max(0.1);
                Some(started + (h * 3600.0) as i64)
            }
            "daily" => {
                let tz = util::TZ_OFFSET_MIN.load(std::sync::atomic::Ordering::Relaxed) * 60;
                let now = util::now_secs();
                let local = now + tz;
                let day = local.div_euclid(86400) * 86400;
                let mut best: Option<i64> = None;
                for t in r.str_or("daily_times", "").split(',') {
                    let t = t.trim();
                    let (hh, mm) = t.split_once(':').unwrap_or((t, "0"));
                    let (Ok(h), Ok(m)) = (hh.trim().parse::<i64>(), mm.trim().parse::<i64>()) else { continue };
                    for d in 0..2 {
                        let at = day + d * 86400 + h * 3600 + m * 60 - tz;
                        if at > now && at > started + 90 {
                            best = Some(best.map_or(at, |b: i64| b.min(at)));
                        }
                    }
                }
                best
            }
            _ => None,
        }
    }

    /// The restart time shown in the app: the locked-in one if planned, else computed.
    pub fn planned_restart(&self) -> Option<i64> {
        if let Some((t, _)) = &self.rt.lock().unwrap().restart_target {
            return Some(*t);
        }
        self.next_restart()
    }

    /// Called every second: send restart warnings and restart when it's time.
    pub fn restart_tick(self: &Arc<Self>) {
        if self.status() != Status::Running {
            return;
        }
        let key = self.p().get("restart").map(|r| r.to_string()).unwrap_or_default();
        let current = self.rt.lock().unwrap().restart_target.clone();
        let at = match current {
            Some((t, k)) if k == key => t,
            _ => {
                // (Re)plan: first time, or the schedule settings changed.
                let n = self.next_restart();
                let mut rt = self.rt.lock().unwrap();
                rt.warned.clear();
                match n {
                    Some(t) => {
                        rt.restart_target = Some((t, key));
                        t
                    }
                    None => {
                        rt.restart_target = None;
                        return;
                    }
                }
            }
        };
        let left = at - util::now_secs();
        let r = self.p().get("restart").cloned().unwrap_or_else(Json::obj);
        let mut warns: Vec<i64> = r.str_or("warnings", "").split(',').filter_map(|w| w.trim().parse().ok()).collect();
        warns.sort_unstable_by(|a, b| b.cmp(a));
        if left <= 0 {
            self.note("Scheduled restart.");
            self.rt.lock().unwrap().scheduled_restart = true;
            self.stop();
            return;
        }
        let due: Option<i64> = {
            let mut rt = self.rt.lock().unwrap();
            let mut hit = None;
            for w in &warns {
                if left <= *w && !rt.warned.contains(w) {
                    hit = Some(hit.map_or(*w, |h: i64| h.min(*w)));
                    rt.warned.push(*w);
                }
            }
            hit
        };
        if due.is_some() {
            let msg = r
                .str_or("warn_msg", "Server restarting in {time}!")
                .replace("{time}", &time_words(left))
                .replace("{down}", &r.i64_or("downtime_min", 0).to_string());
            self.broadcast(&msg);
        }
    }

    pub fn stop(self: &Arc<Self>) {
        {
            let mut rt = self.rt.lock().unwrap();
            if !matches!(rt.status, Status::Starting | Status::Running) {
                if rt.status == Status::Crashed {
                    rt.status = Status::Stopped;
                }
                return;
            }
            rt.stop_requested = true;
            rt.status = Status::Stopping;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let secs = me.p().i64_or("stop_timeout", 90).max(10);
            let pid = me.rt.lock().unwrap().pid;
            let mut polite = false; // closed with Ctrl+C
            let mut windows_at = 100; // when to try closing its windows (quarter seconds)
            if me.is_mc() {
                me.send("stop");
            } else {
                let g = crate::games::of(&me);
                let (how, text) = g.map(|g| (g.str_or("exit", "close"), g.str_or("exits", "stop"))).unwrap_or(("close".into(), String::new()));
                let up = { let rt = me.rt.lock().unwrap(); rt.rcon.is_none() || rt.rcon_up };
                match how.as_str() {
                    "text" if up => {
                        me.send(&text);
                    }
                    "kill" => {
                        me.kill();
                        return;
                    }
                    _ => {
                        polite = true;
                        if !crate::sys::ask_to_close(pid) {
                            windows_at = 0; // no console: this is the only polite way
                        }
                    }
                }
            }
            // Without a console a server either reacts to the request soon or never does.
            let secs = if windows_at == 0 { secs.min(45) } else { secs };
            for i in 0..secs * 4 {
                if !me.is_mc() && i == 60 && !polite {
                    crate::sys::ask_to_close(pid);
                }
                // Ctrl+Break: some servers only listen to this one
                if !me.is_mc() && polite && windows_at != 0 && i == 48 {
                    crate::sys::ask_harder(pid);
                }
                if !me.is_mc() && !polite && i == 100 {
                    crate::sys::ask_harder(pid);
                }
                if !me.is_mc() && i == windows_at {
                    crate::sys::close_windows(pid);
                }
                std::thread::sleep(Duration::from_millis(250));
                if !me.is_running() {
                    return;
                }
            }
            me.note(&format!("Server didn't stop within {} seconds; forcing it to close.", secs));
            me.kill();
        });
    }

    pub fn restart(self: &Arc<Self>) {
        self.rt.lock().unwrap().restart_requested = true;
        self.stop();
    }

    pub fn kill(&self) {
        let (child, pid) = {
            let mut rt = self.rt.lock().unwrap();
            rt.stop_requested = true;
            (rt.child.clone(), rt.pid)
        };
        if !self.is_mc() {
            crate::sys::kill_tree(pid);
        }
        if let Some(c) = child {
            let _ = c.lock().unwrap().kill();
        }
    }

    // ------------------------------------------------------------ other games
    /// Follow a game server: its remote console, its log file, and whether it's up.
    fn watch_game(self: &Arc<Self>) {
        let Some(g) = crate::games::of(self) else { return };
        *self.pats.lock().unwrap() = ["ready", "join", "leave"].map(|k| crate::games::regex(&g.str_or(k, "")));
        if let Some(t) = crate::games::rcon_target(self, &g) {
            let (tx, rx) = mpsc::channel();
            self.rt.lock().unwrap().rcon = Some(tx);
            let me = Arc::downgrade(self);
            crate::rcon::run(self.clone(), t, rx, move || {
                if let Some(me) = me.upgrade() {
                    me.rt.lock().unwrap().rcon_up = true;
                    me.game_ready();
                }
            });
        }
        let started = self.rt.lock().unwrap().started_at;
        let tail = g.str_or("tail", "");
        if !tail.is_empty() {
            let me = self.clone();
            let pat = crate::games::expand(self, &g, &tail);
            std::thread::spawn(move || me.follow_log(pat, started));
        }
        let me = self.clone();
        std::thread::spawn(move || {
            // Most windows come up early, error boxes at any time
            for n in 0u64.. {
                std::thread::sleep(Duration::from_millis(if n < 120 { 500 } else { 5000 }));
                let pid = { let rt = me.rt.lock().unwrap(); if rt.started_at != started || rt.pid == 0 { return } rt.pid };
                if let Some(t) = crate::sys::tidy_windows(pid) {
                    if me.rt.lock().unwrap().stop_requested {
                        crate::sys::kill_tree(pid);
                        return;
                    }
                    me.note(&format!("The server stopped at an error box. {}", t));
                    crate::sys::kill_tree(pid);
                    return;
                }
            }
        });
        // No "ready" line, or a changed one: it's up once its port is open, or after a while.
        let me = self.clone();
        let has_ready = !g.str_or("ready", "").is_empty();
        let now = g.str_or("rmode", "") == "Immediate";
        std::thread::spawn(move || {
            let mut n = 0;
            loop {
                std::thread::sleep(Duration::from_secs(if now { 2 } else { 5 }));
                n += 1;
                let st = { let rt = me.rt.lock().unwrap(); if rt.started_at != started { return } rt.status };
                if st != Status::Starting {
                    return;
                }
                let open = || { let l = crate::sys::listening(); let p = me.port(); l.iter().any(|x| x.1 == p) };
                if now && n * 2 > 90 || n * 5 > 600 || (!has_ready || now || n * 5 > 90) && (open() || crate::query::of(&me, 400).is_some()) {
                    me.game_ready();
                    return;
                }
            }
        });
    }

    fn game_ready(&self) {
        let mut rt = self.rt.lock().unwrap();
        if rt.status != Status::Starting {
            return;
        }
        rt.status = Status::Running;
        rt.warned.clear();
        rt.restart_target = None;
        let t = util::now_secs() - rt.started_at;
        drop(rt);
        self.note(&format!("The server is up (took {}).", time_words(t)));
    }

    /// Show a log file in the console as it grows. The last path part may hold one *.
    fn follow_log(self: Arc<Self>, pat: String, started: i64) {
        use std::io::{Read, Seek, SeekFrom};
        let pat = PathBuf::from(expand_env(&pat));
        let (dir, name) = (pat.parent().map(|p| p.to_path_buf()).unwrap_or_default(), pat.file_name().unwrap_or_default().to_string_lossy().into_owned());
        let (a, b) = name.split_once('*').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((name.clone(), None));
        let mut cur: Option<(PathBuf, u64)> = None;
        let mut rest: Vec<u8> = vec![];
        loop {
            std::thread::sleep(Duration::from_millis(700));
            if !self.is_running() || self.rt.lock().unwrap().started_at != started {
                return;
            }
            let newest = std::fs::read_dir(&dir).ok().and_then(|rd| {
                rd.flatten()
                    .filter(|e| { let n = e.file_name().to_string_lossy().into_owned(); match &b { Some(b) => n.starts_with(&a) && n.ends_with(b.as_str()), None => n == a } })
                    .map(|e| (util::mtime_secs(&e.path()), e.path()))
                    .filter(|x| x.0 >= started - 2)
                    .max()
            });
            let Some((_, p)) = newest else { continue };
            if cur.as_ref().map(|c| c.0 != p).unwrap_or(true) {
                cur = Some((p.clone(), 0));
                rest.clear();
            }
            let c = cur.as_mut().unwrap();
            let Ok(mut f) = std::fs::File::open(&p) else { continue };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            if len < c.1 {
                c.1 = 0;
            }
            if len == c.1 || f.seek(SeekFrom::Start(c.1)).is_err() {
                continue;
            }
            let mut buf = vec![];
            let n = f.take(4 << 20).read_to_end(&mut buf).unwrap_or(0);
            c.1 += n as u64;
            rest.extend(buf);
            while let Some(i) = rest.iter().position(|x| *x == b'\n') {
                let l: Vec<u8> = rest.drain(..=i).collect();
                let l = strip_ansi(String::from_utf8_lossy(&l).trim_end());
                if !l.is_empty() {
                    self.on_line(l);
                }
            }
        }
    }

    fn on_game_line(self: &Arc<Self>, line: String) {
        let pats = self.pats.lock().unwrap().clone();
        let hit = |i: usize| -> Option<Option<String>> {
            let c = pats[i].as_ref()?.captures(&line).ok()??;
            Some(c.name("username").or(c.name("userid")).map(|m| m.as_str().trim().to_string()).filter(|x| !x.is_empty()))
        };
        if hit(0).is_some() {
            self.game_ready();
        }
        // "Failed to load native lib: msvcr100.dll, Error Code: 126": some then just hang
        if (line.contains(".dll") && (line.contains("Error Code: 126") || line.contains("The specified module could not be found")) || line.starts_with("Failed to load jvm.dll")) && self.status() == Status::Starting {
            self.push_line(line);
            let me = self.clone();
            std::thread::spawn(move || {
                if me.p().bool_or("parts_tried", false) {
                    return;
                }
                me.note("A Windows part this server needs is missing.");
                me.rt.lock().unwrap().stop_requested = true;
                me.kill();
                for _ in 0..40 {
                    if !me.is_running() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                crate::doctor::install_parts(&me);
            });
            return;
        }
        if let Some(Some(n)) = hit(1) {
            let mut rt = self.rt.lock().unwrap();
            rt.online.insert(n.clone(), util::now_secs());
            rt.players_since_backup = true;
            drop(rt);
            self.seen(&n);
        } else if let Some(n) = hit(2) {
            let mut rt = self.rt.lock().unwrap();
            match n {
                Some(n) => {
                    rt.online.remove(&n);
                }
                // some games only log an id we can't match: with one player it's them
                None if rt.online.len() == 1 => rt.online.clear(),
                None => {}
            }
        }
        self.push_line(line);
    }

    fn keep_difficulty(&self, d: &str) {
        let mut pr = self.props();
        let Some(old) = pr.get("difficulty") else { return };
        let numeric = old.trim().parse::<i64>().is_ok();
        let v = if numeric { crate::catalog::difficulty_num(d).to_string() } else { d.to_string() };
        if old.trim() != v {
            pr.set("difficulty", &v);
            let _ = pr.save(&self.props_path());
        }
    }

    // ------------------------------------------------------------ log events
    pub fn on_line(self: &Arc<Self>, line: String) {
        if !self.is_mc() {
            return self.on_game_line(line);
        }
        let msg = log_message(&line).to_string();
        // waiters first
        {
            let mut rt = self.rt.lock().unwrap();
            let mut hit = None;
            for (i, w) in rt.waiters.iter().enumerate() {
                if (w.pred)(&msg) {
                    let _ = w.tx.send(msg.clone());
                    hit = Some(i);
                    break;
                }
            }
            if let Some(i) = hit {
                rt.waiters.remove(i);
            }
        }
        self.push_line(line.clone());

        if msg.starts_with("Done (") && msg.contains(")!") {
            {
                let mut rt = self.rt.lock().unwrap();
                rt.status = Status::Running;
                rt.warned.clear();
                rt.restart_target = None;
            }
            let p = self.p();
            if p.bool_or("rules_on_start", false) {
                for kv in p.str_or("rules", "").split(';') {
                    if let Some((k, v)) = kv.split_once('=') {
                        let (k, v) = (k.trim(), v.trim());
                        if !k.is_empty() && !v.is_empty() && !k.contains(' ') && !v.contains(' ') {
                            let (k, v) = crate::catalog::rule_for(&self.mc_version(), k, v);
                            self.send(&format!("gamerule {} {}", k, v));
                        }
                    }
                }
            }
            return;
        }
        // Minecraft goes back to server.properties' difficulty on every start, so a change
        // made in the game or the console has to be written there too.
        if let Some(d) = difficulty_set(&msg) {
            self.keep_difficulty(d);
            return;
        }
        if let Some(rest) = msg.strip_prefix("UUID of player ") {
            if let Some((name, uuid)) = rest.split_once(" is ") {
                let mut st = self.store.lock().unwrap();
                if st.get("uuids").is_none() {
                    st.set("uuids", Json::obj());
                }
                st.get_mut("uuids").unwrap().set(name.trim(), uuid.trim());
            }
            return;
        }
        if let Some(name) = msg.strip_suffix(" joined the game") {
            let name = name.trim().to_string();
            if is_player_name(&name) {
                let mut rt = self.rt.lock().unwrap();
                rt.online.insert(name.clone(), util::now_secs());
                rt.players_since_backup = true;
                drop(rt);
                self.seen(&name);
            }
            return;
        }
        if let Some(name) = msg.strip_suffix(" left the game") {
            let name = name.trim().to_string();
            self.rt.lock().unwrap().online.remove(&name);
            self.seen(&name);
            return;
        }
        // chat
        let chat = msg.trim_start_matches("[Not Secure] ");
        if chat.starts_with('<') {
            if let Some(end) = chat.find("> ") {
                let who = chat[1..end].to_string();
                let text = chat[end + 2..].trim().to_string();
                if text.starts_with('!') && is_player_name(&who) && self.p().bool_or("teleport_commands", true) {
                    let me = self.clone();
                    std::thread::spawn(move || me.chat_command(&who, &text));
                }
            }
            return;
        }
        // deaths
        let online = self.online();
        for name in online {
            if let Some(rest) = msg.strip_prefix(&format!("{} ", name)) {
                if is_death_message(rest) {
                    let me = self.clone();
                    let cause = msg.clone();
                    std::thread::spawn(move || me.on_death(&name, &cause));
                }
                break;
            }
        }
    }

    fn seen(&self, name: &str) {
        {
            let mut st = self.store.lock().unwrap();
            if st.get("last_seen").is_none() {
                st.set("last_seen", Json::obj());
            }
            st.get_mut("last_seen").unwrap().set(name, util::now_secs());
        }
        self.save_store();
    }

    fn on_death(self: &Arc<Self>, name: &str, cause: &str) {
        let loc = self.get_pos(name);
        let mut st = self.store.lock().unwrap();
        for k in ["deaths", "back"] {
            if st.get(k).is_none() {
                st.set(k, Json::obj());
            }
        }
        let mut d = Json::obj().with("time", util::now_secs()).with("cause", cause);
        if let Some(l) = &loc {
            d = d.with("x", l.x).with("y", l.y).with("z", l.z).with("dim", l.dim.clone());
            st.get_mut("back").unwrap().set(name, l.to_json());
        }
        st.get_mut("deaths").unwrap().set(name, d);
        drop(st);
        self.save_store();
        if loc.is_some() && self.p().bool_or("teleport_commands", true) {
            self.tell(name, "You died. Type !back to return to where you died.", "yellow");
        }
    }

    // ------------------------------------------------------------ positions
    pub fn get_pos(&self, name: &str) -> Option<Loc> {
        if self.modern() {
            let n1 = name.to_string();
            let pos = self.send_wait(
                &format!("data get entity {} Pos", name),
                move |m| (m.starts_with(&format!("{} has the following entity data: [", n1))) || m.starts_with("No entity was found"),
                3000,
            )?;
            let nums = parse_nums(pos.split(": ").nth(1).unwrap_or(""));
            if nums.len() < 3 {
                return None;
            }
            let n2 = name.to_string();
            let dim = self
                .send_wait(
                    &format!("data get entity {} Dimension", name),
                    move |m| m.starts_with(&format!("{} has the following entity data: ", n2)) && !m.contains(": ["),
                    3000,
                )
                .map(|d| {
                    let v = d.rsplit(": ").next().unwrap_or("").trim().trim_matches('"').to_string();
                    match v.as_str() {
                        "0" | "0i" => "minecraft:overworld".to_string(),
                        "-1" | "-1i" => "minecraft:the_nether".to_string(),
                        "1" | "1i" => "minecraft:the_end".to_string(),
                        _ => v,
                    }
                })
                .unwrap_or_else(|| "minecraft:overworld".into());
            Some(Loc { x: nums[0], y: nums[1], z: nums[2], dim })
        } else {
            // 1.12: "tp X ~ ~ ~" answers "Teleported X to x, y, z"
            let n = name.to_string();
            let r = self.send_wait(&format!("tp {} ~ ~ ~", name), move |m| m.starts_with(&format!("Teleported {} to ", n)) || m.contains("cannot be found"), 3000)?;
            let nums = parse_nums(r.rsplit(" to ").next().unwrap_or(""));
            if nums.len() < 3 {
                return None;
            }
            Some(Loc { x: nums[0], y: nums[1], z: nums[2], dim: "minecraft:overworld".into() })
        }
    }

    pub fn teleport(&self, name: &str, l: &Loc) {
        if self.modern() {
            self.send(&format!("execute in {} run tp {} {:.3} {:.3} {:.3}", l.dim, name, l.x, l.y, l.z));
        } else {
            self.send(&format!("tp {} {:.3} {:.3} {:.3}", name, l.x, l.y, l.z));
        }
    }

    fn set_back(&self, name: &str, l: &Loc) {
        let mut st = self.store.lock().unwrap();
        if st.get("back").is_none() {
            st.set("back", Json::obj());
        }
        st.get_mut("back").unwrap().set(name, l.to_json());
    }

    pub fn spawn_loc(&self) -> Loc {
        let mut l = Loc { x: 0.5, y: 80.0, z: 0.5, dim: "minecraft:overworld".into() };
        if let Ok((_, t, _)) = crate::nbt::read_file(&self.world_dir().join("level.dat")) {
            if let Some(d) = t.get("Data") {
                if let (Some(x), Some(y), Some(z)) = (d.get("SpawnX"), d.get("SpawnY"), d.get("SpawnZ")) {
                    l.x = x.as_f64().unwrap_or(0.0) + 0.5;
                    l.y = y.as_f64().unwrap_or(80.0);
                    l.z = z.as_f64().unwrap_or(0.0) + 0.5;
                } else if let Some(crate::nbt::Tag::Compound(_)) = d.get("spawn") {
                    if let Some(crate::nbt::Tag::IntArray(p)) = d.get("spawn").and_then(|s| s.get("pos")) {
                        if p.len() == 3 {
                            l.x = p[0] as f64 + 0.5;
                            l.y = p[1] as f64;
                            l.z = p[2] as f64 + 0.5;
                        }
                    }
                    if let Some(crate::nbt::Tag::String(dim)) = d.get("spawn").and_then(|s| s.get("dimension")) {
                        l.dim = dim.clone();
                    }
                }
            }
        }
        l
    }

    // ------------------------------------------------------------ chat commands
    fn chat_command(self: &Arc<Self>, who: &str, text: &str) {
        let mut parts = text.split_whitespace();
        let cmd = parts.next().unwrap_or("").to_lowercase();
        let arg = parts.next().map(|s| s.to_string());
        let known = ["!help", "!tpa", "!tpaccept", "!tpyes", "!tpdeny", "!tpno", "!back", "!spawn", "!home", "!sethome", "!delhome", "!homes"];
        if !known.contains(&cmd.as_str()) {
            return;
        }
        let too_fast = {
            let mut rt = self.rt.lock().unwrap();
            let now = util::now_ms();
            let last = rt.cooldown.get(who).copied().unwrap_or(0);
            if now - last < 1000 {
                true
            } else {
                rt.cooldown.insert(who.to_string(), now);
                false
            }
        };
        if too_fast {
            self.tell(who, "Slow down a moment, then try again.", "red");
            return;
        }
        match cmd.as_str() {
            "!help" => {
                self.tell(who, "Commands: !tpa <player>, !tpaccept, !tpdeny, !back, !spawn, !sethome [name], !home [name], !homes, !delhome [name]", "aqua");
            }
            "!tpa" => {
                let Some(target) = arg else {
                    self.tell(who, "Usage: !tpa <player>", "red");
                    return;
                };
                let online = self.online();
                let Some(target) = online.iter().find(|n| n.eq_ignore_ascii_case(&target)).cloned() else {
                    self.tell(who, &format!("{} isn't online.", target), "red");
                    return;
                };
                if target == who {
                    self.tell(who, "You can't teleport to yourself.", "red");
                    return;
                }
                {
                    let mut rt = self.rt.lock().unwrap();
                    rt.tpa.retain(|r| r.from != who);
                    rt.tpa.push(TpaReq { from: who.to_string(), to: target.clone(), at: util::now_secs() });
                }
                self.tell(who, &format!("Request sent to {}. It expires in 60 seconds.", target), "green");
                self.tell(&target, &format!("{} wants to teleport to you. Type !tpaccept or !tpdeny.", who), "gold");
            }
            "!tpaccept" | "!tpyes" | "!tpdeny" | "!tpno" => {
                let req = {
                    let mut rt = self.rt.lock().unwrap();
                    let now = util::now_secs();
                    rt.tpa.retain(|r| now - r.at <= 60);
                    let pos = rt.tpa.iter().rposition(|r| r.to == who && arg.as_ref().map(|a| a.eq_ignore_ascii_case(&r.from)).unwrap_or(true));
                    pos.map(|i| rt.tpa.remove(i))
                };
                let Some(req) = req else {
                    self.tell(who, "You have no teleport requests.", "red");
                    return;
                };
                if cmd == "!tpdeny" || cmd == "!tpno" {
                    self.tell(who, &format!("Denied {}'s request.", req.from), "yellow");
                    self.tell(&req.from, &format!("{} denied your request.", who), "red");
                    return;
                }
                if !self.online().contains(&req.from) {
                    self.tell(who, &format!("{} is no longer online.", req.from), "red");
                    return;
                }
                let dest = self.get_pos(who);
                let from_loc = self.get_pos(&req.from);
                match dest {
                    Some(d) => {
                        if let Some(f) = from_loc {
                            if !self.modern() && f.dim != d.dim {
                                self.tell(&req.from, "Can't teleport between dimensions on this Minecraft version.", "red");
                                return;
                            }
                            self.set_back(&req.from, &f);
                            self.save_store();
                        }
                        self.teleport(&req.from, &d);
                        self.tell(&req.from, &format!("Teleported to {}.", who), "green");
                        self.tell(who, &format!("{} teleported to you.", req.from), "green");
                    }
                    None => self.tell(who, "Couldn't read your position. Try again.", "red"),
                }
            }
            "!back" => {
                let back = self.store.lock().unwrap().get("back").and_then(|b| b.get(who)).and_then(Loc::from_json);
                match back {
                    Some(b) => {
                        let cur = self.get_pos(who);
                        if let Some(c) = &cur {
                            if !self.modern() && c.dim != b.dim {
                                self.tell(who, "Can't teleport between dimensions on this Minecraft version.", "red");
                                return;
                            }
                        }
                        self.teleport(who, &b);
                        if let Some(c) = cur {
                            self.set_back(who, &c);
                            self.save_store();
                        }
                        self.tell(who, &format!("Back to {}.", b.short()), "green");
                    }
                    None => self.tell(who, "Nowhere to go back to yet.", "red"),
                }
            }
            "!spawn" => {
                if let Some(c) = self.get_pos(who) {
                    self.set_back(who, &c);
                    self.save_store();
                }
                let s = self.spawn_loc();
                self.teleport(who, &s);
                self.tell(who, "Teleported to spawn.", "green");
            }
            "!sethome" => {
                let hn = arg.unwrap_or_else(|| "home".into()).to_lowercase();
                let Some(c) = self.get_pos(who) else {
                    self.tell(who, "Couldn't read your position. Try again.", "red");
                    return;
                };
                {
                    let mut st = self.store.lock().unwrap();
                    if st.get("homes").is_none() {
                        st.set("homes", Json::obj());
                    }
                    let homes = st.get_mut("homes").unwrap();
                    if homes.get(who).is_none() {
                        homes.set(who, Json::obj());
                    }
                    let mine = homes.get_mut(who).unwrap();
                    let count = if let Json::Obj(v) = &*mine { v.len() } else { 0 };
                    if mine.get(&hn).is_none() && count >= 5 {
                        drop(st);
                        self.tell(who, "You already have 5 homes. Remove one with !delhome <name>.", "red");
                        return;
                    }
                    mine.set(&hn, c.to_json());
                }
                self.save_store();
                self.tell(who, &format!("Home '{}' set at {}.", hn, c.short()), "green");
            }
            "!home" => {
                let hn = arg.unwrap_or_else(|| "home".into()).to_lowercase();
                let h = self.store.lock().unwrap().get("homes").and_then(|h| h.get(who)).and_then(|h| h.get(&hn)).and_then(Loc::from_json);
                match h {
                    Some(h) => {
                        let cur = self.get_pos(who);
                        if let Some(c) = &cur {
                            if !self.modern() && c.dim != h.dim {
                                self.tell(who, "Can't teleport between dimensions on this Minecraft version.", "red");
                                return;
                            }
                            self.set_back(who, c);
                            self.save_store();
                        }
                        self.teleport(who, &h);
                        self.tell(who, &format!("Welcome home ({}).", hn), "green");
                    }
                    None => self.tell(who, &format!("No home called '{}'. Set one with !sethome {}.", hn, hn), "red"),
                }
            }
            "!homes" => {
                let names: Vec<String> = match self.store.lock().unwrap().get("homes").and_then(|h| h.get(who)) {
                    Some(Json::Obj(v)) => v.iter().map(|(k, _)| k.clone()).collect(),
                    _ => vec![],
                };
                if names.is_empty() {
                    self.tell(who, "You have no homes. Use !sethome.", "yellow");
                } else {
                    self.tell(who, &format!("Your homes: {}", names.join(", ")), "aqua");
                }
            }
            "!delhome" => {
                let hn = arg.unwrap_or_else(|| "home".into()).to_lowercase();
                let removed = {
                    let mut st = self.store.lock().unwrap();
                    match st.get_mut("homes").and_then(|h| h.get_mut(who)) {
                        Some(m) if m.get(&hn).is_some() => {
                            m.remove(&hn);
                            true
                        }
                        _ => false,
                    }
                };
                if removed {
                    self.save_store();
                    self.tell(who, &format!("Removed home '{}'.", hn), "yellow");
                } else {
                    self.tell(who, &format!("No home called '{}'.", hn), "red");
                }
            }
            _ => {}
        }
    }
}

/// %NAME% -> its value
fn expand_env(p: &str) -> String {
    let mut out = String::new();
    for (i, x) in p.split('%').enumerate() {
        match (i % 2, std::env::var(x)) {
            (1, Ok(v)) => out.push_str(&v),
            _ => out.push_str(x),
        }
    }
    out
}

/// 900 -> "15 minutes", 60 -> "1 minute", 30 -> "30 seconds"
pub fn time_words(secs: i64) -> String {
    let s = secs.max(1);
    if s >= 120 && s % 60 == 0 || s >= 300 {
        let m = (s + 30) / 60;
        format!("{} minutes", m)
    } else if s >= 60 && s < 120 && s % 60 == 0 {
        "1 minute".into()
    } else if s == 1 {
        "1 second".into()
    } else {
        format!("{} seconds", s)
    }
}

pub fn is_player_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-' || c == '*')
}

#[cfg(windows)]
pub fn hide_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub fn hide_window(_c: &mut Command) {}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parsing() {
        assert_eq!(log_message("[12:00:00] [Server thread/INFO]: Steve joined the game"), "Steve joined the game");
        assert_eq!(log_message("[12:00:00] [Server thread/INFO] [minecraft/DedicatedServer]: <Steve> !tpa Alex"), "<Steve> !tpa Alex");
        assert_eq!(log_message("[12:00:00 INFO]: Done (3.1s)! For help"), "Done (3.1s)! For help");
        assert!(is_death_message("was slain by Zombie"));
        assert!(is_death_message("drowned"));
        assert!(is_death_message("fell from a high place"));
        assert!(!is_death_message("joined the game"));
        assert!(!is_death_message("has made the advancement [Stone Age]"));
        assert_eq!(parse_nums("[1.5d, 64.0d, -3.25d]"), vec![1.5, 64.0, -3.25]);
        assert_eq!(mc_minor("1.12.2"), 12);
        assert_eq!(mc_minor("26.1"), 26);
        assert_eq!(difficulty_set("The difficulty has been set to Peaceful"), Some("peaceful"));
        assert_eq!(difficulty_set("[Mithril2273: The difficulty has been set to Hard]"), Some("hard"));
        assert_eq!(difficulty_set("<Mithril2273> The difficulty has been set to Hard"), None);
        assert_eq!(difficulty_set("[Server] The difficulty has been set to Hard"), None);
        assert_eq!(difficulty_set("The difficulty is Easy"), None);
        assert_eq!(strip_ansi("\u{1b}[32mhi\u{1b}[0m"), "hi");
    }
}
