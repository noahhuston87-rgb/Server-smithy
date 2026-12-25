//! Tiny HTTP server: the app window and the remote web panel share it.

use crate::app::{App, VERSION};
use crate::json::Json;
use crate::nbt::Tag;
use crate::server::{Server, Status};
use crate::{backups, catalog, extras, jars, players, util};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const INDEX: &str = include_str!("ui/index.html");
const STATIC: &[(&str, &str, &[u8])] = &[
    ("/fonts/ChakraPetch-Regular.ttf", "font/ttf", include_bytes!("ui/fonts/ChakraPetch-Regular.ttf")),
    ("/fonts/ChakraPetch-SemiBold.ttf", "font/ttf", include_bytes!("ui/fonts/ChakraPetch-SemiBold.ttf")),
    ("/fonts/ChakraPetch-Bold.ttf", "font/ttf", include_bytes!("ui/fonts/ChakraPetch-Bold.ttf")),
    ("/fonts/Michroma-Regular.ttf", "font/ttf", include_bytes!("ui/fonts/Michroma-Regular.ttf")),
    ("/logo.png", "image/png", include_bytes!("ui/logo.png")),
    ("/favicon.png", "image/png", include_bytes!("ui/favicon.png")),
];

/// Where the private channel listens (the overlay needs it).
pub static CONTROL_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(8765);

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl Req {
    fn q(&self, k: &str) -> String {
        self.query.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default()
    }
    fn header(&self, k: &str) -> String {
        self.headers.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default()
    }
    fn cookie(&self, k: &str) -> String {
        self.header("cookie")
            .split(';')
            .filter_map(|c| c.trim().split_once('='))
            .find(|(a, _)| *a == k)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    }
    fn json(&self) -> Json {
        Json::parse(&String::from_utf8_lossy(&self.body)).unwrap_or_else(|_| Json::obj())
    }
}

pub struct Resp {
    status: u16,
    ctype: &'static str,
    body: Vec<u8>,
    headers: Vec<String>,
}
fn ok(j: Json) -> Resp {
    Resp { status: 200, ctype: "application/json; charset=utf-8", body: j.to_string().into_bytes(), headers: vec![] }
}
fn err(code: u16, msg: &str) -> Resp {
    Resp { status: code, ctype: "application/json; charset=utf-8", body: Json::obj().with("error", msg).to_string().into_bytes(), headers: vec![] }
}
fn res(r: Result<Json, String>) -> Resp {
    match r {
        Ok(j) => ok(j),
        Err(e) => err(400, &e),
    }
}
fn done() -> Json {
    Json::obj().with("ok", true)
}

fn read_req(stream: &mut TcpStream) -> Option<Req> {
    let mut r = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = vec![];
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        if headers.len() > 100 {
            return None;
        }
    }
    let len: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    if len > 1 << 30 {
        return None;
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).ok()?;
    let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
    let query = qs
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (util::url_decode(k), util::url_decode(v))
        })
        .collect();
    Some(Req { method, path: util::url_decode(path), query, headers, body })
}

fn write_resp(stream: &mut TcpStream, r: Resp) {
    let reason = match r.status {
        200 => "OK",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{}X-Frame-Options: DENY\r\nConnection: close\r\n",
        r.status,
        reason,
        r.ctype,
        r.body.len(),
        if r.headers.iter().any(|h| h.starts_with("Cache-Control")) { "" } else { "Cache-Control: no-store\r\n" }
    );
    for h in &r.headers {
        head.push_str(h);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&r.body);
    let _ = stream.flush();
}

/// Last time the UI talked to us (used to decide when to quit after the window closes).
pub static LAST_UI: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

static REMOTE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static REMOTE_PORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (Re)start the web panel listener from the current settings.
pub fn apply_remote(app: &Arc<App>) -> String {
    use std::sync::atomic::Ordering;
    let gen = REMOTE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let old = REMOTE_PORT.swap(0, Ordering::SeqCst);
    if old > 0 {
        let _ = TcpStream::connect_timeout(&format!("127.0.0.1:{}", old).parse().unwrap(), std::time::Duration::from_millis(300));
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    if !app.setting("remote_enabled").as_bool().unwrap_or(false) {
        return "The web panel is off.".into();
    }
    if app.setting("remote_password").as_str().unwrap_or("").is_empty() {
        return "Set a password to turn on the web panel.".into();
    }
    let rp = app.setting("remote_port").as_i64().unwrap_or(8642) as u16;
    let host = if app.setting("remote_lan").as_bool().unwrap_or(true) { "0.0.0.0" } else { "127.0.0.1" };
    match TcpListener::bind((host, rp)) {
        Ok(l) => {
            REMOTE_PORT.store(rp as u64, Ordering::SeqCst);
            app.log(&format!("Web panel listening on port {}", rp));
            serve_gen(app.clone(), l, true, gen);
            format!("The web panel is on (port {}).", rp)
        }
        Err(e) => {
            app.log(&format!("Web panel couldn't use port {}: {}", rp, e));
            format!("Couldn't use port {}: {}", rp, e)
        }
    }
}

pub fn serve(app: Arc<App>, listener: TcpListener, remote: bool) {
    serve_gen(app, listener, remote, 0)
}

fn serve_gen(app: Arc<App>, listener: TcpListener, remote: bool, gen: u64) {
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            if remote && REMOTE_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
                break; // settings changed: this listener is retired
            }
            let app = app.clone();
            std::thread::spawn(move || {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(60)));
                if let Some(req) = read_req(&mut s) {
                    let resp = handle(&app, &req, remote);
                    write_resp(&mut s, resp);
                }
            });
        }
    });
}

fn authed(app: &App, req: &Req, remote: bool) -> bool {
    let c = req.cookie("smithy");
    if !remote && (c == app.local_token || req.q("k") == app.local_token) {
        return true;
    }
    !c.is_empty() && app.sessions.lock().unwrap().contains(&c)
}

/// Used by the app's own window: run a command directly, no network involved.
/// `path` may carry a query ("s/My server/mods?folder=mods").
pub fn call(app: &Arc<App>, post: bool, path: &str, body: &Json) -> Result<Json, String> {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let query = q.split('&').filter(|x| !x.is_empty()).map(|kv| { let (k, v) = kv.split_once('=').unwrap_or((kv, "")); (k.to_string(), util::url_decode(v)) }).collect();
    let req = Req { method: if post { "POST" } else { "GET" }.into(), path: format!("/api/{}", p), query, headers: vec![], body: if post { body.to_string().into_bytes() } else { vec![] } };
    let r = api(app, &req, false).ok_or("unknown command")?;
    let j = Json::parse(&String::from_utf8_lossy(&r.body)).unwrap_or_else(|_| Json::obj());
    if r.status >= 400 { Err(j.str_or("error", "Something went wrong")) } else { Ok(j) }
}

