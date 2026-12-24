//! Every game that isn't Minecraft Java: the catalog, installing and updating (Steam and
//! direct downloads), start command, settings and config files.

use crate::app::App;
use crate::gameconf::{self as gc, LineFmt};
use crate::json::Json;
use crate::server::{hide_window, Server, Status};
use crate::util;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static INDEX: OnceLock<Vec<Json>> = OnceLock::new();
static RECIPES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
static PARSED: Mutex<BTreeMap<String, Arc<Json>>> = Mutex::new(BTreeMap::new());

/// The 200 games, most popular first.
pub fn index() -> &'static Vec<Json> {
    INDEX.get_or_init(|| Json::parse(include_str!("data/games.idx.json")).ok().and_then(|j| j.as_arr().cloned()).unwrap_or_default())
}
pub fn info(id: &str) -> Option<&'static Json> {
    index().iter().find(|g| g.str_or("id", "") == id)
}
pub fn recipe(id: &str) -> Option<Arc<Json>> {
    if let Some(r) = PARSED.lock().unwrap().get(id) {
        return Some(r.clone());
    }
    let all = RECIPES.get_or_init(|| {
        let raw = crate::deflate::gunzip(include_bytes!("data/games.dat.gz")).unwrap_or_default();
        String::from_utf8_lossy(&raw).lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
    });
    let j = Arc::new(Json::parse(all.get(id)?).ok()?);
    PARSED.lock().unwrap().insert(id.into(), j.clone());
    Some(j)
}
pub fn of(s: &Server) -> Option<Arc<Json>> {
    recipe(&s.game())
}
pub fn arr<'a>(j: &'a Json, k: &str) -> &'a [Json] {
    j.get(k).and_then(|a| a.as_arr()).map(|a| a.as_slice()).unwrap_or(&[])
}
fn has(j: &Json, k: &str) -> bool {
    j.i64_or(k, 0) != 0
}

// ---------------------------------------------------------------- folders
fn sep() -> char {
    std::path::MAIN_SEPARATOR
}
fn native(p: &str) -> String {
    p.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR)
}
/// Join a recipe path ("./x/", "a\\b") to a folder, refusing to climb out of the server.
fn join(base: &Path, rel: &str) -> PathBuf {
    let rel = native(rel.trim());
    let p = PathBuf::from(&rel);
    if p.is_absolute() {
        return p;
    }
    let mut out = base.to_path_buf();
    for c in p.components() {
        match c {
            std::path::Component::Normal(x) => out.push(x),
            std::path::Component::ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    out
}
pub fn root_dir(s: &Server, g: &Json) -> PathBuf {
    join(&s.dir(), &g.str_or("root", "."))
}
pub fn base_dir(s: &Server, g: &Json) -> PathBuf {
    join(&s.dir(), &g.str_or("base", "."))
}
pub fn exe_path(s: &Server, g: &Json) -> Option<PathBuf> {
    let e = s.p().str_or("exe_override", "");
    if !e.is_empty() {
        return Some(join(&s.dir(), &e));
    }
    let e = expand(s, g, &g.str_or("exe", ""));
    if e.is_empty() {
        return None;
    }
    let p = join(&root_dir(s, g), &e);
    // Older or newer versions of the game may name it differently
    if !p.is_file() {
        if let Some(o) = arr(g, "exe2").iter().filter_map(|x| x.as_str()).map(|x| join(&root_dir(s, g), x)).find(|x| x.is_file()) {
            return Some(o);
        }
    }
    Some(p)
}
pub fn installed(s: &Server) -> bool {
    of(s).and_then(|g| exe_path(s, &g)).map(|p| p.is_file()).unwrap_or(false)
}

// ---------------------------------------------------------------- ports
#[derive(Clone, Debug)]
pub struct Port {
    pub key: String,
    pub name: String,
    pub proto: String,
    pub port: i64,
    /// Follows another port (parent key, offset)
    pub follows: Option<(String, i64)>,
}
pub fn ports_with(g: &Json, saved: &Json, shift: i64) -> Vec<Port> {
    let mut out: Vec<Port> = vec![];
    for p in arr(g, "ports") {
        let key = p.str_or("r", "");
        let follows = p.get("of").and_then(|x| x.as_str()).map(|o| (o.to_string(), p.i64_or("off", 0)));
        let port = match &follows {
            Some((o, d)) => out.iter().find(|x| x.key == *o).map(|x| x.port + d).unwrap_or(p.i64_or("p", 0)),
            None => saved.i64_or(&key, p.i64_or("p", 0) + shift),
        };
        out.push(Port { key, name: p.str_or("n", ""), proto: p.str_or("x", "both"), port, follows });
    }
    out
}
pub fn ports(s: &Server) -> Vec<Port> {
    let Some(g) = of(s) else { return vec![] };
    ports_with(&g, s.p().get("ports").unwrap_or(&Json::Null), 0)
}
pub fn main_port(s: &Server) -> i64 {
    let Some(g) = of(s) else { return 0 };
    let ps = ports(s);
    let pref = g.str_or("pref", "");
    ps.iter().find(|p| p.key == pref).or(ps.first()).map(|p| p.port).unwrap_or(0)
}
/// Is one of these ports used by both lists?
pub fn clash(a: &[Port], b: &[Port]) -> Option<i64> {
    a.iter().find(|x| b.iter().any(|y| x.port == y.port && (x.proto == y.proto || x.proto == "both" || y.proto == "both"))).map(|x| x.port)
}
/// A block of ports for a new server that no other server uses.
pub fn free_ports(app: &App, g: &Json) -> Vec<Port> {
    let used: Vec<Port> = app.list().iter().flat_map(|s| s.all_ports()).collect();
    for k in 0..200 {
        let p = ports_with(g, &Json::Null, k * 10);
        if p.iter().all(|x| x.port < 65000) && clash(&p, &used).is_none() {
            return p;
        }
    }
    ports_with(g, &Json::Null, 0)
}

// ---------------------------------------------------------------- settings
pub fn field<'a>(g: &'a Json, k: &str) -> Option<&'a Json> {
    arr(g, "set").iter().find(|f| f.str_or("k", "") == k)
}
fn stored(s: &Server, k: &str) -> Option<String> {
    s.profile.lock().unwrap().get("gs").and_then(|g| g.get(k)).and_then(|v| v.as_str().map(|x| x.to_string()))
}
/// A setting's raw value: what the user chose, else the game's default.
pub fn raw_value(s: &Server, g: &Json, k: &str) -> String {
    stored(s, k).or_else(|| field(g, k).and_then(|f| f.get("d")).and_then(|d| d.as_str().map(|x| x.to_string()))).unwrap_or_default()
}

fn var(s: &Server, g: &Json, name: &str, depth: u8) -> String {
    let slash = |p: PathBuf| format!("{}{}", p.display(), sep());
    let n = name.trim();
    if let Some(x) = n.strip_prefix("Windows:") {
        return if x.starts_with('$') || x == "ServerExecutable" { var(s, g, x, depth) } else { x.into() };
    }
    if n.starts_with("Linux:") {
        return String::new();
    }
    if n == "newguid()" || n.starts_with("randomdigits(") {
        return util::token(); // normally settled when the server is made
    }
    if let Some(k) = n.strip_prefix('$') {
        match k {
            "ServerName" => return s.name(),
            "ServerNameSafe" => return s.name().split_whitespace().collect::<Vec<_>>().join("_"),
            "FullRootDir" => return slash(root_dir(s, g)),
            "FullBaseDir" => return slash(base_dir(s, g)),
            "FullInstanceDir" => return slash(s.dir()),
            "ApplicationIPBinding" => return "0.0.0.0".into(),
            "ApplicationIPBindingBracketed" => return "0.0.0.0".into(),
            "ExternalIP" => return crate::launchers::public_ip().unwrap_or_default(),
            "RemoteAdminPassword" => return admin_password(s),
            "MaxUsers" => {
                let v = raw_value(s, g, "$MaxUsers");
                return if v.is_empty() { g.str_or("max", "10") } else { v };
            }
            "FormattedArgs" => return formatted_args(s, g, depth),
            "PlatformArgs" => return expand_d(s, g, &g.str_or("win", ""), depth + 1),
            _ => {}
        }
        if let Some(p) = ports(s).iter().find(|p| p.key == k) {
            return p.port.to_string();
        }
    }
    // Templates name some settings by the key they have in the game's file
    if field(g, n).is_none() {
        if let Some(k) = arr(g, "set").iter().find(|f| f.str_or("p", "") == n).map(|f| f.str_or("k", "")).filter(|k| k != n) {
            return var(s, g, &k, depth + 1);
        }
    }
    expand_d(s, g, &raw_value(s, g, n), depth + 1)
}

pub fn expand(s: &Server, g: &Json, t: &str) -> String {
    expand_d(s, g, t, 0)
}
fn expand_d(s: &Server, g: &Json, t: &str, depth: u8) -> String {
    let mut t = t.to_string();
    if depth > 6 {
        return t;
    }
    // innermost {{...}} first, so nested ones work
    for _ in 0..400 {
        let Some(e) = t.find("}}") else { break };
        let Some(b) = t[..e].rfind("{{") else { break };
        let v = var(s, g, &t[b + 2..e], depth);
        t.replace_range(b..e + 2, &v.replace("{{", "").replace("}}", ""));
    }
    t
}

