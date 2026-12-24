//! DepotDownloader (https://github.com/SteamRE/DepotDownloader): the way to sign in to
//! Steam by QR code. Valve's SteamCMD can't do that, so accounts signed in this way
//! download through this program instead. It keeps the sign-in itself, for this Windows user.

use crate::app::App;
use crate::server::{hide_window, Server};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const URL: &str = "https://github.com/SteamRE/DepotDownloader/releases/download/DepotDownloader_3.4.0/DepotDownloader-windows-x64.zip";
const SHA256: &str = "c2fe799c6b8cbb05743668fad98504283ddfb92a03f94b7b9d661fc3e2ddf244";

#[derive(Clone, Default)]
pub struct Qr {
    run: u64,
    /// true = dark, with the white edge included.
    pub grid: Vec<Vec<bool>>,
    pub msg: String,
    pub failed: bool,
    pub done: bool,
}
static QR: Mutex<Qr> = Mutex::new(Qr { run: 0, grid: vec![], msg: String::new(), failed: false, done: false });

pub fn qr() -> Qr {
    QR.lock().unwrap().clone()
}
pub fn cancel() {
    let mut q = QR.lock().unwrap();
    *q = Qr { run: q.run + 1, ..Default::default() };
}
fn put(run: u64, f: impl FnOnce(&mut Qr)) -> bool {
    let mut q = QR.lock().unwrap();
    if q.run == run {
        f(&mut q);
    }
    q.run == run
}

pub fn dir(app: &App) -> PathBuf {
    app.home.join("depotdownloader")
}
fn ensure(app: &App) -> Result<PathBuf, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _l = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let exe = dir(app).join(if cfg!(windows) { "DepotDownloader.exe" } else { "DepotDownloader" });
    if exe.is_file() {
        return Ok(exe);
    }
    if !cfg!(windows) {
        return Err("QR sign-in works on Windows only.".into());
    }
    std::fs::create_dir_all(dir(app)).map_err(|e| e.to_string())?;
    let z = dir(app).join("dd.zip");
    crate::jars::http_get(URL, &z)?;
    let mut c = Command::new("certutil");
    c.arg("-hashfile").arg(&z).arg("SHA256");
    hide_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    let t = String::from_utf8_lossy(&o.stdout).to_lowercase().replace(' ', "");
    if !t.lines().any(|l| l.trim() == SHA256) {
        let _ = std::fs::remove_file(&z);
        return Err("The QR sign-in tool didn't download correctly. Try again.".into());
    }
    crate::games::unpack(&z, &dir(app))?;
    let _ = std::fs::remove_file(&z);
    if exe.is_file() { Ok(exe) } else { Err("The QR sign-in tool didn't install correctly.".into()) }
}

/// Run it, handing over each line. `each` returns false to stop it early.
fn run(exe: &Path, args: &[String], mut each: impl FnMut(Option<&str>) -> bool) -> Result<i32, String> {
    let mut c = Command::new(exe);
    c.args(args).current_dir(exe.parent().unwrap_or(Path::new("."))).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut c);
    let mut ch = c.spawn().map_err(|e| format!("Couldn't run DepotDownloader: {}", e))?;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    for r in [Box::new(ch.stdout.take().unwrap()) as Box<dyn Read + Send>, Box::new(ch.stderr.take().unwrap())] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut r = std::io::BufReader::new(r);
            let mut b = vec![];
            while matches!(std::io::BufRead::read_until(&mut r, b'\n', &mut b), Ok(n) if n > 0) {
                if tx.send(std::mem::take(&mut b)).is_err() {
                    return;
                }
            }
        });
    }
    drop(tx);
    loop {
        let go = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(b) => each(Some(&text(&b))),
            Err(mpsc::RecvTimeoutError::Timeout) => each(None),
            Err(_) => break,
        };
        if !go {
            let _ = ch.kill();
            let _ = ch.wait();
            return Ok(-1);
        }
    }
    Ok(ch.wait().map_err(|e| e.to_string())?.code().unwrap_or(-1))
}
/// Windows writes to a pipe in its old character set, where a full block is DB.
fn text(b: &[u8]) -> String {
    let t = match std::str::from_utf8(b) {
        Ok(t) => t.to_string(),
        Err(_) => b.iter().map(|c| if *c == 0xDB { '\u{2588}' } else { *c as char }).collect(),
    };
    t.trim_end_matches(['\r', '\n']).to_string()
}