fn handle(app: &Arc<App>, req: &Req, remote: bool) -> Resp {
    // Block cross-site requests (a web page poking at localhost).
    let origin = req.header("origin");
    if req.method == "POST" && !origin.is_empty() {
        let host = req.header("host");
        if !origin.ends_with(&format!("//{}", host)) {
            return err(401, "cross-site request blocked");
        }
    }
    if !remote {
        // The private channel on this PC: a second copy of the app, the installer and the
        // overlay use it. The interface itself is the app's own window.
        if req.path == "/api/ping" {
            return ok(Json::obj().with("app", "server-smithy").with("version", VERSION));
        }
        if !authed(app, req, false) {
            return err(401, "not allowed");
        }
        return match req.path.as_str() {
            "/api/show" => {
                crate::gui::show();
                ok(done())
            }
            "/api/quit" | "/api/overlay/state" | "/api/overlay/pos" => api(app, req, false).unwrap_or_else(|| err(404, "unknown")),
            _ => err(404, "unknown"),
        };
    }
    if req.path == "/" || req.path == "/index.html" {
        return Resp { status: 200, ctype: "text/html; charset=utf-8", body: INDEX.as_bytes().to_vec(), headers: vec![] };
    }
    if let Some((_, ct, data)) = STATIC.iter().find(|(p, _, _)| *p == req.path) {
        let mut r = Resp { status: 200, ctype: ct, body: data.to_vec(), headers: vec![] };
        r.headers.push("Cache-Control: max-age=86400".into());
        return r;
    }
    if req.path == "/api/ping" {
        return ok(Json::obj().with("app", "server-smithy").with("version", VERSION));
    }
    if req.path == "/api/login" && req.method == "POST" {
        let pw = app.setting("remote_password");
        let pw = pw.as_str().unwrap_or("");
        let given = req.json().str_or("password", "");
        if pw.is_empty() {
            return err(401, "Remote access has no password set. Set one in the app's Settings first.");
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        if given != pw {
            return err(401, "Wrong password");
        }
        let t = util::token();
        app.sessions.lock().unwrap().push(t.clone());
        let mut r = ok(done());
        r.headers.push(format!("Set-Cookie: smithy={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000", t));
        return r;
    }
    if !req.path.starts_with("/api/") {
        return err(404, "not found");
    }
    if !authed(app, req, remote) {
        return err(401, "login required");
    }
    LAST_UI.store(util::now_secs(), std::sync::atomic::Ordering::Relaxed);
    match api(app, req, remote) {
        Some(r) => r,
        None => err(404, "unknown endpoint"),
    }
}

/// Who is on: from the log when the game says so there, else from the server's own answer.
fn names(rt: &crate::server::Runtime) -> Vec<Json> {
    if rt.online.is_empty() {
        return rt.live.iter().flat_map(|l| l.names.iter()).map(|n| Json::from(n.as_str())).collect();
    }
    rt.online.keys().map(|k| Json::from(k.as_str())).collect()
}

fn summary(s: &Arc<Server>) -> Json {
    let p = s.p();
    let (game, game_name, mc) = (s.game(), s.game_name(), s.is_mc());
    let hard = !mc && crate::games::info(&game).map(|g| g.i64_or("hard", 0) == 1).unwrap_or(false);
    let rt = s.rt.lock().unwrap();
    Json::obj()
        .with("game", game)
        .with("game_name", game_name)
        .with("minecraft", mc)
        .with("needs_login", p.bool_or("needs_login", false))
        .with("installed_at", p.i64_or("installed_at", 0))
        .with("step", rt.step.clone())
        .with("players", rt.live.as_ref().map(|l| l.players).unwrap_or(0).max(rt.online.len() as i64))
        .with("players_max", rt.live.as_ref().map(|l| l.max).filter(|m| *m > 0))
        .with("map", rt.live.as_ref().map(|l| l.map.clone()).unwrap_or_default())
        .with("live", rt.live.is_some())
        .with("router_open", p.bool_or("router_open", false))
        .with("hard_stop", hard)
        .with("last_exit", rt.last_exit)
        .with("progress", rt.progress.as_ref().map(|x| x.0.clone()))
        .with("progress_part", rt.progress.as_ref().map(|x| x.1 as f64).unwrap_or(-1.0))
        .with("id", s.id.clone())
        .with("name", p.str_or("name", &s.id))
        .with("status", rt.status.as_str())
        .with("port", Json::Null)
        .with("online", Json::Arr(names(&rt)))
        .with("started_at", rt.started_at)
        .with("mc_version", p.str_or("mc_version", ""))
        .with("loader", p.str_or("loader", ""))
        .with("backup_running", rt.backup_running)
        .with("max_ram_mb", p.i64_or("max_ram_mb", 4096))
        .with("mem_mb", rt.mem_mb)
        .with("sleeping", rt.sleeping)
}

fn api(app: &Arc<App>, req: &Req, remote: bool) -> Option<Resp> {
    let parts: Vec<&str> = req.path.trim_start_matches("/api/").split('/').collect();
    let post = req.method == "POST";
    let b = req.json();
    Some(match (parts.as_slice(), post) {
        (["state"], false) => {
            let list: Vec<Json> = app
                .list()
                .iter()
                .map(|s| {
                    let mut j = summary(s);
                    j.set("port", s.port());
                    j.set("next_restart", s.planned_restart());
                    j
                })
                .collect();
            ok(Json::obj()
                .with("version", VERSION)
                .with("home", app.home.to_string_lossy().into_owned())
                .with("remote", remote)
                .with("servers", Json::Arr(list)))
        }
        (["tz"], true) => {
            util::TZ_OFFSET_MIN.store(b.i64_or("offset", 0), std::sync::atomic::Ordering::Relaxed);
            ok(done())
        }
        (["settings"], false) => {
            let mut s = app.settings.lock().unwrap().clone();
            for k in ["remote_password", "anthropic_api_key", "curseforge_api_key"] {
                if remote || k != "remote_password" {
                    let has = !s.str_or(k, "").is_empty();
                    s.set(&format!("{}_set", k), has);
                    if remote {
                        s.set(k, if has { "********" } else { "" });
                    }
                }
            }
            let bd = s.str_or("backup_dir", "");
            s.set("backup_dir_ok", bd.is_empty() || std::path::Path::new(&bd).is_dir());
            s.set("start_with_windows", crate::sys::start_with_windows());
            s.set("app_dir", std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_string_lossy().into_owned())).unwrap_or_default());
            ok(s.with("lan_ips", Json::Arr(lan_ips().into_iter().map(Json::from).collect())))
        }
        (["settings"], true) => {
            if remote {
                return Some(err(400, "App settings can only be changed on the PC."));
            }
            if let Some(d) = b.get("backup_dir").and_then(|v| v.as_str()) {
                return Some(res(app.set_backup_dir(d).map(|m| done().with("note", m))));
            }
            {
                let mut s = app.settings.lock().unwrap();
                for k in ["remote_enabled", "remote_port", "remote_password", "theme", "remote_lan", "remote_admin", "keep_running", "anthropic_api_key", "claude_model", "curseforge_api_key", "main_launcher", "launcher_paths"] {
                    if let Some(v) = b.get(k) {
                        s.set(k, v.clone());
                    }
                }
            }
            app.save_settings();
            let note = if b.get("remote_enabled").is_some() || b.get("remote_port").is_some() || b.get("remote_lan").is_some() || b.get("remote_password").is_some() { apply_remote(app) } else { "Saved.".into() };
            if let Some(v) = b.get("start_with_windows").and_then(|v| v.as_bool()) {
                if let Err(e) = crate::sys::set_start_with_windows(v) {
                    return Some(err(400, &e));
                }
            }
            ok(done().with("note", note))
        }
        (["quit"], true) => {
            if remote {
                return Some(err(400, "Can only quit from the PC."));
            }
            let app2 = app.clone();
            std::thread::spawn(move || crate::shutdown(&app2));
            ok(done())
        }
        (["javas"], false) => ok(Json::Arr(jars::find_javas())),
        (["diag-all"], false) => ok(extras::diagnostics_all(app)),
        (["java-download"], true) => {
            crate::appops::download_java(app, b.i64_or("version", 17) as u32);
            ok(done())
        }
        (["java-jobs"], false) => ok(crate::appops::java_jobs()),
        (["addresses"], false) => ok(Json::Arr(crate::appops::addresses())),
        (["start-all"], true) => {
            let mut errs = vec![];
            for s in app.list() {
                if !s.is_running() {
                    if let Err(e) = s.start() {
                        errs.push(format!("{}: {}", s.name(), if e == "EULA_NEEDED" { "accept the EULA first".to_string() } else { e }));
                    }
                }
            }
            ok(done().with("errors", Json::Arr(errs.into_iter().map(Json::from).collect())))
        }
        (["stop-all"], true) => {
            for s in app.list() {
                s.stop();
            }
            ok(done())
        }
        (["open-app-folder"], true) => {
            if remote {
                return Some(err(400, "Only on the PC."));
            }
            crate::appops::open_app_folder();
            ok(done())
        }
        (["update-app"], true) => {
            if remote && !app.setting("remote_admin").as_bool().unwrap_or(false) {
                return Some(err(400, "Updating from the web needs app-level changes turned on."));
            }
            res(crate::appops::update_app(app, &req.q("name"), &req.body).map(|m| done().with("note", m)))
        }
        (["update-check"], false) => res(crate::appops::check_github_update(app)),
        (["update-github"], true) => {
            if remote && !app.setting("remote_admin").as_bool().unwrap_or(false) {
                return Some(err(400, "Updating from the web needs app-level changes turned on."));
            }
            res(crate::appops::update_from_github(app).map(|m| done().with("note", m)))
        }
        (["commands"], false) => {
            let custom = util::read_string(&app.custom_commands_path()).and_then(|t| Json::parse(&t).ok()).unwrap_or(Json::Arr(vec![]));
            ok(catalog::commands_json(&custom))
        }
        (["commands"], true) => {
            let list = b.get("custom").cloned().unwrap_or(Json::Arr(vec![]));
            res(util::write_atomic(&app.custom_commands_path(), list.pretty().as_bytes()).map(|_| done()))
        }
        (["quick-text"], false) => ok(Json::obj().with("text", extras::quick_text(app)).with("path", extras::quick_path(app).to_string_lossy().into_owned())),
        (["quick-text"], true) => {
            if remote && !app.setting("remote_admin").as_bool().unwrap_or(false) {
                return Some(err(400, "Edit quick actions on the PC."));
            }
            res(util::write_atomic(&extras::quick_path(app), b.str_or("text", "").as_bytes()).map(|_| done()))
        }
        (["servers", "new"], true) => res(new_server(app, &b)),
        (["servers", "new-game"], true) => res(crate::games::create(app, &b).and_then(|s| {
            let byo = crate::games::of(&s).and_then(|g| crate::games::byo_note(&g));
            if let Some(n) = &byo {
                s.note(n);
            }
            crate::games::install(app, &s, b.bool_or("start", false) && byo.is_none())?;
            Ok(done().with("id", s.id.clone()))
        })),
        (["servers", "new-path"], true) => {
            if remote {
                return Some(err(400, "Only on the PC."));
            }
            res(new_server_path(app, &b))
        }
        (["update-path"], true) => {
            if remote {
                return Some(err(400, "Only on the PC."));
            }
            let p = std::path::PathBuf::from(b.str_or("path", ""));
            res(std::fs::read(&p).map_err(|e| e.to_string()).and_then(|d| crate::appops::update_app(app, &p.file_name().unwrap_or_default().to_string_lossy(), &d)).map(|m| done().with("note", m)))
        }
        (["steam-user"], false) => ok(Json::obj().with("user", app.setting("steam_user"))),
        (["steam-signin"], true) => {
            if remote {
                return Some(err(400, "Sign in to Steam on the PC."));
            }
            res(crate::steamlogin::start(app, &b.str_or("user", ""), b.str_or("password", "")).map(|_| done()))
        }
        (["servers", "new-upload"], true) => res(new_server_upload(app, req)),
        (["launchers"], false) => ok(crate::launchers::list(app)),
        (["launchers"], true) => {
            if remote {
                return Some(err(400, "Only on the PC."));
            }
            {
                let mut st = app.settings.lock().unwrap();
                if let Some(m) = b.get("main").and_then(|m| m.as_str()) {
                    st.set("main_launcher", m);
                }
                if let (Some(id), Some(path)) = (b.get("id").and_then(|x| x.as_str()), b.get("path").and_then(|x| x.as_str())) {
                    if st.get("launcher_paths").is_none() {
                        st.set("launcher_paths", Json::obj());
                    }
                    st.get_mut("launcher_paths").unwrap().set(id, path.trim().trim_matches('"'));
                }
            }
            app.save_settings();
            ok(done())
        }
        (["launchers", "open"], true) => res(crate::launchers::open(app, &b.str_or("id", "")).map(|_| done())),
        (["overlay", "state"], false) => {
            let o = app.setting("overlay");
            let mode = if !o.bool_or("enabled", false) { "quit".to_string() } else { o.str_or("mode", "auto") };
            let pos = match (o.get("x").and_then(|x| x.as_i64()), o.get("y").and_then(|x| x.as_i64())) {
                (Some(x), Some(y)) => format!("{},{}", x, y),
                _ => String::new(),
            };
            let games: Vec<String> = app.list().iter().map(|s| s.game_name()).collect();
            let t = format!("{}\n{}\n{}\n{}\n{}\n{}", mode, if o.bool_or("locked", false) { "locked" } else { "free" }, o.get("opacity").and_then(|x| x.as_f64()).unwrap_or(0.82), pos, games.join(";"), crate::launchers::overlay_text(app));
            Resp { status: 200, ctype: "text/plain; charset=utf-8", body: t.into_bytes(), headers: vec![] }
        }
        (["overlay", "pos"], false) => {
            {
                let mut st = app.settings.lock().unwrap();
                if let Some(o) = st.get_mut("overlay") {
                    if let (Ok(x), Ok(y)) = (req.q("x").parse::<i64>(), req.q("y").parse::<i64>()) {
                        o.set("x", x);
                        o.set("y", y);
                    }
                }
            }
            app.save_settings();
            ok(done())
        }
        (["overlay", "set"], true) => {
            if remote {
                return Some(err(400, "Only on the PC."));
            }
            {
                let mut st = app.settings.lock().unwrap();
                if st.get("overlay").is_none() {
                    st.set("overlay", Json::obj());
                }
                let o = st.get_mut("overlay").unwrap();
                if let Json::Obj(v) = &b {
                    for (k, x) in v {
                        o.set(&k, x.clone());
                    }
                }
            }
            app.save_settings();
            let port = CONTROL_PORT.load(std::sync::atomic::Ordering::Relaxed);
            if app.setting("overlay").bool_or("enabled", false) {
                if let Err(e) = crate::launchers::start_overlay(app, port) {
                    return Some(err(400, &e));
                }
            }
            ok(done())
        }
        (["mc-versions"], false) => res(crate::newsrv::mc_versions(req.q("snapshots") == "1")),
        (["loader-versions"], false) => res(crate::newsrv::loader_versions(&req.q("loader"), &req.q("mc"))),
        (["modrinth", "search"], false) => res(crate::newsrv::modrinth_search(&req.q("q"))),
        (["modrinth", "versions"], false) => res(crate::newsrv::modrinth_versions(&req.q("id"))),
        (["curseforge", "search"], false) => res(crate::newsrv::cf_search(app, &req.q("q"))),
        (["curseforge", "files"], false) => res(crate::newsrv::cf_files(app, req.q("id").parse().unwrap_or(0))),
        (["servers", "import"], true) => res(import_server(app, &b)),
        (["s", id, rest @ ..], _) => {
            let Some(s) = app.get(id) else { return Some(err(404, "no such server")) };
            server_api(app, &s, rest, post, req, &b, remote)
        }
        _ => return None,
    })
}

