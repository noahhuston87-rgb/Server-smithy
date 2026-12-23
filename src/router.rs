//! Letting friends in: opening ports on routers that allow it (UPnP), and working out
//! what is still in the way.

use crate::app::App;
use crate::json::Json;
use crate::server::{hide_window, Server, Status};
use crate::util;
use std::net::{Ipv4Addr, UdpSocket};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Gateway {
    control: String,
    service: String,
    /// This PC's address on the router's network.
    pub me: String,
}
static FOUND: Mutex<Option<(Instant, Option<Gateway>)>> = Mutex::new(None);

fn private(ip: &str) -> bool {
    ip.parse::<Ipv4Addr>().map(|i| i.is_private() || i.is_link_local() || i.is_loopback()).unwrap_or(false)
}
/// Addresses internet providers share between customers.
fn shared(ip: &str) -> bool {
    ip.parse::<Ipv4Addr>().map(|i| i.octets()[0] == 100 && (64..128).contains(&i.octets()[1])).unwrap_or(false)
}
fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("").to_string()
}

fn between<'a>(t: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = t.find(a)? + a.len();
    Some(t[i..].split(b).next()?.trim())
}

/// Find the "open a port" address in a router's description of itself.
pub fn control_url(xml: &str, location: &str) -> Option<(String, String)> {
    let mut best: Option<(String, String)> = None;
    for part in xml.split("<service>").skip(1) {
        let part = part.split("</service>").next().unwrap_or("");
        let ty = between(part, "<serviceType>", "<")?.to_string();
        if !ty.contains(":WANIPConnection:") && !ty.contains(":WANPPPConnection:") {
            continue;
        }
        let u = between(part, "<controlURL>", "<")?;
        let root = {
            let base = between(xml, "<URLBase>", "<").filter(|b| b.starts_with("http")).unwrap_or(location);
            let i = base.find("://")? + 3;
            let end = base[i..].find('/').map(|e| i + e).unwrap_or(base.len());
            base[..end].to_string()
        };
        let full = if u.starts_with("http") { u.to_string() } else { format!("{}/{}", root, u.trim_start_matches('/')) };
        if best.is_none() || ty.contains("WANIPConnection") {
            best = Some((full, ty));
        }
    }
    best
}

