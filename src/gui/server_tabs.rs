//! The settings-style tabs of a server page.

use super::bus::Draft;
use super::dialogs::{Dialog, Field, Kind};
use super::theme::*;
use super::{Gui, Page};
use crate::games;
use crate::json::Json;
use eframe::egui::{self, *};

const PERF: &str = "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:+AlwaysPreTouch -XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 -XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20 -XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 -XX:InitiatingHeapOccupancyPercent=15 -XX:G1MixedGCLiveThresholdPercent=90 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem -XX:MaxTenuringThreshold=1";

fn num(j: &Json, k: &str, d: f64) -> String {
    let v = j.get(k).and_then(|x| x.as_f64()).unwrap_or(d);
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{}", v) }
}
/// Draft keys for the server profile carry their type: s: text, b: switch, n: number, g: GB shown / MB stored.
/// A dot means a nested section ("b:sleep.enabled").
pub fn profile_body(d: &Draft) -> Json {
    let mut out = Json::obj();
    for (k, v) in &d.0 {
        let (t, name) = k.split_once(':').unwrap_or(("s", k));
        let val = match t {
            "b" => Json::from(v == "true"),
            "n" => Json::from(v.parse::<f64>().unwrap_or(0.0)),
            "g" => Json::from((v.parse::<f64>().unwrap_or(1.0).max(0.25) * 1024.0).round() as i64),
            _ => Json::from(v.trim()),
        };
        match name.split_once('.') {
            Some((sect, key)) => {
                if out.get(sect).is_none() {
                    out.set(sect, Json::obj());
                }
                out.get_mut(sect).unwrap().set(key, val);
            }
            None => out.set(name, val),
        }
    }
    out
}

impl Gui {
    pub fn dkey(&self, tab: &str) -> String {
        format!("{}|{}", self.sel, tab)
    }
    fn draft(&mut self, tab: &str) -> &mut Draft {
        let k = self.dkey(tab);
        self.drafts.entry(k).or_default()
    }