fn server_api(app: &Arc<App>, s: &Arc<Server>, rest: &[&str], post: bool, req: &Req, b: &Json, remote: bool) -> Resp {
    match (rest, post) {
        (["info"], false) => {
            let mut j = summary(s);
            let p = s.p();
            j.set("profile", p);
            j.set("port", s.port());
            j.set("dir", s.dir().to_string_lossy().into_owned());
            if !s.is_mc() {
                let g = crate::games::of(s);
                j.set("installed", crate::games::installed(s));
                j.set("byo", g.as_ref().and_then(|g| crate::games::byo_note(g)));
                j.set("url", g.as_ref().map(|g| g.str_or("url", "")).unwrap_or_default());
                j.set("exe", g.as_ref().and_then(|g| crate::games::exe_path(s, g)).map(|p| p.to_string_lossy().into_owned()));
                j.set("ports", Json::Arr(s.all_ports().iter().map(|p| Json::obj().with("key", p.key.as_str()).with("name", p.name.as_str()).with("proto", p.proto.as_str()).with("port", p.port).with("follows", p.follows.as_ref().map(|f| f.0.clone()))).collect()));
                j.set("clash", Json::Arr(app.list().iter().filter(|o| o.id != s.id && crate::games::clash(&s.all_ports(), &o.all_ports()).is_some()).map(|o| Json::from(o.name())).collect()));
                j.set("last_exit", s.rt.lock().unwrap().last_exit);
                j.set("next_restart", s.planned_restart());
                return ok(j);
            }
            j.set("detect", jars::detect_server(&s.dir()));
            let mut names: Vec<String> = std::fs::read_dir(s.dir()).map(|r| r.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
            names.sort_by_key(|n| n.to_lowercase());
            let pick = |ext: &[&str]| Json::Arr(names.iter().filter(|n| ext.iter().any(|e| n.to_lowercase().ends_with(e))).map(|n| Json::from(n.as_str())).collect());
            j.set("jars", pick(&[".jar"]));
            j.set("scripts", pick(&[".bat", ".cmd"]));
            j.set("eula", util::read_string(&s.dir().join("eula.txt")).map(|t| t.lines().any(|l| l.trim().eq_ignore_ascii_case("eula=true"))).unwrap_or(false));
            j.set("used_ports", Json::Arr(app.used_ports(&s.id).into_iter().map(|(p, n)| Json::obj().with("port", p).with("name", n)).collect()));
            let mc = s.mc_version();
            j.set("java_needed", if mc.is_empty() { Json::Null } else { Json::from(jars::java_needed(&mc) as i64) });
            j.set("last_exit", s.rt.lock().unwrap().last_exit);
            j.set("next_restart", s.planned_restart());
            j.set("world_dir", s.world_dir().to_string_lossy().into_owned());
            ok(j)
        }
        (["profile"], true) => res(update_profile(app, s, b)),
        (["start"], true) => match s.start() {
            Ok(()) => ok(done()),
            Err(e) => err(400, &e),
        },
        (["eula"], true) => res(util::write_atomic(&s.dir().join("eula.txt"), b"# Accepted in Server Smithy (https://aka.ms/MinecraftEULA)\neula=true\n").map(|_| done())),
        (["stop"], true) => {
            s.stop();
            ok(done())
        }
        (["restart"], true) => {
            s.restart();
            ok(done())
        }
        (["kill"], true) => {
            s.kill();
            ok(done())
        }
        (["console"], false) => {
            let since: u64 = req.q("since").parse().unwrap_or(0);
            let (seq, lines) = s.console_since(since);
            let rt = s.rt.lock().unwrap();
            ok(Json::obj()
                .with("seq", seq)
                .with("lines", Json::Arr(lines.into_iter().map(Json::from).collect()))
                .with("status", rt.status.as_str())
                .with("online", Json::Arr(rt.online.keys().map(|k| Json::from(k.as_str())).collect())))
        }
        (["command"], true) => {
            let c = b.str_or("cmd", "");
            if c.trim().is_empty() {
                return err(400, "empty command");
            }
            s.push_line(format!("> {}", c.trim()));
            if s.send(&c) {
                ok(done())
            } else {
                err(400, "The server isn't running")
            }
        }
        (["players"], false) => ok(players::list(s)),
        (["mods"], false) => res(extras::mods(s, &req.q("folder"))),
        (["mod-toggle"], true) => res({ crate::modhub::safety(s); extras::toggle_mod(s, &b.str_or("folder", "mods"), &b.str_or("file", ""), b.bool_or("on", true)) }.map(|_| done())),
        (["configs"], false) => ok(extras::configs(s, &req.q("q"), req.q("hide_client") != "0")),
        (["config-file"], false) => res(extras::read_config(s, &req.q("path"))),
        (["config-file"], true) => res(extras::write_config(s, &b.str_or("path", ""), &b.str_or("text", "")).map(|_| done())),
        (["quick"], false) => ok(extras::quick_list(app, s)),
        (["quick"], true) => res(extras::quick_run(app, s, b.i64_or("line", -1).max(0) as usize).map(|_| done())),
        (["diag"], false) => ok(extras::diagnostics(s)),
        (["ask-claude"], true) => {
            if remote && !app.setting("remote_admin").as_bool().unwrap_or(false) && b.get("api_key").is_some() {
                return err(400, "Set the API key on the PC.");
            }
            if let Some(k) = b.get("api_key").and_then(|k| k.as_str()).filter(|k| !k.trim().is_empty()) {
                app.settings.lock().unwrap().set("anthropic_api_key", k.trim());
                app.save_settings();
            }
            match extras::ask_claude(app, s, &b.str_or("question", "")) {
                Ok(t) => ok(Json::obj().with("answer", t)),
                Err(e) => err(400, &e),
            }
        }
        (["spawns"], false) => ok(extras::spawns(s)),
        (["update"], true) => res(crate::games::install(app, s, b.bool_or("start", false)).map(|_| done())),
        (["gset"], false) => ok(crate::games::settings_json(s)),
        (["gset"], true) => res(crate::games::save_settings(s, b.get("values").unwrap_or(&Json::Null)).map(|m| done().with("note", m))),
        (["gmods"], false) => ok(crate::gamemods::info(s)),
        (["gmod-add"], true) => {
            if remote {
                return err(400, "Add mods on the PC.");
            }
            crate::modhub::safety(s);
            res(crate::gamemods::add(s, b.i64_or("dir", 0).max(0) as usize, std::path::Path::new(&b.str_or("path", ""))).map(|m| done().with("note", m)))
        }
        (["gmod-toggle"], true) => res({ crate::modhub::safety(s); crate::gamemods::toggle(s, b.i64_or("dir", 0).max(0) as usize, &b.str_or("name", ""), b.bool_or("on", true)) }.map(|_| done())),
        (["gmod-remove"], true) => res({ crate::modhub::safety(s); crate::gamemods::remove(s, b.i64_or("dir", 0).max(0) as usize, &b.str_or("name", "")) }.map(|_| done())),
        (["ws-add"], true) => res({ crate::modhub::safety(s); crate::gamemods::ws_add(s, &b.str_or("text", "")) }.map(|m| done().with("note", m))),
        (["ws-edit"], true) => res({ crate::modhub::safety(s); crate::gamemods::ws_edit(s, &b.str_or("id", ""), &b.str_or("op", "")) }.map(|_| done())),
        (["hub"], false) => res(crate::modhub::search(s, &req.q("q"), req.q("page").parse().unwrap_or(1))),
        (["hub-info"], false) => ok(Json::obj().with("site", crate::modhub::source(s).map(|x| crate::modhub::site_name(&x.kind))).with("mods", Json::Arr(crate::modhub::records(s)))),
        (["hub-add"], true) => res(crate::modhub::install(app, s, &b.str_or("id", "")).map(|m| done().with("note", m))),
        (["hub-updates"], false) => res(crate::modhub::updates(s)),
        (["hub-update"], true) => res(crate::modhub::update_all(s).map(|m| done().with("note", m))),
        (["friends"], false) => {
            if remote {
                return err(400, "Check this on the PC.");
            }
            ok(crate::router::check(app, s))
        }
        (["router"], true) => {
            if remote {
                return err(400, "Only on the PC.");
            }
            res(crate::router::set(s, b.bool_or("on", true)).map(|m| done().with("note", m)))
        }
        (["firewall"], true) => {
            if remote {
                return err(400, "Only on the PC.");
            }
            let l: Vec<(String, i64)> = s.all_ports().iter().filter(|p| public_port(&p.name)).map(|p| (p.proto.clone(), p.port)).collect();
            res(crate::sys::open_firewall(&s.name(), &l).map(|_| done().with("note", "Windows Firewall now lets players in. Your router still needs the ports forwarded.")))
        }
        (["mod-add"], true) => {
            if remote {
                return err(400, "Add mods on the PC.");
            }
            crate::modhub::safety(s);
            res(extras::add_mod(s, &b.str_or("folder", "mods"), std::path::Path::new(&b.str_or("path", ""))).map(|m| done().with("note", m)))
        }
        (["mod-remove"], true) => res({ crate::modhub::safety(s); extras::remove_mod(s, &b.str_or("folder", "mods"), &b.str_or("file", "")) }.map(|_| done())),
        (["jar-path"], true) => {
            if remote {
                return err(400, "Only on the PC.");
            }
            let p = std::path::PathBuf::from(b.str_or("path", ""));
            res(std::fs::read(&p).map_err(|e| e.to_string()).and_then(|d| upload_jar(s, &p.file_name().unwrap_or_default().to_string_lossy(), &d)))
        }
        (["play"], false) => ok(crate::launchers::play_info(app, s)),
        (["join-info"], false) => ok(Json::obj().with("text", crate::launchers::join_info(app, s))),
        (["instances"], false) => ok(crate::launchers::instances_json(app, &req.q("launcher"), s)),
        (["play-instance"], true) => {
            s.profile.lock().unwrap().set("play_instance", b.str_or("path", ""));
            s.save_profile();
            ok(done())
        }
        (["multiplayer"], true) => {
            if remote {
                return err(400, "Only on the PC.");
            }
            res(crate::launchers::add_to_multiplayer(std::path::Path::new(&b.str_or("path", "")), &s.name(), &b.str_or("address", "")).map(|m| done().with("note", m)))
        }
        (["spawns"], true) => res(extras::set_spawn(s, &b.str_or("file", ""), &b.str_or("key", ""), &b.str_or("value", "")).map(|_| done())),
        (["registry"], false) => ok(crate::registry::get(s, req.q("force") == "1")),
        (["crash"], false) => res(extras::crash_report(s, &req.q("file")).map(|t| Json::obj().with("text", t))),
        (["player-action"], true) => {
            let s2 = s.clone();
            res(players::action(&s2, &b.str_or("name", ""), &b.str_or("action", ""), b.get("args").unwrap_or(&Json::obj())).map(|c| done().with("result", Json::Arr(c.into_iter().map(Json::from).collect()))))
        }
        (["dat"], false) => res(players::read_dat(s, &req.q("uuid"))),
        (["dat"], true) => res(players::write_dat(s, &b.str_or("name", ""), &b.str_or("uuid", ""), b.get("edits").unwrap_or(&Json::Arr(vec![]))).map(|n| done().with("changed", n))),
        (["dat-restore"], true) => res(players::restore_dat(s, &b.str_or("uuid", "")).map(|_| done())),
        (["clear-death"], true) => {
            let name = b.str_or("name", "");
            if let Some(d) = s.store.lock().unwrap().get_mut("deaths") {
                d.remove(&name);
            }
            s.save_store();
            ok(done())
        }
        (["settings"], false) => ok(Json::obj().with("settings", catalog::settings_json(&s.props().entries())).with("exists", s.props_path().exists())),
        (["settings"], true) => {
            let mut pr = s.props();
            let mut new_difficulty: Option<&'static str> = None;
            if let Some(Json::Obj(v)) = b.get("values") {
                for (k, x) in v {
                    let val = match x {
                        Json::Str(t) => t.clone(),
                        Json::Bool(t) => t.to_string(),
                        Json::Num(n) => format!("{}", *n as i64),
                        _ => continue,
                    };
                    if k.contains('\n') || k.contains('=') {
                        continue;
                    }
                    if k == "difficulty" {
                        new_difficulty = Some(catalog::difficulty_name(&val));
                        // Old versions (before 1.14) only understand numbers here.
                        let numeric = pr.get("difficulty").map(|o| o.trim().parse::<i64>().is_ok()).unwrap_or(false) || (!s.mc_version().is_empty() && crate::server::mc_minor(&s.mc_version()) < 14);
                        let v = if numeric { catalog::difficulty_num(&val).to_string() } else { catalog::difficulty_name(&val).to_string() };
                        pr.set(k, &v);
                        continue;
                    }
                    pr.set(k, &val);
                }
            }
            if let Err(e) = pr.save(&s.props_path()) {
                return err(400, &e);
            }
            let mut note = if s.is_running() { "Saved. Restart the server for these to take effect.".to_string() } else { "Saved.".to_string() };
            if let Some(d) = new_difficulty {
                note = apply_difficulty(s, d);
            }
            ok(done().with("note", note))
        }
        (["gamerules"], false) => res(get_gamerules(s)),
        (["gamerule"], true) => res(set_gamerule(s, &b.str_or("name", ""), &b.str_or("value", ""))),
        (["backups"], false) => ok(backups::list(s)),
        (["backup"], true) => {
            let s2 = s.clone();
            let extras = b.bool_or("extras", true);
            std::thread::spawn(move || {
                if let Err(e) = backups::create(&s2, "manual", extras) {
                    s2.note(&format!("Backup failed: {}", e));
                }
            });
            ok(done())
        }
        (["backup-restore"], true) => {
            let s2 = s.clone();
            let f = b.str_or("file", "");
            let ws = b.bool_or("with_settings", false);
            if s.is_running() {
                return err(400, "Stop the server before restoring a backup.");
            }
            std::thread::spawn(move || {
                if let Err(e) = backups::restore(&s2, &f, ws) {
                    s2.note(&format!("Restore failed: {}", e));
                }
            });
            ok(done())
        }
        (["backup-delete"], true) => res(backups::delete(s, &b.str_or("file", "")).map(|_| done())),
        (["backup-keep"], true) => res(backups::set_keep(s, &b.str_or("file", ""), b.bool_or("keep", true)).map(|_| done())),
        (["install"], true) => {
            jars::install(s.clone(), b.str_or("loader", ""), b.str_or("mc_version", ""), b.str_or("loader_version", ""));
            ok(done())
        }
        (["fix-loader"], true) => res(jars::add_missing_loader(s).map(|r| match r {
            Some((busy, note)) => done().with("installing", busy).with("note", note),
            None => done().with("pick", true),
        })),
        (["upload-jar"], true) => res(upload_jar(s, &req.q("name"), &req.body)),
        (["detect"], true) => {
            {
                let mut p = s.profile.lock().unwrap();
                p.set("jar", "");
                p.set("mc_version", "");
                p.set("loader", "");
            }
            s.autodetect();
            s.save_profile();
            ok(done().with("profile", s.p()))
        }
        (["delete-server"], true) => {
            if remote && !app.setting("remote_admin").as_bool().unwrap_or(false) {
                return err(400, "Deleting servers from the web needs app-level changes turned on.");
            }
            res(crate::appops::delete_server(app, &s.id, b.bool_or("keep_backups", true)).map(|m| done().with("note", m)))
        }
        (["open-folder"], true) => {
            let which = b.str_or("which", "server");
            let d = match which.as_str() {
                "backups" => s.backups_dir(),
                "logs" if s.is_mc() => s.dir().join("logs"),
                "crash" => s.dir().join("crash-reports"),
                "mods" if s.is_mc() => s.dir().join("mods"),
                "logs" if !s.is_mc() => s.dir(),
                w if w.starts_with("gmod:") => crate::gamemods::folder(s, w[5..].parse().unwrap_or(0)).unwrap_or(s.dir()),
                "mods" => crate::gamemods::folder(s, 0).unwrap_or(s.dir()),
                "plugins" | "resourcepacks" | "datapacks" => s.dir().join(&which),
                _ => s.dir(),
            };
            let _ = std::fs::create_dir_all(&d);
            open_path(&d.to_string_lossy());
            ok(done())
        }
        _ => err(404, "unknown endpoint"),
    }
}

/// Remote-console ports stay on this PC; everything else is what friends need.
pub fn public_port(name: &str) -> bool {
    let n = name.to_lowercase();
    !["rcon", "telnet", "remote", "admin", "this pc only"].iter().any(|x| n.contains(x))
}

pub fn open_path(p: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }
}

