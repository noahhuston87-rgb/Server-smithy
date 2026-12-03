//! App-level operations: Java downloads, network addresses, tray icon, self-update.

use crate::app::App;
use crate::json::Json;
use crate::server::hide_window;
use crate::util;
use crate::zip::ZipReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- Java downloads
static JOBS: Mutex<Vec<Json>> = Mutex::new(Vec::new());

pub fn java_jobs() -> Json {
    Json::Arr(JOBS.lock().unwrap().clone())
}

fn set_job(ver: u32, state: &str, msg: &str) {
    let mut j = JOBS.lock().unwrap();
    j.retain(|x| x.i64_or("version", 0) != ver as i64);
    j.push(Json::obj().with("version", ver as i64).with("state", state).with("msg", msg).with("time", util::now_secs()));
}

pub fn java_dir(app: &App) -> PathBuf {
    app.home.join("java")
}

/// Download a Temurin JRE (8, 17, 21, 25...) into Documents\Server Smithy\java\java-N.
pub fn download_java(app: &Arc<App>, ver: u32) {
    if JOBS.lock().unwrap().iter().any(|j| j.i64_or("version", 0) == ver as i64 && j.str_or("state", "") == "working") {
        return;
    }
    set_job(ver, "working", "Starting download…");
    let app = app.clone();
    std::thread::spawn(move || {
        let r = (|| -> Result<String, String> {
            let os = if cfg!(windows) { "windows" } else { "linux" };
            let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
            let url = format!("https://api.adoptium.net/v3/binary/latest/{}/ga/{}/x64/jre/hotspot/normal/eclipse?project=jdk", ver, os);
            let dir = java_dir(&app);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = dir.join(format!(".download-java-{}.{}", ver, ext));
            set_job(ver, "working", "Downloading from adoptium.net (about 40-50 MB)…");
            let mut c = Command::new("curl");
            c.args(["-fsSL", "--retry", "2", "-o"]).arg(&file).arg(&url);
            hide_window(&mut c);
            let o = c.output().map_err(|e| format!("couldn't run curl: {}", e))?;
            if !o.status.success() {
                let _ = std::fs::remove_file(&file);
                return Err(format!("download failed ({})", String::from_utf8_lossy(&o.stderr).trim()));
            }
            set_job(ver, "working", "Unpacking…");
            let dest = dir.join(format!("java-{}", ver));
            let _ = std::fs::remove_dir_all(&dest);
            if ext == "zip" {
                let mut z = ZipReader::open(&file)?;
                let entries = z.entries.clone();
                for e in &entries {
                    if e.name.ends_with('/') || e.name.contains("..") {
                        continue;
                    }
                    // strip the top folder (e.g. jdk-17.0.9+9-jre/)
                    let rel = match e.name.split_once('/') {
                        Some((_, r)) if !r.is_empty() => r,
                        _ => continue,
                    };
                    z.extract_to(e, &dest.join(rel))?;
                }
            } else {
                std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
                let o = Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&dest).arg("--strip-components=1").output().map_err(|e| e.to_string())?;
                if !o.status.success() {
                    return Err("couldn't unpack".into());
                }
            }
            let _ = std::fs::remove_file(&file);
            let exe = dest.join("bin").join(if cfg!(windows) { "java.exe" } else { "java" });
            if !exe.exists() {
                return Err("the download didn't contain Java".into());
            }
            Ok(format!("Java {} installed", ver))
        })();
        match r {
            Ok(m) => set_job(ver, "done", &m),
            Err(e) => set_job(ver, "error", &e),
        }
    });
}