    /// "3 unsaved changes  [Discard] [Save]" along the bottom.
    pub fn save_bar(&mut self, root: &mut Ui, tab: &str, s: &Json) {
        let key = self.dkey(tab);
        let n = self.drafts.get(&key).map(|d| d.0.len()).unwrap_or(0);
        if n == 0 {
            return;
        }
        let up = s.str_or("status", "") == "running";
        egui::Panel::bottom("save-bar").show_separator_line(false).frame(Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::symmetric(28, 10))).show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ic::PENCIL_SIMPLE).color(WARN).size(17.0));
                ui.label(b(format!("{} unsaved change{}", n, if n == 1 { "" } else { "s" })));
                if up && tab != "rules" {
                    ui.label(small("Applies after a restart"));
                }
                right(ui, |ui| {
                    if silver(ui, "Save").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
                        self.save_tab(tab);
                    }
                    if btn(ui, "Discard").clicked() {
                        self.drafts.remove(&key);
                    }
                });
            });
        });
    }
    fn save_tab(&mut self, tab: &str) {
        let key = self.dkey(tab);
        let Some(d) = self.drafts.get(&key).cloned() else { return };
        let vals = |d: &Draft| {
            let mut v = Json::obj();
            for (k, x) in &d.0 {
                v.set(k, x.as_str());
            }
            v
        };
        match tab {
            "launch" | "glaunch" | "restarts" => {
                let mut b = profile_body(&d);
                // Ports of other games live in their own section as numbers
                if let Some(Json::Obj(p)) = b.get("ports").cloned() {
                    if p.iter().any(|(_, x)| !(1..=65535).contains(&x.as_i64().unwrap_or(0))) {
                        self.oops("Ports must be between 1 and 65535");
                        return;
                    }
                }
                if b.get("name").map(|n| n.as_str().unwrap_or("").is_empty()).unwrap_or(false) {
                    b.remove("name");
                }
                self.save_profile(b, &key);
            }
            "settings" => self.act_then(&self.path("settings"), Json::obj().with("values", vals(&d)), move |g, j| {
                g.drafts.remove(&key);
                g.toast(&j.str_or("note", "Saved"));
            }),
            "gset" | "gmods" => self.act_then(&self.path("gset"), Json::obj().with("values", vals(&d)), move |g, j| {
                g.drafts.remove(&key);
                g.toast(&j.str_or("note", "Saved"));
            }),
            "rules" => {
                let sel = self.sel.clone();
                let app = self.app.clone();
                let n = d.0.len();
                self.bus.work(
                    move || {
                        for (k, v) in &d.0 {
                            crate::web::call(&app, true, &format!("s/{}/gamerule", sel), &Json::obj().with("name", k.as_str()).with("value", v.as_str()))?;
                        }
                        // Remember them, for "re-apply on every start"
                        let s = app.get(&sel).ok_or("no such server")?;
                        let mut mine: std::collections::BTreeMap<String, String> = s.p().str_or("rules", "").split(';').filter_map(|kv| kv.split_once('=')).map(|(a, b)| crate::catalog::rule_for(&s.mc_version(), a.trim(), b.trim())).collect();
                        mine.extend(d.0.clone());
                        crate::web::call(&app, true, &format!("s/{}/profile", sel), &Json::obj().with("rules", mine.iter().map(|(a, b)| format!("{}={}", a, b)).collect::<Vec<_>>().join(";")))
                    },
                    move |g, r| {
                        g.bus.stale("s/");
                        match r {
                            Ok(_) => {
                                g.drafts.remove(&key);
                                g.toast(&format!("Applied {} game rule{}", n, if n == 1 { "" } else { "s" }));
                            }
                            Err(e) => g.oops(&e),
                        }
                    },
                );
            }
            "spawns" => {
                let mut props = Json::obj();
                let mut yaml = vec![];
                for (k, v) in &d.0 {
                    match k.split_once('\u{1}') {
                        Some((f, key)) => yaml.push((f.to_string(), key.to_string(), v.clone())),
                        None => props.set(k, v.as_str()),
                    }
                }
                let (sel, app) = (self.sel.clone(), self.app.clone());
                self.bus.work(
                    move || {
                        if matches!(&props, Json::Obj(v) if !v.is_empty()) {
                            crate::web::call(&app, true, &format!("s/{}/settings", sel), &Json::obj().with("values", props))?;
                        }
                        for (f, k, v) in yaml {
                            crate::web::call(&app, true, &format!("s/{}/spawns", sel), &Json::obj().with("file", f).with("key", k).with("value", v))?;
                        }
                        Ok(())
                    },
                    move |g, r| {
                        g.bus.stale("s/");
                        match r {
                            Ok(()) => {
                                g.drafts.remove(&key);
                                g.toast("Saved. Restart the server to apply.");
                            }
                            Err(e) => g.oops(&e),
                        }
                    },
                );
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- Minecraft: launch & RAM
    pub fn tab_launch(&mut self, ui: &mut Ui, s: &Json) {
        let Some(i) = self.info() else { return loading(ui, "Loading…") };
        let p = i.get("profile").cloned().unwrap_or_else(Json::obj);
        let det = i.get("detect").cloned().unwrap_or_else(Json::obj);
        let strs = |k: &str| -> Vec<(String, String)> { det.get(k).or(i.get(k)).and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| (x.to_string(), x.to_string())).collect()).unwrap_or_default() };
        let (jars, scripts) = (strs("jars"), strs("scripts"));
        let javas = self.bus.get("javas", 60000);
        let mut d = std::mem::take(self.draft("launch"));
        title_card(ui, "Server", |ui| {
            row(ui, "Name", |ui| d.text(ui, "s:name", &p.str_or("name", ""), 330.0));
            row(ui, "Folder", |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(mono(i.str_or("dir", "")).color(DIM)).truncate());
                    if small_btn(ui, "Open").clicked() {
                        self.act(&self.path("open-folder"), Json::obj().with("which", "server"), "");
                    }
                });
                let mp = det.get("modpack").filter(|m| matches!(m, Json::Obj(_))).map(|m| format!(" · modpack: {} {} for {}", m.str_or("loader", ""), m.str_or("loader_version", ""), m.str_or("mc_version", ""))).unwrap_or_default();
                let l = det.str_or("loader", "");
                ui.label(small(format!("Looks like: {}{}", if l.is_empty() { "nothing recognised yet".into() } else { title_case(&l) }, mp)));
            });
        });
        title_card(ui, "How it starts", |ui| {
            let lt = row(ui, "Start with", |ui| d.combo(ui, "s:launch_type", &p.str_or("launch_type", "auto"), 330.0, &pairs(&[("auto", "Auto (pick for me)"), ("jar", "Server .jar file"), ("forge_args", "Forge / NeoForge (1.17+)"), ("script", "Start script (.bat)")])));
            row(ui, if lt == "script" { "Script" } else { "Server .jar" }, |ui| {
                ui.horizontal(|ui| {
                    let mut l = if lt == "script" { scripts.clone() } else { jars.clone() };
                    l.insert(0, (String::new(), "Auto".into()));
                    d.combo(ui, "s:jar", &p.str_or("jar", ""), 300.0, &l);
                    if btn(ui, "Add a .jar…").clicked() {
                        let path = self.path("jar-path");
                        self.pick_file("Pick the server .jar", "Server jar", &["jar"], move |g, f| {
                            g.act_then(&path, Json::obj().with("path", f.to_string_lossy().into_owned()), |g, j| {
                                let inst = j.bool_or("installing", false);
                                g.toast(if inst { "Running the installer. Watch the Console." } else { "Server jar added" });
                                if inst {
                                    g.tab = "console".into();
                                }
                            });
                        });
                    }
                    if btn(ui, "Install a loader…").clicked() {
                        self.install_loader(&det, &p);
                    }
                });
            });
            row(ui, "Mod loader", |ui| {
                if btn_if(ui, s.str_or("status", "") == "stopped" || s.str_or("status", "") == "crashed", "Add missing mod loader").on_hover_text("Finds out which Forge, NeoForge or Fabric this pack needs and installs it").clicked() {
                    self.add_missing_loader(&s.str_or("id", ""));
                }
            });
            row(ui, "Minecraft version", |ui| {
                ui.horizontal(|ui| {
                    d.text(ui, "s:mc_version", &p.str_or("mc_version", ""), 110.0);
                    if btn(ui, "Detect").clicked() {
                        let k = self.dkey("launch");
                        self.act_then(&self.path("detect"), Json::obj(), move |g, j| {
                            let v = j.get("profile").map(|p| p.str_or("mc_version", "")).unwrap_or_default();
                            if let Some(d) = g.drafts.get_mut(&k) {
                                d.0.remove("s:mc_version");
                            }
                            g.toast(&if v.is_empty() { "Couldn't tell. Type it in.".to_string() } else { format!("Detected {}", v) });
                        });
                    }
                });
            });
            row(ui, "Java", |ui| {
                let mut l = vec![("auto".to_string(), "Auto (the right one for the Minecraft version)".to_string())];
                for j in javas.as_ref().and_then(|j| j.as_arr()).cloned().unwrap_or_default() {
                    l.push((j.str_or("path", ""), format!("Java {}  {}", j.i64_or("major", 0), j.str_or("path", ""))));
                }
                ui.horizontal(|ui| {
                    d.combo(ui, "s:java", &p.str_or("java", "auto"), 420.0, &l);
                    if btn(ui, "Java versions…").clicked() {
                        self.page = Page::Minecraft;
                        self.ui.mc_tab = "java".into();
                    }
                });
                if let Some(n) = i.get("java_needed").and_then(|x| x.as_i64()) {
                    ui.label(small(format!("Minecraft {} needs Java {}.", p.str_or("mc_version", ""), n)));
                }
            });
            row(ui, "Extra Java options", |ui| {
                ui.horizontal(|ui| {
                    d.text(ui, "s:jvm_args", &p.str_or("jvm_args", ""), 470.0);
                    if btn(ui, "Use performance flags").on_hover_text("Aikar's well-known tuning for smoother garbage collection").clicked() {
                        d.put("s:jvm_args", PERF.into(), &p.str_or("jvm_args", ""));
                    }
                });
            });
            row(ui, "Server options", |ui| d.text(ui, "s:server_args", &p.str_or("server_args", ""), 330.0));
        });
        title_card(ui, "Memory and port", |ui| {
            row(ui, "RAM (GB)", |ui| {
                ui.horizontal(|ui| {
                    ui.label(dim("Minimum"));
                    d.num(ui, "g:min_ram_mb", &gbs(p.i64_or("min_ram_mb", 1024)), 64.0);
                    ui.add_space(8.0);
                    ui.label(dim("Maximum"));
                    d.num(ui, "g:max_ram_mb", &gbs(p.i64_or("max_ram_mb", 4096)), 64.0);
                });
                help(ui, format!("This PC has {}. Vanilla and Paper run well on 2-4 GB, light modpacks on 4-6, big ones on 6-10. Leave 3-4 GB for Windows.", gb(crate::sys::total_ram_mb())));
            });
            row(ui, "Port", |ui| {
                d.num(ui, "n:port", &i.i64_or("port", 25565).to_string(), 90.0);
                let port: i64 = d.get("n:port", &i.i64_or("port", 0).to_string()).parse().unwrap_or(0);
                let sh: Vec<String> = self.servers().iter().filter(|x| x.str_or("id", "") != s.str_or("id", "") && x.i64_or("port", 0) == port).map(|x| x.str_or("name", "")).collect();
                if !sh.is_empty() {
                    help(ui, format!("Shared with {}. Only one of them can run at a time.", sh.join(", ")));
                }
            });
        });
        title_card(ui, "Options", |ui| {
            d.toggle(ui, "b:start_with_app", p.bool_or("start_with_app", false), "Start when Server Smithy opens");
            d.toggle(ui, "b:teleport_commands", p.bool_or("teleport_commands", true), "Player teleport commands in chat (!tpa, !back, !home, !spawn)");
            d.toggle(ui, "b:low_priority", p.bool_or("low_priority", false), "Low priority, so the PC stays smooth while you play on it");
            let sl = p.get("sleep").cloned().unwrap_or_else(Json::obj);
            ui.horizontal(|ui| {
                d.toggle(ui, "b:sleep.enabled", sl.bool_or("enabled", false), "Sleep when nobody has been online for");
                d.num(ui, "n:sleep.minutes", &num(&sl, "minutes", 15.0), 56.0);
                ui.label("minutes");
            });
            help(ui, "A sleeping server uses no memory and still shows in players' server lists. Joining wakes it up, which takes about a minute.");
        });
        *self.draft("launch") = d;
    }
    /// One click: find out which loader the pack wants and put it in.
    pub fn add_missing_loader(&mut self, id: &str) {
        self.select(id);
        self.act_then(&self.path("fix-loader"), Json::obj(), |g, j| {
            if j.bool_or("pick", false) {
                let i = g.info().map(|i| (*i).clone()).unwrap_or_else(Json::obj);
                let get = |k: &str| i.get(k).cloned().unwrap_or_else(Json::obj);
                g.toast("Couldn't tell which mod loader this needs. Pick it here.");
                g.install_loader(&get("detect"), &get("profile"));
                return;
            }
            g.tab = if j.bool_or("installing", false) { "console" } else { "launch" }.into();
            g.toast(&j.str_or("note", ""));
        });
    }
    fn install_loader(&mut self, det: &Json, p: &Json) {
        let mp = det.get("modpack").filter(|m| matches!(m, Json::Obj(_))).cloned().unwrap_or_else(Json::obj);
        let l = if mp.str_or("loader", "").is_empty() { p.str_or("loader", "vanilla") } else { mp.str_or("loader", "") };
        let mc = if mp.str_or("mc_version", "").is_empty() { p.str_or("mc_version", "") } else { mp.str_or("mc_version", "") };
        let path = self.path("install");
        self.dialogs.push(Dialog::form(
            "Install a server or mod loader",
            "Downloads from the official site into this server's folder. Progress shows in the Console.",
            vec![
                Field::new("loader", "Type", Kind::Choice(pairs(&[("vanilla", "Vanilla"), ("paper", "Paper"), ("purpur", "Purpur"), ("fabric", "Fabric"), ("forge", "Forge"), ("neoforge", "NeoForge")])), if ["paper", "purpur", "fabric", "forge", "neoforge"].contains(&l.as_str()) { &l } else { "vanilla" }, ""),
                Field::new("mc_version", "Minecraft", Kind::Text, &mc, "1.21.1"),
                Field::new("loader_version", "Loader version", Kind::Text, &mp.str_or("loader_version", ""), "blank = newest (Fabric)"),
            ],
            "Install",
            move |g, v| {
                g.act(&path, v, "");
                g.tab = "console".into();
            },
        ));
    }

    // ---------------------------------------------------------------- other games: ports & launch
    pub fn tab_glaunch(&mut self, ui: &mut Ui, s: &Json) {
        let Some(i) = self.info() else { return loading(ui, "Loading…") };
        let p = i.get("profile").cloned().unwrap_or_else(Json::obj);
        let mut d = std::mem::take(self.draft("glaunch"));
        let busy = s.str_or("status", "") == "installing";
        let up = ["running", "starting", "stopping"].contains(&s.str_or("status", "").as_str());
        title_card(ui, "Server", |ui| {
            row(ui, "Name", |ui| d.text(ui, "s:name", &p.str_or("name", ""), 330.0));
            row(ui, "Folder", |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(mono(i.str_or("dir", "")).color(DIM)).truncate());
                    if small_btn(ui, "Open").clicked() {
                        self.act(&self.path("open-folder"), Json::obj().with("which", "server"), "");
                    }
                });
            });
            row(ui, "Installed", |ui| {
                ui.horizontal(|ui| {
                    let inst = i.bool_or("installed", false);
                    let at = s.i64_or("installed_at", 0);
                    ui.label(if inst { format!("Yes{}", if at > 0 { format!(", updated {}", ago(at)) } else { String::new() }) } else { "Not yet".into() });
                    if btn_if(ui, !busy && !up, format!("{}  {}", ic::ARROWS_CLOCKWISE, if inst { "Update / repair" } else { "Install" })).on_hover_text("Downloads anything new or missing. Your saves and settings are kept.").clicked() {
                        self.act(&self.path("update"), Json::obj(), "");
                        self.tab = "console".into();
                    }
                });
                if up {
                    help(ui, "Stop the server to update it.");
                }
                if let Some(n) = i.get("byo").and_then(|x| x.as_str()) {
                    help(ui, n);
                }
            });
        });
        title_card(ui, "Ports", |ui| {
            for q in i.get("ports").and_then(|x| x.as_arr()).cloned().unwrap_or_default() {
                let pr = match q.str_or("proto", "").as_str() { "udp" => "UDP", "tcp" => "TCP", _ => "TCP + UDP" };
                row(ui, &q.str_or("name", ""), |ui| {
                    ui.horizontal(|ui| {
                        if let Some(f) = q.get("follows").and_then(|f| f.as_str()) {
                            let base = i.get("ports").and_then(|x| x.as_arr()).and_then(|a| a.iter().find(|x| x.str_or("key", "") == f)).map(|x| x.str_or("name", "")).unwrap_or_default();
                            ui.label(mono(q.i64_or("port", 0).to_string()));
                            ui.label(small(format!("{}, follows {}", pr, base)));
                        } else {
                            d.num(ui, &format!("n:ports.{}", q.str_or("key", "")), &q.i64_or("port", 0).to_string(), 90.0);
                            ui.label(small(pr));
                        }
                    });
                });
            }
            let c: Vec<String> = i.get("clash").and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect()).unwrap_or_default();
            if !c.is_empty() {
                note(ui, WARN, ic::INFO, &format!("Some ports are shared with {}. Only one of them can run at a time.", c.join(", ")));
            }
            help(ui, "Friends outside your home need these ports forwarded on your router. Remote console ports stay on this PC and must not be forwarded.");
        });
        title_card(ui, "Starting", |ui| {
            row(ui, "Extra start options", |ui| {
                d.text(ui, "s:server_args", &p.str_or("server_args", ""), 500.0);
                help(ui, "Added to the end of the start command. The full command shows in the Console on every start.");
            });
            row(ui, "Server program", |ui| {
                ui.horizontal(|ui| {
                    d.edit(ui, "s:exe_override", &p.str_or("exe_override", ""), |t| input(t, 400.0).hint_text("automatic"));
                    if btn(ui, "Browse…").clicked() {
                        let k = self.dkey("glaunch");
                        let cur = p.str_or("exe_override", "");
                        self.pick_file("Pick the server program", "Programs", &["exe", "bat", "cmd"], move |g, f| g.drafts.entry(k).or_default().put("s:exe_override", f.to_string_lossy().into_owned(), &cur));
                    }
                });
                if let Some(e) = i.get("exe").and_then(|x| x.as_str()) {
                    help(ui, format!("Now: {}", e));
                }
            });
            d.toggle(ui, "b:start_with_app", p.bool_or("start_with_app", false), "Start when Server Smithy opens");
            d.toggle(ui, "b:low_priority", p.bool_or("low_priority", false), "Low priority, so the PC stays smooth while you play on it");
        });
        *self.draft("glaunch") = d;
    }

    // ---------------------------------------------------------------- restarts
    pub fn tab_restarts(&mut self, ui: &mut Ui, s: &Json) {
        let Some(i) = self.info() else { return loading(ui, "Loading…") };
        let mc = s.bool_or("minecraft", true);
        let p = i.get("profile").cloned().unwrap_or_else(Json::obj);
        let r = p.get("restart").cloned().unwrap_or_else(Json::obj);
        let mut d = std::mem::take(self.draft("restarts"));
        title_card(ui, "If it crashes", |ui| {
            d.toggle(ui, "b:auto_restart", p.bool_or("auto_restart", true), "Start it again automatically");
            line(ui, |ui| {
                ui.label("Wait");
                d.num(ui, "n:crash_delay", &num(&p, "crash_delay", 10.0), 56.0);
                ui.label("seconds first. Give up after");
                d.num(ui, "n:crash_max", &num(&p, "crash_max", 3.0), 50.0);
                ui.label("crashes in 10 minutes.");
            });
            if mc {
                d.toggle(ui, "b:ingame_stop_restart", p.bool_or("ingame_stop_restart", false), "Also restart when someone types /stop in the game");
            }
        });
        title_card(ui, "Scheduled restarts", |ui| {
            let mode = r.str_or("mode", "off");
            let mut m = d.get("s:restart.mode", &mode);
            line(ui, |ui| {
                if segment(ui, &[("off", "Off"), ("interval", "Every few hours"), ("daily", "At set times")], &mut m) {
                    d.put("s:restart.mode", m.clone(), &mode);
                }
            });
            if m == "interval" {
                line(ui, |ui| {
                    ui.label("Every");
                    d.num(ui, "n:restart.interval_hours", &num(&r, "interval_hours", 12.0), 60.0);
                    ui.label("hours, counted from when the server started.");
                });
            }
            if m == "daily" {
                line(ui, |ui| {
                    ui.label("Every day at");
                    d.text(ui, "s:restart.daily_times", &r.str_or("daily_times", "04:00"), 200.0);
                    ui.label(small("24-hour times separated by commas, like 04:00, 16:00"));
                });
            }
            if m != "off" {
                ui.add_space(4.0);
                row(ui, "Warn players", |ui| {
                    ui.horizontal(|ui| {
                        d.text(ui, "s:restart.warnings", &r.str_or("warnings", ""), 260.0);
                        ui.label(small("seconds before"));
                    });
                });
                row(ui, "Message", |ui| {
                    d.text(ui, "s:restart.warn_msg", &r.str_or("warn_msg", ""), ui.available_width() - 20.0);
                    help(ui, "{time} is the time left and {down} the minutes it stays offline. Games without a chat command skip the warning.");
                });
                row(ui, "Stay offline", |ui| {
                    ui.horizontal(|ui| {
                        d.num(ui, "n:restart.downtime_min", &num(&r, "downtime_min", 0.0), 56.0);
                        ui.label("minutes");
                    });
                    d.toggle(ui, "b:restart.backup_while_offline", r.bool_or("backup_while_offline", false), "Make a backup while it's offline");
                });
            }
        });
        title_card(ui, "Stopping", |ui| {
            line(ui, |ui| {
                ui.label("If it hasn't stopped after");
                d.num(ui, "n:stop_timeout", &num(&p, "stop_timeout", 90.0), 56.0);
                ui.label("seconds, close it by force.");
            });
        });
        *self.draft("restarts") = d;
    }

    // ---------------------------------------------------------------- Minecraft mods
    pub fn tab_mods(&mut self, ui: &mut Ui, s: &Json) {
        if self.mod_views(ui) {
            return self.mod_browser(ui, s);
        }
        self.mod_tools(ui, s);
        let mut f = self.ui.mod_folder.clone();
        let up = s.str_or("status", "") == "running";
        ui.horizontal(|ui| {
            segment(ui, &[("mods", "Mods"), ("plugins", "Plugins"), ("datapacks", "Data packs"), ("resourcepacks", "Resource packs")], &mut f);
            self.search_box(ui, "mods", "Search", 200.0);
            right(ui, |ui| {
                if silver(ui, format!("{}  Add files", ic::PLUS)).clicked() {
                    let ext = if f == "mods" || f == "plugins" { "jar" } else { "zip" };
                    let (p, fo) = (self.path("mod-add"), f.clone());
                    self.pick_files("Pick files to add", "Files", &[ext.to_string()], move |g, l| g.add_mc_mods(&p, &fo, l));
                }
                if btn(ui, "Open folder").clicked() {
                    self.act(&self.path("open-folder"), Json::obj().with("which", f.as_str()), "");
                }
            });
        });
        self.ui.mod_folder = f.clone();
        let drop = dropped(ui);
        if !drop.is_empty() {
            let p = self.path("mod-add");
            self.add_mc_mods(&p, &f, drop);
        }
        ui.add_space(4.0);
        help(ui, "Drag files onto this window to add them. Switching one off keeps the file and the server skips it. Restart the server after changes.");
        ui.add_space(4.0);
        let Some(r) = self.bus.get(&self.path(&format!("mods?folder={}", f)), 5000) else { return loading(ui, "Loading…") };
        let q = self.ui.search.get("mods").map(|x| x.trim().to_lowercase()).unwrap_or_default();
        let all = r.get("mods").and_then(|m| m.as_arr()).cloned().unwrap_or_default();
        if all.is_empty() {
            empty(ui, ic::PUZZLE_PIECE, "Nothing here yet", "Add files with the button above, or drag them in.");
            return;
        }
        ui.label(dim(format!("{} files, {} on", all.len(), r.i64_or("enabled", 0))));
        for m in all.iter().filter(|m| q.is_empty() || m.str_or("file", "").to_lowercase().contains(&q)) {
            let file = m.str_or("file", "");
            let mut on = m.bool_or("on", false);
            self.file_row(ui, &mut on, &m.str_or("name", ""), &file, &m.str_or("size", ""), |g, what| match what {
                None => {
                    if up {
                        g.oops("Stop the server first, then remove the file.");
                        return;
                    }
                    let (p, fo, fi) = (g.path("mod-remove"), f.clone(), file.clone());
                    g.dialogs.push(Dialog::confirm("Remove this file?", &format!("{} moves to the Recycle Bin.", file), "Remove", true, move |g| g.act(&p, Json::obj().with("folder", fo).with("file", fi), "Removed")));
                }
                Some(v) => g.act(&g.path("mod-toggle"), Json::obj().with("folder", f.as_str()).with("file", file.as_str()).with("on", v), ""),
            });
        }
    }
    fn add_mc_mods(&mut self, path: &str, folder: &str, l: Vec<std::path::PathBuf>) {
        for x in l {
            self.act(path, Json::obj().with("folder", folder).with("path", x.to_string_lossy().into_owned()), "");
        }
    }
    /// One file with a switch and a remove button. `f(Some(on))` = switched, `f(None)` = remove.
    fn file_row(&mut self, ui: &mut Ui, on: &mut bool, name: &str, file: &str, size: &str, f: impl FnOnce(&mut Gui, Option<bool>)) {
        let top = ui.cursor().top();
        let mut hit = None;
        ui.horizontal(|ui| {
            ui.set_min_height(42.0);
            if switch(ui, on, name).changed() {
                hit = Some(Some(*on));
            }
            ui.add_space(6.0);
            let w = ui.available_width() - 150.0;
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(if file == name { 11.0 } else { 3.0 });
                ui.add(Label::new(if *on { b(name) } else { b(name).color(FAINT) }).truncate());
                if file != name {
                    ui.add(Label::new(small(file).size(12.5).color(FAINT)).truncate());
                }
            });
            right(ui, |ui| {
                if icon_btn(ui, ic::TRASH, "Remove").clicked() {
                    hit = Some(None);
                }
                ui.label(small(size));
            });
        });
        let y = ui.cursor().top() - 3.0;
        if y > top {
            ui.painter().hline(ui.min_rect().x_range(), y, Stroke::new(1.0, LINE));
        }
        if let Some(h) = hit {
            f(self, h);
        }
    }

    // ---------------------------------------------------------------- mods for every other game
    pub fn tab_gmods(&mut self, ui: &mut Ui, s: &Json) {
        let Some(m) = self.bus.get(&self.path("gmods"), 4000) else { return loading(ui, "Looking for mods…") };
        let up = ["running", "starting", "stopping"].contains(&s.str_or("status", "").as_str());
        if !m.bool_or("supported", false) {
            empty(ui, ic::PUZZLE_PIECE, "No server mods for this game", "This game's server doesn't load mods. Its own settings are on the Game Settings and Config Files tabs.");
            return;
        }
        if self.mod_views(ui) {
            return self.mod_browser(ui, s);
        }
        self.mod_tools(ui, s);
        let n = m.str_or("note", "");
        if !n.is_empty() {
            note(ui, LINK, ic::INFO, &n);
            ui.add_space(6.0);
        }
        // Loaders and versions
        let opts = m.get("opts").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
        if !opts.is_empty() {
            let mut d = std::mem::take(self.draft("gmods"));
            title_card(ui, "Mod support", |ui| {
                for f in &opts {
                    gfield(ui, &mut d, f);
                }
                ui.add_space(4.0);
                // A switch or a list does the whole job at once; typed text waits for Save
                let picks = d.0.keys().all(|k| opts.iter().any(|f| f.str_or("k", "") == *k && ["bool", "enum"].contains(&f.str_or("t", "").as_str())));
                if d.0.is_empty() {
                    help(ui, "Changing one of these downloads or removes what it needs right away.");
                } else if up {
                    help(ui, "Stop the server, then press Save. What this needs is downloaded with the next Update / repair.");
                } else if picks {
                    let vals = d.0.iter().fold(Json::obj(), |j, (k, v)| j.with(k, v.as_str()));
                    d.0.clear();
                    let u = self.path("update");
                    self.act_then(&self.path("gset"), Json::obj().with("values", vals), move |g, _| g.act(&u, Json::obj(), "Getting what this needs. The bar at the top shows how far it is."));
                }
            });
            *self.draft("gmods") = d;
        }
        // Workshop
        if let Some(ws) = m.get("ws").filter(|w| matches!(w, Json::Obj(_))) {
            let cf = ws.str_or("site", "") == "curseforge";
            let one = ws.str_or("kind", "") == "one";
            title_card(ui, if cf { "CurseForge mods" } else { "Steam Workshop" }, |ui| {
                ui.horizontal(|ui| {
                    let t = &mut self.ui.ws_text;
                    let r = ui.add(input(t, 460.0).id_salt("ws").hint_text(if cf { "CurseForge project ID" } else if one { "Workshop collection link or ID" } else { "Workshop links or IDs, one or many" }));
                    let go = silver_if(ui, !t.trim().is_empty(), "Add").clicked() || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !t.trim().is_empty();
                    if go {
                        let v = std::mem::take(t);
                        self.act(&self.path("ws-add"), Json::obj().with("text", v), "");
                    }
                    let app = ws.i64_or("app", 0);
                    if !cf && app > 0 && btn(ui, "Browse the Workshop").clicked() {
                        ui.ctx().open_url(OpenUrl::new_tab(format!("https://steamcommunity.com/app/{}/workshop/", app)));
                    }
                });
                ui.add_space(4.0);
                let items = m.get("items").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
                if items.is_empty() {
                    help(ui, "Nothing added yet. Paste a link above. Collections add everything in them.");
                }
                let last = items.len().saturating_sub(1);
                for (n, it) in items.iter().enumerate() {
                    let id = it.str_or("id", "");
                    let mut on = it.bool_or("on", true);
                    let edit = |g: &Gui, op: &str| g.act(&g.path("ws-edit"), Json::obj().with("id", id.as_str()).with("op", op), "");
                    let top = ui.cursor().top();
                    ui.horizontal(|ui| {
                        ui.set_min_height(42.0);
                        if switch(ui, &mut on, &it.str_or("name", "")).changed() {
                            edit(self, if on { "on" } else { "off" });
                        }
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width() - 190.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add_space(3.0);
                            ui.add(Label::new(b(it.str_or("name", "")).color(if on { TEXT } else { FAINT })).truncate());
                            ui.label(mono(&id).size(11.5).color(FAINT));
                        });
                        right(ui, |ui| {
                            if icon_btn(ui, ic::TRASH, "Remove").clicked() {
                                edit(self, "remove");
                            }
                            if ui.add_enabled_ui(n < last, |ui| icon_btn(ui, ic::ARROW_DOWN, "Load later")).inner.clicked() {
                                edit(self, "down");
                            }
                            if ui.add_enabled_ui(n > 0, |ui| icon_btn(ui, ic::ARROW_UP, "Load earlier")).inner.clicked() {
                                edit(self, "up");
                            }
                        });
                    });
                    ui.painter().hline(ui.min_rect().x_range(), ui.cursor().top().max(top) - 3.0, Stroke::new(1.0, LINE));
                }
            });
        }
        // Files
        let known: Vec<Json> = self.bus.get(&self.path("hub-info"), 6000).map(|j| games::arr(&j, "mods").to_vec()).unwrap_or_default();
        let drop = dropped(ui);
        let dirs = m.get("dirs").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
        let mut rects = vec![];
        for (n, dir) in dirs.iter().enumerate() {
            let exts: Vec<String> = dir.str_or("exts", "").split_whitespace().map(|x| x.trim_start_matches('.').to_string()).collect();
            let r = ui.scope(|ui| {
                title_card(ui, &dir.str_or("label", ""), |ui| {
                    ui.horizontal(|ui| {
                        let mut e = exts.clone();
                        for z in ["zip", "7z", "rar"] {
                            if !e.iter().any(|x| x == z) && z == "zip" {
                                e.push(z.into());
                            }
                        }
                        if silver(ui, format!("{}  Add files", ic::PLUS)).clicked() {
                            let p = self.path("gmod-add");
                            self.pick_files("Pick mod files", "Mods", &e, move |g, l| g.add_gmods(&p, n, l));
                        }
                        if btn(ui, "Add a folder…").clicked() {
                            let p = self.path("gmod-add");
                            self.pick_folder("Pick the mod's folder", move |g, l| g.add_gmods(&p, n, vec![l]));
                        }
                        if btn(ui, "Open folder").clicked() {
                            self.act(&self.path("open-folder"), Json::obj().with("which", format!("gmod:{}", n)), "");
                        }
                        ui.label(small(if exts.is_empty() { "Any files, folders or .zip".to_string() } else { format!("{} or .zip", exts.iter().map(|x| format!(".{}", x)).collect::<Vec<_>>().join(", ")) }));
                    });
                    ui.add_space(4.0);
                    let files = dir.get("files").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
                    if files.is_empty() {
                        help(ui, "Nothing here yet. Drag files onto this box or use Add files.");
                    }
                    for f in files {
                        let name = f.str_or("name", "");
                        let mut on = f.bool_or("on", true);
                        let title = known.iter().find(|k| k.i64_or("dir", 0) == n as i64 && games::arr(k, "files").iter().any(|x| x.as_str() == Some(name.as_str()))).map(|k| format!("{} {}", k.str_or("title", ""), k.str_or("version", ""))).unwrap_or_else(|| name.clone());
                        self.file_row(ui, &mut on, &title, &name, &f.str_or("size_text", ""), |g, w| match w {
                            None => {
                                let (p, nm) = (g.path("gmod-remove"), name.clone());
                                g.dialogs.push(Dialog::confirm("Remove this mod?", &format!("{} moves to the Recycle Bin.", name), "Remove", true, move |g| g.act(&p, Json::obj().with("dir", n as i64).with("name", nm), "Removed")));
                            }
                            Some(v) => g.act(&g.path("gmod-toggle"), Json::obj().with("dir", n as i64).with("name", name.as_str()).with("on", v), ""),
                        });
                    }
                });
            });
            rects.push(r.response.rect);
        }
        if !dirs.is_empty() {
            // Files land in the box under the pointer, or in the first one
            let at = ui.input(|i| i.pointer.latest_pos()).and_then(|p| rects.iter().position(|r| r.contains(p))).unwrap_or(0);
            if ui.input(|i| !i.raw.hovered_files.is_empty()) {
                ui.painter().rect_stroke(rects[at], 6.0, Stroke::new(2.0, GOOD), StrokeKind::Inside);
            }
            if !drop.is_empty() {
                let p = self.path("gmod-add");
                self.add_gmods(&p, at, drop);
            }
        }
        if up {
            help(ui, "The server is running: restart it after changing mods. Files it has open can only be switched off while it's stopped.");
        }
    }
    fn add_gmods(&mut self, path: &str, dir: usize, l: Vec<std::path::PathBuf>) {
        for x in l {
            self.act(path, Json::obj().with("dir", dir as i64).with("path", x.to_string_lossy().into_owned()), "Added");
        }
    }

    // ---------------------------------------------------------------- game settings
    pub fn tab_gset(&mut self, ui: &mut Ui, _s: &Json) {
        let Some(l) = self.bus.get(&self.path("gset"), 8000) else { return loading(ui, "Loading settings…") };
        let all = l.as_arr().cloned().unwrap_or_default();
        if all.is_empty() {
            empty(ui, ic::SLIDERS_HORIZONTAL, "No built-in settings", "This server is set up through its own files. Look on the Config Files tab after the first start.");
            return;
        }
        let main = all.iter().filter(|f| f.get("m").is_some()).count() >= 3;
        let mut q = String::new();
        ui.horizontal(|ui| {
            q = self.search_box(ui, "gset", "Search every setting", 320.0);
            if main && q.is_empty() {
                let mut v = if self.ui.set_all { "all" } else { "main" }.to_string();
                segment(ui, &[("main", "Main"), ("all", "Advanced")], &mut v);
                self.ui.set_all = v == "all";
            }
        });
        if main && q.is_empty() && !self.ui.set_all {
            ui.add_space(4.0);
            let mut l: Vec<Json> = all.iter().filter(|f| f.get("m").is_some()).map(|f| { let p = f.str_or("pl", ""); if p.is_empty() { f.clone() } else { f.clone().with("l", p) } }).collect();
            l.sort_by_key(|f| f.i64_or("m", 0));
            let mut d = std::mem::take(self.draft("gset"));
            for f in &l {
                gfield(ui, &mut d, f);
            }
            *self.draft("gset") = d;
            ui.add_space(8.0);
            help(ui, format!("{} more settings are under Advanced.", all.len() - l.len()));
            return;
        }
        let group = |f: &Json| { let c = f.str_or("c", ""); if c.is_empty() { "General".to_string() } else { c } };
        let mut groups: Vec<String> = vec![];
        for f in &all {
            let g = group(f);
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        if let Some(i) = groups.iter().position(|g| g == "Basic").or_else(|| groups.iter().position(|g| g == "General")) {
            let g = groups.remove(i);
            groups.insert(0, g);
        }
        if !groups.contains(&self.ui.set_group) {
            self.ui.set_group = groups[0].clone();
        }
        ui.add_space(4.0);
        if q.is_empty() && groups.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for g in &groups {
                    let on = *g == self.ui.set_group;
                    if ui.add(Button::new(RichText::new(g).size(13.0).color(if on { INK } else { Color32::from_rgb(200, 204, 210) })).fill(if on { Color32::from_rgb(214, 218, 222) } else { CARD }).corner_radius(14).min_size(vec2(0.0, 27.0))).clicked() {
                        self.ui.set_group = g.clone();
                    }
                }
            });
            ui.add_space(6.0);
        }
        let mut d = std::mem::take(self.draft("gset"));
        let mut n = 0;
        let mut last = String::new();
        for f in &all {
            let g = group(f);
            if q.is_empty() {
                if g != self.ui.set_group {
                    continue;
                }
            } else {
                if !format!("{} {} {} {}", f.str_or("l", ""), f.str_or("k", ""), f.str_or("h", ""), g).to_lowercase().contains(&q) {
                    continue;
                }
                if g != last {
                    ui.add_space(10.0);
                    caps(ui, &g);
                    last = g;
                }
            }
            n += 1;
            if n > 250 {
                help(ui, "Showing the first 250 matches. Search to narrow it down.");
                break;
            }
            gfield(ui, &mut d, f);
        }
        if n == 0 {
            empty(ui, ic::MAGNIFYING_GLASS, "No setting matches", "Some options only live in the game's own files. Try the Config Files tab.");
        }
        *self.draft("gset") = d;
    }

    // ---------------------------------------------------------------- Minecraft settings, rules, spawns
    pub fn tab_settings(&mut self, ui: &mut Ui, _s: &Json) {
        let Some(st) = self.bus.get(&self.path("settings"), 6000) else { return loading(ui, "Loading…") };
        let q = self.search_box(ui, "settings", "Search settings", 320.0);
        help(ui, if st.bool_or("exists", false) { "Everything in server.properties. The server reads it when it starts." } else { "server.properties appears after the first start. You can already choose settings here." });
        let all = st.get("settings").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
        let mut d = std::mem::take(self.draft("settings"));
        let mut groups: Vec<String> = vec![];
        for f in &all {
            let g = f.str_or("group", "Other");
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        for g in groups {
            let l: Vec<&Json> = all.iter().filter(|f| f.str_or("group", "Other") == g && (q.is_empty() || format!("{} {}", f.str_or("key", ""), f.str_or("desc", "")).to_lowercase().contains(&q))).collect();
            if l.is_empty() {
                continue;
            }
            ui.add_space(12.0);
            caps(ui, &g);
            for f in l {
                let (k, t, desc) = (f.str_or("key", ""), f.str_or("type", ""), f.str_or("desc", ""));
                let cur = f.get("value").and_then(|x| x.as_str()).map(|x| x.to_string()).unwrap_or_else(|| f.str_or("default", ""));
                let (head, more) = desc.split_once(" (").map(|(a, b)| (a.to_string(), b.trim_end_matches(')').to_string())).unwrap_or((desc.clone(), String::new()));
                setting(ui, if head.is_empty() { &k } else { &head }, &more, if head.is_empty() { "" } else { &k }, |ui| {
                    if t == "bool" {
                        d.switch(ui, &k, cur == "true", &k);
                    } else if let Some(o) = t.strip_prefix("choice:") {
                        let o: Vec<(String, String)> = o.split(',').map(|x| (x.to_string(), title_case(x))).collect();
                        d.combo(ui, &k, &cur, 240.0, &o);
                    } else if t == "int" {
                        d.num(ui, &k, &cur, 110.0);
                    } else {
                        d.edit(ui, &k, &cur, |x| input(x, 250.0).hint_text("default"));
                    }
                });
            }
        }
        ui.add_space(12.0);
        if btn(ui, format!("{}  Add another setting", ic::PLUS)).clicked() {
            let key = self.dkey("settings");
            self.dialogs.push(Dialog::form("Add a setting", "For options from mods or newer Minecraft versions.", vec![Field::new("k", "Name", Kind::Text, "", "setting-name"), Field::new("v", "Value", Kind::Text, "", "")], "Add", move |g, v| {
                if !v.str_or("k", "").is_empty() {
                    g.drafts.entry(key).or_default().0.insert(v.str_or("k", ""), v.str_or("v", ""));
                }
            }));
        }
        *self.draft("settings") = d;
    }
    pub fn tab_rules(&mut self, ui: &mut Ui, _s: &Json) {
        let Some(r) = self.bus.get(&self.path("gamerules"), 20000) else { return loading(ui, "Reading the game rules…") };
        let p = self.info().and_then(|i| i.get("profile").cloned()).unwrap_or_else(Json::obj);
        let mut q = String::new();
        ui.horizontal(|ui| {
            q = self.search_box(ui, "rules", "Search game rules", 280.0);
            let mut on = p.bool_or("rules_on_start", false);
            if toggle(ui, &mut on, "Apply my rules again on every start") {
                self.act(&self.path("profile"), Json::obj().with("rules_on_start", on), "Saved");
            }
        });
        help(ui, if r.bool_or("live", false) { "Changes apply to the running game." } else if r.bool_or("has_world", false) { "Changes are saved into the world file." } else { "Start the server once to create the world, then set its rules here." });
        ui.add_space(6.0);
        let mut d = std::mem::take(self.draft("rules"));
        let vals = r.get("values").cloned().unwrap_or_else(Json::obj);
        for x in r.get("rules").and_then(|x| x.as_arr()).cloned().unwrap_or_default() {
            let (n, desc) = (x.str_or("name", ""), x.str_or("desc", ""));
            if !q.is_empty() && !format!("{} {}", n, desc).to_lowercase().contains(&q) {
                continue;
            }
            let cur = vals.str_or(&n, &x.str_or("default", ""));
            setting(ui, &desc, "", &n, |ui| {
                if x.str_or("type", "") == "bool" { d.switch(ui, &n, cur == "true", &desc); } else { d.num(ui, &n, &cur, 110.0); }
            });
        }
        *self.draft("rules") = d;
    }
    pub fn tab_spawns(&mut self, ui: &mut Ui, _s: &Json) {
        let Some(r) = self.bus.get(&self.path("spawns"), 8000) else { return loading(ui, "Loading…") };
        let mut d = std::mem::take(self.draft("spawns"));
        title_card(ui, "Spawning", |ui| {
            let props = r.get("props").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
            for p in &props {
                let k = p.str_or("key", "");
                let n = match k.as_str() { "spawn-monsters" => "Monsters spawn", "spawn-animals" => "Animals spawn", "spawn-npcs" => "Villagers spawn", o => o };
                setting(ui, n, "", &k, |ui| d.switch(ui, &k, p.str_or("value", "") == "true", n));
            }
            if props.is_empty() {
                help(ui, "This Minecraft version has no spawn switches in server.properties. Mob spawning is on the Game Rules tab.");
            }
            ui.add_space(6.0);
            if btn(ui, "Open Game Rules").clicked() {
                self.tab = "rules".into();
            }
        });
        title_card(ui, "Spawn rates and item despawn (Paper, Spigot, Purpur)", |ui| {
            let y = r.get("yaml").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
            for p in &y {
                let k = format!("{}\u{1}{}", p.str_or("file", ""), p.str_or("key", ""));
                setting(ui, &p.str_or("desc", ""), "", &format!("{} > {}", p.str_or("file", ""), p.str_or("key", "")), |ui| d.num(ui, &k, &p.get("value").map(|v| v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string())).unwrap_or_default(), 110.0));
            }
            if y.is_empty() {
                help(ui, "These exist on Paper, Spigot and Purpur after the first start.");
            }
        });
        title_card(ui, "Modded mobs and items", |ui| {
            help(ui, "Mods keep their own spawn weights and chances in their config files. Mod Settings can search them all at once.");
            ui.add_space(4.0);
            if btn(ui, "Find spawn settings").clicked() {
                self.ui.search.insert("configs".into(), "spawn".into());
                self.tab = "configs".into();
            }
        });
        *self.draft("spawns") = d;
    }

    // ---------------------------------------------------------------- config files
    pub fn tab_configs(&mut self, ui: &mut Ui, s: &Json) {
        let mc = s.bool_or("minecraft", true);
        if self.ui.cfg_owner != self.sel {
            self.ui.cfg_owner = self.sel.clone();
            self.ui.cfg_file.clear();
            self.ui.cfg_text.clear();
            self.ui.cfg_orig.clear();
        }
        let dirty = self.ui.cfg_text != self.ui.cfg_orig;
        egui::Panel::left("cfg-list").exact_size(310.0).resizable(false).show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 0 })).show(ui, |ui| {
            let w = ui.available_width();
            let q = self.search_box(ui, "configs", if mc { "Search every mod's settings" } else { "Search file names and contents" }, w);
            if mc {
                let mut h = self.ui.cfg_hide;
                toggle(ui, &mut h, "Hide client-only files");
                self.ui.cfg_hide = h;
            }
            let enc: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{:02X}", b) }).collect();
            let l = self.bus.get(&self.path(&format!("configs?q={}&hide_client={}", enc, self.ui.cfg_hide as u8)), 15000);
            ui.add_space(4.0);
            Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE)).corner_radius(6).inner_margin(Margin::same(6)).show(ui, |ui| {
                ScrollArea::vertical().id_salt("cfgs").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let Some(l) = l else { return loading(ui, "Looking through the files…") };
                    let l = l.as_arr().cloned().unwrap_or_default();
                    if l.is_empty() {
                        help(ui, if q.is_empty() { "No config files yet. Most are written the first time the server starts." } else { "No matches." });
                    }
                    for f in l {
                        let p = f.str_or("path", "");
                        let short = p.strip_prefix("config/").unwrap_or(&p);
                        let (dir, name) = short.rsplit_once('/').unwrap_or(("", short));
                        let on = p == self.ui.cfg_file;
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, if dir.is_empty() { 28.0 } else { 40.0 }), Sense::click());
                        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &p));
                        if on || resp.hovered() {
                            ui.painter().rect_filled(r, 4.0, if on { Color32::from_rgb(38, 41, 46) } else { SEL });
                        }
                        let pt = ui.painter().with_clip_rect(r.shrink2(vec2(6.0, 0.0)).intersect(ui.clip_rect()));
                        pt.text(r.min + vec2(8.0, 5.0), Align2::LEFT_TOP, name, FontId::proportional(13.5), if on { Color32::WHITE } else { TEXT });
                        if !dir.is_empty() {
                            pt.text(r.min + vec2(8.0, 22.0), Align2::LEFT_TOP, dir, FontId::proportional(11.5), FAINT);
                        }
                        let h = f.i64_or("hits", 0);
                        if h > 0 {
                            pt.text(r.right_top() + vec2(-10.0, 6.0), Align2::RIGHT_TOP, h.to_string(), FontId::proportional(12.0), WARN);
                        }
                        if resp.on_hover_text(&p).clicked() && !on {
                            if dirty {
                                let f2 = p.clone();
                                self.dialogs.push(Dialog::confirm("Discard your changes?", &format!("You changed {} without saving.", self.ui.cfg_file), "Discard", true, move |g| g.open_cfg(&f2)));
                            } else {
                                self.open_cfg(&p);
                            }
                        }
                    }
                });
            });
        });
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            if self.ui.cfg_file.is_empty() {
                empty(ui, ic::FILE_TEXT, "Pick a file", "Changes are saved straight into the file. The first time, the original is kept next to it as a .smithy.bak copy.");
                return;
            }
            let rows = if self.ui.cfg_raw { vec![] } else { parse_cfg(&self.ui.cfg_text, &self.ui.cfg_file) };
            let can = !parse_cfg(&self.ui.cfg_orig, &self.ui.cfg_file).is_empty();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 330.0).max(100.0));
                    ui.add(Label::new(b(self.ui.cfg_file.rsplit('/').next().unwrap_or(""))).truncate());
                    ui.add(Label::new(small(&self.ui.cfg_file).size(12.0)).truncate());
                });
                right(ui, |ui| {
                    if silver_if(ui, dirty, "Save").clicked() || dirty && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
                        let t = self.ui.cfg_text.clone();
                        self.act_then(&self.path("config-file"), Json::obj().with("path", self.ui.cfg_file.as_str()).with("text", t.as_str()), move |g, _| {
                            g.ui.cfg_orig = t;
                            g.toast("Saved. Restart the server to apply.");
                        });
                    }
                    if btn_if(ui, dirty, "Discard").clicked() {
                        self.ui.cfg_text = self.ui.cfg_orig.clone();
                    }
                    if can {
                        let mut m = if self.ui.cfg_raw { "text" } else { "form" }.to_string();
                        if segment(ui, &[("form", "Form"), ("text", "Text")], &mut m) {
                            self.ui.cfg_raw = m == "text";
                        }
                    }
                });
            });
            ui.add_space(6.0);
            let q = self.ui.search.get("configs").map(|x| x.trim().to_lowercase()).unwrap_or_default();
            if rows.is_empty() {
                Frame::new().fill(Color32::from_rgb(10, 11, 12)).stroke(Stroke::new(1.0, LINE)).corner_radius(5).show(ui, |ui| {
                    ScrollArea::both().id_salt(("cfg-text", &self.ui.cfg_file)).auto_shrink([false, false]).show(ui, |ui| {
                        ui.add(TextEdit::multiline(&mut self.ui.cfg_text).id_salt(("cfg-ed", &self.ui.cfg_file)).code_editor().frame(Frame::NONE).desired_width(f32::INFINITY).margin(Margin::same(12)).desired_rows(30));
                    });
                });
                return;
            }
            let mut change = None;
            ScrollArea::vertical().id_salt(("cfg-form", &self.ui.cfg_file)).auto_shrink([false, false]).show(ui, |ui| {
                let mut sec = String::from("\u{1}");
                for (n, r) in rows.iter().enumerate().take(1200) {
                    if r.sec != sec {
                        sec = r.sec.clone();
                        ui.add_space(10.0);
                        caps(ui, if sec.is_empty() { "General" } else { &sec });
                    }
                    let hit = !q.is_empty() && (r.key.to_lowercase().contains(&q) || r.desc.to_lowercase().contains(&q));
                    ui.push_id(n, |ui| {
                        let x = ui.scope(|ui| {
                            setting(ui, &r.key, &r.desc, "", |ui| {
                                let v = r.shown();
                                match r.kind {
                                    'b' => {
                                        let mut on = v.eq_ignore_ascii_case("true");
                                        if switch(ui, &mut on, &r.key).changed() {
                                            let up = v.starts_with('T') || v.starts_with('F');
                                            change = Some((n, match (on, up) { (true, true) => "True", (false, true) => "False", (true, _) => "true", _ => "false" }.to_string()));
                                        }
                                    }
                                    k => {
                                        let mut t = v.clone();
                                        if ui.add(input(&mut t, if k == 'n' { 120.0 } else { 260.0 }).id_salt("v")).changed() && t != v {
                                            change = Some((n, t));
                                        }
                                    }
                                }
                            })
                        });
                        if hit {
                            ui.painter().rect_filled(x.response.rect.expand(2.0), 4.0, WARN.gamma_multiply(0.07));
                        }
                    });
                }
            });
            if let Some((n, v)) = change {
                set_cfg(&mut self.ui.cfg_text, &rows[n], &v);
            }
        });
    }
    fn open_cfg(&mut self, p: &str) {
        let (sel, f) = (self.sel.clone(), p.to_string());
        let enc: String = p.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{:02X}", b) }).collect();
        self.bus.fetch(&self.path(&format!("config-file?path={}", enc)), move |g, r| {
            if g.sel != sel {
                return;
            }
            match r {
                Ok(j) => {
                    g.ui.cfg_file = f;
                    g.ui.cfg_orig = j.str_or("text", "");
                    g.ui.cfg_text = g.ui.cfg_orig.clone();
                    g.ui.cfg_raw = false;
                }
                Err(e) => g.oops(&e),
            }
        });
    }
}