fn lan_ips() -> Vec<String> {
    // Find the LAN address by "connecting" a UDP socket (no packets are sent).
    let mut v = vec![];
    if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if s.connect("192.168.1.1:80").is_ok() || s.connect("10.0.0.1:80").is_ok() {
            if let Ok(a) = s.local_addr() {
                v.push(a.ip().to_string());
            }
        }
    }
    v
}

fn update_profile(app: &Arc<App>, s: &Arc<Server>, b: &Json) -> Result<Json, String> {
    if let Some(Json::Obj(v)) = b.get("ports") {
        for (_, x) in v {
            if !(1..=65535).contains(&x.as_i64().unwrap_or(0)) {
                return Err("Ports must be between 1 and 65535".into());
            }
        }
        let mut p = s.profile.lock().unwrap();
        if p.get("ports").is_none() {
            p.set("ports", Json::obj());
        }
        for (k, x) in v {
            p.get_mut("ports").unwrap().set(k, x.clone());
        }
    }
    if let Some(port) = b.get("port").and_then(|p| p.as_i64()).filter(|_| s.is_mc()) {
        if !(1024..=65535).contains(&port) {
            return Err("Port must be between 1024 and 65535".into());
        }
        let mut pr = s.props();
        pr.set("server-port", &port.to_string());
        pr.save(&s.props_path())?;
    }
    {
        let mut p = s.profile.lock().unwrap();
        let keys = ["name", "order", "jar", "launch_type", "java", "min_ram_mb", "max_ram_mb", "jvm_args", "server_args", "mc_version", "loader", "auto_restart", "start_with_app", "teleport_commands", "crash_delay", "crash_max", "ingame_stop_restart", "stop_timeout", "rules", "rules_on_start", "low_priority", "exe_override"];
        for k in keys {
            if let Some(v) = b.get(k) {
                p.set(k, v.clone());
            }
        }
        for sect in ["backup", "restart", "sleep"] {
            if let Some(Json::Obj(bv)) = b.get(sect) {
                if p.get(sect).is_none() {
                    p.set(sect, Json::obj());
                }
                let bk = p.get_mut(sect).unwrap();
                for (k, v) in bv {
                    bk.set(k, v.clone());
                }
            }
        }
        let minr = p.i64_or("min_ram_mb", 1024);
        let maxr = p.i64_or("max_ram_mb", 4096);
        if minr > maxr {
            p.set("min_ram_mb", maxr);
        }
    }
    s.save_profile();
    if !s.is_mc() && !s.is_running() && crate::games::installed(s) {
        crate::games::apply_configs(s);
    }
    app.servers.lock().unwrap().sort_by_key(|x| x.order());
    Ok(done().with("profile", s.p()))
}

