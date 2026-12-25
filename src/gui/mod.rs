//! The window. Everything here is drawn natively by the app; there is no browser or web page.

mod art;
mod bus;
mod console;
mod dialogs;
mod hub;
mod newserver;
mod overlay;
mod pages;
mod players;
mod server_tabs;
pub mod theme;
#[cfg(windows)]
mod tray;

use crate::app::{App, VERSION};
use crate::json::Json;
use bus::{Bus, Draft};
use eframe::egui::{self, *};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::*;

pub use overlay::run as run_overlay;

/// Set by a second copy of the app, or the tray icon: bring the window back.
pub static SHOW: AtomicBool = AtomicBool::new(false);
/// The user really wants to close (tray > exit, update).
pub static EXIT: AtomicBool = AtomicBool::new(false);
static CTX: Mutex<Option<egui::Context>> = Mutex::new(None);

pub fn wake() {
    let c = CTX.lock().unwrap().clone();
    if let Some(c) = c {
        c.request_repaint();
    }
}
pub fn show() {
    SHOW.store(true, Relaxed);
    wake();
}

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    Home,
    New,
    Server,
    Backups,
    Diag,
    Minecraft,
    Remote,
    Settings,
}

pub struct Toast {
    text: String,
    bad: bool,
    at: Instant,
}

pub struct Gui {
    pub app: Arc<App>,
    pub bus: Bus,
    pub art: art::Art,
    logo: TextureHandle,
    pub page: Page,
    pub sel: String,
    pub tab: String,
    collapsed: bool,
    state: Option<Arc<Json>>,
    pub dialogs: Vec<dialogs::Dialog>,
    pub toasts: Vec<Toast>,
    pub drafts: HashMap<String, Draft>,
    pub con: console::Console,
    pub new: newserver::New,
    pub ui: Misc,
    pub play_open: bool,
    hidden: bool,
    update: Option<Json>,
    #[cfg(windows)]
    tray: Option<tray::Tray>,
    shots: Option<Shots>,
}

/// Search boxes, picked rows and other small bits of screen state.
#[derive(Default)]
pub struct Misc {
    pub search: HashMap<String, String>,
    pub mod_folder: String,
    pub cfg_file: String,
    pub cfg_text: String,
    pub cfg_orig: String,
    pub cfg_raw: bool,
    pub cfg_owner: String,
    pub cfg_hide: bool,
    pub player: String,
    pub player_edits: std::collections::BTreeMap<String, String>,
    pub ws_text: String,
    pub mc_tab: String,
    pub set_group: String,
    pub set_all: bool,
    pub mod_view: String,
    pub hub_q: String,
    pub hub_text: String,
    pub hub_page: i64,
    /// Mod being installed right now, "*" for an update of all.
    pub hub_busy: String,
    /// Found mod updates, by server.
    pub mod_updates: HashMap<String, Vec<Json>>,
    pub friends: HashMap<String, Json>,
    pub friends_busy: bool,
}

fn load_logo(ctx: &egui::Context) -> TextureHandle {
    let im = art::decode(include_bytes!("../ui/logo.png"), 256).unwrap_or_else(|| ColorImage::filled([1, 1], Color32::TRANSPARENT));
    ctx.load_texture("logo", im, TextureOptions::LINEAR)
}

pub fn run(app: Arc<App>, hidden: bool) {
    let icon = image::load_from_memory(include_bytes!("../ui/logo.png")).ok().map(|i| i.resize(128, 128, image::imageops::FilterType::Lanczos3).to_rgba8()).map(|i| IconData { width: i.width(), height: i.height(), rgba: i.into_raw() });
    let mut vp = ViewportBuilder::default().with_title("Server Smithy").with_app_id("server-smithy").with_inner_size([1360.0, 860.0]).with_min_inner_size([980.0, 620.0]).with_visible(!hidden);
    if let Some(i) = icon {
        vp = vp.with_icon(i);
    }
    let open = |renderer| {
        let a2 = app.clone();
        let opts = eframe::NativeOptions { viewport: vp.clone(), renderer, centered: true, persist_window: false, ..Default::default() };
        eframe::run_native(
            "Server Smithy",
            opts,
            Box::new(move |cc| {
                theme::install(&cc.egui_ctx);
                *CTX.lock().unwrap() = Some(cc.egui_ctx.clone());
                Ok(Box::new(Gui::new(a2, &cc.egui_ctx, hidden)))
            }),
        )
    };
    // DirectX/Vulkan first; OpenGL for PCs and drivers that can't.
    let mut r = open(if cfg!(windows) { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow });
    if let (true, Err(e)) = (cfg!(windows), &r) {
        app.log(&format!("Trying OpenGL, because: {}", e));
        r = open(eframe::Renderer::Glow);
    }
    if let Err(e) = r {
        app.log(&format!("The window couldn't open: {}", e));
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Server Smithy").set_description(format!("Server Smithy couldn't open its window.\n\n{}\n\nUpdating your graphics driver usually fixes this.", e)).show();
    }
}