fn formatted_args(s: &Server, g: &Json, depth: u8) -> String {
    if depth > 3 {
        return String::new();
    }
    let f0 = g.str_or("fmt", "-{0} {1}");
    let mut out: Vec<String> = vec![];
    for f in arr(g, "set").iter().filter(|f| has(f, "cl")) {
        let k = f.str_or("k", "");
        let v = var(s, g, &k, depth + 1);
        if has(f, "se") && v.trim().is_empty() {
            continue;
        }
        let p = f.str_or("p", &k);
        if has(f, "f") {
            if v.trim_start().starts_with(['-', '+']) {
                out.push(v);
            } else if !v.is_empty() && !v.eq_ignore_ascii_case("false") {
                out.push(f0.replace("{0}", &p).split("{1}").next().unwrap_or("").trim_end_matches(['=', '"', ' ']).to_string());
            }
        } else if has(f, "np") {
            if !v.is_empty() {
                out.push(v);
            }
        } else {
            // An option with nothing after it would swallow the next one or be refused
            if v.trim().is_empty() && f0.trim_end().ends_with(" {1}") {
                continue;
            }
            out.push(f0.replace("{0}", &p).replace("{1}", &v));
        }
    }
    out.join(&g.str_or("delim", " "))
}

/// The admin / RCON password, made up once per server.
pub fn admin_password(s: &Server) -> String {
    let mut p = s.profile.lock().unwrap();
    let v = p.str_or("admin_password", "");
    if !v.is_empty() {
        return v;
    }
    let t: String = util::token().chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    p.set("admin_password", t.as_str());
    t
}

/// Which config file a setting lives in.
fn file_of<'a>(s: &Server, g: &'a Json, f: &Json) -> Option<&'a Json> {
    if has(f, "cl") || has(f, "np") {
        return None;
    }
    let k = f.str_or("k", "");
    if f.str_or("sp", "").starts_with("listfile") {
        return None;
    }
    if !k.starts_with('$') {
        let tag = format!("{{{{{}}}}}", k);
        if ["args", "win", "exe", "wd"].iter().any(|a| g.str_or(a, "").contains(&tag)) || arr(g, "cfg").iter().any(|c| c.str_or("file", "").contains(&tag)) || arr(g, "stages").iter().any(|c| c.str_or("cs", "") == k || c.str_or("v", "").contains(&tag)) {
            return None;
        }
    }
    let autos: Vec<&Json> = arr(g, "cfg").iter().filter(|c| has(c, "auto") && c.str_or("type", "") != "template").collect();
    let tgt = f.str_or("tgt", "");
    if !tgt.is_empty() {
        return autos.into_iter().find(|c| c.str_or("name", "") == tgt);
    }
    let p = f.str_or("p", &k);
    let of = |t: &str| autos.iter().copied().filter(|c| c.str_or("type", "") == t && c.str_or("name", "").is_empty()).collect::<Vec<_>>();
    let pick = |v: Vec<&'a Json>| -> Option<&'a Json> {
        if v.len() < 2 {
            return v.first().copied();
        }
        // several files of this kind: the one that already has the key
        v.iter().copied().find(|c| util::read_string(&cfg_path(s, g, c)).map(|t| get_in(&t, c, &p).is_some()).unwrap_or(false))
    };
    if p.starts_with('$') && !p[1..].starts_with(|c: char| c.is_ascii_uppercase()) || p.starts_with("$.") || p.starts_with("$[") {
        return pick(of("json"));
    }
    if p.starts_with('/') && !of("xml").is_empty() {
        return of("xml").first().copied();
    }
    let ini = of("ini");
    if p.contains('.') && !ini.is_empty() {
        return pick(ini);
    }
    let kv = of("kvp");
    if !kv.is_empty() {
        return if kv.len() == 1 { kv.first().copied() } else { pick(kv.clone()).or(kv.first().copied()) };
    }
    if !ini.is_empty() {
        return pick(ini);
    }
    pick(of("json"))
}

pub fn cfg_path(s: &Server, g: &Json, c: &Json) -> PathBuf {
    join(&base_dir(s, g), &expand(s, g, &c.str_or("file", "")))
}
fn split_ini(p: &str) -> (Option<&str>, &str) {
    match p.rsplit_once('.') {
        Some((a, b)) if !b.is_empty() => (Some(a), b),
        _ => (None, p),
    }
}
fn fmt_of(c: &Json) -> LineFmt {
    LineFmt::new(&c.str_or("fmt", "{0}={1}"))
}
fn get_in(text: &str, c: &Json, p: &str) -> Option<String> {
    match c.str_or("type", "").as_str() {
        "json" => Json::parse(text.trim_start_matches('\u{feff}')).ok().and_then(|j| gc::json_at(&j, &gc::json_path(p)).map(gc::json_text)),
        "xml" => gc::xml_get(text, p),
        "ini" => {
            let (sec, k) = split_ini(p);
            gc::line_get(text, sec, false, k, &fmt_of(c))
        }
        _ => gc::line_get(text, None, true, p, &fmt_of(c)),
    }
}
/// New text, or None if this file can't take the setting yet.
fn set_in(text: &str, c: &Json, p: &str, v: &str, f: &Json) -> Option<String> {
    match c.str_or("type", "").as_str() {
        "json" => {
            let mut j = if text.trim().is_empty() { Json::obj() } else { Json::parse(text.trim_start_matches('\u{feff}')).ok()? };
            let path = gc::json_path(p);
            let val = gc::json_value(v, &f.str_or("t", "text"), &f.str_or("sp", ""), gc::json_at(&j, &path));
            gc::json_put(&mut j, &path, val);
            Some(j.pretty())
        }
        "xml" => gc::xml_set(text, p, v),
        "ini" => {
            let (sec, k) = split_ini(p);
            Some(gc::line_set(text, sec, false, k, v, &fmt_of(c)))
        }
        _ => Some(gc::line_set(text, None, true, p, v, &fmt_of(c))),
    }
}

/// Write settings into the game's config files. Runs before every start and after saving.
/// The file is the truth: a value is only written when it changed here, when the file doesn't
/// have it yet, or when it's managed (ports, passwords, player limit).
pub fn apply_configs(s: &Server) -> Vec<String> {
    let Some(g) = of(s) else { return vec![] };
    let mut notes = vec![];
    let mut texts: BTreeMap<PathBuf, (String, String)> = BTreeMap::new(); // path -> (before, now)
    let mut done: Vec<(String, String)> = vec![];
    let applied = s.p().get("gs_applied").cloned().unwrap_or_else(Json::obj);
    let mut named = s.p().get("named").cloned().unwrap_or_else(Json::obj);
    for f in arr(&g, "set") {
        let k = f.str_or("k", "");
        let Some(c) = file_of(s, &g, f) else { continue };
        if c.str_or("fmt", "").starts_with("<?xml") {
            continue;
        }
        let p = f.str_or("p", &k);
        let path = cfg_path(s, &g, c);
        let ent = texts.entry(path.clone()).or_insert_with(|| {
            let t = util::read_string(&path).unwrap_or_default();
            (t.clone(), t)
        });
        let managed = k.starts_with('$');
        let chosen = stored(s, &k);
        let val = if managed { var(s, &g, &k, 0) } else { expand(s, &g, &raw_value(s, &g, &k)) };
        let cur = get_in(&ent.1, c, &p);
        // An untouched example file has the example's name and so on, not this server's
        let stock = !ent.0.is_empty() && g.get("files").map(|x| matches!(x, Json::Obj(m) if m.iter().any(|(_, v)| v.as_str() == Some(ent.0.as_str())))).unwrap_or(false);
        let changed = chosen.is_some() && applied.get(&k).and_then(|x| x.as_str()) != chosen.as_deref();
        // XML configs list every option the game knows; games like 7 Days to Die refuse to start
        // when they find one that isn't theirs (any more).
        let strict = c.str_or("type", "") == "xml" && p.contains("property[@name=") && !ent.0.trim().is_empty();
        if strict && cur.is_none() {
            continue;
        }
        // A config that ships with the game has the maker's server name in it
        let theirs = f.str_or("d", "").contains("{{$ServerName") && s.p().i64_or("last_start", 0) == 0 && applied.get(&k).is_none() && !named.bool_or(&k, false);
        if theirs {
            named.set(&k, true);
        }
        let missing = (cur.is_none() || stock || theirs) && f.get("d").is_some();
        if !(managed || changed || missing) {
            continue;
        }
        if managed && val.is_empty() {
            continue;
        }
        if cur.as_deref() == Some(val.as_str()) {
            if let Some(v) = chosen {
                done.push((k, v));
            }
            continue;
        }
        match set_in(&ent.1, c, &p, &val, f) {
            Some(t) => {
                ent.1 = t;
                if let Some(v) = chosen {
                    done.push((k, v));
                }
            }
            None if c.str_or("type", "") == "json" && !ent.1.trim().is_empty() => {
                let m = format!("{} isn't valid JSON, so settings can't be saved into it. Fix it on the Config files tab.", path.file_name().unwrap_or_default().to_string_lossy());
                if !notes.contains(&m) {
                    notes.push(m);
                }
            }
            None => {}
        }
    }
    // Files made of mapped lines
    for c in arr(&g, "cfg").iter().filter(|c| c.get("sub").is_some()) {
        if c.str_or("fmt", "").starts_with("<?xml") {
            continue;
        }
        let path = cfg_path(s, &g, c);
        let ent = texts.entry(path.clone()).or_insert_with(|| {
            let t = util::read_string(&path).unwrap_or_default();
            (t.clone(), t)
        });
        let fresh = ent.0.is_empty();
        let lf = fmt_of(c);
        for sec in arr(c, "sub") {
            let Some(sv) = sec.as_arr() else { continue };
            let head = sv.first().and_then(|h| h.as_str()).unwrap_or("$root").to_string();
            let sec = if head == "$root" { None } else { Some(head.as_str()) };
            let Some(Json::Obj(m)) = sv.get(1) else { continue };
            for (key, set) in m {
                let set = set.as_str().unwrap_or("");
                let v = if set.starts_with('$') || field(&g, set).is_some() { var(s, &g, set, 0) } else { set.to_string() };
                if key.is_empty() {
                    // a block of raw lines owned by one setting
                    let chosen = stored(s, set);
                    let changed = chosen.is_some() && applied.get(set).and_then(|x| x.as_str()) != chosen.as_deref();
                    if !(fresh || changed) || v.is_empty() && !changed {
                        continue;
                    }
                    if m.len() == 1 && sec.is_none() {
                        ent.1 = format!("{}\n", v.trim_end());
                    } else {
                        let old = applied.str_or(set, "");
                        if !old.is_empty() {
                            ent.1 = ent.1.replace(&format!("{}\n", old.trim_end()), "");
                        }
                        if !v.is_empty() {
                            if !ent.1.ends_with('\n') && !ent.1.is_empty() {
                                ent.1.push('\n');
                            }
                            ent.1.push_str(&format!("{}\n", v.trim_end()));
                        }
                    }
                    if let Some(x) = chosen {
                        done.push((set.into(), x));
                    }
                    continue;
                }
                let cur = gc::line_get(&ent.1, sec, false, key, &lf);
                let chosen = stored(s, set);
                let changed = chosen.is_some() && applied.get(set).and_then(|x| x.as_str()) != chosen.as_deref();
                if cur.is_none() || set.starts_with('$') || changed {
                    if cur.as_deref() != Some(v.as_str()) {
                        ent.1 = gc::line_set(&ent.1, sec, false, key, &v, &lf);
                    }
                    if let Some(x) = chosen {
                        done.push((set.into(), x));
                    }
                }
            }
        }
    }
    // Whole-file templates. If the user edited the file by hand, leave it alone.
    let mut hashes = s.p().get("tpl_hash").cloned().unwrap_or_else(Json::obj);
    for c in arr(&g, "cfg").iter().filter(|c| c.str_or("type", "") == "template") {
        let tpl = c.str_or("tpl", "");
        let path = cfg_path(s, &g, c);
        let raw = util::read_string(&join(&s.dir(), &tpl)).or_else(|| bundled_template(&g, &tpl));
        let Some(raw) = raw else { continue };
        let now = util::read_string(&path);
        let key = c.str_or("file", "");
        let last = hashes.str_or(&key, "");
        if let Some(t) = &now {
            if s.p().i64_or("last_start", 0) > 0 && !last.is_empty() && hash(t) != last {
                let m = format!("{} was edited by hand, so the Settings tab no longer writes it. Delete the file to go back.", path.file_name().unwrap_or_default().to_string_lossy());
                notes.push(m);
                continue;
            }
        }
        let t = expand(s, &g, &raw);
        hashes.set(&key, hash(&t));
        if now.as_deref() != Some(t.as_str()) {
            texts.insert(path, (now.unwrap_or_default(), t));
        }
    }
    for (path, (old, new)) in &texts {
        if old != new {
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Err(e) = util::write_atomic(path, new.as_bytes()) {
                notes.push(format!("Couldn't write {}: {}", path.display(), e));
            }
        }
    }
    {
        let mut p = s.profile.lock().unwrap();
        let mut a = applied;
        for (k, v) in done {
            a.set(&k, v);
        }
        p.set("gs_applied", a);
        p.set("named", named);
        p.set("tpl_hash", hashes);
    }
    s.save_profile();
    notes
}

