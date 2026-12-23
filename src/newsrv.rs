//! Making new servers: plain server types, Modrinth and CurseForge modpacks,
//! server-pack zips and server .jar files.

use crate::app::App;
use crate::jars;
use crate::json::Json;
use crate::server::{hide_window, Server, Status};
use crate::util;
use crate::zip::ZipReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- http helpers
fn tmp_file(ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!("smithy-{}-{}.{}", std::process::id(), util::now_ms(), ext))
}

pub fn get_json(url: &str, headers: &[(&str, &str)]) -> Result<Json, String> {
    let out = tmp_file("json");
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--retry", "2", "--max-time", "60", "-A", crate::jars::UA]);
    for (k, v) in headers {
        c.arg("-H").arg(format!("{}: {}", k, v));
    }
    c.arg("-o").arg(&out).arg(url);
    hide_window(&mut c);
    let o = c.output().map_err(|e| format!("couldn't run curl: {}", e))?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&out);
        let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
        let host = url.split('/').nth(2).unwrap_or(url);
        return Err(if e.contains("Could not resolve") || e.contains("CONNECT tunnel") || e.contains("Failed to connect") || e.contains("timed out") {
            format!("No internet connection (couldn't reach {})", host)
        } else if e.contains("403") || e.contains("401") {
            if host.contains("curseforge") { "CurseForge refused the API key - check it".into() } else { format!("{} refused the request", host) }
        } else {
            e
        });
    }
    let t = util::read_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    Json::parse(&t).map_err(|e| format!("bad reply: {}", e))
}

