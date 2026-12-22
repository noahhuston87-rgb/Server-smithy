//! Everything slow (disk, network, game servers) happens on worker threads. Screens ask for
//! a named answer and draw whatever is known right now.

use super::Gui;
use crate::app::App;
use crate::json::Json;
use eframe::egui;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Default)]
struct Slot {
    val: Option<Arc<Json>>,
    err: Option<String>,
    at: Option<Instant>,
    loading: bool,
    gen: u64,
}
type Later = Box<dyn FnOnce(&mut Gui) + Send>;

#[derive(Clone)]
pub struct Bus {
    pub app: Arc<App>,
    ctx: egui::Context,
    slots: Arc<Mutex<HashMap<String, Slot>>>,
    done: Arc<Mutex<Vec<Later>>>,
}
impl Bus {
    pub fn new(app: Arc<App>, ctx: egui::Context) -> Bus {
        Bus { app, ctx, slots: Default::default(), done: Default::default() }
    }
    /// The latest answer for `path`, asking again once it's older than `max_ms`.
    pub fn get(&self, path: &str, max_ms: u64) -> Option<Arc<Json>> {
        let mut s = self.slots.lock().unwrap();
        let e = s.entry(path.to_string()).or_default();
        if !e.loading && e.at.map(|t| t.elapsed().as_millis() as u64 > max_ms).unwrap_or(true) {
            e.loading = true;
            let gen = e.gen;
            let (me, p) = (self.clone(), path.to_string());
            std::thread::spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::web::call(&me.app, false, &p, &Json::Null))).unwrap_or_else(|_| Err("Something went wrong inside Server Smithy.".into()));
                let mut s = me.slots.lock().unwrap();
                let e = s.entry(p).or_default();
                e.loading = false;
                if e.gen == gen {
                    e.at = Some(Instant::now());
                    match r {
                        Ok(j) => {
                            e.val = Some(Arc::new(j));
                            e.err = None;
                        }
                        Err(m) => e.err = Some(m),
                    }
                }
                drop(s);
                me.ctx.request_repaint();
            });
        }
        e.val.clone()
    }
    pub fn error(&self, path: &str) -> Option<String> {
        self.slots.lock().unwrap().get(path).and_then(|e| e.err.clone())
    }
    /// Ask again for everything starting with `prefix`; keep showing the old answer meanwhile.
    pub fn stale(&self, prefix: &str) {
        for (k, e) in self.slots.lock().unwrap().iter_mut() {
            if k.starts_with(prefix) {
                e.at = None;
                e.gen += 1;
            }
        }
    }
    /// Do something, then run `then` on the window's thread.
    pub fn post(&self, path: &str, body: Json, then: impl FnOnce(&mut Gui, Result<Json, String>) + Send + 'static) {
        let (me, p) = (self.clone(), path.to_string());
        self.work(move || crate::web::call(&me.app, true, &p, &body), then);
    }
    pub fn fetch(&self, path: &str, then: impl FnOnce(&mut Gui, Result<Json, String>) + Send + 'static) {
        let (me, p) = (self.clone(), path.to_string());
        self.work(move || crate::web::call(&me.app, false, &p, &Json::Null), then);
    }
    pub fn work<T: Send + 'static>(&self, job: impl FnOnce() -> Result<T, String> + Send + 'static, then: impl FnOnce(&mut Gui, Result<T, String>) + Send + 'static) {
        let me = self.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|_| Err("Something went wrong inside Server Smithy.".into()));
            me.done.lock().unwrap().push(Box::new(move |g| then(g, r)));
            me.ctx.request_repaint();
        });
    }
    pub fn take(&self) -> Vec<Later> {
        std::mem::take(&mut *self.done.lock().unwrap())
    }
}

/// Unsaved edits on a screen: key -> new text. Kept while you look around elsewhere.
#[derive(Default, Clone)]
pub struct Draft(pub std::collections::BTreeMap<String, String>);
impl Draft {
    pub fn get(&self, k: &str, cur: &str) -> String {
        self.0.get(k).cloned().unwrap_or_else(|| cur.to_string())
    }
    pub fn put(&mut self, k: &str, v: String, cur: &str) {
        if v == cur { self.0.remove(k); } else { self.0.insert(k.into(), v); }
    }
    pub fn text(&mut self, ui: &mut egui::Ui, k: &str, cur: &str, width: f32) -> egui::Response {
        self.edit(ui, k, cur, |t| super::theme::input(t, width))
    }
    pub fn edit(&mut self, ui: &mut egui::Ui, k: &str, cur: &str, f: impl for<'a> FnOnce(&'a mut String) -> egui::TextEdit<'a>) -> egui::Response {
        let mut t = self.get(k, cur);
        let r = ui.add(f(&mut t).id_salt(("draft", k)));
        if r.changed() {
            self.put(k, t, cur);
        }
        self.mark(ui, k, &r);
        r
    }
    /// A box for numbers. Only digits, one dot and a leading minus get in.
    pub fn num(&mut self, ui: &mut egui::Ui, k: &str, cur: &str, width: f32) -> egui::Response {
        let mut t = self.get(k, cur);
        let r = ui.add(super::theme::input(&mut t, width).id_salt(("draft", k)));
        if r.changed() {
            let ok = t.is_empty() || t == "-" || t.parse::<f64>().is_ok() || t.ends_with('.') && t[..t.len() - 1].parse::<f64>().is_ok();
            if ok {
                self.put(k, t, cur);
            }
        }
        self.mark(ui, k, &r);
        r
    }
    pub fn toggle(&mut self, ui: &mut egui::Ui, k: &str, cur: bool, label: &str) -> bool {
        let mut v = self.get(k, if cur { "true" } else { "false" }) == "true";
        if super::theme::toggle(ui, &mut v, label) {
            self.put(k, v.to_string(), &cur.to_string());
        }
        v
    }
    pub fn switch(&mut self, ui: &mut egui::Ui, k: &str, cur: bool, label: &str) -> bool {
        let mut v = self.get(k, if cur { "true" } else { "false" }) == "true";
        if super::theme::switch(ui, &mut v, label).changed() {
            self.put(k, v.to_string(), &cur.to_string());
        }
        v
    }
    pub fn combo(&mut self, ui: &mut egui::Ui, k: &str, cur: &str, width: f32, items: &[(String, String)]) -> String {
        let mut v = self.get(k, cur);
        if super::theme::combo(ui, ("draft", k), width, &mut v, items) {
            self.put(k, v.clone(), cur);
        }
        v
    }
    fn mark(&self, ui: &egui::Ui, k: &str, r: &egui::Response) {
        if self.0.contains_key(k) {
            ui.painter().rect_stroke(r.rect, 5.0, egui::Stroke::new(1.0, super::theme::WARN.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        }
    }
}
