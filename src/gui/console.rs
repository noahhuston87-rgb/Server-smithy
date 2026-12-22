//! The live console: log, search, quick actions, command builder and command suggestions.

use super::theme::*;
use super::{dialogs, Gui};
use crate::json::Json;
use eframe::egui::{self, *};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Own,
    Cmd,
    Err,
    Warn,
    Join,
}
struct Line {
    text: String,
    low: String,
    kind: Kind,
    h: f32,
}
pub struct Console {
    id: String,
    seq: u64,
    lines: Vec<Line>,
    width: f32,
    filter: String,
    search: String,
    follow: bool,
    pub cmd: String,
    hist: Vec<String>,
    hi: i64,
    drawer: bool,
    pick: Option<Json>,
    vals: std::collections::BTreeMap<String, String>,
    sug: i64,
    sug_off: bool,
}
impl Default for Console {
    fn default() -> Self {
        Console { id: String::new(), seq: 0, lines: vec![], width: 0.0, filter: "all".into(), search: String::new(), follow: true, cmd: String::new(), hist: vec![], hi: -1, drawer: true, pick: None, vals: Default::default(), sug: -1, sug_off: false }
    }
}

fn kind(l: &str) -> Kind {
    if l.starts_with("[Server Smithy]") || l.starts_with("[Step ") {
        return Kind::Own;
    }
    if l.starts_with("> ") {
        return Kind::Cmd;
    }
    let u = l;
    if u.contains("/ERROR]") || u.contains("/FATAL]") || u.contains("ERROR]") || u.contains("Exception") || u.contains("Error:") || u.contains(" ERROR ") || u.starts_with("\tat ") || u.contains("LogError") || u.contains("Fatal") {
        return Kind::Err;
    }
    if u.contains("/WARN]") || u.contains("WARN]") || u.contains("Warning:") || u.contains(" WARN ") {
        return Kind::Warn;
    }
    if u.contains("joined the game") || u.contains("left the game") || u.contains("]: <") || u.contains("[Server] ") || u.contains(" joined") || u.contains(" disconnected") {
        return Kind::Join;
    }
    Kind::Plain
}
fn color(k: Kind) -> Color32 {
    match k {
        Kind::Plain => Color32::from_rgb(201, 205, 210),
        Kind::Own => SILVER1,
        Kind::Cmd => LINK,
        Kind::Err => BAD,
        Kind::Warn => WARN,
        Kind::Join => GOOD,
    }
}
fn job(l: &Line, w: f32) -> text::LayoutJob {
    let mut j = text::LayoutJob::single_section(l.text.clone(), TextFormat::simple(FontId::monospace(12.5), color(l.kind)));
    j.wrap.max_width = w;
    j.wrap.break_anywhere = true;
    j
}

impl Console {
    fn visible(&self, l: &Line) -> bool {
        (match self.filter.as_str() {
            "warn" => l.kind == Kind::Warn,
            "err" => l.kind == Kind::Err,
            "chat" => l.kind == Kind::Join,
            _ => true,
        }) && (self.search.is_empty() || l.low.contains(&self.search))
    }
}

impl Gui {
    fn pull_console(&mut self) {
        if self.con.id != self.sel {
            let keep = (self.con.filter.clone(), self.con.follow, self.con.drawer);
            self.con = Console { id: self.sel.clone(), filter: keep.0, follow: keep.1, drawer: keep.2, ..Default::default() };
        }
        let Some(s) = self.app.get(&self.sel) else { return };
        let (seq, new) = s.console_since(self.con.seq);
        if seq < self.con.seq {
            self.con.lines.clear();
        }
        self.con.seq = seq;
        for t in new {
            let k = kind(&t);
            let t = t.replace('\t', "    ");
            self.con.lines.push(Line { low: t.to_lowercase(), text: t, kind: k, h: 0.0 });
        }
        let n = self.con.lines.len();
        if n > 5000 {
            self.con.lines.drain(..n - 5000);
        }
    }

    pub fn send_cmd(&mut self, c: &str) {
        let c = c.trim().trim_start_matches('/').to_string();
        if c.is_empty() {
            return;
        }
        self.con.hist.retain(|x| *x != c);
        self.con.hist.insert(0, c.clone());
        self.con.hi = -1;
        self.bus.post(&self.path("command"), Json::obj().with("cmd", c), |g, r| {
            if let Err(e) = r {
                g.oops(&e)
            }
        });
    }

