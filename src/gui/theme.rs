//! Colours, type and the small set of controls every screen is built from.

use eframe::egui::{self, *};

pub const SIDE: Color32 = Color32::from_rgb(9, 9, 11);
pub const BG: Color32 = Color32::from_rgb(14, 15, 17);
pub const CARD: Color32 = Color32::from_rgb(20, 21, 24);
pub const SEL: Color32 = Color32::from_rgb(29, 31, 35);
pub const BTN: Color32 = Color32::from_rgb(28, 30, 33);
pub const BTN_HOVER: Color32 = Color32::from_rgb(35, 37, 42);
pub const LINE: Color32 = Color32::from_rgb(34, 36, 40);
pub const LINE2: Color32 = Color32::from_rgb(48, 51, 57);
pub const LINE3: Color32 = Color32::from_rgb(91, 96, 104);
pub const TEXT: Color32 = Color32::from_rgb(230, 232, 235);
pub const DIM: Color32 = Color32::from_rgb(160, 166, 174);
pub const FAINT: Color32 = Color32::from_rgb(124, 130, 139);
pub const SILVER1: Color32 = Color32::from_rgb(238, 240, 242);
pub const SILVER2: Color32 = Color32::from_rgb(162, 168, 175);
pub const INK: Color32 = Color32::from_rgb(17, 18, 20);
pub const GOOD: Color32 = Color32::from_rgb(159, 215, 181);
pub const GREEN: Color32 = Color32::from_rgb(126, 224, 166);
pub const BAD: Color32 = Color32::from_rgb(255, 123, 123);
pub const WARN: Color32 = Color32::from_rgb(240, 179, 90);
pub const LINK: Color32 = Color32::from_rgb(156, 195, 255);

pub use egui_phosphor::regular as ic;

pub fn semi() -> FontFamily {
    FontFamily::Name("semi".into())
}
pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn install(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let mut add = |n: &str, d: &'static [u8]| {
        f.font_data.insert(n.into(), FontData::from_static(d).into());
    };
    add("petch", include_bytes!("../ui/fonts/ChakraPetch-Regular.ttf"));
    add("petch-semi", include_bytes!("../ui/fonts/ChakraPetch-SemiBold.ttf"));
    add("michroma", include_bytes!("../ui/fonts/Michroma-Regular.ttf"));
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    let rest: Vec<String> = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |n: &str| std::iter::once(n.to_string()).chain(rest.iter().cloned()).collect::<Vec<_>>();
    f.families.insert(semi(), with("petch-semi"));
    f.families.insert(display(), with("michroma"));
    f.families.insert(FontFamily::Proportional, with("petch"));
    ctx.set_fonts(f);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Heading, FontId::new(22.0, semi())),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        let sp = &mut s.spacing;
        sp.item_spacing = vec2(8.0, 6.0);
        sp.button_padding = vec2(13.0, 5.0);
        sp.interact_size = vec2(36.0, 30.0);
        sp.combo_height = 320.0;
        sp.menu_margin = Margin::same(6);
        sp.scroll = style::ScrollStyle::solid();
        sp.scroll.bar_width = 8.0;
        sp.scroll.bar_inner_margin = 4.0;
        sp.scroll.floating = true;
        s.interaction.tooltip_delay = 0.35;
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LINE2);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        v.extreme_bg_color = Color32::from_rgb(17, 18, 21);
        v.faint_bg_color = Color32::from_rgb(17, 18, 20);
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = LINK;
        v.selection.bg_fill = Color32::from_rgb(56, 62, 72);
        v.selection.stroke = Stroke::new(1.0, SILVER1);
        v.window_shadow = Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(150) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(130) };
        let set = |w: &mut style::WidgetVisuals, bg: Color32, line: Color32, fg: Color32| {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.bg_stroke = Stroke::new(1.0, line);
            w.fg_stroke = Stroke::new(1.0, fg);
            w.corner_radius = CornerRadius::same(5);
            w.expansion = 0.0;
        };
        set(&mut v.widgets.noninteractive, CARD, LINE, TEXT);
        set(&mut v.widgets.inactive, BTN, LINE2, TEXT);
        set(&mut v.widgets.hovered, BTN_HOVER, Color32::from_rgb(66, 70, 78), Color32::WHITE);
        set(&mut v.widgets.active, Color32::from_rgb(42, 45, 50), LINE3, Color32::WHITE);
        set(&mut v.widgets.open, BTN_HOVER, LINE3, Color32::WHITE);
    });
}