impl Gui {
    fn new(app: Arc<App>, ctx: &egui::Context, hidden: bool) -> Gui {
        let bus = Bus::new(app.clone(), ctx.clone());
        bus.fetch("update-check", |g, r| {
            if let Ok(j) = r {
                if j.bool_or("newer", false) {
                    g.toast(&format!("Server Smithy {} is available. Open Settings to update.", j.str_or("latest", "")));
                    g.update = Some(j);
                }
            }
        });
        Gui {
            bus,
            art: Default::default(),
            logo: load_logo(ctx),
            page: Page::Home,
            sel: String::new(),
            tab: "console".into(),
            collapsed: false,
            state: None,
            dialogs: vec![],
            toasts: vec![],
            drafts: HashMap::new(),
            con: Default::default(),
            new: Default::default(),
            ui: Misc { mod_folder: "mods".into(), cfg_hide: true, mc_tab: "java".into(), ..Default::default() },
            play_open: false,
            hidden,
            update: None,
            #[cfg(windows)]
            tray: tray::Tray::new(&app),
            shots: Shots::from_env(),
            app,
        }
    }

    // ------------------------------------------------------------ helpers the screens use
    pub fn toast(&mut self, t: &str) {
        self.toasts.push(Toast { text: t.into(), bad: false, at: Instant::now() });
    }
    pub fn oops(&mut self, t: &str) {
        self.toasts.push(Toast { text: t.into(), bad: true, at: Instant::now() });
    }
    pub fn servers(&self) -> Vec<Json> {
        self.state.as_ref().and_then(|s| s.get("servers")).and_then(|s| s.as_arr()).cloned().unwrap_or_default()
    }
    pub fn server(&self, id: &str) -> Option<Json> {
        self.state.as_ref()?.get("servers")?.as_arr()?.iter().find(|s| s.str_or("id", "") == id).cloned()
    }
    pub fn path(&self, rest: &str) -> String {
        format!("s/{}/{}", self.sel, rest)
    }
    pub fn info(&self) -> Option<Arc<Json>> {
        self.bus.get(&self.path("info"), 3000)
    }
    pub fn select(&mut self, id: &str) {
        if self.sel != id {
            self.sel = id.into();
            self.play_open = false;
            let mc = self.server(id).map(|s| s.bool_or("minecraft", true)).unwrap_or(true);
            if !self.tabs_for(mc).iter().any(|t| t.0 == self.tab) {
                self.tab = "console".into();
            }
        }
        self.page = Page::Server;
    }
    /// Send a command; say what went wrong, or `ok` when it worked.
    pub fn act(&self, path: &str, body: Json, ok: &str) {
        let ok = ok.to_string();
        self.act_then(path, body, move |g, j| {
            let n = j.str_or("note", "");
            if !n.is_empty() {
                g.toast(&n);
            } else if !ok.is_empty() {
                g.toast(&ok);
            }
        });
    }
    pub fn act_then(&self, path: &str, body: Json, then: impl FnOnce(&mut Gui, Json) + Send + 'static) {
        self.bus.post(path, body, move |g, r| {
            g.bus.stale("state");
            g.bus.stale("s/");
            match r {
                Ok(j) => then(g, j),
                Err(e) => g.oops(&e),
            }
        });
    }
    pub fn save_profile(&self, body: Json, draft: &str) {
        let d = draft.to_string();
        self.act_then(&self.path("profile"), body, move |g, _| {
            g.drafts.remove(&d);
            g.toast("Saved");
        });
    }
    pub fn pick_file(&self, title: &str, kind: &str, exts: &[&str], then: impl FnOnce(&mut Gui, std::path::PathBuf) + Send + 'static) {
        let (t, k, e) = (title.to_string(), kind.to_string(), exts.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        self.bus.work(
            move || {
                let mut d = rfd::FileDialog::new().set_title(&t);
                if !e.is_empty() {
                    d = d.add_filter(&k, &e);
                }
                Ok(d.pick_file())
            },
            move |g, r| {
                if let Ok(Some(p)) = r {
                    then(g, p)
                }
            },
        );
    }
    pub fn pick_files(&self, title: &str, kind: &str, exts: &[String], then: impl FnOnce(&mut Gui, Vec<std::path::PathBuf>) + Send + 'static) {
        let (t, k, e) = (title.to_string(), kind.to_string(), exts.to_vec());
        self.bus.work(
            move || {
                let mut d = rfd::FileDialog::new().set_title(&t);
                if !e.is_empty() {
                    d = d.add_filter(&k, &e);
                }
                Ok(d.pick_files())
            },
            move |g, r| {
                if let Ok(Some(p)) = r {
                    then(g, p)
                }
            },
        );
    }
    pub fn pick_folder(&self, title: &str, then: impl FnOnce(&mut Gui, std::path::PathBuf) + Send + 'static) {
        let t = title.to_string();
        self.bus.work(
            move || Ok(rfd::FileDialog::new().set_title(&t).pick_folder()),
            move |g, r| {
                if let Ok(Some(p)) = r {
                    then(g, p)
                }
            },
        );
    }
    pub fn search_box(&mut self, ui: &mut Ui, key: &str, hint: &str, width: f32) -> String {
        let t = self.ui.search.entry(key.into()).or_default();
        let r = ui.add(input(t, width - 26.0).hint_text(hint).id_salt(("search", key)).prefix(RichText::new(ic::MAGNIFYING_GLASS).color(FAINT)));
        r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, hint));
        t.trim().to_lowercase()
    }
    pub fn start(&mut self, id: &str) {
        let id2 = id.to_string();
        self.bus.post(&format!("s/{}/start", id), Json::obj(), move |g, r| {
            g.bus.stale("state");
            match r {
                Ok(_) => {}
                Err(e) if e == "EULA_NEEDED" => {
                    let id3 = id2.clone();
                    g.dialogs.push(dialogs::Dialog::confirm("Accept the Minecraft EULA?", "Minecraft servers need you to accept Mojang's end user licence agreement before they can run. You can read it at aka.ms/MinecraftEULA.", "I accept", false, move |g| {
                        let id4 = id3.clone();
                        g.act_then(&format!("s/{}/eula", id3), Json::obj(), move |g, _| g.start(&id4));
                    }));
                }
                Err(e) => g.oops(&e),
            }
        });
    }
    pub fn game_art(&mut self, ctx: &egui::Context, game: &str) -> Option<TextureId> {
        let app = crate::games::info(game).map(|g| g.i64_or("img", 0)).unwrap_or(0);
        self.art.get(&self.bus, ctx, app)
    }

    // ------------------------------------------------------------ sidebar
    fn sidebar(&mut self, root: &mut Ui) {
        let w = if self.collapsed { 68.0 } else { 262.0 };
        let servers = self.servers();
        egui::Panel::left("side").exact_size(w).resizable(false).show_separator_line(false).frame(Frame::new().fill(SIDE)).show(root, |ui| {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(17.0);
                let r = ui.add(Image::new((self.logo.id(), vec2(34.0, 34.0))).sense(Sense::click()));
                if r.on_hover_text("Home").clicked() {
                    self.page = Page::Home;
                }
                if !self.collapsed {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(3.0);
                        ui.label(RichText::new("SERVER").family(display()).size(14.0));
                        ui.label(RichText::new("SMITHY").family(display()).size(9.5).color(DIM).extra_letter_spacing(3.4));
                    });
                    right(ui, |ui| {
                        ui.add_space(8.0);
                        if ui.add(Button::new(RichText::new(ic::SIDEBAR_SIMPLE).size(17.0).color(DIM)).frame(false)).on_hover_text("Collapse the sidebar").clicked() {
                            self.collapsed = true;
                        }
                    });
                }
            });
            if self.collapsed {
                ui.vertical_centered(|ui| {
                    if ui.add(Button::new(RichText::new(ic::SIDEBAR_SIMPLE).size(17.0).color(DIM)).frame(false)).on_hover_text("Expand the sidebar").clicked() {
                        self.collapsed = false;
                    }
                });
            }
            ui.add_space(12.0);
            let nav_h = 7.0 * 38.0 + 24.0;
            self.nav(ui, ic::HOUSE, "Home", Page::Home);
            if !self.collapsed {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    caps(ui, "Servers");
                });
            }
            let h = (ui.available_height() - nav_h).max(80.0);
            ScrollArea::vertical().id_salt("servers").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                if servers.is_empty() && !self.collapsed {
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(faint("No servers yet"));
                    });
                }
                for s in &servers {
                    self.side_server(ui, s);
                }
            });
            ui.add_space(8.0);
            self.nav(ui, ic::PLUS, "New server", Page::New);
            ui.add_space(8.0);
            self.nav(ui, ic::HEARTBEAT, "Diagnostics", Page::Diag);
            self.nav(ui, ic::ARCHIVE, "Backups", Page::Backups);
            self.nav(ui, ic::CUBE, "Minecraft tools", Page::Minecraft);
            self.nav(ui, ic::DEVICE_MOBILE, "Web remote", Page::Remote);
            self.nav(ui, ic::GEAR_SIX, "Settings", Page::Settings);
        });
    }
    fn nav(&mut self, ui: &mut Ui, icon: &str, label: &str, page: Page) {
        let on = self.page == page;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 35.0), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, label));
        let r = r.shrink2(vec2(10.0, 0.0));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 6.0, if on { SEL } else { CARD });
        }
        let c = if on || resp.hovered() { Color32::WHITE } else { Color32::from_rgb(196, 200, 206) };
        let x = if self.collapsed { r.center().x } else { r.left() + 22.0 };
        ui.painter().text(pos2(x, r.center().y), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), c);
        if !self.collapsed {
            ui.painter().text(pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.5), c);
        }
        if page == Page::Settings && self.update.is_some() {
            ui.painter().circle_filled(pos2(r.right() - 14.0, r.center().y), 4.0, GREEN);
        }
        let resp = if self.collapsed { resp.on_hover_text(label) } else { resp };
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.page = page;
        }
    }
    fn side_server(&mut self, ui: &mut Ui, s: &Json) {
        let id = s.str_or("id", "");
        let name = s.str_or("name", "?");
        let st = s.str_or("status", "stopped");
        let on = self.page == Page::Server && self.sel == id;
        let (full, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &name));
        let r = full.shrink2(vec2(10.0, 0.0));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 6.0, if on { SEL } else { CARD });
        }
        if on {
            ui.painter().rect_filled(Rect::from_min_size(pos2(full.left(), r.top() + 8.0), vec2(3.0, 32.0)), 2.0, Color32::from_rgb(199, 203, 208));
        }
        let art = self.game_art(ui.ctx(), &s.str_or("game", ""));
        let ar = Rect::from_center_size(pos2(if self.collapsed { r.center().x } else { r.left() + 24.0 }, r.center().y), vec2(32.0, 32.0));
        paint_avatar(ui, ar, &name, Some(&st), art);
        if !self.collapsed {
            let x = r.left() + 50.0;
            let w = r.right() - x - 8.0;
            let sub = match st.as_str() {
                "running" => format!("Running · {} online", s.i64_or("players", 0)),
                "installing" => s.get("progress").and_then(|p| p.as_str()).unwrap_or("Installing").to_string(),
                _ if s.bool_or("sleeping", false) => "Sleeping".into(),
                "stopped" => s.str_or("game_name", ""),
                o => title_case(o),
            };
            let cut = |t: &str, f: FontId, c: Color32| {
                let mut j = text::LayoutJob::single_section(t.to_string(), TextFormat::simple(f, c));
                j.wrap = text::TextWrapping::truncate_at_width(w);
                ui.painter().layout_job(j)
            };
            let a = cut(&name, FontId::new(14.5, semi()), if on { Color32::WHITE } else { TEXT });
            let b = cut(&sub, FontId::proportional(12.5), DIM);
            ui.painter().galley(pos2(x, r.top() + 6.0), a, TEXT);
            ui.painter().galley(pos2(x, r.top() + 26.0), b, DIM);
        }
        let resp = if self.collapsed { resp.on_hover_text(&name) } else { resp };
        if resp.clicked() {
            self.select(&id);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand).context_menu(|ui| self.server_menu(ui, s));
    }

    // ------------------------------------------------------------ server page
    pub fn tabs_for(&self, mc: bool) -> Vec<(&'static str, &'static str)> {
        if mc {
            vec![("console", "Console"), ("launch", "Launch & RAM"), ("restarts", "Restarts"), ("mods", "Mods"), ("configs", "Mod Settings"), ("rules", "Game Rules"), ("players", "Players"), ("settings", "Settings"), ("spawns", "Spawns")]
        } else {
            vec![("console", "Console"), ("gset", "Game Settings"), ("gmods", "Mods"), ("configs", "Config Files"), ("glaunch", "Ports & Launch"), ("restarts", "Restarts")]
        }
    }
    pub fn server_menu(&mut self, ui: &mut Ui, s: &Json) {
        ui.set_min_width(200.0);
        let id = s.str_or("id", "");
        let st = s.str_or("status", "");
        let up = ["running", "starting", "stopping"].contains(&st.as_str());
        let p = |x: &str| format!("s/{}/{}", id, x);
        if up {
            if ui.button(format!("{}  Stop", ic::STOP)).clicked() {
                self.stop(s);
                ui.close();
            }
        } else if ui.add_enabled(st != "installing", Button::new(format!("{}  Start", ic::PLAY))).clicked() {
            self.start(&id);
            ui.close();
        }
        ui.separator();
        for (l, w) in [("Open server folder", "server"), ("Open mods folder", "mods"), ("Open backups folder", "backups")] {
            if ui.button(format!("{}  {}", ic::FOLDER_OPEN, l)).clicked() {
                self.act(&p("open-folder"), Json::obj().with("which", w), "");
                ui.close();
            }
        }
        if s.bool_or("minecraft", true) && ui.add_enabled(!up && st != "installing", Button::new(format!("{}  Add missing mod loader", ic::WRENCH))).clicked() {
            self.add_missing_loader(&id);
            ui.close();
        }
        if !s.bool_or("minecraft", true) {
            let u = s.i64_or("installed_at", 0) > 0;
            if ui.add_enabled(!up && st != "installing", Button::new(format!("{}  {}", ic::ARROWS_CLOCKWISE, if u { "Update / repair" } else { "Install" }))).clicked() {
                self.act(&p("update"), Json::obj(), "");
                self.select(&id);
                self.tab = "console".into();
                ui.close();
            }
        }
        ui.separator();
        if ui.add_enabled(up, Button::new(RichText::new(format!("{}  Force close", ic::X_CIRCLE)).color(BAD))).clicked() {
            self.force_close(&id);
            ui.close();
        }
        if ui.button(RichText::new(format!("{}  Delete server…", ic::TRASH)).color(BAD)).clicked() {
            self.dialogs.push(dialogs::Dialog::Delete { id: id.clone(), name: s.str_or("name", ""), up, typed: String::new(), keep: true });
            ui.close();
        }
    }
    /// Stop, with a warning for games that give no way to save first.
    pub fn stop(&mut self, s: &Json) {
        let p = format!("s/{}/stop", s.str_or("id", ""));
        if s.bool_or("hard_stop", false) && s.str_or("status", "") == "running" {
            self.dialogs.push(dialogs::Dialog::confirm("Save in the game first", &format!("{} doesn't save when it's asked to close, so Server Smithy has to end it. Anything since its last save is lost. If the game has a save command or button, use it now.", s.str_or("game_name", "This game")), "Stop anyway", false, move |g| g.act(&p, Json::obj(), "")));
        } else {
            self.act(&p, Json::obj(), "");
        }
    }
    fn force_close(&mut self, id: &str) {
        let p = format!("s/{}/kill", id);
        self.dialogs.push(dialogs::Dialog::confirm("Force close?", "The server is closed right away. The last few minutes of play may be lost.", "Force close", true, move |g| g.act(&p, Json::obj(), "")));
    }

    fn header(&mut self, ui: &mut Ui, s: &Json) {
        let id = s.str_or("id", "");
        let st = s.str_or("status", "stopped");
        let mc = s.bool_or("minecraft", true);
        let up = ["running", "starting", "stopping"].contains(&st.as_str());
        let installed = mc || self.info().map(|i| i.bool_or("installed", true) || i.str_or("id", "") != id).unwrap_or(true);
        let p = |x: &str| format!("s/{}/{}", id, x);
        ui.horizontal(|ui| {
            let art = self.game_art(ui.ctx(), &s.str_or("game", ""));
            avatar(ui, &s.str_or("name", "?"), 48.0, None, art);
            ui.add_space(4.0);
            let btns = 440.0;
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - btns).max(140.0));
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add_space(2.0);
                ui.add(Label::new(b(s.str_or("name", "")).size(21.0)).truncate());
                let sub = if mc {
                    let l = s.str_or("loader", "");
                    let l = match l.as_str() { "" => "Unknown".into(), "plugins" => "Paper / Spigot".into(), "neoforge" => "NeoForge".into(), x => title_case(x) };
                    let v = s.str_or("mc_version", "");
                    format!("Minecraft {} · {} · {} max RAM", if v.is_empty() { "?".into() } else { v }, l, gb(s.i64_or("max_ram_mb", 4096)))
                } else {
                    s.str_or("game_name", "")
                };
                ui.add(Label::new(small(sub)).truncate());
            });
            right(ui, |ui| {
                let play = ui.add(Button::new(RichText::new(format!("{}  JOIN", ic::GAME_CONTROLLER)).family(semi())).selected(self.play_open).min_size(vec2(84.0, 34.0)));
                if play.on_hover_text("Addresses to join, firewall and overlay").clicked() {
                    self.play_open = !self.play_open;
                }
                let m = ui.add(Button::new(RichText::new(ic::DOTS_THREE).size(20.0)).min_size(vec2(34.0, 34.0)));
                m.widget_info(|| WidgetInfo::labeled(Role::Button, true, "More"));
                Popup::menu(&m).show(|ui| self.server_menu(ui, s));
                if btn_if(ui, st == "running", format!("{}  Restart", ic::ARROW_CLOCKWISE)).clicked() {
                    self.act(&p("restart"), Json::obj(), "");
                }
                if st == "stopping" || st == "starting" {
                    if danger(ui, true, format!("{}  Force close", ic::X)).clicked() {
                        self.force_close(&id);
                    }
                }
                if up {
                    if btn_if(ui, st != "stopping", format!("{}  Stop", ic::STOP)).clicked() {
                        self.stop(s);
                    }
                } else if !installed {
                    if silver_if(ui, st != "installing", format!("{}  Install", ic::DOWNLOAD_SIMPLE)).clicked() {
                        self.act(&p("update"), Json::obj(), "");
                        self.tab = "console".into();
                    }
                } else if silver_if(ui, st != "installing", format!("{}  Start", ic::PLAY)).clicked() {
                    self.start(&id);
                    self.tab = "console".into();
                }
            });
        });
        ui.add_space(8.0);
        // Numbers strip
        let now = crate::util::now_secs();
        let online = s.get("online").and_then(|o| o.as_arr()).cloned().unwrap_or_default();
        let mem = s.i64_or("mem_mb", 0);
        let nr = s.i64_or("next_restart", 0);
        let mut stats: Vec<(&str, String)> = vec![
            ("Status", if s.bool_or("sleeping", false) { "Sleeping".into() } else { title_case(&st) }),
            ("Uptime", if st == "running" && s.i64_or("started_at", 0) > 0 { dur(now - s.i64_or("started_at", 0)) } else { "–".into() }),
            ("Players", if up { let m = s.i64_or("players_max", 0); if m > 0 { format!("{} / {}", s.i64_or("players", 0), m) } else { s.i64_or("players", 0).to_string() } } else { "–".into() }),
            ("Memory", if up && mem > 0 { if mc { format!("{:.1} / {}", mem as f64 / 1024.0, gb(s.i64_or("max_ram_mb", 0))) } else { format!("{:.1} GB", mem as f64 / 1024.0) } } else { "–".into() }),
            ("Port", s.i64_or("port", 0).to_string()),
        ];
        stats.push(("Next restart", if nr > 0 { dur(nr - now) } else { "–".into() }));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (k, v)) in stats.iter().enumerate() {
                let r = ui
                    .vertical(|ui| {
                        ui.set_min_width(92.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        caps(ui, k);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if i == 0 {
                                let (r, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.0, status_color(&st));
                            }
                            ui.label(b(v));
                        });
                    })
                    .response;
                if *k == "Players" && !online.is_empty() {
                    r.on_hover_text(online.iter().filter_map(|o| o.as_str()).collect::<Vec<_>>().join("\n"));
                }
                if i + 1 < stats.len() {
                    ui.add_space(8.0);
                    let (l, _) = ui.allocate_exact_size(vec2(1.0, 34.0), Sense::hover());
                    ui.painter().vline(l.center().x, l.y_range(), Stroke::new(1.0, LINE));
                    ui.add_space(16.0);
                }
            }
        });
        // Install progress, sign-in
        if st == "installing" {
            ui.add_space(8.0);
            let part = s.get("progress_part").and_then(|p| p.as_f64()).unwrap_or(-1.0) as f32;
            let msg = s.get("progress").and_then(|p| p.as_str()).unwrap_or("Working…").to_string();
            let step = s.str_or("step", "");
            if !step.is_empty() {
                ui.label(b(step));
            }
            progress(ui, part, &msg);
            // A step that wants you to sign in somewhere prints the address
            if let Some(u) = self.app.get(&id).and_then(|s| sign_in_link(&s.console_since(0).1)) {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ic::KEY).color(WARN).size(17.0));
                    ui.label("This download wants you to sign in on the game's own site.");
                    if silver(ui, "Open the sign-in page").clicked() {
                        ui.ctx().open_url(OpenUrl::new_tab(u));
                    }
                });
            }
        } else if s.bool_or("needs_login", false) {
            ui.add_space(8.0);
            Frame::new().fill(WARN.gamma_multiply(0.09)).stroke(Stroke::new(1.0, WARN.gamma_multiply(0.35))).corner_radius(5).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ic::KEY).color(WARN).size(17.0));
                    ui.label("Steam only gives this server to accounts that own the game.");
                    right(ui, |ui| {
                        if silver(ui, "Sign in to Steam").clicked() {
                            self.dialogs.push(dialogs::steam_login(self, Some(id.clone())));
                        }
                    });
                });
            });
        }
    }

    fn server_page(&mut self, root: &mut Ui) {
        let Some(s) = self.server(&self.sel) else {
            CentralPanel::default().frame(Frame::new().fill(BG)).show(root, |ui| {
                if self.state.is_none() { loading(ui, "Loading…") } else { self.page = Page::Home }
            });
            return;
        };
        let mc = s.bool_or("minecraft", true);
        let tabs: Vec<(&str, &str, bool)> = self.tabs_for(mc).into_iter().map(|(k, l)| (k, l, self.drafts.get(&format!("{}|{}", self.sel, k)).map(|d| !d.0.is_empty()).unwrap_or(false) || (k == "configs" && self.ui.cfg_owner == self.sel && self.ui.cfg_text != self.ui.cfg_orig))).collect();
        let over = root.available_width() < 1020.0;
        if self.play_open {
            if over { self.play_over(root, &s) } else { self.play_drawer(root, &s) }
        }
        egui::Panel::top("server-head").show_separator_line(false).frame(Frame::new().fill(BG).inner_margin(Margin { left: 28, right: 28, top: 20, bottom: 0 })).show(root, |ui| {
            self.header(ui, &s);
            ui.add_space(12.0);
            if let Some(t) = theme::tabs(ui, &tabs, &self.tab.clone()) {
                self.tab = t.into();
            }
        });
        let fr = Frame::new().fill(BG).inner_margin(Margin { left: 28, right: 28, top: 16, bottom: 16 });
        match self.tab.as_str() {
            "console" => {
                CentralPanel::default().frame(fr).show(root, |ui| self.tab_console(ui, &s));
            }
            "players" => {
                CentralPanel::default().frame(fr).show(root, |ui| self.tab_players(ui, &s));
            }
            "configs" => {
                CentralPanel::default().frame(fr).show(root, |ui| self.tab_configs(ui, &s));
            }
            t => {
                let t = t.to_string();
                self.save_bar(root, &t, &s);
                CentralPanel::default().frame(Frame::new().fill(BG)).show(root, |ui| {
                    ScrollArea::vertical().id_salt(("tab", &self.sel, &t)).auto_shrink([false, false]).show(ui, |ui| {
                        Frame::new().inner_margin(Margin { left: 28, right: 28, top: 16, bottom: 24 }).show(ui, |ui| {
                            ui.set_max_width(ui.available_width().min(1080.0));
                            match t.as_str() {
                                "launch" => self.tab_launch(ui, &s),
                                "restarts" => self.tab_restarts(ui, &s),
                                "mods" => self.tab_mods(ui, &s),
                                "rules" => self.tab_rules(ui, &s),
                                "settings" => self.tab_settings(ui, &s),
                                "spawns" => self.tab_spawns(ui, &s),
                                "gset" => self.tab_gset(ui, &s),
                                "gmods" => self.tab_gmods(ui, &s),
                                "glaunch" => self.tab_glaunch(ui, &s),
                                _ => {}
                            }
                        });
                    });
                });
            }
        }
    }

    // ------------------------------------------------------------ frame
    fn poll(&mut self, ctx: &egui::Context) {
        for f in self.bus.take() {
            f(self);
        }
        if SHOW.swap(false, Relaxed) {
            self.hidden = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        if EXIT.load(Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !EXIT.load(Relaxed) {
            let keep = self.app.setting("keep_running").as_bool().unwrap_or(true);
            let up = self.app.list().iter().any(|s| s.is_running());
            if keep && cfg!(windows) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.hidden = true;
            } else if up {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.quit(ctx);
            }
        }
        if !self.hidden {
            self.state = self.bus.get("state", 700).or(self.state.take());
        }
    }
    /// Stop every server safely, then close.
    pub fn quit(&mut self, _ctx: &egui::Context) {
        if self.dialogs.iter().any(|d| matches!(d, dialogs::Dialog::Closing)) {
            return;
        }
        self.dialogs.push(dialogs::Dialog::Closing);
        let a = self.app.clone();
        std::thread::spawn(move || crate::shutdown(&a));
    }
    fn draw_toasts(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_millis(if t.bad { 9000 } else if t.text == "Saved" { 1500 } else { 3800 }));
        if self.toasts.is_empty() {
            return;
        }
        let close = toast_list(ctx, &self.toasts);
        if let Some(i) = close {
            self.toasts.remove(i);
        }
        ctx.request_repaint_after(Duration::from_millis(400));
    }
}

