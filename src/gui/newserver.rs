//! Making a server: pick a game, then the few choices that matter.

use super::theme::*;
use super::{Gui, Page};
use crate::games;
use crate::json::Json;
use eframe::egui::{self, *};
use std::collections::BTreeMap;

pub struct New {
    game: String,
    cat: String,
    mods_only: bool,
    name: String,
    save_in: String,
    ports: BTreeMap<String, String>,
    set: BTreeMap<String, String>,
    start: bool,
    busy: bool,
    // Minecraft
    mode: String,
    loader: String,
    ver: String,
    lver: String,
    snapshots: bool,
    eula: bool,
    ram: String,
    port: String,
    q: String,
    q_live: String,
    pack: Option<Json>,
    pack_ver: String,
    file: String,
}
impl Default for New {
    fn default() -> New {
        New {
            game: String::new(),
            cat: "All".into(),
            mods_only: false,
            name: String::new(),
            save_in: String::new(),
            ports: BTreeMap::new(),
            set: BTreeMap::new(),
            start: true,
            busy: false,
            mode: "type".into(),
            loader: "vanilla".into(),
            ver: String::new(),
            lver: String::new(),
            snapshots: false,
            eula: false,
            ram: "4".into(),
            port: String::new(),
            q: String::new(),
            q_live: String::new(),
            pack: None,
            pack_ver: String::new(),
            file: String::new(),
        }
    }
}
impl New {
    pub fn pick(&mut self, id: &str) {
        let cat = self.cat.clone();
        let mo = self.mods_only;
        *self = New { game: id.into(), cat, mods_only: mo, ..Default::default() };
    }
}

fn commas(n: i64) -> String {
    if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1e6) } else if n >= 1000 { format!("{}K", n / 1000) } else { n.to_string() }
}

impl Gui {
    pub fn page_new(&mut self, root: &mut Ui) {
        CentralPanel::default().frame(Frame::new().fill(BG)).show(root, |ui| {
            if self.new.game.is_empty() { self.game_picker(ui) } else { self.new_setup(ui) }
        });
    }

