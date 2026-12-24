//! Self-repair: checks a server before it starts and fixes common problems by itself.
//!
//! Before every start:
//!   * the launch files are there (server jar, or Forge/NeoForge and all its libraries);
//!     if not, the mod loader is reinstalled and the server starts when that's done
//!   * the right Java is installed; if not, it's downloaded and the server starts after
//!   * broken (empty / half-downloaded) mod jars are moved to `broken-mods`
//!   * client-only mods (shaders, minimaps' render parts, menus, loading screens...) are
//!     moved to `client-only`, read from each mod's own info file plus a known list
//!   * two copies of the same mod: the older one is moved to `duplicate-mods`
//!   * nothing else is running on the port
//!
//! After a crash during startup, the crash report is read: mods that tried to load
//! client-only game code are moved to `client-only`, broken jars to `broken-mods`,
//! and the server is started again. Nothing is ever deleted, and a mod the user puts
//! back by hand is left alone from then on.

use crate::app::App;
use crate::json::Json;
use crate::server::{Server, Status};
use crate::util;
use crate::zip::ZipReader;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

static APP: OnceLock<Arc<App>> = OnceLock::new();
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn init(app: &Arc<App>) {
    let _ = APP.set(app.clone());
}

pub fn app() -> Option<&'static Arc<App>> {
    APP.get()
}

pub fn enabled(s: &Server) -> bool {
    s.p().bool_or("self_repair", true)
}

fn say(s: &Server, m: &str) {
    s.note(&format!("[Self-check] {}", m));
}

// ---------------------------------------------------------------- shared ports
/// Servers may share a port; only one of them can be up at a time.
pub fn claim_port(s: &Arc<Server>) -> Result<(), String> {
    let Some(app) = app() else { return Ok(()) };
    let mine = s.all_ports();
    for o in app.list() {
        if o.id == s.id {
            continue;
        }
        let Some(port) = crate::games::clash(&mine, &o.all_ports()) else { continue };
        if o.is_running() || o.status() == Status::Installing && o.is_mc() {
            return Err(format!(
                "Port {} is being used by \"{}\" right now. Servers that share a port take turns - stop \"{}\" first, or give this server its own ports.",
                port,
                o.name(),
                o.name()
            ));
        }
        let was_sleeping = {
            let mut rt = o.rt.lock().unwrap();
            let w = rt.sleeping;
            rt.sleeping = false;
            w
        };
        if was_sleeping {
            o.note(&format!("Stopped sleeping: \"{}\" is starting on the same port ({}).", s.name(), port));
            std::thread::sleep(std::time::Duration::from_millis(700));
        }
    }
    Ok(())
}

/// Checks before starting a game other than Minecraft.
pub fn preflight_game(s: &Arc<Server>) -> Result<(), String> {
    claim_port(s)?;
    if !s.dir().is_dir() {
        return Err(format!("The server folder is missing: {}", s.dir().display()));
    }
    for p in s.all_ports() {
        let udp = p.proto != "tcp" && !crate::sys::udp_free(p.port);
        let tcp = p.proto != "udp" && !crate::sys::port_free(p.port);
        if udp || tcp {
            return Err(format!("Port {} ({}) is already in use by another program - maybe a copy of this server that didn't close. Close it, or change the port on the Launch tab.", p.port, p.name));
        }
    }
    Ok(())
}

/// What a Windows exit code means, in plain words.
pub fn exit_meaning(c: i32) -> Option<&'static str> {
    Some(match c as u32 {
        0xC000_0135 => "Windows says a system file is missing. This usually means the Microsoft Visual C++ or DirectX runtime isn't installed on this PC.",
        0xC000_007B => "The server program and a system file don't match (32/64-bit). Installing the Microsoft Visual C++ Redistributable (x64 and x86) usually fixes this.",
        0xC000_0005 => "The server crashed (access violation). If you added mods, turn them off and try again; otherwise press Update / repair on the Ports & Launch tab.",
        0xC000_0409 => "The server stopped itself after an internal error. Turn off mods and check the settings, or press Update / repair on the Ports & Launch tab.",
        0xC000_013A => "The server was closed (Ctrl+C or its window was closed).",
        _ => return None,
    })
}

/// A game server couldn't start because Windows parts are missing: get Microsoft's own installers,
/// check they're really Microsoft's, run them (Windows asks for permission), and start again.
/// Tried once per server. True when it took over.
pub fn install_parts(s: &Arc<Server>) -> bool {
    if !cfg!(windows) || !enabled(s) || s.p().bool_or("parts_tried", false) {
        return false;
    }
    s.profile.lock().unwrap().set("parts_tried", true);
    s.save_profile();
    let s = s.clone();
    s.rt.lock().unwrap().status = crate::server::Status::Installing;
    std::thread::spawn(move || {
        let r = parts(&s);
        s.clear_progress();
        s.rt.lock().unwrap().status = crate::server::Status::Stopped;
        match r {
            Ok(()) => {
                say(&s, "Installed the missing Windows parts. Starting the server again.");
                if let Err(e) = s.start() {
                    s.note(&format!("Couldn't start: {}", e));
                }
            }
            Err(e) => say(&s, &format!("{} You can install them yourself: the Visual C++ runtime is at https://aka.ms/vs/17/release/vc_redist.x64.exe, and the DirectX one is \"DirectX End-User Runtimes (June 2010)\" on microsoft.com.", e)),
        }
    });
    true
}