    pub fn tab_console(&mut self, ui: &mut Ui, s: &Json) {
        self.pull_console();
        let mc = s.bool_or("minecraft", true);
        let running = s.str_or("status", "") == "running" || s.str_or("status", "") == "starting";
        // Tools
        ui.horizontal(|ui| {
            let mut f = self.con.filter.clone();
            segment(ui, &[("all", "All"), ("warn", "Warnings"), ("err", "Errors"), ("chat", if mc { "Chat & players" } else { "Players" })], &mut f);
            self.con.filter = f;
            let r = ui.add(input(&mut self.con.search, 180.0).hint_text("Search the log").prefix(RichText::new(ic::MAGNIFYING_GLASS).color(FAINT)));
            if r.changed() {
                self.con.search = self.con.search.to_lowercase();
            }
            let mut fo = self.con.follow;
            toggle(ui, &mut fo, "Follow");
            self.con.follow = fo;
            if ghost(ui, format!("{}  Copy", ic::COPY)).on_hover_text("Copy everything shown").clicked() {
                let t = self.con.lines.iter().filter(|l| self.con.visible(l)).map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
                ui.ctx().copy_text(t);
                self.toast("Copied");
            }
            if ghost(ui, format!("{}  Clear", ic::ERASER)).clicked() {
                self.con.lines.clear();
            }
            if mc && !self.con.drawer {
                right(ui, |ui| {
                    if ghost(ui, format!("Commands  {}", ic::CARET_LEFT)).clicked() {
                        self.con.drawer = true;
                    }
                });
            }
        });
        ui.add_space(4.0);
        if mc && self.con.drawer {
            egui::Panel::right("commands").exact_size(286.0).resizable(false).show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 14, right: 0, top: 0, bottom: 0 })).show(ui, |ui| self.command_drawer(ui, s, running));
        }
        // Command line and quick actions sit under the log
        egui::Panel::bottom("cmdline").resizable(false).show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 })).show(ui, |ui| {
            let q = self.bus.get(&self.path("quick"), 15000);
            let q = q.as_ref().and_then(|q| q.as_arr()).cloned().unwrap_or_default();
            if !q.is_empty() && (mc || running) {
                ui.horizontal_wrapped(|ui| {
                    for a in &q {
                        if small_btn(ui, a.str_or("label", "")).on_hover_text(a.str_or("steps", "")).clicked() {
                            self.act(&self.path("quick"), Json::obj().with("line", a.i64_or("line", 0)), &a.str_or("label", ""));
                        }
                    }
                });
                ui.add_space(6.0);
            }
            self.command_line(ui, s, mc, running);
        });
        CentralPanel::default().frame(Frame::new().fill(Color32::from_rgb(10, 11, 12)).stroke(Stroke::new(1.0, LINE)).corner_radius(5).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| self.log(ui, s));
    }

    fn log(&mut self, ui: &mut Ui, s: &Json) {
        let w = (ui.available_width() - 12.0).max(100.0);
        if (w - self.con.width).abs() > 0.5 {
            self.con.width = w;
            for l in &mut self.con.lines {
                l.h = 0.0;
            }
        }
        for l in self.con.lines.iter_mut().filter(|l| l.h == 0.0) {
            let j = job(l, w);
            l.h = ui.ctx().fonts_mut(|f| f.layout_job(j)).size().y + 2.0;
        }
        let con = &mut self.con;
        let shown: Vec<usize> = (0..con.lines.len()).filter(|i| con.visible(&con.lines[*i])).collect();
        if shown.is_empty() {
            let (a, b) = if !con.lines.is_empty() {
                ("Nothing matches", "Change the filter or the search to see more of the log.")
            } else if s.str_or("status", "") == "stopped" {
                ("The server is stopped", "Press Start and its output shows up here.")
            } else {
                ("Waiting for output", "Lines appear here as the server writes them.")
            };
            empty(ui, ic::TERMINAL_WINDOW, a, b);
            return;
        }
        let total: f32 = shown.iter().map(|i| con.lines[*i].h).sum();
        let out = ScrollArea::vertical().id_salt(("log", &con.id)).auto_shrink([false, false]).stick_to_bottom(con.follow).show_viewport(ui, |ui, vp| {
            ui.set_height(total);
            ui.set_width(w);
            let top = ui.max_rect().top();
            let left = ui.max_rect().left();
            let mut y = 0.0;
            for i in &shown {
                let l = &con.lines[*i];
                if y + l.h >= vp.min.y - 40.0 && y <= vp.max.y + 40.0 {
                    let r = Rect::from_min_size(pos2(left, top + y), vec2(w, l.h));
                    let c = &mut ui.new_child(UiBuilder::new().id_salt(*i).max_rect(r).layout(Layout::left_to_right(Align::Min)));
                    c.add(Label::new(job(l, w)).selectable(true));
                }
                y += l.h;
                if y > vp.max.y + 40.0 {
                    break;
                }
            }
        });
        // Scrolling up by hand stops following; reaching the end starts again.
        let end = out.content_size.y - out.inner_rect.height();
        if ui.input(|i| i.smooth_scroll_delta.y > 0.5) && ui.rect_contains_pointer(out.inner_rect) && end > 4.0 {
            con.follow = false;
        } else if !con.follow && out.state.clamped_offset().y >= end - 2.0 && ui.input(|i| i.smooth_scroll_delta.y < -0.5) {
            con.follow = true;
        }
    }

    fn command_line(&mut self, ui: &mut Ui, s: &Json, mc: bool, running: bool) {
        let id = Id::unique("cmd-input");
        let (list, usage, building) = if mc && !self.con.sug_off && ui.memory(|m| m.has_focus(id)) { self.suggest(&self.con.cmd.clone(), s) } else { (vec![], String::new(), false) };
        // Keys the suggestions use have to be taken before the text box sees them
        let mut take: Option<usize> = None;
        let mut send = false;
        if ui.memory(|m| m.has_focus(id)) {
            ui.input_mut(|i| {
                if !list.is_empty() {
                    if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        self.con.sug = (self.con.sug + 1).min(list.len() as i64 - 1);
                    }
                    if self.con.sug >= 0 && i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        self.con.sug -= 1;
                    }
                    if i.consume_key(Modifiers::NONE, Key::Tab) {
                        take = Some(self.con.sug.max(0) as usize);
                    }
                    if self.con.sug >= 0 && i.consume_key(Modifiers::NONE, Key::Enter) {
                        take = Some(self.con.sug as usize);
                    }
                    if i.consume_key(Modifiers::NONE, Key::Escape) {
                        self.con.sug_off = true;
                    }
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.con.hi = (self.con.hi + 1).min(self.con.hist.len() as i64 - 1);
                    if let Some(h) = self.con.hist.get(self.con.hi.max(0) as usize) {
                        self.con.cmd = h.clone();
                        self.con.sug_off = true;
                    }
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.con.hi = (self.con.hi - 1).max(-1);
                    self.con.cmd = if self.con.hi < 0 { String::new() } else { self.con.hist[self.con.hi as usize].clone() };
                }
                if i.consume_key(Modifiers::NONE, Key::Enter) {
                    send = true;
                }
            });
        }
        let fr = Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE2)).corner_radius(6).inner_margin(Margin { left: 12, right: 5, top: 4, bottom: 4 }).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_centered(|ui| {
                ui.set_height(32.0);
                ui.label(mono(if mc { "/" } else { ">" }).color(FAINT));
                let hint = if !running { "Start the server to send commands" } else if mc { "Type a command and press Enter, for example: say hello" } else { "Type a server command and press Enter" };
                let w = ui.available_width() - 98.0;
                let r = ui.add(TextEdit::singleline(&mut self.con.cmd).id(id).font(FontId::monospace(13.5)).frame(Frame::NONE).align(Align2::LEFT_CENTER).min_size(vec2(w, 30.0)).desired_width(w).hint_text(hint).lock_focus(true));
                if r.changed() {
                    self.con.sug = -1;
                    self.con.sug_off = false;
                }
                if silver_if(ui, running, format!("{}  Send", ic::PAPER_PLANE_RIGHT)).clicked() {
                    send = true;
                }
            });
        });
        let mut set_end = false;
        if (!list.is_empty() || !usage.is_empty() || building) && !self.con.sug_off {
            Area::new(Id::unique("suggest")).order(Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(fr.response.rect.left_top() - vec2(0.0, 6.0)).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).inner_margin(Margin::same(6)).show(ui, |ui| {
                    ui.set_width(460.0);
                    if !usage.is_empty() {
                        ui.label(mono(&usage).color(DIM));
                    }
                    if building {
                        ui.label(small("Reading the game and mod files for the item list… (first time only)"));
                    }
                    ScrollArea::vertical().max_height(230.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (i, (k, n)) in list.iter().enumerate() {
                            let on = i as i64 == self.con.sug;
                            let r = ui.add(Button::selectable(on, if n.is_empty() || n == k { k.clone() } else { n.clone() }).right_text(if n.is_empty() || n == k { RichText::new("") } else { mono(k).size(11.5).color(FAINT) }).min_size(vec2(ui.available_width(), 24.0)));
                            if on {
                                r.scroll_to_me(None);
                            }
                            if r.is_pointer_button_down_on() || r.clicked() {
                                take = Some(i);
                            }
                        }
                    });
                    if !list.is_empty() {
                        ui.label(faint("↑ ↓ to choose · Tab to pick · Esc to hide").size(12.0));
                    }
                });
            });
        }
        if let Some((k, _)) = take.and_then(|i| list.get(i)) {
            let c = &self.con.cmd;
            let cut = c.rfind(' ').map(|i| i + 1).unwrap_or(if c.starts_with('/') { 1 } else { 0 });
            self.con.cmd = format!("{}{} ", &c[..cut], k);
            self.con.sug = -1;
            set_end = true;
        } else if send && running {
            let c = std::mem::take(&mut self.con.cmd);
            self.send_cmd(&c);
            self.con.follow = true;
        }
        if set_end {
            if let Some(mut st) = TextEdit::load_state(ui.ctx(), id) {
                let e = text::CCursor::new(self.con.cmd.chars().count());
                st.cursor.set_char_range(Some(text::CCursorRange::one(e)));
                st.store(ui.ctx(), id);
            }
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    fn command_drawer(&mut self, ui: &mut Ui, s: &Json, running: bool) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("COMMANDS").family(display()).size(11.5));
            right(ui, |ui| {
                if ghost(ui, format!("Hide  {}", ic::CARET_RIGHT)).clicked() {
                    self.con.drawer = false;
                }
            });
        });
        let q = self.search_box(ui, "commands", "Search commands", ui.available_width());
        let all = self.bus.get("commands", 60000);
        let all: Vec<Json> = all.and_then(|a| a.as_arr().cloned()).unwrap_or_default();
        egui::Panel::bottom("cmd-form").resizable(false).show_separator_line(false).frame(Frame::NONE).show(ui, |ui| {
            if self.con.pick.is_some() {
                self.command_form(ui, s, running, &all);
            } else if ghost(ui, format!("{}  Add your own command", ic::PLUS)).clicked() {
                self.dialogs.push(dialogs::add_command(all.clone()));
            }
        });
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            ScrollArea::vertical().id_salt("cmds").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut last = String::new();
                for c in &all {
                    let (n, t, g) = (c.str_or("name", ""), c.str_or("template", ""), c.str_or("group", ""));
                    if !q.is_empty() && !format!("{} {}", n, t).to_lowercase().contains(&q) {
                        continue;
                    }
                    if g != last {
                        ui.add_space(8.0);
                        caps(ui, &g);
                        last = g;
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 10.0, 42.0), Sense::click());
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &n));
                    if resp.hovered() || resp.has_focus() {
                        ui.painter().rect_filled(r, 5.0, CARD);
                    }
                    let p = ui.painter().with_clip_rect(r);
                    p.text(r.left_top() + vec2(8.0, 4.0), Align2::LEFT_TOP, &n, FontId::proportional(14.0), TEXT);
                    p.text(r.left_top() + vec2(8.0, 23.0), Align2::LEFT_TOP, format!("/{}", t), FontId::monospace(11.5), FAINT);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if t.contains('{') {
                            self.con.vals.clear();
                            self.con.pick = Some(c.clone());
                        } else if running {
                            self.send_cmd(&t);
                        } else {
                            self.oops("Start the server first");
                        }
                    }
                }
            });
        });
    }

    fn command_form(&mut self, ui: &mut Ui, s: &Json, running: bool, all: &[Json]) {
        let Some(c) = self.con.pick.clone() else { return };
        let t = c.str_or("template", "");
        let mut params: Vec<String> = vec![];
        let mut rest = t.as_str();
        while let Some(i) = rest.find('{') {
            let Some(e) = rest[i..].find('}') else { break };
            let p = rest[i + 1..i + e].to_string();
            if !params.contains(&p) {
                params.push(p);
            }
            rest = &rest[i + e + 1..];
        }
        let online: Vec<String> = s.get("online").and_then(|o| o.as_arr()).map(|o| o.iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect()).unwrap_or_default();
        ui.add_space(6.0);
        hr(ui);
        ui.label(b(c.str_or("name", "")));
        if !c.str_or("desc", "").is_empty() {
            help(ui, c.str_or("desc", ""));
        }
        let w = ui.available_width() - 12.0;
        for p in &params {
            caps(ui, p);
            let mut v = self.con.vals.get(p).cloned().unwrap_or_default();
            let fixed: Option<Vec<String>> = match p.as_str() {
                "player" | "target" if !online.is_empty() => Some(online.clone()),
                "mode" => Some(["survival", "creative", "adventure", "spectator"].map(String::from).to_vec()),
                "difficulty" => Some(["peaceful", "easy", "normal", "hard"].map(String::from).to_vec()),
                _ => None,
            };
            if let Some(l) = fixed {
                if v.is_empty() {
                    v = l[0].clone();
                }
                combo(ui, ("cmdv", p), w, &mut v, &l.iter().map(|x| (x.clone(), x.clone())).collect::<Vec<_>>());
            } else {
                self.suggest_box(ui, &format!("cmdv-{p}"), p, &mut v, w);
            }
            self.con.vals.insert(p.clone(), v);
        }
        let mut made = t.clone();
        for p in &params {
            made = made.replace(&format!("{{{}}}", p), self.con.vals.get(p).map(|x| x.trim()).unwrap_or(""));
        }
        let made = made.split_whitespace().collect::<Vec<_>>().join(" ");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if silver_if(ui, running, "Run").clicked() {
                self.send_cmd(&made);
            }
            if btn(ui, "Edit first").on_hover_text("Put it in the command line").clicked() {
                self.con.cmd = made;
                ui.memory_mut(|m| m.request_focus(Id::unique("cmd-input")));
            }
            if ghost(ui, "Close").clicked() {
                self.con.pick = None;
            }
        });
        if c.bool_or("custom", false) && ui.link(RichText::new("Delete this command").color(BAD).size(13.0)).clicked() {
            let mine: Vec<Json> = all.iter().filter(|x| x.bool_or("custom", false) && x.str_or("name", "") != c.str_or("name", "")).map(|x| Json::obj().with("name", x.str_or("name", "")).with("template", x.str_or("template", "")).with("desc", x.str_or("desc", ""))).collect();
            self.con.pick = None;
            self.bus.post("commands", Json::obj().with("custom", Json::Arr(mine)), |g, _| g.bus.stale("commands"));
        }
    }

    /// A text box that offers matching items, effects, entities, players…
    pub fn suggest_box(&mut self, ui: &mut Ui, id: &str, kind: &str, v: &mut String, w: f32) {
        let hint = match kind { "item" | "block" | "effect" | "enchantment" | "entity" => format!("search {}s", kind), "rule" => "search game rules".into(), "player" | "target" => "player name".into(), o => o.to_string() };
        let eid = Id::unique(("sug", id));
        let r = ui.add(input(v, w - 18.0).id(eid).hint_text(hint));
        let kind = if kind == "rule" { "gamerule" } else { kind };
        if !["item", "block", "effect", "enchantment", "entity", "gamerule", "player", "target"].contains(&kind) {
            return;
        }
        let s = self.server(&self.sel).unwrap_or_else(Json::obj);
        let open = r.has_focus() || ui.data(|d| d.get_temp::<bool>(eid.with("hot")).unwrap_or(false));
        if !open {
            return;
        }
        let (list, building) = self.kind_list(&[kind.to_string()], &s);
        let m = rank(&list, v, 60);
        let mut hot = false;
        if building || !m.is_empty() && !(m.len() == 1 && m[0].0 == *v) {
            let a = Area::new(eid.with("pop")).order(Order::Tooltip).pivot(Align2::LEFT_BOTTOM).fixed_pos(r.rect.left_top() - vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(w.max(250.0));
                    if building {
                        ui.label(small("Reading the game and mod files… (first time only)"));
                    }
                    ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (k, n) in &m {
                            let x = ui.add(Button::selectable(false, if n.is_empty() { k.clone() } else { n.clone() }).right_text(if n.is_empty() { RichText::new("") } else { mono(k).size(11.0).color(FAINT) }).min_size(vec2(ui.available_width(), 24.0)));
                            if x.is_pointer_button_down_on() || x.clicked() {
                                *v = k.clone();
                            }
                        }
                    });
                });
            });
            hot = a.response.contains_pointer();
        }
        ui.data_mut(|d| d.insert_temp(eid.with("hot"), hot));
    }

    fn registry(&self) -> Option<Arc<Json>> {
        let p = self.path("registry");
        let r = self.bus.get(&p, 600_000)?;
        if r.bool_or("building", false) {
            return self.bus.get(&p, 2000);
        }
        Some(r)
    }
    fn kind_list(&self, k: &[String], s: &Json) -> (Vec<(String, String)>, bool) {
        if k.len() > 1 {
            return (k.iter().map(|x| (x.clone(), String::new())).collect(), false);
        }
        let k = k.first().map(|x| x.as_str()).unwrap_or("");
        let players = |all: bool| {
            let mut v: Vec<(String, String)> = s.get("online").and_then(|o| o.as_arr()).map(|o| o.iter().filter_map(|x| x.as_str()).map(|x| (x.to_string(), String::new())).collect()).unwrap_or_default();
            v.extend([("@a", "all players"), ("@p", "nearest player"), ("@r", "random player"), ("@s", "yourself")].map(|(a, b)| (a.to_string(), b.to_string())));
            if all {
                v.push(("@e".into(), "all entities".into()));
            }
            v
        };
        let reg = |n: &str| match self.registry() {
            Some(r) if !r.bool_or("building", false) => (r.get(n).and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|e| Some((e.as_arr()?.first()?.as_str()?.to_string(), e.as_arr()?.get(1).and_then(|x| x.as_str()).unwrap_or("").to_string()))).collect()).unwrap_or_default(), false),
            _ => (vec![], true),
        };
        match k {
            "player" => (players(false), false),
            "target" => (players(true), false),
            "destination" => {
                let mut v = players(false);
                v.push(("~ ~ ~".into(), "coordinates (x y z)".into()));
                (v, false)
            }
            "mode" => (["survival", "creative", "adventure", "spectator"].iter().map(|x| (x.to_string(), String::new())).collect(), false),
            "gamerule" => {
                let minor = crate::server::mc_minor(&s.str_or("mc_version", "1.20"));
                (crate::catalog::gamerules_json(minor).as_arr().map(|a| a.iter().map(|r| (r.str_or("name", ""), r.str_or("desc", ""))).collect()).unwrap_or_default(), false)
            }
            "x" | "y" | "z" | "x1" | "y1" | "z1" | "x2" | "y2" | "z2" => (vec![("~".into(), "current position".into())], false),
            "item" => reg("items"),
            "block" => reg("blocks"),
            "effect" => reg("effects"),
            "enchantment" => reg("enchantments"),
            "entity" => reg("entities"),
            _ => (vec![], false),
        }
    }
    /// What fits at the end of a half-typed command.
    fn suggest(&self, text: &str, s: &Json) -> (Vec<(String, String)>, String, bool) {
        let t = text.trim_start_matches('/');
        if t.is_empty() && !text.starts_with('/') {
            return (vec![], String::new(), false);
        }
        let modern = crate::server::mc_minor(&s.str_or("mc_version", "1.20")) >= 13;
        let toks: Vec<&str> = t.split(' ').collect();
        let cur = toks.last().copied().unwrap_or("");
        let g = grammar(modern);
        if toks.len() == 1 {
            let mut l: Vec<(String, String)> = vec![];
            for (n, _) in &g {
                let h = n.split(' ').next().unwrap_or("").to_string();
                if !l.iter().any(|x| x.0 == h) {
                    l.push((h, String::new()));
                }
            }
            return (rank(&l, cur, 80), String::new(), false);
        }
        // Commands with a sub-command are written "effect give"
        let subs: Vec<&str> = g.iter().filter_map(|(n, _)| n.split_once(' ')).filter(|(a, _)| *a == toks[0]).map(|x| x.1).collect();
        let (name, at) = if !subs.is_empty() {
            if toks.len() == 2 {
                let l: Vec<_> = subs.iter().map(|x| (x.to_string(), String::new())).collect();
                return (rank(&l, cur, 80), format!("/{} <{}>", toks[0], subs.join("|")), false);
            }
            (format!("{} {}", toks[0], toks[1]), 2)
        } else {
            (toks[0].to_string(), 1)
        };
        let Some((_, args)) = g.iter().find(|(n, _)| *n == name) else { return (vec![], String::new(), false) };
        let args: Vec<&str> = args.split(' ').filter(|x| !x.is_empty()).collect();
        let i = toks.len() - 1 - at;
        let usage = format!("/{} {}", name, args.iter().map(|a| format!("<{}>", a)).collect::<Vec<_>>().join(" "));
        let Some(a) = args.get(i) else { return (vec![], usage, false) };
        let opts: Vec<String> = a.split('|').map(|x| x.to_string()).collect();
        let (l, bld) = self.kind_list(&opts, s);
        (rank(&l, cur, 80), usage, bld)
    }
}