fn hash(t: &str) -> String {
    format!("{:08x}{:x}", crate::deflate::crc32(t.as_bytes()), t.len())
}
fn bundled_template(g: &Json, tpl: &str) -> Option<String> {
    let n = tpl.rsplit(['/', '\\']).next()?;
    let st = arr(g, "stages").iter().find(|s| s.str_or("k", "") == "bundled" && s.str_or("a", "") == n)?;
    g.get("files")?.get(&st.str_or("d", ""))?.as_str().map(|x| x.to_string())
}

/// Everything the Settings tab needs: field, current value, whether it's changed from default.
pub fn settings_json(s: &Server) -> Json {
    let Some(g) = of(s) else { return Json::Arr(vec![]) };
    let mut cache: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    let applied = s.p().get("gs_applied").cloned().unwrap_or_else(Json::obj);
    let mut out = vec![];
    for f in arr(&g, "set") {
        let k = f.str_or("k", "");
        if has(f, "hid") || f.str_or("t", "") == "hidden" && k != "$RemoteAdminPassword" || ports(s).iter().any(|p| format!("${}", p.key) == k) {
            continue;
        }
        let mut v = raw_value(s, &g, &k);
        if k == "$RemoteAdminPassword" {
            v = admin_password(s);
        }
        if let Some(rest) = f.str_or("sp", "").strip_prefix("listfile:") {
            v = util::read_string(&join(&s.dir(), &expand(s, &g, rest))).unwrap_or(v);
        } else if let Some(c) = file_of(s, &g, f) {
            let path = cfg_path(s, &g, c);
            let t = cache.entry(path.clone()).or_insert_with(|| util::read_string(&path));
            let pending = stored(s, &k).is_some() && applied.get(&k).and_then(|x| x.as_str()).map(|x| x.to_string()) != stored(s, &k);
            if let (Some(t), false) = (t, pending) {
                if let Some(x) = get_in(t, c, &f.str_or("p", &k)) {
                    v = x;
                }
            }
        }
        let shown = v.replace("{{$ServerNameSafe}}", &s.name().split_whitespace().collect::<Vec<_>>().join("_")).replace("{{$ServerName}}", &s.name());
        out.push(f.clone().with("v", shown));
    }
    Json::Arr(out)
}

pub fn save_settings(s: &Server, vals: &Json) -> Result<String, String> {
    let g = of(s).ok_or("unknown game")?;
    let mut stage_change = false;
    if let Json::Obj(v) = vals {
        for (k, x) in v {
            let Some(f) = field(&g, k) else { continue };
            let val = match x {
                Json::Str(t) => t.clone(),
                Json::Num(n) => Json::Num(*n).to_string(),
                Json::Bool(b) => b.to_string(),
                _ => continue,
            };
            let old = raw_value(s, &g, k);
            if let Some(rest) = f.str_or("sp", "").strip_prefix("listfile:") {
                let p = join(&s.dir(), &expand(s, &g, rest));
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                util::write_atomic(&p, val.as_bytes())?;
                continue;
            }
            let mut p = s.profile.lock().unwrap();
            if k == "$RemoteAdminPassword" {
                p.set("admin_password", val);
                continue;
            }
            if p.get("gs").is_none() {
                p.set("gs", Json::obj());
            }
            p.get_mut("gs").unwrap().set(k, val.as_str());
            if let Some(a) = p.get_mut("gs_applied") {
                a.remove(k); // write it again even if it's the same text as last time
            }
            if old != val && arr(&g, "stages").iter().any(|st| st.str_or("cs", "") == *k || st.str_or("v", "").contains(k.as_str())) {
                stage_change = true;
            }
        }
    }
    s.save_profile();
    // Before the first install there's nothing to write into: a file made now would keep the game's
    // own complete one from being put there. The install writes these settings afterwards.
    let notes = if installed(s) || cfg!(test) { apply_configs(s) } else { vec![] };
    let mut m = if stage_change { "Saved. Press Update to download what changed.".to_string() } else if s.is_running() { "Saved. Restart the server for this to take effect.".into() } else { "Saved.".into() };
    for n in notes {
        m.push(' ');
        m.push_str(&n);
    }
    Ok(m)
}

