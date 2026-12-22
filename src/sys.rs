//! Small bits of system info: RAM, disk space, process memory, priority, autostart.

use crate::server::hide_window;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

fn powershell(script: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
    hide_window(&mut c);
    let o = c.output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

static TOTAL_RAM: Mutex<Option<i64>> = Mutex::new(None);

/// Total RAM in this PC, in MB.
pub fn total_ram_mb() -> i64 {
    if let Some(v) = *TOTAL_RAM.lock().unwrap() {
        return v;
    }
    let v = if cfg!(windows) {
        powershell("(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory").and_then(|s| s.parse::<i64>().ok()).map(|b| b / 1048576).unwrap_or(0)
    } else {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| t.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|k| k.parse::<i64>().ok()))
            .map(|k| k / 1024)
            .unwrap_or(0)
    };
    *TOTAL_RAM.lock().unwrap() = Some(v);
    v
}

/// Free disk space where `p` lives, in MB.
pub fn disk_free_mb(p: &Path) -> Option<i64> {
    if cfg!(windows) {
        let s = p.to_string_lossy().replace('\'', "''");
        powershell(&format!("[System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot('{}')).AvailableFreeSpace", s)).and_then(|o| o.parse::<i64>().ok()).map(|b| b / 1048576)
    } else {
        let o = Command::new("df").arg("-Pk").arg(p).output().ok()?;
        let t = String::from_utf8_lossy(&o.stdout).into_owned();
        t.lines().nth(1)?.split_whitespace().nth(3)?.parse::<i64>().ok().map(|k| k / 1024)
    }
}

/// Memory used (MB) by each process tree, keyed by the root pid.
pub fn process_mem_mb(pids: &[u32]) -> BTreeMap<u32, i64> {
    let mut out = BTreeMap::new();
    if pids.is_empty() {
        return out;
    }
    if cfg!(windows) {
        let list = pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",");
        let script = format!(
            "$all=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,WorkingSetSize; foreach($root in @({})){{ $ids=@($root); $more=$true; while($more){{ $more=$false; foreach($p in $all){{ if(($ids -notcontains $p.ProcessId) -and ($ids -contains $p.ParentProcessId)){{ $ids+=$p.ProcessId; $more=$true }} }} }}; $sum=($all | Where-Object {{ $ids -contains $_.ProcessId }} | Measure-Object WorkingSetSize -Sum).Sum; Write-Output \"$root=$sum\" }}",
            list
        );
        if let Some(t) = powershell(&script) {
            for l in t.lines() {
                if let Some((a, b)) = l.trim().split_once('=') {
                    if let (Ok(p), Ok(v)) = (a.parse::<u32>(), b.trim().parse::<f64>()) {
                        out.insert(p, (v / 1048576.0) as i64);
                    }
                }
            }
        }
    } else {
        // Linux/mac (testing): walk /proc
        let mut parent: BTreeMap<u32, u32> = BTreeMap::new();
        let mut rss: BTreeMap<u32, i64> = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for e in rd.flatten() {
                let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                if let Ok(st) = std::fs::read_to_string(e.path().join("status")) {
                    for l in st.lines() {
                        if let Some(v) = l.strip_prefix("PPid:") {
                            parent.insert(pid, v.trim().parse().unwrap_or(0));
                        }
                        if let Some(v) = l.strip_prefix("VmRSS:") {
                            rss.insert(pid, v.split_whitespace().next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0) / 1024);
                        }
                    }
                }
            }
        }
        for &root in pids {
            let mut ids = vec![root];
            let mut more = true;
            while more {
                more = false;
                for (&p, &pp) in &parent {
                    if !ids.contains(&p) && ids.contains(&pp) {
                        ids.push(p);
                        more = true;
                    }
                }
            }
            out.insert(root, ids.iter().map(|i| rss.get(i).copied().unwrap_or(0)).sum());
        }
    }
    out
}

/// Lower the priority of a server's process tree so the PC stays responsive.
pub fn set_low_priority(pid: u32) {
    if cfg!(windows) {
        let script = format!(
            "$all=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId; $ids=@({}); $more=$true; while($more){{ $more=$false; foreach($p in $all){{ if(($ids -notcontains $p.ProcessId) -and ($ids -contains $p.ParentProcessId)){{ $ids+=$p.ProcessId; $more=$true }} }} }}; foreach($i in $ids){{ $p = Get-Process -Id $i -ErrorAction SilentlyContinue; if ($p) {{ $p.PriorityClass = 'BelowNormal' }} }}",
            pid
        );
        let _ = powershell(&script);
    } else {
        let _ = Command::new("renice").args(["-n", "5", "-p", &pid.to_string()]).output();
    }
}

