//! The see-through status panel over a game. It runs as its own small process
//! ("--overlay") and asks the main app for its text over the private control channel.

use super::theme::*;
use eframe::egui::{self, *};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default, Clone)]
struct State {
    mode: String,
    locked: bool,
    opacity: f32,
    pos: Option<(f32, f32)>,
    games: Vec<String>,
    text: String,
    gone: bool,
    game_open: bool,
}
struct Overlay {
    st: Arc<Mutex<State>>,
    port: u16,
    tok: String,
    shown: bool,
    locked: bool,
    last: Vec2,
    pos: Option<Pos2>,
}

/// One request to the running app.
pub fn ask(port: u16, tok: &str, path: &str) -> Option<String> {
    let mut s = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    s.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: smithy={}\r\nConnection: close\r\n\r\n", path, port, tok).as_bytes()).ok()?;
    let mut b = vec![];
    let _ = s.read_to_end(&mut b);
    let t = String::from_utf8_lossy(&b).into_owned();
    let (h, body) = t.split_once("\r\n\r\n")?;
    h.contains(" 200 ").then(|| body.to_string())
}

pub fn run(port: u16, tok: String) {
    let st = Arc::new(Mutex::new(State { opacity: 0.82, ..Default::default() }));
    let first = ask(port, &tok, "/api/overlay/state").map(|t| parse(&t)).unwrap_or_default();
    let pos = first.pos;
    *st.lock().unwrap() = first;
    let mut vp = ViewportBuilder::default().with_title("Server Smithy overlay").with_inner_size([320.0, 90.0]).with_decorations(false).with_transparent(true).with_always_on_top().with_taskbar(false).with_resizable(false).with_active(false).with_visible(false);
    if let Some((x, y)) = pos {
        vp = vp.with_position([x, y]);
    }
    let opts = eframe::NativeOptions { viewport: vp, renderer: if cfg!(windows) { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow }, persist_window: false, ..Default::default() };
    let s2 = st.clone();
    let _ = eframe::run_native(
        "Server Smithy overlay",
        opts,
        Box::new(move |cc| {
            super::theme::install(&cc.egui_ctx);
            let (ctx, s3, t2) = (cc.egui_ctx.clone(), s2.clone(), tok.clone());
            std::thread::spawn(move || {
                let mut miss = 0;
                loop {
                    match ask(port, &t2, "/api/overlay/state") {
                        Some(t) => {
                            miss = 0;
                            let mut n = parse(&t);
                            n.game_open = n.mode == "auto" && game_open(&n.games);
                            *s3.lock().unwrap() = n;
                        }
                        None => {
                            miss += 1;
                            if miss >= 3 {
                                s3.lock().unwrap().gone = true;
                            }
                        }
                    }
                    ctx.request_repaint();
                    std::thread::sleep(Duration::from_millis(1500));
                }
            });
            Ok(Box::new(Overlay { st: s2, port, tok, shown: false, locked: false, last: Vec2::ZERO, pos: None }))
        }),
    );
}
/// mode / locked|free / opacity / x,y / game;game;game / text…
fn parse(t: &str) -> State {
    let l: Vec<&str> = t.split('\n').collect();
    let at = |i: usize| l.get(i).copied().unwrap_or("");
    State {
        mode: at(0).into(),
        locked: at(1) == "locked",
        opacity: at(2).parse().unwrap_or(0.82),
        pos: at(3).split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))),
        games: at(4).split(';').filter(|x| !x.is_empty()).map(|x| x.to_lowercase()).collect(),
        text: l.get(5..).map(|x| x.join("\n")).unwrap_or_default().trim_end().to_string(),
        gone: false,
        game_open: false,
    }
}

impl eframe::App for Overlay {
    fn logic(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        let s = self.st.lock().unwrap().clone();
        if s.gone || s.mode == "quit" {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let show = s.mode == "show" || s.mode == "auto" && s.game_open;
        if show != self.shown {
            self.shown = show;
            ctx.send_viewport_cmd(ViewportCommand::Visible(show));
        }
        if s.locked != self.locked {
            self.locked = s.locked;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(s.locked));
        }
    }
    fn ui(&mut self, ui: &mut Ui, _f: &mut eframe::Frame) {
        let s = self.st.lock().unwrap().clone();
        let a = (s.opacity.clamp(0.3, 1.0) * 255.0) as u8;
        let r = Frame::new().fill(Color32::from_rgba_unmultiplied(14, 15, 17, a)).stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(70, 74, 82, a))).corner_radius(8).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.set_width(290.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, l) in s.text.lines().enumerate() {
                if i == 0 {
                    ui.label(RichText::new(l).family(display()).size(10.5).color(DIM));
                    ui.add_space(3.0);
                } else if l.starts_with("   ") {
                    ui.add(Label::new(small(l.trim())).truncate());
                } else {
                    let c = l.chars().next().unwrap_or(' ');
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, match c { '●' => GREEN, '◐' => WARN, '✖' => BAD, _ => FAINT });
                        ui.add(Label::new(b(l.chars().skip(1).collect::<String>().trim())).truncate());
                    });
                }
            }
        });
        let ctx = ui.ctx().clone();
        if r.response.interact(Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let size = r.response.rect.size();
        if (size - self.last).length() > 1.0 {
            self.last = size;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        // Remember where it was put
        if let Some(o) = ctx.input(|i| i.viewport().outer_rect) {
            if self.pos.is_some() && self.pos != Some(o.min) && !ctx.input(|i| i.pointer.any_down()) {
                let (p, t, q) = (self.port, self.tok.clone(), format!("/api/overlay/pos?x={}&y={}", o.min.x as i64, o.min.y as i64));
                std::thread::spawn(move || ask(p, &t, &q));
            }
            self.pos = Some(o.min);
        }
    }
    fn clear_color(&self, _v: &Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// Is one of these games (or Minecraft) open in a window?
#[cfg(windows)]
fn game_open(games: &[String]) -> bool {
    use std::ffi::c_void;
    type Hwnd = *mut c_void;
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(f: extern "system" fn(Hwnd, isize) -> i32, l: isize) -> i32;
        fn GetWindowTextW(h: Hwnd, s: *mut u16, n: i32) -> i32;
        fn IsWindowVisible(h: Hwnd) -> i32;
    }
    extern "system" fn each(h: Hwnd, l: isize) -> i32 {
        unsafe {
            if IsWindowVisible(h) != 0 {
                let mut b = [0u16; 256];
                let n = GetWindowTextW(h, b.as_mut_ptr(), 256);
                if n > 0 {
                    (*(l as *mut Vec<String>)).push(String::from_utf16_lossy(&b[..n as usize]).to_lowercase());
                }
            }
        }
        1
    }
    let mut v: Vec<String> = vec![];
    unsafe {
        EnumWindows(each, &mut v as *mut _ as isize);
    }
    v.iter().any(|t| t.starts_with("minecraft") && !t.contains("launcher") || games.iter().any(|g| g != "minecraft: java edition" && t.trim().starts_with(g.as_str())))
}
#[cfg(not(windows))]
fn game_open(_g: &[String]) -> bool {
    false
}