// ---------------------------------------------------------------- create
pub fn create(app: &Arc<App>, b: &Json) -> Result<Arc<Server>, String> {
    let id = b.str_or("game", "");
    let g = recipe(&id).ok_or("Unknown game")?;
    let name = b.str_or("name", "").trim().to_string();
    if name.is_empty() {
        return Err("Give the server a name".into());
    }
    let folder = util::safe_name(&name);
    let root = app.home.join("servers").join(&folder);
    if root.exists() {
        return Err(format!("A server called \"{}\" already exists", folder));
    }
    let save_in = b.str_or("save_in", "").trim().trim_matches('"').to_string();
    let custom = !save_in.is_empty() && PathBuf::from(&save_in) != app.home.join("servers");
    let dir = if custom { PathBuf::from(&save_in).join(&folder) } else { root.join("server") };
    if custom && dir.exists() && std::fs::read_dir(&dir).map(|mut r| r.next().is_some()).unwrap_or(false) {
        return Err(format!("{} already exists and isn't empty", dir.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make {}: {}", dir.display(), e))?;
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut prof = crate::server::default_profile(&name);
    prof.set("game", id.as_str());
    prof.set("server_args", "");
    if custom {
        prof.set("dir", dir.to_string_lossy().into_owned());
    }
    let mut ps = Json::obj();
    for p in free_ports(app, &g).iter().filter(|p| p.follows.is_none()) {
        ps.set(&p.key, p.port);
    }
    if let Some(Json::Obj(v)) = b.get("ports") {
        for (k, x) in v {
            ps.set(k, x.clone());
        }
    }
    prof.set("ports", ps);
    // Settle one-time random values now so they never change later.
    let mut gs = Json::obj();
    for f in arr(&g, "set") {
        let d = f.str_or("d", "");
        if d.contains("newguid()") || d.contains("randomdigits(") {
            let hex = util::token();
            let hex = format!("{}{}", hex, util::token());
            let mut v = d.replace("{{newguid()}}", &format!("{}-{}-4{}-a{}-{}", &hex[..8], &hex[8..12], &hex[12..15], &hex[15..18], &hex[18..30]));
            while let Some(i) = v.find("{{randomdigits(") {
                let e = v[i..].find("}}").map(|x| i + x + 2).unwrap_or(v.len());
                let n: usize = v[i + 15..e].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(8);
                let mut dg: String = hex.bytes().chain(util::token().bytes()).map(|b| char::from(b'1' + b % 9)).collect();
                dg.truncate(n);
                v.replace_range(i..e, &dg);
            }
            gs.set(&f.str_or("k", ""), v);
        }
    }
    if let Some(Json::Obj(v)) = b.get("settings") {
        for (k, x) in v {
            gs.set(k, x.clone());
        }
    }
    // A required admin password gets a random one, shown on the Game Settings tab
    for f in arr(&g, "set").iter().filter(|f| has(f, "req") && f.str_or("t", "") == "pass" && f.str_or("l", "").to_lowercase().contains("admin password")) {
        if gs.str_or(&f.str_or("k", ""), "").is_empty() {
            gs.set(&f.str_or("k", ""), util::token().chars().take(12).collect::<String>());
        }
    }
    prof.set("gs", gs);
    util::write_atomic(&root.join("smithy-rs.json"), prof.pretty().as_bytes())?;
    let s = Server::open(folder, root);
    app.servers.lock().unwrap().push(s.clone());
    app.servers.lock().unwrap().sort_by_key(|x| x.order());
    Ok(s)
}

// ---------------------------------------------------------------- install / update
static STEAM: Mutex<()> = Mutex::new(()); // SteamCMD runs one job at a time

pub fn steam_dir(app: &App) -> PathBuf {
    app.home.join("steamcmd")
}
fn steam_exe(app: &App) -> PathBuf {
    steam_dir(app).join(if cfg!(windows) { "steamcmd.exe" } else { "steamcmd.sh" })
}
pub fn ensure_steamcmd(app: &App, log: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let exe = steam_exe(app);
    if exe.is_file() {
        return Ok(exe);
    }
    let dir = steam_dir(app);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    log("Downloading SteamCMD from Valve (first time only)…");
    let z = dir.join(if cfg!(windows) { "steamcmd.zip" } else { "steamcmd.tar.gz" });
    let url = if cfg!(windows) { "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip" } else { "https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz" };
    crate::jars::http_get(url, &z)?;
    unpack(&z, &dir)?;
    let _ = std::fs::remove_file(&z);
    log("Setting up SteamCMD…");
    let mut c = Command::new(&exe);
    c.arg("+quit").current_dir(&dir).stdin(Stdio::null());
    hide_window(&mut c);
    let _ = c.output();
    if exe.is_file() { Ok(exe) } else { Err("SteamCMD didn't install correctly".into()) }
}

/// Run a program, sending each output line to `f`. Returns the exit code.
pub fn run_lines(c: &mut Command, f: &(dyn Fn(&str) + Sync)) -> Result<i32, String> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(c);
    let mut ch = c.spawn().map_err(|e| format!("Couldn't run {}: {}", Path::new(c.get_program()).display(), e))?;
    let (o, e) = (ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
    std::thread::scope(|sc| {
        sc.spawn(|| read_lines(e, f));
        read_lines(o, f);
    });
    Ok(ch.wait().map_err(|e| e.to_string())?.code().unwrap_or(-1))
}
fn read_lines(r: impl std::io::Read, f: &(dyn Fn(&str) + Sync)) {
    let mut r = BufReader::new(r);
    let mut b = vec![];
    loop {
        b.clear();
        match r.read_until(b'\n', &mut b) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let t = crate::server::strip_ansi(String::from_utf8_lossy(&b).trim_end());
                if !t.trim().is_empty() {
                    f(&t);
                }
            }
        }
    }
}

pub const NEED_LOGIN: &str = "STEAM_LOGIN_NEEDED";

#[derive(Default)]
struct SteamResult {
    ok: bool,
    no_sub: bool,
    login_bad: bool,
    err: String,
}

fn steam_run(app: &App, dir: &Path, user: &str, jobs: &[String], watch: Option<(&Server, i64)>) -> Result<SteamResult, String> {
    let exe = steam_exe(app);
    let res = Mutex::new(SteamResult::default());
    let mut c = Command::new(&exe);
    c.current_dir(steam_dir(app)).arg("+force_install_dir").arg(dir).arg("+login").arg(user);
    for j in jobs {
        c.args(j.split(' ').filter(|x| !x.is_empty()));
    }
    c.arg("+quit");
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|sc| -> Result<(), String> {
        if let Some((s, id)) = watch {
            let (done, dir) = (&done, dir.to_path_buf());
            sc.spawn(move || {
                let acf = dir.join("steamapps").join(format!("appmanifest_{}.acf", id));
                let mut last = String::new();
                let mut n = 0;
                let mut seen: std::collections::VecDeque<(std::time::Instant, u64)> = Default::default();
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                    n += 1;
                    if n % 6 != 0 {
                        continue;
                    }
                    let t = util::read_string(&acf).unwrap_or_default();
                    let num = |k: &str| t.lines().find_map(|l| l.trim().strip_prefix(&format!("\"{}\"", k))).and_then(|v| v.trim().trim_matches('"').parse::<u64>().ok()).unwrap_or(0);
                    let total = num("BytesToDownload");
                    let got = num("BytesDownloaded").max(util::dir_size(&dir.join("steamapps").join("downloading"))).min(if total > 0 { total } else { u64::MAX });
                    let m = if total > 0 { format!("Downloading {} of {} ({}%)", util::human_size(got), util::human_size(total), got * 100 / total) } else if got > 0 { format!("Downloading… {}", util::human_size(got)) } else { "Asking Steam for the files…".to_string() };
                    // Speed over the last half minute, and what that means for the rest
                    seen.push_back((std::time::Instant::now(), got));
                    if seen.len() > 10 {
                        seen.pop_front();
                    }
                    let (t0, b0) = seen[0];
                    let speed = got.saturating_sub(b0) as f64 / t0.elapsed().as_secs_f64().max(0.1);
                    let m = if total > 0 && got < total && seen.len() > 2 && speed > 50_000.0 {
                        format!("{}, {}/s, {} left", m, util::human_size(speed as u64), about((total - got) as f64 / speed))
                    } else {
                        m
                    };
                    if m != last {
                        s.set_progress(&m, if total > 0 { got as f32 / total as f32 } else { -1.0 });
                        last = m;
                    }
                }
            });
        }
        let r = run_lines(&mut c, &|l| {
            let mut r = res.lock().unwrap();
            if l.starts_with("Success!") || l.contains("Success. Downloaded item") {
                r.ok = true;
            }
            if l.contains("No subscription") || l.contains("Access Denied") {
                r.no_sub = true;
            }
            if l.contains("Invalid Password") || l.contains("Cached credentials not found") || l.contains("Account Logon Denied") || l.contains("Two-factor") || l.contains("Login Failure") || l.contains("password:") || l.contains("(No Connection)") || l.contains("Rate Limit") {
                r.login_bad = true;
                r.err = l.to_string();
            }
            if l.contains("ERROR!") || l.starts_with("Error!") {
                r.err = l.to_string();
            }
            let noisy = l.starts_with("Redirecting") || l.starts_with("Logging directory") || l.contains("-- type 'quit'") || l.contains("Update state (0x") || l.starts_with("Loading Steam API") || l.starts_with("[") && l.contains('%');
            if let (Some((s, _)), false) = (watch, noisy) {
                s.push_line(format!("[Steam] {}", l.replace(user, if user == "anonymous" { user } else { "(your account)" })));
            }
        });
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        r.map(|_| ())
    })?;
    Ok(res.into_inner().unwrap())
}

/// A rough time in words.
fn about(secs: f64) -> String {
    match secs {
        s if s < 50.0 => "under a minute".into(),
        s if s < 5400.0 => format!("about {} min", (s / 60.0).ceil() as i64),
        s => format!("about {:.1} hours", s / 3600.0),
    }
}

/// Signed in by QR code: that sign-in lives in DepotDownloader, not in SteamCMD.
fn by_qr(app: &App) -> bool {
    app.setting("steam_via").as_str() == Some("qr")
}

fn steam_user(app: &App) -> String {
    app.setting("steam_user").as_str().unwrap_or("").trim().to_string()
}