fn new_server(app: &Arc<App>, b: &Json) -> Result<Json, String> {
    let s = crate::newsrv::create(app, b)?;
    let id = s.id.clone();
    match b.str_or("source", "type").as_str() {
        "modrinth" => crate::newsrv::start_modrinth(s, b.str_or("url", "")),
        "curseforge" => crate::newsrv::start_curseforge(app, s, b.i64_or("mod_id", 0), b.i64_or("file_id", 0), b.get("server_pack").and_then(|x| x.as_i64())),
        _ => {
            let loader = b.str_or("loader", "none");
            if loader != "none" && !loader.is_empty() {
                crate::newsrv::start_loader(s, loader, b.str_or("mc_version", ""), b.str_or("loader_version", ""));
            }
        }
    }
    Ok(done().with("id", id))
}

fn new_server_upload(app: &Arc<App>, req: &Req) -> Result<Json, String> {
    let q = |k: &str| req.q(k);
    let b = Json::obj()
        .with("name", q("server_name"))
        .with("port", q("port").parse::<i64>().unwrap_or(0))
        .with("eula", q("eula") == "1")
        .with("max_ram_mb", q("ram").parse::<i64>().unwrap_or(4096))
        .with("save_in", q("save_in"));
    let mut b = b;
    if q("port").is_empty() {
        b.remove("port");
    }
    let s = crate::newsrv::create(app, &b)?;
    let id = s.id.clone();
    if q("kind") == "jar" {
        upload_jar(&s, &q("name"), &req.body)?;
    } else {
        let tmp = std::env::temp_dir().join(format!("smithy-pack-{}.zip", util::now_ms()));
        std::fs::write(&tmp, &req.body).map_err(|e| e.to_string())?;
        crate::newsrv::start_pack_zip(s, tmp);
    }
    Ok(done().with("id", id))
}

