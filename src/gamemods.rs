//! Mods for every game: add files, zips or folders, turn them on and off, remove them, and
//! Steam Workshop / CurseForge IDs, each put where that game looks for them.

use crate::app::App;
use crate::games::{self, arr};
use crate::json::Json;
use crate::server::{hide_window, Server};
use crate::util;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn table(g: &Json) -> Json {
    g.get("mods").cloned().unwrap_or_else(Json::obj)
}
struct Dir {
    label: String,
    rel: String,
    exts: Vec<String>,
    mode: String,
}
fn dirs(g: &Json) -> Vec<Dir> {
    arr(&table(g), "dirs")
        .iter()
        .filter_map(|d| d.as_arr())
        .map(|d| {
            let at = |i: usize| d.get(i).and_then(|x| x.as_str()).unwrap_or("").to_string();
            Dir { label: at(0), rel: at(1), exts: at(2).split_whitespace().map(|x| x.to_lowercase()).collect(), mode: at(3) }
        })
        .collect()
}
fn dir_path(s: &Server, g: &Json, d: &Dir) -> PathBuf {
    d.rel.split('/').filter(|x| !x.is_empty()).fold(games::base_dir(s, g), |p, x| p.join(x))
}
fn off_path(s: &Server, i: usize) -> PathBuf {
    s.root.join("disabled-mods").join(i.to_string())
}
fn matches(d: &Dir, name: &str, is_dir: bool) -> bool {
    let l = name.to_lowercase();
    if name.starts_with('.') || l == "enabled.json" || l.ends_with(".txt") || l.ends_with(".md") {
        return false;
    }
    if is_dir {
        return d.mode == "zip" && !(d.rel.is_empty() && !name.starts_with('@'));
    }
    d.exts.iter().any(|e| l.ends_with(e.as_str()))
}
fn list_dir(d: &Dir, p: &Path, on: bool, out: &mut Vec<Json>) {
    let Ok(rd) = std::fs::read_dir(p) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let is_dir = e.path().is_dir();
        if !matches(d, &n, is_dir) {
            continue;
        }
        let size = if is_dir { util::dir_size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
        out.push(Json::obj().with("name", n).with("folder", is_dir).with("on", on).with("size", size).with("size_text", util::human_size(size)).with("time", util::mtime_secs(&e.path())));
    }
}

pub fn info(s: &Server) -> Json {
    let Some(g) = games::of(s) else { return Json::obj() };
    let t = table(&g);
    let mut ds = vec![];
    for (i, d) in dirs(&g).iter().enumerate() {
        let p = dir_path(s, &g, d);
        let mut files = vec![];
        list_dir(d, &p, true, &mut files);
        list_dir(d, &off_path(s, i), false, &mut files);
        files.sort_by_key(|f| f.str_or("name", "").to_lowercase());
        ds.push(
            Json::obj()
                .with("label", d.label.as_str())
                .with("path", p.to_string_lossy().into_owned())
                .with("exts", d.exts.join(" "))
                .with("mode", d.mode.as_str())
                .with("files", Json::Arr(files)),
        );
    }
    let all = games::settings_json(s);
    let opts: Vec<Json> = arr(&g, "modopts").iter().filter_map(|k| k.as_str()).filter_map(|k| all.as_arr()?.iter().find(|f| f.str_or("k", "") == k).cloned()).collect();
    let ws = t.get("ws").cloned().filter(|w| matches!(w, Json::Obj(_)));
    Json::obj()
        .with("supported", !ds.is_empty() || ws.is_some() || !opts.is_empty() || !t.str_or("note", "").is_empty())
        .with("note", t.str_or("note", ""))
        .with("dirs", Json::Arr(ds))
        .with("opts", Json::Arr(opts))
        .with("ws", ws.unwrap_or(Json::Null))
        .with("items", s.p().get("ws").cloned().unwrap_or(Json::Arr(vec![])))
}

fn bad_name(n: &str) -> bool {
    n.is_empty() || n.contains(['/', '\\', ':']) || n.contains("..")
}

/// Where one of the mod folders is on disk.
pub fn folder(s: &Server, dir: usize) -> Option<PathBuf> {
    let g = games::of(s)?;
    dirs(&g).get(dir).map(|d| dir_path(s, &g, d))
}

