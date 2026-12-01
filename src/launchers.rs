//! Game launchers (CurseForge, Modrinth, Prism...), the Play pull-out, and the overlay.

use crate::app::App;
use crate::json::Json;
use crate::nbt::{self, Tag};
use crate::server::{hide_window, Server};
use crate::util;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

struct L {
    id: &'static str,
    name: &'static str,
    exes: &'static [&'static str],
    instances: &'static [&'static str],
    get: &'static str,
    tip: &'static str,
}

const LAUNCHERS: &[L] = &[
    L { id: "curseforge", name: "CurseForge", exes: &["%LOCALAPPDATA%\\Programs\\CurseForge Windows\\CurseForge.exe", "%LOCALAPPDATA%\\Overwolf\\OverwolfLauncher.exe"], instances: &["%USERPROFILE%\\curseforge\\minecraft\\Instances"], get: "https://www.curseforge.com/download/app", tip: "Install the server's modpack from its page, then Play." },
    L { id: "modrinth", name: "Modrinth App", exes: &["%LOCALAPPDATA%\\Programs\\Modrinth App\\Modrinth App.exe", "%LOCALAPPDATA%\\Modrinth App\\Modrinth App.exe"], instances: &["%APPDATA%\\ModrinthApp\\profiles", "%APPDATA%\\com.modrinth.theseus\\profiles"], get: "https://modrinth.com/app", tip: "Can import your CurseForge instances: Add instance > Import from launcher." },
    L { id: "prism", name: "Prism Launcher", exes: &["%LOCALAPPDATA%\\Programs\\PrismLauncher\\prismlauncher.exe"], instances: &["%APPDATA%\\PrismLauncher\\instances"], get: "https://prismlauncher.org/download", tip: "Add Instance > Import > paste the pack's CurseForge link." },
    L { id: "atlauncher", name: "ATLauncher", exes: &["%LOCALAPPDATA%\\Programs\\ATLauncher\\ATLauncher.exe", "%APPDATA%\\ATLauncher\\ATLauncher.exe"], instances: &["%APPDATA%\\ATLauncher\\instances"], get: "https://atlauncher.com/downloads", tip: "Instances > Import > paste the pack's CurseForge link." },
    L { id: "gdlauncher", name: "GDLauncher", exes: &["%LOCALAPPDATA%\\Programs\\GDLauncher\\GDLauncher.exe", "%LOCALAPPDATA%\\Programs\\@gddesktop\\GDLauncher.exe"], instances: &["%APPDATA%\\gdlauncher_carbon\\data\\instances", "%APPDATA%\\gdlauncher_next\\instances"], get: "https://gdlauncher.com/download", tip: "Add instance > Import > CurseForge." },
    L { id: "multimc", name: "MultiMC", exes: &[], instances: &[], get: "https://multimc.org", tip: "Portable - point Server Smithy at MultiMC.exe. Add Instance > Import from zip." },
    L { id: "technic", name: "Technic Launcher", exes: &["%APPDATA%\\.technic\\TechnicLauncher.exe"], instances: &["%APPDATA%\\.technic\\modpacks"], get: "https://www.technicpack.net/download", tip: "Search the pack name on the Modpacks tab." },
    L { id: "minecraft", name: "Minecraft Launcher (official)", exes: &["C:\\XboxGames\\Minecraft Launcher\\Content\\Minecraft.exe", "%ProgramFiles(x86)%\\Minecraft Launcher\\MinecraftLauncher.exe"], instances: &["%APPDATA%\\.minecraft"], get: "https://www.minecraft.net/download", tip: "For vanilla servers. Modded servers need the same mods installed, so use a modpack launcher." },
];

fn expand(p: &str) -> PathBuf {
    let mut out = p.to_string();
    for v in ["LOCALAPPDATA", "APPDATA", "USERPROFILE", "ProgramFiles(x86)", "ProgramFiles"] {
        let key = format!("%{}%", v);
        if out.contains(&key) {
            out = out.replace(&key, &std::env::var(v).unwrap_or_default());
        }
    }
    PathBuf::from(out)
}

fn exe_for(app: &App, l: &L) -> Option<PathBuf> {
    if let Some(p) = app.setting("launcher_paths").get(l.id).and_then(|p| p.as_str()).filter(|p| !p.is_empty()) {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    l.exes.iter().map(|e| expand(e)).find(|p| p.is_file())
}

fn instance_roots(app: &App, l: &L) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = l.instances.iter().map(|e| expand(e)).filter(|p| p.is_dir()).collect();
    if l.id == "multimc" {
        if let Some(e) = exe_for(app, l) {
            if let Some(d) = e.parent() {
                v.push(d.join("instances"));
            }
        }
    }
    v
}

