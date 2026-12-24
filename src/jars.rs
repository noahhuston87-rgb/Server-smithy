//! Server .jar detection, modpack detection, mod loader install, Java discovery.

use crate::json::Json;
use crate::server::{hide_window, Server, Status};
use crate::util;
use crate::zip::ZipReader;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

fn version_in(s: &str) -> Option<String> {
    // first "1.N" or "1.N.N" in the string, or a year version ("26.1", "26.4.1")
    if let Some(m) = fancy_regex::Regex::new(r"(?<!\d)(?<!\d\.)(2[6-9]|3\d)\.[1-9](\.\d+)?(?!\d)").ok().and_then(|r| r.find(s).ok().flatten()) {
        if !s[..m.start()].contains("1.") {
            return Some(m.as_str().to_string());
        }
    }
    let b = s.as_bytes();
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i] == b'1' && b[i + 1] == b'.' && b[i + 2].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_digit() && !(b[i - 1] == b'.' && i > 1 && b[i - 2].is_ascii_digit())) {
            let mut j = i + 2;
            while j < b.len() && (b[j].is_ascii_digit() || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_digit())) {
                j += 1;
            }
            let v = &s[i..j];
            if v.split('.').count() <= 3 {
                return Some(v.to_string());
            }
        }
        i += 1;
    }
    None
}

fn manifest_main(z: &mut ZipReader) -> String {
    z.read_name("META-INF/MANIFEST.MF")
        .map(|m| String::from_utf8_lossy(&m).into_owned())
        .and_then(|m| m.lines().find(|l| l.starts_with("Main-Class:")).map(|l| l[11..].trim().to_string()))
        .unwrap_or_default()
}

/// Classify a jar. kind: vanilla, paper, purpur, spigot, fabric, quilt, forge, neoforge,
/// forge-installer, neoforge-installer, fabric-installer, mod, unknown.
pub fn classify_jar(path: &Path) -> Json {
    let fname = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = Json::obj().with("file", fname.clone());
    let mut z = match ZipReader::open(path) {
        Ok(z) => z,
        Err(e) => return out.with("kind", "unknown").with("runnable", false).with("note", format!("Not a valid .jar ({})", e)),
    };
    let names: Vec<String> = z.entries.iter().map(|e| e.name.clone()).collect();
    let has = |p: &str| names.iter().any(|n| n.starts_with(p));
    let main = manifest_main(&mut z);
    let mut ver = z
        .read_name("version.json")
        .and_then(|d| Json::parse(&String::from_utf8_lossy(&d)).ok())
        .and_then(|j| j.get("id").or(j.get("name")).and_then(|v| v.as_str()).map(|s| s.to_string()));
    let kind;
    let mut runnable = true;
    let mut note = String::new();
    if has("net/minecraftforge/installer/") || has("net/neoforged/installer") || (has("install_profile.json") && has("data/")) {
        let prof = z.read_name("install_profile.json").and_then(|d| Json::parse(&String::from_utf8_lossy(&d)).ok());
        let neo = prof.as_ref().map(|p| p.to_string().to_lowercase().contains("neoforge")).unwrap_or(false) || fname.to_lowercase().contains("neoforge");
        kind = if neo { "neoforge-installer" } else { "forge-installer" };
        if let Some(p) = &prof {
            if let Some(m) = p.get("minecraft").and_then(|v| v.as_str()) {
                ver = Some(m.to_string());
            } else if let Some(m) = p.get("install").and_then(|i| i.get("minecraft")).and_then(|v| v.as_str()) {
                ver = Some(m.to_string());
            }
        }
        runnable = false;
        note = "This is an installer, not a server. Server Smithy will run it to install the server.".into();
    } else if has("net/fabricmc/installer/") && !has("install.properties") && !main.ends_with("ServerLauncher") {
        kind = "fabric-installer";
        runnable = false;
        note = "This is the Fabric installer. Use Install mod loader instead.".into();
    } else if has("fabric-server-launch.properties") || main.contains("fabricmc") {
        kind = "fabric";
    } else if main.contains("quiltmc") {
        kind = "quilt";
    } else if has("io/papermc/paperclip/") || main.contains("paperclip") {
        let lower = fname.to_lowercase();
        let pv = z.read_name("META-INF/versions.list").map(|d| String::from_utf8_lossy(&d).to_lowercase()).unwrap_or_default();
        kind = if lower.contains("purpur") || pv.contains("purpur") || has("org/purpurmc") { "purpur" } else if lower.contains("folia") { "folia" } else { "paper" };
    } else if has("org/bukkit/craftbukkit/") || has("org/spigotmc/") {
        kind = "spigot";
    } else if has("net/minecraftforge/fml/") || main.contains("minecraftforge") {
        kind = "forge";
    } else if has("net/neoforged/") && !main.is_empty() {
        kind = "neoforge";
    } else if has("net/minecraft/bundler/Main") || has("net/minecraft/server/MinecraftServer") || main == "net.minecraft.server.MinecraftServer" || main == "net.minecraft.bundler.Main" {
        kind = "vanilla";
    } else if has("fabric.mod.json") || has("mcmod.info") || has("META-INF/mods.toml") || has("META-INF/neoforge.mods.toml") || has("quilt.mod.json") || has("plugin.yml") {
        kind = "mod";
        runnable = false;
        note = "This looks like a mod or plugin, not a server. Put it in the mods (or plugins) folder.".into();
    } else if !main.is_empty() {
        kind = "unknown";
        note = "Runnable jar, but not a server type Server Smithy recognises.".into();
    } else {
        kind = "unknown";
        runnable = false;
        note = "Not a runnable server jar.".into();
    }
    if ver.is_none() {
        ver = version_in(&fname);
    }
    out = out.with("kind", kind).with("runnable", runnable).with("note", note).with("mc_version", ver);
    out
}