pub fn toggle(s: &Server, dir: usize, name: &str, on: bool) -> Result<(), String> {
    if bad_name(name) {
        return Err("bad name".into());
    }
    let g = games::of(s).ok_or("unknown game")?;
    let ds = dirs(&g);
    let d = ds.get(dir).ok_or("no such folder")?;
    let (a, b) = (dir_path(s, &g, d), off_path(s, dir));
    let (from, to) = if on { (b.join(name), a.join(name)) } else { (a.join(name), b.join(name)) };
    if !from.exists() {
        return Err("That mod isn't there anymore. Refresh the list.".into());
    }
    if to.exists() {
        return Err(format!("There's already a \"{}\" in the other folder.", name));
    }
    move_path(&from, &to).map_err(|e| format!("Couldn't move {} ({}). Stop the server and try again.", name, e))?;
    after_change(s, &g);
    Ok(())
}

pub fn remove(s: &Server, dir: usize, name: &str) -> Result<(), String> {
    if bad_name(name) {
        return Err("bad name".into());
    }
    let g = games::of(s).ok_or("unknown game")?;
    let ds = dirs(&g);
    let d = ds.get(dir).ok_or("no such folder")?;
    let p = [dir_path(s, &g, d).join(name), off_path(s, dir).join(name)].into_iter().find(|p| p.exists()).ok_or("That mod isn't there anymore.")?;
    if crate::appops::recycle(&p).is_err() {
        let to = s.root.join("removed-mods").join(format!("{} {}", util::now_secs(), name));
        move_path(&p, &to).map_err(|e| format!("Couldn't remove it ({}). Stop the server and try again.", e))?;
    }
    after_change(s, &g);
    Ok(())
}

