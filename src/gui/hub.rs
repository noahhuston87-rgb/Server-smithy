//! The mod browser, mod updates and undo on the Mods tab, and the "Can friends join?" check.

use super::dialogs::Dialog;
use super::theme::*;
use super::Gui;
use crate::json::Json;
use eframe::egui::{self, *};

fn list(j: &Json, k: &str) -> Vec<Json> {
    j.get(k).and_then(|x| x.as_arr()).cloned().unwrap_or_default()
}
fn count(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 10_000 => format!("{}K", n / 1000),
        n => n.to_string(),
    }
}

impl Gui {
    /// "Installed | Find mods". True when the browser is showing.
    pub fn mod_views(&mut self, ui: &mut Ui) -> bool {
        let site = self.bus.get(&self.path("hub-info"), 6000).map(|j| j.str_or("site", "")).unwrap_or_default();
        if site.is_empty() {
            return false;
        }
        if self.ui.mod_view.is_empty() {
            self.ui.mod_view = "have".into();
        }
        let mut v = self.ui.mod_view.clone();
        segment(ui, &[("have", "Your mods"), ("find", "Find mods")], &mut v);
        self.ui.mod_view = v;
        ui.add_space(8.0);
        self.ui.mod_view == "find"
    }

    pub fn mod_browser(&mut self, ui: &mut Ui, s: &Json) {
        let key = self.path("hub?");
        let site = self.bus.get(&self.path("hub-info"), 6000).map(|j| j.str_or("site", "")).unwrap_or_default();
        let site = site.trim_start_matches("the ").to_string();
        let mut go = false;
        ui.horizontal(|ui| {
            let r = ui.add(input(&mut self.ui.hub_text, 380.0).id_salt("hub-q").hint_text(format!("Search {}", site)));
            go = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) || silver(ui, format!("{}  Search", ic::MAGNIFYING_GLASS)).clicked();
            if !self.ui.hub_q.is_empty() && btn(ui, "Show the most popular").clicked() {
                self.ui.hub_text.clear();
                go = true;
            }
        });
        if go {
            self.ui.hub_q = self.ui.hub_text.trim().to_string();
            self.ui.hub_page = 1;
        }
        self.ui.hub_page = self.ui.hub_page.max(1);
        ui.add_space(2.0);
        help(ui, match s.str_or("game", "").as_str() {
            "minecraft" => "Only mods that fit this server's Minecraft version and loader are shown. Most mods must also be installed by every player.",
            "valheim" | "v-rising" | "satisfactory" | "vintage-story-new" | "titanfall2" => "Whatever a mod needs is added with it. Many mods must also be installed by every player.",
            "rust" => "Plugins run on the server only. Players don't need to install anything.",
            _ => "Whatever a mod needs is added with it.",
        });
        ui.add_space(6.0);
        let path = format!("{}q={}&page={}", key, crate::newsrv::urlenc(&self.ui.hub_q), self.ui.hub_page);
        let Some(r) = self.bus.get(&path, 600_000) else {
            if let Some(e) = self.bus.error(&path) {
                empty(ui, ic::PLUGS, "Couldn't get the list", &e);
                ui.vertical_centered(|ui| if btn(ui, "Try again").clicked() { self.bus.stale(&key) });
                return;
            }
            return loading(ui, &format!("Asking {}…", site));
        };
        let l = list(&r, "list");
        if l.is_empty() {
            return empty(ui, ic::MAGNIFYING_GLASS, "Nothing found", "Try a shorter or different name.");
        }
        let busy = self.ui.hub_busy.clone();
        for m in &l {
            let id = m.str_or("id", "");
            let icon = self.art_icon(ui.ctx(), &m.str_or("icon", ""));
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                    match icon {
                        Some(t) => {
                            ui.painter().add(epaint::RectShape::filled(r, 6, Color32::WHITE).with_texture(t, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                        }
                        None => {
                            ui.painter().rect_filled(r, 6.0, SEL);
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::PUZZLE_PIECE, FontId::proportional(24.0), FAINT);
                        }
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 150.0).max(120.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(Label::new(b(m.str_or("title", ""))).truncate());
                        });
                        let mut sub = vec![];
                        if !m.str_or("by", "").is_empty() {
                            sub.push(format!("by {}", m.str_or("by", "")));
                        }
                        if m.i64_or("downloads", 0) > 0 {
                            sub.push(format!("{} downloads", count(m.i64_or("downloads", 0))));
                        }
                        ui.horizontal(|ui| {
                            ui.label(small(sub.join(" · ")));
                            let u = m.str_or("url", "");
                            if u.starts_with("https://") {
                                link(ui, "Read more", &u);
                            }
                        });
                        let d = m.str_or("desc", "");
                        if !d.is_empty() {
                            let mut j = text::LayoutJob::single_section(d, TextFormat::simple(FontId::proportional(13.5), DIM));
                            j.wrap = text::TextWrapping { max_width: ui.available_width(), max_rows: 2, ..Default::default() };
                            ui.label(j);
                        }
                    });
                    right(ui, |ui| {
                        if m.bool_or("have", false) {
                            ui.label(RichText::new(format!("{}  Added", ic::CHECK)).color(GOOD));
                        } else if busy == id {
                            ui.spinner();
                            ui.label(small("Adding…"));
                        } else if silver_if(ui, busy.is_empty(), "Add").clicked() {
                            self.hub_add(&id);
                        }
                    });
                });
            });
        }
        ui.horizontal(|ui| {
            if btn_if(ui, self.ui.hub_page > 1, "Previous").clicked() {
                self.ui.hub_page -= 1;
            }
            ui.label(small(format!("Page {}", self.ui.hub_page)));
            if btn_if(ui, r.bool_or("more", false), "Next").clicked() {
                self.ui.hub_page += 1;
            }
        });
    }
    fn hub_add(&mut self, id: &str) {
        self.ui.hub_busy = id.into();
        self.bus.post(&self.path("hub-add"), Json::obj().with("id", id), |g, r| {
            g.ui.hub_busy.clear();
            g.bus.stale("s/");
            g.bus.stale("state");
            match r {
                Ok(j) => g.toast(&j.str_or("note", "Added")),
                Err(e) => g.oops(&e),
            }
        });
    }

    /// Update and undo buttons above the list of mods.
    pub fn mod_tools(&mut self, ui: &mut Ui, s: &Json) {
        let up = ["running", "starting", "stopping"].contains(&s.str_or("status", "").as_str());
        let n = self.bus.get(&self.path("hub-info"), 6000).map(|j| list(&j, "mods").len()).unwrap_or(0);
        let undo = self.bus.get(&self.path("backups"), 6000).and_then(|b| list(&b, "backups").into_iter().find(|x| x.str_or("kind", "") == "before-mods"));
        if n == 0 && undo.is_none() {
            return;
        }
        let sel = self.sel.clone();
        let found = self.ui.mod_updates.get(&sel).cloned();
        let busy = self.ui.hub_busy == "*";
        ui.horizontal(|ui| {
            if n > 0 {
                match &found {
                    _ if busy => {
                        ui.spinner();
                        ui.label(small("Working on it…"));
                    }
                    Some(l) if !l.is_empty() => {
                        let t = format!("{}  Update {} mod{}", ic::ARROW_CIRCLE_UP, l.len(), if l.len() == 1 { "" } else { "s" });
                        let r = silver_if(ui, !up, t);
                        let r = if up { r.on_disabled_hover_text("Stop the server first") } else { r };
                        if r.clicked() {
                            self.ui.hub_busy = "*".into();
                            self.bus.post(&self.path("hub-update"), Json::obj(), move |g, r| {
                                g.ui.hub_busy.clear();
                                g.ui.mod_updates.remove(&sel);
                                g.bus.stale("s/");
                                match r {
                                    Ok(j) => g.toast(&j.str_or("note", "Updated")),
                                    Err(e) => g.oops(&e),
                                }
                            });
                        }
                    }
                    f => {
                        if btn(ui, format!("{}  Check for mod updates", ic::ARROWS_CLOCKWISE)).clicked() {
                            self.ui.hub_busy = "*".into();
                            self.bus.fetch(&self.path("hub-updates"), move |g, r| {
                                g.ui.hub_busy.clear();
                                match r {
                                    Ok(j) => {
                                        g.ui.mod_updates.insert(sel, j.as_arr().cloned().unwrap_or_default());
                                    }
                                    Err(e) => g.oops(&e),
                                }
                            });
                        }
                        if f.is_some() {
                            ui.label(RichText::new(format!("{}  Up to date", ic::CHECK)).color(GOOD));
                        }
                    }
                }
            }
            if let Some(u) = &undo {
                let r = btn_if(ui, !up, format!("{}  Undo mod changes…", ic::ARROW_COUNTER_CLOCKWISE));
                let r = if up { r.on_disabled_hover_text("Stop the server first") } else { r };
                if r.clicked() {
                    let (p, f) = (self.path("backup-restore"), u.str_or("file", ""));
                    let when = crate::util::pretty_time(u.i64_or("time", 0));
                    self.dialogs.push(Dialog::confirm(
                        "Go back to before the mod changes?",
                        &format!("Saves, settings and mods go back to how they were on {}. Anything played since then is undone too. A backup of right now is made first, so you can change your mind.", when),
                        "Go back",
                        false,
                        move |g| g.act(&p, Json::obj().with("file", f).with("with_settings", true), "Going back. The Console shows the progress."),
                    ));
                }
            }
        });
        if let Some(l) = found.filter(|l| !l.is_empty()) {
            for x in &l {
                ui.label(small(format!("{}: {} to {}", x.str_or("title", ""), x.str_or("from", ""), x.str_or("to", ""))));
            }
        }
        ui.add_space(6.0);
    }

    // ---------------------------------------------------------------- can friends join?
    pub fn friends_check(&mut self, ui: &mut Ui, s: &Json) {
        let id = s.str_or("id", "");
        caps(ui, "Can friends join?");
        let run = |g: &mut Gui| {
            let id = g.sel.clone();
            g.ui.friends_busy = true;
            g.bus.fetch(&g.path("friends"), move |g, r| {
                g.ui.friends_busy = false;
                match r {
                    Ok(j) => {
                        g.ui.friends.insert(id, j);
                    }
                    Err(e) => g.oops(&e),
                }
            });
        };
        if self.ui.friends_busy {
            loading(ui, "Checking the server, firewall and router…");
            return;
        }
        let Some(r) = self.ui.friends.get(&id).cloned() else {
            help(ui, "Checks the server, Windows Firewall and your router, and says what to fix. To test from outside, it gives your public address to Steam (or to mcstatus.io for Minecraft).");
            if silver(ui, "Check now").clicked() {
                run(self);
            }
            return;
        };
        let good = r.bool_or("good", false);
        ui.label(b(r.str_or("summary", "")).color(if good { GOOD } else { TEXT }));
        ui.add_space(2.0);
        for x in list(&r, "steps") {
            let (icon, c) = match x.str_or("state", "").as_str() {
                "ok" => (ic::CHECK_CIRCLE, GOOD),
                "bad" => (ic::X_CIRCLE, BAD),
                "warn" => (ic::WARNING_CIRCLE, WARN),
                _ => (ic::INFO, LINK),
            };
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(icon).color(c).size(18.0));
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(x.str_or("title", ""));
                    let t = x.str_or("text", "");
                    if !t.is_empty() {
                        help(ui, t);
                    }
                    let again = move |g: &mut Gui, j: Json| {
                        g.toast(&j.str_or("note", "Done"));
                        g.ui.friends.clear();
                    };
                    match x.str_or("fix", "").as_str() {
                        "start" => {
                            if small_btn(ui, "Start the server").clicked() {
                                let id = id.clone();
                                self.start(&id);
                                self.ui.friends.clear();
                            }
                        }
                        "firewall" => {
                            if small_btn(ui, "Let players through").on_hover_text("Adds a rule for this server's ports. Windows asks for permission.").clicked() {
                                self.act_then(&self.path("firewall"), Json::obj(), again);
                            }
                        }
                        "router" => {
                            if small_btn(ui, "Open the ports on my router").clicked() {
                                self.ask_router();
                            }
                        }
                        _ => {}
                    }
                });
            });
            ui.add_space(4.0);
        }
        if btn(ui, "Check again").clicked() {
            run(self);
        }
    }
    fn ask_router(&mut self) {
        let p = self.path("router");
        self.dialogs.push(Dialog::confirm(
            "Let Server Smithy open the ports?",
            "While this server runs, your router will send its ports to this PC so people on the internet can join. They close again when the server stops. Only do this for servers you want others to reach, and set a password if it's just for friends.",
            "Open the ports",
            false,
            move |g| {
                g.act_then(&p, Json::obj().with("on", true), |g, j| {
                    g.toast(&j.str_or("note", "Done"));
                    g.ui.friends.clear();
                })
            },
        ));
    }
    pub fn router_switch(&mut self, ui: &mut Ui, s: &Json) {
        let was = s.bool_or("router_open", false);
        let mut v = was;
        if toggle(ui, &mut v, "Open the ports on my router while it runs") {
            if v {
                self.ask_router();
            } else {
                self.act(&self.path("router"), Json::obj().with("on", false), "");
            }
        }
    }
    pub fn art_icon(&mut self, ctx: &egui::Context, url: &str) -> Option<TextureId> {
        let mut a = std::mem::take(&mut self.art);
        let r = a.icon(&self.bus, ctx, url);
        self.art = a;
        r
    }
}