// ---------------------------------------------------------------- text
pub fn b(t: impl Into<String>) -> RichText {
    RichText::new(t).family(semi())
}
pub fn dim(t: impl Into<String>) -> RichText {
    RichText::new(t).color(DIM)
}
pub fn faint(t: impl Into<String>) -> RichText {
    RichText::new(t).color(FAINT)
}
pub fn small(t: impl Into<String>) -> RichText {
    RichText::new(t).color(DIM).size(13.0)
}
pub fn mono(t: impl Into<String>) -> RichText {
    RichText::new(t).monospace()
}
pub fn caps(ui: &mut Ui, t: &str) -> Response {
    ui.label(RichText::new(t.to_uppercase()).size(11.0).color(FAINT).extra_letter_spacing(1.5))
}
/// Wrapped helper text.
pub fn help(ui: &mut Ui, t: impl Into<String>) {
    ui.add(Label::new(small(t)).wrap());
}

// ---------------------------------------------------------------- buttons
fn gradient(ctx: &Context) -> TextureId {
    let id = Id::unique("silver-gradient");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t.id();
    }
    let n = 32;
    let px: Vec<Color32> = (0..n)
        .map(|i| {
            let k = i as f32 / (n - 1) as f32;
            let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
            Color32::from_rgb(m(SILVER1.r(), SILVER2.r()), m(SILVER1.g(), SILVER2.g()), m(SILVER1.b(), SILVER2.b()))
        })
        .collect();
    let t = ctx.load_texture("silver-gradient", ColorImage::new([1, n], px), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t.id()
}

/// The one important action on a screen.
pub fn silver(ui: &mut Ui, text: impl Into<String>) -> Response {
    let text: String = text.into();
    let g = ui.painter().layout_no_wrap(text.clone(), FontId::new(14.5, semi()), INK);
    let size = vec2(g.size().x + 30.0, 32.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &text));
    if ui.is_rect_visible(r) {
        let on = ui.is_enabled();
        let tint = if !on { Color32::from_gray(120) } else if resp.is_pointer_button_down_on() { Color32::from_gray(215) } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(238) };
        let shape = epaint::RectShape::filled(r, CornerRadius::same(5), tint).with_texture(gradient(ui.ctx()), Rect::from_min_max(pos2(0.0, 0.03), pos2(1.0, 0.97)));
        ui.painter().add(shape);
        if resp.has_focus() {
            ui.painter().rect_stroke(r.expand(2.0), CornerRadius::same(7), Stroke::new(1.5, LINK), StrokeKind::Outside);
        }
        ui.painter().galley(r.center() - g.size() / 2.0, g, INK);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn silver_if(ui: &mut Ui, on: bool, text: impl Into<String>) -> Response {
    ui.add_enabled_ui(on, |ui| silver(ui, text)).inner
}
pub fn btn(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(Button::new(text.into()).min_size(vec2(0.0, 32.0))).on_hover_cursor(CursorIcon::PointingHand)
}
pub fn btn_if(ui: &mut Ui, on: bool, text: impl Into<String>) -> Response {
    ui.add_enabled(on, Button::new(text.into()).min_size(vec2(0.0, 32.0)))
}
pub fn small_btn(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(Button::new(RichText::new(text).size(13.0)).min_size(vec2(0.0, 26.0)))
}
pub fn ghost(ui: &mut Ui, text: impl Into<String>) -> Response {
    let t: String = text.into();
    ui.add(Button::new(RichText::new(t).color(DIM)).fill(Color32::TRANSPARENT).frame_when_inactive(false))
}
pub fn danger(ui: &mut Ui, on: bool, text: impl Into<String>) -> Response {
    ui.add_enabled(on, Button::new(RichText::new(text).color(BAD)).min_size(vec2(0.0, 32.0)))
}
pub fn icon_btn(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    let r = ui.add(Button::new(RichText::new(icon).size(17.0)).min_size(vec2(32.0, 32.0)));
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    r.on_hover_text(tip)
}
pub fn link(ui: &mut Ui, text: &str, url: &str) {
    if ui.link(text).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
}