/// Download many files at once (curl --parallel), reporting progress to the server console.
fn download_all(server: &Server, files: &[(String, PathBuf)]) -> Result<(), String> {
    let total = files.len();
    for (n, chunk) in files.chunks(40).enumerate() {
        let cfg = tmp_file("curlrc");
        let mut t = String::new();
        for (url, dest) in chunk {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            t.push_str(&format!("url = \"{}\"\noutput = \"{}\"\n", url.replace('"', "%22"), dest.to_string_lossy().replace('\\', "/").replace('"', "\\\"")));
        }
        std::fs::write(&cfg, t).map_err(|e| e.to_string())?;
        let mut c = Command::new("curl");
        c.args(["-fsSL", "--retry", "3", "--parallel", "--parallel-max", "8", "-A", crate::jars::UA, "-K"]).arg(&cfg);
        hide_window(&mut c);
        let o = c.output().map_err(|e| format!("couldn't run curl: {}", e))?;
        let _ = std::fs::remove_file(&cfg);
        let done = (n * 40 + chunk.len()).min(total);
        server.note(&format!("Downloaded {} of {} files", done, total));
        if !o.status.success() {
            // find which ones are missing
            let missing: Vec<String> = chunk.iter().filter(|(_, d)| !d.exists()).map(|(u, _)| u.clone()).collect();
            if !missing.is_empty() {
                return Err(format!("{} downloads failed, e.g. {}", missing.len(), missing[0]));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- version lists
static MC_CACHE: Mutex<Option<(i64, Json)>> = Mutex::new(None);

pub fn mc_versions(snapshots: bool) -> Result<Json, String> {
    let m = {
        let c = MC_CACHE.lock().unwrap();
        match &*c {
            Some((t, j)) if util::now_secs() - t < 3600 => Some(j.clone()),
            _ => None,
        }
    };
    let m = match m {
        Some(m) => m,
        None => {
            let j = get_json("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", &[])?;
            *MC_CACHE.lock().unwrap() = Some((util::now_secs(), j.clone()));
            j
        }
    };
    let list: Vec<Json> = m
        .get("versions")
        .and_then(|v| v.as_arr())
        .map(|a| a.iter().filter(|v| snapshots || v.str_or("type", "") == "release").map(|v| Json::from(v.str_or("id", ""))).collect())
        .unwrap_or_default();
    Ok(Json::obj().with("versions", Json::Arr(list)).with("latest", m.get("latest").map(|l| l.str_or("release", "")).unwrap_or_default()))
}

fn maven_versions(url: &str) -> Result<Vec<String>, String> {
    let out = tmp_file("xml");
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--max-time", "60", "-o"]).arg(&out).arg(url);
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err("couldn't load the version list".into());
    }
    let t = util::read_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    Ok(t.split("<version>").skip(1).filter_map(|x| x.split("</version>").next()).map(|x| x.trim().to_string()).collect())
}

pub fn loader_versions(loader: &str, mc: &str) -> Result<Json, String> {
    let mut v: Vec<String> = match loader {
        "forge" => maven_versions("https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml")?
            .into_iter()
            .filter_map(|x| x.strip_prefix(&format!("{}-", mc)).map(|r| r.to_string()))
            .collect(),
        "neoforge" => {
            // NeoForge 21.1.x is for Minecraft 1.21.1, 20.4.x for 1.20.4 ...
            let parts: Vec<&str> = mc.split('.').collect();
            // and since 2026 the Minecraft version comes first: 26.1.0.x for 26.1, 26.4.1.x for 26.4.1
            let prefix = if crate::server::mc_minor(mc) >= 26 { format!("{}.{}.{}.", parts[0], parts.get(1).unwrap_or(&"0"), parts.get(2).unwrap_or(&"0")) } else { format!("{}.{}.", parts.get(1).unwrap_or(&"0"), parts.get(2).unwrap_or(&"0")) };
            maven_versions("https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml")?.into_iter().filter(|x| x.starts_with(&prefix)).collect()
        }
        "fabric" => get_json("https://meta.fabricmc.net/v2/versions/loader", &[])?
            .as_arr()
            .map(|a| a.iter().map(|x| x.str_or("version", "")).collect())
            .unwrap_or_default(),
        _ => vec![],
    };
    if loader != "fabric" {
        v.reverse(); // newest first
    }
    Ok(Json::Arr(v.into_iter().take(80).map(Json::from).collect()))
}

// ---------------------------------------------------------------- create
pub fn create(app: &Arc<App>, b: &Json) -> Result<Arc<Server>, String> {
    let name = b.str_or("name", "").trim().to_string();
    if name.is_empty() {
        return Err("Give the server a name".into());
    }
    let folder = util::safe_name(&name);
    let root = app.home.join("servers").join(&folder);
    if root.exists() {
        return Err(format!("A server called '{}' already exists", folder));
    }
    let port = b.get("port").and_then(|p| p.as_i64()).unwrap_or_else(|| app.next_free_port());
    // Servers may share a port; only one of them can run at a time (checked when starting).
    let save_in = b.str_or("save_in", "").trim().trim_matches('"').to_string();
    let default_in = app.home.join("servers");
    let custom = !save_in.is_empty() && PathBuf::from(&save_in) != default_in;
    let dir = if custom { PathBuf::from(&save_in).join(&folder) } else { root.join("server") };
    if custom && dir.exists() && std::fs::read_dir(&dir).map(|mut r| r.next().is_some()).unwrap_or(false) {
        return Err(format!("{} already exists and isn't empty", dir.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut pr = crate::props::Props::parse("#Minecraft server properties\n");
    pr.set("server-port", &port.to_string());
    pr.set("motd", &name);
    pr.save(&dir.join("server.properties"))?;
    let _ = std::fs::remove_file(dir.join("server.properties.smithy.bak"));
    if b.bool_or("eula", false) {
        util::write_atomic(&dir.join("eula.txt"), b"# Accepted in Server Smithy (https://aka.ms/MinecraftEULA)\neula=true\n")?;
    }
    let mut prof = crate::server::default_profile(&name);
    if custom {
        prof.set("dir", dir.to_string_lossy().into_owned());
    }
    prof.set("max_ram_mb", b.i64_or("max_ram_mb", 4096));
    prof.set("min_ram_mb", b.i64_or("max_ram_mb", 4096).min(2048));
    util::write_atomic(&root.join("smithy-rs.json"), prof.pretty().as_bytes())?;
    let s = Server::open(folder, root);
    app.servers.lock().unwrap().push(s.clone());
    app.servers.lock().unwrap().sort_by_key(|x| x.order());
    Ok(s)
}

/// Run `f` as a background install on the server, with status "installing".
fn job(server: Arc<Server>, f: impl FnOnce(&Arc<Server>) -> Result<String, String> + Send + 'static) {
    server.rt.lock().unwrap().status = Status::Installing;
    std::thread::spawn(move || {
        let r = f(&server);
        match r {
            Ok(m) => server.note(&m),
            Err(e) => server.note(&format!("Install failed: {}", e)),
        }
        server.autodetect();
        server.save_profile();
        server.rt.lock().unwrap().status = Status::Stopped;
    });
}

fn set_versions(server: &Server, mc: &str, loader: &str) {
    let mut p = server.profile.lock().unwrap();
    if !mc.is_empty() {
        p.set("mc_version", mc);
    }
    if !loader.is_empty() {
        p.set("loader", loader);
    }
    p.set("launch_type", "auto");
    p.set("jar", "");
}

// ---------------------------------------------------------------- zips
/// Extract a zip into `dest`. If every entry sits under one top folder, that folder is skipped.
/// `only` limits to entries under a prefix (e.g. "overrides/"), which is stripped.
fn extract(zip: &Path, dest: &Path, only: Option<&str>) -> Result<usize, String> {
    let mut z = ZipReader::open(zip)?;
    let entries: Vec<_> = z.entries.iter().filter(|e| !e.name.ends_with('/')).cloned().collect();
    let strip = match only {
        Some(p) => p.to_string(),
        None => {
            let tops: std::collections::BTreeSet<&str> = entries.iter().map(|e| e.name.split('/').next().unwrap_or("")).collect();
            if tops.len() == 1 && entries.iter().all(|e| e.name.contains('/')) { format!("{}/", tops.iter().next().unwrap()) } else { String::new() }
        }
    };
    let mut n = 0;
    for e in &entries {
        let Some(rel) = e.name.strip_prefix(&strip) else { continue };
        if rel.is_empty() || rel.contains("..") || rel.starts_with('/') || rel.contains(':') {
            continue;
        }
        z.extract_to(e, &dest.join(rel))?;
        n += 1;
    }
    Ok(n)
}

/// After files are in place: install the loader the pack needs, if it isn't there yet.
fn finish_pack(server: &Arc<Server>) -> Result<String, String> {
    let dir = server.dir();
    // run any Forge/NeoForge installer the pack shipped
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.ends_with(".jar") && n.contains("installer") {
                let c = jars::classify_jar(&e.path());
                if c.str_or("kind", "").ends_with("-installer") && jars::find_args_file(&dir).is_none() {
                    jars::run_installer(server, &e.path())?;
                }
            }
        }
    }
    let det = jars::detect_server(&dir);
    if det.get("jar").is_none() && det.get("args_file").is_none() {
        if let Some(m) = det.get("modpack") {
            let loader = m.str_or("loader", "");
            server.note(&format!("Installing {} {} for Minecraft {}…", loader, m.str_or("loader_version", ""), m.str_or("mc_version", "")));
            jars::do_install(server, &loader, &m.str_or("mc_version", ""), &m.str_or("loader_version", ""))?;
        }
    }
    let det = jars::detect_server(&dir);
    let mc = det.str_or("mc_version", "");
    let loader = det.str_or("loader", "");
    set_versions(server, &mc, &loader);
    {
        let mut p = server.profile.lock().unwrap();
        if p.i64_or("max_ram_mb", 4096) < 6144 {
            p.set("max_ram_mb", 6144); // modpacks need more
        }
    }
    if det.get("jar").is_none() && det.get("args_file").is_none() {
        let scripts: Vec<String> = std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().ends_with(".bat")).collect()).unwrap_or_default();
        if let Some(sc) = scripts.iter().find(|s| s.to_lowercase().contains("start") || s.to_lowercase().contains("run")).or(scripts.first()) {
            let mut p = server.profile.lock().unwrap();
            p.set("launch_type", "script");
            p.set("jar", sc.as_str());
            return Ok(format!("Done. This pack starts with {} (set on the Launch & RAM tab). Press Start.", sc));
        }
        return Err("The pack is in place, but no server jar or start script was found. Check the Launch & RAM tab.".into());
    }
    Ok("Done! Press Start to run the server for the first time.".into())
}

pub fn start_pack_zip(server: Arc<Server>, zip: PathBuf) {
    job(server, move |s| {
        s.note("Unpacking the server pack…");
        let n = extract(&zip, &s.dir(), None)?;
        let _ = std::fs::remove_file(&zip);
        s.note(&format!("Unpacked {} files.", n));
        finish_pack(s)
    });
}

pub fn start_loader(server: Arc<Server>, loader: String, mc: String, lver: String) {
    job(server, move |s| {
        let m = jars::do_install(s, &loader, &mc, &lver)?;
        set_versions(s, &mc, if loader == "paper" || loader == "purpur" { "plugins" } else { &loader });
        Ok(m)
    });
}

// ---------------------------------------------------------------- Modrinth
pub fn modrinth_search(q: &str) -> Result<Json, String> {
    let url = format!(
        "https://api.modrinth.com/v2/search?limit=30&index=relevance&facets=%5B%5B%22project_type%3Amodpack%22%5D%2C%5B%22server_side%3Arequired%22%2C%22server_side%3Aoptional%22%5D%5D&query={}",
        urlenc(q)
    );
    let j = get_json(&url, &[])?;
    Ok(Json::Arr(
        j.get("hits")
            .and_then(|h| h.as_arr())
            .map(|a| {
                a.iter()
                    .map(|h| {
                        Json::obj()
                            .with("id", h.str_or("project_id", ""))
                            .with("title", h.str_or("title", ""))
                            .with("desc", h.str_or("description", ""))
                            .with("icon", h.str_or("icon_url", ""))
                            .with("downloads", h.i64_or("downloads", 0))
                            .with("versions", h.get("versions").cloned().unwrap_or(Json::Arr(vec![])))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

pub fn modrinth_versions(id: &str) -> Result<Json, String> {
    let j = get_json(&format!("https://api.modrinth.com/v2/project/{}/version", urlenc(id)), &[])?;
    Ok(Json::Arr(
        j.as_arr()
            .map(|a| {
                a.iter()
                    .take(40)
                    .map(|v| {
                        let file = v.get("files").and_then(|f| f.as_arr()).and_then(|f| f.iter().find(|x| x.bool_or("primary", false)).or(f.first())).cloned().unwrap_or_else(Json::obj);
                        Json::obj()
                            .with("id", v.str_or("id", ""))
                            .with("name", v.str_or("name", ""))
                            .with("number", v.str_or("version_number", ""))
                            .with("mc", v.get("game_versions").cloned().unwrap_or(Json::Arr(vec![])))
                            .with("loaders", v.get("loaders").cloned().unwrap_or(Json::Arr(vec![])))
                            .with("url", file.str_or("url", ""))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

pub fn start_modrinth(server: Arc<Server>, url: String) {
    job(server, move |s| {
        let dir = s.dir();
        let pack = tmp_file("mrpack");
        s.note("Downloading the modpack…");
        jars::http_get(&url, &pack)?;
        let mut z = ZipReader::open(&pack)?;
        let idx = z.read_name("modrinth.index.json").ok_or("That isn't a Modrinth modpack (no modrinth.index.json).")?;
        let idx = Json::parse(&String::from_utf8_lossy(&idx)).map_err(|e| e.to_string())?;
        drop(z);
        s.note(&format!("Installing {} {}…", idx.str_or("name", "modpack"), idx.str_or("versionId", "")));
        let mut files = vec![];
        let mut skipped = 0;
        for f in idx.get("files").and_then(|f| f.as_arr()).cloned().unwrap_or_default() {
            let server_env = f.get("env").map(|e| e.str_or("server", "required")).unwrap_or_else(|| "required".into());
            if server_env == "unsupported" {
                skipped += 1;
                continue;
            }
            let path = f.str_or("path", "");
            if path.is_empty() || path.contains("..") || path.starts_with('/') || path.contains(':') {
                continue;
            }
            if let Some(u) = f.get("downloads").and_then(|d| d.as_arr()).and_then(|d| d.first()).and_then(|u| u.as_str()) {
                files.push((u.to_string(), dir.join(&path)));
            }
        }
        s.note(&format!("Downloading {} mods and files ({} client-only ones skipped)…", files.len(), skipped));
        download_all(s, &files)?;
        let a = extract(&pack, &dir, Some("overrides/")).unwrap_or(0);
        let b = extract(&pack, &dir, Some("server-overrides/")).unwrap_or(0);
        s.note(&format!("Copied {} config files from the pack.", a + b));
        let _ = std::fs::remove_file(&pack);
        let deps = idx.get("dependencies").cloned().unwrap_or_else(Json::obj);
        let mc = deps.str_or("minecraft", "");
        let (loader, lv) = if let Some(v) = deps.get("neoforge").and_then(|v| v.as_str()) {
            ("neoforge", v.to_string())
        } else if let Some(v) = deps.get("forge").and_then(|v| v.as_str()) {
            ("forge", v.to_string())
        } else if let Some(v) = deps.get("fabric-loader").and_then(|v| v.as_str()) {
            ("fabric", v.to_string())
        } else if let Some(v) = deps.get("quilt-loader").and_then(|v| v.as_str()) {
            ("fabric", v.to_string()) // quilt runs most fabric packs; install fabric server
        } else {
            ("vanilla", String::new())
        };
        jars::do_install(s, loader, &mc, if loader == "fabric" { &lv } else { &lv })?;
        set_versions(s, &mc, loader);
        {
            let mut p = s.profile.lock().unwrap();
            if p.i64_or("max_ram_mb", 4096) < 6144 {
                p.set("max_ram_mb", 6144);
            }
        }
        Ok("Done! Press Start to run the server for the first time.".into())
    });
}

// ---------------------------------------------------------------- CurseForge
fn cf_key(app: &App) -> Result<String, String> {
    let k = app.setting("curseforge_api_key").as_str().unwrap_or("").trim().to_string();
    if k.is_empty() {
        Err("NO_CF_KEY".into())
    } else {
        Ok(k)
    }
}

pub fn cf_search(app: &App, q: &str) -> Result<Json, String> {
    let key = cf_key(app)?;
    let j = get_json(&format!("https://api.curseforge.com/v1/mods/search?gameId=432&classId=4471&sortField=2&sortOrder=desc&pageSize=30&searchFilter={}", urlenc(q)), &[("x-api-key", &key), ("Accept", "application/json")])?;
    Ok(Json::Arr(
        j.get("data")
            .and_then(|d| d.as_arr())
            .map(|a| {
                a.iter()
                    .map(|m| {
                        Json::obj()
                            .with("id", m.i64_or("id", 0))
                            .with("title", m.str_or("name", ""))
                            .with("desc", m.str_or("summary", ""))
                            .with("icon", m.get("logo").map(|l| l.str_or("thumbnailUrl", "")).unwrap_or_default())
                            .with("downloads", m.i64_or("downloadCount", 0))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

pub fn cf_files(app: &App, id: i64) -> Result<Json, String> {
    let key = cf_key(app)?;
    let j = get_json(&format!("https://api.curseforge.com/v1/mods/{}/files?pageSize=30", id), &[("x-api-key", &key), ("Accept", "application/json")])?;
    Ok(Json::Arr(
        j.get("data")
            .and_then(|d| d.as_arr())
            .map(|a| {
                a.iter()
                    .map(|f| {
                        Json::obj()
                            .with("id", f.i64_or("id", 0))
                            .with("name", f.str_or("displayName", ""))
                            .with("server_pack", f.get("serverPackFileId").and_then(|x| x.as_i64()))
                            .with("mc", f.get("gameVersions").cloned().unwrap_or(Json::Arr(vec![])))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    ))
}

pub fn start_curseforge(app: &Arc<App>, server: Arc<Server>, mod_id: i64, file_id: i64, server_pack: Option<i64>) {
    let key = app.setting("curseforge_api_key").as_str().unwrap_or("").to_string();
    job(server, move |s| {
        let hdr = [("x-api-key", key.as_str()), ("Accept", "application/json")];
        let fid = server_pack.unwrap_or(file_id);
        let u = get_json(&format!("https://api.curseforge.com/v1/mods/{}/files/{}/download-url", mod_id, fid), &hdr)?;
        let url = u.str_or("data", "");
        if url.is_empty() {
            return Err("This pack's author doesn't allow downloads through apps. Download the server pack from its CurseForge page and use \"Import a server pack\".".into());
        }
        let zip = tmp_file("zip");
        s.note(if server_pack.is_some() { "Downloading the server pack…" } else { "No server pack for this version - downloading the regular pack…" });
        jars::http_get(&url, &zip)?;
        let dir = s.dir();
        if server_pack.is_some() {
            let n = extract(&zip, &dir, None)?;
            let _ = std::fs::remove_file(&zip);
            s.note(&format!("Unpacked {} files.", n));
            return finish_pack(s);
        }
        // Client pack: manifest.json + overrides/
        let mut z = ZipReader::open(&zip)?;
        let man = z.read_name("manifest.json").ok_or("No manifest.json in that pack")?;
        drop(z);
        let man = Json::parse(&String::from_utf8_lossy(&man)).map_err(|e| e.to_string())?;
        let _ = std::fs::write(dir.join("manifest.json"), man.pretty());
        let ids: Vec<i64> = man.get("files").and_then(|f| f.as_arr()).map(|a| a.iter().filter(|f| f.bool_or("required", true)).filter_map(|f| f.get("fileID").and_then(|x| x.as_i64())).collect()).unwrap_or_default();
        s.note(&format!("Looking up {} mods…", ids.len()));
        let mut files = vec![];
        for chunk in ids.chunks(50) {
            let body = Json::obj().with("fileIds", Json::Arr(chunk.iter().map(|i| Json::from(*i)).collect()));
            let bf = tmp_file("json");
            let out = tmp_file("json");
            std::fs::write(&bf, body.to_string()).map_err(|e| e.to_string())?;
            let mut c = Command::new("curl");
            c.args(["-fsSL", "-H", &format!("x-api-key: {}", key), "-H", "Content-Type: application/json", "--data-binary"]).arg(format!("@{}", bf.display())).arg("-o").arg(&out).arg("https://api.curseforge.com/v1/mods/files");
            hide_window(&mut c);
            let _ = c.output();
            let r = util::read_string(&out).and_then(|t| Json::parse(&t).ok()).unwrap_or_else(Json::obj);
            let _ = std::fs::remove_file(&bf);
            let _ = std::fs::remove_file(&out);
            for f in r.get("data").and_then(|d| d.as_arr()).cloned().unwrap_or_default() {
                let name = f.str_or("fileName", "");
                let url = f.str_or("downloadUrl", "");
                if !name.is_empty() && !url.is_empty() && !name.contains("..") {
                    files.push((url, dir.join("mods").join(name)));
                } else if !name.is_empty() {
                    s.note(&format!("Can't download {} automatically (the author blocks app downloads) - get it from CurseForge and put it in the mods folder.", name));
                }
            }
        }
        download_all(s, &files)?;
        let n = extract(&zip, &dir, Some("overrides/")).unwrap_or(0);
        let _ = std::fs::remove_file(&zip);
        s.note(&format!("Copied {} config files. Note: regular packs can include client-only mods; if the server crashes on start, turn those off on the Mods tab.", n));
        finish_pack(s)
    });
}

pub fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{:02X}", b));
        }
    }
    o
}