pub fn list(app: &App) -> Json {
    let main = app.setting("main_launcher").as_str().unwrap_or("").to_string();
    Json::Arr(
        LAUNCHERS
            .iter()
            .map(|l| {
                let exe = exe_for(app, l);
                Json::obj()
                    .with("id", l.id)
                    .with("name", l.name)
                    .with("found", exe.is_some())
                    .with("path", exe.map(|p| p.to_string_lossy().into_owned()))
                    .with("get", l.get)
                    .with("tip", l.tip)
                    .with("main", main == l.id)
            })
            .collect(),
    )
}

pub fn open(app: &App, id: &str) -> Result<(), String> {
    let l = LAUNCHERS.iter().find(|l| l.id == id).ok_or("unknown launcher")?;
    let exe = exe_for(app, l).ok_or(format!("{} isn't installed (or Server Smithy can't find it). Use \"Choose...\" to point at it, or \"Get it\" to download it.", l.name))?;
    let mut c = Command::new(&exe);
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Instances (installed packs) of a launcher, as (name, game folder).
pub fn instances(app: &App, id: &str) -> Vec<(String, PathBuf)> {
    let Some(l) = LAUNCHERS.iter().find(|l| l.id == id) else { return vec![] };
    let mut out = vec![];
    for r in instance_roots(app, l) {
        if l.id == "minecraft" {
            out.push(("Minecraft (default game folder)".to_string(), r));
            continue;
        }
        if let Ok(rd) = std::fs::read_dir(&r) {
            for e in rd.flatten() {
                let p = e.path();
                if !p.is_dir() {
                    continue;
                }
                // Prism/MultiMC keep the game in .minecraft or minecraft inside the instance
                let game = [".minecraft", "minecraft"].iter().map(|s| p.join(s)).find(|g| g.is_dir()).unwrap_or(p.clone());
                out.push((e.file_name().to_string_lossy().into_owned(), game));
            }
        }
    }
    out
}

pub fn instances_json(app: &App, id: &str, server: &Server) -> Json {
    let want = server.name().to_lowercase();
    let mut v: Vec<(i32, Json)> = instances(app, id)
        .into_iter()
        .map(|(n, p)| {
            let l = n.to_lowercase();
            let score = if l == want { 3 } else if l.contains(&want) || want.contains(&l) { 2 } else if want.split_whitespace().any(|w| w.len() > 3 && l.contains(w)) { 1 } else { 0 };
            (score, Json::obj().with("name", n).with("path", p.to_string_lossy().into_owned()).with("match", score > 0))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    Json::Arr(v.into_iter().map(|x| x.1).collect())
}

/// Add this server to a game folder's Multiplayer list (servers.dat).
pub fn add_to_multiplayer(game_dir: &Path, name: &str, address: &str) -> Result<String, String> {
    if !game_dir.is_dir() {
        return Err("That game folder doesn't exist".into());
    }
    let f = game_dir.join("servers.dat");
    let (rn, mut root) = if f.exists() {
        let (n, t, _) = nbt::read_file(&f)?;
        (n, t)
    } else {
        (String::new(), Tag::Compound(vec![("servers".into(), Tag::List(10, vec![]))]))
    };
    if root.get("servers").is_none() {
        if let Tag::Compound(v) = &mut root {
            v.push(("servers".into(), Tag::List(10, vec![])));
        }
    }
    if let Some(Tag::List(_, list)) = root.get_mut("servers") {
        if list.iter().any(|e| matches!(e.get("ip"), Some(Tag::String(ip)) if ip == address)) {
            return Ok("It's already in that Multiplayer list.".into());
        }
        list.push(Tag::Compound(vec![("name".into(), Tag::String(name.into())), ("ip".into(), Tag::String(address.into()))]));
    }
    if f.exists() {
        let _ = std::fs::copy(&f, game_dir.join("servers.dat_smithy.bak"));
    }
    nbt::write_file(&f, &rn, &root, false)?;
    Ok(format!("Added \"{}\" ({}) to the Multiplayer list. Restart the game if it's open.", name, address))
}

static PUBLIC_IP: std::sync::Mutex<Option<(i64, String)>> = std::sync::Mutex::new(None);

pub fn public_ip() -> Option<String> {
    if let Some((t, ip)) = &*PUBLIC_IP.lock().unwrap() {
        if util::now_secs() - t < 600 {
            return Some(ip.clone());
        }
    }
    let mut c = Command::new("curl");
    c.args(["-fsS", "--max-time", "5", "https://api.ipify.org"]);
    hide_window(&mut c);
    let o = c.output().ok()?;
    let ip = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if ip.is_empty() || !ip.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':') {
        return None;
    }
    *PUBLIC_IP.lock().unwrap() = Some((util::now_secs(), ip.clone()));
    Some(ip)
}

/// Everything the Play pull-out shows for one server.
pub fn play_info(app: &App, server: &Server) -> Json {
    let port = server.port();
    let lan = crate::appops::addresses().into_iter().filter(|a| !a.bool_or("tailscale", false)).map(|a| a.str_or("ip", "")).next();
    let ts = crate::appops::addresses().into_iter().find(|a| a.bool_or("tailscale", false)).map(|a| a.str_or("ip", ""));
    let fmt = |ip: &str| if port == 25565 { ip.to_string() } else { format!("{}:{}", ip, port) };
    let mut addrs = vec![Json::obj().with("label", "On this PC").with("addr", fmt("localhost"))];
    if let Some(l) = &lan {
        addrs.push(Json::obj().with("label", "Same Wi-Fi / home network").with("addr", fmt(l)));
    }
    if let Some(t) = &ts {
        addrs.push(Json::obj().with("label", "Tailscale").with("addr", fmt(t)));
    }
    if let Some(p) = public_ip() {
        addrs.push(Json::obj().with("label", "Friends (internet)").with("addr", fmt(&p)).with("note", format!("Works when port {} is forwarded on your router.", port)));
    }
    let det = crate::jars::detect_server(&server.dir());
    let pack = det.get("modpack").cloned().filter(|m| !m.str_or("mc_version", "").is_empty());
    let p = server.p();
    Json::obj()
        .with("addresses", Json::Arr(addrs))
        .with("main_launcher", app.setting("main_launcher"))
        .with("launchers", list(app))
        .with("mc_version", server.mc_version())
        .with("loader", p.str_or("loader", ""))
        .with("pack", pack)
        .with("instance", p.get("play_instance").cloned().unwrap_or(Json::Null))
}

pub fn join_info(app: &App, server: &Server) -> String {
    let i = play_info(app, server);
    let mut t = format!("Join {} on Minecraft {}", server.name(), server.mc_version());
    let loader = server.p().str_or("loader", "");
    if !loader.is_empty() && loader != "vanilla" && loader != "plugins" {
        t.push_str(&format!(" ({}", loader));
        if let Some(pk) = i.get("pack").filter(|p| !matches!(p, Json::Null)) {
            t.push_str(&format!(" {}", pk.str_or("loader_version", "")));
        }
        t.push(')');
    }
    t.push_str("\n\n");
    if let Some(pk) = i.get("pack").filter(|p| !matches!(p, Json::Null)) {
        t.push_str(&format!("1. Install the same modpack as the server (Minecraft {}, {} {}) in CurseForge, Modrinth, Prism or ATLauncher. Use the same pack version as the server.\n", pk.str_or("mc_version", ""), pk.str_or("loader", ""), pk.str_or("loader_version", "")));
    } else if !loader.is_empty() && loader != "vanilla" && loader != "plugins" {
        t.push_str(&format!("1. Install {} for Minecraft {} and the same mods as the server.\n", loader, server.mc_version()));
    } else {
        t.push_str(&format!("1. Start Minecraft {} (Java Edition).\n", server.mc_version()));
    }
    t.push_str("2. Multiplayer > Add Server, and use this address:\n");
    for a in i.get("addresses").and_then(|a| a.as_arr()).cloned().unwrap_or_default() {
        t.push_str(&format!("   {}: {}\n", a.str_or("label", ""), a.str_or("addr", "")));
    }
    t
}

// ---------------------------------------------------------------- overlay
/// Text for the overlay window.
pub fn overlay_text(app: &App) -> String {
    let cfg = app.setting("overlay");
    let show_chat = cfg.bool_or("chat", true);
    let show_players = cfg.bool_or("players", true);
    let lines_n = cfg.i64_or("chat_lines", 5).clamp(0, 20) as usize;
    let mut out = String::from("SERVER SMITHY\n");
    for s in app.list() {
        let rt = s.rt.lock().unwrap();
        let st = if rt.sleeping { "sleeping".to_string() } else { rt.status.as_str().to_string() };
        let dot = match st.as_str() { "running" => "●", "starting" | "stopping" => "◐", "crashed" => "✖", _ => "○" };
        if rt.status.as_str() == "stopped" && !rt.sleeping && !cfg.bool_or("show_stopped", false) {
            continue;
        }
        out.push_str(&format!("{} {}  {}", dot, s.name(), if st == "running" { format!("{} online", rt.online.len()) } else { st }));
        if show_players && !rt.online.is_empty() {
            out.push_str(&format!("\n   {}", rt.online.keys().cloned().collect::<Vec<_>>().join(", ")));
        }
        out.push('\n');
        if show_chat && lines_n > 0 && rt.status.as_str() == "running" {
            let chat: Vec<String> = rt
                .console
                .iter()
                .rev()
                .filter_map(|(_, l)| {
                    let m = crate::server::log_message(l);
                    let m = m.trim_start_matches("[Not Secure] ");
                    if m.starts_with('<') || m.ends_with(" joined the game") || m.ends_with(" left the game") || m.starts_with("[Server] ") { Some(m.to_string()) } else { None }
                })
                .take(lines_n)
                .collect();
            for c in chat.into_iter().rev() {
                out.push_str(&format!("   {}\n", c.chars().take(70).collect::<String>()));
            }
        }
    }
    out
}

pub fn start_overlay(app: &Arc<App>, port: u16) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("The overlay works on Windows only.".into());
    }
    let cfg = app.setting("overlay");
    let pidf = app.home.join(".overlay.pid");
    if let Some(pid) = util::read_string(&pidf) {
        let mut c = Command::new("tasklist");
        c.args(["/FI", &format!("PID eq {}", pid.trim()), "/NH"]);
        hide_window(&mut c);
        if let Ok(o) = c.output() {
            if String::from_utf8_lossy(&o.stdout).contains("powershell") {
                return Ok(()); // already running; it re-reads its settings
            }
        }
    }
    let script = format!(
        r#"Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$base = 'http://127.0.0.1:{port}/api/overlay/'
$k = '{tok}'
$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.TopMost = $true; $f.ShowInTaskbar = $false
$f.BackColor = [System.Drawing.Color]::FromArgb(14,15,17); $f.Opacity = {op}
$f.StartPosition = 'Manual'; $f.AutoSize = $true; $f.AutoSizeMode = 'GrowAndShrink'; $f.Padding = New-Object System.Windows.Forms.Padding(10)
$l = New-Object System.Windows.Forms.Label
$l.AutoSize = $true; $l.ForeColor = [System.Drawing.Color]::FromArgb(230,232,235); $l.Font = New-Object System.Drawing.Font('Segoe UI', 10)
$f.Controls.Add($l)
$scr = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$f.Location = New-Object System.Drawing.Point(({x}), ({y}))
$script:drag = $null
$l.add_MouseDown({{ param($s,$e) if (-not $script:locked) {{ $script:drag = $e.Location }} }})
$l.add_MouseMove({{ param($s,$e) if ($script:drag) {{ $f.Left += $e.X - $script:drag.X; $f.Top += $e.Y - $script:drag.Y }} }})
$l.add_MouseUp({{ $script:drag = $null; try {{ Invoke-WebRequest -UseBasicParsing -TimeoutSec 3 ($base + 'pos?k=' + $k + '&x=' + $f.Left + '&y=' + $f.Top) | Out-Null }} catch {{}} }})
$t = New-Object System.Windows.Forms.Timer; $t.Interval = 2000
$t.add_Tick({{
  try {{
    $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 3 ($base + 'state?k=' + $k)
    $lines = $r.Content -split "`n"
    $mode = $lines[0]; $script:locked = ($lines[1] -eq 'locked')
    $l.Text = ($lines[2..($lines.Length-1)] -join "`n").TrimEnd()
    $show = $false
    if ($mode -eq 'show') {{ $show = $true }}
    elseif ($mode -eq 'auto') {{ $show = [bool](Get-Process -Name javaw,java -ErrorAction SilentlyContinue | Where-Object {{ $_.MainWindowTitle -like 'Minecraft*' }}) }}
    elseif ($mode -eq 'quit') {{ $f.Close() }}
    $f.Visible = $show
  }} catch {{ $f.Close() }}
}})
$t.Start()
$f.add_Shown({{ $f.Visible = $false }})
[System.Windows.Forms.Application]::Run($f)
"#,
        port = port,
        tok = app.local_token,
        op = cfg.get("opacity").and_then(|o| o.as_f64()).unwrap_or(0.82).clamp(0.3, 1.0),
        x = cfg.get("x").and_then(|v| v.as_i64()).map(|v| v.to_string()).unwrap_or("$scr.Right - 360".into()),
        y = cfg.get("y").and_then(|v| v.as_i64()).map(|v| v.to_string()).unwrap_or("$scr.Top + 20".into()),
    );
    let ps1 = app.home.join(".overlay.ps1");
    std::fs::write(&ps1, script).map_err(|e| e.to_string())?;
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-STA", "-File"]).arg(&ps1);
    hide_window(&mut c);
    let ch = c.spawn().map_err(|e| e.to_string())?;
    let _ = std::fs::write(&pidf, ch.id().to_string());
    Ok(())
}

pub fn stop_overlay(app: &App) {
    let pidf = app.home.join(".overlay.pid");
    if let Some(pid) = util::read_string(&pidf) {
        let mut c = Command::new("taskkill");
        c.args(["/PID", pid.trim(), "/F"]);
        hide_window(&mut c);
        let _ = c.output();
        let _ = std::fs::remove_file(pidf);
    }
}