fn parts(s: &Arc<Server>) -> Result<(), String> {
    // (file, address, how to install it quietly)
    const PARTS: &[(&str, &str, &str)] = &[
        ("vc14x64.exe", "https://aka.ms/vs/17/release/vc_redist.x64.exe", "/install /quiet /norestart"),
        ("vc14x86.exe", "https://aka.ms/vs/17/release/vc_redist.x86.exe", "/install /quiet /norestart"),
        ("vc10x64.exe", "https://download.microsoft.com/download/1/6/5/165255E7-1014-4D0A-B094-B6A430A6BFFC/vcredist_x64.exe", "/q /norestart"),
        ("vc10x86.exe", "https://download.microsoft.com/download/1/6/5/165255E7-1014-4D0A-B094-B6A430A6BFFC/vcredist_x86.exe", "/q /norestart"),
        ("vc12x64.exe", "https://download.microsoft.com/download/1/6/B/16B06F60-3B20-4FF2-B699-5E9B7962F9AE/VSU_4/vcredist_x64.exe", "/install /quiet /norestart"),
        ("vc13x64.exe", "https://aka.ms/highdpimfc2013x64enu", "/install /quiet /norestart"),
        ("xna40.msi", "https://download.microsoft.com/download/5/3/A/53A804C8-EC78-43CD-A0F0-2FB4D45603D3/xnafx40_redist.msi", "/quiet /norestart"),
        ("directx.exe", "https://download.microsoft.com/download/8/4/A/84A35BF1-DAFE-4AE8-82AF-AD2AE20B6B14/directx_Jun2010_redist.exe", ""),
    ];
    say(s, "Getting the Visual C++ and DirectX runtimes from Microsoft. Windows will ask for permission to install them.");
    let dir = std::env::temp_dir().join(format!("smithy-parts-{}", util::now_ms()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ps = |t: String| {
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", &t]);
        crate::server::hide_window(&mut c);
        c.output()
    };
    let d = dir.display();
    let mut lines = String::from("@echo off\r\n");
    let mut got = 0;
    // XNA is only for games made with it
    let xna = s.p().str_or("game", "").starts_with("terraria");
    for (i, (name, url, how)) in PARTS.iter().enumerate().filter(|(_, p)| xna || p.0 != "xna40.msi") {
        s.set_progress("Getting the missing Windows parts from Microsoft", i as f32 / PARTS.len() as f32);
        let f = dir.join(name);
        if let Err(e) = crate::jars::http_get(url, &f) {
            say(s, &e);
            continue;
        }
        let o = ps(format!("$s = Get-AuthenticodeSignature -LiteralPath '{}'; if ($s.Status -eq 'Valid' -and $s.SignerCertificate.Subject -match 'O=Microsoft Corporation') {{ exit 0 }} else {{ exit 5 }}", f.display())).map_err(|e| e.to_string())?;
        if !o.status.success() {
            say(s, &format!("{} isn't signed by Microsoft, so it was left out.", name));
            continue;
        }
        got += 1;
        if *name == "directx.exe" {
            lines.push_str(&format!("\"{d}\\directx.exe\" /Q /T:\"{d}\\dx\"\r\n\"{d}\\dx\\DXSETUP.exe\" /silent\r\n"));
        } else if name.ends_with(".msi") {
            lines.push_str(&format!("msiexec /i \"{d}\\{name}\" {how}\r\n"));
        } else {
            lines.push_str(&format!("\"{d}\\{name}\" {how}\r\n"));
        }
    }
    if got == 0 {
        return Err("Couldn't get the missing Windows parts from Microsoft.".into());
    }
    let bat = dir.join("install.cmd");
    lines.push_str("exit /b 0\r\n");
    std::fs::write(&bat, &lines).map_err(|e| e.to_string())?;
    s.set_progress("Installing the missing Windows parts", -1.0);
    let o = ps(format!("$p = Start-Process -FilePath '{}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode", bat.display().to_string().replace('\'', "''"))).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dir);
    if o.status.success() { Ok(()) } else { Err("The missing Windows parts weren't installed (Windows needs your permission for that).".into()) }
}

// ---------------------------------------------------------------- mod info
#[derive(Clone, Default)]
struct ModInfo {
    /// What the file itself is, not what it mentions.
    ids: Vec<String>,
    /// Mods it can't run without on a server.
    needs: Vec<String>,
    client_only: Option<String>, // reason
    broken: bool,
}

/// Mods that only change what the player sees or hears. Server packs often ship them by mistake.
const CLIENT_ONLY: &[&str] = &[
    "oculus", "iris", "sodium", "embeddium", "rubidium", "magnesium", "optifine", "optifabric", "sodiumextra", "sodium_extra",
    "rubidium_extra", "embeddiumplus", "embeddium_extra", "reeses_sodium_options", "sodiumoptionsapi", "sodiumdynamiclights", "indium",
    "entityculling", "entity_texture_features", "entity_model_features", "cullleaves", "continuity", "lambdynlights", "dynamiclights",
    "dynamiclightsreforged", "notenoughanimations", "skinlayers3d", "fancymenu", "drippyloadingscreen", "custommainmenu", "betterf3",
    "controlling", "mousetweaks", "ambientsounds", "soundphysics", "sound_physics_remastered", "presencefootsteps", "legendarytooltips",
    "equipmentcompare", "toastcontrol", "chat_heads", "blur", "catalogue", "rrls", "betterthirdperson", "shouldersurfing",
    "firstperson", "firstpersonmod", "citresewn", "colorwheel", "colorwheel_patcher", "fpsreducer", "betterfpsdist", "enhancedvisuals",
    "torohealth", "neat", "clienttweaks", "smoothswapping", "itemborders", "visuality", "effectual", "particular", "betterbiomeblend",
    "betterclouds", "chunkanimator", "fallingleaves", "immediatelyfast", "euphoria_patcher", "resourcepackoverrides", "packmenu",
    "defaultoptions", "loadingscreens", "mainmenucredits", "textrues_embeddium_options", "zoomify", "okzoomer", "wi_zoom", "logical_zoom",
    "inventoryhud", "appleskin_client", "betteradvancements", "justzoom", "torchmaster_client", "panorama", "seamless_loading_screen",
    "konkrete", "loadmyresources", "screenshot_viewer", "auroras", "blockrunner", "sounds", "extrasounds", "dripsounds", "dynamicsurroundings",
    "dsurround", "creativecore_client", "imblocker", "modmenu", "pickupnotifier", "bettermodsbutton", "nofog", "clearwater",
];

fn known_client_only(id_or_file: &str) -> bool {
    let l = id_or_file.to_lowercase();
    CLIENT_ONLY.iter().any(|c| l == *c)
}

/// First chunk of a file name, like "oculus" from "oculus-mc1.20.1-1.6.9.jar".
fn file_stem_key(file: &str) -> String {
    let l = file.to_lowercase();
    let base = l.trim_end_matches(".disabled").trim_end_matches(".jar");
    let mut out = String::new();
    for part in base.split(['-', '+', ' ']) {
        if part.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true) || part.starts_with("mc1") || part == "forge" || part == "fabric" || part == "neoforge" {
            break;
        }
        if !out.is_empty() {
            out.push('_');
        }
        out.push_str(part);
    }
    out
}