/// The messages in the corner. Each one is only as big as its own text, and "Saved" kinds let
/// clicks through to whatever is under them. Problems stay longer and close when clicked.
fn toast_list(ctx: &egui::Context, toasts: &[Toast]) -> Option<usize> {
    let mut close = None;
    let mut y = -22.0;
    for (i, t) in toasts.iter().enumerate().rev().take(4) {
        let c = if t.bad { BAD } else { GOOD };
        let r = Area::new(Id::unique(("toast", t.at))).order(Order::Tooltip).interactable(t.bad).anchor(Align2::RIGHT_BOTTOM, vec2(-22.0, y)).show(ctx, |ui| {
            Frame::new().fill(Color32::from_rgb(26, 28, 31)).stroke(Stroke::new(1.0, c.gamma_multiply(0.5))).corner_radius(6).shadow(ctx.global_style().visuals.popup_shadow).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.set_max_width(400.0);
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(if t.bad { ic::WARNING_CIRCLE } else { ic::CHECK_CIRCLE }).color(c).size(17.0));
                    ui.add(Label::new(&t.text).wrap().selectable(false));
                });
            });
        });
        y -= r.response.rect.height() + 8.0;
        if t.bad && r.response.interact(Sense::click()).clicked() {
            close = Some(i);
        }
    }
    close
}

