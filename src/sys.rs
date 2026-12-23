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
/// Close a console program the polite way (Ctrl+C). False when it has no console to press it in.
pub fn ask_to_close(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    #[cfg(windows)]
    {
        // Ctrl+C reaches every program on a console, so a helper copy of Server Smithy joins
        // the server's console and sends it from there.
        if let Ok(me) = std::env::current_exe() {
            let mut c = Command::new(me);
            c.args(["--ctrl-c", &pid.to_string()]);
            hide_window(&mut c);
            return c.status().map(|s| s.success()).unwrap_or(false);
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-INT", &pid.to_string()]).output();
        true
    }
}

/// Servers run in the background: hide any window they open. An error box is different, the
/// server waits behind it for a click that never comes. Returns what such a box says.
#[cfg(windows)]
pub fn tidy_windows(pid: u32) -> Option<String> {
    use core::ffi::c_void;
    type H = *mut c_void;
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(f: extern "system" fn(H, isize) -> i32, l: isize) -> i32;
        fn EnumChildWindows(p: H, f: extern "system" fn(H, isize) -> i32, l: isize) -> i32;
        fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
        fn IsWindowVisible(h: H) -> i32;
        fn ShowWindow(h: H, how: i32) -> i32;
        fn GetClassNameW(h: H, b: *mut u16, n: i32) -> i32;
        fn GetWindowTextW(h: H, b: *mut u16, n: i32) -> i32;
    }
    struct Seen { pid: u32, said: Option<String> }
    fn text(h: H, class: bool) -> String {
        let mut b = [0u16; 512];
        // SAFETY: the buffer's own length is passed along.
        let n = unsafe { if class { GetClassNameW(h, b.as_mut_ptr(), 512) } else { GetWindowTextW(h, b.as_mut_ptr(), 512) } };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
    }
    extern "system" fn child(h: H, l: isize) -> i32 {
        if text(h, true) == "Static" {
            let t = text(h, false);
            // SAFETY: `l` is the String below, alive for the whole call.
            unsafe { (*(l as *mut String)).push_str(&format!(" {}", t.trim())) };
        }
        1
    }
    extern "system" fn each(h: H, l: isize) -> i32 {
        // SAFETY: `l` is the Seen below, alive for the whole call.
        unsafe {
            let s = &mut *(l as *mut Seen);
            let mut p = 0;
            GetWindowThreadProcessId(h, &mut p);
            if p != s.pid || IsWindowVisible(h) == 0 {
                return 1;
            }
            if text(h, true) == "#32770" {
                let mut t = String::new();
                EnumChildWindows(h, child, &mut t as *mut String as isize);
                s.said = Some(format!("{}:{}", text(h, false), t).replace(['\r', '\n'], " "));
            } else {
                ShowWindow(h, 0);
            }
        }
        1
    }
    let mut s = Seen { pid, said: None };
    if pid != 0 {
        // SAFETY: the callback only uses `s` during this call.
        unsafe { EnumWindows(each, &mut s as *mut Seen as isize) };
    }
    s.said
}
#[cfg(not(windows))]
pub fn tidy_windows(_pid: u32) -> Option<String> {
    None
}

/// Ctrl+Break instead of Ctrl+C.
pub fn ask_harder(pid: u32) {
    if !cfg!(windows) || pid == 0 {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        let mut c = Command::new(me);
        c.args(["--ctrl-break", &pid.to_string()]);
        hide_window(&mut c);
        let _ = c.status();
    }
}

/// Ask a program's windows to close, shown or not, and tell its message loops to finish.
/// For servers without a console, and ones that ignore Ctrl+C.
#[cfg(windows)]
pub fn close_windows(pid: u32) {
    use core::ffi::c_void;
    type H = *mut c_void;
    #[repr(C)]
    struct ProcEntry { size: u32, usage: u32, pid: u32, heap: usize, module: u32, threads: u32, parent: u32, pri: i32, flags: u32, exe: [u16; 260] }
    #[repr(C)]
    struct ThreadEntry { size: u32, usage: u32, tid: u32, owner: u32, pri: i32, delta: i32, flags: u32 }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
        fn Process32FirstW(h: H, e: *mut ProcEntry) -> i32;
        fn Process32NextW(h: H, e: *mut ProcEntry) -> i32;
        fn Thread32First(h: H, e: *mut ThreadEntry) -> i32;
        fn Thread32Next(h: H, e: *mut ThreadEntry) -> i32;
        fn CloseHandle(h: H) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(f: extern "system" fn(H, isize) -> i32, l: isize) -> i32;
        fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
        fn PostMessageW(h: H, m: u32, w: usize, l: isize) -> i32;
        fn PostThreadMessageW(t: u32, m: u32, w: usize, l: isize) -> i32;
    }
    extern "system" fn each(h: H, l: isize) -> i32 {
        // SAFETY: `l` points at the list below for the length of EnumWindows.
        unsafe {
            let mut p = 0;
            GetWindowThreadProcessId(h, &mut p);
            if (*(l as *const Vec<u32>)).contains(&p) {
                PostMessageW(h, 0x10, 0, 0); // WM_CLOSE
            }
        }
        1
    }
    if pid == 0 {
        return;
    }
    // SAFETY: plain Win32 calls with correctly sized, zeroed structures.
    unsafe {
        let snap = CreateToolhelp32Snapshot(2 | 4, 0);
        if snap as isize == -1 {
            return;
        }
        let mut pids = vec![pid];
        let mut e: ProcEntry = core::mem::zeroed();
        e.size = core::mem::size_of::<ProcEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 {
            if pids.contains(&e.parent) && !pids.contains(&e.pid) {
                pids.push(e.pid);
            }
            more = Process32NextW(snap, &mut e);
        }
        EnumWindows(each, &pids as *const _ as isize);
        let mut t: ThreadEntry = core::mem::zeroed();
        t.size = core::mem::size_of::<ThreadEntry>() as u32;
        let mut more = Thread32First(snap, &mut t);
        while more != 0 {
            if pids.contains(&t.owner) {
                PostThreadMessageW(t.tid, 0x12, 0, 0); // WM_QUIT
            }
            more = Thread32Next(snap, &mut t);
        }
        CloseHandle(snap);
    }
}
#[cfg(not(windows))]
pub fn close_windows(_pid: u32) {}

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