/// The parts of a mods.toml that matter: (own ids, needed mods, client-only).
/// A file also lists mods it works with, needs or clashes with; those are not the mod itself.
fn read_toml(text: &str) -> (Vec<String>, Vec<String>, bool) {
    // "value" # comment
    fn val(v: &str) -> String {
        let v = v.trim();
        match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or("").to_string(),
            _ => v.split('#').next().unwrap_or("").trim().to_string(),
        }
    }
    let (mut ids, mut needs, mut client) = (vec![], vec![], false);
    let mut section = String::new();
    // The dependency being read: id, required, side
    let mut dep: (String, bool, String) = Default::default();
    fn close(d: &mut (String, bool, String), needs: &mut Vec<String>) {
        let (id, req, side) = std::mem::take(d);
        if req && side != "client" && !id.is_empty() && !["minecraft", "forge", "neoforge", "java", "javafml"].contains(&id.as_str()) {
            needs.push(id);
        }
    }
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            close(&mut dep, &mut needs);
            section = l.trim_start_matches('[').split(']').next().unwrap_or("").trim().to_lowercase();
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim(), val(v));
        if k == "clientSideOnly" && v == "true" && (section.is_empty() || section == "mods") {
            client = true;
        } else if (section == "mods" || section.is_empty()) && k == "modId" {
            ids.push(v);
        } else if section.starts_with("dependencies") {
            match k {
                "modId" => dep.0 = v.to_lowercase(),
                "mandatory" => dep.1 = v == "true",
                "type" => dep.1 = v.eq_ignore_ascii_case("required"),
                "side" => dep.2 = v.to_lowercase(),
                _ => {}
            }
        }
    }
    close(&mut dep, &mut needs);
    (ids, needs, client)
}

fn read_mod(path: &Path) -> ModInfo {
    let mut info = ModInfo::default();
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut z = match ZipReader::open(path) {
        Ok(z) if len > 0 => z,
        _ => {
            info.broken = true;
            return info;
        }
    };
    // Fabric / Quilt
    if let Some(t) = z.read_name("fabric.mod.json").and_then(|b| String::from_utf8(b).ok()).and_then(|t| Json::parse(&t).ok()) {
        info.ids.push(t.str_or("id", ""));
        if let Some(Json::Obj(d)) = t.get("depends") {
            info.needs.extend(d.iter().map(|(k, _)| k.to_lowercase()).filter(|k| !["minecraft", "java", "fabricloader", "fabric", "fabric-api"].contains(&k.as_str()) && !k.starts_with("fabric-")));
        }
        if t.str_or("environment", "*") == "client" {
            info.client_only = Some("its info file says it's client-only (environment: client)".into());
        }
    }
    if let Some(t) = z.read_name("quilt.mod.json").and_then(|b| String::from_utf8(b).ok()).and_then(|t| Json::parse(&t).ok()) {
        if let Some(q) = t.get("quilt_loader") {
            info.ids.push(q.str_or("id", ""));
        }
        if t.get("minecraft").map(|m| m.str_or("environment", "*")).as_deref() == Some("client") {
            info.client_only = Some("its info file says it's client-only".into());
        }
    }
    // Forge / NeoForge
    for f in ["META-INF/mods.toml", "META-INF/neoforge.mods.toml"] {
        if let Some(t) = z.read_name(f).and_then(|b| String::from_utf8(b).ok()) {
            let (ids, needs, client) = read_toml(&t);
            info.ids.extend(ids);
            info.needs.extend(needs);
            if client {
                info.client_only = Some("its info file says it's client-only (clientSideOnly)".into());
            }
        }
    }
    // Forge 1.12 and older
    if info.ids.is_empty() {
        if let Some(t) = z.read_name("mcmod.info").and_then(|b| String::from_utf8(b).ok()) {
            let txt = t.replace(['\n', '\r'], " ");
            let mut rest = txt.as_str();
            while let Some(i) = rest.find("\"modid\"") {
                rest = &rest[i + 7..];
                if let Some(q1) = rest.find('"') {
                    let r2 = &rest[q1 + 1..];
                    if let Some(q2) = r2.find('"') {
                        info.ids.push(r2[..q2].to_string());
                        rest = &r2[q2..];
                    }
                }
            }
        }
    }
    info.ids.retain(|i| !i.is_empty());
    if info.client_only.is_none() {
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        if info.ids.iter().any(|i| known_client_only(i)) || info.ids.is_empty() && known_client_only(&file_stem_key(&file)) {
            info.client_only = Some("it's a known client-only mod (graphics, menus, sounds or HUD)".into());
        }
    }
    info
}

/// Mod scan results are cached by file name + size + time, so big packs stay quick.
fn scan_mods(s: &Server) -> Vec<(PathBuf, ModInfo)> {
    let dir = s.dir().join("mods");
    let cache_path = s.root.join("smithy-modscan.json");
    let cache = util::read_string(&cache_path).and_then(|t| Json::parse(&t).ok()).unwrap_or_else(Json::obj);
    let mut new_cache = Json::obj();
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(&dir) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        let f = e.file_name().to_string_lossy().into_owned();
        if !f.to_lowercase().ends_with(".jar") || !p.is_file() {
            continue;
        }
        let sig = format!("2|{}|{}", e.metadata().map(|m| m.len()).unwrap_or(0), util::mtime_secs(&p));
        let info = match cache.get(&f).filter(|c| c.str_or("sig", "") == sig) {
            Some(c) => ModInfo {
                ids: c.get("ids").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
                needs: c.get("needs").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
                client_only: c.get("client").and_then(|x| x.as_str()).map(|x| x.to_string()),
                broken: c.bool_or("broken", false),
            },
            None => read_mod(&p),
        };
        let mut c = Json::obj().with("sig", sig).with("ids", Json::Arr(info.ids.iter().map(|i| Json::from(i.as_str())).collect())).with("needs", Json::Arr(info.needs.iter().map(|i| Json::from(i.as_str())).collect())).with("broken", info.broken);
        if let Some(r) = &info.client_only {
            c.set("client", r.as_str());
        }
        new_cache.set(&f, c);
        out.push((p, info));
    }
    let _ = util::write_atomic(&cache_path, new_cache.pretty().as_bytes());
    out
}

/// Files the user moved back into mods/ after we moved them out: never touch them again.
fn kept_by_user(s: &Server) -> Vec<String> {
    s.p().get("mods_keep").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_lowercase())).collect()).unwrap_or_default()
}

fn moved_before(s: &Server) -> Vec<String> {
    s.p().get("mods_auto_moved").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_lowercase())).collect()).unwrap_or_default()
}