fn rank(l: &[(String, String)], q: &str, max: usize) -> Vec<(String, String)> {
    let q = q.trim().to_lowercase();
    let mut v: Vec<(u8, &(String, String))> = l
        .iter()
        .filter_map(|e| {
            let id = e.0.to_lowercase();
            let sh = id.split_once(':').map(|x| x.1).unwrap_or(&id);
            let n = e.1.to_lowercase();
            let s = if q.is_empty() || id == q || sh == q { 0 } else if sh.starts_with(&q) || id.starts_with(&q) { 1 } else if n.starts_with(&q) { 2 } else if id.contains(&q) || n.contains(&q) { 3 } else { return None };
            Some((s, e))
        })
        .collect();
    if !q.is_empty() {
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1 .0.cmp(&b.1 .0)));
    }
    v.into_iter().take(max).map(|x| x.1.clone()).collect()
}

fn grammar(modern: bool) -> Vec<(&'static str, &'static str)> {
    let mut v = vec![
        ("ban", "player reason"),
        ("clear", "player item count"),
        ("deop", "player"),
        ("difficulty", "peaceful|easy|normal|hard"),
        ("defaultgamemode", "mode"),
        ("enchant", "player enchantment level"),
        ("experience add", "player amount levels|points"),
        ("experience set", "player amount levels|points"),
        ("experience query", "player levels|points"),
        ("fill", "x1 y1 z1 x2 y2 z2 block"),
        ("forge tps", ""),
        ("gamemode", "mode player"),
        ("gamerule", "gamerule value"),
        ("give", "player item count"),
        ("help", ""),
        ("kick", "player reason"),
        ("kill", "target"),
        ("list", ""),
        ("locate structure", "structure"),
        ("locate biome", "biome"),
        ("me", "message"),
        ("msg", "player message"),
        ("op", "player"),
        ("pardon", "player"),
        ("reload", ""),
        ("save-all", "flush"),
        ("save-off", ""),
        ("save-on", ""),
        ("say", "message"),
        ("seed", ""),
        ("setblock", "x y z block"),
        ("setworldspawn", "x y z"),
        ("spawnpoint", "player x y z"),
        ("stop", ""),
        ("summon", "entity x y z"),
        ("teleport", "player destination"),
        ("tell", "player message"),
        ("tellraw", "player json"),
        ("time set", "day|night|noon|midnight"),
        ("time add", "amount"),
        ("time query", "daytime|gametime|day"),
        ("tp", "player destination"),
        ("tps", ""),
        ("weather", "clear|rain|thunder duration"),
        ("whitelist add", "player"),
        ("whitelist remove", "player"),
        ("whitelist on", ""),
        ("whitelist off", ""),
        ("whitelist list", ""),
        ("whitelist reload", ""),
        ("worldborder set", "size seconds"),
        ("worldborder center", "x z"),
        ("worldborder add", "size"),
        ("worldborder get", ""),
    ];
    if modern {
        v.extend([("effect give", "player effect seconds amplifier true|false"), ("effect clear", "player effect")]);
    } else {
        v.extend([("effect", "player effect seconds amplifier"), ("xp", "amount player")]);
    }
    v.sort();
    v
}