const RUN_KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn start_with_windows() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let mut c = Command::new("reg");
    c.args(["query", RUN_KEY, "/v", "ServerSmithy"]);
    hide_window(&mut c);
    c.output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn set_start_with_windows(on: bool) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Only on Windows".into());
    }
    let mut c = Command::new("reg");
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        c.args(["add", RUN_KEY, "/v", "ServerSmithy", "/t", "REG_SZ", "/f", "/d", &format!("\"{}\" --no-window", exe.display())]);
    } else {
        c.args(["delete", RUN_KEY, "/v", "ServerSmithy", "/f"]);
    }
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// Is a TCP port free on this PC?
pub fn port_free(port: i64) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port as u16)).is_ok()
}

// ---------------------------------------------------------------- closing servers
/// Close a console program the polite way (Ctrl+C), then its windows.
pub fn ask_to_close(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        // Ctrl+C reaches every program on a console, so a helper copy of Server Smithy joins
        // the server's console and sends it from there.
        if let Ok(me) = std::env::current_exe() {
            let mut c = Command::new(me);
            c.args(["--ctrl-c", &pid.to_string()]);
            hide_window(&mut c);
            let _ = c.status();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-INT", &pid.to_string()]).output();
    }
}

/// Ask a program's windows to close (for servers that ignore Ctrl+C).
pub fn close_windows(pid: u32) {
    if cfg!(windows) && pid != 0 {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T"]);
        hide_window(&mut c);
        let _ = c.output();
    }
}

pub fn kill_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    let mut c = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]);
        c
    } else {
        let mut c = Command::new("pkill");
        c.args(["-KILL", "-P", &pid.to_string()]);
        c
    };
    hide_window(&mut c);
    let _ = c.output();
}

#[cfg(windows)]
pub fn send_ctrl_c(pid: u32) -> i32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn FreeConsole() -> i32;
        fn AttachConsole(pid: u32) -> i32;
        fn SetConsoleCtrlHandler(h: *const core::ffi::c_void, add: i32) -> i32;
        fn GenerateConsoleCtrlEvent(ev: u32, group: u32) -> i32;
    }
    // SAFETY: plain Win32 calls on this short-lived helper's own console state.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return 1;
        }
        SetConsoleCtrlHandler(core::ptr::null(), 1);
        GenerateConsoleCtrlEvent(0, 0);
        std::thread::sleep(std::time::Duration::from_millis(400));
        FreeConsole();
    }
    0
}
#[cfg(not(windows))]
pub fn send_ctrl_c(_pid: u32) -> i32 {
    0
}

pub fn udp_free(port: i64) -> bool {
    std::net::UdpSocket::bind(("0.0.0.0", port as u16)).is_ok()
}

/// Ports something on this PC is listening on: ("tcp"|"udp", port).
pub fn listening() -> Vec<(String, i64)> {
    let mut c = Command::new(if cfg!(windows) { "netstat" } else { "ss" });
    c.args(if cfg!(windows) { vec!["-an"] } else { vec!["-Hlnutp"] });
    hide_window(&mut c);
    let Ok(o) = c.output() else { return vec![] };
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    t.lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            let proto = v.first()?.to_lowercase();
            if !proto.starts_with("tcp") && !proto.starts_with("udp") {
                return None;
            }
            if cfg!(windows) && proto.starts_with("tcp") && v.get(2).map(|r| !r.ends_with(":0")).unwrap_or(true) {
                return None; // a connection, not a listener
            }
            let a = if cfg!(windows) { v.get(1)? } else { v.get(4)? };
            Some((proto[..3].to_string(), a.rsplit(':').next()?.parse().ok()?))
        })
        .collect()
}

/// Let friends in: add inbound Windows Firewall rules (asks for administrator approval).
pub fn open_firewall(name: &str, ports: &[(String, i64)]) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Only on Windows".into());
    }
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || " -_.".contains(*c)).collect();
    let rule = format!("Server Smithy - {}", safe);
    let mut cmds = vec![format!("netsh advfirewall firewall delete rule name=\"{}\"", rule)];
    for p in ["udp", "tcp"] {
        let mut l: Vec<String> = ports.iter().filter(|x| x.0 == p || x.0 == "both").map(|x| x.1.to_string()).collect();
        l.sort();
        l.dedup();
        if !l.is_empty() {
            cmds.push(format!("netsh advfirewall firewall add rule name=\"{}\" dir=in action=allow protocol={} localport={}", rule, p, l.join(",")));
        }
    }
    let bat = std::env::temp_dir().join("smithy-firewall.cmd");
    std::fs::write(&bat, format!("@echo off\r\n{}\r\nexit /b %errorlevel%\r\n", cmds.join("\r\n"))).map_err(|e| e.to_string())?;
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &format!("$p = Start-Process -FilePath '{}' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode", bat.display().to_string().replace('\'', "''"))]);
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&bat);
    if o.status.success() { Ok(()) } else { Err("Windows didn't add the rule (administrator approval is needed).".into()) }
}
