//! Appearance FX: how the shelf looks and moves, the background picture, and cover sources.
//! Values are stored in the settings table. The UI edits LibState.fx and saves on change.

use eframe::egui::{self, Color32, RichText, Rounding, Ui};

use crate::app::App;
use crate::db::Db;
use crate::media;
use crate::widgets::*;

/// Height of the strip under each poster (Play button and menu).
pub(crate) const FOOTER_H: f32 = 56.0;

/// Poster height for a poster width (portrait, a little taller than 2:3).
pub(crate) fn cover_h(fx: &Fx) -> f32 {
    (fx.poster_w * 1.45).round()
}

#[derive(Clone, PartialEq)]
pub(crate) struct Fx {
    pub glow: f32,        // 0..1 accent glow around hovered and selected posters
    pub poster_w: f32,    // poster width in pixels
    pub grid_gap: f32,    // space between posters
    pub animate: bool,    // pulsing LIVE badge and glow
    pub show_stats: bool, // time and sessions text on posters
    pub bg: Option<String>,
    pub dim: f32,         // background darkening 0..0.9
    pub sgdb_key: String, // SteamGridDB API key (optional)
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            glow: 0.7,
            poster_w: 200.0,
            grid_gap: 16.0,
            animate: true,
            show_stats: true,
            bg: None,
            dim: 0.45,
            sgdb_key: String::new(),
        }
    }
}

impl Fx {
    pub(crate) fn load(db: &Db) -> Fx {
        let d = Fx::default();
        let f = |k: &str, def: f32| db.get_setting(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(def);
        let b = |k: &str, def: bool| db.get_setting(k).map(|v| v == "1").unwrap_or(def);
        Fx {
            glow: f("fx_glow", d.glow).clamp(0.0, 1.0),
            poster_w: f("fx_poster", d.poster_w).clamp(150.0, 280.0),
            grid_gap: f("fx_gap", d.grid_gap).clamp(4.0, 40.0),
            animate: b("fx_anim", d.animate),
            show_stats: b("fx_stats", d.show_stats),
            bg: db.get_setting("fx_bg").filter(|s| !s.is_empty()),
            dim: f("fx_dim", d.dim).clamp(0.0, 0.9),
            sgdb_key: db.get_setting("fx_sgdb").unwrap_or_default(),
        }
    }

    pub(crate) fn save(&self, db: &Db) {
        let flag = |b: bool| if b { "1" } else { "0" };
        let _ = db.set_setting("fx_glow", &self.glow.to_string());
        let _ = db.set_setting("fx_poster", &self.poster_w.to_string());
        let _ = db.set_setting("fx_gap", &self.grid_gap.to_string());
        let _ = db.set_setting("fx_anim", flag(self.animate));
        let _ = db.set_setting("fx_stats", flag(self.show_stats));
        let _ = db.set_setting("fx_bg", self.bg.as_deref().unwrap_or(""));
        let _ = db.set_setting("fx_dim", &self.dim.to_string());
        let _ = db.set_setting("fx_sgdb", &self.sgdb_key);
    }

    fn look_arcade(&mut self) {
        self.glow = 0.9;
        self.poster_w = 214.0;
        self.grid_gap = 16.0;
        self.animate = true;
        self.show_stats = true;
        self.dim = 0.35;
    }

    fn look_hype(&mut self) {
        self.glow = 1.0;
        self.poster_w = 240.0;
        self.grid_gap = 14.0;
        self.animate = true;
        self.show_stats = true;
    }

    fn look_clean(&mut self) {
        self.glow = 0.3;
        self.poster_w = 196.0;
        self.grid_gap = 18.0;
        self.animate = false;
        self.show_stats = true;
    }

    fn look_minimal(&mut self) {
        self.glow = 0.0;
        self.poster_w = 176.0;
        self.grid_gap = 22.0;
        self.animate = false;
        self.show_stats = false;
    }
}

/// Draws the background picture into the same layer as the panels, before them, so the sidebar
/// and pages sit on top of it. The picture is loaded as a texture and cropped to fill the window
/// without stretching.
pub(crate) fn paint_background(ctx: &egui::Context, fx: &Fx, base: Color32) {
    let Some(path) = fx.bg.as_ref() else { return };
    let p = std::path::Path::new(path);
    if !p.exists() {
        return;
    }
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(screen, Rounding::ZERO, base);

    let loaded = ctx.try_load_texture(
        &media::uri(p),
        egui::TextureOptions::LINEAR,
        egui::load::SizeHint::default(),
    );
    match loaded {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            let img_w = texture.size.x.max(1.0);
            let img_h = texture.size.y.max(1.0);
            let img_a = img_w / img_h;
            let scr_a = screen.width() / screen.height().max(1.0);
            let uv = if img_a > scr_a {
                let vw = scr_a / img_a;
                let x = (1.0 - vw) / 2.0;
                egui::Rect::from_min_max(egui::pos2(x, 0.0), egui::pos2(x + vw, 1.0))
            } else {
                let vh = img_a / scr_a;
                let y = (1.0 - vh) / 2.0;
                egui::Rect::from_min_max(egui::pos2(0.0, y), egui::pos2(1.0, y + vh))
            };
            painter.image(texture.id, screen, uv, Color32::WHITE);
        }
        Ok(_) => ctx.request_repaint(),
        Err(_) => {}
    }
    painter.rect_filled(screen, Rounding::ZERO, Color32::from_black_alpha((fx.dim * 255.0) as u8));
}