/// Make a Minecraft server from a .jar or server pack .zip on this PC.
fn new_server_path(app: &Arc<App>, b: &Json) -> Result<Json, String> {
    let p = std::path::PathBuf::from(b.str_or("path", ""));
    if !p.is_file() {
        return Err("Pick a file first".into());
    }
    let s = crate::newsrv::create(app, b)?;
    let id = s.id.clone();
    if b.str_or("kind", "") == "jar" {
        let d = std::fs::read(&p).map_err(|e| e.to_string())?;
        upload_jar(&s, &p.file_name().unwrap_or_default().to_string_lossy(), &d)?;
    } else {
        let tmp = std::env::temp_dir().join(format!("smithy-pack-{}.zip", util::now_ms()));
        std::fs::copy(&p, &tmp).map_err(|e| e.to_string())?;
        crate::newsrv::start_pack_zip(s, tmp);
    }
    Ok(done().with("id", id))
}

fn import_server(app: &Arc<App>, b: &Json) -> Result<Json, String> {
    let path = std::path::PathBuf::from(b.str_or("path", "").trim().trim_matches('"'));
    if !path.is_dir() {
        return Err("That folder doesn't exist".into());
    }
    let name = {
        let n = b.str_or("name", "");
        if n.trim().is_empty() { path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or("Imported".into()) } else { n }
    };
    let folder = util::safe_name(&name);
    let root = app.home.join("servers").join(&folder);
    if root.exists() {
        return Err(format!("A server called '{}' already exists", folder));
    }
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut prof = crate::server::default_profile(&name);
    prof.set("dir", path.to_string_lossy().into_owned());
    let game = b.str_or("game", "minecraft");
    if game != "minecraft" {
        return import_game(app, b, &game, &path, &folder, root, prof);
    }
    util::write_atomic(&root.join("smithy-rs.json"), prof.pretty().as_bytes())?;
    let props = path.join("server.properties");
    let clash = app.used_ports("").iter().any(|(p, _)| *p == 25565);
    if !props.exists() && clash {
        // No settings yet and the default port is taken: give it a free one.
        let mut pr = crate::props::Props::parse("#Minecraft server properties\n");
        pr.set("server-port", &app.next_free_port().to_string());
        pr.save(&props)?;
        let _ = std::fs::remove_file(path.join("server.properties.smithy.bak"));
    }
    let s = Server::open(folder.clone(), root);
    s.autodetect();
    s.save_profile();
    app.servers.lock().unwrap().push(s);
    Ok(done().with("id", folder))
}