fn remember(s: &Server, key: &str, file: &str) {
    let mut p = s.profile.lock().unwrap();
    let mut list = p.get(key).and_then(|a| a.as_arr()).cloned().unwrap_or_default();
    if !list.iter().any(|x| x.as_str().map(|v| v.eq_ignore_ascii_case(file)).unwrap_or(false)) {
        list.push(Json::from(file));
    }
    p.set(key, Json::Arr(list));
}

/// Move a mod out of mods/ into a sibling folder (never deleted). Returns true if moved.
fn move_mod(s: &Server, path: &Path, folder: &str, why: &str) -> bool {
    let f = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let dest_dir = s.dir().join(folder);
    let _ = std::fs::create_dir_all(&dest_dir);
    let readme = dest_dir.join("README - Server Smithy.txt");
    if !readme.exists() {
        let _ = std::fs::write(
            &readme,
            "Server Smithy moved these mods out of the mods folder so the server can start.\r\n\
             Nothing was deleted. To use one again, move it back into the mods folder -\r\n\
             Server Smithy will leave it alone after that.\r\n\r\n\
             client-only     mods that only work in the game client (players still keep them)\r\n\
             broken-mods     empty or damaged files (re-download them)\r\n\
             duplicate-mods  older copies of a mod that was in the folder twice\r\n",
        );
    }
    let mut dest = dest_dir.join(&f);
    if dest.exists() {
        dest = dest_dir.join(format!("{}.{}", f, util::now_secs()));
    }
    match std::fs::rename(path, &dest) {
        Ok(()) => {
            say(s, &format!("Moved {} to the {} folder: {}.", f, folder, why));
            remember(s, "mods_auto_moved", &f);
            true
        }
        Err(e) => {
            say(s, &format!("Couldn't move {} ({}).", f, e));
            false
        }
    }
}

/// Which of two files of one mod is newer: by the numbers in the name, then by date.
fn newer_first(a: &Path, b: &Path) -> std::cmp::Ordering {
    let nums = |p: &Path| -> Vec<u64> {
        let n = p.file_stem().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        n.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect()
    };
    nums(b).cmp(&nums(a)).then(util::mtime_secs(b).cmp(&util::mtime_secs(a)))
}

/// Put back mods that should not have been moved out: ones that aren't client-only or a
/// second copy after all, and ones (`wanted`) that other mods can't run without.
/// Mods that were caught crashing the server stay out.
fn put_back(s: &Server, wanted: &[String]) -> usize {
    let auto = moved_before(s);
    let bad: Vec<String> = s.p().get("mods_crashed").and_then(|a| a.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_lowercase())).collect()).unwrap_or_default();
    let mods = s.dir().join("mods");
    let mut have: Vec<String> = scan_mods(s).into_iter().flat_map(|(_, i)| i.ids).map(|i| i.to_lowercase()).collect();
    let mut wanted: Vec<String> = wanted.to_vec();
    let mut out: Vec<(PathBuf, ModInfo, bool)> = vec![];
    for (folder, dup) in [("client-only", false), ("duplicate-mods", true)] {
        let Ok(rd) = std::fs::read_dir(s.dir().join(folder)) else { continue };
        for p in rd.flatten().map(|e| e.path()) {
            let f = p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
            if f.ends_with(".jar") && auto.contains(&f) && !bad.contains(&f) {
                let i = read_mod(&p);
                out.push((p, i, dup));
            }
        }
    }
    out.sort_by(|a, b| newer_first(&a.0, &b.0));
    let mut n = 0;
    loop {
        // Each mod that goes back can need another one
        let Some(k) = out.iter().position(|(_, i, dup)| {
            let ids: Vec<String> = i.ids.iter().map(|x| x.to_lowercase()).collect();
            let there = ids.iter().any(|x| have.contains(x));
            !i.broken && !ids.is_empty() && !there && (*dup || i.client_only.is_none() || ids.iter().any(|x| wanted.contains(x)))
        }) else { break };
        let (p, i, _) = out.remove(k);
        let f = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let to = mods.join(&f);
        if to.exists() || std::fs::rename(&p, &to).is_err() {
            continue;
        }
        say(s, &format!("Put {} back in the mods folder: the server needs it.", f));
        have.extend(i.ids.iter().map(|x| x.to_lowercase()));
        wanted.extend(i.needs);
        // It's ours to judge again, not something the user put back by hand
        let mut pr = s.profile.lock().unwrap();
        let left: Vec<Json> = pr.get("mods_auto_moved").and_then(|a| a.as_arr()).cloned().unwrap_or_default().into_iter().filter(|x| !x.as_str().map(|v| v.eq_ignore_ascii_case(&f)).unwrap_or(false)).collect();
        pr.set("mods_auto_moved", Json::Arr(left));
        n += 1;
    }
    if n > 0 {
        s.save_profile();
    }
    n
}

/// Look at the mods folder and fix what's safe to fix. Returns how many files were moved.
pub fn check_mods(s: &Server) -> usize {
    if !s.dir().join("mods").is_dir() {
        return 0;
    }
    let needs: Vec<String> = scan_mods(s).into_iter().flat_map(|(_, i)| i.needs).collect();
    put_back(s, &needs);
    let mods = scan_mods(s);
    let needs: Vec<String> = mods.iter().filter(|(_, i)| i.client_only.is_none()).flat_map(|(_, i)| i.needs.clone()).collect();
    let before = moved_before(s);
    let mut keep = kept_by_user(s);
    // A file we moved before that's back in mods/: the user wants it. Respect that.
    for (p, _) in &mods {
        let f = p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        if before.contains(&f) && !keep.contains(&f) {
            remember(s, "mods_keep", &f);
            keep.push(f.clone());
            say(s, &format!("{} is back in the mods folder - leaving it there from now on.", f));
        }
    }
    let mut moved = 0;
    let mut ids: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (p, info) in &mods {
        let f = p.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        if keep.contains(&f) {
            continue;
        }
        if info.broken {
            if move_mod(s, p, "broken-mods", "the file is empty or damaged (re-download it)") {
                moved += 1;
            }
            continue;
        }
        if let Some(why) = info.client_only.as_ref().filter(|_| !info.ids.iter().any(|i| needs.contains(&i.to_lowercase()))) {
            if move_mod(s, p, "client-only", why) {
                moved += 1;
            }
            continue;
        }
        if let Some(id) = info.ids.first() {
            ids.entry(id.to_lowercase()).or_default().push(p.clone());
        }
    }
    for (id, mut files) in ids {
        if files.len() < 2 {
            continue;
        }
        files.sort_by(|a, b| newer_first(a, b));
        let newest = files.remove(0);
        for old in files {
            let why = format!("two copies of mod \"{}\"; keeping {}", id, newest.file_name().unwrap_or_default().to_string_lossy());
            if move_mod(s, &old, "duplicate-mods", &why) {
                moved += 1;
            }
        }
    }
    if moved > 0 {
        s.save_profile();
    }
    let missing = util::read_string(&s.dir().join("MISSING_MODS.txt")).map(|t| t.lines().filter(|l| l.to_lowercase().contains(".jar")).count()).unwrap_or(0);
    if missing > 0 {
        say(s, &format!("MISSING_MODS.txt lists {} mods that couldn't be downloaded automatically. If players get kicked for missing mods, download those and put them in the mods folder.", missing));
    }
    moved
}