// ---------------------------------------------------------------- network
/// This PC's IPv4 addresses with adapter names (Tailscale shows up as its own adapter).
pub fn addresses() -> Vec<Json> {
    let mut out = vec![];
    if cfg!(windows) {
        let mut c = Command::new("ipconfig");
        hide_window(&mut c);
        if let Ok(o) = c.output() {
            let t = String::from_utf8_lossy(&o.stdout).into_owned();
            let mut adapter = String::new();
            for l in t.lines() {
                if !l.starts_with(' ') && l.trim_end().ends_with(':') {
                    adapter = l.trim().trim_end_matches(':').to_string();
                } else if l.contains("IPv4") {
                    if let Some(ip) = l.rsplit(':').next() {
                        let ip = ip.trim().trim_end_matches("(Preferred)").trim().to_string();
                        out.push(Json::obj().with("name", adapter.clone()).with("ip", ip.clone()).with("tailscale", adapter.to_lowercase().contains("tailscale") || ip.starts_with("100.")));
                    }
                }
            }
        }
    } else if let Ok(o) = Command::new("hostname").arg("-I").output() {
        for ip in String::from_utf8_lossy(&o.stdout).split_whitespace() {
            if ip.contains('.') {
                out.push(Json::obj().with("name", "network").with("ip", ip).with("tailscale", ip.starts_with("100.")));
            }
        }
    }
    out
}

// ---------------------------------------------------------------- tray icon
const TRAY_ICO: &[u8] = include_bytes!("../assets/anvil.ico");

/// A tray icon (via a small hidden PowerShell helper) with Open / Stop all & exit.
pub fn start_tray(app: &App, port: u16) {
    if !cfg!(windows) {
        return;
    }
    let ico = app.home.join(".tray.ico");
    let _ = std::fs::write(&ico, TRAY_ICO);
    let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default().replace('\'', "''");
    let ico_s = ico.to_string_lossy().replace('\'', "''");
    let script = format!(
        r#"Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$exe = '{exe}'
$ni = New-Object System.Windows.Forms.NotifyIcon
$ni.Icon = New-Object System.Drawing.Icon('{ico}')
$ni.Text = 'Server Smithy'
$menu = New-Object System.Windows.Forms.ContextMenuStrip
$o = $menu.Items.Add('Open Server Smithy'); $o.add_Click({{ Start-Process -FilePath $exe }})
$q = $menu.Items.Add('Stop all servers and exit'); $q.add_Click({{ Start-Process -FilePath $exe -ArgumentList '--quit' -WindowStyle Hidden; $ni.Visible = $false; [System.Windows.Forms.Application]::Exit() }})
$ni.ContextMenuStrip = $menu
$ni.add_MouseDoubleClick({{ Start-Process -FilePath $exe }})
$ni.Visible = $true
$t = New-Object System.Windows.Forms.Timer
$t.Interval = 5000
$t.add_Tick({{ try {{ Invoke-WebRequest -UseBasicParsing -TimeoutSec 3 'http://127.0.0.1:{port}/api/ping' | Out-Null }} catch {{ $ni.Visible = $false; [System.Windows.Forms.Application]::Exit() }} }})
$t.Start()
[System.Windows.Forms.Application]::Run()
"#,
        exe = exe,
        ico = ico_s,
        port = port
    );
    let ps1 = app.home.join(".tray.ps1");
    if std::fs::write(&ps1, script).is_err() {
        return;
    }
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-STA", "-File"]).arg(&ps1);
    hide_window(&mut c);
    let _ = c.spawn();
}

