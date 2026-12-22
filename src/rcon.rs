//! Remote consoles for games that don't read typed commands: Source, GoldSrc, Quake,
//! BattlEye and telnet. One background thread per running server.

use crate::server::{Server, Status};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Target {
    pub kind: String,
    pub port: u16,
    pub password: String,
    pub login: String,
}

fn addr(p: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], p))
}

/// Keep a connection to the server's console while it runs; send commands from `rx`.
/// `on_ready` runs once, the first time the console answers.
pub fn run(s: Arc<Server>, t: Target, rx: Receiver<String>, on_ready: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut said = false;
        let up = |s: &Server| matches!(s.status(), Status::Starting | Status::Running | Status::Stopping);
        let start = Instant::now();
        while up(&s) && start.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(250));
        }
        while up(&s) {
            let ready = || {
                on_ready();
            };
            let r = match t.kind.as_str() {
                "SourceRCON" => source(&s, &t, &rx, &ready),
                "TelnetRCON" => telnet(&s, &t, &rx, &ready),
                "BattlEyeRCON" => battleye(&s, &t, &rx, &ready),
                _ => udp_text(&s, &t, &rx, &ready),
            };
            match r {
                Err(Stop::Closed) => return,
                Err(Stop::BadPassword) => {
                    s.note("The server's remote console refused the admin password, so typed commands won't work. Check the admin/RCON password in the config files.");
                    return;
                }
                Err(Stop::Lost) => {}
                Ok(()) => return,
            }
            if !said && start.elapsed() > Duration::from_secs(300) {
                said = true;
                s.note(&format!("The remote console on port {} hasn't answered yet; typed commands won't work until it does.", t.port));
            }
            // Commands typed meanwhile can't be delivered.
            let wait = Instant::now();
            while wait.elapsed() < Duration::from_secs(4) {
                match rx.recv_timeout(Duration::from_millis(400)) {
                    Ok(_) => s.note("The server's console isn't connected yet - try again in a moment."),
                    Err(RecvTimeoutError::Disconnected) => return,
                    _ => {}
                }
            }
        }
    });
}

enum Stop {
    Closed,
    Lost,
    BadPassword,
}
type R = Result<(), Stop>;

fn say(s: &Arc<Server>, text: &str) {
    for l in text.lines().map(|l| l.trim_end()).filter(|l| !l.is_empty()) {
        s.on_line(l.trim_matches('\0').to_string());
    }
}

fn pkt(id: i32, ty: i32, body: &str) -> Vec<u8> {
    let mut p = vec![];
    p.extend((body.len() as i32 + 10).to_le_bytes());
    p.extend(id.to_le_bytes());
    p.extend(ty.to_le_bytes());
    p.extend(body.as_bytes());
    p.extend([0, 0]);
    p
}
/// Pull one complete packet out of the buffer.
fn take_pkt(b: &mut Vec<u8>) -> Option<(i32, i32, String)> {
    if b.len() < 4 {
        return None;
    }
    let n = i32::from_le_bytes(b[..4].try_into().unwrap());
    if !(10..=1 << 20).contains(&n) {
        b.clear();
        return None;
    }
    let n = n as usize;
    if b.len() < 4 + n {
        return None;
    }
    let p: Vec<u8> = b.drain(..4 + n).collect();
    let id = i32::from_le_bytes(p[4..8].try_into().unwrap());
    let ty = i32::from_le_bytes(p[8..12].try_into().unwrap());
    Some((id, ty, String::from_utf8_lossy(&p[12..p.len() - 2]).into_owned()))
}

fn source(s: &Arc<Server>, t: &Target, rx: &Receiver<String>, ready: &dyn Fn()) -> R {
    let mut c = TcpStream::connect_timeout(&addr(t.port), Duration::from_secs(2)).map_err(|_| Stop::Lost)?;
    c.set_read_timeout(Some(Duration::from_millis(150))).ok();
    c.write_all(&pkt(7, 3, &t.password)).map_err(|_| Stop::Lost)?;
    let mut buf = vec![];
    let mut tmp = [0u8; 8192];
    let mut authed = false;
    let begun = Instant::now();
    loop {
        match c.read(&mut tmp) {
            Ok(0) => return Err(Stop::Lost),
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return Err(Stop::Lost),
        }
        while let Some((id, ty, body)) = take_pkt(&mut buf) {
            if !authed {
                if ty == 2 {
                    if id == -1 {
                        return Err(Stop::BadPassword);
                    }
                    authed = true;
                    ready();
                }
            } else {
                say(s, &body);
            }
        }
        if !authed {
            if begun.elapsed() > Duration::from_secs(8) {
                return Err(Stop::Lost);
            }
            continue;
        }
        match rx.try_recv() {
            Ok(cmd) => c.write_all(&pkt(9, 2, &cmd)).map_err(|_| Stop::Lost)?,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(Stop::Closed),
            _ => {}
        }
    }
}