pub fn loader_of_kind(kind: &str) -> &str {
    match kind {
        "paper" | "purpur" | "spigot" | "folia" => "plugins",
        "fabric" | "quilt" | "forge" | "neoforge" => kind,
        _ => "vanilla",
    }
}

/// Forge/NeoForge 1.17+ argument file, relative to the server folder.
pub fn find_args_file(dir: &Path) -> Option<String> {
    let want = if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" };
    for base in ["libraries/net/minecraftforge/forge", "libraries/net/neoforged/neoforge", "libraries/net/neoforged/forge"] {
        let d = dir.join(base);
        if let Ok(rd) = std::fs::read_dir(&d) {
            let mut vers: Vec<_> = rd.flatten().filter(|e| e.path().join(want).exists()).collect();
            vers.sort_by_key(|e| util::mtime_secs(&e.path()));
            if let Some(v) = vers.last() {
                return Some(format!("{}/{}/{}", base, v.file_name().to_string_lossy(), want));
            }
        }
    }
    None
}

/// The Minecraft version a Forge/NeoForge argument file is for. NeoForge 21.1.268 is for
/// Minecraft 1.21.1, 21.0.x for 1.21, and 26.1.x for 26.1; Forge has it in front.
pub fn args_file_version(af: &str) -> Option<String> {
    let p: Vec<&str> = af.split('/').collect();
    let (kind, v) = (*p.get(3)?, *p.get(4)?);
    if kind != "neoforge" {
        return version_in(v);
    }
    let mut n = v.split(['.', '-']).map(|x| x.parse::<u32>().ok());
    let (a, b) = (n.next()??, n.next()??);
    Some(if a >= 26 { format!("{}.{}", a, b) } else if b == 0 { format!("1.{}", a) } else { format!("1.{}.{}", a, b) })
}

