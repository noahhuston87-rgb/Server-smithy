//! Home, backups, diagnostics, Minecraft tools, web remote, settings, and the Join drawer.

use super::dialogs::{self, Dialog, Field, Kind};
use super::theme::*;
use super::{Gui, Page};
use crate::json::Json;
use eframe::egui::{self, *};

fn when(t: i64) -> String {
    crate::util::pretty_time(t)
}

impl Gui {
    pub fn other_page(&mut self, root: &mut Ui, p: Page) {
        CentralPanel::default().frame(Frame::new().fill(BG)).show(root, |ui| {
            ScrollArea::vertical().id_salt(("page", format!("{:?}", p))).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 28, right: 28, top: 22, bottom: 28 }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(if p == Page::Home { 1500.0 } else { 1040.0 }));
                    match p {
                        Page::Home => self.page_home(ui),
                        Page::Backups => self.page_backups(ui),
                        Page::Diag => self.page_diag(ui),
                        Page::Minecraft => self.page_minecraft(ui),
                        Page::Remote => self.page_remote(ui),
                        Page::Settings => self.page_settings(ui),
                        _ => {}
                    }
                });
            });
        });
    }

    // ---------------------------------------------------------------- home
    fn page_home(&mut self, ui: &mut Ui) {
        let l = self.servers();
        if self.state.is_none() {
            return loading(ui, "Loading…");
        }
        if l.is_empty() {
            ui.add_space(ui.available_height().min(620.0) * 0.16);
            ui.vertical_centered(|ui| {
                ui.add(Image::new((self.logo.id(), vec2(104.0, 104.0))));
                ui.add_space(8.0);
                ui.label(RichText::new("SERVER SMITHY").family(display()).size(22.0));
                ui.add_space(2.0);
                ui.label(dim("Run a server for any game on your own PC."));
                ui.add_space(16.0);
                if silver(ui, format!("{}  Make your first server", ic::PLUS)).clicked() {
                    self.page = Page::New;
                }
                ui.add_space(4.0);
                if ghost(ui, "I already have one").clicked() {
                    self.import_dialog("");
                }
            });
            return;
        }
        let up = l.iter().filter(|s| s.str_or("status", "") == "running").count();
        let on: i64 = l.iter().map(|s| s.i64_or("players", 0)).sum();
        let mem: i64 = l.iter().map(|s| s.i64_or("mem_mb", 0)).sum();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(b("Your servers").size(22.0));
                let mut t = format!("{} of {} running · {} player{} online", up, l.len(), on, if on == 1 { "" } else { "s" });
                if mem > 0 {
                    t.push_str(&format!(" · {:.1} of {} memory in use", mem as f64 / 1024.0, gb(crate::sys::total_ram_mb())));
                }
                ui.label(small(t));
            });
            right(ui, |ui| {
                if silver(ui, format!("{}  New server", ic::PLUS)).clicked() {
                    self.page = Page::New;
                }
                if btn_if(ui, up > 0, "Stop all").clicked() {
                    self.dialogs.push(Dialog::confirm("Stop every server?", "Each running server saves and stops.", "Stop all", false, |g| g.act("stop-all", Json::obj(), "Stopping")));
                }
                if btn_if(ui, up < l.len(), "Start all").clicked() {
                    self.act_then("start-all", Json::obj(), |g, j| {
                        let e: Vec<String> = j.get("errors").and_then(|x| x.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect()).unwrap_or_default();
                        if e.is_empty() { g.toast("Starting") } else { g.oops(&e.join("\n")) }
                    });
                }
            });
        });
        ui.add_space(12.0);
        let gap = 14.0;
        let w = ui.available_width();
        let cols = ((w + gap) / (330.0 + gap)).floor().clamp(1.0, 4.0) as usize;
        let cw = ((w + gap) / cols as f32 - gap).floor().min(460.0);
        for row in l.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for s in row {
                    self.home_card(ui, s, cw);
                }
            });
            ui.add_space(gap - 6.0);
        }
    }
    fn home_card(&mut self, ui: &mut Ui, s: &Json, w: f32) {
        let id = s.str_or("id", "");
        let name = s.str_or("name", "");
        let st = s.str_or("status", "stopped");
        let up = ["running", "starting", "stopping"].contains(&st.as_str());
        let ih = 96.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, ih + 98.0), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        let hot = resp.hovered() || resp.has_focus();
        let p = ui.painter().clone();
        p.rect(r, 7.0, CARD, Stroke::new(1.0, if hot { LINE3 } else { LINE }), StrokeKind::Inside);
        let ir = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(w - 2.0, ih));
        let top = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        match self.game_art(ui.ctx(), &s.str_or("game", "")) {
            Some(t) => {
                // A wide slice from the middle of the picture
                let k = ((ih / (w - 2.0)) / (215.0 / 460.0)).min(1.0);
                p.add(epaint::RectShape::filled(ir, top, if up { Color32::WHITE } else { Color32::from_gray(150) }).with_texture(t, Rect::from_min_max(pos2(0.0, 0.5 - k / 2.0), pos2(1.0, 0.5 + k / 2.0))));
            }
            None => super::newserver::tile(&p, ir, top, &s.str_or("game_name", "Minecraft")),
        }
        let cut = |t: &str, f: FontId, c: Color32, w: f32| {
            let mut j = text::LayoutJob::single_section(t.to_string(), TextFormat::simple(f, c));
            j.wrap = text::TextWrapping::truncate_at_width(w);
            p.layout_job(j)
        };
        let y = ir.bottom() + 10.0;
        let g = cut(&name, FontId::new(16.0, semi()), TEXT, w - 28.0);
        p.galley(pos2(r.left() + 14.0, y), g, TEXT);
        p.circle_filled(pos2(r.left() + 18.0, y + 35.0), 4.0, status_color(&st));
        let (n, max) = (s.i64_or("players", 0), s.i64_or("players_max", 0));
        let t = match st.as_str() {
            "running" => format!("Running for {}", dur(crate::util::now_secs() - s.i64_or("started_at", 0))),
            "installing" => s.get("progress").and_then(|x| x.as_str()).unwrap_or("Installing").to_string(),
            _ if s.bool_or("sleeping", false) => "Sleeping, wakes when someone joins".into(),
            _ if s.bool_or("needs_login", false) => "Needs your Steam sign-in".into(),
            "crashed" => "Stopped by a crash. Open it to see why".into(),
            o => title_case(o),
        };
        // Players and memory as numbers you can read across the room
        if st == "running" {
            let mut x = r.left() + 14.0;
            let mem = s.i64_or("mem_mb", 0);
            let mut l = vec![(ic::USERS, if max > 0 { format!("{} / {}", n, max) } else { n.to_string() }, n > 0)];
            if mem > 0 {
                l.push((ic::MEMORY, format!("{:.1} GB", mem as f64 / 1024.0), false));
            }
            for (i, v, hot) in l {
                let a = cut(i, FontId::proportional(16.0), if hot { GOOD } else { FAINT }, 20.0);
                p.galley(pos2(x, y + 48.0), a, FAINT);
                let g = cut(&v, FontId::new(14.5, semi()), TEXT, 90.0);
                x += 22.0;
                let gw = g.size().x;
                p.galley(pos2(x, y + 47.0), g, TEXT);
                x += gw + 16.0;
            }
        } else if st == "installing" {
            let part = s.get("progress_part").and_then(|x| x.as_f64()).unwrap_or(-1.0) as f32;
            let bar = Rect::from_min_size(pos2(r.left() + 14.0, y + 56.0), vec2(w - 150.0, 5.0));
            p.rect_filled(bar, 2.0, SEL);
            if part >= 0.0 {
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * part.min(1.0), 5.0)), 2.0, GOOD);
            }
        }
        let g = cut(&t, FontId::proportional(13.0), if st == "crashed" { BAD } else { DIM }, if st == "installing" { w - 44.0 } else { w - 150.0 });
        p.galley(pos2(r.left() + 28.0, y + 26.0), g, DIM);
        let quiet = st != "running" && st != "installing";
        let sub = cut(&if !quiet { String::new() } else { format!("{} · port {}", s.str_or("game_name", ""), s.i64_or("port", 0)) }, FontId::proportional(12.5), FAINT, w - 122.0);
        p.galley(pos2(r.left() + 14.0, y + 50.0), sub, FAINT);
        let br = Rect::from_min_max(pos2(r.right() - 124.0, r.bottom() - 46.0), pos2(r.right() - 12.0, r.bottom() - 12.0));
        {
            let ui = &mut ui.new_child(UiBuilder::new().id_salt(("home", &id)).max_rect(br).layout(Layout::right_to_left(Align::Center)));
            if up {
                if btn_if(ui, st != "stopping", format!("{}  Stop", ic::STOP)).clicked() {
                    self.stop(s);
                }
            } else if silver_if(ui, st != "installing", format!("{}  Start", ic::PLAY)).clicked() {
                self.start(&id);
            }
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.select(&id);
        }
    }

    // ---------------------------------------------------------------- backups
    fn page_backups(&mut self, ui: &mut Ui) {
        let l = self.servers();
        if l.is_empty() {
            return empty(ui, ic::ARCHIVE, "No servers yet", "Backups of your servers show up here.");
        }
        if self.server(&self.sel).is_none() {
            self.sel = l[0].str_or("id", "");
        }
        ui.horizontal(|ui| {
            ui.label(b("Backups").size(22.0));
            right(ui, |ui| {
                let items: Vec<(String, String)> = l.iter().map(|s| (s.str_or("id", ""), s.str_or("name", ""))).collect();
                let mut v = self.sel.clone();
                if combo(ui, "bsel", 280.0, &mut v, &items) {
                    self.sel = v;
                }
            });
        });
        ui.add_space(8.0);
        let s = self.server(&self.sel).unwrap_or_else(Json::obj);
        let mc = s.bool_or("minecraft", true);
        let up = ["running", "starting", "stopping"].contains(&s.str_or("status", "").as_str());
        let Some(i) = self.info() else { return loading(ui, "Loading…") };
        let bk = i.get("profile").and_then(|p| p.get("backup")).cloned().unwrap_or_else(Json::obj);
        let key = self.dkey("backup");
        let mut d = self.drafts.remove(&key).unwrap_or_default();
        title_card(ui, "Automatic backups", |ui| {
            ui.horizontal(|ui| {
                d.toggle(ui, "b:backup.enabled", bk.bool_or("enabled", false), "Back up every");
                let mut iv = pairs(&[("15", "15 minutes"), ("30", "30 minutes"), ("60", "hour"), ("120", "2 hours"), ("180", "3 hours"), ("360", "6 hours"), ("720", "12 hours"), ("1440", "24 hours")]);
                let cur = bk.i64_or("interval_min", 60).to_string();
                if !iv.iter().any(|x| x.0 == cur) {
                    iv.push((cur.clone(), format!("{} minutes", cur)));
                }
                d.combo(ui, "n:backup.interval_min", &cur, 130.0, &iv);
            });
            line(ui, |ui| {
                ui.label("Keep the newest");
                d.num(ui, "n:backup.keep", &bk.i64_or("keep", 24).to_string(), 54.0);
                ui.label("and delete any older than");
                d.num(ui, "n:backup.retention_days", &bk.i64_or("retention_days", 10).to_string(), 54.0);
                ui.label("days (0 keeps them).");
            });
            d.toggle(ui, "b:backup.skip_idle", bk.bool_or("skip_idle", true), "Skip when nobody played since the last one");
            if mc {
                d.toggle(ui, "b:backup.extras", bk.bool_or("extras", true), "Include configs and settings");
            }
            d.toggle(ui, "b:backup.announce", bk.bool_or("announce", true), "Say so in the game's chat");
            d.toggle(ui, "b:backup.safety", bk.bool_or("safety", true), "Always make one before game updates and mod changes");
            d.toggle(ui, "b:backup.during_downtime", bk.bool_or("during_downtime", false), "Also while the server is stopped");
            if !d.0.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if silver(ui, "Save").clicked() {
                        self.drafts.insert(key.clone(), d.clone());
                        self.save_profile(super::server_tabs::profile_body(&d), &key);
                    }
                    if btn(ui, "Discard").clicked() {
                        d.0.clear();
                    }
                });
            }
        });
        if !d.0.is_empty() {
            self.drafts.insert(key, d);
        }
        let Some(r) = self.bus.get(&self.path("backups"), 2500) else { return loading(ui, "Loading…") };
        let list = r.get("backups").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
        let busy = r.bool_or("running", false);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(b(format!("{} backup{} · {}", list.len(), if list.len() == 1 { "" } else { "s" }, r.str_or("total_text", ""))));
            let la = list.iter().filter(|x| x.str_or("kind", "") == "auto").map(|x| x.i64_or("time", 0)).max().unwrap_or(0);
            if la > 0 {
                ui.label(small(format!("last automatic one {}", ago(la))));
            }
            right(ui, |ui| {
                if silver_if(ui, !busy, "Back up now").clicked() {
                    self.act(&self.path("backup"), Json::obj().with("extras", bk.bool_or("extras", true)), "Backup started");
                }
                if btn(ui, "Open folder").clicked() {
                    self.act(&self.path("open-folder"), Json::obj().with("which", "backups"), "");
                }
            });
        });
        if busy {
            let t = r.str_or("progress", "");
            super::progress(ui, -1.0, if t.is_empty() { "Working…" } else { &t });
        }
        let missing = r.str_or("missing", "");
        if missing.is_empty() {
            help(ui, &format!("Saved in {}", r.str_or("folder", "")));
        } else {
            ui.label(RichText::new(format!("{} can't be reached. New backups are saved on the main drive and move over when it's back.", missing)).color(WARN));
        }
        if !mc {
            help(ui, "Backups hold everything the game and you added or changed since the install: saves, configs and mods.");
        }
        ui.add_space(4.0);
        if list.is_empty() {
            return empty(ui, ic::ARCHIVE, "No backups yet", "Make one now, or switch on automatic backups.");
        }
        for x in &list {
            let f = x.str_or("file", "");
            let keep = x.bool_or("keep", false);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 330.0).max(150.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(b(when(x.i64_or("time", 0))));
                            ui.label(small(ago(x.i64_or("time", 0))));
                        });
                        ui.horizontal(|ui| {
                            tag(ui, match x.str_or("kind", "").as_str() { "auto" => "automatic", "before-mods" => "before mod changes", "before-update" => "before an update", "pre-restore" => "before a restore", _ => "made by you" }, DIM);
                            if keep {
                                tag(ui, "kept forever", GOOD);
                            }
                            ui.label(small(x.str_or("size_text", "")));
                        });
                    });
                    right(ui, |ui| {
                        if icon_btn(ui, ic::TRASH, "Delete").clicked() {
                            let (p, f) = (self.path("backup-delete"), f.clone());
                            self.dialogs.push(Dialog::confirm("Delete this backup?", &format!("{} is deleted for good.", f), "Delete", true, move |g| g.act(&p, Json::obj().with("file", f), "Deleted")));
                        }
                        if btn(ui, if keep { "Unpin" } else { "Keep forever" }).clicked() {
                            self.act(&self.path("backup-keep"), Json::obj().with("file", f.as_str()).with("keep", !keep), "");
                        }
                        let rb = btn_if(ui, !up && !busy, "Restore…");
                        let rb = if up { rb.on_disabled_hover_text("Stop the server to restore a backup") } else { rb };
                        if rb.clicked() {
                            let p = self.path("backup-restore");
                            let f = f.clone();
                            let fields = if mc && x.str_or("kind", "") == "before-mods" { vec![Field::new("with_settings", "Also put the mods, configs and settings back", Kind::Check, "true", "")] } else if mc { vec![Field::new("with_settings", "Also restore configs and settings", Kind::Check, "false", "")] } else { vec![] };
                            self.dialogs.push(Dialog::form("Restore this backup?", "The current saves are replaced. A backup of them is made first, so you can undo this.", fields, "Restore", move |g, v| g.act(&p, v.with("file", f), "Restoring. The Console shows the progress.")));
                        }
                    });
                });
            });
        }
    }

    // ---------------------------------------------------------------- diagnostics
    fn page_diag(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(b("Diagnostics").size(22.0));
                ui.label(small("Health checks for every server, refreshed every few seconds."));
            });
            right(ui, |ui| {
                if btn(ui, format!("{}  Check now", ic::ARROW_CLOCKWISE)).clicked() {
                    self.bus.stale("diag-all");
                }
            });
        });
        ui.add_space(8.0);
        let Some(all) = self.bus.get("diag-all", 6000) else { return loading(ui, "Checking your servers…") };
        let all = all.as_arr().cloned().unwrap_or_default();
        if all.is_empty() {
            return empty(ui, ic::HEARTBEAT, "No servers yet", "Make one and its health checks appear here.");
        }
        for d in &all {
            let id = d.str_or("id", "");
            let worst = d.str_or("worst", "ok");
            let (c, t) = match worst.as_str() { "ok" => (GOOD, "All good"), "warn" => (WARN, "Worth a look"), _ => (BAD, "Needs attention") };
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 480.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(Label::new(b(d.str_or("name", "")).size(17.0)).truncate());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t).color(c).size(13.0));
                            ui.label(small(format!("· {} · {}", d.str_or("game", ""), title_case(&d.str_or("status", "")))));
                        });
                    });
                    right(ui, |ui| {
                        if silver(ui, format!("{}  Ask Claude", ic::CHAT_CIRCLE_DOTS)).clicked() {
                            self.ask_claude(&id, "");
                        }
                        let cr = d.get("crash").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        if btn_if(ui, !cr.is_empty(), "Crash report").clicked() {
                            let (i2, c2) = (id.clone(), cr.clone());
                            let enc: String = cr.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{:02X}", b) }).collect();
                            self.bus.fetch(&format!("s/{}/crash?file={}", id, enc), move |g, r| match r {
                                Ok(j) => g.dialogs.push(Dialog::Text { title: c2, text: j.str_or("text", ""), ask: Some((i2, "Why did my server crash? The newest crash report is in the diagnostic info.".into())) }),
                                Err(e) => g.oops(&e),
                            });
                        }
                        if btn(ui, "Logs").clicked() {
                            self.act(&format!("s/{}/open-folder", id), Json::obj().with("which", "logs"), "");
                        }
                        if btn(ui, "Open server").clicked() {
                            self.select(&id);
                        }
                    });
                });
                ui.add_space(6.0);
                let ch = d.get("checks").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
                let half = (ui.available_width() - 20.0) / 2.0;
                for pair in ch.chunks(2) {
                    ui.horizontal_top(|ui| {
                        for x in pair {
                            ui.vertical(|ui| {
                                ui.set_width(half);
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.spacing_mut().interact_size.y = 18.0;
                                let (i, c) = match x.str_or("level", "").as_str() { "ok" => (ic::CHECK, GOOD), "warn" => (ic::WARNING, WARN), _ => (ic::X_CIRCLE, BAD) };
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(i).color(c));
                                    ui.add(Label::new(x.str_or("title", "")).wrap());
                                });
                                let t = x.str_or("detail", "");
                                if !t.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(22.0);
                                        ui.add(Label::new(small(t)).wrap());
                                    });
                                }
                            });
                        }
                    });
                }
                if d.bool_or("minecraft", false) {
                    ui.add_space(4.0);
                    let st = d.str_or("status", "");
                    if btn_if(ui, st == "stopped" || st == "crashed", format!("{}  Add missing mod loader", ic::WRENCH)).on_hover_text("Finds out which Forge, NeoForge or Fabric this pack needs and installs it").clicked() {
                        self.add_missing_loader(&id);
                    }
                }
                let er = d.get("errors").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
                if !er.is_empty() {
                    CollapsingHeader::new(format!("Recent errors in the log ({})", er.len())).id_salt(("err", &id)).show(ui, |ui| {
                        ScrollArea::vertical().id_salt(("errs", &id)).max_height(260.0).show(ui, |ui| {
                            for e in &er {
                                ui.add(Label::new(mono(e.as_str().unwrap_or("")).color(BAD)).wrap().selectable(true));
                            }
                        });
                    });
                }
            });
        }
    }

    // ---------------------------------------------------------------- Minecraft tools
    fn page_minecraft(&mut self, ui: &mut Ui) {
        ui.label(b("Minecraft tools").size(22.0));
        ui.add_space(4.0);
        let t = self.ui.mc_tab.clone();
        if let Some(k) = tabs(ui, &[("java", "Java", false), ("launchers", "Launchers", false)], &t) {
            self.ui.mc_tab = k.into();
        }
        ui.add_space(12.0);
        if self.ui.mc_tab == "launchers" { self.page_launchers(ui) } else { self.page_java(ui) }
    }
    fn page_java(&mut self, ui: &mut Ui) {
        help(ui, "Every Minecraft version needs a certain Java. Server Smithy downloads the right one for each server (Eclipse Temurin, free, from adoptium.net).");
        ui.add_space(6.0);
        let Some(l) = self.bus.get("javas", 20000) else { return loading(ui, "Looking for Java…") };
        let l = l.as_arr().cloned().unwrap_or_default();
        let jobs = self.bus.get("java-jobs", 1200).and_then(|j| j.as_arr().cloned()).unwrap_or_default();
        let fits = |need: i64| l.iter().any(|j| { let m = j.i64_or("major", 0); if need == 8 { m == 8 } else { m >= need } });
        let dl = |n: i64| if n == 16 { 17 } else { n };
        let mc: Vec<Json> = self.servers().into_iter().filter(|s| s.bool_or("minecraft", true)).collect();
        let need = |s: &Json| { let v = s.str_or("mc_version", ""); if v.is_empty() { 0 } else { crate::jars::java_needed(&v) as i64 } };
        title_card(ui, "Your Minecraft servers", |ui| {
            if mc.is_empty() {
                help(ui, "None yet.");
            }
            for s in &mc {
                let n = need(s);
                let ok = n == 0 || fits(n);
                let d = if n == 0 { "Set the Minecraft version on its Launch & RAM tab".to_string() } else { format!("Minecraft {} needs Java {}{}. {}", s.str_or("mc_version", ""), n, if n > 8 { " or newer" } else { "" }, if ok { "Installed." } else { "Not installed." }) };
                setting(ui, &s.str_or("name", ""), &d, "", |ui| {
                    if !ok && silver(ui, format!("{}  Download Java {}", ic::DOWNLOAD_SIMPLE, dl(n))).clicked() {
                        self.act("java-download", Json::obj().with("version", dl(n)), "Downloading");
                    }
                });
            }
        });
        title_card(ui, "On this PC", |ui| {
            if l.is_empty() {
                help(ui, "No Java found yet.");
            }
            for j in &l {
                setting(ui, &format!("Java {}", j.i64_or("major", 0)), &j.str_or("version", ""), &j.str_or("path", ""), |_| {});
            }
        });
        title_card(ui, "Download", |ui| {
            line(ui, |ui| {
                for v in [8, 11, 17, 21, 25] {
                    if btn(ui, format!("Java {}", v)).clicked() {
                        self.act("java-download", Json::obj().with("version", v as i64), "Downloading");
                        self.bus.stale("java-jobs");
                    }
                }
            });
            for j in &jobs {
                let (s, m) = (j.str_or("state", ""), j.str_or("msg", ""));
                if s == "working" {
                    super::progress(ui, -1.0, &format!("Java {}: {}", j.i64_or("version", 0), m));
                } else {
                    ui.label(RichText::new(format!("Java {}: {}", j.i64_or("version", 0), m)).color(if s == "error" { BAD } else { GOOD }));
                }
            }
        });
    }
    fn page_launchers(&mut self, ui: &mut Ui) {
        help(ui, "Pick the launcher you play Minecraft with. Its button shows in the Join drawer of your Minecraft servers. You sign in inside the launcher itself; Server Smithy only opens it.");
        ui.add_space(6.0);
        let Some(l) = self.bus.get("launchers", 10000) else { return loading(ui, "Looking for launchers…") };
        for x in l.as_arr().cloned().unwrap_or_default() {
            let id = x.str_or("id", "");
            let found = x.bool_or("found", false);
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 380.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(b(x.str_or("name", "")).size(15.5));
                        ui.add(Label::new(small(if found { x.str_or("path", "") } else { "Not found on this PC".into() }).color(if found { GOOD } else { DIM })).truncate());
                        ui.add(Label::new(small(x.str_or("tip", ""))).wrap());
                    });
                    right(ui, |ui| {
                        if ghost(ui, "Choose…").on_hover_text("Point at the launcher yourself").clicked() {
                            self.pick_file("Pick the launcher", "Programs", &["exe"], move |g, p| {
                                g.act("launchers", Json::obj().with("id", id.as_str()).with("path", p.to_string_lossy().into_owned()), "Saved");
                                g.bus.stale("launchers");
                            });
                        } else if found {
                            if btn(ui, "Open").clicked() {
                                self.act("launchers/open", Json::obj().with("id", id.as_str()), "Opening");
                            }
                        } else if btn(ui, "Get it").clicked() {
                            ui.ctx().open_url(OpenUrl::new_tab(x.str_or("get", "")));
                        }
                        let main = x.bool_or("main", false);
                        if ui.radio(main, "Main").clicked() && !main {
                            self.act("launchers", Json::obj().with("main", x.str_or("id", "")), "Main launcher set");
                            self.bus.stale("launchers");
                        }
                    });
                });
            });
        }
    }

    // ---------------------------------------------------------------- web remote
    fn page_remote(&mut self, ui: &mut Ui) {
        ui.label(b("Web remote").size(22.0));
        help(ui, "An optional page for your phone: see status, start and stop servers, and use the console from a browser. It's off until you turn it on, and it needs a password.");
        ui.add_space(8.0);
        let Some(s) = self.bus.get("settings", 5000) else { return loading(ui, "Loading…") };
        let key = "app|remote".to_string();
        let mut d = self.drafts.remove(&key).unwrap_or_default();
        title_card(ui, "Settings", |ui| {
            d.toggle(ui, "b:remote_enabled", s.bool_or("remote_enabled", false), "Turn on the web remote");
            d.toggle(ui, "b:remote_lan", s.bool_or("remote_lan", true), "Let phones and other computers connect, not just this PC");
            d.toggle(ui, "b:remote_admin", s.bool_or("remote_admin", false), "Allow app changes from the web (updating, deleting servers, quick actions that run programs)");
            ui.add_space(6.0);
            row(ui, "Port", |ui| d.num(ui, "n:remote_port", &s.i64_or("remote_port", 8766).to_string(), 90.0));
            row(ui, "Password", |ui| {
                let set = s.bool_or("remote_password_set", false);
                d.edit(ui, "s:remote_password", "", |t| input(t, 260.0).password(true).hint_text(if set { "unchanged" } else { "at least 8 characters" }));
            });
            if d.0.contains_key("s:remote_password") {
                row(ui, "Repeat it", |ui| d.edit(ui, "s:repeat", "", |t| input(t, 260.0).password(true)));
            }
            if !d.0.is_empty() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if silver(ui, "Save and apply").clicked() {
                        let pw = d.get("s:remote_password", "");
                        let on = d.get("b:remote_enabled", &s.bool_or("remote_enabled", false).to_string()) == "true";
                        if !pw.is_empty() && pw.chars().count() < 8 {
                            self.oops("Use at least 8 characters for the password");
                        } else if pw != d.get("s:repeat", "") {
                            self.oops("The passwords don't match");
                        } else if on && pw.is_empty() && !s.bool_or("remote_password_set", false) {
                            self.oops("Pick a password first");
                        } else {
                            let mut b = super::server_tabs::profile_body(&d);
                            b.remove("repeat");
                            if pw.is_empty() {
                                b.remove("remote_password");
                            }
                            self.act_then("settings", b, |g, j| {
                                g.drafts.remove("app|remote");
                                g.bus.stale("settings");
                                g.toast(&j.str_or("note", "Saved"));
                            });
                        }
                    }
                    if btn(ui, "Discard").clicked() {
                        d.0.clear();
                    }
                });
            }
        });
        if !d.0.is_empty() {
            self.drafts.insert(key, d);
        }
        if s.bool_or("remote_enabled", false) {
            title_card(ui, "Open it at", |ui| {
                let port = s.i64_or("remote_port", 8766);
                let mut l = vec![("This PC".to_string(), format!("http://localhost:{}", port))];
                if s.bool_or("remote_lan", true) {
                    for a in self.bus.get("addresses", 30000).and_then(|a| a.as_arr().cloned()).unwrap_or_default() {
                        l.push((if a.bool_or("tailscale", false) { "Tailscale, from anywhere".into() } else { "Same Wi-Fi or home network".into() }, format!("http://{}:{}", a.str_or("ip", ""), port)));
                    }
                }
                for (n, u) in l {
                    self.copy_row(ui, &n, &u, "");
                }
            });
        }
        title_card(ui, "Away from home", |ui| {
            help(ui, "Use Tailscale (free): install it on this PC and your phone, sign in to both with the same account, and open the Tailscale address shown above. The connection is private and encrypted.");
            ui.add_space(4.0);
            note(ui, WARN, ic::SHIELD_WARNING, "Don't forward this port on your router. The page uses plain http, so your password could be read on public networks.");
            ui.add_space(4.0);
            link(ui, "Get Tailscale", "https://tailscale.com/download");
        });
    }
    fn copy_row(&mut self, ui: &mut Ui, label: &str, v: &str, note: &str) {
        ui.add_space(4.0);
        ui.label(small(label));
        ui.horizontal(|ui| {
            let w = ui.available_width() - 86.0;
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.add(Label::new(mono(v).size(14.0)).truncate().selectable(true));
            });
            if small_btn(ui, format!("{}  Copy", ic::COPY)).clicked() {
                ui.ctx().copy_text(v.to_string());
                self.toast(&format!("Copied {}", v));
            }
        });
        if !note.is_empty() {
            ui.add(Label::new(faint(note).size(12.5)).wrap());
        }
    }

    // ---------------------------------------------------------------- settings
    fn page_settings(&mut self, ui: &mut Ui) {
        ui.label(b("Settings").size(22.0));
        ui.add_space(8.0);
        let Some(s) = self.bus.get("settings", 5000) else { return loading(ui, "Loading…") };
        let set = |g: &Gui, k: &str, v: Json, t: &str| {
            let t = t.to_string();
            g.act_then("settings", Json::obj().with(k, v), move |g, _| {
                g.bus.stale("settings");
                g.toast(&t);
            });
        };
        title_card(ui, "Updates", |ui| {
            let n = self.update.as_ref().map(|u| u.str_or("latest", ""));
            let t = match &n { Some(v) => format!("Version {} is available", v), None => format!("Server Smithy {}", crate::app::VERSION) };
            setting(ui, &t, "New versions come from GitHub and install themselves. Your servers and settings are kept.", "", |ui| {
                let r = if n.is_some() { silver(ui, "Update…") } else { btn(ui, "Check for updates") };
                if r.clicked() {
                    self.open_update();
                }
            });
        });
        title_card(ui, "This app", |ui| {
            setting(ui, "Start with Windows", "Opens in the tray when you sign in. Servers set to start with the app come up too.", "", |ui| {
                let mut v = s.bool_or("start_with_windows", false);
                if switch(ui, &mut v, "Start with Windows").changed() {
                    set(self, "start_with_windows", Json::from(v), "Saved");
                }
            });
            setting(ui, "Keep running when closed", "Closing the window leaves Server Smithy in the tray so servers keep running. Off: closing stops every server first.", "", |ui| {
                let mut v = s.bool_or("keep_running", true);
                if switch(ui, &mut v, "Keep running when closed").changed() {
                    set(self, "keep_running", Json::from(v), "Saved");
                }
            });
            setting(ui, "Quick actions", "Your own buttons above each server's command line.", "", |ui| {
                if btn(ui, "Edit…").clicked() {
                    self.bus.fetch("quick-text", |g, r| if let Ok(j) = r { g.dialogs.push(Dialog::Quick { text: j.str_or("text", ""), path: j.str_or("path", "") }) });
                }
            });
            let bd = s.str_or("backup_dir", "");
            let away = !bd.is_empty() && !s.bool_or("backup_dir_ok", true);
            setting(ui, "Backup folder", if away { "This drive can't be reached. Backups are saved on the main drive until it's back." } else if bd.is_empty() { "Backups are saved in each server's own folder. Pick another drive to keep them safe if this one fails." } else { "Backups of every server go here. Ones you already have move over by themselves." }, &bd, |ui| {
                if btn(ui, "Change…").clicked() {
                    self.pick_folder("Where should backups be saved?", |g, p| {
                        g.act("settings", Json::obj().with("backup_dir", p.to_string_lossy().into_owned()), "Saved");
                        g.bus.stale("settings");
                    });
                }
                if !bd.is_empty() && ghost(ui, "Use the default").clicked() {
                    self.act("settings", Json::obj().with("backup_dir", ""), "Saved");
                    self.bus.stale("settings");
                }
            });
            setting(ui, "Data folder", "", &self.app.home.to_string_lossy(), |ui| {
                if btn(ui, "Open").clicked() {
                    crate::web::open_path(&self.app.home.to_string_lossy());
                }
            });
        });
        title_card(ui, "Accounts and keys", |ui| {
            let u = self.app.setting("steam_user").as_str().unwrap_or("").to_string();
            setting(ui, "Steam", &if u.is_empty() { "Most servers download without an account. A few need one that owns the game. You can sign in right here.".to_string() } else { format!("Signed in as {}. Your password isn't saved here.", u) }, "", |ui| {
                if btn(ui, if u.is_empty() { "Sign in…" } else { "Sign in again…" }).clicked() {
                    let d = dialogs::steam_login(self, None);
                    self.dialogs.push(d);
                }
                if !u.is_empty() && ghost(ui, "Forget").clicked() {
                    {
                        let mut st = self.app.settings.lock().unwrap();
                        st.set("steam_user", "");
                        st.set("steam_via", "");
                    }
                    self.app.save_settings();
                    self.toast("Server Smithy uses anonymous downloads again");
                }
            });
            for (k, n, d, url) in [
                ("curseforge_api_key", "CurseForge key", "For searching CurseForge modpacks. Free from console.curseforge.com.", "https://console.curseforge.com/"),
                ("anthropic_api_key", "Claude API key", "For Ask Claude on the Diagnostics page.", "https://platform.claude.com/settings/keys"),
            ] {
                let has = !s.str_or(k, "").is_empty();
                setting(ui, n, d, "", |ui| {
                    if btn(ui, if has { "Change…" } else { "Add…" }).clicked() {
                        self.dialogs.push(Dialog::Form(dialogs::Form {
                            title: n.into(),
                            help: format!("{} It's saved on this PC only. Leave it empty to remove it.", d),
                            fields: vec![Field::new("v", "Key", Kind::Password, "", "")],
                            ok: "Save".into(),
                            link: Some(("Get a key".into(), url.into())),
                            on: Some(Box::new(move |g, v| {
                                g.act("settings", Json::obj().with(k, v.str_or("v", "")), "Saved");
                                g.bus.stale("settings");
                            })),
                        }));
                    }
                    if has {
                        ui.label(RichText::new("Saved").color(GOOD));
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            if btn(ui, "About").clicked() {
                self.dialogs.push(Dialog::About);
            }
            if btn(ui, "Add a server you already have…").clicked() {
                self.import_dialog("");
            }
            if danger(ui, true, format!("{}  Stop all servers and exit", ic::POWER)).clicked() {
                self.dialogs.push(Dialog::confirm("Stop everything and exit?", "Every running server saves and stops, then Server Smithy closes.", "Stop and exit", false, |g| {
                    let c = g.logo_ctx();
                    g.quit(&c)
                }));
            }
        });
    }
    fn logo_ctx(&self) -> egui::Context {
        super::CTX.lock().unwrap().clone().unwrap_or_default()
    }

    // ---------------------------------------------------------------- join drawer
    pub fn play_drawer(&mut self, root: &mut Ui, s: &Json) {
        let fr = Frame::new().fill(Color32::from_rgb(17, 18, 21)).stroke(Stroke::new(1.0, LINE)).inner_margin(Margin::same(18));
        egui::Panel::right("join").exact_size(330.0).resizable(false).show_separator_line(false).frame(fr).show(root, |ui| self.drawer_body(ui, s));
    }
    /// The same drawer lying over the page, for small windows.
    pub fn play_over(&mut self, root: &Ui, s: &Json) {
        let r = root.max_rect();
        let w = 330.0f32.min(r.width());
        egui::Area::new(Id::unique("join-over")).order(Order::Middle).fixed_pos(pos2(r.right() - w, r.top())).show(root.ctx(), |ui| {
            Frame::new().fill(Color32::from_rgb(17, 18, 21)).stroke(Stroke::new(1.0, LINE3)).shadow(Shadow { offset: [-6, 0], blur: 24, spread: 0, color: Color32::from_black_alpha(140) }).inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_width(w - 38.0);
                ui.set_height(r.height() - 38.0);
                self.drawer_body(ui, s);
            });
        });
    }
    fn drawer_body(&mut self, ui: &mut Ui, s: &Json) {
        let mc = s.bool_or("minecraft", true);
            ui.horizontal(|ui| {
                ui.label(RichText::new("JOIN").family(display()).size(13.0));
                right(ui, |ui| {
                    if ghost(ui, ic::X).clicked() {
                        self.play_open = false;
                    }
                });
            });
            let Some(i) = self.bus.get(&self.path("play"), 15000) else { return loading(ui, "Finding your addresses…") };
            ScrollArea::vertical().id_salt("join").auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                for a in i.get("addresses").and_then(|x| x.as_arr()).cloned().unwrap_or_default() {
                    self.copy_row(ui, &a.str_or("label", ""), &a.str_or("addr", ""), &a.str_or("note", ""));
                }
                ui.add_space(8.0);
                if btn(ui, format!("{}  Copy join info for a friend", ic::COPY)).clicked() {
                    self.bus.fetch(&self.path("join-info"), |g, r| if let Ok(j) = r {
                        g.logo_ctx().copy_text(j.str_or("text", ""));
                        g.toast("Copied. Paste it into a message.");
                    });
                }
                if !mc {
                    let app = i.i64_or("steam_app", 0);
                    if app > 0 && btn(ui, format!("{}  Start the game in Steam", ic::PLAY)).clicked() {
                        ui.ctx().open_url(OpenUrl::new_tab(format!("steam://run/{}", app)));
                    }
                    ui.add_space(4.0);
                    help(ui, "Or look for your server's name in the game's own server list.");
                }
                ui.add_space(12.0);
                self.friends_check(ui, s);
                ui.add_space(12.0);
                caps(ui, "Letting friends in");
                let fw = i.str_or("forward", "");
                help(ui, if fw.is_empty() { format!("Port {} must reach this PC through your router and Windows Firewall.", s.i64_or("port", 0)) } else { format!("These ports must reach this PC through your router and Windows Firewall: {}.", fw) });
                self.router_switch(ui, s);
                if btn(ui, format!("{}  Allow in Windows Firewall", ic::SHIELD_CHECK)).on_hover_text("Adds a rule for this server's ports. Windows asks for permission.").clicked() {
                    self.act(&self.path("firewall"), Json::obj(), "");
                }
                if mc {
                    self.join_minecraft(ui, &i);
                }
                ui.add_space(14.0);
                caps(ui, "Overlay");
                help(ui, "A see-through panel over your game with your servers' status, players and chat.");
                let o = self.app.setting("overlay");
                let set = |g: &Gui, k: &str, v: Json| g.act("overlay/set", Json::obj().with(k, v), "");
                let mut v = o.bool_or("enabled", false);
                if toggle(ui, &mut v, "Show the overlay") {
                    set(self, "enabled", Json::from(v));
                }
                if v {
                    let mut m = o.str_or("mode", "auto");
                    if combo(ui, "ovmode", 260.0, &mut m, &pairs(&[("auto", "While a game is open"), ("show", "Always"), ("hide", "Hidden")])) {
                        set(self, "mode", Json::from(m));
                    }
                    for (k, l, d) in [("players", "Players", true), ("chat", "Chat", true), ("show_stopped", "Stopped servers too", false), ("locked", "Lock its position (clicks go through)", false)] {
                        let mut v = o.bool_or(k, d);
                        if toggle(ui, &mut v, l) {
                            set(self, k, Json::from(v));
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(small("See-through"));
                        let mut op = (o.get("opacity").and_then(|x| x.as_f64()).unwrap_or(0.82) * 100.0) as f32;
                        let r = ui.add(Slider::new(&mut op, 30.0..=100.0).show_value(false));
                        if r.changed() {
                            if let Some(o) = self.app.settings.lock().unwrap().get_mut("overlay") {
                                o.set("opacity", op as f64 / 100.0);
                            }
                        }
                        if r.drag_stopped() {
                            self.app.save_settings();
                        }
                    });
                }
            });
    }
    fn join_minecraft(&mut self, ui: &mut Ui, i: &Json) {
        ui.add_space(14.0);
        caps(ui, "Your launcher");
        let main = i.get("launchers").and_then(|l| l.as_arr()).and_then(|l| l.iter().find(|x| x.str_or("id", "") == i.str_or("main_launcher", ""))).cloned();
        let Some(m) = main else {
            help(ui, "Pick your launcher once and its button shows here.");
            if btn(ui, "Pick a launcher…").clicked() {
                self.page = Page::Minecraft;
                self.ui.mc_tab = "launchers".into();
            }
            return;
        };
        let id = m.str_or("id", "");
        if silver_if(ui, m.bool_or("found", false), format!("Open {}", m.str_or("name", ""))).clicked() {
            self.act("launchers/open", Json::obj().with("id", id.as_str()), "Opening");
        }
        let l = self.bus.get(&self.path(&format!("instances?launcher={}", id)), 30000).and_then(|x| x.as_arr().cloned()).unwrap_or_default();
        if l.is_empty() {
            help(ui, format!("No packs found in {}.", m.str_or("name", "")));
            return;
        }
        ui.label(small("Pack for this server"));
        let cur = i.get("instance").and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(|x| x.to_string()).or_else(|| l.iter().find(|x| x.bool_or("match", false)).map(|x| x.str_or("path", ""))).unwrap_or_else(|| l[0].str_or("path", ""));
        let mut v = cur.clone();
        let items: Vec<(String, String)> = l.iter().map(|x| (x.str_or("path", ""), x.str_or("name", ""))).collect();
        if combo(ui, "inst", 280.0, &mut v, &items) {
            self.act(&self.path("play-instance"), Json::obj().with("path", v.as_str()), "");
        }
        if btn(ui, "Add to its Multiplayer list").clicked() {
            let a = i.get("addresses").and_then(|x| x.as_arr()).cloned().unwrap_or_default();
            let addr = a.get(1).or(a.first()).map(|x| x.str_or("addr", "")).unwrap_or_default();
            self.act(&self.path("multiplayer"), Json::obj().with("path", v).with("address", addr), "");
        }
    }
}