// ---------------------------------------------------------------- launch files
/// Every library a Forge/NeoForge args file needs is really there.
pub fn missing_libraries(dir: &Path, argsfile: &str) -> Vec<String> {
    let Some(t) = util::read_string(&dir.join(argsfile)) else { return vec![argsfile.to_string()] };
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut miss = vec![];
    for tok in t.split_whitespace() {
        for part in tok.split(sep) {
            let part = part.trim_matches('"');
            if part.starts_with("libraries/") && part.ends_with(".jar") && !dir.join(part).exists() {
                miss.push(part.to_string());
            }
        }
    }
    miss
}

fn loader_to_install(s: &Server) -> Option<(String, String, String)> {
    let p = s.p();
    let (loader, mc) = (p.str_or("loader", ""), p.str_or("mc_version", ""));
    let found = crate::jars::loader_wanted(&s.dir(), &mc);
    if found.is_none() && !loader.is_empty() && loader != "plugins" && !mc.is_empty() {
        return Some((loader, mc, p.str_or("loader_version", "")));
    }
    found
}

/// Run a repair in the background, then start the server when it's done.
fn repair_then_start(s: &Arc<Server>, what: &str, job: impl FnOnce(&Arc<Server>) -> Result<(), String> + Send + 'static) -> String {
    {
        let mut b = BUSY.lock().unwrap();
        if b.contains(&s.id) {
            return "Self-repair is already working on this server - it will start by itself when done.".into();
        }
        b.push(s.id.clone());
    }
    say(s, what);
    let s2 = s.clone();
    std::thread::spawn(move || {
        let r = job(&s2);
        BUSY.lock().unwrap().retain(|x| x != &s2.id);
        match r {
            Ok(()) => {
                say(&s2, "Repair finished - starting the server.");
                s2.profile.lock().unwrap().set("doctor_skip_once", true);
                if let Err(e) = s2.start() {
                    say(&s2, &format!("Start failed after repair: {}", e));
                }
            }
            Err(e) => say(&s2, &format!("Couldn't repair it automatically: {}", e)),
        }
    });
    format!("Self-repair: {} The server will start by itself when that's done.", what)
}

/// Get the Java this Minecraft version needs if the PC doesn't have it.
pub fn ensure_java(s: &Arc<Server>, mc: &str) -> Result<(), String> {
    let set = s.p().str_or("java", "auto");
    if mc.is_empty() || !cfg!(windows) || !(set.trim().is_empty() || set.eq_ignore_ascii_case("auto")) {
        return Ok(());
    }
    let need = crate::jars::java_needed(mc);
    if crate::jars::find_javas().iter().any(|j| j.i64_or("major", 0) == need as i64 || need != 8 && j.i64_or("major", 0) >= need as i64) {
        return Ok(());
    }
    let Some(app) = app() else { return Ok(()) };
    say(s, &format!("Minecraft {} needs Java {}, which isn't installed - downloading it.", mc, need));
    crate::appops::download_java(app, need);
    wait_java(need)
}

fn wait_java(ver: u32) -> Result<(), String> {
    for _ in 0..900 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let jobs = crate::appops::java_jobs();
        if let Some(j) = jobs.as_arr().and_then(|a| a.iter().find(|j| j.i64_or("version", 0) == ver as i64).cloned()) {
            match j.str_or("state", "").as_str() {
                "done" => return Ok(()),
                "error" => return Err(j.str_or("msg", "Java download failed")),
                _ => {}
            }
        }
    }
    Err("Java download took too long".into())
}

