//! Finding, installing and updating mods without leaving the app, from the sites each
//! game's mods live on. Also keeps the "before you changed mods" safety copy.

use crate::app::App;
use crate::games::{self, arr};
use crate::json::Json;
use crate::newsrv::{get_json, urlenc};
use crate::server::{hide_window, Server, Status};
use crate::util;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

/// Which site, and that site's name for the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: String,
    pub key: String,
}

pub fn source(s: &Server) -> Option<Source> {
    let mk = |k: &str, v: &str| Some(Source { kind: k.into(), key: v.into() });
    if s.is_mc() {
        return match mc_loader(s).as_str() {
            "" | "vanilla" => None,
            "plugins" => mk("modrinth", "plugin"),
            _ => mk("modrinth", "mod"),
        };
    }
    let g = games::of(s)?;
    if let Some(h) = g.get("hub") {
        return mk(&h.str_or("site", ""), &h.str_or("key", ""));
    }
    let ws = g.get("mods")?.get("ws").filter(|w| matches!(w, Json::Obj(_)))?;
    if ws.str_or("site", "") == "steam" { mk("workshop", &ws.i64_or("app", 0).to_string()) } else { None }
}
pub fn site_name(k: &str) -> &'static str {
    match k {
        "modrinth" => "Modrinth",
        "thunderstore" => "Thunderstore",
        "umod" => "uMod",
        "ficsit" => "ficsit.app",
        "vintage" => "the Vintage Story mod database",
        "luanti" => "ContentDB",
        "workshop" => "the Steam Workshop",
        _ => "",
    }
}

fn mc_loader(s: &Server) -> String {
    let l = s.p().str_or("loader", "");
    if l.is_empty() { crate::jars::detect_server(&s.dir()).str_or("loader", "") } else { l }
}
/// Loader names Modrinth uses.
fn mr_loaders(l: &str) -> Vec<&str> {
    match l {
        "plugins" => vec!["paper", "spigot", "bukkit", "purpur"],
        "quilt" => vec!["quilt", "fabric"],
        x => vec![x],
    }
}

fn hit(id: &str, title: &str, by: &str, desc: &str, downloads: i64, icon: &str, url: &str) -> Json {
    Json::obj().with("id", id).with("title", title).with("by", by).with("desc", plain(desc)).with("downloads", downloads).with("icon", icon).with("url", url)
}
/// Site texts can hold HTML or line breaks.
fn plain(t: &str) -> String {
    let mut o = String::new();
    let mut tag = false;
    for c in t.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if tag => {}
            c if c.is_whitespace() => {
                if !o.ends_with(' ') {
                    o.push(' ');
                }
            }
            c => o.push(c),
        }
    }
    o.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").trim().chars().take(300).collect()
}