fn curl(args: &[&str]) -> Option<String> {
    let mut c = Command::new("curl");
    c.args(["-sS", "--max-time", "6", "--noproxy", "*"]).args(args);
    hide_window(&mut c);
    let o = c.output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn search() -> Option<Gateway> {
    let mut mine: Vec<String> = crate::appops::addresses().iter().filter(|a| !a.bool_or("tailscale", false)).map(|a| a.str_or("ip", "")).filter(|i| private(i)).collect();
    mine.push("0.0.0.0".into());
    let mut seen: Vec<String> = vec![];
    for ip in mine {
        let Ok(s) = UdpSocket::bind((ip.as_str(), 0)) else { continue };
        let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
        for st in ["urn:schemas-upnp-org:device:InternetGatewayDevice:1", "urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:device:InternetGatewayDevice:2"] {
            let _ = s.send_to(format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n").as_bytes(), "239.255.255.250:1900");
        }
        let t = Instant::now();
        let mut b = [0u8; 2048];
        while t.elapsed() < Duration::from_millis(2600) {
            let Ok((n, from)) = s.recv_from(&mut b) else { continue };
            let r = String::from_utf8_lossy(&b[..n]).into_owned();
            let Some(loc) = r.lines().find(|l| l.to_lowercase().starts_with("location:")).map(|l| l[9..].trim().to_string()) else { continue };
            // Only the box that answered, on the home network
            if seen.contains(&loc) || !loc.starts_with("http://") || host_of(&loc) != from.ip().to_string() || !private(&host_of(&loc)) {
                continue;
            }
            seen.push(loc.clone());
            let Some((control, service)) = curl(&[&loc]).and_then(|x| control_url(&x, &loc)) else { continue };
            if host_of(&control) != host_of(&loc) {
                continue;
            }
            let me = UdpSocket::bind("0.0.0.0:0").and_then(|u| u.connect(from).and_then(|_| u.local_addr())).map(|a| a.ip().to_string()).ok()?;
            return Some(Gateway { control, service, me });
        }
    }
    None
}

/// The router, if it lets programs open ports.
pub fn gateway(fresh: bool) -> Option<Gateway> {
    let mut f = FOUND.lock().unwrap();
    if let Some((t, g)) = &*f {
        if !fresh && t.elapsed() < Duration::from_secs(if g.is_some() { 600 } else { 60 }) {
            return g.clone();
        }
    }
    let g = search();
    *f = Some((Instant::now(), g.clone()));
    g
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
fn soap(g: &Gateway, action: &str, args: &[(&str, String)]) -> Result<String, String> {
    let a: String = args.iter().map(|(k, v)| format!("<{k}>{}</{k}>", esc(v))).collect();
    let body = format!("<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{}\">{a}</u:{action}></s:Body></s:Envelope>", g.service);
    let r = curl(&["-H", "Content-Type: text/xml; charset=\"utf-8\"", "-H", &format!("SOAPAction: \"{}#{}\"", g.service, action), "--data-binary", &body, &g.control]).ok_or("The router didn't answer.")?;
    if let Some(c) = between(&r, "<errorCode>", "<") {
        let d = between(&r, "<errorDescription>", "<").unwrap_or("").to_string();
        return Err(match c {
            "718" => "The router already sends this port to another device.".into(),
            "606" | "501" => "The router refused. Port opening may be switched off in its settings (look for UPnP).".into(),
            _ => format!("The router refused ({} {}).", c, d),
        });
    }
    Ok(r)
}

pub fn router_ip(g: &Gateway) -> Option<String> {
    soap(g, "GetExternalIPAddress", &[]).ok().and_then(|r| between(&r, "<NewExternalIPAddress>", "<").map(|x| x.to_string())).filter(|x| !x.is_empty())
}

/// Who the router sends a port to: (device address, description).
fn mapping(g: &Gateway, port: i64, proto: &str) -> Option<(String, String)> {
    let r = soap(g, "GetSpecificPortMappingEntry", &[("NewRemoteHost", String::new()), ("NewExternalPort", port.to_string()), ("NewProtocol", proto.to_uppercase())]).ok()?;
    Some((between(&r, "<NewInternalClient>", "<")?.to_string(), between(&r, "<NewPortMappingDescription>", "<").unwrap_or("").to_string()))
}

const TAG: &str = "Server Smithy";

/// The ports players use: (proto, port), "both" split in two.
pub fn public_ports(s: &Server) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = if s.is_mc() {
        vec![("tcp".into(), s.port())]
    } else {
        s.all_ports()
            .iter()
            .filter(|p| crate::web::public_port(&p.name))
            .flat_map(|p| if p.proto == "both" { vec![("tcp".to_string(), p.port), ("udp".to_string(), p.port)] } else { vec![(p.proto.clone(), p.port)] })
            .collect()
    };
    v.sort();
    v.dedup();
    v
}

pub fn open(s: &Server) -> Result<String, String> {
    let g = gateway(false).ok_or("Your router doesn't let programs open ports (UPnP is off or missing). Forward them in the router's settings instead.")?;
    let ports = public_ports(s);
    for (proto, port) in &ports {
        if let Some((who, _)) = mapping(&g, *port, proto) {
            if who == g.me {
                continue;
            }
            return Err(format!("The router already sends port {} to another device ({}). Change this server's port, or remove that rule in the router.", port, who));
        }
        let args = |lease: &str| {
            vec![
                ("NewRemoteHost", String::new()),
                ("NewExternalPort", port.to_string()),
                ("NewProtocol", proto.to_uppercase()),
                ("NewInternalPort", port.to_string()),
                ("NewInternalClient", g.me.clone()),
                ("NewEnabled", "1".into()),
                ("NewPortMappingDescription", format!("{} {}", TAG, port)),
                ("NewLeaseDuration", lease.to_string()),
            ]
        };
        // Some routers only take a limited time, most only "until removed"
        soap(&g, "AddPortMapping", &args("0")).or_else(|_| soap(&g, "AddPortMapping", &args("86400")))?;
    }
    Ok(format!("Your router now lets players in on {}.", ports.iter().map(|p| format!("{} {}", p.1, p.0.to_uppercase())).collect::<Vec<_>>().join(", ")))
}

/// Take back only what we opened.
pub fn close(s: &Server) {
    let Some(g) = gateway(false) else { return };
    for (proto, port) in public_ports(s) {
        if mapping(&g, port, &proto).map(|m| m.0 == g.me && m.1.starts_with(TAG)).unwrap_or(false) {
            let _ = soap(&g, "DeletePortMapping", &[("NewRemoteHost", String::new()), ("NewExternalPort", port.to_string()), ("NewProtocol", proto.to_uppercase())]);
        }
    }
}

pub fn wanted(s: &Server) -> bool {
    s.p().bool_or("router_open", false)
}
/// Called when a server starts or stops.
pub fn follow(s: &Arc<Server>, up: bool) {
    if !wanted(s) {
        return;
    }
    let s = s.clone();
    std::thread::spawn(move || {
        if up {
            match open(&s) {
                Ok(m) => s.note(&m),
                Err(e) => s.note(&format!("Couldn't open the ports on the router: {}", e)),
            }
        } else {
            close(&s);
        }
    });
}

pub fn set(s: &Arc<Server>, on: bool) -> Result<String, String> {
    let m = if on {
        let m = open(s)?;
        if !s.is_running() {
            close(s);
            "Your router allows it. The ports open when this server starts and close when it stops.".into()
        } else {
            m
        }
    } else {
        close(s);
        "The ports are closed on the router again.".into()
    };
    s.profile.lock().unwrap().set("router_open", on);
    s.save_profile();
    Ok(m)
}

/// Does Windows Firewall let players in? None when we can't tell.
fn firewall(s: &Server) -> Option<bool> {
    if !cfg!(windows) {
        return None;
    }
    let exe = if s.is_mc() { crate::jars::java_path(s) } else { crate::games::of(s).and_then(|g| crate::games::run_path(s, &g)).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() };
    let q = |t: &str| t.replace('\'', "''");
    let ps = format!(
        "$r = @(Get-NetFirewallRule -DisplayName '{}' -ErrorAction SilentlyContinue); $e='{}'; if ($e) {{ $r += @(Get-NetFirewallApplicationFilter -Program $e -ErrorAction SilentlyContinue | Get-NetFirewallRule) }}; $off = @(Get-NetFirewallProfile | Where-Object Enabled -eq 'True').Count -eq 0; $in = @($r | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Enabled -eq 'True' }}); if ($off) {{ 'yes' }} elseif (@($in | Where-Object Action -eq 'Block').Count) {{ 'no' }} elseif (@($in | Where-Object Action -eq 'Allow').Count) {{ 'yes' }} else {{ 'no' }}",
        q(&crate::sys::firewall_rule(&s.name())),
        q(&exe)
    );
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
    hide_window(&mut c);
    let o = c.output().ok()?;
    match String::from_utf8_lossy(&o.stdout).trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

/// "Can friends join?" Each step: title, state (ok, bad, warn, info), what it means, and a fix.
pub fn check(_app: &Arc<App>, s: &Arc<Server>) -> Json {
    let mut out: Vec<Json> = vec![];
    let mut add = |title: &str, state: &str, text: String, fix: &str| out.push(Json::obj().with("title", title).with("state", state).with("text", text).with("fix", fix));
    let ports = public_ports(s);
    let list = ports.iter().map(|p| format!("{} {}", p.1, p.0.to_uppercase())).collect::<Vec<_>>().join(", ");
    let up = s.status() == Status::Running;
    if up {
        let live = crate::query::of(s, 900);
        let l = crate::sys::listening();
        let n = ports.iter().filter(|p| l.iter().any(|x| x.1 == p.1)).count();
        if let Some(l) = live {
            add("The server answers", "ok", format!("It replied like it would to a player{}.", if l.max > 0 { format!(": {} of {} on", l.players, l.max) } else { String::new() }), "");
        } else if n > 0 {
            add("The server is listening", "ok", "Its port is open on this PC.".into(), "");
        } else {
            add("The server isn't listening yet", "bad", format!("Nothing answers on {}. It may still be loading. If it stays like this, look in the Console.", list), "");
        }
    } else {
        add("The server is off", "bad", "Start it first. Friends can only join while it runs.".into(), "start");
    }
    match firewall(s) {
        Some(true) => add("Windows Firewall lets players in", "ok", String::new(), ""),
        Some(false) => add("Windows Firewall is blocking it", "bad", "Nobody outside this PC gets in until the firewall allows it.".into(), "firewall"),
        None => {}
    }
    let gw = gateway(true);
    let public = crate::launchers::public_ip();
    let me = gw.as_ref().map(|g| g.me.clone()).or_else(|| crate::appops::addresses().into_iter().filter(|a| !a.bool_or("tailscale", false)).map(|a| a.str_or("ip", "")).find(|i| private(i))).unwrap_or_default();
    match &gw {
        Some(g) => {
            let maps: Vec<Option<(String, String)>> = ports.iter().map(|p| mapping(g, p.1, &p.0)).collect();
            if maps.iter().all(|m| m.as_ref().map(|m| m.0 == g.me).unwrap_or(false)) {
                add("Your router sends players here", "ok", format!("Ports {} go to this PC.", list), "");
            } else if let Some(m) = maps.iter().flatten().find(|m| m.0 != g.me) {
                add("Your router sends the port somewhere else", "bad", format!("It goes to {} instead of this PC ({}).", m.0, g.me), "");
            } else {
                add("Your router doesn't list these ports", if wanted(s) && !up { "info" } else { "warn" }, format!("Server Smithy can open {} for you while the server runs. If you forwarded them by hand in the router, you can ignore this.", list), "router");
            }
            if let Some(w) = router_ip(g) {
                if shared(&w) || private(&w) || public.as_ref().map(|p| *p != w).unwrap_or(false) {
                    add("Your internet connection is shared", "bad", format!("Your router's own address ({}) isn't the one the internet sees{}. Forwarding ports won't be enough: ask your provider for a public IP address, or have friends join over Tailscale.", w, public.as_ref().map(|p| format!(" ({})", p)).unwrap_or_default()), "");
                }
            }
        }
        None => add("Forward the ports on your router", "warn", format!("Your router doesn't let programs do it, so it's by hand: open the router's settings and send {} to {}. If you've done that already, you're set.", list, if me.is_empty() { "this PC".into() } else { me.clone() }), ""),
    }
    if up {
        if let Some(ip) = public.as_ref().filter(|ip| ip.contains('.')) {
            if s.is_mc() {
                // A public Minecraft status service tries to reach it from outside
                match crate::newsrv::get_json(&format!("https://api.mcstatus.io/v2/status/java/{}:{}", ip, s.port()), &[]) {
                    Ok(j) if j.bool_or("online", false) => add("Reached from the internet", "ok", format!("mcstatus.io could see your server at {}:{}. Friends can join.", ip, s.port()), ""),
                    Ok(_) => add("Not reachable from the internet", "bad", "mcstatus.io couldn't see your server. Fix the steps above, then check again.".into(), ""),
                    Err(_) => {}
                }
            } else if let Ok(j) = crate::newsrv::get_json(&format!("https://api.steampowered.com/ISteamApps/GetServersAtAddress/v1/?addr={}", ip), &[]) {
                let l = j.get("response").and_then(|r| r.get("servers")).and_then(|x| x.as_arr()).cloned().unwrap_or_default();
                if l.iter().any(|x| ports.iter().any(|p| p.1 == x.i64_or("gameport", -1) || x.str_or("addr", "").ends_with(&format!(":{}", p.1)))) {
                    add("Steam lists your server", "ok", "It shows up in Steam's server list.".into(), "");
                }
            }
        }
    }
    let bad = out.iter().filter(|x| x.str_or("state", "") == "bad").count();
    let warn = out.iter().filter(|x| x.str_or("state", "") == "warn").count();
    let proven = out.iter().any(|x| x.str_or("title", "") == "Reached from the internet");
    let sum = if bad > 0 {
        "Friends can't join yet"
    } else if proven {
        "Friends can join"
    } else if warn > 0 {
        "One thing to check"
    } else {
        "Everything here looks right"
    };
    Json::obj().with("steps", Json::Arr(out)).with("summary", sum).with("good", bad == 0 && warn == 0).with("router", gw.is_some()).with("at", util::now_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn router_description() {
        let x = "<root><URLBase>http://192.168.1.1:5000/</URLBase><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/l3</controlURL></service><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl/IPConn</controlURL></service></root>";
        assert_eq!(control_url(x, "http://192.168.1.1:5000/desc.xml").unwrap(), ("http://192.168.1.1:5000/ctl/IPConn".into(), "urn:schemas-upnp-org:service:WANIPConnection:1".into()));
        assert!(shared("100.70.1.2") && !shared("100.128.0.1") && private("192.168.1.5"));
    }

    /// A pretend router: open, look, and close a port.
    #[test]
    fn opens_and_closes() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        let g2 = got.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                let _ = c.set_read_timeout(Some(Duration::from_millis(150)));
                let (mut b, mut t) = ([0u8; 4096], String::new());
                while let Ok(n) = c.read(&mut b) {
                    if n == 0 { break }
                    t.push_str(&String::from_utf8_lossy(&b[..n]));
                    if t.contains("</s:Envelope>") { break }
                }
                let body = if t.contains("#GetExternal") { "<NewExternalIPAddress>8.8.4.4</NewExternalIPAddress>" } else if t.contains("#GetSpecific") { "<errorCode>714</errorCode>" } else { "<ok/>" };
                g2.lock().unwrap().push(t);
                let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes());
            }
        });
        let g = Gateway { control: format!("http://127.0.0.1:{port}/c"), service: "urn:schemas-upnp-org:service:WANIPConnection:1".into(), me: "192.168.1.9".into() };
        assert_eq!(router_ip(&g).as_deref(), Some("8.8.4.4"));
        assert!(mapping(&g, 2456, "udp").is_none());
        soap(&g, "AddPortMapping", &[("NewExternalPort", "2456".into())]).unwrap();
        assert!(got.lock().unwrap().last().unwrap().contains("<NewExternalPort>2456</NewExternalPort>"));
    }
}