/// Modpack settings from variables.txt (ServerStarter/serverpack) or manifest.json (CurseForge).
pub fn modpack_info(dir: &Path) -> Option<Json> {
    if let Some(t) = util::read_string(&dir.join("variables.txt")) {
        let mut mc = String::new();
        let mut loader = String::new();
        let mut lv = String::new();
        for l in t.lines() {
            let l = l.trim();
            if let Some((k, v)) = l.split_once('=') {
                let v = v.trim().trim_matches('"').to_string();
                match k.trim() {
                    "MINECRAFT_VERSION" => mc = v,
                    "MODLOADER" => loader = v.to_lowercase(),
                    "MODLOADER_VERSION" => lv = v,
                    _ => {}
                }
            }
        }
        if !mc.is_empty() && !loader.is_empty() {
            return Some(Json::obj().with("source", "variables.txt").with("mc_version", mc).with("loader", loader).with("loader_version", lv));
        }
    }
    if let Some(j) = util::read_string(&dir.join("manifest.json")).and_then(|t| Json::parse(&t).ok()) {
        if let Some(m) = j.get("minecraft") {
            let mc = m.str_or("version", "");
            let id = m.get("modLoaders").and_then(|a| a.as_arr()).and_then(|a| a.iter().find(|l| l.bool_or("primary", true)).or(a.first())).map(|l| l.str_or("id", "")).unwrap_or_default();
            if let Some((loader, lv)) = id.split_once('-') {
                return Some(Json::obj().with("source", "manifest.json").with("mc_version", mc).with("loader", loader.to_lowercase()).with("loader_version", lv));
            }
        }
    }
    None
}

/// Which mod loader this folder's pack wants: (loader, Minecraft version, loader version).
/// From the pack's own files, then its start scripts, then the mods themselves.
pub fn loader_wanted(dir: &Path, mc_set: &str) -> Option<(String, String, String)> {
    if let Some(m) = modpack_info(dir).filter(|m| !m.str_or("loader", "").is_empty()) {
        return Some((m.str_or("loader", ""), m.str_or("mc_version", ""), m.str_or("loader_version", "")));
    }
    let rx = |r: &str| fancy_regex::Regex::new(r).unwrap();
    let neo = rx(r"(?i)neoforge(?:_VERSION\s*=\s*[\x22']?|[-/])(\d+\.\d+(?:\.\d+)*(?:-beta)?)");
    let forge = rx(r"(?i)(?:minecraftforge/forge/|[\s/\x22=]forge-)(1\.\d+(?:\.\d+)?)-(\d+\.\d+(?:\.\d+)*)");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.retain(|p| {
        let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ["bat", "cmd", "sh", "ps1", "cfg", "conf", "yaml", "yml", "json", "toml"].contains(&e.as_str()) && p.metadata().map(|m| m.len() < 300_000).unwrap_or(false)
    });
    files.sort();
    for f in &files {
        let t = util::read_string(f).unwrap_or_default();
        if let Some(v) = neo.captures(&t).ok().flatten().and_then(|c| c.get(1)).map(|m| m.as_str().to_string()) {
            if let Some(mc) = args_file_version(&format!("libraries/net/neoforged/neoforge/{}/x", v)) {
                return Some(("neoforge".into(), mc, v));
            }
        }
        if let Some(c) = forge.captures(&t).ok().flatten() {
            return Some(("forge".into(), c[1].to_string(), c[2].to_string()));
        }
    }
    // The mods say which loader, and usually which Minecraft
    let (mut n, mut vers) = ([0usize; 3], std::collections::HashMap::<String, usize>::new());
    for p in std::fs::read_dir(dir.join("mods")).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default().into_iter().filter(|p| p.extension().map(|e| e == "jar").unwrap_or(false)).take(120) {
        let Ok(z) = ZipReader::open(&p) else { continue };
        let has = |x: &str| z.entries.iter().any(|e| e.name == x);
        if has("META-INF/neoforge.mods.toml") {
            n[0] += 1;
        } else if has("META-INF/mods.toml") || has("mcmod.info") {
            n[1] += 1;
        } else if has("fabric.mod.json") {
            n[2] += 1;
        }
        if let Some(v) = version_in(&p.file_name().unwrap_or_default().to_string_lossy()).filter(|v| (7..=21).contains(&crate::server::mc_minor(v)) || crate::server::mc_minor(v) >= 26) {
            *vers.entry(v).or_default() += 1;
        }
    }
    let top = n.iter().max().copied().filter(|m| *m > 0)?;
    let loader = ["neoforge", "forge", "fabric"][n.iter().position(|x| *x == top)?];
    let mc = if mc_set.is_empty() { vers.into_iter().filter(|x| x.1 >= 2).max_by_key(|x| x.1)?.0 } else { mc_set.to_string() };
    Some((loader.into(), mc, String::new()))
}