/// Collects the lines of a QR code drawn in text, two characters to a square.
#[derive(Default)]
struct Drawing {
    on: bool,
    rows: Vec<Vec<bool>>,
}
impl Drawing {
    fn line(&mut self, l: &str) -> Option<Vec<Vec<bool>>> {
        if l.contains("with this QR code") {
            *self = Drawing { on: true, rows: vec![] };
            return None;
        }
        if !self.on {
            return None;
        }
        let c: Vec<char> = l.chars().collect();
        let w = c.len() / 2;
        if w < 21 || c.iter().any(|x| !matches!(x, ' ' | '\u{2588}' | '?')) || self.rows.first().map(|r| r.len() != w).unwrap_or(false) {
            self.on = false;
            return None;
        }
        self.rows.push(c.chunks(2).take(w).map(|p| p[0] != ' ').collect());
        if self.rows.len() < w {
            return None;
        }
        self.on = false;
        let mut g = std::mem::take(&mut self.rows);
        // The edge is always white, whichever way round it was drawn
        if g[0][0] {
            g.iter_mut().flatten().for_each(|x| *x = !*x);
        }
        Some(g)
    }
}
fn name_in(l: &str) -> Option<String> {
    let r = l.split("-username ").nth(1)?;
    r.split_whitespace().next().filter(|n| crate::steamlogin::valid_name(n)).map(|n| n.to_string())
}

/// Show a QR code and wait until it has been scanned and approved.
pub fn start_qr(app: &Arc<App>) {
    cancel();
    let run_no = {
        let mut q = QR.lock().unwrap();
        q.msg = "Getting a QR code…".into();
        q.run
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let r = (|| -> Result<(), String> {
            let exe = ensure(&app)?;
            let args: Vec<String> = ["-qr", "-remember-password", "-app", "1007", "-manifest-only"].map(String::from).to_vec();
            let (mut d, mut user, mut ok, mut err) = (Drawing::default(), String::new(), false, String::new());
            let began = Instant::now();
            run(&exe, &args, |l| {
                if let Some(l) = l {
                    if let Some(g) = d.line(l) {
                        put(run_no, |q| q.grid = g);
                    }
                    if let Some(n) = name_in(l) {
                        user = n;
                    }
                    if l.starts_with("Failed to") || l.starts_with("Unable to") || l.starts_with("Could not") {
                        err = l.to_string();
                    }
                    // The sign-in is saved before this line; nothing more is needed here
                    if l.contains("licenses for account") {
                        ok = true;
                        return false;
                    }
                }
                began.elapsed() < Duration::from_secs(900) && put(run_no, |_| {})
            })?;
            if !put(run_no, |_| {}) {
                return Ok(());
            }
            if !ok {
                return Err(if err.is_empty() { "The QR code ran out. Press Try again for a new one.".into() } else { err });
            }
            if user.is_empty() {
                user = crate::steamlogin::account_on_this_pc();
            }
            if user.is_empty() {
                return Err("Steam didn't say which account that was. Try again, or use your password.".into());
            }
            {
                let mut st = app.settings.lock().unwrap();
                st.set("steam_user", user.as_str());
                st.set("steam_via", "qr");
            }
            app.save_settings();
            put(run_no, |q| q.done = true);
            Ok(())
        })();
        if let Err(e) = r {
            put(run_no, |q| {
                q.failed = true;
                q.grid.clear();
                q.msg = e;
            });
        }
    });
}