/// Download or update one Steam app into a folder.
fn steam_app(app: &App, s: &Server, id: &str, dir: &Path, branch: &str) -> Result<(), String> {
    ensure_steamcmd(app, &|m| s.note(m))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let busy = STEAM.try_lock().is_err();
    if busy {
        s.note("Another Steam download is running; this one starts after it.");
        s.set_progress("Waiting for another Steam download…", -1.0);
    }
    let _l = STEAM.lock().unwrap_or_else(|e| e.into_inner());
    let beta = match branch.trim() {
        "" | "public" | "none" | "default" => String::new(),
        b => format!(" -beta {}", b),
    };
    let jobs = vec![format!("+app_update {}{} validate", id, beta)];
    let num = id.parse().unwrap_or(0);
    let user = steam_user(app);
    let own = s.p().bool_or("steam_login", false);
    let mut who = vec![];
    if !own {
        who.push("anonymous".to_string());
    }
    if !user.is_empty() {
        who.push(user);
    }
    let mut last = SteamResult::default();
    for w in &who {
        for attempt in 0..3 {
            let r = if w != "anonymous" && by_qr(app) {
                s.set_progress("Asking Steam for the files…", -1.0);
                let b = beta.trim().trim_start_matches("-beta ").to_string();
                let g = crate::depotdl::download(app, Some(s), w, id, None, &b, dir)?;
                SteamResult { ok: g.ok, no_sub: g.no_sub, login_bad: g.login_bad, err: g.err }
            } else {
                steam_run(app, dir, w, &jobs, Some((s, num)))?
            };
            if r.ok {
                if w != "anonymous" {
                    s.profile.lock().unwrap().set("steam_login", true);
                }
                return Ok(());
            }
            let give_up = r.no_sub || r.login_bad;
            last = r;
            if give_up {
                break;
            }
            if attempt < 2 {
                s.note("Steam didn't finish the download; trying again…");
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    }
    if last.no_sub || last.login_bad || who.is_empty() {
        s.profile.lock().unwrap().set("steam_login", true);
        return Err(NEED_LOGIN.into());
    }
    Err(if last.err.is_empty() { "Steam couldn't download the server. Check your internet connection and free disk space, then press Update.".into() } else { format!("Steam: {}", last.err) })
}

/// Download Workshop items into <server>/workshop.
pub fn steam_workshop(app: &App, s: &Server, wapp: i64, ids: &[String], login: bool) -> Result<(), String> {
    ensure_steamcmd(app, &|m| s.note(m))?;
    let _l = STEAM.lock().unwrap_or_else(|e| e.into_inner());
    let dir = s.dir().join("workshop");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let user = steam_user(app);
    if login && user.is_empty() {
        return Err(NEED_LOGIN.into());
    }
    if login && by_qr(app) {
        for (n, i) in ids.iter().enumerate() {
            s.set_progress(&format!("Workshop item {} of {}", n + 1, ids.len()), n as f32 / ids.len() as f32);
            let to = dir.join("steamapps").join("workshop").join("content").join(wapp.to_string()).join(i);
            let g = crate::depotdl::download(app, Some(s), &user, &wapp.to_string(), Some(i), "", &to)?;
            if g.login_bad {
                return Err(NEED_LOGIN.into());
            }
            if !g.ok {
                return Err(format!("Workshop download failed. {}", g.err));
            }
        }
        return Ok(());
    }
    let who = if login { user } else { "anonymous".into() };
    for (n, part) in ids.chunks(20).enumerate() {
        s.set_progress(&format!("Workshop items {}-{} of {}", n * 20 + 1, n * 20 + part.len(), ids.len()), (n * 20) as f32 / ids.len() as f32);
        let jobs: Vec<String> = part.iter().map(|i| format!("+workshop_download_item {} {}", wapp, i)).collect();
        let r = steam_run(app, &dir, &who, &jobs, Some((s, 0)))?;
        if r.login_bad {
            return Err(NEED_LOGIN.into());
        }
        if !r.ok {
            return Err(format!("Workshop download failed. {}", r.err));
        }
    }
    Ok(())
}

/// SteamCMD does one thing at a time.
pub fn steam_lock() -> std::sync::MutexGuard<'static, ()> {
    STEAM.lock().unwrap_or_else(|e| e.into_inner())
}
/// Can SteamCMD use this account without asking for anything?
pub fn steam_check(app: &App, user: &str) -> Result<(), String> {
    let r = steam_run(app, &steam_dir(app).join("check"), user, &[], None)?;
    if r.login_bad {
        return Err("Steam didn't accept the sign-in. Try again, and approve it in the Steam app on your phone if asked.".into());
    }
    Ok(())
}

pub fn unpack(file: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let n = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if n.ends_with(".zip") || n.ends_with(".mcpack") || n.ends_with(".mcaddon") {
        let mut z = crate::zip::ZipReader::open(file)?;
        let entries = z.entries.clone();
        for e in entries.iter() {
            let rel = e.name.replace('\\', "/");
            if rel.split('/').any(|x| x == "..") || rel.starts_with('/') || rel.contains(':') {
                continue;
            }
            // Empty folders matter: some servers don't save when the folder isn't there
            if rel.ends_with('/') {
                std::fs::create_dir_all(dest.join(&rel)).map_err(|e| e.to_string())?;
                continue;
            }
            z.extract_to(e, &dest.join(&rel))?;
        }
        return Ok(());
    }
    // Windows 10+ ships a tar that reads .7z, .rar, .tar.gz, .tar.xz ...
    let tar = std::env::var("SystemRoot").map(|r| format!("{}\\System32\\tar.exe", r)).unwrap_or("tar".into());
    let mut c = Command::new(tar);
    c.arg("-xf").arg(file).arg("-C").arg(dest);
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(format!("Couldn't unpack {}: {}", n, String::from_utf8_lossy(&o.stderr).trim())) }
}