/// An address for signing in, printed in the last few lines.
fn sign_in_link(l: &[String]) -> Option<String> {
    l.iter().rev().take(12).filter_map(|x| {
        let i = x.find("https://")?;
        let u: String = x[i..].chars().take_while(|c| !c.is_whitespace() && *c != '"').collect();
        (u.contains("device") || u.contains("/verify") || u.contains("user_code")).then_some(u)
    }).max_by_key(|u| u.len())
}

pub fn progress(ui: &mut Ui, part: f32, msg: &str) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    ui.painter().rect(r, 5.0, CARD, Stroke::new(1.0, LINE2), StrokeKind::Inside);
    let inner = r.shrink(1.0);
    if part >= 0.0 {
        let mut f = inner;
        f.set_width(inner.width() * part.clamp(0.0, 1.0));
        ui.painter().rect_filled(f, 4.0, Color32::from_rgb(52, 70, 62));
    } else {
        let t = ui.input(|i| i.time) as f32 * 0.45;
        let x = inner.left() + inner.width() * (t.fract() * 1.3 - 0.3);
        let f = Rect::from_min_size(pos2(x, inner.top()), vec2(inner.width() * 0.3, inner.height())).intersect(inner);
        ui.painter().rect_filled(f, 4.0, Color32::from_rgb(42, 48, 46));
        ui.ctx().request_repaint_after(Duration::from_millis(40));
    }
    let t = if part >= 0.0 { format!("{}   {:.0}%", msg, part * 100.0) } else { msg.to_string() };
    ui.painter().with_clip_rect(inner).text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(13.5), TEXT);
}

