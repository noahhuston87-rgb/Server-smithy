//! Asking running servers who is on, the way a game's own server list does.
//! Steam's server query (A2S) for most games, the server-list ping for Minecraft.

use crate::json::Json;
use crate::server::{Server, Status};
use crate::util;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub name: String,
    pub map: String,
    pub players: i64,
    pub max: i64,
    pub names: Vec<String>,
    pub port: i64,
    pub at: i64,
}

struct Cur<'a>(&'a [u8]);
impl Cur<'_> {
    fn u8(&mut self) -> Option<u8> {
        let (a, r) = self.0.split_first()?;
        self.0 = r;
        Some(*a)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.0 = self.0.get(n..)?;
        Some(())
    }
    fn text(&mut self) -> Option<String> {
        let i = self.0.iter().position(|b| *b == 0)?;
        let t = String::from_utf8_lossy(&self.0[..i]).into_owned();
        self.0 = &self.0[i + 1..];
        Some(t)
    }
}

fn ask(sock: &UdpSocket, req: &[u8]) -> Option<Vec<u8>> {
    let mut buf = [0u8; 4096];
    let mut q = req.to_vec();
    for _ in 0..3 {
        sock.send(&q).ok()?;
        let n = sock.recv(&mut buf).ok()?;
        if n < 5 || buf[..4] != [0xff; 4] {
            return None;
        }
        if buf[4] == b'A' && n >= 9 {
            // "Prove it's you": the same question with their number in it
            q = req.to_vec();
            if req[4] == b'U' { q.truncate(5) }
            q.extend(&buf[5..9]);
            continue;
        }
        return Some(buf[4..n].to_vec());
    }
    None
}

pub fn parse_info(b: &[u8]) -> Option<Live> {
    let mut c = Cur(b);
    if c.u8()? != b'I' {
        return None;
    }
    c.u8()?; // protocol
    let name = c.text()?;
    let map = c.text()?;
    c.text()?;
    c.text()?;
    c.skip(2)?;
    let players = c.u8()? as i64;
    let max = c.u8()? as i64;
    let bots = c.u8()? as i64;
    Some(Live { name, map, players: (players - bots).max(0), max, ..Default::default() })
}

pub fn parse_players(b: &[u8]) -> Vec<String> {
    let mut c = Cur(b);
    let mut out = vec![];
    if c.u8() != Some(b'D') {
        return out;
    }
    for _ in 0..c.u8().unwrap_or(0) {
        let Some(n) = c.u8().and_then(|_| c.text()) else { break };
        if !n.trim().is_empty() {
            out.push(n);
        }
        if c.skip(8).is_none() {
            break;
        }
    }
    out
}

/// Steam's server query.
pub fn a2s(addr: &str, port: i64, wait_ms: u64) -> Option<Live> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(wait_ms))).ok()?;
    sock.connect((addr, port as u16)).ok()?;
    let mut l = parse_info(&ask(&sock, b"\xff\xff\xff\xffTSource Engine Query\0")?)?;
    if l.players > 0 {
        l.names = ask(&sock, b"\xff\xff\xff\xffU\xff\xff\xff\xff").map(|b| parse_players(&b)).unwrap_or_default();
    }
    l.port = port;
    l.at = util::now_secs();
    Some(l)
}

