//! Questions and small forms that open over the window.

use super::theme::*;
use super::Gui;
use crate::json::Json;
use eframe::egui::{self, *};
use std::path::PathBuf;

type Act = Box<dyn FnOnce(&mut Gui) + Send>;
type FormAct = Box<dyn FnOnce(&mut Gui, Json) + Send>;

pub enum Kind {
    Text,
    Num,
    Password,
    Check,
    Choice(Vec<(String, String)>),
    Suggest(&'static str),
    Folder,
}
pub struct Field {
    pub key: &'static str,
    pub label: String,
    pub kind: Kind,
    pub val: String,
    pub hint: String,
}
impl Field {
    pub fn new(key: &'static str, label: &str, kind: Kind, val: &str, hint: &str) -> Field {
        Field { key, label: label.into(), kind, val: val.into(), hint: hint.into() }
    }
}
pub struct Form {
    pub title: String,
    pub help: String,
    pub fields: Vec<Field>,
    pub ok: String,
    pub link: Option<(String, String)>,
    pub on: Option<FormAct>,
}
pub struct Ask {
    pub id: String,
    pub name: String,
    pub q: String,
    pub key: String,
    pub ans: String,
    pub busy: bool,
}
pub enum Dialog {
    Confirm { title: String, text: String, ok: String, danger: bool, on: Option<Act> },
    Form(Form),
    Text { title: String, text: String, ask: Option<(String, String)> },
    Ask(Ask),
    Steam(Steam),
    Delete { id: String, name: String, up: bool, typed: String, keep: bool },
    Update { info: Option<Result<Json, String>>, busy: String },
    Quick { text: String, path: String },
    About,
    Closing,
}
impl Dialog {
    pub fn confirm(title: &str, text: &str, ok: &str, danger: bool, on: impl FnOnce(&mut Gui) + Send + 'static) -> Dialog {
        Dialog::Confirm { title: title.into(), text: text.into(), ok: ok.into(), danger, on: Some(Box::new(on)) }
    }
    pub fn form(title: &str, help: &str, fields: Vec<Field>, ok: &str, on: impl FnOnce(&mut Gui, Json) + Send + 'static) -> Dialog {
        Dialog::Form(Form { title: title.into(), help: help.into(), fields, ok: ok.into(), link: None, on: Some(Box::new(on)) })
    }
    fn width(&self) -> f32 {
        match self {
            Dialog::Text { .. } => 940.0,
            Dialog::Ask(_) | Dialog::Quick { .. } => 760.0,
            Dialog::Closing | Dialog::About => 420.0,
            Dialog::Steam(_) => 720.0,
            _ => 540.0,
        }
    }
}

pub fn add_command(all: Vec<Json>) -> Dialog {
    Dialog::form(
        "Add your own command",
        "Use {player}, {item}, {count} or any {word} for blanks you fill in each time.",
        vec![
            Field::new("name", "Name", Kind::Text, "", "Heal everyone"),
            Field::new("template", "Command", Kind::Text, "", "effect give @a minecraft:instant_health 1 10"),
            Field::new("desc", "Description", Kind::Text, "", "optional"),
        ],
        "Save",
        move |g, v| {
            let t = v.str_or("template", "").trim().trim_start_matches('/').to_string();
            if v.str_or("name", "").trim().is_empty() || t.is_empty() {
                g.oops("Fill in a name and a command");
                g.dialogs.push(add_command(all));
                return;
            }
            let mut mine: Vec<Json> = all.iter().filter(|x| x.bool_or("custom", false)).map(|x| Json::obj().with("name", x.str_or("name", "")).with("template", x.str_or("template", "")).with("desc", x.str_or("desc", ""))).collect();
            mine.push(Json::obj().with("name", v.str_or("name", "").trim()).with("template", t).with("desc", v.str_or("desc", "")));
            g.act("commands", Json::obj().with("custom", Json::Arr(mine)), "Command saved");
            g.bus.stale("commands");
        },
    )
}

/// Steam sign-in, all in this window.
pub struct Steam {
    pub user: String,
    pub pass: String,
    pub code: String,
    pub show: bool,
    pub err: String,
    pub then_install: Option<String>,
    pub ready: bool,
}
pub fn steam_login(g: &Gui, then_install: Option<String>) -> Dialog {
    crate::steamlogin::reset();
    crate::depotdl::start_qr(&g.app);
    let mut user = g.app.setting("steam_user").as_str().unwrap_or("").to_string();
    if user.is_empty() {
        user = crate::steamlogin::account_on_this_pc();
    }
    Dialog::Steam(Steam { user, pass: String::new(), code: String::new(), show: false, err: String::new(), then_install, ready: false })
}

impl Gui {
    pub fn open_update(&mut self) {
        self.dialogs.push(Dialog::Update { info: None, busy: String::new() });
        self.check_update();
    }
    fn check_update(&mut self) {
        self.bus.fetch("update-check", |g, r| {
            if let Ok(j) = &r {
                g.update = j.bool_or("newer", false).then(|| j.clone());
            }
            for d in &mut g.dialogs {
                if let Dialog::Update { info, .. } = d {
                    *info = Some(r.clone());
                }
            }
        });
    }
    pub fn ask_claude(&mut self, id: &str, q: &str) {
        let name = self.server(id).map(|s| s.str_or("name", "")).unwrap_or_default();
        self.dialogs.push(Dialog::Ask(Ask { id: id.into(), name, q: if q.is_empty() { "What's wrong with this server and how do I fix it?".into() } else { q.into() }, key: String::new(), ans: String::new(), busy: false }));
    }
    pub fn import_dialog(&mut self, game: &str) {
        let games: Vec<(String, String)> = crate::games::index().iter().map(|g| (g.str_or("id", ""), g.str_or("name", ""))).collect();
        self.dialogs.push(Dialog::form(
            "Add a server you already have",
            "Point at the folder the server is installed in. The files stay where they are.",
            vec![Field::new("game", "Game", Kind::Choice(games), if game.is_empty() { "minecraft" } else { game }, ""), Field::new("path", "Folder", Kind::Folder, "", ""), Field::new("name", "Name", Kind::Text, "", "same as the folder")],
            "Add server",
            |g, v| {
                g.act_then("servers/import", v, |g, j| {
                    g.select(&j.str_or("id", ""));
                    g.toast("Server added");
                })
            },
        ));
    }