fn gbs(mb: i64) -> String {
    let v = mb as f64 / 1024.0;
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{:.2}", v).trim_end_matches('0').to_string() }
}
fn dropped(ui: &Ui) -> Vec<std::path::PathBuf> {
    ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect())
}

/// One setting of a game recipe, with the right control for its type.
fn gfield(ui: &mut Ui, d: &mut Draft, f: &Json) {
    let (k, l, t) = (f.str_or("k", ""), f.str_or("l", ""), f.str_or("t", ""));
    let cur = f.str_or("v", "");
    let h = plain(&f.str_or("h", ""));
    let e: Vec<(String, String)> = games::arr(f, "e").iter().filter_map(|x| Some((x.as_arr()?.first()?.as_str()?.to_string(), x.as_arr()?.get(1)?.as_str()?.to_string()))).collect();
    let ph = f.str_or("ph", "");
    if t == "area" || t == "list" {
        ui.add_space(8.0);
        ui.label(b(&l));
        if !h.is_empty() {
            help(ui, h);
        }
        d.edit(ui, &k, &cur, |x| area(x, 4).hint_text(if t == "list" { "one per line".to_string() } else { ph }));
        ui.add_space(6.0);
        return;
    }
    let l2 = links(&f.str_or("h", ""));
    let need = f.i64_or("req", 0) != 0 && d.get(&k, &cur).trim().is_empty();
    setting(ui, &if need { format!("{} (needed)", l) } else { l.clone() }, &h, "", |ui| match t.as_str() {
        "bool" => {
            // "False"/"True" choices store whatever words the game wants
            let yes = e.iter().find(|x| x.0.eq_ignore_ascii_case("true")).map(|x| x.1.clone()).unwrap_or_else(|| "true".into());
            let no = e.iter().find(|x| x.0.eq_ignore_ascii_case("false")).map(|x| x.1.clone()).unwrap_or_else(|| "false".into());
            let now = d.get(&k, &cur);
            let mut on = now.eq_ignore_ascii_case("true") || (!yes.is_empty() && now.eq_ignore_ascii_case(&yes)) || now == "1" && !no.eq("1");
            if switch(ui, &mut on, &l).changed() {
                let same = cur.eq_ignore_ascii_case("true") || cur.eq_ignore_ascii_case("false") || cur.is_empty();
                let v = if same { if on { "true" } else { "false" }.to_string() } else if on { yes } else { no };
                d.put(&k, v, &cur);
            }
        }
        "enum" if !e.is_empty() => {
            d.combo(ui, &k, &cur, 280.0, &e);
        }
        "num" => {
            let u = f.str_or("u", "");
            if !u.is_empty() {
                ui.label(small(u));
            }
            let r = d.num(ui, &k, &cur, 110.0);
            let (a, z) = (f.str_or("min", ""), f.str_or("max", ""));
            if !a.is_empty() || !z.is_empty() {
                r.on_hover_text(if z.is_empty() { format!("{} or more", a) } else { format!("{} to {}", a, z) });
            }
        }
        "pass" => {
            let id = Id::unique(("eye", &k));
            let mut show = ui.data(|x| x.get_temp::<bool>(id).unwrap_or(false));
            if icon_btn(ui, if show { ic::EYE_SLASH } else { ic::EYE }, if show { "Hide" } else { "Show" }).clicked() {
                show = !show;
                ui.data_mut(|x| x.insert_temp(id, show));
            }
            d.edit(ui, &k, &cur, |x| input(x, 210.0).password(!show).hint_text(ph));
        }
        _ => {
            d.edit(ui, &k, &cur, |x| input(x, 270.0).hint_text(ph));
        }
    });
    if !l2.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (u, n) in l2 {
                link(ui, &n, &u);
            }
        });
    }
}
/// The web addresses in a help text, with what to call them.
fn links(t: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let mut at = 0;
    while let Some(i) = t[at..].find("http") {
        let i = at + i;
        let u: String = t[i..].chars().take_while(|c| !c.is_whitespace() && !"()<>\"'[]".contains(*c)).collect();
        at = i + u.len().max(4);
        let u = u.trim_end_matches(['.', ',', ';']).to_string();
        if (u.starts_with("https://") || u.starts_with("http://")) && !out.iter().any(|x| x.0 == u) {
            let name = u.split("//").nth(1).unwrap_or("").split('/').next().unwrap_or("").trim_start_matches("www.").to_string();
            out.push((u, name));
        }
    }
    out
}
/// Help text with its links under it.
pub fn help_links(ui: &mut Ui, t: &str) {
    help(ui, plain(t));
    let l = links(t);
    if !l.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (u, n) in l {
                link(ui, &n, &u);
            }
        });
    }
}

