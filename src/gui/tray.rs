//! The icon next to the clock.

use crate::app::App;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

static QUIT: AtomicBool = AtomicBool::new(false);

pub struct Tray {
    icon: TrayIcon,
    text: String,
}
impl Tray {
    pub fn new(app: &Arc<App>) -> Option<Tray> {
        let im = image::load_from_memory(include_bytes!("../ui/logo.png")).ok()?.resize(32, 32, image::imageops::FilterType::Lanczos3).to_rgba8();
        let icon = Icon::from_rgba(im.to_vec(), im.width(), im.height()).ok()?;
        let menu = Menu::new();
        let open = MenuItem::new("Open Server Smithy", true, None);
        let quit = MenuItem::new("Stop all servers and exit", true, None);
        let _ = menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]);
        let (o, q) = (open.id().clone(), quit.id().clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == o {
                super::show();
            } else if e.id == q {
                QUIT.store(true, Relaxed);
                super::show();
            }
        }));
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| match e {
            TrayIconEvent::Click { button: MouseButton::Left, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => super::show(),
            _ => {}
        }));
        let t = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("Server Smithy").with_icon(icon).build();
        match t {
            Ok(icon) => Some(Tray { icon, text: String::new() }),
            Err(e) => {
                app.log(&format!("No tray icon: {}", e));
                None
            }
        }
    }
    pub fn tick(&mut self, app: &Arc<App>) {
        if QUIT.swap(false, Relaxed) {
            let a = app.clone();
            std::thread::spawn(move || crate::shutdown(&a));
        }
        let n = app.list().iter().filter(|s| s.is_running()).count();
        let t = match n { 0 => "Server Smithy".to_string(), 1 => "Server Smithy: 1 server running".into(), n => format!("Server Smithy: {} servers running", n) };
        if t != self.text {
            let _ = self.icon.set_tooltip(Some(&t));
            self.text = t;
        }
    }
}