/// Rename, or copy + delete across drives.
fn move_path(a: &Path, b: &Path) -> Result<(), String> {
    if let Some(p) = b.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    if std::fs::rename(a, b).is_ok() {
        return Ok(());
    }
    if a.is_dir() {
        util::copy_dir(a, b)?;
        std::fs::remove_dir_all(a).map_err(|e| e.to_string())
    } else {
        std::fs::copy(a, b).map_err(|e| e.to_string())?;
        std::fs::remove_file(a).map_err(|e| e.to_string())
    }
}
fn merge_into(src: &Path, dst: &Path) -> Result<usize, String> {
    let mut v = vec![];
    util::walk_files(src, &mut v);
    for f in &v {
        let to = dst.join(f.strip_prefix(src).unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::copy(f, &to).map_err(|e| format!("{}: {}", to.display(), e))?;
    }
    Ok(v.len())
}
fn is_archive(l: &str) -> bool {
    [".zip", ".7z", ".rar", ".tar.gz", ".tgz", ".mcpack", ".mcaddon"].iter().any(|e| l.ends_with(e))
}

/// Add a mod from a file, an archive or a folder. Returns what was added.
pub fn add(s: &Server, dir: usize, src: &Path) -> Result<String, String> {
    let g = games::of(s).ok_or("unknown game")?;
    let ds = dirs(&g);
    let d = ds.get(dir).ok_or("This game has no mods folder.")?;
    let dest = dir_path(s, &g, d);
    let name = src.file_name().ok_or("bad file")?.to_string_lossy().into_owned();
    let low = name.to_lowercase();
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let r = if src.is_dir() {
        add_tree(d, src, &name, &dest)?
    } else if is_archive(&low) && !(d.mode == "file" && d.exts.iter().any(|e| low.ends_with(e.as_str()))) {
        let tmp = std::env::temp_dir().join(format!("smithy-mod-{}", util::token().get(..12).unwrap_or("x")));
        let r = games::unpack(src, &tmp).and_then(|_| {
            let stem = name.rsplit_once('.').map(|x| x.0).unwrap_or(&name).trim_end_matches(".tar");
            add_tree(d, &tmp, stem, &dest)
        });
        let _ = std::fs::remove_dir_all(&tmp);
        r?
    } else if d.exts.is_empty() || d.exts.iter().any(|e| low.ends_with(e.as_str())) {
        std::fs::copy(src, dest.join(&name)).map_err(|e| format!("Couldn't copy {}: {}", name, e))?;
        name.clone()
    } else {
        return Err(format!("{} isn't a file type this folder takes ({}).", name, if d.exts.is_empty() { "zip or folder".into() } else { format!("{} or zip", d.exts.join(" ")) }));
    };
    after_change(s, &g);
    Ok(r)
}

fn add_tree(d: &Dir, src: &Path, name: &str, dest: &Path) -> Result<String, String> {
    let mut files = vec![];
    util::walk_files(src, &mut files);
    if files.is_empty() {
        return Err(format!("{} is empty.", name));
    }
    let rels: Vec<String> = files.iter().map(|f| f.strip_prefix(src).unwrap().to_string_lossy().replace('\\', "/")).collect();
    // The archive may already contain the game's folder layout (BepInEx/plugins/..., Mods/...).
    let parts: Vec<&str> = d.rel.split('/').filter(|x| !x.is_empty()).collect();
    for i in 0..parts.len() {
        let tail = format!("{}/", parts[i..].join("/")).to_lowercase();
        // look at the top, or one folder down
        let hit = rels.iter().find_map(|r| {
            let l = r.to_lowercase();
            if l.starts_with(&tail) {
                return Some(String::new());
            }
            let (top, rest) = l.split_once('/')?;
            if rest.starts_with(&tail) { Some(r[..top.len() + 1].to_string()) } else { None }
        });
        if let Some(pre) = hit {
            // unpack that whole layout over the matching parent of the mods folder
            let mut root = dest.to_path_buf();
            for _ in i..parts.len() {
                root.pop();
            }
            merge_into(&src.join(pre.trim_end_matches('/')), &root)?;
            return Ok(name.to_string());
        }
    }
    let tops: std::collections::BTreeSet<&str> = rels.iter().map(|r| r.split('/').next().unwrap_or("")).collect();
    match d.mode.as_str() {
        "file" => {
            let mut n = 0;
            for f in &files {
                let fname = f.file_name().unwrap().to_string_lossy().into_owned();
                if d.exts.iter().any(|e| fname.to_lowercase().ends_with(e.as_str())) {
                    std::fs::copy(f, dest.join(&fname)).map_err(|e| e.to_string())?;
                    n += 1;
                }
            }
            if n == 0 { Err(format!("{} has no {} files in it.", name, d.exts.join(" "))) } else { Ok(format!("{} ({} files)", name, n)) }
        }
        "merge" => {
            let base = if tops.len() == 1 && rels.iter().all(|r| r.contains('/')) { src.join(tops.iter().next().unwrap()) } else { src.to_path_buf() };
            merge_into(&base, dest)?;
            Ok(name.to_string())
        }
        _ => {
            // one or more folders inside: each is a mod. Loose files: the archive itself is the mod.
            let loose = rels.iter().any(|r| !r.contains('/') && !["readme", "license", "changelog"].iter().any(|x| r.to_lowercase().starts_with(x)));
            if loose || src.file_name().map(|n| n.to_string_lossy() == name).unwrap_or(false) {
                let to = dest.join(util::safe_name(name));
                if to.exists() {
                    std::fs::remove_dir_all(&to).map_err(|e| format!("Couldn't replace the old {} ({}). Stop the server first.", name, e))?;
                }
                merge_into(src, &to)?;
                return Ok(name.to_string());
            }
            for t in tops.iter().filter(|t| src.join(t).is_dir()) {
                let to = dest.join(t);
                if to.exists() {
                    std::fs::remove_dir_all(&to).map_err(|e| format!("Couldn't replace the old {} ({}). Stop the server first.", t, e))?;
                }
                merge_into(&src.join(t), &to)?;
            }
            Ok(tops.iter().filter(|t| src.join(t).is_dir()).cloned().collect::<Vec<_>>().join(", "))
        }
    }
}

/// Lists some games need next to the mod files.
fn after_change(s: &Server, g: &Json) {
    if g.str_or("id", "") == "tmodloader14" {
        let p = games::base_dir(s, g).join("ModLoader").join("Mods");
        if let Ok(rd) = std::fs::read_dir(&p) {
            let v: Vec<Json> = rd.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".tmod").map(|x| Json::from(x))).collect();
            let _ = util::write_atomic(&p.join("enabled.json"), Json::Arr(v).pretty().as_bytes());
        }
    }
}