pub fn set_raw_args(c: &mut Command, args: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.raw_arg(args);
    }
    #[cfg(not(windows))]
    c.args(split_args(args));
}
/// Split a command line the way Windows programs do (quotes, \" escapes).
#[cfg_attr(windows, allow(dead_code))]
pub fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut q, mut any) = (vec![], String::new(), false, false);
    let ch: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < ch.len() {
        match ch[i] {
            '\\' if ch.get(i + 1) == Some(&'"') => {
                cur.push('"');
                i += 1;
            }
            '"' => {
                q = !q;
                any = true;
            }
            c if c.is_whitespace() && !q => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
        i += 1;
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Pick a value out of a web API reply: $.a.b, $.assets[0].x, $.assets[?(@.name =~ /re/)].x
pub fn jq(j: &Json, path: &str) -> Option<String> {
    if let Some(i) = path.find("[?(@.") {
        let (list, rest) = (gc::json_at(j, &gc::json_path(&path[..i]))?.as_arr()?.clone(), &path[i + 5..]);
        let (cond, tail) = rest.split_once(")]")?;
        let (key, re) = cond.split_once(" =~ ")?;
        let re = fancy_regex::Regex::new(re.trim().trim_matches('/')).ok()?;
        let hit = list.iter().find(|x| re.is_match(&x.str_or(key.trim(), "")).unwrap_or(false))?;
        return gc::json_at(hit, &gc::json_path(tail)).map(gc::json_text);
    }
    gc::json_at(j, &gc::json_path(path)).map(gc::json_text)
}

fn wanted(s: &Server, g: &Json, st: &Json) -> bool {
    let k = st.str_or("cs", "");
    if k.is_empty() {
        return true;
    }
    let v = var(s, g, &k, 0);
    match st.get("cv").and_then(|x| x.as_str()) {
        Some(c) => v.trim().eq_ignore_ascii_case(expand(s, g, c).trim()),
        None => !v.trim().is_empty() && !v.eq_ignore_ascii_case("false"),
    }
}

fn stage(app: &Arc<App>, s: &Arc<Server>, g: &Json, st: &Json) -> Result<(), String> {
    let (inst, root, base) = (s.dir(), root_dir(s, g), base_dir(s, g));
    let d = expand(s, g, &st.str_or("d", ""));
    let a = expand(s, g, &st.str_or("a", ""));
    let t = st.str_or("t", "");
    let target = if t.is_empty() { base.clone() } else { join(&root, &expand(s, g, &t)) };
    let ow = has(st, "ow");
    let fetch = |url: &str, name: &str| -> Result<(), String> {
        if url.trim().is_empty() || !url.starts_with("http") {
            return Err("no download address (check the version setting)".into());
        }
        let name = if name.is_empty() { url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("download").to_string() } else { name.to_string() };
        let name = util::safe_name(&name.replace("%20", " "));
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let f = target.join(&name);
        s.push_line(format!("[Download] {}", name));
        crate::jars::http_get(url, &f)?;
        if has(st, "z") {
            unpack(&f, &target)?;
            let _ = std::fs::remove_file(&f);
        }
        Ok(())
    };
    match st.str_or("k", "").as_str() {
        "steamcmd" => {
            let dir = if t.is_empty() { root.join(&d) } else { target };
            steam_app(app, s, &d, &dir, &expand(s, g, &st.str_or("v", "")))
        }
        "bundled" => {
            let raw = g.get("files").and_then(|f| f.get(&st.str_or("d", ""))).and_then(|x| x.as_str()).ok_or("missing file")?;
            let name = a.rsplit(['/', '\\']).next().unwrap_or("file");
            let f = target.join(name);
            // Settings files are only put in place once; templates are always refreshed.
            if f.exists() && !name.starts_with("AMP_") && !name.ends_with(".ps1") {
                return Ok(());
            }
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            let data = match raw.strip_prefix("base64:") {
                Some(b) => unbase64(b),
                None => raw.as_bytes().to_vec(),
            };
            util::write_atomic(&f, &data)?;
            if has(st, "z") || name.ends_with(".zip") {
                unpack(&f, &target)?;
            }
            Ok(())
        }
        "fetchurl" => fetch(&d, &a),
        "fetchurlfromjq" => {
            let j = crate::jars::http_json(&d, &app.home)?;
            fetch(&jq(&j, &st.str_or("a", "")).ok_or("the download list has changed; an update to Server Smithy is needed")?, "")
        }
        "githubrelease" => {
            let v = expand(s, g, &st.str_or("v", ""));
            let u = if v.is_empty() || v == "latest" { format!("https://github.com/{}/releases/latest/download/{}", a, d) } else { format!("https://github.com/{}/releases/download/{}/{}", a, v, d) };
            fetch(&u, "")
        }
        "gitrepo" => {
            let repo = d.trim_end_matches(".git").trim_end_matches('/').to_string();
            if repo.is_empty() {
                return Ok(());
            }
            if std::fs::read_dir(&target).map(|r| r.flatten().any(|e| e.file_name() == "resources")).unwrap_or(false) {
                return Ok(());
            }
            let path = repo.strip_prefix("https://github.com/").ok_or("only github.com repositories work here")?;
            let tmp = app.home.join(format!(".dl-{}", util::now_ms()));
            let z = tmp.join("repo.zip");
            crate::jars::http_get(&format!("https://codeload.github.com/{}/zip/HEAD", path), &z)?;
            unpack(&z, &tmp.join("x"))?;
            let top = std::fs::read_dir(tmp.join("x")).ok().and_then(|mut r| r.next()).and_then(|e| e.ok()).map(|e| e.path()).ok_or("empty repository")?;
            let r = util::copy_dir(&top, &target);
            let _ = std::fs::remove_dir_all(&tmp);
            r
        }
        "createdirectory" => std::fs::create_dir_all(join(&inst, &a)).map_err(|e| e.to_string()),
        "createfile" => {
            let f = join(&inst, &a);
            if f.exists() && !ow {
                return Ok(());
            }
            if let Some(p) = f.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::write(&f, d).map_err(|e| e.to_string())
        }
        "copyfilepath" => {
            let (to, from) = (join(&inst, &d), join(&inst, &a));
            if to.is_file() && !ow || !from.exists() {
                return Ok(());
            }
            if from.is_dir() {
                return util::copy_dir(&from, &to);
            }
            let to = if to.is_dir() { to.join(from.file_name().unwrap_or_default()) } else { to };
            if let Some(p) = to.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::copy(&from, &to).map(|_| ()).map_err(|e| e.to_string())
        }
        "extractarchive" => {
            let f = [&inst, &root, &base].iter().map(|b| join(b, &d)).find(|p| p.is_file()).ok_or(format!("{} wasn't downloaded", d))?;
            unpack(&f, &target)?;
            if has(st, "del") {
                let _ = std::fs::remove_file(&f);
            }
            Ok(())
        }
        k @ ("executable" | "cmd") => {
            if !cfg!(windows) {
                return Err("this step only runs on Windows".into());
            }
            let (prog, args) = if k == "cmd" { ("cmd.exe".to_string(), format!("/C {}", a)) } else { (d.clone(), a) };
            let p = join(&inst, &prog);
            let mut c = Command::new(if prog.contains(['\\', '/']) && p.is_file() { p.into_os_string() } else { prog.clone().into() });
            set_raw_args(&mut c, &args);
            c.current_dir(&inst);
            let code = run_lines(&mut c, &|l| s.push_line(l.to_string()))?;
            if code == 0 { Ok(()) } else { Err(format!("step ended with code {}", code)) }
        }
        "pause" => {
            std::thread::sleep(Duration::from_secs(a.trim().parse().unwrap_or(3).min(30)));
            Ok(())
        }
        "startapplication" => first_run(s, g),
        _ => Ok(()),
    }
}

fn unbase64(s: &str) -> Vec<u8> {
    let (mut out, mut acc, mut n) = (vec![], 0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

/// Some games only write their settings files on a first start: start once, then stop.
fn first_run(s: &Arc<Server>, g: &Json) -> Result<(), String> {
    s.note("Starting the server once so it creates its files…");
    let (mut c, _) = command(s, g)?;
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut c);
    let mut ch = c.spawn().map_err(|e| e.to_string())?;
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let re = regex(&g.str_or("ready", ""));
    for r in [Box::new(ch.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(ch.stderr.take().unwrap())] {
        let (s, ready, re) = (s.clone(), ready.clone(), re.clone());
        std::thread::spawn(move || {
            read_lines(r, &|l| {
                s.push_line(l.to_string());
                if re.as_ref().map(|x| x.is_match(l).unwrap_or(false)).unwrap_or(false) {
                    ready.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            })
        });
    }
    for _ in 0..240 {
        std::thread::sleep(Duration::from_millis(500));
        if ready.load(std::sync::atomic::Ordering::Relaxed) || matches!(ch.try_wait(), Ok(Some(_))) {
            break;
        }
    }
    std::thread::sleep(Duration::from_secs(3));
    if g.str_or("exit", "") == "text" {
        use std::io::Write;
        if let Some(i) = ch.stdin.as_mut() {
            let _ = i.write_all(format!("{}\n", g.str_or("exits", "stop")).as_bytes());
        }
    } else {
        crate::sys::ask_to_close(ch.id());
    }
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(500));
        if matches!(ch.try_wait(), Ok(Some(_))) {
            return Ok(());
        }
    }
    crate::sys::kill_tree(ch.id());
    let _ = ch.kill();
    let _ = ch.wait();
    Ok(())
}

/// Download, update or repair a game server in the background. `then_start`: start it after.
pub fn install(app: &Arc<App>, s: &Arc<Server>, then_start: bool) -> Result<(), String> {
    if s.is_running() {
        return Err("Stop the server first, then update it.".into());
    }
    {
        let mut rt = s.rt.lock().unwrap();
        if rt.status == Status::Installing {
            return Err("It's already being installed.".into());
        }
        rt.status = Status::Installing;
    }
    let (app, s) = (app.clone(), s.clone());
    std::thread::spawn(move || {
        crate::backups::before_update(&s);
        let r = install_now(&app, &s);
        s.clear_progress();
        s.rt.lock().unwrap().status = Status::Stopped;
        s.profile.lock().unwrap().set("needs_login", matches!(&r, Err(e) if e == NEED_LOGIN));
        match r {
            Ok(()) => {
                s.profile.lock().unwrap().set("installed_at", util::now_secs());
                s.save_profile();
                s.note("Ready to go.");
                if then_start {
                    if let Err(e) = s.start() {
                        s.note(&format!("Couldn't start: {}", e));
                    }
                }
            }
            Err(e) if e == NEED_LOGIN => {
                s.save_profile();
                s.note("Steam only gives this server to accounts that own the game. Press \"Sign in to Steam\" above, then Update.");
            }
            Err(e) => {
                s.save_profile();
                s.note(&format!("Install failed: {}", e));
            }
        }
    });
    Ok(())
}

pub fn install_now(app: &Arc<App>, s: &Arc<Server>) -> Result<(), String> {
    let g = of(s).ok_or("unknown game")?;
    let first = !installed(s);
    s.note(&format!("{} {}…", if first { "Installing" } else { "Updating" }, g.str_or("name", "")));
    let stages: Vec<Json> = arr(&g, "stages").iter().filter(|st| wanted(s, &g, st)).cloned().collect();
    let n = stages.len();
    for d in [root_dir(s, &g), base_dir(s, &g)] {
        let _ = std::fs::create_dir_all(d);
    }
    // An update may put the game's stock config files back: keep the user's.
    let keep: Vec<(PathBuf, String)> = if first { vec![] } else { arr(&g, "cfg").iter().map(|c| cfg_path(s, &g, c)).filter_map(|p| util::read_string(&p).map(|t| (p, t))).collect() };
    for (i, st) in stages.iter().enumerate() {
        let name = st.str_or("n", "");
        s.rt.lock().unwrap().step = if n > 1 { format!("Step {} of {}: {}", i + 1, n, name) } else { name.clone() };
        s.set_progress("Getting ready…", -1.0);
        s.push_line(format!("[Step {}/{}] {}", i + 1, n, name));
        if let Err(e) = stage(app, s, &g, st) {
            if e == NEED_LOGIN {
                return Err(e);
            }
            if has(st, "opt") {
                s.note(&format!("{} skipped: {}", name, e));
            } else {
                return Err(format!("{}: {}", name, e));
            }
        }
        if has(st, "z") {
            let later = stages[i + 1..].iter().map(|x| x.to_string()).collect::<String>();
            lift(s, &g, &later);
        }
    }
    for (p, t) in &keep {
        if util::read_string(p).as_deref() != Some(t.as_str()) {
            let _ = util::write_atomic(p, t.as_bytes());
        }
    }
    // Source servers look for Steam's own files, which only PCs with Steam have
    if let Some(d) = exe_path(s, &g).filter(|e| e.file_name().map(|n| n.eq_ignore_ascii_case("srcds.exe")).unwrap_or(false)).and_then(|e| e.parent().map(|d| d.to_path_buf())) {
        for f in ["steamclient.dll", "tier0_s.dll", "vstdlib_s.dll"] {
            let from = steam_dir(app).join(f);
            if from.is_file() && !d.join(f).exists() && !d.join("bin").join(f).exists() {
                let _ = std::fs::copy(&from, d.join(f));
            }
        }
    }
    let notes = apply_configs(s);
    for m in notes {
        s.note(&m);
    }
    crate::gamemods::sync_workshop(app, s)?;
    if exe_path(s, &g).map(|p| !p.is_file()).unwrap_or(true) {
        // Steam says "done" to strangers but leaves out what only owners get
        if byo_note(&g).is_none() && steam_user(app).is_empty() && stages.iter().any(|st| st.str_or("k", "") == "steamcmd") {
            return Err(NEED_LOGIN.into());
        }
        return Err(byo_note(&g).unwrap_or_else(|| "The download finished but the server program isn't there. The game may have changed how its server is shipped.".into()));
    }
    snapshot(s, &g);
    Ok(())
}
/// Some archives have everything inside one folder (and games change that now and then). When the
/// server program turns up exactly one folder too deep, move that folder's contents up.
fn lift(s: &Server, g: &Json, later: &str) {
    let Some(exe) = exe_path(s, g) else { return };
    let (Some(home), Some(name)) = (exe.parent(), exe.file_name()) else { return };
    if exe.is_file() || home != base_dir(s, g).as_path() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(home) else { return };
    let deep: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join(name).is_file()).collect();
    let [d] = deep.as_slice() else { return };
    // A later step moves these files itself
    if d.file_name().map(|n| later.contains(&*n.to_string_lossy())).unwrap_or(true) {
        return;
    }
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let to = home.join(e.file_name());
        if !to.exists() {
            let _ = std::fs::rename(e.path(), to);
        }
    }
    let _ = std::fs::remove_dir(d); // only goes when it's empty
}

pub fn byo_note(g: &Json) -> Option<String> {
    g.get("byo").and_then(|x| x.as_str()).map(|x| x.to_string())
}

// ---------------------------------------------------------------- what changed since install
const SKIP: &[&str] = &["steamapps", ".depotdownloader", "workshop", "logs", "log", "crashes", "crashreportclient", "shadercache", "cache", "dumps"];

pub fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, u64, i64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_dir() {
            if !SKIP.contains(&n.as_str()) {
                walk(base, &p, out);
            }
        } else if ft.is_symlink() && p.is_dir() {
            // Some games keep saves in AppData behind a folder link. Follow it, but not in circles.
            let real = p.canonicalize().unwrap_or_default();
            if !SKIP.contains(&n.as_str()) && !real.starts_with(base.canonicalize().unwrap_or_default()) {
                walk(base, &p, out);
            }
        } else if ft.is_file() && !n.ends_with(".log") && !n.ends_with(".dmp") && !n.ends_with(".pdb") && !n.ends_with(&TWIN.to_lowercase()) {
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            out.push((rel, e.metadata().map(|m| m.len()).unwrap_or(0), util::mtime_secs(&p)));
        }
    }
}
/// Remember the freshly installed files, so backups only need what the game and you add.
fn snapshot(s: &Server, _g: &Json) {
    let dir = s.dir();
    let mut now = vec![];
    walk(&dir, &dir, &mut now);
    let file = s.root.join("smithy-files.txt");
    // On updates keep earlier "yours" files out of the list.
    let mine: std::collections::BTreeSet<String> = if file.exists() { changed_files(s).into_iter().collect() } else { Default::default() };
    let t: String = now.iter().filter(|(n, _, _)| !mine.contains(n)).map(|(n, a, b)| format!("{}|{}|{}\n", a, b, n)).collect();
    let _ = util::write_atomic(&file, t.as_bytes());
}
/// Saves, configs and mods: every file added or changed since the install.
pub fn changed_files(s: &Server) -> Vec<String> {
    let dir = s.dir();
    let mut now = vec![];
    walk(&dir, &dir, &mut now);
    let t = util::read_string(&s.root.join("smithy-files.txt"));
    match t {
        Some(t) => {
            let old: std::collections::HashMap<&str, (&str, &str)> = t.lines().filter_map(|l| { let mut p = l.splitn(3, '|'); let (a, b, n) = (p.next()?, p.next()?, p.next()?); Some((n, (a, b))) }).collect();
            now.into_iter().filter(|(n, a, b)| old.get(n.as_str()).map(|(x, y)| *x != a.to_string() || *y != b.to_string()).unwrap_or(true)).map(|x| x.0).collect()
        }
        None => now.into_iter().filter(|(n, a, _)| *a < 512 << 20 && ![".exe", ".dll", ".pak", ".ucas", ".utoc", ".vpk"].iter().any(|x| n.to_lowercase().ends_with(x))).map(|x| x.0).collect(),
    }
}