    fn game_picker(&mut self, ui: &mut Ui) {
        let all = games::index();
        Frame::new().inner_margin(Margin { left: 28, right: 28, top: 22, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(b("New server").size(22.0));
                    ui.label(small(format!("Pick one of {} games, most hosted first.", all.len())));
                });
                right(ui, |ui| {
                    if btn(ui, format!("{}  Add a server you already have", ic::FOLDER_PLUS)).clicked() {
                        self.import_dialog("");
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                self.search_box(ui, "games", "Search games", 260.0);
                let mut m = self.new.mods_only;
                toggle(ui, &mut m, "Only games with mods");
                self.new.mods_only = m;
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let mut cats = vec!["All".to_string()];
                for g in all {
                    let c = g.str_or("cat", "");
                    if !cats.contains(&c) {
                        cats.push(c);
                    }
                }
                for c in cats {
                    let on = c == self.new.cat;
                    if ui.add(Button::new(RichText::new(&c).size(13.0).color(if on { INK } else { Color32::from_rgb(200, 204, 210) })).fill(if on { Color32::from_rgb(214, 218, 222) } else { CARD }).corner_radius(14).min_size(vec2(0.0, 28.0))).clicked() {
                        self.new.cat = c;
                    }
                }
            });
        });
        let q = self.ui.search.get("games").map(|x| x.trim().to_lowercase()).unwrap_or_default();
        let list: Vec<&Json> = all.iter().filter(|g| (q.is_empty() || g.str_or("name", "").to_lowercase().contains(&q) || g.str_or("id", "").contains(&q)) && (self.new.cat == "All" || g.str_or("cat", "") == self.new.cat) && (!self.new.mods_only || g.i64_or("mods", 0) != 0)).collect();
        if list.is_empty() {
            empty(ui, ic::MAGNIFYING_GLASS, "No game matches", "Try fewer letters, or choose All.");
            return;
        }
        let cur = (&q, &self.new.cat, self.new.mods_only);
        let gap = 14.0;
        let w = ui.available_width() - 56.0;
        let cols = ((w + gap) / (218.0 + gap)).floor().max(2.0) as usize;
        let cw = ((w + gap) / cols as f32 - gap).floor();
        let ih = (cw * 215.0 / 460.0).round();
        let ch = ih + 58.0;
        let id = Id::unique(("games", cur));
        ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show_rows(ui, ch + gap - ui.spacing().item_spacing.y, list.len().div_ceil(cols), |ui, rows| {
            for r in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.add_space(28.0);
                    for g in list.iter().skip(r * cols).take(cols) {
                        self.game_card(ui, g, cw, ih, ch);
                    }
                });
                ui.add_space(gap - ui.spacing().item_spacing.y);
            }
        });
    }

    fn game_card(&mut self, ui: &mut Ui, g: &Json, w: f32, ih: f32, h: f32) {
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let name = g.str_or("name", "");
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        if !ui.is_rect_visible(r) {
            return;
        }
        let hot = resp.hovered() || resp.has_focus();
        let p = ui.painter().with_clip_rect(r.expand(1.0).intersect(ui.clip_rect()));
        p.rect(r, 7.0, if hot { SEL } else { CARD }, Stroke::new(1.0, if hot { LINE3 } else { LINE }), StrokeKind::Inside);
        let ir = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(w - 2.0, ih));
        let top = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        match self.art.get(&self.bus, ui.ctx(), g.i64_or("img", 0)) {
            Some(t) => {
                p.add(epaint::RectShape::filled(ir, top, Color32::WHITE).with_texture(t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
            }
            None => tile(&p, ir, top, &name),
        }
        let y = ir.bottom() + 9.0;
        let mut j = text::LayoutJob::single_section(name.clone(), TextFormat::simple(FontId::new(14.5, semi()), if hot { Color32::WHITE } else { TEXT }));
        j.wrap = text::TextWrapping::truncate_at_width(w - 24.0);
        let ga = p.layout_job(j);
        p.galley(pos2(r.left() + 12.0, y), ga, TEXT);
        let mut bits = vec![g.str_or("cat", "")];
        if g.i64_or("mods", 0) != 0 {
            bits.push("mods".into());
        }
        p.text(pos2(r.left() + 12.0, y + 21.0), Align2::LEFT_TOP, bits.join(" · "), FontId::proportional(12.5), DIM);
        let resp = if g.i64_or("own", 0) != 0 { resp.on_hover_text("Steam may ask you to sign in with an account that owns this game") } else { resp };
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.new.pick(&g.str_or("id", ""));
        }
    }

    fn new_setup(&mut self, ui: &mut Ui) {
        let id = self.new.game.clone();
        let Some(info) = games::info(&id) else {
            self.new.game.clear();
            return;
        };
        let name = info.str_or("name", "");
        let mc = id == "minecraft";
        let home = self.app.home.join("servers").to_string_lossy().into_owned();
        if self.new.save_in.is_empty() {
            self.new.save_in = home.clone();
        }
        if self.new.name.is_empty() && !mc {
            let base = format!("My {} server", name.split([':', '(']).next().unwrap_or(&name).trim());
            let taken: Vec<String> = self.servers().iter().map(|s| s.str_or("name", "").to_lowercase()).collect();
            self.new.name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{} {}", base, n) }).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or(base);
        }
        egui::Panel::bottom("new-bar").show_separator_line(false).frame(Frame::new().fill(CARD).inner_margin(Margin::symmetric(28, 12))).show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.new.busy {
                    ui.add(Spinner::new().color(DIM));
                    ui.label(dim("Creating the server…"));
                } else {
                    let own = info.i64_or("own", 0) != 0;
                    ui.label(small(if mc { "Everything downloads from the official sites into the folder above." } else if info.i64_or("ok", 0) == 0 && !own { "We haven't been able to test this game's server ourselves yet. If it doesn't start, the Console says why." } else if own { "Server Smithy tries without a Steam account first and asks only if Steam needs one." } else { "Server Smithy downloads the server and sets it up. Watch it in the Console." }));
                }
                right(ui, |ui| {
                    if silver_if(ui, !self.new.busy, if mc { "Create server".into() } else { format!("{}  Create and install", ic::DOWNLOAD_SIMPLE) }).clicked() {
                        self.new_create(mc);
                    }
                    if btn(ui, "Cancel").clicked() {
                        self.new = Default::default();
                    }
                });
            });
        });
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            ScrollArea::vertical().id_salt(("setup", &id)).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin::symmetric(28, 20)).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(980.0));
                    if ghost(ui, format!("{}  All games", ic::ARROW_LEFT)).clicked() {
                        self.new.game.clear();
                        return;
                    }
                    ui.add_space(4.0);
                    let art = self.art.get(&self.bus, ui.ctx(), info.i64_or("img", 0));
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(200.0, 93.0), Sense::hover());
                        match art {
                            Some(t) => {
                                ui.painter().add(epaint::RectShape::filled(r, CornerRadius::same(6), Color32::WHITE).with_texture(t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                            }
                            None => tile(ui.painter(), r, CornerRadius::same(6), &name),
                        }
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.add_space(12.0);
                            ui.label(b(&name).size(22.0));
                            ui.horizontal(|ui| {
                                tag(ui, &info.str_or("cat", ""), DIM);
                                if info.i64_or("mods", 0) != 0 {
                                    tag(ui, "Mods", GOOD);
                                }
                                if info.i64_or("own", 0) != 0 {
                                    tag(ui, "May need your Steam account", WARN);
                                }
                                if let Some(u) = games::recipe(&id).map(|g| g.str_or("url", "")).filter(|u| u.starts_with("http")) {
                                    link(ui, "About the game", &u);
                                }
                            });
                        });
                    });
                    ui.add_space(12.0);
                    if let Some(n) = games::recipe(&id).and_then(|g| games::byo_note(&g)) {
                        note(ui, WARN, ic::INFO, &n);
                        ui.add_space(8.0);
                    }
                    if mc { self.new_minecraft(ui) }
                    title_card(ui, "Your server", |ui| {
                        row(ui, "Name", |ui| ui.add(input(&mut self.new.name, 380.0).hint_text("My server").id_salt("new-name")));
                        row(ui, "Save in", |ui| {
                            ui.horizontal(|ui| {
                                ui.add(input(&mut self.new.save_in, 380.0).id_salt("new-dir"));
                                if btn(ui, "Browse…").clicked() {
                                    self.pick_folder("Where should the server be saved?", |g, p| g.new.save_in = p.to_string_lossy().into_owned());
                                }
                            });
                        });
                        if mc { self.new_mc_common(ui) } else { self.new_game_common(ui, &id) }
                    });
                });
            });
        });
    }

    fn new_game_common(&mut self, ui: &mut Ui, id: &str) {
        let Some(g) = games::recipe(id) else { return };
        if self.new.ports.is_empty() {
            for p in games::free_ports(&self.app, &g).iter().filter(|p| p.follows.is_none()) {
                self.new.ports.insert(p.key.clone(), p.port.to_string());
            }
        }
        // The handful of choices people want before the first start
        let want = ["password", "max player", "player limit", "maxplayers", "slots", "map", "world name", "gamemode", "game mode", "branch", "login token", "cluster token"];
        let mut shown = 0;
        for f in games::arr(&g, "set") {
            let l = f.str_or("l", "");
            let low = l.to_lowercase();
            let t = f.str_or("t", "");
            let k = f.str_or("k", "");
            let must = f.i64_or("req", 0) != 0;
            if f.i64_or("hid", 0) != 0 || t == "hidden" || t == "area" || t == "list" || t == "bool" && !must || !(must || want.iter().any(|w| low.contains(w)) && low.len() < 34 && !low.contains("rcon")) || low == "server name" || shown >= 8 && !must {
                continue;
            }
            shown += 1;
            let def = f.str_or("d", "").replace("{{$ServerName}}", &self.new.name);
            if t == "pass" && !def.is_empty() && !self.new.set.contains_key(&k) {
                // Never ship a password everyone knows
                self.new.set.insert(k.clone(), crate::util::token().chars().take(10).collect());
            }
            let mut v = self.new.set.get(&k).cloned().unwrap_or_else(|| def.clone());
            let e: Vec<(String, String)> = games::arr(f, "e").iter().filter_map(|x| Some((x.as_arr()?.first()?.as_str()?.to_string(), x.as_arr()?.get(1)?.as_str()?.to_string()))).collect();
            let h = f.str_or("h", "");
            row(ui, &l, |ui| {
                if t == "bool" {
                    let mut on = v.eq_ignore_ascii_case("true");
                    if switch(ui, &mut on, &l).changed() {
                        v = on.to_string();
                    }
                } else if t == "enum" && !e.is_empty() {
                    combo(ui, ("new", &k), 260.0, &mut v, &e);
                } else {
                    ui.add(input(&mut v, 240.0).id_salt(("new", &k)).hint_text(if must { "needed".to_string() } else { f.str_or("ph", "") }));
                }
                if must && def.is_empty() && !h.is_empty() {
                    super::server_tabs::help_links(ui, &h);
                }
            });
            if v != def { self.new.set.insert(k, v); } else { self.new.set.remove(&k); }
        }
        row(ui, "Ports", |ui| {
            ui.horizontal_wrapped(|ui| {
                for p in games::arr(&g, "ports") {
                    let k = p.str_or("r", "");
                    if let Some(v) = self.new.ports.get_mut(&k) {
                        ui.vertical(|ui| {
                            ui.set_width(150.0);
                            ui.label(small(p.str_or("n", "")));
                            ui.add(input(v, 90.0).id_salt(("new-port", &k)));
                            v.retain(|c| c.is_ascii_digit());
                        });
                    }
                }
            });
            help(ui, "Picked so they don't collide with your other servers. You can change them later.");
        });
        row(ui, "", |ui| toggle(ui, &mut self.new.start, "Start it as soon as it's installed"));
        help(ui, "Every other setting is on the Game Settings tab once the server exists.");
    }

    fn new_mc_common(&mut self, ui: &mut Ui) {
        if self.new.port.is_empty() {
            self.new.port = self.app.next_free_port().to_string();
        }
        row(ui, "Port", |ui| {
            ui.horizontal(|ui| {
                ui.add(input(&mut self.new.port, 90.0).id_salt("new-mcport"));
                self.new.port.retain(|c| c.is_ascii_digit());
                let p: i64 = self.new.port.parse().unwrap_or(0);
                let sh: Vec<String> = self.servers().iter().filter(|s| s.i64_or("port", 0) == p).map(|s| s.str_or("name", "")).collect();
                if !sh.is_empty() {
                    ui.label(small(format!("Shared with {}. Only one of them can run at a time.", sh.join(", "))));
                }
            });
        });
        row(ui, "Max RAM", |ui| {
            ui.horizontal(|ui| {
                ui.add(input(&mut self.new.ram, 70.0).id_salt("new-ram"));
                self.new.ram.retain(|c| c.is_ascii_digit() || c == '.');
                ui.label("GB");
                ui.label(small(format!("This PC has {}. Modpacks get at least 6 GB.", gb(crate::sys::total_ram_mb()))));
            });
        });
        row(ui, "", |ui| {
            ui.horizontal(|ui| {
                toggle(ui, &mut self.new.eula, "I agree to the Minecraft EULA");
                link(ui, "Read it", "https://aka.ms/MinecraftEULA");
            });
        });
    }

    fn new_minecraft(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            let mut m = self.new.mode.clone();
            if segment(ui, &[("type", "Server type"), ("modrinth", "Modrinth modpacks"), ("curseforge", "CurseForge modpacks"), ("pack", "Server pack (.zip)"), ("jar", "Server .jar")], &mut m) {
                self.new.mode = m.clone();
                self.new.pack = None;
                self.new.pack_ver.clear();
                self.new.file.clear();
            }
            ui.add_space(10.0);
            match m.as_str() {
                "type" => self.new_mc_type(ui),
                "pack" | "jar" => {
                    let jar = m == "jar";
                    help(ui, if jar { "Vanilla, Paper, Purpur, Spigot, Fabric, or a Forge / NeoForge installer. Server Smithy recognises it and sets it up." } else { "The \"Server Files\" zip from a modpack's CurseForge or Modrinth page. Server Smithy unpacks it, installs the mod loader if needed, and finds how to start it." });
                    ui.add_space(4.0);
                    row(ui, "File", |ui| {
                        ui.horizontal(|ui| {
                            ui.add(input(&mut self.new.file, 420.0).id_salt("new-file").hint_text(if jar { "server.jar" } else { "ServerFiles.zip" }));
                            if btn(ui, "Browse…").clicked() {
                                self.pick_file("Pick the file", if jar { "Server jar" } else { "Server pack" }, if jar { &["jar"] } else { &["zip"] }, |g, p| {
                                    if g.new.name.trim().is_empty() {
                                        g.new.name = p.file_stem().map(|x| x.to_string_lossy().replace(['-', '_'], " ")).unwrap_or_default();
                                    }
                                    g.new.file = p.to_string_lossy().into_owned();
                                });
                            }
                        });
                    });
                }
                site => self.new_mc_packs(ui, site == "modrinth"),
            }
        });
    }

    fn new_mc_type(&mut self, ui: &mut Ui) {
        let types = [("vanilla", "Vanilla", "The original game"), ("paper", "Paper", "Fast, runs plugins"), ("purpur", "Purpur", "Paper with more options"), ("fabric", "Fabric", "Light mods"), ("forge", "Forge", "Big modpacks"), ("neoforge", "NeoForge", "Newer modpacks")];
        ui.horizontal_wrapped(|ui| {
            for (k, n, d) in types {
                let on = self.new.loader == k;
                let (r, resp) = ui.allocate_exact_size(vec2(160.0, 56.0), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, n));
                ui.painter().rect(r, 6.0, if on { SEL } else { BG }, Stroke::new(1.0, if on { SILVER2 } else if resp.hovered() { LINE3 } else { LINE2 }), StrokeKind::Inside);
                ui.painter().text(r.min + vec2(12.0, 9.0), Align2::LEFT_TOP, n, FontId::new(14.5, semi()), TEXT);
                ui.painter().text(r.min + vec2(12.0, 31.0), Align2::LEFT_TOP, d, FontId::proportional(12.5), DIM);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.new.loader = k.into();
                    self.new.lver.clear();
                }
            }
        });
        ui.add_space(8.0);
        let p = format!("mc-versions?snapshots={}", self.new.snapshots as u8);
        let vs = self.bus.get(&p, 3_600_000);
        row(ui, "Minecraft version", |ui| {
            ui.horizontal(|ui| {
                match &vs {
                    Some(v) => {
                        let l: Vec<(String, String)> = v.get("versions").and_then(|x| x.as_arr()).map(|a| a.iter().map(|x| x.as_str().map(|s| s.to_string()).unwrap_or_else(|| x.str_or("id", ""))).map(|x| (x.clone(), x)).collect()).unwrap_or_default();
                        if self.new.ver.is_empty() {
                            self.new.ver = v.str_or("latest", "");
                        }
                        combo(ui, "mcver", 170.0, &mut self.new.ver, &l);
                    }
                    None => {
                        ui.add(input(&mut self.new.ver, 150.0).hint_text("1.21.1").id_salt("mcver-text"));
                        if self.bus.error(&p).is_some() {
                            ui.label(small("Couldn't load the list. Type the version."));
                        } else {
                            ui.add(Spinner::new().color(DIM));
                        }
                    }
                }
                if self.new.loader == "vanilla" {
                    toggle(ui, &mut self.new.snapshots, "Snapshots");
                }
            });
        });
        if ["fabric", "forge", "neoforge"].contains(&self.new.loader.as_str()) && !self.new.ver.is_empty() {
            let p = format!("loader-versions?loader={}&mc={}", self.new.loader, self.new.ver);
            let vs = self.bus.get(&p, 3_600_000);
            row(ui, "Loader version", |ui| match &vs {
                Some(v) => {
                    let a = v.as_arr().cloned().or_else(|| v.get("versions").and_then(|x| x.as_arr()).cloned()).unwrap_or_default();
                    let mut l = vec![(String::new(), "Newest".to_string())];
                    l.extend(a.iter().map(|x| x.as_str().map(|s| s.to_string()).unwrap_or_else(|| x.str_or("version", ""))).map(|x| (x.clone(), x)));
                    if l.len() == 1 {
                        ui.label(RichText::new(format!("No {} for Minecraft {} yet. Pick another version.", self.new.loader, self.new.ver)).color(WARN));
                    } else {
                        if self.new.lver.is_empty() && self.new.loader != "fabric" {
                            self.new.lver = l[1].0.clone();
                        }
                        combo(ui, "lver", 230.0, &mut self.new.lver, &l);
                    }
                }
                None => {
                    if let Some(e) = self.bus.error(&p) { ui.label(RichText::new(e).color(WARN)); } else { ui.add(Spinner::new().color(DIM)); }
                }
            });
        }
    }

    fn new_mc_packs(&mut self, ui: &mut Ui, modrinth: bool) {
        if !modrinth && self.app.setting("curseforge_api_key").as_str().unwrap_or("").is_empty() {
            note(ui, WARN, ic::KEY, "CurseForge needs a free API key to search from other apps. Get one at console.curseforge.com and paste it in Settings, or download the pack's server files and use \"Server pack (.zip)\".");
            if btn(ui, "Open Settings").clicked() {
                self.page = Page::Settings;
            }
            return;
        }
        let site = if modrinth { "modrinth" } else { "curseforge" };
        ui.horizontal(|ui| {
            let r = ui.add(input(&mut self.new.q_live, 320.0).hint_text("Search modpacks").id_salt("packq").prefix(RichText::new(ic::MAGNIFYING_GLASS).color(FAINT)));
            if silver(ui, "Search").clicked() || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.new.q = self.new.q_live.trim().to_string();
            }
        });
        let enc: String = self.new.q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{:02X}", b) }).collect();
        let p = format!("{}/search?q={}", site, enc);
        let res = self.bus.get(&p, 600_000);
        ui.add_space(6.0);
        let Some(res) = res else {
            if let Some(e) = self.bus.error(&p) { note(ui, WARN, ic::WARNING, &e) } else { loading(ui, "Searching…") }
            return;
        };
        let cur = self.new.pack.as_ref().map(|p| p.get("id").map(|x| x.to_string()).unwrap_or_default()).unwrap_or_default();
        ScrollArea::vertical().id_salt("packs").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            for x in res.as_arr().cloned().unwrap_or_default() {
                let id = x.get("id").map(|x| x.to_string()).unwrap_or_default();
                let on = id == cur;
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 52.0), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, x.str_or("title", "")));
                if on || resp.hovered() {
                    ui.painter().rect(r, 5.0, SEL, Stroke::new(1.0, if on { SILVER2 } else { LINE }), StrokeKind::Inside);
                }
                let pt = ui.painter().with_clip_rect(r.shrink(4.0).intersect(ui.clip_rect()));
                pt.text(r.min + vec2(12.0, 7.0), Align2::LEFT_TOP, x.str_or("title", ""), FontId::new(14.5, semi()), TEXT);
                pt.text(r.right_top() + vec2(-12.0, 8.0), Align2::RIGHT_TOP, format!("{} downloads", commas(x.i64_or("downloads", 0))), FontId::proportional(12.5), FAINT);
                pt.text(r.min + vec2(12.0, 28.0), Align2::LEFT_TOP, x.str_or("desc", "").replace('\n', " "), FontId::proportional(12.5), DIM);
                if resp.clicked() {
                    if self.new.name.trim().is_empty() || self.new.pack.as_ref().map(|p| p.str_or("title", "") == self.new.name).unwrap_or(false) {
                        self.new.name = x.str_or("title", "");
                    }
                    self.new.pack = Some(x.clone());
                    self.new.pack_ver.clear();
                }
            }
        });
        if let Some(pk) = self.new.pack.clone() {
            let id = pk.get("id").and_then(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.as_i64().map(|n| n.to_string()))).unwrap_or_default();
            let p = if modrinth { format!("modrinth/versions?id={}", id) } else { format!("curseforge/files?id={}", id) };
            ui.add_space(6.0);
            row(ui, "Pack version", |ui| match self.bus.get(&p, 600_000) {
                Some(v) => {
                    let l: Vec<(String, String)> = v.as_arr().map(|a| a.iter().map(|x| (x.get("id").map(|i| i.as_str().map(|s| s.to_string()).unwrap_or_else(|| i.as_i64().unwrap_or(0).to_string())).unwrap_or_default(), format!("{}  ({})", x.str_or("name", ""), x.get("mc").and_then(|m| m.as_arr()).map(|m| m.iter().filter_map(|x| x.as_str()).take(3).collect::<Vec<_>>().join(", ")).unwrap_or_default()))).collect()).unwrap_or_default();
                    if self.new.pack_ver.is_empty() {
                        self.new.pack_ver = l.first().map(|x| x.0.clone()).unwrap_or_default();
                    }
                    combo(ui, "packver", 420.0, &mut self.new.pack_ver, &l);
                }
                None => {
                    if let Some(e) = self.bus.error(&p) { ui.label(RichText::new(e).color(WARN)); } else { ui.add(Spinner::new().color(DIM)); }
                }
            });
        }
    }

    fn new_create(&mut self, mc: bool) {
        let n = &self.new;
        if n.name.trim().is_empty() {
            self.oops("Give the server a name");
            return;
        }
        let mut b = Json::obj().with("name", n.name.trim()).with("save_in", n.save_in.trim());
        let path;
        if !mc {
            let mut ports = Json::obj();
            for (k, v) in &n.ports {
                match v.parse::<i64>() {
                    Ok(p) if (1..=65535).contains(&p) => ports.set(k, p),
                    _ => {
                        self.oops("Ports must be numbers between 1 and 65535");
                        return;
                    }
                }
            }
            if let Some(g) = games::recipe(&n.game) {
                for f in games::arr(&g, "set").iter().filter(|f| f.i64_or("req", 0) != 0 && f.i64_or("hid", 0) == 0) {
                    let (k, l) = (f.str_or("k", ""), f.str_or("l", ""));
                    let v = n.set.get(&k).cloned().unwrap_or_else(|| f.str_or("d", ""));
                    if v.trim().is_empty() && !l.to_lowercase().contains("admin password") {
                        self.oops(&format!("{} is needed for this game", l));
                        return;
                    }
                }
            }
            let mut set = Json::obj();
            for (k, v) in &n.set {
                set.set(k, v.as_str());
            }
            b = b.with("game", n.game.as_str()).with("ports", ports).with("settings", set).with("start", n.start);
            path = "servers/new-game";
        } else {
            b = b.with("eula", n.eula).with("port", n.port.parse::<i64>().unwrap_or(25565));
            let mut ram = (n.ram.parse::<f64>().unwrap_or(4.0) * 1024.0) as i64;
            let mut p = "servers/new";
            match n.mode.as_str() {
                "type" => {
                    if n.ver.trim().is_empty() {
                        self.oops("Pick a Minecraft version");
                        return;
                    }
                    b = b.with("source", "type").with("loader", n.loader.as_str()).with("mc_version", n.ver.trim()).with("loader_version", n.lver.as_str());
                }
                "pack" | "jar" => {
                    if n.file.trim().is_empty() {
                        self.oops("Pick a file first");
                        return;
                    }
                    p = "servers/new-path";
                    if n.mode == "pack" {
                        ram = ram.max(6144);
                    }
                    b = b.with("kind", n.mode.as_str()).with("path", n.file.trim().trim_matches('"'));
                }
                site => {
                    let (Some(pk), false) = (&n.pack, n.pack_ver.is_empty()) else {
                        self.oops("Pick a modpack first");
                        return;
                    };
                    ram = ram.max(6144);
                    let id = pk.get("id").and_then(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.as_i64().map(|n| n.to_string()))).unwrap_or_default();
                    let vp = if site == "modrinth" { format!("modrinth/versions?id={}", id) } else { format!("curseforge/files?id={}", id) };
                    let v = self.bus.get(&vp, u64::MAX).and_then(|v| v.as_arr()?.iter().find(|x| x.get("id").map(|i| i.as_str().map(|s| s.to_string()).unwrap_or_else(|| i.as_i64().unwrap_or(0).to_string())).unwrap_or_default() == n.pack_ver).cloned()).unwrap_or_else(Json::obj);
                    if site == "modrinth" {
                        b = b.with("source", "modrinth").with("url", v.str_or("url", ""));
                    } else {
                        b = b.with("source", "curseforge").with("mod_id", id.parse::<i64>().unwrap_or(0)).with("file_id", v.i64_or("id", 0)).with("server_pack", v.get("server_pack").cloned().unwrap_or(Json::Null));
                    }
                }
            }
            b.set("max_ram_mb", ram);
            path = p;
        }
        self.new.busy = true;
        self.bus.post(path, b, |g, r| {
            g.new.busy = false;
            g.bus.stale("state");
            match r {
                Ok(j) => {
                    g.new = Default::default();
                    let id = j.str_or("id", "");
                    // The list refreshes a moment later; go there right away.
                    g.state = crate::web::call(&g.app, false, "state", &Json::Null).ok().map(std::sync::Arc::new);
                    g.select(&id);
                    g.tab = "console".into();
                }
                Err(e) => g.oops(&e),
            }
        });
    }
}

/// Stand-in for games without a store picture.
pub fn tile(p: &Painter, r: Rect, cr: CornerRadius, name: &str) {
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let t = (h % 360) as f32 / 60.0;
    let f = |k: f32| (38.0 + 24.0 * (((t + k) % 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0)) as u8;
    p.rect_filled(r, cr, Color32::from_rgb(f(0.0), f(4.0), f(2.0)));
    let size = if r.width() > 180.0 { 17.0 } else { 14.0 };
    let mut j = text::LayoutJob::single_section(name.to_string(), TextFormat::simple(FontId::new(size, semi()), Color32::from_rgb(222, 226, 230)));
    j.wrap.max_width = r.width() - 28.0;
    j.wrap.max_rows = 3;
    j.halign = Align::Center;
    let g = p.layout_job(j);
    p.galley(pos2(r.center().x, r.center().y - g.size().y / 2.0), g, TEXT);
}