// ---------------------------------------------------------------- Workshop
/// Pull numeric IDs out of links or a pasted list.
pub fn parse_ids(t: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in t.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let id = match w.find("id=") {
            Some(i) => w[i + 3..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>(),
            None if w.chars().all(|c| c.is_ascii_digit()) => w.to_string(),
            None => String::new(),
        };
        if id.len() >= 4 && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn steam_api(method: &str, count_key: &str, ids: &[String]) -> Option<Json> {
    let out = std::env::temp_dir().join(format!("smithy-ws-{}.json", util::now_ms()));
    let mut c = Command::new("curl");
    c.args(["-fsS", "--max-time", "20", "-o"]).arg(&out).arg("-d").arg(format!("{}={}", count_key, ids.len()));
    for (i, id) in ids.iter().enumerate() {
        c.arg("-d").arg(format!("publishedfileids[{}]={}", i, id));
    }
    c.arg(format!("https://api.steampowered.com/ISteamRemoteStorage/{}/v1/", method));
    hide_window(&mut c);
    c.output().ok()?;
    let t = util::read_string(&out);
    let _ = std::fs::remove_file(&out);
    Json::parse(&t?).ok()?.get("response").cloned()
}

/// Names, sizes and which game each Workshop item is for. Collections become their items.
fn lookup(ids: &[String], app: i64, keep_collections: bool) -> Vec<Json> {
    let mut ids = ids.to_vec();
    if !keep_collections {
        if let Some(r) = steam_api("GetCollectionDetails", "collectioncount", &ids) {
            let mut all: Vec<String> = vec![];
            for c in arr(&r, "collectiondetails") {
                let kids: Vec<String> = arr(c, "children").iter().filter(|k| k.i64_or("filetype", 0) == 0).map(|k| k.str_or("publishedfileid", "")).collect();
                if kids.is_empty() { all.push(c.str_or("publishedfileid", "")) } else { all.extend(kids) }
            }
            if !all.is_empty() {
                ids = all;
            }
        }
    }
    let det = steam_api("GetPublishedFileDetails", "itemcount", &ids);
    let mut seen = std::collections::BTreeSet::new();
    ids.iter()
        .filter(|i| !i.is_empty() && seen.insert(i.to_string()))
        .map(|id| {
            let mut j = Json::obj().with("id", id.as_str()).with("name", format!("Workshop item {}", id)).with("on", true);
            if let Some(d) = det.as_ref().and_then(|d| arr(d, "publishedfiledetails").iter().find(|x| x.str_or("publishedfileid", "") == *id)) {
                if d.i64_or("result", 0) == 1 {
                    j.set("name", d.str_or("title", ""));
                    j.set("size_text", util::human_size(d.get("file_size").and_then(|x| x.as_f64()).unwrap_or(0.0) as u64));
                    j.set("updated", d.i64_or("time_updated", 0));
                    let a = d.i64_or("consumer_app_id", 0);
                    if a != 0 && a != app {
                        j.set("warn", "This item is for a different game.");
                    }
                } else {
                    j.set("warn", "Steam can't find this item (private or removed).");
                }
            }
            j
        })
        .collect()
}

/// Steam has no open search, so read the Workshop's own search page and look the results up.
pub fn ws_search(app: i64, q: &str, page: i64) -> Result<Vec<Json>, String> {
    let sort = if q.is_empty() { "totaluniquesubscribers" } else { "textsearch" };
    let out = std::env::temp_dir().join(format!("smithy-wss-{}.html", util::now_ms()));
    crate::jars::http_get(&format!("https://steamcommunity.com/workshop/browse/?appid={}&searchtext={}&browsesort={}&section=readytouseitems&p={}&numperpage=30", app, crate::newsrv::urlenc(q), sort, page), &out).map_err(|_| "Steam's Workshop didn't answer. Try again in a minute, or paste a link.")?;
    let t = util::read_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    let mut ids: Vec<String> = vec![];
    for p in t.split("filedetails/?id=").skip(1) {
        let id: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
        if id.len() > 4 && !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let d = steam_api("GetPublishedFileDetails", "itemcount", &ids).ok_or("Steam didn't answer.")?;
    Ok(ids
        .iter()
        .filter_map(|id| arr(&d, "publishedfiledetails").iter().find(|x| x.str_or("publishedfileid", "") == *id))
        .filter(|x| x.i64_or("result", 0) == 1 && x.i64_or("consumer_app_id", app) == app)
        .map(|x| {
            let id = x.str_or("publishedfileid", "");
            // Descriptions use [b]forum codes[/b]
            let mut o = String::new();
            let mut code = false;
            for c in x.str_or("description", "").chars().take(900) {
                match c {
                    '[' => code = true,
                    ']' if code => code = false,
                    _ if code => {}
                    c => o.push(if c.is_whitespace() { ' ' } else { c }),
                }
            }
            Json::obj()
                .with("title", x.str_or("title", ""))
                .with("by", "")
                .with("desc", o.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(260).collect::<String>())
                .with("downloads", x.i64_or("lifetime_subscriptions", x.i64_or("subscriptions", 0)))
                .with("icon", x.str_or("preview_url", ""))
                .with("url", format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", id))
                .with("id", id)
        })
        .collect())
}

pub fn ws_add(s: &Server, text: &str) -> Result<String, String> {
    let g = games::of(s).ok_or("unknown game")?;
    let ws = table(&g).get("ws").cloned().ok_or("This game doesn't use the Steam Workshop on servers.")?;
    let ids = parse_ids(text);
    if ids.is_empty() {
        return Err(if ws.str_or("site", "") == "curseforge" { "Paste the project ID from the mod's CurseForge page (a number under \"About Project\").".into() } else { "Paste a Workshop link or ID.".into() });
    }
    let one = ws.str_or("kind", "") == "one";
    let new = if ws.str_or("site", "") == "curseforge" {
        ids.iter().map(|i| Json::obj().with("id", i.as_str()).with("name", format!("CurseForge project {}", i)).with("on", true)).collect()
    } else {
        lookup(&ids, ws.i64_or("app", 0), one)
    };
    let mut list = if one { vec![] } else { s.p().get("ws").and_then(|w| w.as_arr()).cloned().unwrap_or_default() };
    let mut n = 0;
    for j in new {
        if !list.iter().any(|x| x.str_or("id", "") == j.str_or("id", "")) {
            list.push(j);
            n += 1;
        }
    }
    save_list(s, &g, list);
    Ok(match n {
        0 => "Already in the list.".into(),
        _ if ws.str_or("kind", "") == "folder" || ws.str_or("kind", "") == "conan" => format!("Added {}. Press Update to download.", n),
        _ => format!("Added {}. The server downloads it when it starts.", n),
    })
}

/// op: remove | on | off | up | down
pub fn ws_edit(s: &Server, id: &str, op: &str) -> Result<(), String> {
    let g = games::of(s).ok_or("unknown game")?;
    let mut l = s.p().get("ws").and_then(|w| w.as_arr()).cloned().unwrap_or_default();
    let i = l.iter().position(|x| x.str_or("id", "") == id).ok_or("not in the list")?;
    match op {
        "remove" => {
            l.remove(i);
        }
        "up" if i > 0 => l.swap(i, i - 1),
        "down" if i + 1 < l.len() => l.swap(i, i + 1),
        "on" => l[i].set("on", true),
        "off" => l[i].set("on", false),
        _ => {}
    }
    save_list(s, &g, l);
    Ok(())
}

fn active(s: &Server) -> Vec<Json> {
    s.p().get("ws").and_then(|w| w.as_arr()).cloned().unwrap_or_default().into_iter().filter(|x| x.bool_or("on", true)).collect()
}
fn save_list(s: &Server, g: &Json, l: Vec<Json>) {
    s.profile.lock().unwrap().set("ws", Json::Arr(l));
    write_lists(s, g);
    s.save_profile();
}
fn set_gs(s: &Server, k: &str, v: &str) {
    let mut p = s.profile.lock().unwrap();
    if p.get("gs").is_none() {
        p.set("gs", Json::obj());
    }
    p.get_mut("gs").unwrap().set(k, v);
}

/// Put the Workshop list where this game reads it.
fn write_lists(s: &Server, g: &Json) {
    let t = table(g);
    let Some(ws) = t.get("ws").filter(|w| matches!(w, Json::Obj(_))) else { return };
    if s.p().get("ws").is_none() {
        return; // never used: leave hand-made lists alone
    }
    let on = active(s);
    let ids: Vec<String> = on.iter().map(|x| x.str_or("id", "")).collect();
    let sep = ws.str_or("sep", ",");
    let base = games::base_dir(s, g);
    match ws.str_or("kind", "").as_str() {
        "ids" => {
            set_gs(s, &ws.str_or("set", ""), &ids.join(&sep));
            for k in arr(ws, "on").iter().filter_map(|x| x.as_str()) {
                let f = games::field(g, k);
                let pick = |w: &str| f.and_then(|f| arr(f, "e").iter().filter_map(|e| e.as_arr()).find(|e| e[0].as_str() == Some(w)).and_then(|e| e[1].as_str().map(|x| x.to_string())));
                set_gs(s, k, &pick(if ids.is_empty() { "False" } else { "True" }).unwrap_or_default());
            }
            if let (Some(Json::Obj(v)), false) = (ws.get("force"), ids.is_empty()) {
                for (k, x) in v {
                    set_gs(s, k, x.as_str().unwrap_or(""));
                }
            }
        }
        "one" => set_gs(s, &ws.str_or("set", ""), ids.first().map(|x| x.as_str()).unwrap_or("")),
        "zomboid" => {
            set_gs(s, &ws.str_or("set", ""), &ids.join(";"));
            let mods: Vec<String> = on.iter().flat_map(|x| arr(x, "mods").iter().filter_map(|m| m.as_str().map(|x| x.to_string())).collect::<Vec<_>>()).collect();
            if !mods.is_empty() || ids.is_empty() {
                set_gs(s, &ws.str_or("set2", ""), &mods.join(";"));
            }
        }
        "folder" => {
            let k = ws.str_or("set", "");
            if !k.is_empty() {
                let pre = ws.str_or("name", "");
                set_gs(s, &k, &ids.iter().map(|i| format!("{}{}", pre, i)).collect::<Vec<_>>().join(&sep));
            }
        }
        "conan" => {
            let d = base.join("ConanSandbox").join("Mods");
            let mut paks = vec![];
            for i in &ids {
                let mut v = vec![];
                util::walk_files(&item_dir(s, ws.i64_or("app", 0), i), &mut v);
                paks.extend(v.iter().filter(|f| f.extension().map(|e| e == "pak").unwrap_or(false)).map(|f| f.file_name().unwrap().to_string_lossy().into_owned()));
            }
            // plus paks the user dropped in
            if let Ok(rd) = std::fs::read_dir(&d) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.ends_with(".pak") && !paks.contains(&n) {
                        paks.push(n);
                    }
                }
            }
            let _ = util::write_atomic(&d.join("modlist.txt"), paks.iter().map(|p| format!("*{}\r\n", p)).collect::<String>().as_bytes());
        }
        "dst" => {
            let setup: String = "-- Written by Server Smithy from the Mods tab\n".to_string() + &ids.iter().map(|i| format!("ServerModSetup(\"{}\")\n", i)).collect::<String>();
            let _ = util::write_atomic(&base.join("mods").join("dedicated_server_mods_setup.lua"), setup.as_bytes());
            let over: String = "return {\n".to_string() + &ids.iter().map(|i| format!("  [\"workshop-{}\"] = {{ enabled = true }},\n", i)).collect::<String>() + "}\n";
            // every shard folder (has a server.ini)
            let mut v = vec![];
            util::walk_files(&games::root_dir(s, g), &mut v);
            for f in v.iter().filter(|f| f.file_name().map(|n| n == "server.ini").unwrap_or(false)) {
                let p = f.with_file_name("modoverrides.lua");
                let old = util::read_string(&p).unwrap_or_default();
                // keep hand-made options: only replace a file we wrote, or an empty one
                if old.trim().is_empty() || !old.contains("configuration_options") {
                    let _ = util::write_atomic(&p, over.as_bytes());
                }
            }
        }
        "kf2" => {
            let p = base.join("KFGame").join("Config").join("PCServer-KFEngine.ini");
            let Some(t) = util::read_string(&p) else { return };
            let head = "[OnlineSubsystemSteamworks.KFWorkshopSteamworks]";
            let dl = "DownloadManagers=OnlineSubsystemSteamworks.SteamWorkshopDownload";
            let mut out: Vec<String> = t.lines().filter(|l| !l.starts_with("ServerSubscribedWorkshopItems=") && l.trim() != head).map(|l| l.to_string()).collect();
            if !ids.is_empty() && !out.iter().any(|l| l.trim() == dl) {
                if let Some(i) = out.iter().position(|l| l.trim() == "[IpDrv.TcpNetDriver]") {
                    out.insert(i + 1, dl.into());
                }
            }
            if !ids.is_empty() {
                out.push(head.into());
                out.extend(ids.iter().map(|i| format!("ServerSubscribedWorkshopItems={}", i)));
            }
            let _ = util::write_atomic(&p, (out.join("\r\n") + "\r\n").as_bytes());
        }
        _ => {}
    }
}
pub fn before_start(s: &Server) {
    if let Some(g) = games::of(s) {
        write_lists(s, &g);
    }
}

fn item_dir(s: &Server, app: i64, id: &str) -> PathBuf {
    s.dir().join("workshop").join("steamapps").join("workshop").join("content").join(app.to_string()).join(id)
}

/// Download Workshop items the server can't fetch by itself and put them in place.
pub fn sync_workshop(app: &Arc<App>, s: &Arc<Server>) -> Result<(), String> {
    let Some(g) = games::of(s) else { return Ok(()) };
    let t = table(&g);
    let Some(ws) = t.get("ws").filter(|w| matches!(w, Json::Obj(_))) else { return Ok(()) };
    let kind = ws.str_or("kind", "");
    if !["folder", "conan", "zomboid"].contains(&kind.as_str()) {
        write_lists(s, &g);
        return Ok(());
    }
    let items = active(s);
    let wapp = ws.i64_or("app", 0);
    if !items.is_empty() {
        s.note(&format!("Downloading {} Workshop item{}…", items.len(), if items.len() == 1 { "" } else { "s" }));
        games::steam_workshop(app, s, wapp, &items.iter().map(|i| i.str_or("id", "")).collect::<Vec<_>>(), ws.i64_or("login", 0) != 0)?;
    }
    let base = games::base_dir(s, &g);
    let mut list = s.p().get("ws").and_then(|w| w.as_arr()).cloned().unwrap_or_default();
    for it in list.iter_mut() {
        let id = it.str_or("id", "");
        let src = item_dir(s, wapp, &id);
        let have = src.is_dir();
        it.set("have", have);
        if !have {
            continue;
        }
        match kind.as_str() {
            "folder" => {
                let to = ws.str_or("to", "").split('/').filter(|x| !x.is_empty()).fold(base.clone(), |p, x| p.join(x)).join(format!("{}{}", ws.str_or("name", ""), id));
                if it.bool_or("on", true) {
                    merge_into(&src, &to)?;
                    let keys = ws.str_or("keys", "");
                    if !keys.is_empty() {
                        let mut v = vec![];
                        util::walk_files(&src, &mut v);
                        let _ = std::fs::create_dir_all(base.join(&keys));
                        for f in v.iter().filter(|f| f.extension().map(|e| e.eq_ignore_ascii_case("bikey")).unwrap_or(false)) {
                            let _ = std::fs::copy(f, base.join(&keys).join(f.file_name().unwrap()));
                        }
                    }
                } else if to.is_dir() {
                    let _ = std::fs::remove_dir_all(&to);
                }
            }
            "conan" if it.bool_or("on", true) => {
                merge_into(&src, &base.join("ConanSandbox").join("Mods"))?;
            }
            "zomboid" => {
                let mut v = vec![];
                util::walk_files(&src, &mut v);
                let mut ids: Vec<Json> = vec![];
                for f in v.iter().filter(|f| f.file_name().map(|n| n == "mod.info").unwrap_or(false)) {
                    if let Some(i) = util::read_string(f).unwrap_or_default().lines().find_map(|l| l.trim().strip_prefix("id=").map(|x| x.trim().to_string())) {
                        if !ids.iter().any(|x| x.as_str() == Some(&i)) {
                            ids.push(Json::from(i));
                        }
                    }
                }
                it.set("mods", Json::Arr(ids));
            }
            _ => {}
        }
    }
    save_list(s, &g, list);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn server(id: &str) -> (Arc<App>, Arc<Server>) {
        let app = App::load(std::env::temp_dir().join(format!("smithy-m-{}-{}", id, util::token().get(..8).unwrap())));
        let s = games::create(&app, &Json::obj().with("game", id).with("name", "Mods")).unwrap();
        (app, s)
    }
    fn zip(p: &Path, files: &[&str]) {
        let mut z = crate::zip::ZipWriter::create(p).unwrap();
        for f in files {
            z.add_bytes(f, b"data", 0).unwrap();
        }
        z.finish().unwrap();
    }
    fn names(s: &Server, d: usize) -> Vec<(String, bool)> {
        info(s).get("dirs").unwrap().as_arr().unwrap()[d].get("files").unwrap().as_arr().unwrap().iter().map(|f| (f.str_or("name", ""), f.bool_or("on", false))).collect()
    }
    #[test]
    fn add_toggle_remove() {
        let (app, s) = server("valheim");
        let t = app.home.join("in");
        std::fs::create_dir_all(&t).unwrap();
        // A Thunderstore zip: loose files -> its own folder
        zip(&t.join("Cool-1.0.zip"), &["manifest.json", "Cool.dll"]);
        add(&s, 0, &t.join("Cool-1.0.zip")).unwrap();
        // A zip with the whole layout inside
        zip(&t.join("Layout.zip"), &["BepInEx/plugins/Lay.dll", "BepInEx/config/lay.cfg"]);
        add(&s, 0, &t.join("Layout.zip")).unwrap();
        // A plain file
        std::fs::write(t.join("One.dll"), "x").unwrap();
        add(&s, 0, &t.join("One.dll")).unwrap();
        assert_eq!(names(&s, 0), [("Cool-1.0".into(), true), ("Lay.dll".into(), true), ("One.dll".into(), true)]);
        assert!(games::base_dir(&s, &games::of(&s).unwrap()).join("BepInEx/config/lay.cfg").is_file());
        toggle(&s, 0, "Cool-1.0", false).unwrap();
        assert_eq!(names(&s, 0)[0], ("Cool-1.0".into(), false));
        toggle(&s, 0, "Cool-1.0", true).unwrap();
        remove(&s, 0, "One.dll").unwrap();
        assert_eq!(names(&s, 0).len(), 2);
        assert!(toggle(&s, 0, "../x", false).is_err());
        std::fs::write(t.join("bad.exe"), "x").unwrap();
        assert!(add(&s, 0, &t.join("bad.exe")).is_err());
        let _ = std::fs::remove_dir_all(&app.home);
    }
    #[test]
    fn folders_and_plain_zips() {
        let (app, s) = server("seven-days-to-die");
        let t = app.home.join("in");
        std::fs::create_dir_all(&t).unwrap();
        zip(&t.join("Pack.zip"), &["Mods/A/ModInfo.xml", "Mods/B/ModInfo.xml"]);
        zip(&t.join("C-v2.zip"), &["C/ModInfo.xml", "C/x.dll"]);
        add(&s, 0, &t.join("Pack.zip")).unwrap();
        add(&s, 0, &t.join("C-v2.zip")).unwrap();
        assert_eq!(names(&s, 0).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["A", "B", "C"]);
        let (app2, f) = server("factorio");
        zip(&t.join("mod_1.0.zip"), &["mod_1.0/info.json"]);
        add(&f, 0, &t.join("mod_1.0.zip")).unwrap();
        assert_eq!(names(&f, 0), [("mod_1.0.zip".into(), true)]); // kept zipped
        for a in [app, app2] {
            let _ = std::fs::remove_dir_all(&a.home);
        }
    }
    #[test]
    fn workshop_lists() {
        assert_eq!(parse_ids("https://steamcommunity.com/sharedfiles/filedetails/?id=2169435993&searchtext= 1234567, x"), ["2169435993", "1234567"]);
        let (app, s) = server("ark-se");
        let g = games::of(&s).unwrap();
        let it = |i: &str| Json::obj().with("id", i).with("on", true);
        save_list(&s, &g, vec![it("731604991"), it("1404697612")]);
        let a = games::expand(&s, &g, &g.str_or("args", ""));
        assert!(a.contains("GameModIds=731604991,1404697612") && a.contains("-automanagedmods"), "{a}");
        ws_edit(&s, "731604991", "off").unwrap();
        assert!(games::expand(&s, &g, &g.str_or("args", "")).contains("GameModIds=1404697612"));
        let (app2, z) = server("project-zomboid");
        let g = games::of(&z).unwrap();
        save_list(&z, &g, vec![it("2392709985").with("mods", Json::Arr(vec![Json::from("tsarslib")]))]);
        games::apply_configs(&z);
        let t = util::read_string(&games::cfg_path(&z, &g, &arr(&g, "cfg")[0])).unwrap();
        assert!(t.contains("WorkshopItems=2392709985") && t.contains("Mods=tsarslib"), "{t}");
        for a in [app, app2] {
            let _ = std::fs::remove_dir_all(&a.home);
        }
    }
}