fn varint(mut v: u32) -> Vec<u8> {
    let mut o = vec![];
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        o.push(if v > 0 { b | 0x80 } else { b });
        if v == 0 {
            return o;
        }
    }
}
fn read_varint(s: &mut impl Read) -> Option<u32> {
    let mut v = 0;
    for i in 0..5 {
        let mut b = [0u8];
        s.read_exact(&mut b).ok()?;
        v |= ((b[0] & 0x7f) as u32) << (7 * i);
        if b[0] & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// What Minecraft's multiplayer screen does to show a server.
pub fn minecraft(addr: &str, port: i64) -> Option<Live> {
    let a: SocketAddr = std::net::ToSocketAddrs::to_socket_addrs(&(addr, port as u16)).ok()?.next()?;
    let mut s = TcpStream::connect_timeout(&a, Duration::from_millis(1500)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut hs = vec![0u8];
    hs.extend(varint(0xffff_ffff)); // "any version"
    hs.extend(varint(addr.len() as u32));
    hs.extend(addr.as_bytes());
    hs.extend((port as u16).to_be_bytes());
    hs.push(1);
    let mut pkt = varint(hs.len() as u32);
    pkt.extend(hs);
    pkt.extend([1, 0]);
    s.write_all(&pkt).ok()?;
    read_varint(&mut s)?;
    read_varint(&mut s)?;
    let n = read_varint(&mut s)? as usize;
    if n > 1 << 20 {
        return None;
    }
    let mut b = vec![0; n];
    s.read_exact(&mut b).ok()?;
    let j = Json::parse(&String::from_utf8_lossy(&b)).ok()?;
    let p = j.get("players")?;
    Some(Live {
        name: j.get("version").map(|v| v.str_or("name", "")).unwrap_or_default(),
        players: p.i64_or("online", 0),
        max: p.i64_or("max", 0),
        names: p.get("sample").and_then(|a| a.as_arr()).map(|a| a.iter().map(|x| x.str_or("name", "")).collect()).unwrap_or_default(),
        port,
        at: util::now_secs(),
        ..Default::default()
    })
}

/// This PC's own address on its network. Some servers don't listen on 127.0.0.1.
fn lan_ip() -> Option<String> {
    let u = UdpSocket::bind("0.0.0.0:0").ok()?;
    u.connect("192.0.2.1:9").ok()?; // sends nothing, only picks the route
    Some(u.local_addr().ok()?.ip().to_string())
}

/// Ask a server of ours. Tries the port that answered last time first.
pub fn of(s: &Server, wait_ms: u64) -> Option<Live> {
    if s.is_mc() {
        return minecraft("127.0.0.1", s.port());
    }
    let last = s.rt.lock().unwrap().live.as_ref().map(|l| l.port);
    let mut ports: Vec<(i32, i64)> = s
        .all_ports()
        .iter()
        .filter(|p| p.proto != "tcp")
        .map(|p| (if Some(p.port) == last { 0 } else if p.name.to_lowercase().contains("query") { 1 } else { 2 }, p.port))
        .collect();
    ports.sort();
    ports.dedup_by_key(|p| p.1);
    let lan = lan_ip();
    ports.iter().take(5).find_map(|p| a2s("127.0.0.1", p.1, wait_ms).or_else(|| a2s(lan.as_deref()?, p.1, wait_ms)))
}

/// Keeps every running game server's player count fresh.
pub fn watch(app: Arc<crate::app::App>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(12));
        if app.quit.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        for s in app.list() {
            if s.is_mc() || s.status() != Status::Running {
                continue;
            }
            // Servers that never answer aren't asked every round
            let miss = s.rt.lock().unwrap().live_miss;
            if miss > 8 && miss % 10 != 0 {
                s.rt.lock().unwrap().live_miss += 1;
                continue;
            }
            let l = of(&s, 500);
            let mut rt = s.rt.lock().unwrap();
            match l {
                Some(l) => {
                    if l.players > 0 {
                        rt.players_since_backup = true;
                    }
                    rt.live = Some(l);
                    rt.live_miss = 0;
                }
                None => {
                    rt.live_miss += 1;
                    if rt.live_miss > 3 {
                        rt.live = None;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_answers() {
        let mut b = b"I\x11My server\0de_dust2\0csgo\0Counter-Strike\0".to_vec();
        b.extend([0, 0, 5, 16, 2, b'd', b'w', 0, 1]);
        let l = parse_info(&b).unwrap();
        assert_eq!((l.name.as_str(), l.map.as_str(), l.players, l.max), ("My server", "de_dust2", 3, 16));
        let mut p = b"D\x02\0Ann\0".to_vec();
        p.extend([0; 8]);
        p.extend(b"\x01Bob\0");
        p.extend([0; 8]);
        assert_eq!(parse_players(&p), ["Ann", "Bob"]);
        assert!(parse_info(b"I\x11cut").is_none());
    }

    #[test]
    fn challenge_and_count() {
        let srv = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut b = [0u8; 100];
            loop {
                let (n, from) = srv.recv_from(&mut b).unwrap();
                let r: Vec<u8> = if n == 25 && b[4] == b'T' {
                    b"\xff\xff\xff\xffA\x01\x02\x03\x04".to_vec()
                } else {
                    assert_eq!(&b[25..29], &[1, 2, 3, 4]);
                    b"\xff\xff\xff\xffI\x11N\0M\0f\0g\0\0\0\0\x08\0dw\0\0".to_vec()
                };
                srv.send_to(&r, from).unwrap();
            }
        });
        let l = a2s("127.0.0.1", port as i64, 800).unwrap();
        assert_eq!((l.players, l.max), (0, 8));
    }

    #[test]
    fn minecraft_ping() {
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = srv.accept().unwrap();
            let j = br#"{"version":{"name":"1.20.1"},"players":{"max":20,"online":1,"sample":[{"name":"Ann"}]}}"#;
            let mut body = vec![0];
            body.extend(varint(j.len() as u32));
            body.extend(j);
            let mut p = varint(body.len() as u32);
            p.extend(body);
            s.write_all(&p).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        let l = minecraft("127.0.0.1", port as i64).unwrap();
        assert_eq!((l.players, l.max, l.names.len()), (1, 20, 1));
    }
}