// ---------------------------------------------------------------- self-update
/// Accept a new Server Smithy .exe (or a .zip containing one), then swap it in and restart.
pub fn update_app(app: &Arc<App>, name: &str, data: &[u8]) -> Result<String, String> {
    if !cfg!(windows) {
        return Err("Automatic updating works on Windows only.".into());
    }
    let exe_bytes: Vec<u8> = if name.to_lowercase().ends_with(".zip") {
        let tmp = std::env::temp_dir().join("smithy-update.zip");
        std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
        let mut z = ZipReader::open(&tmp)?;
        let e = z
            .entries
            .iter()
            .find(|e| e.name.to_lowercase().ends_with(".exe") && e.name.to_lowercase().contains("smithy"))
            .cloned()
            .ok_or("That zip doesn't contain Server Smithy.exe.")?;
        let d = z.read(&e)?;
        let _ = std::fs::remove_file(&tmp);
        d
    } else {
        data.to_vec()
    };
    if exe_bytes.len() < 2 || &exe_bytes[..2] != b"MZ" || !exe_bytes.windows(14).any(|w| w == b"smithy-rs.json") {
        return Err("That file isn't Server Smithy.".into());
    }
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = cur.parent().ok_or("no app folder")?.to_path_buf();
    let newp = dir.join("Server Smithy.new.exe");
    std::fs::write(&newp, &exe_bytes).map_err(|e| e.to_string())?;
    let prev = dir.join("Server Smithy-previous.exe");
    let bat = dir.join("apply-update.bat");
    let script = format!(
        "@echo off\r\ncd /d \"{dir}\"\r\nset tries=0\r\n:retry\r\ncopy /y \"{cur}\" \"{prev}\" >nul\r\nmove /y \"{newp}\" \"{cur}\" >nul && goto ok\r\nset /a tries+=1\r\nif %tries% gtr 30 goto ok\r\ntimeout /t 2 /nobreak >nul\r\ngoto retry\r\n:ok\r\nstart \"\" \"{cur}\"\r\ndel \"%~f0\"\r\n",
        dir = dir.display(),
        cur = cur.display(),
        prev = prev.display(),
        newp = newp.display()
    );
    std::fs::write(&bat, script).map_err(|e| e.to_string())?;
    let mut c = Command::new("cmd");
    c.args(["/c", "start", "", "/min"]).arg(&bat);
    hide_window(&mut c);
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = c.spawn();
        crate::shutdown(&app2);
    });
    Ok("Updating: servers are being stopped safely, then Server Smithy restarts with the new version. The old one is kept as Server Smithy-previous.exe.".into())
}

// ---------------------------------------------------------------- updates from GitHub
/// Where new versions are published. Every GitHub Release with a "Server-Smithy.exe"
/// file attached is an update (the GitHub workflow in .github/workflows makes these).
pub const GITHUB_REPO: &str = "noahhuston87-rgb/Server-smithy";

/// "3.1.0" -> [3, 1, 0]; tags like "v3.1.0" work too.
fn version_parts(v: &str) -> Vec<u64> {
    // Works for "v3.1.0", "3.1", "Server_Smithy_3.1", "Server Smithy 3.2.1"...
    let start = v.find(|c: char| c.is_ascii_digit()).unwrap_or(v.len());
    v[start..].split(|c: char| !c.is_ascii_digit()).take_while(|p| !p.is_empty()).map_while(|p| p.parse::<u64>().ok()).collect()
}

/// True when `latest` is a newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (a, b) = (version_parts(latest), version_parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// Look up the newest GitHub Release and say whether it's newer than this copy.
pub fn check_github_update(app: &Arc<App>) -> Result<Json, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", GITHUB_REPO);
    let rel = crate::jars::http_json(&url, &app.home).map_err(|_| "Couldn't reach GitHub, or no release has been published yet.".to_string())?;
    let tag = rel.str_or("tag_name", "");
    let asset = rel
        .get("assets")
        .and_then(|a| a.as_arr())
        .and_then(|a| {
            a.iter()
                .find(|x| x.str_or("name", "").eq_ignore_ascii_case("Server-Smithy.exe"))
                .or_else(|| a.iter().find(|x| { let n = x.str_or("name", "").to_lowercase(); n.ends_with(".exe") && n.contains("smithy") && !n.contains("setup") }))
        })
        .map(|x| x.str_or("browser_download_url", ""))
        .unwrap_or_default();
    let current = crate::app::VERSION;
    Ok(Json::obj()
        .with("current", current)
        .with("latest", version_parts(&tag).iter().map(|n| n.to_string()).collect::<Vec<_>>().join("."))
        .with("newer", !tag.is_empty() && is_newer(&tag, current) && !asset.is_empty())
        .with("notes", rel.str_or("body", ""))
        .with("page", rel.str_or("html_url", ""))
        .with("url", asset))
}