#[derive(Default, Debug)]
pub struct Got {
    pub ok: bool,
    pub no_sub: bool,
    pub login_bad: bool,
    pub err: String,
}
/// Download an app (or one Workshop item) into `to`. An empty user means nobody in particular.
pub fn download(app: &App, s: Option<&Server>, user: &str, id: &str, item: Option<&str>, branch: &str, to: &Path) -> Result<Got, String> {
    let exe = ensure(app)?;
    let mut a: Vec<String> = vec!["-app".into(), id.into(), "-dir".into(), to.to_string_lossy().into_owned(), "-validate".into()];
    if !user.is_empty() {
        a.extend(["-username".into(), user.into(), "-remember-password".into()]);
    }
    if let Some(i) = item {
        a.extend(["-pubfile".into(), i.into()]);
    } else if !branch.is_empty() {
        a.extend(["-branch".into(), branch.into()]);
    }
    let mut g = Got::default();
    let mut shown = Instant::now() - Duration::from_secs(5);
    let mut part = 0;
    let code = run(&exe, &a, |l| {
        let Some(l) = l else { return true };
        let t = l.trim();
        let low = t.to_lowercase();
        if low.starts_with("downloading depot ") && !low.ends_with("manifest") {
            part += 1;
        }
        if let Some(p) = t.split('%').next().filter(|_| t.contains("% ")).and_then(|p| p.parse::<f32>().ok()) {
            if let (Some(s), true) = (s, shown.elapsed() > Duration::from_secs(1)) {
                shown = Instant::now();
                s.set_progress(&format!("Downloading part {} ({:.0}%)", part.max(1), p), p / 100.0);
            }
            return true;
        }
        if low.contains("not available from this account") {
            g.no_sub = true;
        }
        // It would wait for a password nobody can type here
        if low.contains("access token was rejected") || low.contains("enter account password") || low.starts_with("unable to login") || low.starts_with("failed to authenticate") {
            g.login_bad = true;
            g.err = t.into();
        } else if low.starts_with("error") || low.contains("aborting") || low.contains("not completely downloaded") {
            g.err = t.into();
        }
        if let (Some(s), false) = (s, t.is_empty() || low.starts_with("validating") || low.starts_with("pre-allocating")) {
            s.push_line(format!("[Steam] {}", if user.is_empty() { t.to_string() } else { t.replace(user, "(your account)") }));
        }
        !low.contains("enter account password")
    })?;
    g.ok = code == 0 && !g.login_bad && !g.err.contains("not completely");
    if g.ok {
        g.no_sub = false;
    }
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_drawing() {
        for flip in [false, true] {
            let mut d = Drawing::default();
            assert!(d.line("Use the Steam Mobile App to sign in with this QR code:").is_none());
            let mut out = None;
            for y in 0..29 {
                let l: String = (0..29).map(|x| if ((x + y) % 3 == 0 && x > 3 && y > 3) != flip { "\u{2588}\u{2588}" } else { "  " }).collect();
                out = d.line(&l);
            }
            let g = out.unwrap();
            assert!(g.len() == 29 && !g[0][0] && g[5][4] && !g[5][5]);
        }
        assert_eq!(text(b"\xDB\xDB  \r\n"), "\u{2588}\u{2588}  ");
        assert_eq!(name_in("Success! Next time you can login with -username some_name -remember-password instead of -qr.").as_deref(), Some("some_name"));
    }

    /// The real thing: Steam hands out a QR code, and a small free download arrives.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_qr() {
        let app = App::load(std::env::temp_dir().join("smithy-qr-real"));
        start_qr(&app);
        for _ in 0..900 {
            let q = qr();
            assert!(!q.failed, "{}", q.msg);
            if !q.grid.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let g = qr().grid;
        for r in &g {
            println!("{}", r.iter().map(|x| if *x { "##" } else { "  " }).collect::<String>());
        }
        // A corner marker sits just inside the white edge
        let e = (0..g.len()).find(|i| g[*i][*i]).expect("no QR code came");
        assert!((0..7).all(|i| g[e][e + i] && g[e + 6][e + i] && g[e + i][e]) && !g[e + 1][e + 1] && g[e + 3][e + 3]);
        cancel();
        let to = app.home.join("small");
        let r = download(&app, None, "", "1007", None, "", &to).unwrap();
        let mut f = vec![];
        crate::util::walk_files(&to, &mut f);
        println!("{:?}, {} files", r, f.len());
        assert!(r.ok && f.iter().any(|x| x.extension().map(|e| e == "dll").unwrap_or(false)));
    }
}