// ---------------------------------------------------------------- start
const TWIN: &str = "-Smithy.exe";
/// Unreal's build tool can make a "-Cmd" twin of a server: the same program marked as a console
/// one, so Ctrl+C reaches it and it saves before closing. Most games leave it out. Make it the
/// same way: a copy with that one mark changed. The original isn't touched.
fn console_twin(exe: &Path, twin: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Ok(mut b) = std::fs::read(exe) else { return false };
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize);
    let Some(pe) = u32_at(&b, 0x3c) else { return false };
    let sub = pe + 24 + 68;
    if b.get(pe..pe + 4) != Some(b"PE\0\0") || b.get(sub..sub + 2) != Some(&[2, 0]) {
        return false; // not a program we know, or it's a console one already
    }
    b[sub] = 3;
    std::fs::write(twin, &b).is_ok()
}

/// Folder names can have spaces: put quotes around our own folder where a recipe left them out,
/// and drop a closing backslash that would swallow the quote after it.
fn quote_paths(args: &str, dir: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut i = 0;
    while i < args.len() {
        let rest = &args[i..];
        if !dir.is_empty() && rest.starts_with(dir) && dir.contains(' ') && !quoted {
            let end = rest[dir.len()..].find(char::is_whitespace).map(|e| dir.len() + e).unwrap_or(rest.len());
            out.push('"');
            out.push_str(rest[..end].trim_end_matches('\\'));
            out.push('"');
            i += end;
            continue;
        }
        if quoted && rest.starts_with("\\\"") && out.contains(dir) {
            i += 1; // D:\\x\\" -> D:\\x"
            continue;
        }
        let c = rest.chars().next().unwrap();
        if c == '"' {
            quoted = !quoted;
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// cmd gives some characters a meaning of their own when they aren't in quotes.
fn cmd_safe(a: &str) -> String {
    let (mut out, mut q) = (String::new(), false);
    for c in a.chars() {
        match c {
            '"' => q = !q,
            '\r' | '\n' => continue,
            '&' | '|' | '<' | '>' | '^' | '(' | ')' if !q => out.push('^'),
            _ => {}
        }
        out.push(c);
    }
    out
}

/// The program that really runs: the console version of an Unreal server when there is one.
pub fn run_path(s: &Server, g: &Json) -> Option<PathBuf> {
    let mut exe = exe_path(s, g)?;
    let in_unreal = exe.parent().map(|p| p.to_string_lossy().replace('\\', "/").to_lowercase().ends_with("/binaries/win64")).unwrap_or(false);
    // Unreal servers that ship a console version can be closed properly; the other kind can't.
    if let Some(n) = exe.file_name().and_then(|n| n.to_str()).filter(|n| !has(g, "notwin") && (n.contains("-Win64-") || in_unreal || has(g, "twin")) && !n.ends_with("-Cmd.exe")).and_then(|n| n.strip_suffix(".exe")) {
        let (theirs, ours) = (exe.with_file_name(format!("{}-Cmd.exe", n)), exe.with_file_name(format!("{}{}", n, TWIN)));
        if theirs.is_file() {
            exe = theirs;
        } else if util::mtime_secs(&ours) > util::mtime_secs(&exe) || console_twin(&exe, &ours) {
            exe = ours;
        }
    }
    Some(exe)
}

/// The start command and how to show it (passwords hidden).
pub fn command(s: &Server, g: &Json) -> Result<(Command, String), String> {
    let exe = run_path(s, g).ok_or("This game has no server program set. Choose it on the Ports & Launch tab.")?;
    if !exe.is_file() {
        return Err(byo_note(g).unwrap_or_else(|| "The server isn't installed yet. Press Install.".into()));
    }
    let args = {
        let t = expand(s, g, &g.str_or("args", ""));
        let extra = s.p().str_or("server_args", "");
        let t = if g.str_or("args", "").contains("PlatformArgs") || g.str_or("win", "").is_empty() { t } else { format!("{} {}", expand(s, g, &g.str_or("win", "")), t) };
        quote_paths(format!("{} {}", t.trim(), extra.trim()).trim(), &s.dir().to_string_lossy())
    };
    let wd = join(&root_dir(s, g), &expand(s, g, &g.str_or("wd", "")));
    // A few servers only read a real console, not a pipe. Windows' own cmd can hand them one.
    let mut c = if cfg!(windows) && has(g, "con") {
        let mut c = Command::new("cmd.exe");
        set_raw_args(&mut c, &format!("/d /s /c \"\"{}\" {} <CON\"", exe.display(), cmd_safe(&args)));
        c
    } else {
        let mut c = Command::new(&exe);
        set_raw_args(&mut c, &args);
        c
    };
    c.current_dir(if wd.is_dir() { wd } else { exe.parent().map(|p| p.to_path_buf()).unwrap_or_default() });
    if let Some(Json::Obj(v)) = g.get("env") {
        for (k, x) in v {
            c.env(k, expand(s, g, x.as_str().unwrap_or("")));
        }
    }
    let mut shown = format!("{} {}", exe.file_name().unwrap_or_default().to_string_lossy(), args);
    let mut hide = vec![admin_password(s)];
    for f in arr(g, "set").iter().filter(|f| f.str_or("t", "") == "pass") {
        hide.push(var(s, g, &f.str_or("k", ""), 0));
    }
    for h in hide.iter().filter(|h| h.len() > 3) {
        shown = shown.replace(h.as_str(), "******");
    }
    Ok((c, shown))
}

/// Keys, tokens and names this game can't run without and that nobody has filled in yet.
pub fn missing(s: &Server) -> Vec<String> {
    settings_json(s)
        .as_arr()
        .map(|a| a.iter().filter(|f| has(f, "req") && (f.str_or("v", "").trim().is_empty() || f.str_or("t", "") == "bool" && f.str_or("v", "").eq_ignore_ascii_case("false"))).map(|f| f.str_or("l", "")).collect())
        .unwrap_or_default()
}

/// Steps before each start: small per-start jobs from the recipe, config files, mods.
pub fn before_start(app: &Arc<App>, s: &Arc<Server>) -> Result<(), String> {
    let g = of(s).ok_or("unknown game")?;
    let m = missing(s);
    if !m.is_empty() {
        return Err(format!("This server needs {} first. Fill it in on the Game Settings tab; the text beside it says where to get it.", m.join(" and ")));
    }
    // Files only the player's own copy of the game can make
    for f in arr(&g, "need") {
        let to = join(&base_dir(s, &g), &f.str_or("file", ""));
        if to.is_file() {
            continue;
        }
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let one = std::env::var("OneDrive").unwrap_or_default();
        let from = f.str_or("from", "");
        let hit = [format!("{}/Documents/{}", home, from), format!("{}/Documents/{}", one, from)].iter().map(|p| PathBuf::from(native(p))).find(|p| p.is_file());
        match hit {
            Some(p) => {
                if let Some(d) = to.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                std::fs::copy(&p, &to).map_err(|e| e.to_string())?;
                s.note(&format!("Copied {} from your own game.", p.file_name().unwrap_or_default().to_string_lossy()));
            }
            None => return Err(f.str_or("msg", "")),
        }
    }
    for st in arr(&g, "pre").iter().filter(|st| wanted(s, &g, st)) {
        if let Err(e) = stage(app, s, &g, st) {
            if !has(st, "opt") {
                return Err(format!("{}: {}", st.str_or("n", ""), e));
            }
        }
    }
    crate::gamemods::before_start(s);
    for m in apply_configs(s) {
        s.note(&m);
    }
    Ok(())
}

/// How to say something in this game's chat.
pub fn say_command(id: &str, msg: &str) -> Option<String> {
    let m = msg.replace(['"', '\n', ';'], " ");
    let source = ["counter-strike2", "garrys-mod", "left-4-dead2", "left-4-dead", "team-fortress2", "counter-strike-source", "half-life2dm", "day-of-defeat-source", "insurgency", "no-more-room-in-hell", "black-mesa", "fistful-of-frags", "pirates-vikings-knights2", "zombie-panic-source", "synergy", "alien-swarm-reactive-drop", "counter-strike16", "half-life", "counter-strike-czero", "team-fortress-classic", "day-of-defeat", "sven-co-op", "rust", "tshock", "terraria", "tmodloader14", "xonotic", "teeworlds", "quake3-arena", "wolfenstein-et", "minecraft-bedrock", "mta-sa", "fivem", "redm", "fivem-enhanced", "stationeers", "necesse", "mindustry", "sa-mp", "open-mp"];
    Some(match id {
        i if source.contains(&i) => format!("say {}", m),
        "ark-se" | "ark-sa" | "pixark" => format!("ServerChat {}", m),
        "project-zomboid" => format!("servermsg \"{}\"", m),
        "seven-days-to-die" => format!("say \"{}\"", m),
        "palworld" => format!("Broadcast {}", m.replace(' ', "_")),
        "dont-starve-together" => format!("c_announce(\"{}\")", m),
        "factorio" => m,
        "conan-exiles-enhanced" => format!("broadcast {}", m),
        "squad-dedicated-server" | "post-scriptum" => format!("AdminBroadcast {}", m),
        "v-rising" => format!("announce {}", m),
        "dayz-original" | "arma3" | "arma2" => format!("say -1 {}", m),
        "core-keeper" => return None,
        _ => return None,
    })
}
/// Command that writes the world to disk before a live backup.
pub fn save_command(id: &str) -> Option<&'static str> {
    Some(match id {
        "ark-se" | "ark-sa" | "pixark" => "SaveWorld",
        "project-zomboid" | "terraria" | "tshock" | "tmodloader14" | "necesse" | "stationeers" => "save",
        "seven-days-to-die" => "saveworld",
        "palworld" => "Save",
        "rust" => "server.save",
        "dont-starve-together" => "c_save()",
        "factorio" => "/server-save",
        _ => return None,
    })
}

pub fn regex(p: &str) -> Option<Arc<fancy_regex::Regex>> {
    if p.is_empty() {
        return None;
    }
    fancy_regex::Regex::new(p).ok().map(Arc::new)
}

pub fn rcon_target(s: &Server, g: &Json) -> Option<crate::rcon::Target> {
    let kind = g.str_or("admin", "");
    if !kind.ends_with("RCON") {
        return None;
    }
    let r = g.str_or("aref", "");
    let ps = ports(s);
    let port = ps.iter().find(|p| p.key == r).or(if r.is_empty() || r == "0" { ps.first() } else { None })?.port;
    Some(crate::rcon::Target { kind, port: port as u16, password: admin_password(s), login: g.str_or("tlogin", "") })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mk(id: &str) -> Arc<Server> {
        let home = std::env::temp_dir().join(format!("smithy-g-{}-{}", id, util::now_ms()));
        let app = App::load(home);
        create(&app, &Json::obj().with("game", id).with("name", format!("My {} server", id))).unwrap()
    }
    #[test]
    fn catalog_is_complete() {
        assert_eq!(index().len(), 200);
        let mut seen = std::collections::BTreeSet::new();
        for g in index() {
            let id = g.str_or("id", "");
            assert!(seen.insert(id.clone()), "{id} twice");
            if id == "minecraft" {
                continue;
            }
            let r = recipe(&id).unwrap_or_else(|| panic!("{id} has no recipe"));
            assert!(!r.str_or("exe", "").is_empty(), "{id} has no program");
            assert!(!arr(&r, "ports").is_empty(), "{id} has no ports");
            for k in ["ready", "join", "leave"] {
                let p = r.str_or(k, "");
                assert!(p.is_empty() || regex(&p).is_some(), "{id}: bad {k} pattern {p}");
            }
        }
    }
    /// Every game: makes a server, writes its config files, and leaves no blanks unfilled.
    #[test]
    fn every_game_configures() {
        let mut bad: Vec<String> = vec![];
        for g in index().iter().filter(|g| g.str_or("id", "") != "minecraft") {
            let id = g.str_or("id", "");
            let s = mk(&id);
            let r = of(&s).unwrap();
            let args = expand(&s, &r, &format!("{} {}", r.str_or("win", ""), r.str_or("args", "")));
            if args.contains("{{") || args.contains("}}") || ["AMP_Powered", "\"AMP\"", "AMPServer"].iter().any(|x| args.contains(x)) {
                bad.push(format!("{id}: args {args}"));
            }
            if expand(&s, &r, &r.str_or("exe", "")).contains("{{") {
                bad.push(format!("{id}: exe"));
            }
            let read = || arr(&r, "cfg").iter().map(|c| (c.str_or("file", ""), util::read_string(&cfg_path(&s, &r, c)))).collect::<Vec<_>>();
            for m in apply_configs(&s) {
                bad.push(format!("{id}: {m}"));
            }
            let before = read();
            apply_configs(&s);
            let after = read();
            for (x, y) in before.iter().zip(&after) {
                if x != y {
                    let (p, q) = (x.1.clone().unwrap_or_default(), y.1.clone().unwrap_or_default());
                    let d: Vec<&str> = q.lines().filter(|l| !p.lines().any(|z| z == *l)).take(3).collect();
                    bad.push(format!("{id}: {} changes on every start ({} -> {} lines) {d:?}", x.0, p.lines().count(), q.lines().count()));
                }
            }
            for (f, t) in &after {
                for l in t.iter().flat_map(|t| t.lines()).filter(|l| l.contains("{{$") || l.contains("AMP Powered") || l.contains("Powered by AMP")).take(2) {
                    bad.push(format!("{id}: {f}: {l}"));
                }
            }
            assert!(settings_json(&s).as_arr().is_some());
            let _ = std::fs::remove_dir_all(s.root.parent().unwrap().parent().unwrap());
        }
        assert!(bad.is_empty(), "{} problems\n{}", bad.len(), bad.join("\n"));
    }
    #[test]
    fn spaces_in_paths() {
        let d = "D:\\my servers\\a b";
        assert_eq!(quote_paths("D:\\my servers\\a b\\x.dll -server", d), "\"D:\\my servers\\a b\\x.dll\" -server");
        assert_eq!(quote_paths("-p \"D:\\my servers\\a b\\\" -q", d), "-p \"D:\\my servers\\a b\" -q");
        assert_eq!(quote_paths("-n \"say \\\"hi\" x", d), "-n \"say \\\"hi\" x");
    }
    #[test]
    fn cmd_characters() {
        assert_eq!(cmd_safe("-n \"a & b\" x&y"), "-n \"a & b\" x^&y");
    }
    #[test]
    fn valheim_command() {
        let s = mk("valheim");
        let g = of(&s).unwrap();
        save_settings(&s, &Json::obj().with("ServerPassword", "hunter22").with("WorldName", "Mid gard")).unwrap();
        let a = split_args(&expand(&s, &g, &g.str_or("args", "")));
        let at = |k: &str| a.iter().position(|x| x == k).map(|i| a[i + 1].clone()).unwrap_or_default();
        assert_eq!((at("-name"), at("-port"), at("-world"), at("-password")), ("My valheim server".into(), "2456".into(), "Mid gard".into(), "hunter22".into()));
    }
    #[test]
    fn file_is_the_truth() {
        let s = mk("enshrouded");
        let g = of(&s).unwrap();
        apply_configs(&s);
        let f = cfg_path(&s, &g, &arr(&g, "cfg")[0]);
        let t = util::read_string(&f).unwrap();
        assert!(t.contains("My enshrouded server") && t.contains("\"queryPort\": 15637"), "{t}");
        // hand edit survives, settings screen shows it
        std::fs::write(&f, t.replace("My enshrouded server", "Edited")).unwrap();
        apply_configs(&s);
        let v = |k: &str| settings_json(&s).as_arr().unwrap().iter().find(|x| x.str_or("k", "") == k).unwrap().str_or("v", "");
        assert_eq!(v("name"), "Edited");
        save_settings(&s, &Json::obj().with("name", "From app")).unwrap();
        assert!(util::read_string(&f).unwrap().contains("From app"));
        assert_eq!(v("name"), "From app");
    }
    #[test]
    fn json_picker() {
        let j = Json::parse(r#"{"assets":[{"name":"a-linux.zip","u":"1"},{"name":"KissMP_1.zip","u":"2"}]}"#).unwrap();
        assert_eq!(jq(&j, "$.assets[?(@.name =~ /^KissMP_.*\\.zip$/)].u").as_deref(), Some("2"));
        assert_eq!(jq(&j, "$.assets.[0].u").as_deref(), Some("1"));
        assert_eq!(unbase64("aGVsbG8="), b"hello");
    }
}
