//! Sleep mode: stop an empty server to save power, answer the Minecraft server-list
//! ping on its port ("Sleeping"), and start it again when someone tries to join.

use crate::server::Server;
use crate::util;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

fn read_varint(s: &mut TcpStream) -> Option<i32> {
    let mut v: i32 = 0;
    for i in 0..5 {
        let mut b = [0u8; 1];
        s.read_exact(&mut b).ok()?;
        v |= ((b[0] & 0x7F) as i32) << (7 * i);
        if b[0] & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn varint(mut v: i32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v = ((v as u32) >> 7) as i32;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn packet(id: i32, body: &[u8]) -> Vec<u8> {
    let mut inner = vec![];
    varint(id, &mut inner);
    inner.extend_from_slice(body);
    let mut out = vec![];
    varint(inner.len() as i32, &mut out);
    out.extend(inner);
    out
}

fn mc_string(s: &str) -> Vec<u8> {
    let mut out = vec![];
    varint(s.len() as i32, &mut out);
    out.extend_from_slice(s.as_bytes());
    out
}

fn read_packet(s: &mut TcpStream) -> Option<(i32, Vec<u8>)> {
    let len = read_varint(s)?;
    if !(1..=65536).contains(&len) {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    s.read_exact(&mut buf).ok()?;
    // packet id is a varint at the start
    let mut id: i32 = 0;
    let mut i = 0;
    while i < 5 && i < buf.len() {
        id |= ((buf[i] & 0x7F) as i32) << (7 * i);
        if buf[i] & 0x80 == 0 {
            i += 1;
            break;
        }
        i += 1;
    }
    Some((id, buf[i..].to_vec()))
}

fn parse_varint(b: &[u8], pos: &mut usize) -> i32 {
    let mut v: i32 = 0;
    for i in 0..5 {
        let Some(&x) = b.get(*pos) else { return v };
        *pos += 1;
        v |= ((x & 0x7F) as i32) << (7 * i);
        if x & 0x80 == 0 {
            break;
        }
    }
    v
}

/// Handle one connection. Returns true if someone tried to join (wake up).
fn handle(server: &Server, mut s: TcpStream) -> bool {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let Some((id, body)) = read_packet(&mut s) else { return false };
    if id != 0 {
        return false;
    }
    let mut pos = 0;
    let proto = parse_varint(&body, &mut pos);
    let alen = parse_varint(&body, &mut pos) as usize;
    pos += alen + 2;
    let next = parse_varint(&body, &mut pos);
    let props = server.props();
    let motd = props.get("motd").unwrap_or_else(|| "A Minecraft Server".into());
    if next == 1 {
        // status request
        let _ = read_packet(&mut s);
        let mut desc = String::new();
        crate::json::escape(&format!("\u{a7}7[\u{a7}bSleeping\u{a7}7] \u{a7}r{}\n\u{a7}eJoin to wake it up - takes about a minute", motd.lines().next().unwrap_or("")), &mut desc);
        let maxp = props.get("max-players").unwrap_or_else(|| "20".into());
        let mut json = format!(
            "{{\"version\":{{\"name\":\"Sleeping\",\"protocol\":{}}},\"players\":{{\"max\":{},\"online\":0,\"sample\":[]}},\"description\":{{\"text\":{}}}",
            proto,
            maxp.trim().parse::<i64>().unwrap_or(20),
            desc
        );
        if let Ok(icon) = std::fs::read(server.dir().join("server-icon.png")) {
            json.push_str(&format!(",\"favicon\":\"data:image/png;base64,{}\"", base64(&icon)));
        }
        json.push('}');
        let _ = s.write_all(&packet(0, &mc_string(&json)));
        if let Some((1, ping)) = read_packet(&mut s) {
            let _ = s.write_all(&packet(1, &ping));
        }
        false
    } else if next == 2 {
        let msg = "{\"text\":\"\",\"extra\":[{\"text\":\"Server is waking up!\\n\\n\",\"color\":\"green\",\"bold\":true},{\"text\":\"It was sleeping to save power. Rejoin in about 60 seconds.\",\"color\":\"gray\"}]}";
        let _ = s.write_all(&packet(0, &mc_string(msg)));
        let _ = s.flush();
        std::thread::sleep(Duration::from_millis(200));
        true
    } else {
        false
    }
}

pub fn base64(d: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

/// Start listening on the server's port while it sleeps.
pub fn start_listener(server: Arc<Server>) {
    let port = server.port() as u16;
    std::thread::spawn(move || {
        // The server process may take a moment to release the port.
        let mut listener = None;
        for _ in 0..40 {
            match TcpListener::bind(("0.0.0.0", port)) {
                Ok(l) => {
                    listener = Some(l);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
            if !server.rt.lock().unwrap().sleeping {
                return;
            }
        }
        let Some(l) = listener else {
            server.note(&format!("Sleep mode couldn't listen on port {}; starting the server again.", port));
            server.rt.lock().unwrap().sleeping = false;
            let _ = server.start();
            return;
        };
        let _ = l.set_nonblocking(true);
        server.note(&format!("Sleeping. Players see it as \"Sleeping\" in their server list; joining wakes it up (port {}).", port));
        loop {
            if !server.rt.lock().unwrap().sleeping {
                return; // started by hand
            }
            match l.accept() {
                Ok((s, addr)) => {
                    let _ = s.set_nonblocking(false);
                    if handle(&server, s) {
                        server.note(&format!("Someone tried to join from {} - waking up!", addr.ip()));
                        drop(l);
                        server.rt.lock().unwrap().sleeping = false;
                        std::thread::sleep(Duration::from_millis(300));
                        if let Err(e) = server.start() {
                            server.note(&format!("Couldn't wake up: {}", e));
                        }
                        return;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
    });
}

/// Called every second for running servers.
pub fn tick(server: &Arc<Server>) {
    if !server.is_mc() {
        return; // sleep mode answers Minecraft's server list only
    }
    let p = server.p();
    let (online_empty, empty_since, busy) = {
        let mut rt = server.rt.lock().unwrap();
        if !rt.online.is_empty() {
            rt.empty_since = util::now_secs();
        }
        (rt.online.is_empty(), rt.empty_since, rt.backup_running)
    };
    if !p.get("sleep").map(|s| s.bool_or("enabled", false)).unwrap_or(false) || !online_empty || busy {
        return;
    }
    let mins = p.get("sleep").map(|s| s.i64_or("minutes", 15)).unwrap_or(15).max(1);
    if util::now_secs() - empty_since >= mins * 60 {
        server.note(&format!("Nobody has been online for {} minutes - going to sleep to save power.", mins));
        {
            let mut rt = server.rt.lock().unwrap();
            rt.sleep_requested = true;
        }
        server.stop();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn b64() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
    }
}