impl eframe::App for Gui {
    fn logic(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.poll(ctx);
        #[cfg(windows)]
        if let Some(t) = &mut self.tray {
            t.tick(&self.app);
        }
        // Text for the tray and the next look at the servers, even while hidden.
        ctx.request_repaint_after(Duration::from_millis(if self.hidden { 2000 } else if self.page == Page::Server { 250 } else { 700 }));
    }
    fn ui(&mut self, ui: &mut Ui, _f: &mut eframe::Frame) {
        if self.hidden {
            return;
        }
        let ctx = ui.ctx().clone();
        self.sidebar(ui);
        match self.page.clone() {
            Page::Server => self.server_page(ui),
            Page::New => self.page_new(ui),
            p => self.other_page(ui, p),
        }
        self.show_dialogs(&ctx);
        self.draw_toasts(&ctx);
        self.step_shots(&ctx);
    }
    fn clear_color(&self, _v: &Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

// ---------------------------------------------------------------- pictures of the screens (testing)
/// SMITHY_SHOTS=folder: visit the screens listed in SMITHY_SCREENS and save a picture of each.
struct Shots {
    dir: std::path::PathBuf,
    todo: Vec<String>,
    wait: u32,
    asked: bool,
    saved: Arc<Mutex<Option<Arc<ColorImage>>>>,
}
impl Shots {
    fn from_env() -> Option<Shots> {
        let dir = std::path::PathBuf::from(std::env::var("SMITHY_SHOTS").ok()?);
        let todo = std::env::var("SMITHY_SCREENS").unwrap_or("home,new,settings,backups,diag,minecraft,remote".into()).split(',').map(|x| x.to_string()).collect();
        Some(Shots { dir, todo, wait: 0, asked: false, saved: Default::default() })
    }
}
impl Gui {
    fn step_shots(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.shots.take() else { return };
        if s.wait == 0 {
            self.app.log(&format!("drawing {}", s.todo.first().map(|x| x.as_str()).unwrap_or("nothing more")));
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        let got = s.saved.lock().unwrap().take();
        if let Some(image) = got {
            let n = s.todo.remove(0);
            self.app.log(&format!("picture of {}", n));
            let _ = std::fs::create_dir_all(&s.dir);
            let raw: Vec<u8> = image.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
            let _ = image::save_buffer(s.dir.join(format!("{}.png", n.replace([':', '/', ' '], "_"))), &raw, image.resolution()[0] as u32, image.resolution()[1] as u32, image::ColorType::Rgb8);
            s.wait = 0;
            s.asked = false;
        }
        let Some(t) = s.todo.first().cloned() else {
            EXIT.store(true, Relaxed);
            ctx.request_repaint();
            return;
        };
        if s.wait == 0 {
            self.dialogs.clear();
            let v: Vec<&str> = t.split(':').collect();
            match v[0] {
                "home" => self.page = Page::Home,
                "new" => {
                    self.page = Page::New;
                    self.new = Default::default();
                    if let Some(g) = v.get(1) {
                        self.new.pick(g);
                    }
                }
                "settings" => {
                    self.page = Page::Settings;
                    if v.get(1) == Some(&"steam") {
                        let mut d = dialogs::steam_login(self, None);
                        if let dialogs::Dialog::Steam(s) = &mut d {
                            s.user = "some_name".into();
                            s.pass = "password".into();
                        }
                        self.dialogs.push(d);
                    }
                }
                "backups" => self.page = Page::Backups,
                "diag" => self.page = Page::Diag,
                "minecraft" => {
                    self.page = Page::Minecraft;
                    self.ui.mc_tab = v.get(1).unwrap_or(&"java").to_string();
                }
                "remote" => self.page = Page::Remote,
                "s" => {
                    self.select(v[1]);
                    self.tab = v[2].into();
                    self.play_open = v.get(3) == Some(&"join");
                    self.ui.mod_view = if v.get(3) == Some(&"find") { "find".into() } else { String::new() };
                    if v.get(3) == Some(&"delete") {
                        self.dialogs.push(dialogs::Dialog::Delete { id: v[1].into(), name: v[1].into(), up: false, typed: String::new(), keep: true });
                    }
                }
                _ => {}
            }
        }
        s.wait += 1;
        let need = std::env::var("SMITHY_WAIT").ok().and_then(|x| x.parse().ok()).unwrap_or(40);
        if s.wait > need && !s.asked {
            s.asked = true;
            let (sv, c2) = (s.saved.clone(), ctx.clone());
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(move |im| {
                *sv.lock().unwrap() = Some(im);
                c2.request_repaint();
            })));
        }
        self.shots = Some(s);
    }
}

pub fn about_line() -> String {
    format!("Version {}", VERSION)
}

#[cfg(test)]
mod toast_tests {
    use super::*;
    #[test]
    fn small_and_out_of_the_way() {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let list = [
            Toast { text: "Saved".into(), bad: false, at: now },
            Toast { text: "Couldn't save".into(), bad: true, at: now + Duration::from_millis(5) },
        ];
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        for _ in 0..4 {
            let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                toast_list(ui.ctx(), &list);
            });
        }
        let size = |t: &Toast| ctx.memory(|m| m.area_rect(Id::unique(("toast", t.at)))).unwrap();
        for t in &list {
            let r = size(t);
            assert!(r.height() < 60.0 && r.width() < 440.0, "{:?}", r);
        }
        assert!(size(&list[0]).width() < 110.0 && size(&list[0]).height() < 40.0, "{:?}", size(&list[0]));
        let on = |p: Pos2| ctx.layer_id_at(p).map(|l| l.order) == Some(Order::Tooltip);
        assert!(!on(size(&list[0]).center()), "a Saved message must let clicks through");
        assert!(on(size(&list[1]).center()), "a problem closes when clicked");
        assert!(!on(pos2(1100.0, 300.0)) && !on(pos2(640.0, 360.0)), "nothing else is covered");
    }
}