// ---------------------------------------------------------------- switch
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let v = *on;
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), v, label));
    if ui.is_rect_visible(r) {
        let k = ui.ctx().animate_bool_responsive(resp.id, v);
        let e = ui.is_enabled();
        let fade = |c: Color32| if e { c } else { c.gamma_multiply(0.45) };
        let track = lerp_color(Color32::from_rgb(42, 45, 50), Color32::from_rgb(214, 218, 222), k);
        ui.painter().rect(r, CornerRadius::same(10), fade(track), Stroke::new(1.0, fade(if resp.hovered() || resp.has_focus() { LINE3 } else { LINE2 })), StrokeKind::Inside);
        let x = egui::lerp(r.left() + 10.0..=r.right() - 10.0, k);
        ui.painter().circle_filled(pos2(x, r.center().y), 6.5, fade(lerp_color(Color32::from_rgb(143, 149, 156), INK, k)));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
fn lerp_color(a: Color32, b: Color32, k: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
/// Switch with its words beside it (clicking the words works too).
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    ui.horizontal(|ui| {
        let mut ch = switch(ui, on, label).changed();
        if ui.add(Label::new(label).sense(Sense::click())).clicked() {
            *on = !*on;
            ch = true;
        }
        ch
    })
    .inner
}

// ---------------------------------------------------------------- layout pieces
pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let r = Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE)).corner_radius(6).inner_margin(Margin::symmetric(18, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        f(ui)
    });
    ui.add_space(6.0);
    r.inner
}
pub fn title_card<R>(ui: &mut Ui, title: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    card(ui, |ui| {
        caps(ui, title);
        ui.add_space(4.0);
        f(ui)
    })
}
pub fn hr(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 9.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
}
/// "label : control" rows, aligned.
pub fn row<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui
        .horizontal_top(|ui| {
            let w = 150.0_f32.min(ui.available_width() * 0.35);
            ui.allocate_ui_with_layout(vec2(w, 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(vec2(w, 32.0));
                ui.add(Label::new(RichText::new(label).color(Color32::from_rgb(208, 212, 217))).wrap());
            });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                f(ui)
            })
            .inner
        })
        .inner;
    ui.add_space(4.0);
    r
}
/// Wrapping line of controls, vertically centred.
pub fn line<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.set_min_height(32.0);
        f(ui)
    })
    .inner
}
/// Things pushed to the right edge of a row. Added right to left.
pub fn right<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::right_to_left(Align::Center), f).inner
}
/// A setting: name and explanation on the left, its control on the right.
pub fn setting<R>(ui: &mut Ui, title: &str, desc: &str, code: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    let full = ui.available_width();
    let cw = 300.0_f32.min(full * 0.45);
    let top = ui.cursor().top();
    let r = ui
        .horizontal(|ui| {
            ui.set_min_height(44.0);
            ui.vertical(|ui| {
                ui.set_width((full - cw - 20.0).max(120.0));
                ui.add_space(7.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(Label::new(b(title)).wrap());
                if !desc.is_empty() {
                    ui.add(Label::new(small(desc)).wrap());
                }
                if !code.is_empty() {
                    ui.add(Label::new(mono(code).size(11.5).color(FAINT)).truncate());
                }
                ui.add_space(5.0);
            });
            right(ui, f)
        })
        .inner;
    let y = ui.cursor().top() - 3.0;
    if y > top {
        ui.painter().hline(ui.min_rect().x_range(), y, Stroke::new(1.0, LINE));
    }
    r
}
pub fn tag(ui: &mut Ui, t: &str, c: Color32) {
    Frame::new().fill(Color32::from_rgb(28, 30, 34)).stroke(Stroke::new(1.0, LINE2)).corner_radius(4).inner_margin(Margin::symmetric(7, 1)).show(ui, |ui| ui.label(RichText::new(t).size(12.0).color(c)));
}
pub fn empty(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    ui.add_space(46.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(icon).size(38.0).color(FAINT));
        ui.add_space(4.0);
        ui.label(b(title).size(16.0));
        ui.set_max_width(460.0);
        ui.add(Label::new(small(text)).wrap());
    });
    ui.add_space(20.0);
}
pub fn loading(ui: &mut Ui, t: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        ui.add(Spinner::new().color(DIM).size(22.0));
        ui.label(dim(t));
    });
}
/// Coloured note with an icon.
pub fn note(ui: &mut Ui, c: Color32, icon: &str, t: &str) {
    Frame::new().fill(c.gamma_multiply(0.09)).stroke(Stroke::new(1.0, c.gamma_multiply(0.35))).corner_radius(5).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(icon).color(c).size(16.0));
            ui.add(Label::new(RichText::new(t).size(13.5)).wrap());
        });
    });
}
pub fn status_color(st: &str) -> Color32 {
    match st {
        "running" => GREEN,
        "starting" | "stopping" | "installing" => WARN,
        "crashed" => BAD,
        _ => Color32::from_rgb(108, 114, 122),
    }
}
pub fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
/// Underlined tabs. Returns the clicked one.
pub fn tabs<'a>(ui: &mut Ui, items: &[(&'a str, &str, bool)], on: &str) -> Option<&'a str> {
    let mut hit = None;
    ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (k, l, dot) in items {
                let sel = *k == on;
                let g = ui.painter().layout_no_wrap(l.to_string(), if sel { FontId::new(14.5, semi()) } else { FontId::proportional(14.5) }, Color32::PLACEHOLDER);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 38.0), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, sel, *l));
                let c = if sel || resp.hovered() { Color32::WHITE } else { Color32::from_rgb(190, 195, 202) };
                ui.painter().galley(r.center() - g.size() / 2.0, g.clone(), c);
                if *dot {
                    ui.painter().circle_filled(pos2(r.center().x + g.size().x / 2.0 + 7.0, r.center().y - 5.0), 3.0, WARN);
                }
                if sel || resp.hovered() || resp.has_focus() {
                    ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(2.0, if sel { Color32::from_rgb(199, 203, 208) } else { LINE3 }));
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    hit = Some(*k);
                }
            }
        });
    });
    let r = ui.min_rect();
    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, LINE));
    hit
}
/// Small joined buttons where one is on.
pub fn segment(ui: &mut Ui, items: &[(&str, &str)], on: &mut String) -> bool {
    let mut ch = false;
    Frame::new().fill(CARD).stroke(Stroke::new(1.0, LINE2)).corner_radius(5).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (k, l) in items {
                let sel = on == k;
                let r = ui.add(Button::new(RichText::new(*l).size(13.5).color(if sel { Color32::WHITE } else { DIM })).fill(if sel { Color32::from_rgb(44, 47, 53) } else { Color32::TRANSPARENT }).stroke(Stroke::NONE).min_size(vec2(0.0, 26.0)));
                if r.clicked() && !sel {
                    *on = k.to_string();
                    ch = true;
                }
            }
        });
    });
    ch
}
/// Round badge with a server's first letter and a status dot.
pub fn avatar(ui: &mut Ui, name: &str, size: f32, status: Option<&str>, art: Option<TextureId>) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_avatar(ui, r, name, status, art);
}
pub fn paint_avatar(ui: &Ui, r: Rect, name: &str, status: Option<&str>, art: Option<TextureId>) {
    let size = r.width();
    let p = ui.painter();
    match art {
        Some(t) => {
            // The middle of the wide game picture.
            p.add(epaint::RectShape::filled(r, CornerRadius::same((size / 5.0) as u8), Color32::WHITE).with_texture(t, Rect::from_min_max(pos2(0.27, 0.0), pos2(0.73, 1.0))));
        }
        None => {
            p.add(epaint::RectShape::filled(r, CornerRadius::same((size / 5.0) as u8), Color32::WHITE).with_texture(gradient(ui.ctx()), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
            let c = name.trim().chars().next().unwrap_or('?').to_uppercase().to_string();
            p.text(r.center(), Align2::CENTER_CENTER, c, FontId::new(size * 0.46, semi()), Color32::from_rgb(38, 40, 44));
        }
    }
    if let Some(s) = status {
        let c = r.right_bottom() - vec2(3.0, 3.0);
        p.circle_filled(c, 6.0, SIDE);
        p.circle_filled(c, 4.0, status_color(s));
    }
}
pub fn input<'a>(t: &'a mut String, width: f32) -> TextEdit<'a> {
    TextEdit::singleline(t).desired_width(width).margin(Margin::symmetric(9, 7)).background_color(Color32::from_rgb(17, 18, 21))
}
pub fn area<'a>(t: &'a mut String, rows: usize) -> TextEdit<'a> {
    TextEdit::multiline(t).desired_width(f32::INFINITY).desired_rows(rows).margin(Margin::symmetric(9, 7)).background_color(Color32::from_rgb(12, 13, 14))
}
pub fn combo(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, width: f32, cur: &mut String, items: &[(String, String)]) -> bool {
    let shown = items.iter().find(|(k, _)| k == cur).map(|(_, l)| l.clone()).unwrap_or_else(|| cur.clone());
    let mut ch = false;
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 32.0;
        ComboBox::from_id_salt(id).width(width).truncate().selected_text(shown).show_ui(ui, |ui| {
            ui.spacing_mut().interact_size.y = 26.0;
            for (k, l) in items {
                if ui.selectable_label(k == cur, l).clicked() && k != cur {
                    *cur = k.clone();
                    ch = true;
                }
            }
        });
    });
    ch
}
pub fn pairs(l: &[(&str, &str)]) -> Vec<(String, String)> {
    l.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

// ---------------------------------------------------------------- words
pub fn ago(t: i64) -> String {
    if t <= 0 {
        return "never".into();
    }
    let d = (crate::util::now_secs() - t).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        _ => format!("{} day{} ago", d / 86400, if d < 172800 { "" } else { "s" }),
    }
}
pub fn dur(s: i64) -> String {
    let s = s.max(0);
    if s >= 86400 { format!("{}d {}h", s / 86400, s % 86400 / 3600) } else if s >= 3600 { format!("{}h {}m", s / 3600, s % 3600 / 60) } else { format!("{}m", s / 60) }
}
pub fn gb(mb: i64) -> String {
    if mb % 1024 == 0 { format!("{} GB", mb / 1024) } else { format!("{:.1} GB", mb as f64 / 1024.0) }
}