/// Help texts carry a little Markdown and HTML; show plain words.
fn plain(t: &str) -> String {
    let mut o = String::new();
    let mut rest = t;
    while let Some(i) = rest.find("](") {
        let Some(a) = rest[..i].rfind('[') else { break };
        let Some(z) = rest[i..].find(')') else { break };
        o.push_str(&rest[..a]);
        o.push_str(&rest[a + 1..i]);
        rest = &rest[i + z + 1..];
    }
    o.push_str(rest);
    let mut out = String::new();
    let mut tag = false;
    let cs: Vec<char> = o.chars().collect();
    for (i, c) in cs.iter().enumerate() {
        match c {
            '<' if cs.get(i + 1).map(|n| n.is_ascii_alphabetic() || *n == '/').unwrap_or(false) => tag = true,
            '>' if tag => {
                tag = false;
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ if !tag => out.push(*c),
            _ => {}
        }
    }
    out.replace("**", "").replace("NOTE: ", "").replace("  ", " ").trim().to_string()
}

// ---------------------------------------------------------------- config file -> form
pub struct CfgRow {
    line: usize,
    /// Where the value sits in its line (bytes).
    at: (usize, usize),
    raw: String,
    pub sec: String,
    pub key: String,
    pub desc: String,
    /// b = on/off, n = number, s = quoted text, t = plain text
    pub kind: char,
}
impl CfgRow {
    fn shown(&self) -> String {
        if self.kind == 's' { self.raw[1..self.raw.len() - 1].to_string() } else { self.raw.clone() }
    }
}
/// Settings of simple key/value files. Empty when the file isn't that simple.
pub fn parse_cfg(t: &str, path: &str) -> Vec<CfgRow> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    if !["toml", "cfg", "properties", "ini", "conf", "yml", "yaml", "json"].contains(&ext.as_str()) || t.len() > 600_000 {
        return vec![];
    }
    let yaml = ext.starts_with('y');
    let json = ext == "json";
    let mut rows = vec![];
    let mut sec: Vec<(usize, String)> = vec![];
    let mut com: Vec<String> = vec![];
    for (i, l) in t.split('\n').enumerate() {
        let tr = l.trim();
        let ind = l.len() - l.trim_start().len();
        if tr.is_empty() {
            com.clear();
            continue;
        }
        if tr.starts_with('#') || tr.starts_with("//") || (tr.starts_with(';') && ext != "json") || tr.starts_with('!') {
            com.push(tr.trim_start_matches(['#', '/', ';', '!']).trim().to_string());
            continue;
        }
        if !yaml && !json && tr.starts_with('[') && tr.ends_with(']') {
            sec = vec![(0, tr.trim_matches(['[', ']']).trim().to_string())];
            com.clear();
            continue;
        }
        if (json || yaml) && !sec.is_empty() {
            while sec.last().map(|s| ind <= s.0).unwrap_or(false) {
                sec.pop();
            }
        }
        if tr.ends_with('{') || tr.ends_with('[') || (yaml && tr.ends_with(':')) {
            let n = tr.trim_end_matches(['{', '[', ':', ' ', '=']).trim().trim_matches('"').to_string();
            if !n.is_empty() {
                sec.push((ind, n));
            }
            com.clear();
            continue;
        }
        if tr == "}" || tr == "]" || tr == "}," || tr == "]," || tr == ">" {
            if !json && !yaml {
                sec.pop();
            }
            com.clear();
            continue;
        }
        let sp = if json || yaml { ':' } else { '=' };
        // JSON keys may contain ':' inside quotes
        let from = if json { l.find("\":").map(|x| x + 1) } else { l.find(sp) };
        let Some(e) = from else {
            com.clear();
            continue;
        };
        let key = l[..e].trim().trim_matches('"').to_string();
        if key.is_empty() || key.starts_with('-') || key.len() > 120 {
            com.clear();
            continue;
        }
        let mut a = e + 1;
        while l[a..].starts_with([' ', '\t']) {
            a += 1;
        }
        let mut z = l.trim_end().len().max(a);
        if json && l[a..z].ends_with(',') {
            z -= 1;
        }
        let v = &l[a..z];
        // A comment after the value
        if !json {
            let mut quote = None;
            for (p, c) in v.char_indices() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (None, '"') | (None, '\'') => quote = Some(c),
                    (None, '#') if p > 0 && v[..p].ends_with([' ', '\t']) => {
                        z = a + v[..p].trim_end().len();
                        break;
                    }
                    _ => {}
                }
            }
        }
        let v = l[a..z].to_string();
        let kind = if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false") {
            'b'
        } else if v.parse::<f64>().is_ok() {
            'n'
        } else if v.len() >= 2 && (v.starts_with('"') && v.ends_with('"') || v.starts_with('\'') && v.ends_with('\'')) {
            's'
        } else {
            't'
        };
        // Forge 1.12 files write the type in front: B:name=true
        let k2 = key.split_once(':').filter(|(p, _)| ext == "cfg" && p.len() == 1).map(|x| x.1.trim_matches('"').to_string()).unwrap_or(key);
        rows.push(CfgRow { line: i, at: (a, z), raw: v, sec: sec.iter().map(|s| s.1.clone()).collect::<Vec<_>>().join(" › "), key: k2, desc: com.join(" ").chars().take(400).collect(), kind });
        com.clear();
    }
    rows
}
pub fn set_cfg(t: &mut String, r: &CfgRow, v: &str) {
    let mut lines: Vec<String> = t.split('\n').map(|x| x.to_string()).collect();
    if let Some(l) = lines.get_mut(r.line) {
        if r.at.1 <= l.len() {
            let v = v.replace(['\n', '\r'], " ");
            let v = if r.kind == 's' { let q = &r.raw[..1]; format!("{q}{}{q}", v) } else { v };
            l.replace_range(r.at.0..r.at.1, &v);
        }
    }
    *t = lines.join("\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_forms_keep_the_file() {
        let t = "# Speed of it\n[main]\nspeed = 1.5 # fast\nname = \"Bob # x\"\r\non=true\n\n[other]\nlist = [1, 2]\n".to_string();
        let r = parse_cfg(&t, "a.toml");
        assert_eq!(r.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), ["speed", "name", "on", "list"]);
        assert_eq!((r[1].kind, r[1].shown().as_str(), r[0].kind), ('s', "Bob # x", 'n'));
        let mut u = t.clone();
        set_cfg(&mut u, &r[0], "2");
        let again = parse_cfg(&u, "a.toml");
        set_cfg(&mut u, &again[1], "Al");
        assert_eq!(u, t.replace("1.5", "2").replace("Bob # x", "Al"));
        let j = "{\n  \"a\": {\n    \"b:c\": 5,\n    \"d\": \"x\"\n  },\n  \"e\": false\n}";
        let r = parse_cfg(j, "x.json");
        assert_eq!(r.iter().map(|x| (x.sec.as_str(), x.key.as_str(), x.shown())).collect::<Vec<_>>(), [("a", "b:c", "5".to_string()), ("a", "d", "x".into()), ("", "e", "false".into())]);
        let mut u = j.to_string();
        set_cfg(&mut u, &r[0], "7");
        assert!(crate::json::Json::parse(&u).is_ok() && u.contains("\"b:c\": 7,"));
    }
    #[test]
    fn profile_types() {
        let mut d = Draft::default();
        d.put("g:max_ram_mb", "6.5".into(), "4");
        d.put("b:sleep.enabled", "true".into(), "false");
        d.put("n:ports.GamePort", "2456".into(), "1");
        let j = profile_body(&d);
        assert_eq!(j.i64_or("max_ram_mb", 0), 6656);
        assert!(j.get("sleep").unwrap().bool_or("enabled", false));
        assert_eq!(j.get("ports").unwrap().i64_or("GamePort", 0), 2456);
    }
}