/// The "Add missing mod loader" button. Some(what) when an install was started or wasn't
/// needed, None when only the user can say which loader it is.
pub fn add_missing_loader(server: &Arc<Server>) -> Result<Option<(bool, String)>, String> {
    if server.is_running() {
        return Err("Stop the server first.".into());
    }
    let dir = server.dir();
    if let Some(af) = find_args_file(&dir).filter(|af| crate::doctor::missing_libraries(&dir, af).is_empty()) {
        let what = af.split('/').skip(3).take(2).collect::<Vec<_>>().join(" ");
        {
            let mut p = server.profile.lock().unwrap();
            p.set("launch_type", "auto");
            p.set("jar", "");
            p.set("loader", if af.contains("neoforged") { "neoforge" } else { "forge" });
            if let Some(v) = args_file_version(&af) {
                p.set("mc_version", v);
            }
        }
        server.save_profile();
        return Ok(Some((false, format!("The mod loader is there ({}). The server is set to start with it.", what))));
    }
    let Some((l, mc, lv)) = loader_wanted(&dir, &server.mc_version()) else { return Ok(None) };
    let msg = format!("Installing {} {} for Minecraft {}. Watch the Console.", l, lv, mc).replace("  ", " ");
    install(server.clone(), l, mc, lv);
    Ok(Some((true, msg)))
}