/// Adopt an existing server of another game: the folder may be the one with the program in it,
/// or any folder above it.
fn import_game(app: &Arc<App>, _b: &Json, game: &str, path: &std::path::Path, folder: &str, root: std::path::PathBuf, mut prof: Json) -> Result<Json, String> {
    let g = crate::games::recipe(game).ok_or("Unknown game")?;
    prof.set("game", game);
    prof.set("server_args", "");
    let mut ps = Json::obj();
    for p in crate::games::ports_with(&g, &Json::Null, 0).iter().filter(|p| p.follows.is_none()) {
        ps.set(&p.key, p.port);
    }
    prof.set("ports", ps);
    util::write_atomic(&root.join("smithy-rs.json"), prof.pretty().as_bytes())?;
    let s = Server::open(folder.to_string(), root.clone());
    if !crate::games::installed(&s) {
        // Look for the program by name and work back to the folder layout the recipe expects.
        let want = crate::games::exe_path(&s, &g).unwrap_or_default();
        let rel: Vec<String> = want.strip_prefix(s.dir()).unwrap_or(&want).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let mut files = vec![];
        util::walk_files(path, &mut files);
        let hit = files.into_iter().find(|f| f.file_name().map(|n| rel.last().map(|r| n.to_string_lossy().eq_ignore_ascii_case(r)).unwrap_or(false)).unwrap_or(false));
        let Some(hit) = hit else {
            let _ = std::fs::remove_dir_all(&root);
            return Err(format!("{} isn't in that folder. Pick the folder the server is installed in.", rel.last().cloned().unwrap_or_default()));
        };
        let up: Vec<String> = hit.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let same = up.iter().rev().zip(rel.iter().rev()).take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
        if same < rel.len() {
            let _ = std::fs::remove_dir_all(&root);
            return Err(format!("Found {}, but Server Smithy keeps this game as {}. Make a new server here instead, then copy your save files and configs into its folder.", hit.display(), rel.join("\\")));
        }
        let mut d = hit.clone();
        for _ in 0..rel.len() {
            d.pop();
        }
        s.profile.lock().unwrap().set("dir", d.to_string_lossy().into_owned());
    }
    s.save_profile();
    app.servers.lock().unwrap().push(s);
    app.servers.lock().unwrap().sort_by_key(|x| x.order());
    Ok(done().with("id", folder.to_string()))
}

fn upload_jar(s: &Arc<Server>, name: &str, data: &[u8]) -> Result<Json, String> {
    let name = util::safe_name(name);
    if !name.to_lowercase().ends_with(".jar") {
        return Err("Pick a .jar file".into());
    }
    if s.is_running() {
        return Err("Stop the server first".into());
    }
    let dir = s.dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".upload-{}", name));
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    let c = jars::classify_jar(&tmp).with("file", name.as_str());
    let kind = c.str_or("kind", "unknown");
    if kind == "mod" {
        let _ = std::fs::remove_file(&tmp);
        return Err(c.str_or("note", "That's a mod, not a server."));
    }
    if kind == "fabric-installer" {
        let _ = std::fs::remove_file(&tmp);
        return Err("That's the Fabric installer. Use Install mod loader → Fabric instead.".into());
    }
    let dest = dir.join(&name);
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    if kind.ends_with("-installer") {
        let s2 = s.clone();
        let mc = c.str_or("mc_version", "");
        s.rt.lock().unwrap().status = Status::Installing;
        std::thread::spawn(move || {
            let r = jars::run_installer(&s2, &dest);
            s2.rt.lock().unwrap().status = Status::Stopped;
            match r {
                Ok(()) => {
                    let det = jars::detect_server(&s2.dir());
                    {
                        let mut p = s2.profile.lock().unwrap();
                        p.set("jar", det.str_or("jar", ""));
                        p.set("launch_type", "auto");
                        p.set("loader", det.str_or("loader", ""));
                        if !mc.is_empty() {
                            p.set("mc_version", mc);
                        }
                    }
                    s2.save_profile();
                    s2.note("Installer finished. You can start the server now.");
                }
                Err(e) => s2.note(&format!("Installer failed: {}", e)),
            }
        });
        return Ok(done().with("classified", c).with("installing", true));
    }
    {
        let mut p = s.profile.lock().unwrap();
        p.set("jar", name.as_str());
        p.set("launch_type", "jar");
        if let Some(v) = c.get("mc_version").and_then(|v| v.as_str()) {
            p.set("mc_version", v);
        }
        p.set("loader", jars::loader_of_kind(&kind));
    }
    s.save_profile();
    Ok(done().with("classified", c))
}

