//! Minecraft players: live actions, last death, homes, and editing a saved character.

use super::dialogs::{Dialog, Field, Kind};
use super::theme::*;
use super::Gui;
use crate::json::Json;
use eframe::egui::{self, *};

impl Gui {
    pub fn tab_players(&mut self, ui: &mut Ui, s: &Json) {
        let running = s.str_or("status", "") == "running";
        let Some(r) = self.bus.get(&self.path("players"), if running { 4000 } else { 15000 }) else { return loading(ui, "Loading players…") };
        let ps = r.get("players").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
        egui::Panel::left("plist").exact_size(290.0).resizable(false).show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 0 })).show(ui, |ui| {
            let w = ui.available_width();
            let q = self.search_box(ui, "players", "Search players", w);
            ui.horizontal(|ui| {
                ui.label(small(format!("{} players, {} online", ps.len(), ps.iter().filter(|p| p.bool_or("online", false)).count())));
                right(ui, |ui| {
                    if ghost(ui, "Chat commands").on_hover_text("Teleport commands players can type").clicked() {
                        self.dialogs.push(Dialog::Text { title: "Commands players can type in chat".into(), text: "!tpa <player>      ask to teleport to someone\n!tpaccept          accept the request\n!tpdeny            refuse it\n!back              return to where you were (also after dying)\n!spawn             go to the world spawn\n!sethome [name]    save a home\n!home [name]       go to a home\n!homes             list your homes\n!delhome [name]    delete one\n!help              show this list\n\nNobody needs to be an operator. Switch them on or off on the Launch & RAM tab.".into(), ask: None });
                    }
                });
            });
            ScrollArea::vertical().id_salt("plist").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if ps.is_empty() {
                    help(ui, "Nobody has joined yet.");
                }
                for p in ps.iter().filter(|p| q.is_empty() || p.str_or("name", "").to_lowercase().contains(&q)) {
                    let n = p.str_or("name", "");
                    let on = self.ui.player == n;
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 48.0), Sense::click());
                    resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &n));
                    if on || resp.hovered() {
                        ui.painter().rect_filled(r, 5.0, if on { SEL } else { CARD });
                    }
                    let up = p.bool_or("online", false);
                    ui.painter().circle_filled(r.min + vec2(14.0, 16.0), 4.0, if up { GREEN } else { Color32::from_rgb(84, 89, 96) });
                    ui.painter().text(r.min + vec2(28.0, 6.0), Align2::LEFT_TOP, &n, FontId::new(14.5, semi()), TEXT);
                    let mut sub = if up { "In game now".into() } else if p.i64_or("last_seen", 0) > 0 { format!("Last seen {}", ago(p.i64_or("last_seen", 0))) } else { "Offline".to_string() };
                    for (k, l) in [("op", "OP"), ("whitelisted", "whitelisted"), ("banned", "banned")] {
                        if p.bool_or(k, false) {
                            sub.push_str(&format!(" · {}", l));
                        }
                    }
                    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.min + vec2(28.0, 26.0), Align2::LEFT_TOP, sub, FontId::proportional(12.5), DIM);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.ui.player = n;
                        self.ui.player_edits.clear();
                    }
                }
            });
        });
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            let Some(p) = ps.iter().find(|p| p.str_or("name", "") == self.ui.player).cloned() else {
                return empty(ui, ic::USERS, "Pick a player", "Heal, teleport, kick, change game mode, or edit a saved character.");
            };
            ScrollArea::vertical().id_salt(("player", &self.ui.player)).auto_shrink([false, false]).show(ui, |ui| self.player(ui, s, &p, running));
        });
    }

    fn pact(&self, name: &str, action: &str, args: Json) {
        let n = name.to_string();
        let a = action.to_string();
        self.act_then(&self.path("player-action"), Json::obj().with("name", name).with("action", action).with("args", args), move |g, j| {
            let r = j.get("result").and_then(|r| r.as_arr()).and_then(|r| r.first()).and_then(|r| r.as_str()).unwrap_or("").to_string();
            g.toast(&if a == "position" { format!("{} is at {}", n, r) } else { "Done".into() });
        });
    }

    fn player(&mut self, ui: &mut Ui, s: &Json, p: &Json, running: bool) {
        let name = p.str_or("name", "");
        let online = p.bool_or("online", false);
        let live = running && online;
        ui.horizontal(|ui| {
            ui.label(b(&name).size(20.0));
            tag(ui, if online { "online" } else { "offline" }, if online { GOOD } else { DIM });
            if p.bool_or("op", false) {
                tag(ui, &format!("operator {}", p.i64_or("op_level", 4)), SILVER1);
            }
        });
        let uuid = p.str_or("uuid", "");
        ui.add(Label::new(mono(if uuid.is_empty() { "uuid unknown" } else { &uuid }).size(11.5).color(FAINT)).selectable(true));
        ui.add_space(6.0);
        title_card(ui, if running { "Live actions" } else { "Live actions (start the server to use them)" }, |ui| {
            line(ui, |ui| {
                for (a, l) in [("heal", "Heal"), ("feed", "Feed"), ("tp_spawn", "Teleport to spawn"), ("position", "Where are they?")] {
                    if btn_if(ui, live, l).clicked() {
                        self.pact(&name, a, Json::obj());
                    }
                }
                for (a, l, t) in [("clear", "Clear inventory", "Everything they carry is deleted. This can't be undone."), ("kill", "Kill", "They die right away.")] {
                    if btn_if(ui, live, l).clicked() {
                        let n = name.clone();
                        self.dialogs.push(Dialog::confirm(&format!("{}: {}?", l, name), t, l, true, move |g| g.pact(&n, a, Json::obj())));
                    }
                }
            });
            line(ui, |ui| {
                ui.add_enabled_ui(live, |ui| {
                    ui.menu_button(format!("Game mode  {}", ic::CARET_DOWN), |ui| {
                        for m in ["survival", "creative", "adventure", "spectator"] {
                            if ui.button(title_case(m)).clicked() {
                                self.pact(&name, "gamemode", Json::obj().with("mode", m));
                                ui.close();
                            }
                        }
                    });
                    let others: Vec<String> = s.get("online").and_then(|o| o.as_arr()).map(|o| o.iter().filter_map(|x| x.as_str()).filter(|x| *x != name).map(|x| x.to_string()).collect()).unwrap_or_default();
                    ui.add_enabled_ui(!others.is_empty(), |ui| {
                        ui.menu_button(format!("Teleport to player  {}", ic::CARET_DOWN), |ui| {
                            for o in &others {
                                if ui.button(o).clicked() {
                                    self.pact(&name, "tp_to_player", Json::obj().with("target", o.as_str()));
                                    ui.close();
                                }
                            }
                        });
                    });
                });
                let n = name.clone();
                if btn_if(ui, live, "Teleport to a place…").clicked() {
                    let dims = pairs(&[("minecraft:overworld", "Overworld"), ("minecraft:the_nether", "Nether"), ("minecraft:the_end", "End")]);
                    self.dialogs.push(Dialog::form(&format!("Teleport {}", n), "", vec![Field::new("x", "X", Kind::Num, "0", ""), Field::new("y", "Y", Kind::Num, "80", ""), Field::new("z", "Z", Kind::Num, "0", ""), Field::new("dim", "Dimension", Kind::Choice(dims), "minecraft:overworld", "")], "Teleport", move |g, v| g.pact(&n, "tp_coords", v)));
                }
                let n = name.clone();
                if btn_if(ui, live, "Give item…").clicked() {
                    self.dialogs.push(Dialog::form(&format!("Give {} an item", n), "", vec![Field::new("item", "Item", Kind::Suggest("item"), "", ""), Field::new("count", "How many", Kind::Num, "1", "")], "Give", move |g, v| if v.str_or("item", "").is_empty() { g.oops("Pick an item") } else { g.pact(&n, "give", v) }));
                }
                let n = name.clone();
                if btn_if(ui, live, "Give effect…").clicked() {
                    self.dialogs.push(Dialog::form(&format!("Give {} an effect", n), "", vec![Field::new("effect", "Effect", Kind::Suggest("effect"), "", ""), Field::new("seconds", "Seconds", Kind::Num, "60", ""), Field::new("level", "Level", Kind::Num, "1", "")], "Give", move |g, v| if v.str_or("effect", "").is_empty() { g.oops("Pick an effect") } else { g.pact(&n, "effect", v) }));
                }
            });
            line(ui, |ui| {
                let op = p.bool_or("op", false);
                if btn_if(ui, running, if op { "Remove operator" } else { "Make operator" }).clicked() {
                    self.pact(&name, if op { "deop" } else { "op" }, Json::obj());
                }
                let wl = p.bool_or("whitelisted", false);
                if btn_if(ui, running, if wl { "Remove from whitelist" } else { "Whitelist" }).clicked() {
                    self.pact(&name, if wl { "unwhitelist" } else { "whitelist" }, Json::obj());
                }
                let ban = p.bool_or("banned", false);
                for (a, l, en) in [("kick", "Kick…", live), ("ban", "Ban…", running && !ban)] {
                    if danger(ui, en, l).clicked() {
                        let n = name.clone();
                        self.dialogs.push(Dialog::form(&format!("{} {}?", l.trim_end_matches('…'), name), "", vec![Field::new("reason", "Reason", Kind::Text, "", "optional")], l.trim_end_matches('…'), move |g, v| g.pact(&n, a, v)));
                    }
                }
                if ban && btn_if(ui, running, "Unban").clicked() {
                    self.pact(&name, "pardon", Json::obj());
                }
            });
        });
        title_card(ui, "Last death", |ui| {
            match p.get("last_death").filter(|d| matches!(d, Json::Obj(_))) {
                Some(d) => {
                    ui.label(d.str_or("cause", ""));
                    let has = d.get("x").and_then(|x| x.as_f64()).is_some();
                    let at = |k: &str| d.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i64;
                    ui.label(small(format!("{}{}", ago(d.i64_or("time", 0)), if has { format!(" at {}, {}, {} ({})", at("x"), at("y"), at("z"), d.str_or("dim", "").replace("minecraft:", "")) } else { ", position not recorded".into() })));
                    line(ui, |ui| {
                        if btn_if(ui, live && has, "Teleport to the death point").clicked() {
                            self.pact(&name, "tp_death", Json::obj());
                        }
                        if ghost(ui, "Clear").clicked() {
                            self.act(&self.path("clear-death"), Json::obj().with("name", name.as_str()), "");
                        }
                    });
                }
                None => help(ui, "No deaths recorded yet."),
            }
            if let Some(Json::Obj(h)) = p.get("homes") {
                ui.add_space(6.0);
                caps(ui, "Homes");
                for (n, l) in h {
                    let at = |k: &str| l.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i64;
                    ui.label(format!("{}: {}, {}, {}", n, at("x"), at("y"), at("z")));
                }
            }
        });
        self.character(ui, p, online);
    }

    fn character(&mut self, ui: &mut Ui, p: &Json, online: bool) {
        let name = p.str_or("name", "");
        let uuid = p.str_or("uuid", "");
        title_card(ui, "Saved character", |ui| {
            if !p.bool_or("has_data", false) {
                return help(ui, "No saved character for this player in this world yet.");
            }
            let path = self.path(&format!("dat?uuid={}", uuid));
            let Some(d) = self.bus.get(&path, 60000) else {
                if let Some(e) = self.bus.error(&path) { help(ui, e) } else { loading(ui, "Reading the character…") }
                return;
            };
            if online {
                note(ui, WARN, ic::WARNING, &format!("{} is online, so the game keeps overwriting this file. Edits save only while they're offline. Use the live actions instead.", name));
                ui.add_space(4.0);
            }
            let q = d.get("quick").cloned().unwrap_or_else(Json::obj);
            let mut ed = std::mem::take(&mut self.ui.player_edits);
            let cell = |ui: &mut Ui, ed: &mut std::collections::BTreeMap<String, String>, l: &str, path: &str, cur: String| {
                ui.vertical(|ui| {
                    ui.set_width(150.0);
                    ui.label(small(l));
                    let mut t = ed.get(path).cloned().unwrap_or(cur.clone());
                    if ui.add(input(&mut t, 110.0).id_salt(("dat", path))).changed() {
                        if t == cur { ed.remove(path); } else { ed.insert(path.into(), t); }
                    }
                });
            };
            let f = |k: &str| q.get(k).and_then(|x| x.as_f64());
            let nice = |v: f64| if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{:.2}", v) };
            ui.horizontal_wrapped(|ui| {
                for (l, k) in [("Health (20 is full)", "Health"), ("Food (0-20)", "foodLevel"), ("Saturation", "foodSaturationLevel"), ("XP level", "XpLevel")] {
                    if let Some(v) = f(k) {
                        cell(ui, &mut ed, l, k, nice(v));
                    }
                }
                if let Some(v) = q.get("Pos").and_then(|p| p.as_arr()) {
                    for (i, a) in ["X", "Y", "Z"].iter().enumerate() {
                        if let Some(v) = v.get(i).and_then(|x| x.as_f64()) {
                            cell(ui, &mut ed, &format!("Position {}", a), &format!("Pos/{}", i), format!("{:.2}", v));
                        }
                    }
                }
                if let Some(v) = f("playerGameType") {
                    ui.vertical(|ui| {
                        ui.label(small("Game mode"));
                        let cur = nice(v);
                        let mut t = ed.get("playerGameType").cloned().unwrap_or(cur.clone());
                        if combo(ui, "dat-gm", 130.0, &mut t, &pairs(&[("0", "Survival"), ("1", "Creative"), ("2", "Adventure"), ("3", "Spectator")])) {
                            if t == cur { ed.remove("playerGameType"); } else { ed.insert("playerGameType".into(), t); }
                        }
                    });
                }
            });
            line(ui, |ui| {
                for (l, k) in [("Can fly", "mayfly"), ("Flying now", "flying"), ("Invulnerable", "invulnerable"), ("Instant build", "instabuild")] {
                    if let Some(cur) = q.get(k).and_then(|x| x.as_bool()) {
                        let path = format!("abilities/{}", k);
                        let mut v = ed.get(&path).map(|x| x == "1").unwrap_or(cur);
                        if toggle(ui, &mut v, l) {
                            if v == cur { ed.remove(&path); } else { ed.insert(path, if v { "1" } else { "0" }.into()); }
                        }
                        ui.add_space(10.0);
                    }
                }
            });
            ui.add_space(4.0);
            CollapsingHeader::new("All data (including mod data like thirst or body temperature)").id_salt("dat-tree").show(ui, |ui| {
                if let Some(t) = d.get("tree") {
                    tree(ui, t, "", None, &mut ed);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if silver_if(ui, !online && !ed.is_empty(), "Save character").clicked() {
                    let edits: Vec<Json> = ed.iter().map(|(k, v)| Json::obj().with("path", Json::Arr(k.split('/').map(Json::from).collect())).with("value", v.as_str())).collect();
                    self.act_then(&self.path("dat"), Json::obj().with("name", name.as_str()).with("uuid", uuid.as_str()).with("edits", Json::Arr(edits)), |g, j| {
                        g.ui.player_edits.clear();
                        g.toast(&format!("Saved {} change(s)", j.i64_or("changed", 0)));
                    });
                }
                if !ed.is_empty() && btn(ui, "Discard").clicked() {
                    ed.clear();
                }
                if d.bool_or("has_backup", false) && btn_if(ui, !online, "Undo the last save").clicked() {
                    let (p, u) = (self.path("dat-restore"), uuid.clone());
                    self.dialogs.push(Dialog::confirm("Undo the last save?", "Puts back the character file from before your last save.", "Undo", false, move |g| g.act(&p, Json::obj().with("uuid", u), "Restored")));
                }
                if !ed.is_empty() {
                    ui.label(small(format!("{} unsaved", ed.len())));
                }
            });
            self.ui.player_edits = ed;
        });
    }
}