/// Started from some places, a program (and everything it starts) ignores Ctrl+C. Game servers
/// must listen to it.
pub fn allow_ctrl_c() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(h: *const core::ffi::c_void, add: i32) -> i32;
        }
        // SAFETY: a null handler only resets the inherited "ignore" mark.
        unsafe {
            SetConsoleCtrlHandler(core::ptr::null(), 0);
        }
    }
}

/// The program that `pid` started (not counting Windows' own console host).
#[cfg(windows)]
pub fn child_of(pid: u32) -> Option<u32> {
    type H = *mut core::ffi::c_void;
    #[repr(C)]
    struct ProcEntry { size: u32, usage: u32, pid: u32, heap: usize, module: u32, threads: u32, parent: u32, pri: i32, flags: u32, exe: [u16; 260] }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
        fn Process32FirstW(h: H, e: *mut ProcEntry) -> i32;
        fn Process32NextW(h: H, e: *mut ProcEntry) -> i32;
        fn CloseHandle(h: H) -> i32;
    }
    // SAFETY: plain Win32 calls with a correctly sized, zeroed structure.
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0);
        if snap as isize == -1 {
            return None;
        }
        let mut e: ProcEntry = core::mem::zeroed();
        e.size = core::mem::size_of::<ProcEntry>() as u32;
        let mut hit = None;
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 && hit.is_none() {
            let n = String::from_utf16_lossy(&e.exe).to_lowercase();
            if e.parent == pid && !n.starts_with("conhost.exe") {
                hit = Some(e.pid);
            }
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
        hit
    }
}
#[cfg(not(windows))]
pub fn child_of(_pid: u32) -> Option<u32> {
    None
}

/// Type a line into a program's own console, for servers that only read the keyboard.
pub fn type_line(pid: u32, line: &str) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let mut c = Command::new(me);
    c.args(["--type", &pid.to_string(), line]);
    hide_window(&mut c);
    c.status().map(|s| s.success()).unwrap_or(false)
}

/// The helper side of `type_line`: join the console and press the keys.
#[cfg(windows)]
pub fn press_keys(pid: u32, line: &str) -> i32 {
    type H = *mut core::ffi::c_void;
    #[repr(C)]
    struct Key { kind: u16, pad: u16, down: i32, repeat: u16, vk: u16, scan: u16, ch: u16, ctrl: u32 }
    #[link(name = "kernel32")]
    extern "system" {
        fn FreeConsole() -> i32;
        fn AttachConsole(pid: u32) -> i32;
        fn CreateFileW(n: *const u16, access: u32, share: u32, sec: *const core::ffi::c_void, how: u32, flags: u32, t: H) -> H;
        fn WriteConsoleInputW(h: H, k: *const Key, n: u32, done: *mut u32) -> i32;
        fn CloseHandle(h: H) -> i32;
    }
    let mut keys = vec![];
    for ch in line.encode_utf16().filter(|c| *c >= 32).chain([13]) {
        for down in [1, 0] {
            keys.push(Key { kind: 1, pad: 0, down, repeat: 1, vk: if ch == 13 { 13 } else { 0 }, scan: if ch == 13 { 28 } else { 0 }, ch, ctrl: 0 });
        }
    }
    let name: Vec<u16> = "CONIN$\0".encode_utf16().collect();
    // SAFETY: plain Win32 calls; the buffers outlive them.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return 1;
        }
        let h = CreateFileW(name.as_ptr(), 0xC000_0000, 3, core::ptr::null(), 3, 0, core::ptr::null_mut());
        if h as isize == -1 {
            return 2;
        }
        let mut done = 0;
        let ok = WriteConsoleInputW(h, keys.as_ptr(), keys.len() as u32, &mut done);
        CloseHandle(h);
        FreeConsole();
        if ok != 0 && done as usize == keys.len() { 0 } else { 3 }
    }
}
#[cfg(not(windows))]
pub fn press_keys(_pid: u32, _line: &str) -> i32 {
    1
}

#[cfg(windows)]
pub fn send_ctrl_c(pid: u32, hard: bool) -> i32 {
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
        GenerateConsoleCtrlEvent(hard as u32, 0);
        std::thread::sleep(std::time::Duration::from_millis(400));
        FreeConsole();
    }
    0
}
#[cfg(not(windows))]
pub fn send_ctrl_c(_pid: u32, _hard: bool) -> i32 {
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

pub fn firewall_rule(name: &str) -> String {
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || " -_.".contains(*c)).collect();
    format!("Server Smithy - {}", safe)
}

/// Let friends in: add inbound Windows Firewall rules (asks for administrator approval).
pub fn open_firewall(name: &str, ports: &[(String, i64)]) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Only on Windows".into());
    }
    let rule = firewall_rule(name);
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