/// Download the newest release from GitHub and install it (same safe swap as a manual update).
pub fn update_from_github(app: &Arc<App>) -> Result<String, String> {
    let info = check_github_update(app)?;
    if !info.bool_or("newer", false) {
        return Ok(format!("You already have the newest version ({}).", crate::app::VERSION));
    }
    let url = info.str_or("url", "");
    if !url.starts_with(&format!("https://github.com/{}/releases/download/", GITHUB_REPO)) {
        return Err("The release download link doesn't look right, so nothing was changed.".into());
    }
    let tmp = std::env::temp_dir().join("smithy-github-update.exe");
    crate::jars::http_get(&url, &tmp)?;
    let data = std::fs::read(&tmp).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&tmp);
    app.log(&format!("Updating from GitHub to {}", info.str_or("latest", "?")));
    update_app(app, "Server-Smithy.exe", &data)
}

// ---------------------------------------------------------------- delete a server
/// Send a whole folder to the Windows Recycle Bin (so it can be restored).
fn recycle(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let p = path.display().to_string().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('{}','OnlyErrorDialogs','SendToRecycleBin')",
            p
        );
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        crate::server::hide_window(&mut c);
        let out = c.output().map_err(|e| e.to_string())?;
        if out.status.success() && !path.exists() {
            return Ok(());
        }
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("no recycle bin".into())
    }
}

/// Delete a server: its folder goes to the Recycle Bin (or "deleted servers" if that fails).
/// Its backups can be kept in "kept backups".
pub fn delete_server(app: &Arc<App>, id: &str, keep_backups: bool) -> Result<String, String> {
    let s = app.get(id).ok_or("That server doesn't exist")?;
    if s.is_running() || s.status() == crate::server::Status::Installing {
        return Err("Stop the server first, then delete it.".into());
    }
    s.rt.lock().unwrap().sleeping = false;
    let name = s.name();
    let stamp = util::now_secs();
    let safe: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let mut notes = vec![];
    let bd = s.backups_dir();
    if keep_backups && bd.is_dir() && std::fs::read_dir(&bd).map(|mut r| r.next().is_some()).unwrap_or(false) {
        let dest_dir = app.home.join("kept backups");
        let _ = std::fs::create_dir_all(&dest_dir);
        let mut dest = dest_dir.join(&safe);
        if dest.exists() {
            dest = dest_dir.join(format!("{} {}", safe, stamp));
        }
        match std::fs::rename(&bd, &dest) {
            Ok(()) => notes.push(format!("Its backups were kept in {}.", dest.display())),
            Err(e) => return Err(format!("Couldn't move the backups out ({}), so nothing was deleted.", e)),
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    match recycle(&s.root) {
        Ok(()) => notes.insert(0, format!("\"{}\" was moved to the Recycle Bin. You can restore it from there.", name)),
        Err(_) => {
            let dest_dir = app.home.join("deleted servers");
            let _ = std::fs::create_dir_all(&dest_dir);
            let dest = dest_dir.join(format!("{} {}", safe, stamp));
            std::fs::rename(&s.root, &dest).map_err(|e| format!("Couldn't delete it: {} (is a file in it open in another program?)", e))?;
            notes.insert(0, format!("\"{}\" was moved to {}. Delete that folder yourself when you're sure.", name, dest.display()));
        }
    }
    app.servers.lock().unwrap().retain(|x| x.id != s.id);
    app.log(&format!("Deleted server {} (kept backups: {})", name, keep_backups));
    Ok(notes.join(" "))
}

pub fn open_app_folder() {
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        crate::web::open_path(&d.to_string_lossy());
    }
}

#[allow(dead_code)]
pub fn exists(p: &Path) -> bool {
    p.exists()
}

#[cfg(test)]
mod tests {
    use super::is_newer;
    #[test]
    fn versions() {
        assert!(is_newer("v3.1.0", "3.0.0"));
        assert!(is_newer("3.10.0", "3.9.9"));
        assert!(is_newer("v4", "3.9.9"));
        assert!(!is_newer("v3.1.0", "3.1.0"));
        assert!(!is_newer("3.0.9", "3.1.0"));
        assert!(!is_newer("", "3.1.0"));
        assert!(!is_newer("Server_Smithy_3.1", "3.1.0"));
        assert!(is_newer("Server_Smithy_3.2", "3.1.0"));
        assert!(is_newer("Server Smithy 3.1.1", "3.1.0"));
    }
}