/// Look at a server folder and guess jar/version/loader.
pub fn detect_server(dir: &Path) -> Json {
    let mut out = Json::obj();
    let mut best: Option<(i32, String, Json)> = None;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.to_lowercase().ends_with(".jar") || !p.is_file() {
                continue;
            }
            let c = classify_jar(&p);
            if !c.bool_or("runnable", false) {
                continue;
            }
            let score = match c.str_or("kind", "") .as_str() {
                "forge" | "neoforge" | "fabric" | "quilt" => 5,
                "paper" | "purpur" | "spigot" | "folia" => 4,
                "vanilla" => 2,
                _ => 1,
            };
            if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                best = Some((score, n, c));
            }
        }
    }
    if let Some((_, n, c)) = &best {
        out.set("jar", n.as_str());
        out.set("loader", loader_of_kind(&c.str_or("kind", "")));
        if let Some(v) = c.get("mc_version").and_then(|v| v.as_str()) {
            out.set("mc_version", v);
        }
    }
    if let Some(af) = find_args_file(dir) {
        out.set("args_file", af.as_str());
        out.set("loader", if af.contains("neoforged") { "neoforge" } else { "forge" });
        if out.get("mc_version").is_none() {
            if let Some(v) = args_file_version(&af) {
                out.set("mc_version", v);
            }
        }
    }
    // Modpack files are the most reliable source for the version (not mod file names).
    if let Some(m) = modpack_info(dir) {
        out.set("mc_version", m.str_or("mc_version", ""));
        if out.get("loader").is_none() {
            out.set("loader", m.str_or("loader", ""));
        }
        out.set("modpack", m);
    }
    if out.get("mc_version").is_none() {
        // vanilla 1.18+ keeps the real jar under versions/<ver>/
        if let Ok(rd) = std::fs::read_dir(dir.join("versions")) {
            for e in rd.flatten() {
                if let Some(v) = version_in(&e.file_name().to_string_lossy()) {
                    out.set("mc_version", v);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- downloads
/// Paper and others want to know which program is asking and where to find its makers.
pub const UA: &str = concat!("ServerSmithy/", env!("CARGO_PKG_VERSION"), " (https://github.com/noahhuston87-rgb/Server-smithy)");

pub fn http_get(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(p) = dest.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--retry", "2", "-A", UA, "-o"]).arg(dest).arg(url);
    hide_window(&mut c);
    let o = c.output().map_err(|e| format!("Could not run curl ({}). Windows 10/11 includes curl.exe.", e))?;
    if !o.status.success() {
        let _ = std::fs::remove_file(dest);
        return Err(format!("Download failed: {} ({})", url, String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(())
}

pub fn http_json(url: &str, tmp_dir: &Path) -> Result<Json, String> {
    let tmp = tmp_dir.join(format!(".dl-{}.json", util::now_ms()));
    http_get(url, &tmp)?;
    let t = util::read_string(&tmp).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp);
    Json::parse(&t).map_err(|e| format!("Bad reply from {}: {}", url, e))
}

fn vanilla_url(mc: &str, tmp: &Path) -> Result<String, String> {
    let m = http_json("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", tmp)?;
    let mc = if mc.is_empty() || mc == "latest" { m.get("latest").map(|l| l.str_or("release", "")).unwrap_or_default() } else { mc.to_string() };
    let url = m
        .get("versions")
        .and_then(|v| v.as_arr())
        .and_then(|a| a.iter().find(|v| v.str_or("id", "") == mc))
        .map(|v| v.str_or("url", ""))
        .ok_or(format!("Minecraft version {} not found", mc))?;
    let v = http_json(&url, tmp)?;
    v.get("downloads").and_then(|d| d.get("server")).map(|s| s.str_or("url", "")).filter(|u| !u.is_empty()).ok_or(format!("{} has no server download", mc))
}

/// Install a loader into the server folder (runs in the background, output to console).
pub fn install(server: Arc<Server>, loader: String, mc: String, lver: String) {
    {
        let mut rt = server.rt.lock().unwrap();
        if matches!(rt.status, Status::Starting | Status::Running | Status::Stopping | Status::Installing) {
            drop(rt);
            server.note("Stop the server before installing.");
            return;
        }
        rt.status = Status::Installing;
    }
    std::thread::spawn(move || {
        let r = do_install(&server, &loader, &mc, &lver);
        match r {
            Ok(msg) => server.note(&msg),
            Err(e) => server.note(&format!("Install failed: {}", e)),
        }
        server.rt.lock().unwrap().status = Status::Stopped;
    });
}

pub fn java_path(server: &Server) -> String {
    let j = java_of(server);
    if j == "java" { String::new() } else { j }
}
fn java_of(server: &Server) -> String {
    resolve_java(&server.p().str_or("java", "auto"), &server.mc_version())
}

/// "auto" (or empty) picks an installed Java that matches the Minecraft version.
pub fn resolve_java(setting: &str, mc: &str) -> String {
    let s = setting.trim();
    if !s.is_empty() && !s.eq_ignore_ascii_case("auto") {
        return s.to_string();
    }
    let need = if mc.is_empty() { 17 } else { java_needed(mc) } as i64;
    let all = find_javas();
    let pick = all
        .iter()
        .find(|j| j.i64_or("major", 0) == need)
        .or_else(|| {
            // Newest Java that still works: same or higher, but Java 8-era packs need exactly 8.
            if need == 8 { None } else { all.iter().filter(|j| j.i64_or("major", 0) >= need).min_by_key(|j| j.i64_or("major", 0)) }
        })
        .map(|j| j.str_or("path", "java"));
    pick.unwrap_or_else(|| "java".into())
}

fn run_logged(server: &Arc<Server>, mut c: Command) -> Result<(), String> {
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut c);
    let mut ch = c.spawn().map_err(|e| format!("could not start: {}", e))?;
    let out = ch.stdout.take().unwrap();
    let err = ch.stderr.take().unwrap();
    let s2 = server.clone();
    let t = std::thread::spawn(move || {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            s2.push_line(l);
        }
    });
    for l in BufReader::new(out).lines().map_while(Result::ok) {
        server.push_line(l);
    }
    let _ = t.join();
    let st = ch.wait().map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err(format!("installer exited with {}", st)) }
}

pub fn do_install(server: &Arc<Server>, loader: &str, mc: &str, lver: &str) -> Result<String, String> {
    let dir = server.dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let loader = loader.to_lowercase();
    server.note(&format!("Installing {} {} {}...", loader, mc, lver));
    let jar_name;
    crate::doctor::ensure_java(server, mc)?;
    // No loader version chosen: the newest finished one
    let newest;
    let lver = if lver.is_empty() && (loader == "forge" || loader == "neoforge") {
        let v = crate::newsrv::loader_versions(&loader, mc)?;
        let l: Vec<String> = v.as_arr().map(|a| a.iter().filter_map(|x| x.as_str().map(|t| t.to_string())).collect()).unwrap_or_default();
        newest = l.iter().find(|x| !x.contains("beta") && !x.contains("alpha")).or(l.first()).cloned().ok_or(format!("There is no {} for Minecraft {} yet", loader, mc))?;
        newest.as_str()
    } else {
        lver
    };
    match loader.as_str() {
        "vanilla" => {
            let url = vanilla_url(mc, &dir)?;
            jar_name = format!("minecraft_server.{}.jar", mc);
            server.note(&format!("Downloading {}", url));
            http_get(&url, &dir.join(&jar_name))?;
        }
        "paper" | "purpur" => {
            let url = if loader == "paper" {
                let b = http_json(&format!("https://fill.papermc.io/v3/projects/paper/versions/{}/builds", mc), &dir)?;
                let all = b.as_arr().ok_or("no Paper builds for that version")?;
                // Newest first; a stable one if there is any
                let pick = all.iter().find(|x| x.str_or("channel", "") == "STABLE").or(all.first()).ok_or("Paper has no build for that Minecraft version yet")?;
                if pick.str_or("channel", "") != "STABLE" {
                    server.note(&format!("Paper only has a {} build for {} so far. Keep backups.", pick.str_or("channel", "test").to_lowercase(), mc));
                }
                let u = pick.get("downloads").and_then(|d| d.get("server:default")).map(|a| a.str_or("url", "")).unwrap_or_default();
                if !u.starts_with("https://") {
                    return Err("Paper has no download for that version".into());
                }
                u
            } else {
                format!("https://api.purpurmc.org/v2/purpur/{}/latest/download", mc)
            };
            jar_name = format!("{}-{}.jar", loader, mc);
            server.note(&format!("Downloading {}", url));
            http_get(&url, &dir.join(&jar_name))?;
        }
        "fabric" => {
            let lv = if lver.is_empty() {
                let l = http_json("https://meta.fabricmc.net/v2/versions/loader", &dir)?;
                l.as_arr().and_then(|a| a.iter().find(|x| x.bool_or("stable", false))).map(|x| x.str_or("version", "")).unwrap_or_default()
            } else {
                lver.to_string()
            };
            let inst = http_json("https://meta.fabricmc.net/v2/versions/installer", &dir)?;
            let iv = inst.as_arr().and_then(|a| a.first()).map(|x| x.str_or("version", "1.0.1")).unwrap_or("1.0.1".into());
            let url = format!("https://meta.fabricmc.net/v2/versions/loader/{}/{}/{}/server/jar", mc, lv, iv);
            jar_name = format!("fabric-server-mc.{}-loader.{}.jar", mc, lv);
            server.note(&format!("Downloading {}", url));
            http_get(&url, &dir.join(&jar_name))?;
        }
        "forge" | "neoforge" => {
            let (url, file) = if loader == "forge" {
                let full = if lver.starts_with(mc) { lver.to_string() } else { format!("{}-{}", mc, lver) };
                (
                    format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{0}/forge-{0}-installer.jar", full),
                    format!("forge-{}-installer.jar", full),
                )
            } else {
                (
                    format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{0}/neoforge-{0}-installer.jar", lver),
                    format!("neoforge-{}-installer.jar", lver),
                )
            };
            server.note(&format!("Downloading {}", url));
            let inst = dir.join(&file);
            http_get(&url, &inst)?;
            run_installer(server, &inst)?;
            jar_name = String::new();
        }
        other => return Err(format!("Unknown loader '{}'", other)),
    }
    // refresh detection
    let det = detect_server(&dir);
    {
        let mut p = server.profile.lock().unwrap();
        let jar = if jar_name.is_empty() { det.str_or("jar", "") } else { jar_name.clone() };
        p.set("jar", jar);
        p.set("launch_type", "auto");
        if !mc.is_empty() {
            p.set("mc_version", mc);
        }
        p.set("loader", if loader == "paper" || loader == "purpur" { "plugins".to_string() } else { loader.clone() });
    }
    server.save_profile();
    Ok(format!("Installed {}. You can start the server now.", loader))
}

pub fn run_installer(server: &Arc<Server>, inst: &Path) -> Result<(), String> {
    server.note("Running the installer (this can take a few minutes)...");
    let mut c = Command::new(java_of(server));
    c.arg("-jar").arg(inst).arg("--installServer").current_dir(server.dir());
    run_logged(server, c)?;
    let _ = std::fs::remove_file(inst);
    let _ = std::fs::remove_file(server.dir().join(format!("{}.log", inst.file_name().unwrap().to_string_lossy())));
    Ok(())
}

// ---------------------------------------------------------------- java
pub fn java_version(path: &str) -> Option<String> {
    let mut c = Command::new(path);
    c.arg("-version");
    hide_window(&mut c);
    let o = c.output().ok()?;
    let t = String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
    let line = t.lines().find(|l| l.contains("version"))?;
    let v = line.split('"').nth(1)?.to_string();
    Some(v)
}

pub fn java_major(v: &str) -> u32 {
    let mut it = v.split(['.', '_', '-', '+']);
    let a: u32 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    if a == 1 { it.next().and_then(|x| x.parse().ok()).unwrap_or(8) } else { a }
}

pub fn java_needed(mc: &str) -> u32 {
    let minor = crate::server::mc_minor(mc);
    let patch: u32 = mc.split('.').nth(2).and_then(|p| p.parse().ok()).unwrap_or(0);
    if minor >= 26 { 25 } else if minor <= 16 { 8 } else if minor == 17 { 16 } else if minor < 20 || (minor == 20 && patch <= 4) { 17 } else { 21 }
}

pub fn find_javas() -> Vec<Json> {
    let mut cands: Vec<PathBuf> = Vec::new();
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Ok(p) = std::env::var(var) {
            for v in ["Java", "Eclipse Adoptium", "Microsoft", "Zulu", "BellSoft", "Amazon Corretto", "Semeru", "AdoptOpenJDK"] {
                roots.push(PathBuf::from(&p).join(v));
            }
        }
    }
    if let Ok(h) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let h = PathBuf::from(h);
        roots.push(h.join("curseforge").join("minecraft").join("Install").join("runtime"));
        roots.push(h.join(".jdks"));
    }
    roots.push(PathBuf::from("/usr/lib/jvm"));
    // Javas downloaded by the old Server Smithy, and next to this program.
    roots.push(crate::app::default_home().join("java"));
    if let Some(a) = crate::doctor::app() {
        roots.push(a.home.join("java"));
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        roots.push(d.join("java"));
    }
    for r in roots {
        if let Ok(rd) = std::fs::read_dir(&r) {
            for e in rd.flatten() {
                let p = e.path();
                for sub in ["bin", "jre/bin"] {
                    let j = p.join(sub).join(exe);
                    if j.exists() {
                        cands.push(j);
                    }
                }
                // runtime/<name>/<platform>/<name>/bin/java.exe (Mojang/CurseForge runtimes)
                if let Ok(rd2) = std::fs::read_dir(&p) {
                    for e2 in rd2.flatten() {
                        let j = e2.path().join(e.file_name()).join("bin").join(exe);
                        if j.exists() {
                            cands.push(j);
                        }
                    }
                }
            }
        }
    }
    let mut out = vec![];
    let mut seen = vec![];
    if let Some(v) = java_version("java") {
        out.push(Json::obj().with("path", "java").with("version", v.clone()).with("major", java_major(&v) as i64).with("label", format!("java on PATH ({})", v)));
    }
    for c in cands {
        let s = c.to_string_lossy().into_owned();
        if seen.contains(&s) {
            continue;
        }
        seen.push(s.clone());
        if let Some(v) = java_version(&s) {
            out.push(Json::obj().with("path", s.clone()).with("version", v.clone()).with("major", java_major(&v) as i64).with("label", format!("Java {} — {}", v, s)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_loader() {
        let d = std::env::temp_dir().join(format!("smithy-loader-{}", util::now_ms()));
        let w = |t: &str| { let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("mods")).unwrap(); if !t.is_empty() { std::fs::write(d.join("startserver.bat"), t).unwrap(); } };
        let is = |l: &str, m: &str, v: &str| Some((l.to_string(), m.to_string(), v.to_string()));
        w("@echo off\r\nset NEOFORGE_VERSION=21.1.268\r\nset INSTALLER=\"%~dp0neoforge-%NEOFORGE_VERSION%-installer.jar\"");
        assert_eq!(loader_wanted(&d, "1.268"), is("neoforge", "1.21.1", "21.1.268"));
        w("java @user_jvm_args.txt @libraries/net/minecraftforge/forge/1.20.1-47.4.0/win_args.txt %*");
        assert_eq!(loader_wanted(&d, ""), is("forge", "1.20.1", "47.4.0"));
        w("java -jar forge-1.18.2-40.3.12-installer.jar --installServer");
        assert_eq!(loader_wanted(&d, ""), is("forge", "1.18.2", "40.3.12"));
        w("java -jar server.jar");
        assert_eq!(loader_wanted(&d, "1.20.1"), None);
        for i in 0..3 {
            let mut z = crate::zip::ZipWriter::create(&d.join("mods").join(format!("mod{}-fabric-1.20.1-2.0.jar", i))).unwrap();
            z.add_bytes("fabric.mod.json", b"{}", 0).unwrap();
            z.finish().unwrap();
        }
        assert_eq!(loader_wanted(&d, ""), is("fabric", "1.20.1", ""));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn neoforge_versions() {
        let f = |v: &str| args_file_version(&format!("libraries/net/neoforged/neoforge/{}/win_args.txt", v));
        assert_eq!(f("21.1.268").as_deref(), Some("1.21.1"));
        assert_eq!(f("21.0.10-beta").as_deref(), Some("1.21"));
        assert_eq!(f("20.4.237").as_deref(), Some("1.20.4"));
        assert_eq!(args_file_version("libraries/net/minecraftforge/forge/1.20.1-47.4.0/win_args.txt").as_deref(), Some("1.20.1"));
        assert_eq!(args_file_version("libraries/net/neoforged/forge/1.20.1-47.1.106/win_args.txt").as_deref(), Some("1.20.1"));
        assert_eq!(version_in("neoforge-21.1.268"), None);
        assert_eq!(version_in("paper-1.21.4-123.jar").as_deref(), Some("1.21.4"));
    }
    #[test]
    fn versions() {
        assert_eq!(version_in("forge-1.20.1-47.2.0.jar").as_deref(), Some("1.20.1"));
        assert_eq!(version_in("minecraft_server.1.12.2.jar").as_deref(), Some("1.12.2"));
        assert_eq!(version_in("paper-1.21-130.jar").as_deref(), Some("1.21"));
        assert_eq!(java_major("1.8.0_392"), 8);
        assert_eq!(java_major("21.0.2"), 21);
        assert_eq!(java_needed("1.12.2"), 8);
        assert_eq!(java_needed("1.20.1"), 17);
        assert_eq!(java_needed("1.21.1"), 21);
        assert_eq!(java_needed("26.4.1"), 25);
        assert_eq!(version_in("minecraft_server.26.4.1.jar").as_deref(), Some("26.4.1"));
        assert_eq!(version_in("fabric-server-mc.26.1-loader.0.20.1.jar").as_deref(), Some("26.1"));
        assert_eq!(version_in("forge-1.12.2-14.23.5.jar").as_deref(), Some("1.12.2"));
        assert_eq!(version_in("neoforge-26.4.1.5.jar").as_deref(), Some("26.4.1"));
    }
}