impl App {
    pub(crate) fn fx_ready(&mut self) {
        if !self.lib.fx_loaded {
            self.lib.fx = Fx::load(&self.db);
            self.lib.fx_loaded = true;
        }
    }

    pub(crate) fn page_fx(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let before = self.lib.fx.clone();
        ui.add_space(14.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Gamer FX");
            ui.label(RichText::new("Shape how the shelf looks and moves. Changes apply instantly and are saved.").small().color(th.muted));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if chip(ui, &th, "Arcade", false) {
                    self.lib.fx.look_arcade();
                }
                if chip(ui, &th, "Hype", false) {
                    self.lib.fx.look_hype();
                }
                if chip(ui, &th, "Clean", false) {
                    self.lib.fx.look_clean();
                }
                if chip(ui, &th, "Minimal", false) {
                    self.lib.fx.look_minimal();
                }
            });
            ui.add_space(8.0);
            ui.add(egui::Slider::new(&mut self.lib.fx.glow, 0.0..=1.0).text("Accent glow"));
            ui.add(egui::Slider::new(&mut self.lib.fx.poster_w, 150.0..=280.0).text("Poster width"));
            ui.add(egui::Slider::new(&mut self.lib.fx.grid_gap, 4.0..=40.0).text("Space between posters"));
            ui.checkbox(&mut self.lib.fx.animate, "Animations (pulsing LIVE badge and glow)");
            ui.checkbox(&mut self.lib.fx.show_stats, "Show time and sessions on posters");
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Background picture");
            ui.label(RichText::new("Shown behind the whole app. Use darkening to keep text readable.").small().color(th.muted));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, &th, "Choose picture…") {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Choose a background picture")
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
                        .pick_file()
                    {
                        self.lib.fx.bg = Some(p.to_string_lossy().to_string());
                    }
                }
                if ui.button("Remove picture").clicked() {
                    self.lib.fx.bg = None;
                }
            });
            ui.add(egui::Slider::new(&mut self.lib.fx.dim, 0.0..=0.9).text("Darkening"));
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Cover sources");
            ui.label(
                RichText::new(
                    "Steam covers work automatically. Games outside Steam (for example Wuthering Waves from the Kuro launcher) use SteamGridDB: create a free account at steamgriddb.com, open your profile, copy the API key from the API section, and paste it here. The key stays on this PC.",
                )
                .small()
                .color(th.muted),
            );
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.lib.fx.sgdb_key)
                    .password(true)
                    .hint_text("SteamGridDB API key")
                    .desired_width(340.0),
            );
            let status = if self.lib.fx.sgdb_key.trim().is_empty() {
                "Not set: only Steam covers are available."
            } else {
                "Key saved: Find cover online tries Steam, then SteamGridDB."
            };
            ui.label(RichText::new(status).small().color(th.accent));
        });

        if self.lib.fx != before {
            self.lib.fx.save(&self.db);
        }
    }
}