/// Checks before a start. Err(message) stops this start (a repair may be running and will
/// start the server when it's done).
pub fn preflight(s: &Arc<Server>) -> Result<(), String> {
    claim_port(s)?;
    if !enabled(s) {
        return Ok(());
    }
    let skip = {
        let mut p = s.profile.lock().unwrap();
        let k = p.bool_or("doctor_skip_once", false);
        if k {
            p.remove("doctor_skip_once");
        }
        k
    };
    if BUSY.lock().unwrap().contains(&s.id) {
        return Err("Self-repair is still working on this server - it will start by itself when done.".into());
    }
    let dir = s.dir();
    if !dir.is_dir() {
        return Err(format!("The server folder is missing: {}", dir.display()));
    }
    // Older versions of Server Smithy read "neoforge 21.1.268" as Minecraft 1.268
    if let Some(v) = crate::jars::find_args_file(&dir).and_then(|a| crate::jars::args_file_version(&a)).filter(|v| *v != s.mc_version()) {
        say(s, &format!("This is a Minecraft {} server.", v));
        s.profile.lock().unwrap().set("mc_version", v);
        s.save_profile();
    }

    // Set to start from a .jar, but this pack starts from its mod loader's files
    let p = s.p();
    let jar = p.str_or("jar", "");
    if p.str_or("launch_type", "auto") == "jar" && (jar.is_empty() || !dir.join(&jar).is_file()) && crate::jars::detect_server(&dir).get("jar").is_none() && crate::jars::find_args_file(&dir).is_some() {
        say(s, "There is no server .jar, but the mod loader is installed. Starting with that instead.");
        s.profile.lock().unwrap().set("launch_type", "auto");
        s.save_profile();
    }
    let p = s.p();
    let lt = p.str_or("launch_type", "auto");

    // 1. Launch files.
    if !skip && lt != "script" {
        let argsfile = crate::jars::find_args_file(&dir);
        let jar = p.str_or("jar", "");
        let has_jar = (!jar.is_empty() && dir.join(&jar).is_file()) || crate::jars::detect_server(&dir).get("jar").is_some();
        let need_install = match &argsfile {
            Some(af) if lt != "jar" => {
                let miss = missing_libraries(&dir, af);
                if !miss.is_empty() {
                    say(s, &format!("{} library files the mod loader needs are missing (first: {}).", miss.len(), miss[0]));
                    true
                } else {
                    false
                }
            }
            _ => !has_jar,
        };
        if need_install {
            if let Some((loader, mc, lv)) = loader_to_install(s) {
                let what = format!("Installing {} {} {} because the files needed to start are missing.", loader, mc, lv);
                return Err(repair_then_start(s, &what, move |s| crate::jars::do_install(s, &loader, &mc, &lv).map(|_| ())));
            }
            return Err("The files needed to start are missing and Server Smithy can't tell which mod loader this pack uses. Press \"Install a loader\" on the Launch & RAM tab.".into());
        }
        // A runnable jar that's empty or damaged.
        if argsfile.is_none() && !jar.is_empty() {
            let jp = dir.join(&jar);
            if jp.is_file() && ZipReader::open(&jp).is_err() {
                if let Some((loader, mc, lv)) = loader_to_install(s) {
                    let what = format!("{} is damaged - reinstalling {} {}.", jar, loader, mc);
                    return Err(repair_then_start(s, &what, move |s| crate::jars::do_install(s, &loader, &mc, &lv).map(|_| ())));
                }
            }
        }
    }

    // 2. Java.
    let setting = p.str_or("java", "auto");
    let mc = s.mc_version();
    if !skip && (setting.trim().is_empty() || setting.eq_ignore_ascii_case("auto")) && !mc.is_empty() {
        let need = crate::jars::java_needed(&mc);
        let javas = crate::jars::find_javas();
        let ok = javas.iter().any(|j| j.i64_or("major", 0) == need as i64) || (need != 8 && javas.iter().any(|j| j.i64_or("major", 0) >= need as i64));
        if !ok {
            if let Some(app) = app() {
                let app = app.clone();
                let what = format!("Minecraft {} needs Java {}, which isn't installed - downloading it.", mc, need);
                return Err(repair_then_start(s, &what, move |_| {
                    crate::appops::download_java(&app, need);
                    wait_java(need)
                }));
            }
        }
    } else if !setting.eq_ignore_ascii_case("auto") && !setting.trim().is_empty() && !Path::new(setting.trim()).exists() && setting.trim() != "java" {
        say(s, &format!("The Java set for this server ({}) doesn't exist anymore - switching to Auto.", setting));
        s.profile.lock().unwrap().set("java", "auto");
        s.save_profile();
    }

    // 3. Mods.
    check_mods(s);

    // 4. Port free?
    let port = s.port();
    if !crate::sys::port_free(port) {
        return Err(format!("Port {} is already in use by another program (maybe a server that didn't close properly). Close it, or restart the PC, then try again.", port));
    }
    Ok(())
}

// ---------------------------------------------------------------- crash repair
fn newest_crash_text(s: &Server, since: i64) -> String {
    let dir = s.dir();
    let mut text = String::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("crash-reports")) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| util::mtime_secs(p) >= since - 5).collect();
        v.sort_by_key(|p| util::mtime_secs(p));
        if let Some(p) = v.last() {
            text.push_str(&util::read_string(p).unwrap_or_default());
        }
    }
    let log = dir.join("logs").join("latest.log");
    if util::mtime_secs(&log) >= since - 5 {
        let t = util::read_string(&log).unwrap_or_default();
        let start = t.len().saturating_sub(400_000);
        let start = (start..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len());
        text.push('\n');
        text.push_str(&t[start..]);
    }
    text
}

/// (mod, what it needs, which version) from the loader's own words.
fn missing_deps(text: &str) -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = vec![];
    let re = [
        r"Mod (?:§\w)*([\w.-]+)(?:§\w)* requires (?:§\w)*([\w.-]+)(?:§\w)*(?: (?:§\w)*([^\n§]*))?",
        r"Mod '[^']*' \(([\w.-]+)\) [^\n]*? requires ([^\n]*?) of (?:mod )?(?:'[^']*' \()?([\w-]+)\)?, which is missing",
    ];
    for (n, r) in re.iter().enumerate() {
        let Ok(r) = fancy_regex::Regex::new(r) else { continue };
        for c in r.captures_iter(text).flatten() {
            let g = |i: usize| c.get(i).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
            let x = if n == 0 { (g(1), g(2), g(3)) } else { (g(1), g(3), g(2)) };
            if !v.iter().any(|y| y.0 == x.0 && y.1 == x.1) {
                v.push(x);
            }
        }
    }
    v
}

const CLIENT_MARKERS: &[&str] = &[
    "net/minecraft/client/",
    "net.minecraft.client.",
    "for invalid dist DEDICATED_SERVER",
    "invalid dist dedicated_server",
    "Environment type CLIENT",
    "com/mojang/blaze3d",
    "com.mojang.blaze3d",
    "org/lwjgl/opengl",
    "org.lwjgl.opengl",
    "org.lwjgl.glfw",
    "RenderSystem",
];

