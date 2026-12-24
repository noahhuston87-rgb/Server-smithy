//! Signing in to Steam from Server Smithy's own window. Valve's SteamCMD runs in an
//! invisible console and the password is typed into it, the way a person would: it is
//! never on a command line, in a file or in a log, and it's forgotten straight away.

use crate::app::App;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    Idle,
    /// Something is going on; the text says what.
    Working,
    /// Steam wants a code from the app or an email.
    Code,
    /// Steam wants a tap on "Approve" in the phone app.
    Phone,
    Done,
    Failed,
}
struct State {
    stage: Stage,
    msg: String,
    /// Codes typed by the user, for the attempt that is running.
    code: Option<mpsc::Sender<String>>,
    /// Which attempt this is; older ones stop when it moves on.
    run: u64,
}
static STATE: Mutex<State> = Mutex::new(State { stage: Stage::Idle, msg: String::new(), code: None, run: 0 });

fn set(run: u64, stage: Stage, msg: &str) {
    let mut s = STATE.lock().unwrap();
    if s.run == run {
        s.stage = stage;
        s.msg = msg.into();
    }
}
fn current(run: u64) -> bool {
    STATE.lock().unwrap().run == run
}
pub fn status() -> (Stage, String) {
    let s = STATE.lock().unwrap();
    (s.stage, s.msg.clone())
}
/// Stop whatever is running and start clean.
pub fn reset() {
    let mut s = STATE.lock().unwrap();
    s.run += 1;
    s.stage = Stage::Idle;
    s.msg.clear();
    s.code = None;
}
pub fn send_code(code: &str) {
    let mut s = STATE.lock().unwrap();
    if let Some(c) = &s.code {
        let _ = c.send(code.trim().to_string());
        s.stage = Stage::Working;
        s.msg = "Checking the code…".into();
    }
}

pub fn valid_name(user: &str) -> bool {
    !user.is_empty() && !user.starts_with(['-', '+']) && user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
}

pub fn start(app: &Arc<App>, user: &str, pass: String) -> Result<(), String> {
    let user = user.trim().to_string();
    if !valid_name(&user) {
        return Err("Type your Steam account name: the one you sign in with, not your profile name. It has no spaces.".into());
    }
    if pass.is_empty() || pass.chars().any(|c| c.is_control()) {
        return Err("Type your Steam password.".into());
    }
    reset();
    let (tx, rx) = mpsc::channel();
    let run = {
        let mut s = STATE.lock().unwrap();
        s.code = Some(tx);
        s.stage = Stage::Working;
        s.msg = "Getting Steam ready…".into();
        s.run
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let r = (|| {
            let exe = crate::games::ensure_steamcmd(&app, &|m| set(run, Stage::Working, m))?;
            set(run, Stage::Working, "Waiting for other Steam downloads to finish…");
            let _l = crate::games::steam_lock();
            if !current(run) {
                return Err(String::new());
            }
            set(run, Stage::Working, "Contacting Steam…");
            talk(&exe, &user, pass, &rx, run)?;
            set(run, Stage::Working, "Checking that it worked…");
            crate::games::steam_check(&app, &user)
        })();
        match r {
            Ok(()) if current(run) => {
                {
                    let mut st = app.settings.lock().unwrap();
                    st.set("steam_user", user.as_str());
                    st.set("steam_via", "");
                }
                app.save_settings();
                set(run, Stage::Done, "");
            }
            Ok(()) => {}
            Err(e) => set(run, Stage::Failed, &e),
        }
    });
    Ok(())
}