    pub fn show_dialogs(&mut self, ctx: &egui::Context) {
        let mut all = std::mem::take(&mut self.dialogs);
        let n = all.len();
        let mut out = vec![];
        for (i, mut d) in all.drain(..).enumerate() {
            let w = d.width();
            let m = Modal::new(Id::unique(("dialog", i))).backdrop_color(Color32::from_black_alpha(140)).frame(Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE2)).corner_radius(8).shadow(ctx.global_style().visuals.window_shadow).inner_margin(Margin::same(22))).show(ctx, |ui| {
                ui.set_width(w.min(ctx.content_rect().width() - 80.0));
                self.dialog(ui, &mut d)
            });
            let esc = i + 1 == n && m.should_close() && !matches!(d, Dialog::Closing | Dialog::Ask(_) | Dialog::Steam(_) | Dialog::Quick { .. });
            if !(m.inner || esc) {
                out.push(d);
            }
        }
        out.append(&mut self.dialogs);
        self.dialogs = out;
    }

    /// Returns true when it's done.
    fn dialog(&mut self, ui: &mut Ui, d: &mut Dialog) -> bool {
        let mut close = false;
        let title = |ui: &mut Ui, t: &str| {
            ui.add(Label::new(b(t).size(19.0)).wrap());
            ui.add_space(4.0);
        };
        match d {
            Dialog::Confirm { title: t, text, ok, danger: bad, on } => {
                title(ui, t);
                ui.add(Label::new(dim(text.as_str())).wrap());
                ui.add_space(16.0);
                right_row(ui, |ui| {
                    let go = if *bad { danger(ui, true, ok.as_str()) } else { silver(ui, ok.as_str()) };
                    if go.clicked() || ui.input(|i| i.key_pressed(Key::Enter)) && !*bad {
                        if let Some(f) = on.take() {
                            f(self);
                        }
                        close = true;
                    }
                    if btn(ui, "Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Form(f) => {
                title(ui, &f.title);
                if !f.help.is_empty() {
                    help(ui, f.help.as_str());
                    ui.add_space(8.0);
                }
                let mut enter = false;
                for fl in &mut f.fields {
                    if matches!(fl.kind, Kind::Check) {
                        let mut v = fl.val == "true";
                        toggle(ui, &mut v, &fl.label);
                        fl.val = v.to_string();
                        ui.add_space(4.0);
                        continue;
                    }
                    let lab = fl.label.clone();
                    row(ui, &lab, |ui| {
                        let w = ui.available_width() - 20.0;
                        match &fl.kind {
                            Kind::Text | Kind::Num | Kind::Password => {
                                let r = ui.add(input(&mut fl.val, w).hint_text(fl.hint.clone()).password(matches!(fl.kind, Kind::Password)).id_salt(("form", fl.key)));
                                enter |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                if matches!(fl.kind, Kind::Num) {
                                    fl.val.retain(|c| c.is_ascii_digit() || c == '-' || c == '.');
                                }
                            }
                            Kind::Choice(l) => {
                                let l = l.clone();
                                combo(ui, ("form", fl.key), w, &mut fl.val, &l);
                            }
                            Kind::Suggest(k) => {
                                let mut v = std::mem::take(&mut fl.val);
                                self.suggest_box(ui, &format!("form-{}", fl.key), k, &mut v, w);
                                fl.val = v;
                            }
                            Kind::Folder => {
                                ui.horizontal(|ui| {
                                    ui.add(input(&mut fl.val, w - 110.0).id_salt(("form", fl.key)));
                                    if btn(ui, "Browse…").clicked() {
                                        let key = fl.key;
                                        let put = move |g: &mut Gui, p: PathBuf| {
                                            if let Some(Dialog::Form(f)) = g.dialogs.last_mut() {
                                                if let Some(x) = f.fields.iter_mut().find(|x| x.key == key) {
                                                    x.val = p.to_string_lossy().into_owned();
                                                }
                                            }
                                        };
                                        self.pick_folder("Pick the folder", put);
                                    }
                                });
                            }
                            Kind::Check => {}
                        }
                    });
                }
                if let Some((t, u)) = &f.link {
                    link(ui, t, u);
                }
                ui.add_space(12.0);
                right_row(ui, |ui| {
                    if silver(ui, f.ok.as_str()).clicked() || enter {
                        let mut j = Json::obj();
                        for x in &f.fields {
                            match x.kind {
                                Kind::Num => j.set(x.key, x.val.parse::<f64>().unwrap_or(0.0)),
                                Kind::Check => j.set(x.key, x.val == "true"),
                                _ => j.set(x.key, x.val.trim()),
                            }
                        }
                        if let Some(on) = f.on.take() {
                            on(self, j);
                        }
                        close = true;
                    }
                    if btn(ui, "Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Text { title: t, text, ask } => {
                title(ui, t);
                Frame::new().fill(Color32::from_rgb(10, 11, 12)).stroke(Stroke::new(1.0, LINE)).corner_radius(5).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ScrollArea::vertical().max_height(480.0).auto_shrink([false, false]).show(ui, |ui| ui.add(Label::new(mono(text.as_str())).wrap().selectable(true)));
                });
                ui.add_space(12.0);
                right_row(ui, |ui| {
                    if btn(ui, "Close").clicked() {
                        close = true;
                    }
                    if btn(ui, format!("{}  Copy", ic::COPY)).clicked() {
                        ui.ctx().copy_text(text.clone());
                        self.toast("Copied");
                    }
                    if let Some((id, q)) = ask.clone() {
                        if silver(ui, "Ask Claude about it").clicked() {
                            self.ask_claude(&id, &q);
                            close = true;
                        }
                    }
                });
            }
            Dialog::Steam(st) => {
                use crate::steamlogin::{self as sl, Stage};
                title(ui, "Sign in to Steam");
                use crate::depotdl as dd;
                let q = dd::qr();
                let (mut stage, msg) = sl::status();
                if stage == Stage::Failed {
                    st.err = msg.clone();
                    st.pass.clear();
                    st.code.clear();
                    st.ready = false;
                    sl::reset();
                    dd::start_qr(&self.app);
                    stage = Stage::Idle;
                }
                if stage != Stage::Idle {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                }
                match stage {
                    _ if stage == Stage::Done || q.done => {
                        sl::reset();
                        dd::cancel();
                        self.bus.stale("settings");
                        self.toast("Signed in to Steam");
                        if let Some(id) = st.then_install.take() {
                            self.act(&format!("s/{}/update", id), Json::obj(), "");
                        }
                        return true;
                    }
                    Stage::Working => {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().color(DIM));
                            ui.label(dim(msg.as_str()));
                        });
                    }
                    Stage::Phone => {
                        ui.add_space(4.0);
                        ui.label(b("Approve it on your phone").size(16.0));
                        help(ui, "Open the Steam app on your phone and approve the sign-in. This window carries on by itself.");
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().color(DIM));
                            ui.label(dim("Waiting for your phone…"));
                        });
                    }
                    Stage::Code => {
                        help(ui, "Enter the Steam Guard code from the Steam app on your phone, or from the email Steam just sent you.");
                        ui.add_space(8.0);
                        row(ui, "Code", |ui| {
                            let r = ui.add(input(&mut st.code, 160.0).id_salt("steam-code"));
                            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !st.code.trim().is_empty() {
                                sl::send_code(&std::mem::take(&mut st.code));
                            } else if !r.has_focus() && st.code.is_empty() {
                                r.request_focus();
                            }
                        });
                    }
                    _ => {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                        ui.add_space(8.0);
                        let first = !std::mem::replace(&mut st.ready, true);
                        let mut go = false;
                        let side = 216.0;
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - side - 28.0);
                                ui.label(b("Sign in with your password"));
                                ui.add_space(6.0);
                                ui.label(small("Account name (not your profile name)"));
                                let r = ui.add(input(&mut st.user, ui.available_width() - 20.0).id_salt("steam-user"));
                                if first && st.user.is_empty() {
                                    r.request_focus();
                                }
                                ui.add_space(4.0);
                                ui.label(small("Password"));
                                let r = ui.add(input(&mut st.pass, ui.available_width() - 20.0).password(!st.show).id_salt("steam-pass"));
                                go = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                if first && !st.user.is_empty() {
                                    r.request_focus();
                                }
                                ui.add_space(4.0);
                                toggle(ui, &mut st.show, "Show the password");
                                if !st.err.is_empty() {
                                    ui.add_space(6.0);
                                    note(ui, WARN, ic::WARNING, &st.err);
                                }
                                ui.add_space(8.0);
                                if silver(ui, "Sign in").clicked() {
                                    go = true;
                                }
                            });
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.set_width(side);
                                ui.label(b("Or scan this QR code"));
                                ui.add_space(6.0);
                                if q.grid.is_empty() {
                                    ui.allocate_ui(vec2(side, side), |ui| {
                                        ui.set_min_height(side);
                                        if q.failed {
                                            ui.add(Label::new(dim(q.msg.as_str())).wrap());
                                            ui.add_space(6.0);
                                            if btn(ui, "Try again").clicked() {
                                                dd::start_qr(&self.app);
                                            }
                                        } else {
                                            ui.horizontal(|ui| {
                                                ui.add(Spinner::new().color(DIM));
                                                ui.label(dim(q.msg.as_str()));
                                            });
                                        }
                                    });
                                } else {
                                    let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                                    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "QR code to sign in to Steam"));
                                    let p = ui.painter();
                                    p.rect_filled(r, 6, Color32::WHITE);
                                    // Whole pixels, so every square is the same size and sharp
                                    let px = ui.ctx().pixels_per_point();
                                    let n = q.grid.len() as f32;
                                    let c = ((side - 8.0) * px / n).floor() / px;
                                    let o = r.center() - vec2(c * n / 2.0, c * n / 2.0);
                                    let o = pos2((o.x * px).round() / px, (o.y * px).round() / px);
                                    for (y, l) in q.grid.iter().enumerate() {
                                        for (x, dark) in l.iter().enumerate() {
                                            if *dark {
                                                p.rect_filled(Rect::from_min_size(o + vec2(x as f32 * c, y as f32 * c), vec2(c, c)), 0, Color32::BLACK);
                                            }
                                        }
                                    }
                                }
                                ui.add_space(4.0);
                                help(ui, "On your phone: Steam app → Steam Guard → scan, then approve.");
                            });
                        });
                        ui.add_space(8.0);
                        help(ui, "Your password goes straight to Valve's SteamCMD and isn't saved. With the QR code, the open-source DepotDownloader keeps you signed in on this PC.");
                        if go {
                            match sl::start(&self.app, &st.user, st.pass.clone()) {
                                Ok(()) => {
                                    dd::cancel();
                                    st.err.clear();
                                    st.pass.clear();
                                }
                                Err(e) => st.err = e,
                            }
                        }
                        right_row(ui, |ui| {
                            if btn(ui, "Cancel").clicked() {
                                dd::cancel();
                                close = true;
                            }
                        });
                        return close;
                    }
                }
                ui.add_space(14.0);
                right_row(ui, |ui| {
                    if stage == Stage::Code && silver(ui, "Continue").clicked() && !st.code.trim().is_empty() {
                        sl::send_code(&std::mem::take(&mut st.code));
                    }
                    if btn(ui, "Cancel").clicked() {
                        sl::reset();
                        close = true;
                    }
                });
            }
            Dialog::Ask(a) => {
                title(ui, &format!("Ask Claude about {}", a.name));
                help(ui, "Sends this server's diagnostic report (checks, settings, mod list, recent console and the newest crash report) to Claude with your question, using your own Claude API key.");
                ui.add_space(6.0);
                let has = !self.app.setting("anthropic_api_key").as_str().unwrap_or("").is_empty();
                if !has {
                    row(ui, "Claude API key", |ui| {
                        ui.add(input(&mut a.key, ui.available_width() - 20.0).password(true).hint_text("sk-ant-…"));
                        ui.horizontal(|ui| {
                            ui.label(small("Saved on this PC only. Get one at"));
                            link(ui, "platform.claude.com", "https://platform.claude.com/settings/keys");
                        });
                    });
                }
                ui.add(area(&mut a.q, 3));
                if a.busy {
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new().color(DIM));
                        ui.label(dim("Asking Claude… this can take up to a minute"));
                    });
                } else if !a.ans.is_empty() {
                    ui.add_space(6.0);
                    ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show(ui, |ui| rich(ui, &a.ans));
                }
                ui.add_space(12.0);
                right_row(ui, |ui| {
                    if silver_if(ui, !a.busy && (has || !a.key.trim().is_empty()), "Ask").clicked() {
                        a.busy = true;
                        a.ans.clear();
                        let mut j = Json::obj().with("question", a.q.as_str());
                        if !a.key.trim().is_empty() {
                            j.set("api_key", a.key.trim());
                        }
                        let id = a.id.clone();
                        self.bus.post(&format!("s/{}/ask-claude", a.id), j, move |g, r| {
                            for d in &mut g.dialogs {
                                if let Dialog::Ask(a) = d {
                                    if a.id == id {
                                        a.busy = false;
                                        a.ans = match &r { Ok(j) => j.str_or("answer", ""), Err(e) if e == "NO_KEY" => "Add your Claude API key above first.".into(), Err(e) => e.clone() };
                                    }
                                }
                            }
                        });
                    }
                    if btn(ui, "Close").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Delete { id, name, up, typed, keep } => {
                title(ui, &format!("Delete \"{}\"?", name));
                ui.add(Label::new(dim("The whole server (saves, mods and settings) moves to the Recycle Bin, so you can still restore it from there.")).wrap());
                ui.add_space(8.0);
                if *up {
                    note(ui, WARN, ic::WARNING, "Stop the server first.");
                }
                toggle(ui, keep, "Keep its backups (moved to \"kept backups\" in the Server Smithy folder)");
                ui.add_space(8.0);
                ui.label(dim("Type the server's name to confirm:"));
                ui.add(input(typed, ui.available_width() - 20.0).hint_text(name.clone()));
                ui.add_space(14.0);
                let ok = !*up && typed.trim() == name.trim();
                right_row(ui, |ui| {
                    if danger(ui, ok, format!("{}  Delete server", ic::TRASH)).clicked() {
                        let gone = id.clone();
                        self.act_then(&format!("s/{}/delete-server", id), Json::obj().with("keep_backups", *keep), move |g, j| {
                            g.drafts.retain(|k, _| !k.starts_with(&format!("{}|", gone)));
                            if g.sel == gone {
                                g.sel.clear();
                                g.page = super::Page::Home;
                            }
                            g.toast(&j.str_or("note", "Deleted"));
                        });
                        close = true;
                    }
                    if btn(ui, "Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Update { info, busy } => {
                title(ui, "Update Server Smithy");
                match info {
                    None => {
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().color(DIM));
                            ui.label(dim("Checking GitHub for updates…"));
                        });
                    }
                    Some(Err(e)) => note(ui, WARN, ic::WARNING, e),
                    Some(Ok(j)) if j.bool_or("newer", false) => {
                        ui.label(b(format!("Version {} is available", j.str_or("latest", ""))).size(16.0));
                        ui.label(dim(format!("You have {}.", j.str_or("current", ""))));
                        let n = j.str_or("notes", "");
                        if !n.is_empty() {
                            ui.add_space(6.0);
                            ScrollArea::vertical().max_height(200.0).show(ui, |ui| rich(ui, &n));
                        }
                    }
                    Some(Ok(j)) => {
                        ui.label(format!("{}  You have the newest version ({}).", ic::CHECK_CIRCLE, j.str_or("current", "")));
                    }
                }
                ui.add_space(8.0);
                help(ui, "Updating stops all servers safely, swaps the program and restarts it. Your servers and settings are kept, and the old version is saved as Server Smithy-previous.exe.");
                if !busy.is_empty() {
                    ui.add_space(6.0);
                    super::progress(ui, -1.0, busy);
                }
                ui.add_space(14.0);
                let newer = matches!(info, Some(Ok(j)) if j.bool_or("newer", false));
                let idle = busy.is_empty();
                right_row(ui, |ui| {
                    let fin = |g: &mut Gui, r: Result<Json, String>| {
                        for d in &mut g.dialogs {
                            if let Dialog::Update { busy, .. } = d {
                                busy.clear();
                            }
                        }
                        match r {
                            Ok(j) => {
                                g.toast(&j.str_or("note", "Updating…"));
                                g.dialogs.push(Dialog::Closing);
                            }
                            Err(e) => g.oops(&e),
                        }
                    };
                    if silver_if(ui, newer && idle, "Update now").clicked() {
                        *busy = "Downloading the new version…".into();
                        self.bus.post("update-github", Json::obj(), fin);
                    }
                    if btn_if(ui, idle, "Use a file…").on_hover_text("Install a Server-Smithy.exe you already downloaded").clicked() {
                        self.pick_file("Pick the new Server Smithy", "Server Smithy", &["exe", "zip"], move |g, p| {
                            g.bus.post("update-path", Json::obj().with("path", p.to_string_lossy().into_owned()), fin);
                        });
                    }
                    if btn_if(ui, idle, "Check again").clicked() {
                        *info = None;
                        self.check_update();
                    }
                    if btn_if(ui, idle, "Close").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Quick { text, path } => {
                title(ui, "Quick actions");
                help(ui, "One button per line above each server's command line: Label | steps | which servers (optional). The file explains every kind of step.");
                ui.label(mono(path.as_str()).size(11.5).color(FAINT));
                ui.add_space(4.0);
                ScrollArea::vertical().max_height(400.0).show(ui, |ui| ui.add(area(text, 18).code_editor()));
                ui.add_space(12.0);
                right_row(ui, |ui| {
                    if silver(ui, "Save").clicked() {
                        self.act("quick-text", Json::obj().with("text", text.as_str()), "Saved");
                        close = true;
                    }
                    if btn(ui, "Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::About => {
                ui.vertical_centered(|ui| {
                    ui.add(Image::new((self.logo.id(), vec2(88.0, 88.0))));
                    ui.add_space(6.0);
                    ui.label(RichText::new("SERVER SMITHY").family(display()).size(18.0));
                    ui.label(dim(super::about_line()));
                    ui.add_space(8.0);
                    help(ui, "Run any game server on your own PC. Written in Rust.\n\nServer recipes are based on AMPTemplates by CubeCoders and contributors (MIT licence). Fonts: Chakra Petch and Michroma (SIL Open Font Licence). Icons: Phosphor (MIT). Game names and pictures belong to their owners.");
                    ui.add_space(10.0);
                    if btn(ui, "Close").clicked() {
                        close = true;
                    }
                });
            }
            Dialog::Closing => {
                ui.vertical_centered(|ui| {
                    ui.add(Spinner::new().color(DIM).size(26.0));
                    ui.add_space(6.0);
                    ui.label(b("Saving and stopping your servers").size(17.0));
                    let up: Vec<String> = self.app.list().iter().filter(|s| s.is_running()).map(|s| s.name()).collect();
                    ui.label(dim(if up.is_empty() { "Almost done…".to_string() } else { format!("Waiting for {}", up.join(", ")) }));
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            }
        }
        close
    }
}

fn right_row<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(vec2(w, 34.0), Layout::right_to_left(Align::Center), f).inner
}

/// Enough Markdown for answers and release notes: headings, bold, bullets, code.
pub fn rich(ui: &mut Ui, t: &str) {
    let mut code = false;
    for l in t.lines() {
        if l.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            ui.add(Label::new(mono(l).background_color(Color32::from_rgb(12, 13, 14))).wrap().selectable(true));
            continue;
        }
        let head = l.trim_start().starts_with('#');
        let mut s = l.trim_start_matches('#').trim_end().to_string();
        let ind = l.len() - l.trim_start().len();
        let tr = s.trim_start().to_string();
        if tr.starts_with("- ") || tr.starts_with("* ") {
            s = format!("{}•  {}", " ".repeat(ind), &tr[2..]);
        }
        if s.trim().is_empty() {
            ui.add_space(5.0);
            continue;
        }
        let mut job = text::LayoutJob::default();
        let fmt = |f: FontId, c: Color32| TextFormat::simple(f, c);
        for (i, part) in s.split("**").enumerate() {
            for (k, bit) in part.split('`').enumerate() {
                let f = if k % 2 == 1 { fmt(FontId::monospace(13.0), SILVER1) } else if i % 2 == 1 || head { fmt(FontId::new(if head { 15.5 } else { 14.5 }, semi()), TEXT) } else { fmt(FontId::proportional(14.5), Color32::from_rgb(214, 218, 222)) };
                job.append(bit, 0.0, f);
            }
        }
        ui.add(Label::new(job).wrap().selectable(true));
    }
}