pub fn search(s: &Server, q: &str, page: i64) -> Result<Json, String> {
    let src = source(s).ok_or("There's no mod site to search for this game.")?;
    let page = page.max(1);
    let list: Vec<Json> = match src.kind.as_str() {
        "modrinth" => {
            let mc = s.mc_version();
            let l = mc_loader(s);
            let mut f = vec![format!("[\"project_type:{}\"]", src.key), format!("[{}]", mr_loaders(&l).iter().map(|x| format!("\"categories:{}\"", x)).collect::<Vec<_>>().join(","))];
            if src.key == "mod" {
                f.push("[\"server_side:required\",\"server_side:optional\"]".into());
            }
            if !mc.is_empty() {
                f.push(format!("[\"versions:{}\"]", mc));
            }
            let j = get_json(&format!("https://api.modrinth.com/v2/search?limit=20&offset={}&index={}&query={}&facets={}", (page - 1) * 20, if q.is_empty() { "downloads" } else { "relevance" }, urlenc(q), urlenc(&format!("[{}]", f.join(",")))), &[])?;
            arr(&j, "hits").iter().map(|h| hit(&h.str_or("project_id", ""), &h.str_or("title", ""), &h.str_or("author", ""), &h.str_or("description", ""), h.i64_or("downloads", 0), &h.str_or("icon_url", ""), &format!("https://modrinth.com/{}/{}", src.key, h.str_or("slug", "")))).collect()
        }
        "thunderstore" => {
            let j = get_json(&format!("https://thunderstore.io/api/cyberstorm/listing/{}/?page={}&ordering=most-downloaded&q={}", src.key, page, urlenc(q)), &[])?;
            arr(&j, "results")
                .iter()
                .filter(|h| !loader_pack(&h.str_or("name", "")) && !h.bool_or("is_deprecated", false))
                .map(|h| {
                    let (ns, n) = (h.str_or("namespace", ""), h.str_or("name", ""));
                    hit(&format!("{}/{}", ns, n), &n.replace('_', " "), &ns, &h.str_or("description", ""), h.i64_or("download_count", 0), &h.str_or("icon_url", ""), &format!("https://thunderstore.io/c/{}/p/{}/{}/", src.key, ns, n))
                })
                .collect()
        }
        "umod" => {
            let j = get_json(&format!("https://umod.org/plugins/search.json?query={}&page={}&sort=downloads&sortdir=desc&categories%5B%5D={}", urlenc(q), page, src.key), &[])?;
            arr(&j, "data").iter().map(|h| hit(&h.str_or("name", ""), &h.str_or("title", ""), &h.str_or("author", ""), &h.str_or("description", ""), h.i64_or("downloads", 0), &h.str_or("icon_url", ""), &h.str_or("url", ""))).collect()
        }
        "ficsit" => {
            let j = ficsit(&format!("{{ getMods(filter: {{ limit: 20, offset: {}, order_by: {}, order: desc{} }}) {{ mods {{ id name mod_reference short_description downloads logo }} }} }}", (page - 1) * 20, if q.is_empty() { "popularity" } else { "search" }, if q.is_empty() { String::new() } else { format!(", search: {}", Json::from(q).to_string()) }))?;
            j.get("getMods").map(|m| arr(m, "mods").iter().map(|h| hit(&h.str_or("mod_reference", ""), &h.str_or("name", ""), "", &h.str_or("short_description", ""), h.i64_or("downloads", 0), &h.str_or("logo", ""), &format!("https://ficsit.app/mod/{}", h.str_or("mod_reference", "")))).collect()).unwrap_or_default()
        }
        "vintage" => {
            let j = get_json(&format!("https://mods.vintagestory.at/api/mods?orderby=downloads&orderdirection=desc&text={}", urlenc(q)), &[])?;
            arr(&j, "mods")
                .iter()
                .filter(|h| h.str_or("side", "both") != "client")
                .skip((page as usize - 1) * 20)
                .take(20)
                .map(|h| hit(&h.i64_or("modid", 0).to_string(), &h.str_or("name", ""), &h.str_or("author", ""), &h.str_or("summary", ""), h.i64_or("downloads", 0), &h.str_or("logo", ""), &format!("https://mods.vintagestory.at/show/mod/{}", h.i64_or("assetid", 0))))
                .collect()
        }
        "luanti" => {
            let j = get_json(&format!("https://content.luanti.org/api/packages/?type=mod&type=game&sort={}&order=desc&q={}&limit=100", if q.is_empty() { "score" } else { "downloads" }, urlenc(q)), &[])?;
            j.as_arr()
                .map(|a| {
                    a.iter()
                        .skip((page as usize - 1) * 20)
                        .take(20)
                        .map(|h| {
                            let (u, n) = (h.str_or("author", ""), h.str_or("name", ""));
                            hit(&format!("{}/{}", u, n), &h.str_or("title", ""), &u, &h.str_or("short_description", ""), 0, &h.str_or("thumbnail", ""), &format!("https://content.luanti.org/packages/{}/{}/", u, n)).with("what", h.str_or("type", ""))
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        "workshop" => crate::gamemods::ws_search(src.key.parse().unwrap_or(0), q, page)?,
        _ => vec![],
    };
    let have: BTreeSet<String> = if src.kind == "workshop" { s.p().get("ws").and_then(|w| w.as_arr()).map(|a| a.iter().map(|x| x.str_or("id", "")).collect()).unwrap_or_default() } else { records(s).iter().map(|r| r.str_or("id", "")).collect() };
    Ok(Json::obj()
        .with("site", site_name(&src.kind))
        .with("more", list.len() >= 20 || src.kind == "thunderstore" && list.len() >= 15 || src.kind == "umod" && list.len() >= 10)
        .with("list", Json::Arr(list.into_iter().map(|j| { let h = have.contains(&j.str_or("id", "")); j.with("have", h) }).collect())))
}

fn ficsit(q: &str) -> Result<Json, String> {
    let body = Json::obj().with("query", q).to_string();
    let mut c = Command::new("curl");
    c.args(["-fsS", "--max-time", "30", "-A", crate::jars::UA, "-H", "Content-Type: application/json", "--data-binary", &body, "https://api.ficsit.app/v2/query"]);
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    let j = Json::parse(&String::from_utf8_lossy(&o.stdout)).map_err(|_| "Couldn't reach ficsit.app")?;
    j.get("data").filter(|d| matches!(d, Json::Obj(_))).cloned().ok_or_else(|| arr(&j, "errors").first().map(|e| e.str_or("message", "")).unwrap_or("ficsit.app gave no answer".into()))
}

/// Mod loaders themselves come from the server's own "Mod support" switch.
fn loader_pack(n: &str) -> bool {
    let l = n.to_lowercase();
    l.starts_with("bepinexpack") || l.starts_with("bepinex_") || l == "bepinex" || l == "northstar" || l.starts_with("r2modman") || l.starts_with("unreal_shimloader") || l == "gale"
}

struct Pick {
    title: String,
    version: String,
    url: String,
    file: String,
    needs: Vec<String>,
    dir: usize,
}

/// The newest version of a mod that fits this server.
fn newest(s: &Server, src: &Source, id: &str) -> Result<Pick, String> {
    match src.kind.as_str() {
        "modrinth" => {
            let q = |l: &[&str]| urlenc(&format!("[{}]", l.iter().map(|x| format!("\"{}\"", x)).collect::<Vec<_>>().join(",")));
            let l = mc_loader(s);
            let mc = s.mc_version();
            let mut u = format!("https://api.modrinth.com/v2/project/{}/version?loaders={}", urlenc(id), q(&mr_loaders(&l)));
            if !mc.is_empty() {
                u.push_str(&format!("&game_versions={}", q(&[&mc])));
            }
            let j = get_json(&u, &[])?;
            let a = j.as_arr().cloned().unwrap_or_default();
            let v = a.iter().find(|v| v.str_or("version_type", "") == "release").or(a.first()).ok_or(format!("There's no version of this for Minecraft {} with {}.", mc, l))?;
            let files = arr(v, "files");
            let f = files.iter().find(|f| f.bool_or("primary", false)).or(files.first()).ok_or("That version has no file.")?;
            let title = get_json(&format!("https://api.modrinth.com/v2/project/{}", urlenc(id)), &[]).map(|p| p.str_or("title", id)).unwrap_or(id.into());
            Ok(Pick {
                title,
                version: v.str_or("version_number", ""),
                url: f.str_or("url", ""),
                file: f.str_or("filename", ""),
                needs: arr(v, "dependencies").iter().filter(|d| d.str_or("dependency_type", "") == "required").map(|d| d.str_or("project_id", "")).filter(|x| !x.is_empty()).collect(),
                dir: 0,
            })
        }
        "thunderstore" => {
            let j = get_json(&format!("https://thunderstore.io/api/experimental/package/{}/", id), &[])?;
            let v = j.get("latest").ok_or("That mod has no download.")?;
            let (ns, n) = id.split_once('/').ok_or("bad mod id")?;
            Ok(Pick {
                title: n.replace('_', " "),
                version: v.str_or("version_number", ""),
                url: v.str_or("download_url", ""),
                file: format!("{}-{}.zip", ns, n),
                needs: arr(v, "dependencies").iter().filter_map(|d| d.as_str()).filter_map(ts_id).filter(|d| !loader_pack(d.split('/').nth(1).unwrap_or(""))).collect(),
                dir: 0,
            })
        }
        "umod" => {
            let j = get_json(&format!("https://umod.org/plugins/search.json?query={}&page=1&sort=title&sortdir=asc&categories%5B%5D={}", urlenc(id), src.key), &[])?;
            let h = arr(&j, "data").iter().find(|h| h.str_or("name", "") == id).ok_or("uMod doesn't list that plugin anymore.")?;
            let carbon = s.p().get("gs").map(|g| g.str_or("ModFramework", "")).unwrap_or_default().to_lowercase().contains("carbon");
            Ok(Pick { title: h.str_or("title", id), version: h.str_or("latest_release_version_formatted", ""), url: h.str_or("download_url", ""), file: format!("{}.cs", id), needs: vec![], dir: if carbon { 1 } else { 0 } })
        }
        "ficsit" => {
            let j = ficsit(&format!("{{ getModByReference(modReference: {}) {{ name versions(filter: {{ limit: 20, order_by: created_at, order: desc }}) {{ version stability dependencies {{ mod_id optional }} targets {{ targetName link }} }} }} }}", Json::from(id).to_string()))?;
            let m = j.get("getModByReference").ok_or("ficsit.app doesn't have that mod.")?;
            let (v, t) = arr(m, "versions").iter().find_map(|v| arr(v, "targets").iter().find(|t| t.str_or("targetName", "") == "WindowsServer").map(|t| (v.clone(), t.clone()))).ok_or("This mod has no download for Windows servers.")?;
            let l = t.str_or("link", "");
            Ok(Pick {
                title: m.str_or("name", id),
                version: v.str_or("version", ""),
                url: if l.starts_with('/') { format!("https://api.ficsit.app{}", l) } else { l },
                file: format!("{}.zip", id),
                needs: arr(&v, "dependencies").iter().filter(|d| !d.bool_or("optional", false)).map(|d| d.str_or("mod_id", "")).filter(|x| !x.is_empty() && x != "FactoryGame").collect(),
                dir: 0,
            })
        }
        "vintage" => {
            let j = get_json(&format!("https://mods.vintagestory.at/api/mod/{}", id), &[])?;
            let m = j.get("mod").ok_or("That mod isn't there anymore.")?;
            let l = arr(m, "releases");
            let r = l.iter().find(|r| !["-pre", "-rc", "-dev", "-beta"].iter().any(|x| r.str_or("modversion", "").contains(x))).or(l.first()).ok_or("That mod has no download.")?;
            let f = r.str_or("mainfile", "");
            Ok(Pick { title: m.str_or("name", id), version: r.str_or("modversion", ""), url: if f.starts_with("http") { f } else { format!("https://mods.vintagestory.at/{}", f.trim_start_matches('/')) }, file: r.str_or("filename", "mod.zip"), needs: vec![], dir: 0 })
        }
        "luanti" => {
            let j = get_json(&format!("https://content.luanti.org/api/packages/{}/", id), &[])?;
            Ok(Pick { title: j.str_or("title", id), version: j.i64_or("release", 0).to_string(), url: format!("https://content.luanti.org/packages/{}/download/", id), file: format!("{}.zip", j.str_or("name", "mod")), needs: vec![], dir: if j.str_or("type", "") == "game" { 1 } else { 0 } })
        }
        _ => Err("unknown site".into()),
    }
}

/// "Owner-Mod_Name-1.2.3" -> "Owner/Mod_Name"
fn ts_id(d: &str) -> Option<String> {
    let mut p: Vec<&str> = d.split('-').collect();
    if p.len() < 3 {
        return None;
    }
    p.pop();
    let name = p.pop()?;
    Some(format!("{}/{}", p.join("-"), name))
}

// ---------------------------------------------------------------- what we installed
fn rec_file(s: &Server) -> PathBuf {
    s.root.join("smithy-mods.json")
}
/// Mods installed from a site that are still there, on or off.
pub fn records(s: &Server) -> Vec<Json> {
    let all = util::read_string(&rec_file(s)).and_then(|t| Json::parse(&t).ok()).and_then(|j| j.as_arr().cloned()).unwrap_or_default();
    let have = present(s);
    all.into_iter()
        .filter(|r| {
            let d = r.i64_or("dir", 0) as usize;
            arr(r, "files").iter().filter_map(|f| f.as_str()).any(|f| have.contains(&(d, f.trim_end_matches(".disabled").to_string())))
        })
        .collect()
}
fn save_records(s: &Server, l: Vec<Json>) {
    let _ = util::write_atomic(&rec_file(s), Json::Arr(l).pretty().as_bytes());
}
fn mc_dir(s: &Server) -> &'static str {
    if mc_loader(s) == "plugins" { "plugins" } else { "mods" }
}
fn present(s: &Server) -> BTreeSet<(usize, String)> {
    if s.is_mc() {
        return crate::extras::mods(s, mc_dir(s)).map(|j| arr(&j, "mods").iter().map(|m| (0, m.str_or("file", "").trim_end_matches(".disabled").to_string())).collect()).unwrap_or_default();
    }
    let i = crate::gamemods::info(s);
    arr(&i, "dirs").iter().enumerate().flat_map(|(d, x)| arr(x, "files").iter().map(move |f| (d, f.str_or("name", ""))).collect::<Vec<_>>()).collect()
}

fn fetch(p: &Pick) -> Result<PathBuf, String> {
    if !p.url.starts_with("https://") {
        return Err(format!("{} has no download.", p.title));
    }
    let dir = std::env::temp_dir().join(format!("smithy-hub-{}", util::token().get(..12).unwrap_or("x")));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let f = dir.join(util::safe_name(&p.file));
    crate::jars::http_get(&p.url, &f)?;
    Ok(f)
}

/// Put one mod in. `old` is what the previous version left, replaced once the new one is here.
fn put(s: &Server, src: &Source, id: &str, p: &Pick, old: Option<&Json>) -> Result<(), String> {
    let f = fetch(p)?;
    let r = (|| {
        let before = present(s);
        let was_on = old.map(|o| arr(o, "files").iter().filter_map(|x| x.as_str()).any(|x| is_on(s, p.dir, x))).unwrap_or(true);
        if let Some(o) = old {
            for x in arr(o, "files").iter().filter_map(|x| x.as_str()) {
                // Settings live elsewhere; the old mod files go to the Recycle Bin
                if s.is_mc() {
                    let on = is_on(s, 0, x);
                    let _ = crate::extras::remove_mod(s, mc_dir(s), &if on { x.to_string() } else { format!("{}.disabled", x) });
                } else {
                    let _ = crate::gamemods::remove(s, o.i64_or("dir", 0) as usize, x);
                }
            }
        }
        let start = present(s);
        if s.is_mc() {
            crate::extras::add_mod(s, mc_dir(s), &f)?;
        } else {
            crate::gamemods::add(s, p.dir, &f)?;
        }
        let now = present(s);
        let mut files: Vec<String> = now.difference(&start).map(|x| x.1.clone()).collect();
        if files.is_empty() {
            // Replaced something with the same name, or merged into a shared folder
            let stem = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let full = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            files = now.iter().filter(|x| x.0 == p.dir && (x.1 == full || x.1 == stem)).map(|x| x.1.clone()).collect();
        }
        if files.is_empty() && old.is_none() && now == before {
            return Err(format!("{} was downloaded, but none of its files fit this game's mod folder.", p.title));
        }
        if !was_on {
            for x in &files {
                let _ = if s.is_mc() { crate::extras::toggle_mod(s, mc_dir(s), x, false) } else { crate::gamemods::toggle(s, p.dir, x, false) };
            }
        }
        let mut l = records(s);
        l.retain(|r| r.str_or("id", "") != id);
        l.push(Json::obj().with("site", src.kind.as_str()).with("id", id).with("title", p.title.as_str()).with("version", p.version.as_str()).with("dir", p.dir as i64).with("files", Json::Arr(files.into_iter().map(Json::from).collect())).with("at", util::now_secs()));
        save_records(s, l);
        Ok(())
    })();
    if let Some(d) = f.parent() {
        let _ = std::fs::remove_dir_all(d);
    }
    r
}
fn is_on(s: &Server, dir: usize, name: &str) -> bool {
    if s.is_mc() {
        return s.dir().join(mc_dir(s)).join(name).exists();
    }
    crate::gamemods::folder(s, dir).map(|p| p.join(name).exists()).unwrap_or(false)
}

/// Install a mod, what it needs, and the mod loader if it isn't there yet.
pub fn install(app: &Arc<App>, s: &Arc<Server>, id: &str) -> Result<String, String> {
    let src = source(s).ok_or("There's no mod site for this game.")?;
    if src.kind == "workshop" {
        return crate::gamemods::ws_add(s, id);
    }
    if s.status() == Status::Installing {
        return Err("Wait until the server is installed.".into());
    }
    safety(s);
    let mut todo = vec![id.to_string()];
    let mut done: Vec<String> = vec![];
    let mut names = vec![];
    let mut skipped = vec![];
    let have: BTreeSet<String> = records(s).iter().map(|r| r.str_or("id", "")).collect();
    while let Some(x) = todo.pop() {
        if done.contains(&x) || x != id && have.contains(&x) {
            continue;
        }
        done.push(x.clone());
        if done.len() > 40 {
            return Err("That mod needs too many others.".into());
        }
        let r = newest(s, &src, &x).and_then(|p| {
            let old = records(s).into_iter().find(|r| r.str_or("id", "") == x);
            put(s, &src, &x, &p, old.as_ref()).map(|_| p)
        });
        match r {
            Ok(p) => {
                names.push(format!("{} {}", p.title, p.version));
                todo.extend(p.needs);
            }
            Err(e) if x == id => return Err(e),
            Err(e) => skipped.push(format!("{} ({})", x, e)),
        }
    }
    s.note(&format!("Added {} from {}.", names.join(", "), site_name(&src.kind)));
    let mut t = format!("Added {}", names[0]);
    if names.len() > 1 {
        t.push_str(&format!(" and {} it needs", if names.len() == 2 { "1 mod".to_string() } else { format!("{} mods", names.len() - 1) }));
    }
    t.push('.');
    if !skipped.is_empty() {
        t.push_str(&format!(" It also needs {}, which couldn't be added.", skipped.join(", ")));
    }
    if let Some(l) = need_loader(s) {
        turn_on(app, s, &l)?;
        t.push_str(if s.is_running() { " Stop the server and press Update / repair to get the mod loader." } else { " Getting the mod loader now." });
    } else if s.is_running() {
        t.push_str(" Restart the server to load it.");
    }
    Ok(t)
}

/// The settings that switch this game's mod loader on, if they aren't yet.
fn need_loader(s: &Server) -> Option<Vec<(String, String)>> {
    let g = games::of(s)?;
    let Some(Json::Obj(v)) = g.get("hub").and_then(|h| h.get("need")) else { return None };
    let gs = s.p().get("gs").cloned().unwrap_or_else(Json::obj);
    let any = v.iter().next().map(|(k, x)| {
        let cur = gs.str_or(k, "");
        // "carbon" is as good as "oxide": only an empty or "none" choice counts as off
        cur.is_empty() || ["false", "none", "0", "vanilla"].contains(&cur.to_lowercase().as_str()) && x.as_str() != Some(cur.as_str())
    })?;
    any.then(|| v.iter().map(|(k, x)| (k.clone(), x.as_str().unwrap_or("").to_string())).collect())
}

fn turn_on(app: &Arc<App>, s: &Arc<Server>, l: &[(String, String)]) -> Result<(), String> {
    games::save_settings(s, &l.iter().fold(Json::obj(), |j, (k, v)| j.with(k, v.as_str())))?;
    if !s.is_running() && games::installed(s) {
        games::install(app, s, false)?;
    }
    Ok(())
}

/// Mods with a newer version: [{id, title, from, to}].
pub fn updates(s: &Server) -> Result<Json, String> {
    let Some(src) = source(s) else { return Ok(Json::Arr(vec![])) };
    if src.kind == "workshop" {
        return Ok(Json::Arr(vec![]));
    }
    let l: Vec<Json> = records(s).into_iter().filter(|r| r.str_or("site", "") == src.kind).collect();
    let mut out = vec![];
    for part in l.chunks(6) {
        let r: Vec<Option<Json>> = std::thread::scope(|sc| {
            let h: Vec<_> = part
                .iter()
                .map(|r| {
                    let src = &src;
                    sc.spawn(move || {
                        let p = newest(s, src, &r.str_or("id", "")).ok()?;
                        (!p.version.is_empty() && p.version != r.str_or("version", "")).then(|| Json::obj().with("id", r.str_or("id", "")).with("title", r.str_or("title", "")).with("from", r.str_or("version", "")).with("to", p.version))
                    })
                })
                .collect();
            h.into_iter().map(|x| x.join().ok().flatten()).collect()
        });
        out.extend(r.into_iter().flatten());
    }
    Ok(Json::Arr(out))
}

pub fn update_all(s: &Arc<Server>) -> Result<String, String> {
    if s.is_running() {
        return Err("Stop the server first, then update the mods.".into());
    }
    let src = source(s).ok_or("There's no mod site for this game.")?;
    let u = updates(s)?;
    let l = u.as_arr().cloned().unwrap_or_default();
    if l.is_empty() {
        return Ok("Every mod is up to date.".into());
    }
    safety(s);
    let (mut n, mut bad) = (0, vec![]);
    for x in &l {
        let id = x.str_or("id", "");
        let old = records(s).into_iter().find(|r| r.str_or("id", "") == id);
        match newest(s, &src, &id).and_then(|p| put(s, &src, &id, &p, old.as_ref())) {
            Ok(()) => n += 1,
            Err(e) => bad.push(format!("{}: {}", x.str_or("title", ""), e)),
        }
    }
    s.note(&format!("Updated {} mods.", n));
    if bad.is_empty() { Ok(format!("Updated {} mod{}.", n, if n == 1 { "" } else { "s" })) } else { Err(format!("Updated {}, but not these: {}", n, bad.join("; "))) }
}

// ---------------------------------------------------------------- safety copy
pub fn undo_dir(s: &Server, file: &str) -> PathBuf {
    s.root.join("undo").join(file.trim_end_matches(".zip"))
}
/// Same file under a second name when the drive can do that, a copy otherwise.
fn link_dir(a: &Path, b: &Path) -> Result<(), String> {
    std::fs::create_dir_all(b).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(a).map_err(|e| e.to_string())?.flatten() {
        let (p, to) = (e.path(), b.join(e.file_name()));
        if p.is_file() && std::fs::hard_link(&p, &to).is_err() {
            std::fs::copy(&p, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Before the first mod change since the server last ran: keep a copy of how things were.
pub fn safety(s: &Arc<Server>) {
    let p = s.p();
    if !p.get("backup").map(|b| b.bool_or("safety", true)).unwrap_or(true) || p.i64_or("last_start", 0) <= p.i64_or("mods_saved", 0) {
        return;
    }
    s.set_progress("Keeping a copy from before this change", -1.0);
    let r = crate::backups::create(s, "before-mods", true);
    s.clear_progress();
    match r {
        Ok(f) => {
            if s.is_mc() {
                for d in ["mods", "plugins"] {
                    let from = s.dir().join(d);
                    if from.is_dir() {
                        let _ = link_dir(&from, &undo_dir(s, &f).join(d));
                    }
                }
            }
            s.profile.lock().unwrap().set("mods_saved", util::now_secs());
            s.save_profile();
        }
        Err(e) if e.contains("start the server once") => {}
        Err(e) => s.note(&format!("Couldn't keep a copy from before this change: {}", e)),
    }
}

/// Minecraft backups leave the mods out: put the ones kept beside the backup back.
pub fn restore_mods(s: &Server, file: &str) -> Result<usize, String> {
    let u = undo_dir(s, file);
    let mut n = 0;
    for d in ["mods", "plugins"] {
        let from = u.join(d);
        if !from.is_dir() {
            continue;
        }
        let to = s.dir().join(d);
        // Whatever was added since is kept aside, not deleted
        if let Ok(rd) = std::fs::read_dir(&to) {
            let aside = s.root.join("removed-mods").join(util::now_secs().to_string());
            for e in rd.flatten() {
                if e.path().is_file() && !from.join(e.file_name()).exists() {
                    std::fs::create_dir_all(&aside).map_err(|e| e.to_string())?;
                    std::fs::rename(e.path(), aside.join(e.file_name())).map_err(|e| e.to_string())?;
                }
            }
        }
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(&from).map_err(|e| e.to_string())?.flatten() {
            let t = to.join(e.file_name());
            let _ = std::fs::remove_file(&t);
            std::fs::copy(e.path(), &t).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(ts_id("denikson-BepInExPack_Valheim-5.4.2202").as_deref(), Some("denikson/BepInExPack_Valheim"));
        assert!(loader_pack("BepInExPack_Valheim") && !loader_pack("Jotunn"));
        assert_eq!(plain("<p>Hi  &amp;\n you</p>"), "Hi & you");
    }

    #[test]
    fn undo_minecraft_mods() {
        let app = App::load(std::env::temp_dir().join(format!("smithy-undo-{}", util::token().get(..8).unwrap())));
        let s = crate::newsrv::create(&app, &Json::obj().with("name", "u")).unwrap();
        let m = s.dir().join("mods");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::create_dir_all(s.dir().join("world")).unwrap();
        std::fs::write(s.dir().join("world").join("level.dat"), b"w").unwrap();
        std::fs::write(m.join("a.jar"), b"one").unwrap();
        s.profile.lock().unwrap().set("last_start", util::now_secs());
        safety(&s);
        let f = crate::backups::list(&s).get("backups").unwrap().as_arr().unwrap()[0].clone();
        assert_eq!(f.str_or("kind", ""), "before-mods");
        std::fs::remove_file(m.join("a.jar")).unwrap();
        std::fs::write(m.join("a.jar"), b"two").unwrap();
        std::fs::write(m.join("b.jar"), b"new").unwrap();
        crate::backups::restore(&s, &f.str_or("file", ""), true).unwrap();
        assert_eq!(std::fs::read(m.join("a.jar")).unwrap(), b"one");
        assert!(!m.join("b.jar").exists());
    }
}