/// After a crash while starting: find and move the mods that caused it. True if anything was fixed.
pub fn fix_crash(s: &Arc<Server>, started_at: i64) -> bool {
    if !enabled(s) || util::now_secs() - started_at > 600 {
        return false;
    }
    let text = newest_crash_text(s, started_at);
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    let mods = scan_mods(s);
    let keep = kept_by_user(s);
    let file_of = |p: &PathBuf| p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let mut fixed = false;

    // Damaged jars named in the error.
    if lower.contains("zipexception") || lower.contains("zip end header") || lower.contains("invalid or corrupt jarfile") || lower.contains("error in opening zip file") {
        for (p, info) in &mods {
            let f = file_of(p);
            if lower.contains(&f.to_lowercase()) && (info.broken || ZipReader::open(p).is_err()) && !keep.contains(&f.to_lowercase()) {
                fixed |= move_mod(s, p, "broken-mods", "the crash says the file is damaged");
            }
        }
    }

    // Client-only code on a server.
    if CLIENT_MARKERS.iter().any(|m| text.contains(m) || lower.contains(&m.to_lowercase())) {
        let mut suspects: Vec<PathBuf> = vec![];
        fn add(v: &mut Vec<PathBuf>, p: &PathBuf) {
            if !v.contains(p) {
                v.push(p.clone());
            }
        }
        // a) mods named directly: file names, mod ids in "Suspected Mods", mixin "from mod x".
        for (p, info) in &mods {
            let f = file_of(p).to_lowercase();
            let named_file = lower.contains(&format!("mods/{}", f)) || lower.contains(&format!("mods\\{}", f)) || lower.contains(&format!("mod file: {}", f));
            let named_id = info.ids.iter().any(|id| {
                let id = id.to_lowercase();
                lower.contains(&format!("from mod {}", id)) || lower.contains(&format!("({})", id)) && lower.contains("suspected mod") || lower.contains(&format!("mod id: '{}'", id)) || lower.contains(&format!("-- mod {} --", id))
            });
            if named_file || named_id {
                add(&mut suspects, p);
            }
        }
        // b) the first mod class in the stack trace near the client-code error.
        if suspects.is_empty() {
            let mut pkgs: Vec<String> = vec![];
            for l in text.lines() {
                let t = l.trim();
                if let Some(rest) = t.strip_prefix("at ") {
                    let cls = rest.split('(').next().unwrap_or("");
                    let cls = cls.rsplit_once('.').map(|x| x.0).unwrap_or(cls); // drop method
                    if cls.starts_with("net.minecraft") || cls.starts_with("java.") || cls.starts_with("jdk.") || cls.starts_with("sun.") || cls.starts_with("com.mojang")
                        || cls.starts_with("cpw.") || cls.starts_with("net.minecraftforge") || cls.starts_with("net.neoforged") || cls.starts_with("net.fabricmc")
                        || cls.starts_with("org.spongepowered") || cls.starts_with("MC-BOOTSTRAP") || cls.contains("TransformingClassLoader") || cls.starts_with("org.lwjgl")
                    {
                        continue;
                    }
                    let path = format!("{}.class", cls.replace('.', "/"));
                    if !pkgs.contains(&path) {
                        pkgs.push(path);
                    }
                    if pkgs.len() >= 6 {
                        break;
                    }
                }
            }
            'outer: for cls in &pkgs {
                for (p, _) in &mods {
                    if let Ok(z) = ZipReader::open(p) {
                        if z.entries.iter().any(|e| &e.name == cls) {
                            add(&mut suspects, p);
                            break 'outer;
                        }
                    }
                }
            }
        }
        for p in suspects.iter().take(3) {
            let f = file_of(p).to_lowercase();
            if keep.contains(&f) {
                say(s, &format!("The crash points at {}, but you put it back by hand, so it's left alone.", f));
                continue;
            }
            if move_mod(s, p, "client-only", "the crash shows it tried to load client-only game code on the server") {
                remember(s, "mods_crashed", &f);
                fixed = true;
            }
        }
        if !fixed {
            say(s, "The crash came from client-only game code, but the mod responsible couldn't be pinned down. Check the crash report on the Diagnostics page (Ask Claude can help).");
        }
    }

    // Problems the player has to solve, explained plainly.
    let missing = missing_deps(&text);
    if !missing.is_empty() {
        let ids: Vec<String> = missing.iter().map(|m| m.1.to_lowercase()).collect();
        if put_back(s, &ids) > 0 {
            fixed = true;
        } else {
            let mut seen: Vec<&String> = vec![];
            for (_, need, ver) in &missing {
                if seen.contains(&need) {
                    continue;
                }
                seen.push(need);
                let by: Vec<&str> = missing.iter().filter(|m| &m.1 == need).map(|m| m.0.as_str()).collect();
                say(s, &format!("The mod \"{}\"{} is missing or the wrong version. Needed by: {}. Add it on the Mods tab.", need, if ver.is_empty() { String::new() } else { format!(" ({})", ver) }, by.join(", ")));
            }
        }
    }
    if lower.contains("unsupportedclassversionerror") || lower.contains("has been compiled by a more recent version of the java runtime") {
        if s.p().str_or("java", "auto") != "auto" {
            say(s, "Wrong Java version for this pack - switching the Java setting to Auto.");
            s.profile.lock().unwrap().set("java", "auto");
            fixed = true;
        } else {
            say(s, "This pack needs a newer Java than the one being used. Pick it on the Launch & RAM tab or download it on the Java page.");
        }
    }
    if lower.contains("failed to bind to port") {
        say(s, "Another program is already using this server's port.");
    }
    if fixed {
        s.save_profile();
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::ZipWriter;

    fn jar(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let p = dir.join(name);
        let mut z = ZipWriter::create(&p).unwrap();
        for (n, d) in files {
            z.add_bytes(n, d.as_bytes(), 0).unwrap();
        }
        z.finish().unwrap();
        p
    }

    /// All the Mods 10: big mods mention graphics mods and list what they need first.
    #[test]
    fn leaves_real_mods_alone_and_puts_them_back() {
        let root = std::env::temp_dir().join(format!("smithy-atm-{}", util::now_ms()));
        let mods = root.join("server").join("mods");
        let co = root.join("server").join("client-only");
        let du = root.join("server").join("duplicate-mods");
        for d in [&mods, &co, &du] {
            std::fs::create_dir_all(d).unwrap();
        }
        let s = Server::open("t".into(), root.clone());
        let toml = |own: &str, deps: &[(&str, &str, &str)]| format!("[[mods]] #mandatory\nmodId = \"{own}\" #mandatory\n{}", deps.iter().map(|(i, t, d)| format!("[[dependencies.\"{own}\"]]\n    modId=\"{i}\"\n    type=\"{t}\"\n    side=\"{d}\"\n")).collect::<String>());
        let n = "META-INF/neoforge.mods.toml";
        // Wrongly moved out by an older version
        jar(&co, "create-1.21.1-6.0.10.jar", &[(n, &toml("create", &[("neoforge", "required", "BOTH"), ("sodium", "optional", "CLIENT")]))]);
        jar(&co, "MouseTweaks-1.jar", &[(n, &toml("mousetweaks", &[]))]);
        jar(&co, "crasher-1.jar", &[(n, &toml("crasher", &[]))]);
        jar(&du, "adastra-1.jar", &[(n, "[[dependencies.ad_astra]]\nmodId = \"resourcefullib\"\ntype = \"required\"\nside = \"BOTH\"\n[[mods]]\nmodId = \"ad_astra\"\n")]);
        jar(&du, "cc-tweaked-1.21.1-forge-1.113.1.jar", &[(n, &toml("computercraft", &[]))]);
        for f in ["create-1.21.1-6.0.10.jar", "MouseTweaks-1.jar", "crasher-1.jar", "adastra-1.jar", "cc-tweaked-1.21.1-forge-1.113.1.jar"] {
            remember(&s, "mods_auto_moved", f);
        }
        remember(&s, "mods_crashed", "crasher-1.jar");
        jar(&mods, "resourcefullib-1.jar", &[(n, &toml("resourcefullib", &[]))]);
        jar(&mods, "copycats-3.jar", &[(n, &toml("copycats", &[("create", "required", "BOTH")]))]);
        jar(&mods, "cc-tweaked-1.21.1-forge-1.120.2.jar", &[(n, &toml("computercraft", &[]))]);
        // The lower version has the later date
        jar(&mods, "dup-2.0.jar", &[(n, &toml("dup", &[]))]);
        jar(&mods, "dup-1.0.jar", &[(n, &toml("dup", &[]))]);
        // Client-only, but another mod can't do without it
        jar(&mods, "konkrete-1.jar", &[(n, &toml("konkrete", &[]))]);
        jar(&mods, "usesit-1.jar", &[(n, &toml("usesit", &[("konkrete", "required", "BOTH")]))]);

        assert_eq!(check_mods(&s), 1);
        let ls = |d: &Path| { let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|f| f.ends_with(".jar")).collect(); v.sort(); v };
        assert_eq!(ls(&mods), ["adastra-1.jar", "cc-tweaked-1.21.1-forge-1.120.2.jar", "copycats-3.jar", "create-1.21.1-6.0.10.jar", "dup-2.0.jar", "konkrete-1.jar", "resourcefullib-1.jar", "usesit-1.jar"]);
        assert_eq!(ls(&co), ["MouseTweaks-1.jar", "crasher-1.jar"]);
        // And again: nothing changes, nothing counts as put back by hand
        assert_eq!(check_mods(&s), 0);
        assert!(kept_by_user(&s).is_empty());

        let m = missing_deps("\tFailure message: Mod enderdrives requires ae2 19.2.12 or above\n\t\tCurrently, ae2 is not installed\n\t - Mod 'Foo' (foo) 1.0 requires any version of bar, which is missing!\n");
        assert_eq!(m, [("enderdrives".to_string(), "ae2".to_string(), "19.2.12 or above".to_string()), ("foo".to_string(), "bar".to_string(), "any version".to_string())]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Real files, when they are around: SMITHY_JARS=<folder>
    #[test]
    fn real_jars() {
        let Ok(d) = std::env::var("SMITHY_JARS") else { return };
        let mut v = vec![];
        util::walk_files(Path::new(&d), &mut v);
        for p in v {
            let i = read_mod(&p);
            println!("{} => {:?} needs {:?} client {:?} broken {}", p.file_name().unwrap().to_string_lossy(), i.ids, i.needs, i.client_only, i.broken);
        }
    }

    #[test]
    fn finds_client_and_broken_and_duplicate_mods() {
        let root = std::env::temp_dir().join(format!("smithy-doctor-{}", util::now_ms()));
        let mods = root.join("server").join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        let s = Server::open("t".into(), root.clone());
        jar(&mods, "fabricclient-1.0.jar", &[("fabric.mod.json", r#"{"id":"fc","environment":"client"}"#)]);
        jar(&mods, "fabricboth-1.0.jar", &[("fabric.mod.json", r#"{"id":"fb","environment":"*"}"#)]);
        jar(&mods, "forgeclient-1.0.jar", &[("META-INF/mods.toml", "[[mods]]\nmodId=\"fcl\"\nclientSideOnly=true\n")]);
        jar(&mods, "sidedep-1.0.jar", &[("META-INF/mods.toml", "[[mods]]\nmodId=\"sd\"\n[[dependencies.sd]]\nmodId=\"minecraft\"\nmandatory=true\nside=\"CLIENT\"\n")]);
        jar(&mods, "realmod-1.0.jar", &[("META-INF/mods.toml", "[[mods]]\nmodId=\"real\"\n[[dependencies.real]]\nmodId=\"minecraft\"\nside=\"BOTH\"\n")]);
        jar(&mods, "oculus-mc1.20.1-1.6.9.jar", &[("META-INF/mods.toml", "[[mods]]\nmodId=\"oculus\"\n")]);
        jar(&mods, "OldMod-1.12.2.jar", &[("mcmod.info", r#"[{"modid":"oldmod","name":"Old"}]"#)]);
        std::fs::write(mods.join("broken.jar"), b"").unwrap();
        let old = jar(&mods, "dup-1.0.jar", &[("META-INF/mods.toml", "modId=\"dup\"\n")]);
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(t).unwrap();
        jar(&mods, "dup-2.0.jar", &[("META-INF/mods.toml", "modId=\"dup\"\n")]);

        let moved = check_mods(&s);
        let left: Vec<String> = std::fs::read_dir(&mods).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let co: Vec<String> = std::fs::read_dir(root.join("server/client-only")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        println!("left {:?}\nclient {:?}", left, co);
        assert_eq!(moved, 5);
        for f in ["fabricboth-1.0.jar", "realmod-1.0.jar", "sidedep-1.0.jar", "OldMod-1.12.2.jar", "dup-2.0.jar"] {
            assert!(left.contains(&f.to_string()), "{} should stay", f);
        }
        for f in ["fabricclient-1.0.jar", "forgeclient-1.0.jar", "oculus-mc1.20.1-1.6.9.jar"] {
            assert!(co.contains(&f.to_string()), "{} should be client-only", f);
        }
        assert!(root.join("server/broken-mods/broken.jar").exists());
        assert!(root.join("server/duplicate-mods/dup-1.0.jar").exists());

        // Putting one back by hand: it's left alone from then on.
        std::fs::rename(root.join("server/client-only/oculus-mc1.20.1-1.6.9.jar"), mods.join("oculus-mc1.20.1-1.6.9.jar")).unwrap();
        assert_eq!(check_mods(&s), 0);
        assert!(mods.join("oculus-mc1.20.1-1.6.9.jar").exists());

        // A crash that names a client-code error in a mod's class.
        jar(&mods, "fancyhud-2.jar", &[("META-INF/mods.toml", "modId=\"fancyhud\"\n"), ("com/fancy/hud/Overlay.class", "x")]);
        std::fs::create_dir_all(root.join("server/crash-reports")).unwrap();
        std::fs::write(
            root.join("server/crash-reports/crash.txt"),
            "java.lang.RuntimeException: Attempted to load class net/minecraft/client/gui/Gui for invalid dist DEDICATED_SERVER\n\tat net.minecraftforge.fml.Foo.bar(Foo.java:1)\n\tat com.fancy.hud.Overlay.<clinit>(Overlay.java:12)\n",
        )
        .unwrap();
        assert!(fix_crash(&s, util::now_secs() - 30));
        assert!(root.join("server/client-only/fancyhud-2.jar").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
