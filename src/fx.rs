//! Discord-inspired customization engine: Nitro gradient themes, user profile & status,
//! display density, card surfaces, poster proportions, and custom backdrops.

use eframe::egui::{self, pos2, Color32, RichText, Rounding, Stroke, Ui};
use std::path::PathBuf;

use crate::app::App;
use crate::db::Db;
use crate::media;
use crate::theme::{mix, Theme};
use crate::widgets::{card, chip, section_title};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BgStyle {
    None,
    Aurora,
    CyberGrid,
    Starfield,
    Wallpaper,
    NitroGradient,
}

impl BgStyle {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Aurora,
            2 => Self::CyberGrid,
            3 => Self::Starfield,
            4 => Self::Wallpaper,
            5 => Self::NitroGradient,
            _ => Self::None,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Aurora => 1,
            Self::CyberGrid => 2,
            Self::Starfield => 3,
            Self::Wallpaper => 4,
            Self::NitroGradient => 5,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NitroPreset {
    BlurpleDusk,
    CrimsonDark,
    MintApple,
    SunsetNeon,
    MidnightOled,
    CottonCandy,
}

impl NitroPreset {
    pub const ALL: &'static [(Self, &'static str, Color32, Color32)] = &[
        (Self::BlurpleDusk, "Blurple Dusk", Color32::from_rgb(88, 101, 242), Color32::from_rgb(24, 20, 48)),
        (Self::CrimsonDark, "Crimson Dark", Color32::from_rgb(220, 38, 38), Color32::from_rgb(38, 12, 20)),
        (Self::MintApple, "Mint Apple", Color32::from_rgb(16, 185, 129), Color32::from_rgb(10, 36, 30)),
        (Self::SunsetNeon, "Sunset Neon", Color32::from_rgb(249, 115, 22), Color32::from_rgb(46, 16, 52)),
        (Self::MidnightOled, "Midnight OLED", Color32::from_rgb(56, 189, 248), Color32::from_rgb(6, 8, 14)),
        (Self::CottonCandy, "Cotton Candy", Color32::from_rgb(236, 72, 153), Color32::from_rgb(36, 24, 66)),
    ];

    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::CrimsonDark,
            2 => Self::MintApple,
            3 => Self::SunsetNeon,
            4 => Self::MidnightOled,
            5 => Self::CottonCandy,
            _ => Self::BlurpleDusk,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::BlurpleDusk => 0,
            Self::CrimsonDark => 1,
            Self::MintApple => 2,
            Self::SunsetNeon => 3,
            Self::MidnightOled => 4,
            Self::CottonCandy => 5,
        }
    }
    pub fn colors(self) -> (Color32, Color32) {
        Self::ALL.iter().find(|(p, _, _, _)| *p == self).map(|(_, _, a, b)| (*a, *b)).unwrap()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UserStatus {
    Online,
    Idle,
    Dnd,
    Invisible,
}

impl UserStatus {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Idle,
            2 => Self::Dnd,
            3 => Self::Invisible,
            _ => Self::Online,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Online => 0,
            Self::Idle => 1,
            Self::Dnd => 2,
            Self::Invisible => 3,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Idle => "Idle",
            Self::Dnd => "Do Not Disturb",
            Self::Invisible => "Invisible",
        }
    }
    pub fn color(self) -> Color32 {
        match self {
            Self::Online => Color32::from_rgb(35, 165, 90),
            Self::Idle => Color32::from_rgb(240, 178, 50),
            Self::Dnd => Color32::from_rgb(242, 63, 67),
            Self::Invisible => Color32::from_rgb(128, 132, 142),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AvatarRing {
    None,
    Nitro,
    Cyber,
    Gold,
}

impl AvatarRing {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Nitro,
            2 => Self::Cyber,
            3 => Self::Gold,
            _ => Self::None,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Nitro => 1,
            Self::Cyber => 2,
            Self::Gold => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Compact,
    Cozy,
    Spacious,
}

impl Density {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Compact,
            2 => Self::Spacious,
            _ => Self::Cozy,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Compact => 0,
            Self::Cozy => 1,
            Self::Spacious => 2,
        }
    }
    pub fn gap_boost(self) -> f32 {
        match self {
            Self::Compact => -4.0,
            Self::Cozy => 0.0,
            Self::Spacious => 6.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardSurface {
    Solid,
    Glass,
    Minimal,
}

impl CardSurface {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Glass,
            2 => Self::Minimal,
            _ => Self::Solid,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Solid => 0,
            Self::Glass => 1,
            Self::Minimal => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PosterAspect {
    Portrait,
    Square,
    Wide,
}

impl PosterAspect {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Square,
            2 => Self::Wide,
            _ => Self::Portrait,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Portrait => 0,
            Self::Square => 1,
            Self::Wide => 2,
        }
    }
    pub fn height_for(self, width: f32) -> f32 {
        match self {
            Self::Portrait => (width * 1.45).round(),
            Self::Square => width.round(),
            Self::Wide => (width * 0.58).round(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PosterInfo {
    Full,
    Compact,
    PureArt,
}

impl PosterInfo {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Compact,
            2 => Self::PureArt,
            _ => Self::Full,
        }
    }
    pub fn as_u32(self) -> u32 {
        match self {
            Self::Full => 0,
            Self::Compact => 1,
            Self::PureArt => 2,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Fx {
    pub loaded: bool,
    pub bg: Option<PathBuf>,
    pub bg_style: BgStyle,
    pub nitro_preset: NitroPreset,
    pub bg_dim: f32,
    pub card_surface: CardSurface,
    pub poster_aspect: PosterAspect,
    pub poster_info: PosterInfo,
    pub density: Density,
    pub card_round: f32,
    pub poster_w: f32,
    pub grid_gap: f32,
    pub chameleon: bool,
    pub animate: bool,
    pub auto_cover: bool,
    pub sgdb_key: String,
    pub profile_name: String,
    pub custom_status: String,
    pub user_status: UserStatus,
    pub avatar_ring: AvatarRing,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            loaded: false,
            bg: None,
            bg_style: BgStyle::None,
            nitro_preset: NitroPreset::BlurpleDusk,
            bg_dim: 0.72,
            card_surface: CardSurface::Solid,
            poster_aspect: PosterAspect::Portrait,
            poster_info: PosterInfo::Full,
            density: Density::Cozy,
            card_round: 12.0,
            poster_w: 186.0,
            grid_gap: 14.0,
            chameleon: true,
            animate: true,
            auto_cover: true,
            sgdb_key: String::new(),
            profile_name: "Player One".to_string(),
            custom_status: "Tracking sessions".to_string(),
            user_status: UserStatus::Online,
            avatar_ring: AvatarRing::Nitro,
        }
    }
}

impl Fx {
    pub fn load(db: &Db, data_dir: &std::path::Path) -> Self {
        let mut fx = Self { loaded: true, ..Self::default() };
        let bg_p = media::media_dir(data_dir).join("backdrop.jpg");
        if bg_p.exists() {
            fx.bg = Some(bg_p);
        }
        fx.bg_style = BgStyle::from_u32(db.get_setting("fx_bg_style").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.nitro_preset = NitroPreset::from_u32(db.get_setting("fx_nitro").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.bg_dim = db.get_setting("fx_bg_dim").and_then(|v| v.parse().ok()).unwrap_or(0.72);
        fx.card_surface = CardSurface::from_u32(db.get_setting("fx_card_surface").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.poster_aspect = PosterAspect::from_u32(db.get_setting("fx_poster_aspect").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.poster_info = PosterInfo::from_u32(db.get_setting("fx_poster_info").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.density = Density::from_u32(db.get_setting("fx_density").and_then(|v| v.parse().ok()).unwrap_or(1));
        fx.card_round = db.get_setting("fx_card_round").and_then(|v| v.parse().ok()).unwrap_or(12.0);
        fx.poster_w = db.get_setting("fx_poster_w").and_then(|v| v.parse().ok()).unwrap_or(186.0);
        fx.grid_gap = db.get_setting("fx_grid_gap").and_then(|v| v.parse().ok()).unwrap_or(14.0);
        fx.chameleon = db.get_setting("fx_chameleon").map(|v| v == "1").unwrap_or(true);
        fx.animate = db.get_setting("fx_animate").map(|v| v == "1").unwrap_or(true);
        fx.auto_cover = db.get_setting("fx_auto_cover").map(|v| v == "1").unwrap_or(true);
        fx.sgdb_key = db.get_setting("sgdb_key").unwrap_or_default();
        if let Some(n) = db.get_setting("fx_profile_name") {
            if !n.trim().is_empty() {
                fx.profile_name = n;
            }
        }
        if let Some(s) = db.get_setting("fx_custom_status") {
            fx.custom_status = s;
        }
        fx.user_status = UserStatus::from_u32(db.get_setting("fx_user_status").and_then(|v| v.parse().ok()).unwrap_or(0));
        fx.avatar_ring = AvatarRing::from_u32(db.get_setting("fx_avatar_ring").and_then(|v| v.parse().ok()).unwrap_or(1));
        fx
    }

    pub fn save(&self, db: &Db) {
        let _ = db.set_setting("fx_bg_style", &self.bg_style.as_u32().to_string());
        let _ = db.set_setting("fx_nitro", &self.nitro_preset.as_u32().to_string());
        let _ = db.set_setting("fx_bg_dim", &format!("{:.2}", self.bg_dim));
        let _ = db.set_setting("fx_card_surface", &self.card_surface.as_u32().to_string());
        let _ = db.set_setting("fx_poster_aspect", &self.poster_aspect.as_u32().to_string());
        let _ = db.set_setting("fx_poster_info", &self.poster_info.as_u32().to_string());
        let _ = db.set_setting("fx_density", &self.density.as_u32().to_string());
        let _ = db.set_setting("fx_card_round", &format!("{:.0}", self.card_round));
        let _ = db.set_setting("fx_poster_w", &format!("{:.0}", self.poster_w));
        let _ = db.set_setting("fx_grid_gap", &format!("{:.0}", self.grid_gap));
        let _ = db.set_setting("fx_chameleon", if self.chameleon { "1" } else { "0" });
        let _ = db.set_setting("fx_animate", if self.animate { "1" } else { "0" });
        let _ = db.set_setting("fx_auto_cover", if self.auto_cover { "1" } else { "0" });
        let _ = db.set_setting("sgdb_key", self.sgdb_key.trim());
        let _ = db.set_setting("fx_profile_name", self.profile_name.trim());
        let _ = db.set_setting("fx_custom_status", self.custom_status.trim());
        let _ = db.set_setting("fx_user_status", &self.user_status.as_u32().to_string());
        let _ = db.set_setting("fx_avatar_ring", &self.avatar_ring.as_u32().to_string());
    }
}

pub fn has_custom_backdrop(fx: &Fx) -> bool {
    fx.bg_style != BgStyle::None
}

pub fn paint_background(ctx: &egui::Context, fx: &Fx, th: &Theme, gaming_throttle: bool) {
    if fx.bg_style == BgStyle::None {
        return;
    }
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(rect, Rounding::ZERO, th.bg);

    let t = if fx.animate && !gaming_throttle {
        ctx.request_repaint_after(std::time::Duration::from_millis(90));
        ctx.input(|i| i.time) as f32
    } else {
        12.0
    };

    match fx.bg_style {
        BgStyle::None => {}
        BgStyle::NitroGradient => {
            let (c_primary, c_deep) = fx.nitro_preset.colors();
            painter.rect_filled(rect, Rounding::ZERO, mix(th.bg, c_deep, 0.75));
            let c1 = pos2(rect.left() + rect.width() * 0.22, rect.top() + rect.height() * 0.18);
            let c2 = pos2(rect.right() - rect.width() * 0.18, rect.bottom() - rect.height() * 0.18);
            paint_soft_orb(&painter, c1, rect.width() * 0.46, c_primary, 36);
            paint_soft_orb(&painter, c2, rect.width() * 0.40, mix(c_primary, th.game, 0.45), 26);
        }
        BgStyle::Wallpaper => {
            if let Some(p) = &fx.bg {
                let uri = media::uri(p);
                let dim = Color32::from_black_alpha((fx.bg_dim.clamp(0.0, 0.95) * 255.0) as u8);
                let bg_ui = egui::Ui::new(
                    ctx.clone(),
                    egui::LayerId::background(),
                    egui::Id::new("bg_wp"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::Image::from_uri(uri).fit_to_exact_size(rect.size()).paint_at(&bg_ui, rect);
                bg_ui.painter().rect_filled(rect, Rounding::ZERO, dim);
            }
        }
        BgStyle::Aurora => {
            let c1 = pos2(rect.left() + rect.width() * (0.28 + 0.08 * (t * 0.25).sin()), rect.top() + rect.height() * 0.25);
            let c2 = pos2(rect.left() + rect.width() * (0.75 + 0.07 * (t * 0.2).cos()), rect.top() + rect.height() * 0.72);
            paint_soft_orb(&painter, c1, rect.width() * 0.38, th.accent, 28);
            paint_soft_orb(&painter, c2, rect.width() * 0.34, th.game, 24);
        }
        BgStyle::CyberGrid => {
            let step = 42.0_f32;
            let shift = (t * 8.0) % step;
            let line_col = Color32::from_rgba_unmultiplied(th.accent.r(), th.accent.g(), th.accent.b(), 18);
            let mut x = rect.left() + shift;
            while x < rect.right() {
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0_f32, line_col));
                x += step;
            }
            let mut y = rect.top() + shift;
            while y < rect.bottom() {
                painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0_f32, line_col));
                y += step;
            }
        }
        BgStyle::Starfield => {
            for i in 0..48u32 {
                let fx_x = ((i.wrapping_mul(73) % 100) as f32 / 100.0) * rect.width();
                let fy_y = (((i.wrapping_mul(137) % 100) as f32 / 100.0) * rect.height() + t * (4.0 + (i % 5) as f32 * 1.5)) % rect.height().max(1.0);
                let alpha = 45 + ((i * 19 + (t * 20.0) as u32) % 90) as u8;
                painter.circle_filled(
                    pos2(rect.left() + fx_x, rect.top() + fy_y),
                    if i % 4 == 0 { 1.8 } else { 1.1 },
                    Color32::from_rgba_unmultiplied(th.text.r(), th.text.g(), th.text.b(), alpha),
                );
            }
        }
    }
}

fn paint_soft_orb(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32, max_alpha: u8) {
    for step in (1..=8).rev() {
        let frac = step as f32 / 8.0;
        let a = (max_alpha as f32 * (1.0 - frac * 0.85)) as u8;
        painter.circle_filled(
            center,
            radius * frac,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a),
        );
    }
}

impl App {
    pub(crate) fn fx_ready(&mut self) {
        if !self.lib.fx.loaded {
            self.lib.fx = Fx::load(&self.db, &self.data_dir);
        }
    }

    pub(crate) fn page_fx(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let before = self.lib.fx.clone();

        // 1. Discord-Style User Profile & Rich Presence Card
        card(ui, &th, |ui| {
            section_title(ui, &th, "Gamer Profile & Discord-Style Rich Presence");
            ui.label(
                RichText::new("Customize your sidebar profile card, status badge, avatar ring, and custom status.")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Display Name").small().color(th.muted));
                ui.add(egui::TextEdit::singleline(&mut self.lib.fx.profile_name).desired_width(170.0));
                ui.label(RichText::new("Custom Status").small().color(th.muted));
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.fx.custom_status)
                        .desired_width(230.0)
                        .hint_text("e.g. Grinding Silksong"),
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Status:").small().strong().color(th.text));
                for st in [UserStatus::Online, UserStatus::Idle, UserStatus::Dnd, UserStatus::Invisible] {
                    if chip(ui, &th, st.label(), self.lib.fx.user_status == st) {
                        self.lib.fx.user_status = st;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Avatar Decoration:").small().strong().color(th.text));
                for (ring, label) in [
                    (AvatarRing::None, "None"),
                    (AvatarRing::Nitro, "Nitro Gradient"),
                    (AvatarRing::Cyber, "Cyber Cyan"),
                    (AvatarRing::Gold, "Gold Crown"),
                ] {
                    if chip(ui, &th, label, self.lib.fx.avatar_ring == ring) {
                        self.lib.fx.avatar_ring = ring;
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 2. Discord Nitro-Inspired Backdrop & Mood Themes
        card(ui, &th, |ui| {
            section_title(ui, &th, "Backdrop & Nitro Mood Gradients");
            ui.horizontal_wrapped(|ui| {
                for (st, label) in [
                    (BgStyle::None, "Solid Theme"),
                    (BgStyle::NitroGradient, "Nitro Gradient"),
                    (BgStyle::Aurora, "Ambient Glow"),
                    (BgStyle::CyberGrid, "Subtle Grid"),
                    (BgStyle::Starfield, "Starfield"),
                    (BgStyle::Wallpaper, "Custom Wallpaper"),
                ] {
                    if chip(ui, &th, label, self.lib.fx.bg_style == st) {
                        self.lib.fx.bg_style = st;
                    }
                }
            });
            if self.lib.fx.bg_style == BgStyle::NitroGradient {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for &(preset, name, _, _) in NitroPreset::ALL {
                        if chip(ui, &th, name, self.lib.fx.nitro_preset == preset) {
                            self.lib.fx.nitro_preset = preset;
                        }
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose wallpaper image…").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Choose background image")
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                        .pick_file()
                    {
                        let out = media::media_dir(&self.data_dir).join("backdrop.jpg");
                        if media::save_optimized_jpeg(&p, &out, 1920, 1080, 84).is_ok() {
                            ui.ctx().forget_image(&media::uri(&out));
                            self.lib.fx.bg = Some(out);
                            self.lib.fx.bg_style = BgStyle::Wallpaper;
                            self.toast("Wallpaper applied");
                        }
                    }
                }
                if self.lib.fx.bg.is_some() && ui.button("Clear wallpaper").clicked() {
                    if let Some(p) = self.lib.fx.bg.take() {
                        let _ = std::fs::remove_file(p);
                    }
                    if self.lib.fx.bg_style == BgStyle::Wallpaper {
                        self.lib.fx.bg_style = BgStyle::None;
                    }
                }
            });
            if self.lib.fx.bg_style == BgStyle::Wallpaper {
                ui.add(egui::Slider::new(&mut self.lib.fx.bg_dim, 0.1..=0.92).text("Wallpaper dim overlay"));
            }
        });
        ui.add_space(10.0);

        // 3. Library Layout, Density & Card Styling
        card(ui, &th, |ui| {
            section_title(ui, &th, "Library Layout, Density & Card Geometry");
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Display Density:").small().strong().color(th.text));
                for (d, label) in [(Density::Compact, "Compact"), (Density::Cozy, "Cozy"), (Density::Spacious, "Spacious")] {
                    if chip(ui, &th, label, self.lib.fx.density == d) {
                        self.lib.fx.density = d;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Poster Aspect:").small().strong().color(th.text));
                for (asp, label) in [
                    (PosterAspect::Portrait, "Portrait (2:3)"),
                    (PosterAspect::Square, "Square (1:1)"),
                    (PosterAspect::Wide, "Wide (16:9)"),
                ] {
                    if chip(ui, &th, label, self.lib.fx.poster_aspect == asp) {
                        self.lib.fx.poster_aspect = asp;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Overlay Info:").small().strong().color(th.text));
                for (info, label) in [
                    (PosterInfo::Full, "Full Metadata"),
                    (PosterInfo::Compact, "Title Only"),
                    (PosterInfo::PureArt, "Pure Art"),
                ] {
                    if chip(ui, &th, label, self.lib.fx.poster_info == info) {
                        self.lib.fx.poster_info = info;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Card Surface:").small().strong().color(th.text));
                for (surf, label) in [
                    (CardSurface::Solid, "Solid"),
                    (CardSurface::Glass, "Translucent Glass"),
                    (CardSurface::Minimal, "Minimal Border"),
                ] {
                    if chip(ui, &th, label, self.lib.fx.card_surface == surf) {
                        self.lib.fx.card_surface = surf;
                    }
                }
            });
            ui.add_space(8.0);
            ui.add(egui::Slider::new(&mut self.lib.fx.poster_w, 145.0..=270.0).text("Poster width (px)"));
            ui.add(egui::Slider::new(&mut self.lib.fx.grid_gap, 8.0..=24.0).text("Grid spacing (px)"));
            ui.add(egui::Slider::new(&mut self.lib.fx.card_round, 2.0..=22.0).text("Card corner radius (px)"));
            ui.checkbox(&mut self.lib.fx.chameleon, "Chameleon Accents (tint selected game hero from cover art)");
            ui.checkbox(&mut self.lib.fx.animate, "Live status pulse & ambient motion");
        });
        ui.add_space(10.0);

        // 4. Automatic Cover Art & SteamGridDB
        card(ui, &th, |ui| {
            section_title(ui, &th, "Automatic Cover Art & SteamGridDB");
            ui.checkbox(&mut self.lib.fx.auto_cover, "Auto-fetch vertical cover art automatically whenever a new game is launched or added");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Automatically pulls official vertical covers from Epic Games Store, Wikipedia Key Art, Steam Store CDN, and SteamGridDB (optional API key below).")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.fx.sgdb_key)
                        .password(true)
                        .desired_width(280.0)
                        .hint_text("Optional SteamGridDB API key…"),
                );
                if !self.lib.fx.sgdb_key.is_empty() && ui.button("Clear").clicked() {
                    self.lib.fx.sgdb_key.clear();
                }
                if ui.button("🔄 Re-fetch all game covers").clicked() {
                    self.refetch_all_game_covers(ui.ctx());
                }
            });
        });

        if self.lib.fx != before {
            self.lib.fx.save(&self.db);
        }
    }
}