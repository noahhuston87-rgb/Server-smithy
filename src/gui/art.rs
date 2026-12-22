//! Game pictures from Steam's public store images: downloaded once, kept in the data folder,
//! drawn when ready. Games without one get a plain tile.

use super::Bus;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;

enum Pic {
    Loading,
    Missing,
    Ready(TextureHandle),
}
#[derive(Default)]
pub struct Art {
    pics: HashMap<i64, Pic>,
    busy: usize,
}

pub fn decode(bytes: &[u8], max_w: u32) -> Option<ColorImage> {
    let im = image::load_from_memory(bytes).ok()?;
    let im = if im.width() > max_w { im.resize(max_w, u32::MAX, image::imageops::FilterType::Triangle) } else { im };
    let im = im.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw()))
}

impl Art {
    pub fn get(&mut self, bus: &Bus, ctx: &egui::Context, app: i64) -> Option<egui::TextureId> {
        if app <= 0 {
            return None;
        }
        match self.pics.get(&app) {
            Some(Pic::Ready(t)) => return Some(t.id()),
            Some(_) => return None,
            None => {}
        }
        if self.busy >= 6 {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
            return None;
        }
        self.busy += 1;
        self.pics.insert(app, Pic::Loading);
        let dir = bus.app.home.join("cache").join("art");
        let ctx = ctx.clone();
        bus.work(
            move || {
                let f = dir.join(format!("{}.jpg", app));
                if !f.is_file() {
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let tmp = dir.join(format!("{}.part", app));
                    crate::jars::http_get(&format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{}/header.jpg", app), &tmp)?;
                    std::fs::rename(&tmp, &f).map_err(|e| e.to_string())?;
                }
                let b = std::fs::read(&f).map_err(|e| e.to_string())?;
                decode(&b, 460).ok_or_else(|| {
                    let _ = std::fs::remove_file(&f);
                    "not a picture".to_string()
                })
            },
            move |g, r| {
                g.art.busy -= 1;
                let p = match r {
                    Ok(im) => Pic::Ready(ctx.load_texture(format!("art-{app}"), im, TextureOptions::LINEAR)),
                    Err(_) => Pic::Missing,
                };
                g.art.pics.insert(app, p);
            },
        );
        None
    }
}