/// Make a difficulty change actually take effect: in the running game right away,
/// and in the world file (also clearing "difficulty locked") when it's stopped.
fn apply_difficulty(s: &Server, d: &str) -> String {
    if s.props().get("hardcore").map(|h| h.trim() == "true").unwrap_or(false) && d != "hard" {
        return "Saved, but Hardcore is on, which always plays on Hard. Turn Hardcore off to use another difficulty.".into();
    }
    if s.status() == Status::Running {
        s.send(&format!("difficulty {}", d));
        return format!("Difficulty changed to {} in the running game and saved for next start.", d);
    }
    if s.is_running() {
        return "Saved. The server is starting or stopping - restart it once it's up to apply the new difficulty.".into();
    }
    let p = level_dat(s);
    let Ok((rn, mut t, gz)) = crate::nbt::read_file(&p) else {
        return format!("Saved. New worlds will start on {}.", d);
    };
    if let Some(Tag::Compound(v)) = t.get_mut("Data") {
        let n = catalog::difficulty_num(d) as i8;
        match v.iter_mut().find(|(k, _)| k == "Difficulty") {
            Some((_, x)) => *x = Tag::Byte(n),
            None => v.push(("Difficulty".into(), Tag::Byte(n))),
        }
        if let Some((_, x)) = v.iter_mut().find(|(k, _)| k == "DifficultyLocked") {
            *x = Tag::Byte(0);
        }
        // 1.21.6+ keeps it under difficulty_settings
        if let Some((_, Tag::Compound(ds))) = v.iter_mut().find(|(k, _)| k == "difficulty_settings") {
            for (k, x) in ds.iter_mut() {
                if k == "difficulty" {
                    *x = Tag::String(d.to_string());
                } else if k == "locked" {
                    *x = Tag::Byte(0);
                }
            }
        }
    }
    let _ = std::fs::copy(&p, p.with_file_name("level.dat_smithy.bak"));
    match crate::nbt::write_file(&p, &rn, &t, gz) {
        Ok(()) => format!("Difficulty set to {} (saved in server.properties and the world).", d),
        Err(e) => format!("Saved in server.properties, but the world file couldn't be updated: {}", e),
    }
}

fn level_dat(s: &Server) -> std::path::PathBuf {
    s.world_dir().join("level.dat")
}

fn rules_dat(s: &Server) -> std::path::PathBuf {
    s.world_dir().join("data").join("minecraft").join("game_rules.dat")
}

/// Change one rule in 26's game_rules.dat, keeping the type the file has.
fn set_rule_tag(t: &mut Tag, name: &str, value: &str) -> Result<(), String> {
    let Some(Tag::Compound(g)) = t.get_mut("data") else { return Err("The world's game rules file can't be read".into()) };
    let full = if name.contains(':') { name.to_string() } else { format!("minecraft:{}", name) };
    match g.iter_mut().find(|(k, _)| *k == full) {
        Some((_, Tag::Byte(b))) => *b = (value == "true") as i8,
        Some((_, Tag::Int(i))) => *i = value.parse().map_err(|_| "not a number")?,
        Some(_) => return Err(format!("Can't change {}", name)),
        None => g.push((full, match value {
            "true" => Tag::Byte(1),
            "false" => Tag::Byte(0),
            v => Tag::Int(v.parse().map_err(|_| "not a number")?),
        })),
    }
    Ok(())
}

fn get_gamerules(s: &Arc<Server>) -> Result<Json, String> {
    let list = catalog::gamerules_json(&s.mc_version());
    let mut values = Json::obj();
    // 26 keeps them in a file of their own
    if let Ok((_, t, _)) = crate::nbt::read_file(&rules_dat(s)) {
        if let Some(Tag::Compound(g)) = t.get("data") {
            for (k, v) in g {
                let val = match v {
                    Tag::Byte(b) => (*b != 0).to_string(),
                    Tag::Int(i) => i.to_string(),
                    _ => continue,
                };
                values.set(k.strip_prefix("minecraft:").unwrap_or(k), val);
            }
        }
    }
    if let Ok((_, t, _)) = crate::nbt::read_file(&level_dat(s)) {
        if let Some(Tag::Compound(g)) = t.get("Data").and_then(|d| d.get("GameRules")) {
            for (k, v) in g {
                let val = match v {
                    Tag::String(x) => x.clone(),
                    Tag::Byte(b) => (if *b != 0 { "true" } else { "false" }).to_string(),
                    Tag::Int(i) => i.to_string(),
                    _ => continue,
                };
                values.set(k, val);
            }
        }
    }
    let live = s.status() == Status::Running;
    if live {
        for g in list.as_arr().unwrap() {
            let n = g.str_or("name", "");
            let n2 = n.clone();
            if let Some(r) = s.send_wait(&format!("gamerule {}", n), move |m| m.starts_with(&format!("Gamerule {} is currently set to", n2)) || m.starts_with(&format!("{} = ", n2)) || m.contains("Incorrect argument") || m.contains("Unknown or incomplete") || m.contains("No game rule called"), 1500) {
                let v = if let Some(i) = r.rfind(": ") { r[i + 2..].trim().to_string() } else if let Some(i) = r.find(" = ") { r[i + 3..].trim().to_string() } else { continue };
                values.set(&n, v);
            }
        }
    }
    Ok(Json::obj().with("rules", list).with("values", values).with("live", live).with("has_world", level_dat(s).exists()))
}

fn set_gamerule(s: &Arc<Server>, name: &str, value: &str) -> Result<Json, String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':') {
        return Err("bad rule name".into());
    }
    let value = value.trim();
    if value.is_empty() || value.contains(char::is_whitespace) {
        return Err("bad value".into());
    }
    let (name, value) = catalog::rule_for(&s.mc_version(), name, value);
    let (name, value) = (name.as_str(), value.as_str());
    if s.status() == Status::Running {
        // Wait for Minecraft's answer: it refuses rules this version doesn't have
        let n = name.to_string();
        let r = s.send_wait(&format!("gamerule {} {}", name, value), move |m| m.contains(&format!("{} is now set to", n)) || m.contains("Incorrect argument") || m.contains("Unknown or incomplete") || m.contains("No game rule called") || m.starts_with("Invalid "), 5000);
        if r.map(|r| !r.contains("is now set to")).unwrap_or(false) {
            return Err(format!("Minecraft refused the game rule {} = {}. Nothing was changed.", name, value));
        }
        return Ok(done().with("note", "Changed in the running game."));
    }
    if s.is_running() {
        return Err("Wait for the server to finish starting or stopping".into());
    }
    let p = rules_dat(s);
    if let Ok((rn, mut t, gz)) = crate::nbt::read_file(&p) {
        set_rule_tag(&mut t, name, value)?;
        let _ = std::fs::copy(&p, p.with_file_name("game_rules.dat_smithy.bak"));
        crate::nbt::write_file(&p, &rn, &t, gz)?;
        return Ok(done().with("note", "Saved to the world file."));
    }
    let p = level_dat(s);
    let (rn, mut t, gz) = crate::nbt::read_file(&p).map_err(|_| "No world yet. Start the server once, then change game rules.".to_string())?;
    let data = t.get_mut("Data").ok_or("level.dat has no Data")?;
    if data.get("GameRules").is_none() {
        if let Tag::Compound(v) = data {
            v.push(("GameRules".into(), Tag::Compound(vec![])));
        }
    }
    if let Some(Tag::Compound(g)) = data.get_mut("GameRules") {
        // keep the type the file already uses
        let existing = g.iter_mut().find(|(k, _)| k == name);
        match existing {
            Some((_, Tag::Byte(b))) => *b = if value == "true" { 1 } else { 0 },
            Some((_, Tag::Int(i))) => *i = value.parse().map_err(|_| "not a number")?,
            Some((_, x)) => *x = Tag::String(value.to_string()),
            None => g.push((name.to_string(), Tag::String(value.to_string()))),
        }
    }
    let bak = p.with_file_name("level.dat_smithy.bak");
    let _ = std::fs::copy(&p, bak);
    crate::nbt::write_file(&p, &rn, &t, gz)?;
    Ok(done().with("note", "Saved to the world file."))
}