fn telnet(s: &Arc<Server>, t: &Target, rx: &Receiver<String>, ready: &dyn Fn()) -> R {
    let mut c = TcpStream::connect_timeout(&addr(t.port), Duration::from_secs(2)).map_err(|_| Stop::Lost)?;
    c.set_read_timeout(Some(Duration::from_millis(150))).ok();
    let login = if t.login.is_empty() { t.password.clone() } else { t.login.replace("{0}", &t.password) };
    std::thread::sleep(Duration::from_millis(300));
    c.write_all(format!("{}\r\n", login).as_bytes()).map_err(|_| Stop::Lost)?;
    ready();
    let mut buf: Vec<u8> = vec![];
    let mut tmp = [0u8; 4096];
    loop {
        match c.read(&mut tmp) {
            Ok(0) => return Err(Stop::Lost),
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return Err(Stop::Lost),
        }
        while let Some(i) = buf.iter().position(|b| *b == b'\n') {
            let l: Vec<u8> = buf.drain(..=i).collect();
            say(s, &String::from_utf8_lossy(&l));
        }
        match rx.try_recv() {
            Ok(cmd) => c.write_all(format!("{}\r\n", cmd).as_bytes()).map_err(|_| Stop::Lost)?,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(Stop::Closed),
            _ => {}
        }
    }
}

/// GoldSrc and Quake: one UDP packet per command.
fn udp_text(s: &Arc<Server>, t: &Target, rx: &Receiver<String>, ready: &dyn Fn()) -> R {
    let u = UdpSocket::bind("0.0.0.0:0").map_err(|_| Stop::Lost)?;
    u.connect(addr(t.port)).map_err(|_| Stop::Lost)?;
    u.set_read_timeout(Some(Duration::from_millis(300))).ok();
    let gold = t.kind == "GoldSrcRCON";
    let mut b = [0u8; 65536];
    let recv = |b: &mut [u8]| -> Option<String> {
        let n = u.recv(b).ok()?;
        Some(String::from_utf8_lossy(&b[4.min(n)..n]).trim_matches('\0').to_string())
    };
    // Probe until the server answers.
    let probe: &[u8] = if gold { b"\xff\xff\xff\xffchallenge rcon\n" } else { b"\xff\xff\xff\xffgetstatus\n" };
    u.send(probe).map_err(|_| Stop::Lost)?;
    if recv(&mut b).is_none() {
        return Err(Stop::Lost);
    }
    ready();
    loop {
        let cmd = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(c) => c,
            Err(RecvTimeoutError::Disconnected) => return Err(Stop::Closed),
            Err(_) => {
                if !s.is_running() {
                    return Ok(());
                }
                continue;
            }
        };
        let line = if gold {
            u.send(probe).ok();
            let ch = recv(&mut b).unwrap_or_default();
            let num = ch.split_whitespace().last().unwrap_or("").to_string();
            format!("rcon {} \"{}\" {}\n", num, t.password, cmd)
        } else {
            format!("rcon {} {}\n", t.password, cmd)
        };
        let mut p = vec![0xff, 0xff, 0xff, 0xff];
        p.extend(line.as_bytes());
        u.send(&p).ok();
        while let Some(r) = recv(&mut b) {
            say(s, r.strip_prefix("print\n").or(r.strip_prefix('l')).unwrap_or(&r));
        }
    }
}

fn be(payload: &[u8]) -> Vec<u8> {
    let mut d = vec![0xff];
    d.extend(payload);
    let mut p = b"BE".to_vec();
    p.extend(crate::deflate::crc32(&d).to_le_bytes());
    p.extend(d);
    p
}

fn battleye(s: &Arc<Server>, t: &Target, rx: &Receiver<String>, ready: &dyn Fn()) -> R {
    let u = UdpSocket::bind("0.0.0.0:0").map_err(|_| Stop::Lost)?;
    u.connect(addr(t.port)).map_err(|_| Stop::Lost)?;
    u.set_read_timeout(Some(Duration::from_millis(250))).ok();
    let mut login = vec![0u8];
    login.extend(t.password.as_bytes());
    u.send(&be(&login)).map_err(|_| Stop::Lost)?;
    let mut b = [0u8; 65536];
    let mut authed = false;
    let mut seq = 0u8;
    let mut last = Instant::now();
    let begun = Instant::now();
    loop {
        if let Ok(n) = u.recv(&mut b) {
            if n >= 9 && &b[..2] == b"BE" {
                match b[7] {
                    0 => {
                        if b[8] != 1 {
                            return Err(Stop::BadPassword);
                        }
                        authed = true;
                        ready();
                    }
                    1 => {
                        let body = &b[9..n];
                        let body = if body.len() > 3 && body[0] == 0 { &body[3..] } else { body };
                        say(s, &String::from_utf8_lossy(body));
                    }
                    2 => {
                        u.send(&be(&[2, b[8]])).ok();
                        say(s, &String::from_utf8_lossy(&b[9..n]));
                    }
                    _ => {}
                }
            }
        }
        if !authed {
            if begun.elapsed() > Duration::from_secs(4) {
                return Err(Stop::Lost);
            }
            continue;
        }
        let cmd = match rx.try_recv() {
            Ok(c) => Some(c),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(Stop::Closed),
            _ if last.elapsed() > Duration::from_secs(30) => Some(String::new()),
            _ => None,
        };
        if let Some(c) = cmd {
            let mut p = vec![1, seq];
            p.extend(c.as_bytes());
            u.send(&be(&p)).map_err(|_| Stop::Lost)?;
            seq = seq.wrapping_add(1);
            last = Instant::now();
        }
        if !s.is_running() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_packets() {
        let mut b = pkt(7, 3, "secret");
        b.extend(pkt(9, 0, "hello"));
        assert_eq!(take_pkt(&mut b), Some((7, 3, "secret".into())));
        b.truncate(10);
        assert_eq!(take_pkt(&mut b), None);
    }
}