/// What SteamCMD's latest words mean.
#[derive(PartialEq, Debug)]
enum Says {
    Password,
    Code,
    Phone,
    Bad(&'static str),
    Nothing,
}
fn read(t: &str) -> Says {
    let l = t.to_lowercase();
    let has = |x: &str| l.contains(x);
    if has("invalid password") {
        Says::Bad("Steam says the account name or password is wrong. Check both and try again.")
    } else if has("rate limit") || has("too many") {
        Says::Bad("Steam has had too many tries from here. Wait about half an hour, then try again.")
    } else if has("invalid login auth code") || has("two-factor code mismatch") || has("invalid auth code") {
        Says::Bad("Steam didn't accept that code. Try again with a new one.")
    } else if has("no connection") || has("service unavailable") || has("try another cm") {
        Says::Bad("Steam can't be reached right now. Check your internet connection and try again.")
    } else if has("timeout") || has("timed out") || has("expired") {
        Says::Bad("Steam stopped waiting. Try again and approve the sign-in a bit sooner.")
    } else if has("account logon denied") && !has("code:") {
        Says::Bad("Steam refused this sign-in. Try again and enter the code it sends you.")
    } else if has("login failure") || has("failed to log") || l.lines().any(|x| x.trim_start().starts_with("error (")) {
        Says::Bad("Steam didn't accept the sign-in. Try again.")
    } else if has("code:") {
        Says::Code
    } else if has("steam mobile app") || has("confirm the login") {
        Says::Phone
    } else if has("password:") {
        Says::Password
    } else {
        Says::Nothing
    }
}

fn talk(exe: &Path, user: &str, pass: String, codes: &mpsc::Receiver<String>, run: u64) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Couldn't start Steam's sign-in: {}", e);
    let pair = native_pty_system().openpty(PtySize { rows: 60, cols: 250, pixel_width: 0, pixel_height: 0 }).map_err(|e| err(&e))?;
    let mut c = CommandBuilder::new(exe);
    c.args(["+login", user, "+quit"]);
    c.cwd(exe.parent().unwrap_or(Path::new(".")));
    let mut child = pair.slave.spawn_command(c).map_err(|e| err(&e))?;
    drop(pair.slave);
    let mut out = pair.master.try_clone_reader().map_err(|e| err(&e))?;
    let mut keys = pair.master.take_writer().map_err(|e| err(&e))?;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut b = [0u8; 4096];
        while let Ok(n) = out.read(&mut b) {
            if n == 0 || tx.send(b[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    let mut pass = Some(pass);
    let mut raw: Vec<u8> = vec![];
    let mut asked_code = false;
    let mut since = Instant::now();
    let r = loop {
        if !current(run) {
            break Err(String::new());
        }
        if since.elapsed() > Duration::from_secs(300) {
            break Err("Nothing happened for five minutes, so the sign-in was stopped. Try again.".into());
        }
        if let Ok(k) = codes.try_recv() {
            if asked_code {
                asked_code = false;
                raw.clear();
                since = Instant::now();
                if keys.write_all(format!("{}\r", k).as_bytes()).and_then(|_| keys.flush()).is_err() {
                    break Err("Steam's sign-in closed early. Try again.".into());
                }
            }
        }
        let ended = matches!(child.try_wait(), Ok(Some(_)));
        let mut got = false;
        while let Ok(b) = rx.recv_timeout(Duration::from_millis(if got { 20 } else { 150 })) {
            // Windows' console asks where the cursor is and shows nothing until it's told
            if b.windows(4).any(|w| w == b"\x1b[6n") {
                let _ = keys.write_all(b"\x1b[1;1R").and_then(|_| keys.flush());
            }
            raw.extend(b);
            got = true;
        }
        if got {
            since = Instant::now();
            match read(&crate::server::strip_ansi(&String::from_utf8_lossy(&raw))) {
                Says::Bad(m) => break Err(m.into()),
                Says::Password => {
                    // Asked again after an answer: it was wrong
                    let Some(p) = pass.take() else { break Err("Steam says the account name or password is wrong. Check both and try again.".into()) };
                    raw.clear();
                    set(run, Stage::Working, "Signing in…");
                    if keys.write_all(p.as_bytes()).and_then(|_| keys.write_all(b"\r")).and_then(|_| keys.flush()).is_err() {
                        break Err("Steam's sign-in closed early. Try again.".into());
                    }
                }
                Says::Code if !asked_code => {
                    asked_code = true;
                    set(run, Stage::Code, "");
                }
                Says::Phone => set(run, Stage::Phone, ""),
                _ => {}
            }
        }
        if ended && !got {
            break Ok(());
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    r
}

/// The account the Steam app on this PC is signed in to, to save typing it.
pub fn account_on_this_pc() -> String {
    #[cfg(windows)]
    {
        let mut c = std::process::Command::new("reg");
        c.args(["query", r"HKCU\Software\Valve\Steam", "/v", "AutoLoginUser"]);
        crate::server::hide_window(&mut c);
        if let Ok(o) = c.output() {
            return reg_value(&String::from_utf8_lossy(&o.stdout));
        }
    }
    String::new()
}
#[cfg_attr(not(windows), allow(dead_code))]
fn reg_value(t: &str) -> String {
    t.lines().find_map(|l| l.trim().strip_prefix("AutoLoginUser")).and_then(|l| l.trim().strip_prefix("REG_SZ")).map(|v| v.trim().to_string()).filter(|v| valid_name(v)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(read("Cached credentials not found.\r\n\r\npassword: "), Says::Password);
        assert_eq!(read("This account is protected by a Steam Guard mobile authenticator.\nPlease confirm the login in the Steam Mobile app on your phone."), Says::Phone);
        assert_eq!(read("Steam Guard code:"), Says::Code);
        assert_eq!(read("Two-factor code:"), Says::Code);
        assert!(matches!(read("ERROR (Invalid Password)"), Says::Bad(_)));
        assert!(matches!(read("FAILED (Rate Limit Exceeded)"), Says::Bad(_)));
        assert_eq!(read("Logging in user 'me' [U:1:0] to Steam Public..."), Says::Nothing);
        assert!(valid_name("some_name") && !valid_name("Some Name") && !valid_name("+quit"));
        assert_eq!(reg_value("\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\r\n    AutoLoginUser    REG_SZ    some_name\r\n"), "some_name");
        assert_eq!(reg_value("\r\n    AutoLoginUser    REG_SZ    \r\n"), "");
    }

    fn wait(want: Stage) -> String {
        for _ in 0..1200 {
            let (s, m) = status();
            if s == want {
                return m;
            }
            assert!(!matches!(s, Stage::Done | Stage::Failed), "{:?} {}", s, m);
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{:?}", status())
    }

    /// A stand-in for SteamCMD that hides what's typed, like the real one.
    #[cfg(unix)]
    #[test]
    fn whole_sign_in() {
        use std::os::unix::fs::PermissionsExt;
        let app = App::load(std::env::temp_dir().join(format!("smithy-steam-{}", crate::util::token().get(..8).unwrap())));
        let d = crate::games::steam_dir(&app);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("steamcmd.sh");
        std::fs::write(&f, r#"#!/bin/bash
cd "$(dirname "$0")"
for a in "$@"; do [ "$a" = "+force_install_dir" ] && { [ -f ok ] && echo "OK" || echo "Cached credentials not found."; exit; }; done
echo "Cached credentials not found."; echo; printf "password: "; read -rs p; echo
[ "$p" = 'pä$s "w^rd%' ] || { echo "ERROR (Invalid Password)"; exit 5; }
printf "Steam Guard code:"; read -r c; [ "$c" = "AB12C" ] || { echo "ERROR (Invalid Login Auth Code)"; exit 5; }
echo "Please confirm the login in the Steam Mobile app on your phone."; sleep 1; touch ok; echo "Waiting for user info...OK"
"#).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(start(&app, "Some Name", "x".into()).is_err());
        start(&app, "some_name", "wrong".into()).unwrap();
        assert!(wait_failed().contains("wrong"));
        start(&app, "some_name", "pä$s \"w^rd%".into()).unwrap();
        wait(Stage::Code);
        send_code(" AB12C ");
        wait(Stage::Phone);
        wait(Stage::Done);
        assert_eq!(app.setting("steam_user").as_str(), Some("some_name"));
        reset();
    }
    fn wait_failed() -> String {
        for _ in 0..1200 {
            if let (Stage::Failed, m) = status() {
                return m;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{:?}", status())
    }

    /// Against Valve's real SteamCMD, with an account that doesn't exist: the password has
    /// to arrive, be refused, and not be left behind in any of its files.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_steamcmd() {
        let app = App::load(std::env::temp_dir().join("smithy-steam-real"));
        let secret = "Not-A-Real-Pass 42!";
        start(&app, "server_smithy_no_such_user_7", secret.into()).unwrap();
        let m = wait_failed();
        println!("Steam answered: {}", m);
        let mut files = vec![];
        crate::util::walk_files(&crate::games::steam_dir(&app).join("logs"), &mut files);
        for f in files {
            let t = String::from_utf8_lossy(&std::fs::read(&f).unwrap_or_default()).into_owned();
            assert!(!t.contains("Not-A-Real"), "password found in {}", f.display());
            if f.ends_with("console_log.txt") {
                println!("{}", t);
            }
        }
        assert!(m.contains("wrong") || m.contains("too many"), "{}", m);
    }
}