fn tree(ui: &mut Ui, n: &Json, path: &str, name: Option<&str>, ed: &mut std::collections::BTreeMap<String, String>) {
    let t = n.str_or("t", "");
    let join = |k: &str| if path.is_empty() { k.to_string() } else { format!("{}/{}", path, k) };
    let v = n.get("v");
    match (t.as_str(), v) {
        ("compound", Some(Json::Arr(a))) => {
            let mut body = |ui: &mut Ui| {
                for e in a {
                    if let Some([k, x]) = e.as_arr().map(|x| x.as_slice()) {
                        let k = k.as_str().unwrap_or("").to_string();
                        // A slash inside a name can't be addressed; show it read-only by skipping
                        if !k.contains('/') {
                            tree(ui, x, &join(&k), Some(&k), ed);
                        }
                    }
                }
            };
            match name {
                None => body(ui),
                Some(l) => {
                    CollapsingHeader::new(format!("{}  ({})", l, a.len())).id_salt(path).show(ui, body);
                }
            }
        }
        ("list", Some(Json::Arr(a))) => {
            CollapsingHeader::new(format!("{}  [{} {}]", name.unwrap_or(""), a.len(), n.str_or("et", ""))).id_salt(path).show(ui, |ui| {
                for (i, x) in a.iter().enumerate().take(300) {
                    tree(ui, x, &join(&i.to_string()), Some(&i.to_string()), ed);
                }
            });
        }
        (_, Some(Json::Arr(a))) => {
            ui.label(small(format!("{}: {} values", name.unwrap_or(""), a.len())));
        }
        (_, Some(x)) => {
            let cur = x.as_str().map(|s| s.to_string()).unwrap_or_else(|| x.to_string());
            ui.horizontal(|ui| {
                ui.label(mono(name.unwrap_or("")).color(DIM));
                ui.label(faint(&t).size(11.5));
                let mut v = ed.get(path).cloned().unwrap_or(cur.clone());
                if ui.add(input(&mut v, 260.0).id_salt(("nbt", path))).changed() {
                    if v == cur { ed.remove(path); } else { ed.insert(path.into(), v); }
                }
            });
        }
        _ => {}
    }
}
