//! Customization engine: Nitro gradient moods, Discord-style profile & rich presence,
//! layered animated backdrops, display density, card surfaces, and live layout previews.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Margin, Pos2, Rect,
    RichText, Rounding, Sense, Shape, Stroke, Ui,
};
use std::path::PathBuf;

use crate::app::App;
use crate::db::Db;
use crate::media;
use crate::theme::{contrast, lighten, mix, with_alpha, Theme};
use crate::widgets::{
    badge_pill, card, card_well, icon_button, paint_icon, secondary_button, section_header,
    segmented_control, toggle_row, Icon,
};

fn fid(th: &Theme, size: f32) -> FontId {
    FontId::proportional((size * th.font_scale).max(8.5))
}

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
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::None, "Solid"),
        (Self::NitroGradient, "Nitro"),
        (Self::Aurora, "Aurora"),
        (Self::CyberGrid, "Grid"),
        (Self::Starfield, "Starfield"),
        (Self::Wallpaper, "Wallpaper"),
    ];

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
        Self::ALL
            .iter()
            .find(|(p, _, _, _)| *p == self)
            .map(|(_, _, a, b)| (*a, *b))
            .unwrap_or((Color32::from_rgb(88, 101, 242), Color32::from_rgb(24, 20, 48)))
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
    pub const ALL: &'static [Self] = &[Self::Online, Self::Idle, Self::Dnd, Self::Invisible];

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
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Idle => "Idle",
            Self::Dnd => "DND",
            Self::Invisible => "Hidden",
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
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::None, "None"),
        (Self::Nitro, "Nitro"),
        (Self::Cyber, "Cyber"),
        (Self::Gold, "Gold"),
    ];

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
    pub const ITEMS: &'static [(Self, &'static str)] = &[
        (Self::Compact, "Compact"),
        (Self::Cozy, "Cozy"),
        (Self::Spacious, "Spacious"),
    ];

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
    pub const ITEMS: &'static [(Self, &'static str)] = &[
        (Self::Solid, "Solid"),
        (Self::Glass, "Glass"),
        (Self::Minimal, "Minimal"),
    ];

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
    pub const ITEMS: &'static [(Self, &'static str)] = &[
        (Self::Portrait, "2:3"),
        (Self::Square, "1:1"),
        (Self::Wide, "16:9"),
    ];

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
    pub const ITEMS: &'static [(Self, &'static str)] = &[
        (Self::Full, "Full"),
        (Self::Compact, "Title"),
        (Self::PureArt, "Art"),
    ];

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
    pub bg_intensity: f32,
    pub bg_vignette: f32,
    pub bg_speed: f32,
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
            bg_intensity: 1.0,
            bg_vignette: 0.36,
            bg_speed: 1.0,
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
        let get_u32 = |k: &str, d: u32| db.get_setting(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        let get_f32 = |k: &str, d: f32| db.get_setting(k).and_then(|v| v.parse().ok()).unwrap_or(d);

        fx.bg_style = BgStyle::from_u32(get_u32("fx_bg_style", 0));
        fx.nitro_preset = NitroPreset::from_u32(get_u32("fx_nitro", 0));
        fx.bg_dim = get_f32("fx_bg_dim", 0.72).clamp(0.05, 0.95);
        fx.bg_intensity = get_f32("fx_bg_intensity", 1.0).clamp(0.2, 1.6);
        fx.bg_vignette = get_f32("fx_bg_vignette", 0.36).clamp(0.0, 0.85);
        fx.bg_speed = get_f32("fx_bg_speed", 1.0).clamp(0.2, 2.5);
        fx.card_surface = CardSurface::from_u32(get_u32("fx_card_surface", 0));
        fx.poster_aspect = PosterAspect::from_u32(get_u32("fx_poster_aspect", 0));
        fx.poster_info = PosterInfo::from_u32(get_u32("fx_poster_info", 0));
        fx.density = Density::from_u32(get_u32("fx_density", 1));
        fx.card_round = get_f32("fx_card_round", 12.0).clamp(0.0, 24.0);
        fx.poster_w = get_f32("fx_poster_w", 186.0).clamp(135.0, 280.0);
        fx.grid_gap = get_f32("fx_grid_gap", 14.0).clamp(6.0, 28.0);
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
        fx.user_status = UserStatus::from_u32(get_u32("fx_user_status", 0));
        fx.avatar_ring = AvatarRing::from_u32(get_u32("fx_avatar_ring", 1));
        fx
    }

    pub fn save(&self, db: &Db) {
        let _ = db.set_setting("fx_bg_style", &self.bg_style.as_u32().to_string());
        let _ = db.set_setting("fx_nitro", &self.nitro_preset.as_u32().to_string());
        let _ = db.set_setting("fx_bg_dim", &format!("{:.2}", self.bg_dim));
        let _ = db.set_setting("fx_bg_intensity", &format!("{:.2}", self.bg_intensity));
        let _ = db.set_setting("fx_bg_vignette", &format!("{:.2}", self.bg_vignette));
        let _ = db.set_setting("fx_bg_speed", &format!("{:.2}", self.bg_speed));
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

// ---------------------------------------------------------------- shared painted helpers

#[allow(dead_code)]
pub fn paint_avatar_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    ring: AvatarRing,
    time: f32,
    animate: bool,
) {
    let phase = if animate { time * 0.9 } else { 0.0 };
    match ring {
        AvatarRing::None => {}
        AvatarRing::Nitro => {
            let c1 = Color32::from_rgb(168, 85, 247);
            let c2 = Color32::from_rgb(56, 189, 248);
            let c3 = Color32::from_rgb(236, 72, 153);
            let segs = 24usize;
            for i in 0..segs {
                let a0 = phase + i as f32 * std::f32::consts::TAU / segs as f32;
                let a1 = phase + (i + 1) as f32 * std::f32::consts::TAU / segs as f32 + 0.04;
                let u = i as f32 / segs as f32;
                let col = if u < 0.33 {
                    mix(c1, c2, u / 0.33)
                } else if u < 0.66 {
                    mix(c2, c3, (u - 0.33) / 0.33)
                } else {
                    mix(c3, c1, (u - 0.66) / 0.34)
                };
                paint_arc(painter, center, radius, a0, a1, Stroke::new(2.4_f32, col));
            }
            painter.circle_stroke(center, radius + 1.8, Stroke::new(1.5_f32, with_alpha(c1, 0.22)));
        }
        AvatarRing::Cyber => {
            let cyan = Color32::from_rgb(56, 189, 248);
            painter.circle_stroke(center, radius, Stroke::new(1.5_f32, with_alpha(cyan, 0.35)));
            for i in 0..3 {
                let a0 = phase * 0.8 + i as f32 * (std::f32::consts::TAU / 3.0);
                paint_arc(painter, center, radius, a0, a0 + 1.35, Stroke::new(2.6_f32, cyan));
            }
            painter.circle_stroke(center, radius + 2.0, Stroke::new(1.0_f32, with_alpha(cyan, 0.25)));
        }
        AvatarRing::Gold => {
            let gold = Color32::from_rgb(250, 204, 21);
            let deep = Color32::from_rgb(217, 119, 6);
            painter.circle_stroke(center, radius, Stroke::new(2.2_f32, gold));
            painter.circle_stroke(center, radius + 2.2, Stroke::new(1.0_f32, with_alpha(deep, 0.65)));
            if animate {
                let glint = phase * 0.7;
                paint_arc(painter, center, radius, glint, glint + 0.7, Stroke::new(2.8_f32, Color32::from_rgb(255, 251, 220)));
            }
        }
    }
}

#[allow(dead_code)]
pub fn paint_status_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    status: UserStatus,
    cutout_bg: Color32,
) {
    painter.circle_filled(center, radius + 1.8, cutout_bg);
    match status {
        UserStatus::Online => {
            painter.circle_filled(center, radius, status.color());
        }
        UserStatus::Idle => {
            painter.circle_filled(center, radius, status.color());
            painter.circle_filled(pos2(center.x - radius * 0.34, center.y - radius * 0.32), radius * 0.68, cutout_bg);
        }
        UserStatus::Dnd => {
            painter.circle_filled(center, radius, status.color());
            let bar = Rect::from_center_size(center, vec2(radius * 1.25, (radius * 0.42).max(1.5)));
            painter.rect_filled(bar, Rounding::same(2.0), Color32::WHITE);
        }
        UserStatus::Invisible => {
            painter.circle_stroke(center, (radius - 1.0).max(1.5), Stroke::new(2.0_f32, status.color()));
        }
    }
}

fn paint_arc(painter: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, stroke: Stroke) {
    let steps = (((a1 - a0).abs() * r) / 2.2).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

fn paint_soft_orb(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, max_alpha: f32) {
    let bands = 14usize;
    for step in (1..=bands).rev() {
        let frac = step as f32 / bands as f32;
        let falloff = (1.0 - frac).powf(2.15) * 0.9 + (1.0 - frac) * 0.1;
        let a = (max_alpha * falloff / (bands as f32 * 0.24)).clamp(0.0, 255.0) as u8;
        if a > 0 {
            painter.circle_filled(
                center,
                radius * frac,
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a),
            );
        }
    }
}

fn paint_vignette(painter: &egui::Painter, rect: Rect, strength: f32, is_light: bool) {
    if strength <= 0.01 {
        return;
    }
    let tint = if is_light { Color32::from_rgb(20, 24, 38) } else { Color32::BLACK };
    let bands = 8usize;
    let max_depth_x = rect.width() * 0.16;
    let max_depth_y = rect.height() * 0.18;
    for i in 0..bands {
        let t = 1.0 - i as f32 / bands as f32;
        let alpha = (strength * 0.22 * t * t).clamp(0.0, 0.45);
        let col = with_alpha(tint, alpha);
        let dx = max_depth_x * (i + 1) as f32 / bands as f32;
        let dy = max_depth_y * (i + 1) as f32 / bands as f32;
        painter.rect_filled(Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + dy)), Rounding::ZERO, col);
        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - dy), rect.right_bottom()), Rounding::ZERO, col);
        painter.rect_filled(Rect::from_min_max(rect.left_top(), pos2(rect.left() + dx, rect.bottom())), Rounding::ZERO, col);
        painter.rect_filled(Rect::from_min_max(pos2(rect.right() - dx, rect.top()), rect.right_bottom()), Rounding::ZERO, col);
    }
}

fn paint_effect_layer(
    painter: &egui::Painter,
    rect: Rect,
    style: BgStyle,
    nitro: NitroPreset,
    th: &Theme,
    t: f32,
    intensity: f32,
    vignette: f32,
    mini: bool,
) {
    let is_light = th.is_light();
    let gain = intensity.clamp(0.2, 1.6);

    match style {
        BgStyle::None => {
            painter.rect_filled(rect, Rounding::ZERO, th.bg);
        }
        BgStyle::NitroGradient => {
            let (c_primary, c_deep) = nitro.colors();
            let base = if is_light { mix(th.bg, c_primary, 0.10) } else { mix(th.bg, c_deep, 0.78) };
            painter.rect_filled(rect, Rounding::ZERO, base);

            let drift_x = if mini { 0.0 } else { (t * 0.18).sin() * 0.045 };
            let drift_y = if mini { 0.0 } else { (t * 0.14).cos() * 0.04 };
            let c1 = pos2(rect.left() + rect.width() * (0.20 + drift_x), rect.top() + rect.height() * (0.18 + drift_y));
            let c2 = pos2(rect.right() - rect.width() * (0.18 - drift_x), rect.bottom() - rect.height() * (0.20 - drift_y));
            let c3 = pos2(rect.center().x, rect.center().y + rect.height() * 0.12);

            let a_main = (if is_light { 34.0 } else { 52.0 }) * gain;
            paint_soft_orb(painter, c1, rect.width() * 0.56, c_primary, a_main);
            paint_soft_orb(painter, c2, rect.width() * 0.48, mix(c_primary, th.accent_alt, 0.55), a_main * 0.80);
            paint_soft_orb(painter, c3, rect.width() * 0.34, mix(c_deep, th.game, 0.35), a_main * 0.45);
        }
        BgStyle::Aurora => {
            painter.rect_filled(rect, Rounding::ZERO, th.bg);
            let a_main = (if is_light { 30.0 } else { 44.0 }) * gain;
            let p1 = pos2(rect.left() + rect.width() * (0.26 + 0.09 * (t * 0.24).sin()), rect.top() + rect.height() * (0.26 + 0.06 * (t * 0.19).cos()));
            let p2 = pos2(rect.left() + rect.width() * (0.76 + 0.08 * (t * 0.20).cos()), rect.top() + rect.height() * (0.70 + 0.07 * (t * 0.22).sin()));
            let p3 = pos2(rect.left() + rect.width() * (0.52 + 0.10 * (t * 0.15).sin()), rect.top() + rect.height() * (0.45 + 0.08 * (t * 0.17).cos()));
            paint_soft_orb(painter, p1, rect.width() * 0.44, th.accent, a_main);
            paint_soft_orb(painter, p2, rect.width() * 0.40, th.game, a_main * 0.88);
            paint_soft_orb(painter, p3, rect.width() * 0.30, th.accent_alt, a_main * 0.55);
        }
        BgStyle::CyberGrid => {
            painter.rect_filled(rect, Rounding::ZERO, th.bg);
            let step = if mini { 12.0_f32 } else { 36.0_f32 };
            let major = step * if mini { 2.0 } else { 4.0 };
            let shift = if mini { 0.0 } else { (t * 10.0) % major };
            let minor_alpha = ((if is_light { 0.08 } else { 0.07 }) * gain).clamp(0.02, 0.25);
            let major_alpha = ((if is_light { 0.15 } else { 0.14 }) * gain).clamp(0.04, 0.38);
            let c_minor = with_alpha(th.accent, minor_alpha);
            let c_major = with_alpha(th.accent, major_alpha);

            if !mini {
                paint_soft_orb(
                    painter,
                    pos2(rect.center().x, rect.top() + rect.height() * 0.12),
                    rect.width() * 0.45,
                    th.accent,
                    20.0 * gain,
                );
            }

            let mut x = rect.left() + (shift % step) - step;
            let mut xi = 0usize;
            while x < rect.right() + step {
                let is_maj = xi % if mini { 2 } else { 4 } == 0;
                painter.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(if is_maj { 1.1_f32 } else { 0.7_f32 }, if is_maj { c_major } else { c_minor }),
                );
                x += step;
                xi += 1;
            }
            let mut y = rect.top() + (shift % step) - step;
            let mut yi = 0usize;
            while y < rect.bottom() + step {
                let is_maj = yi % if mini { 2 } else { 4 } == 0;
                painter.line_segment(
                    [pos2(rect.left(), y), pos2(rect.right(), y)],
                    Stroke::new(if is_maj { 1.1_f32 } else { 0.7_f32 }, if is_maj { c_major } else { c_minor }),
                );
                y += step;
                yi += 1;
            }

            if !mini {
                let dot_col = with_alpha(lighten(th.accent, 0.25), (0.26 * gain).clamp(0.06, 0.55));
                let mut mx = rect.left() + shift - major;
                while mx < rect.right() + major {
                    let mut my = rect.top() + shift - major;
                    while my < rect.bottom() + major {
                        painter.circle_filled(pos2(mx, my), 1.7, dot_col);
                        my += major;
                    }
                    mx += major;
                }
            }
        }
        BgStyle::Starfield => {
            painter.rect_filled(rect, Rounding::ZERO, th.bg);
            let star_base = if is_light { th.accent } else { th.text };
            let count = if mini { 18u32 } else { 78u32 };
            let w = rect.width().max(1.0);
            let h = rect.height().max(1.0);
            for i in 0..count {
                let near = i % 3 == 0;
                let h1 = i.wrapping_mul(2_654_435_761);
                let h2 = i.wrapping_mul(1_597_334_677);
                let nx = (h1 % 1000) as f32 / 1000.0;
                let ny = (h2 % 1000) as f32 / 1000.0;
                let speed = if mini { 0.0 } else if near { 11.0 } else { 4.2 };
                let x = rect.left() + nx * w;
                let y = rect.top() + (ny * h + t * speed) % h;
                let twinkle = (t * (1.2 + (i % 5) as f32 * 0.45) + i as f32).sin() * 0.5 + 0.5;
                let alpha = ((if near { 0.25 + twinkle * 0.45 } else { 0.14 + twinkle * 0.22 }) * gain).clamp(0.05, 0.88);
                let tint = if near && i % 9 == 0 {
                    mix(star_base, th.accent, 0.55)
                } else if near && i % 6 == 0 {
                    mix(star_base, th.game, 0.45)
                } else {
                    star_base
                };
                let rad = if mini {
                    if near { 1.3 } else { 0.9 }
                } else if near {
                    1.9
                } else {
                    1.1
                };
                if near && !mini {
                    painter.circle_filled(pos2(x, y), rad * 2.4, with_alpha(tint, alpha * 0.22));
                }
                painter.circle_filled(pos2(x, y), rad, with_alpha(tint, alpha));
            }
        }
        BgStyle::Wallpaper => {
            painter.rect_filled(rect, Rounding::ZERO, th.bg);
            if mini {
                let c1 = pos2(rect.left() + rect.width() * 0.30, rect.top() + rect.height() * 0.40);
                let c2 = pos2(rect.right() - rect.width() * 0.24, rect.bottom() - rect.height() * 0.35);
                paint_soft_orb(painter, c1, rect.width() * 0.45, mix(th.accent, th.game, 0.3), 40.0);
                paint_soft_orb(painter, c2, rect.width() * 0.40, th.accent_alt, 30.0);
                // Minimal mountain/photo horizon glyph
                let base_y = rect.bottom();
                let pts = vec![
                    pos2(rect.left(), base_y),
                    pos2(rect.left() + rect.width() * 0.28, rect.top() + rect.height() * 0.48),
                    pos2(rect.left() + rect.width() * 0.52, rect.top() + rect.height() * 0.72),
                    pos2(rect.left() + rect.width() * 0.74, rect.top() + rect.height() * 0.42),
                    pos2(rect.right(), base_y),
                ];
                painter.add(Shape::convex_polygon(pts, with_alpha(th.card, 0.65), Stroke::NONE));
            }
        }
    }

    if !mini {
        paint_vignette(painter, rect, vignette, is_light);
    }
}

pub fn paint_background(ctx: &egui::Context, fx: &Fx, th: &Theme, gaming_throttle: bool) {
    if fx.bg_style == BgStyle::None {
        return;
    }
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());

    let animate = fx.animate && !gaming_throttle && !th.reduce_motion;
    let t = if animate {
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
        (ctx.input(|i| i.time) as f32) * fx.bg_speed
    } else {
        12.0
    };

    if fx.bg_style == BgStyle::Wallpaper {
        painter.rect_filled(rect, Rounding::ZERO, th.bg);
        if let Some(p) = &fx.bg {
            let uri = media::uri(p);
            let dim_tint = if th.is_light() { th.bg } else { Color32::BLACK };
            let dim = with_alpha(dim_tint, fx.bg_dim.clamp(0.05, 0.95));
            let bg_ui = egui::Ui::new(
                ctx.clone(),
                egui::LayerId::background(),
                Id::new("bg_wp"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::Image::from_uri(uri).fit_to_exact_size(rect.size()).paint_at(&bg_ui, rect);
            bg_ui.painter().rect_filled(rect, Rounding::ZERO, dim);
            paint_vignette(bg_ui.painter(), rect, fx.bg_vignette, th.is_light());
        } else {
            paint_vignette(&painter, rect, fx.bg_vignette, th.is_light());
        }
        return;
    }

    paint_effect_layer(&painter, rect, fx.bg_style, fx.nitro_preset, th, t, fx.bg_intensity, fx.bg_vignette, false);
}

// ---------------------------------------------------------------- appearance studio FX panel

impl App {
    pub(crate) fn fx_ready(&mut self) {
        if !self.lib.fx.loaded {
            self.lib.fx = Fx::load(&self.db, &self.data_dir);
        }
    }

    pub(crate) fn page_fx(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();
        let before = self.lib.fx.clone();
        let time = ui.input(|i| i.time) as f32;
        let animate_ui = self.lib.fx.animate && !th.reduce_motion;

        let mut pick_wallpaper = false;
        let mut clear_wallpaper = false;
        let mut reset_layout = false;
        let mut refetch_covers = false;

        // 1. Profile & Rich Presence Studio (with live Discord-style preview card)
        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &th, "Profile & rich presence", "Displayed in the bottom sidebar card while you track");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    badge_pill(ui, &th, self.lib.fx.user_status.label(), self.lib.fx.user_status.color());
                });
            });
            ui.add_space(10.0);

            let wide = ui.available_width() >= 680.0;
            if wide {
                ui.columns(2, |cols| {
                    profile_controls(&mut cols[0], &th, &mut self.lib.fx, time, animate_ui);
                    profile_preview(&mut cols[1], &th, &self.lib.fx, time, animate_ui);
                });
            } else {
                profile_controls(ui, &th, &mut self.lib.fx, time, animate_ui);
                ui.add_space(8.0);
                profile_preview(ui, &th, &self.lib.fx, time, animate_ui);
            }
        });
        ui.add_space(th.gap());

        // 2. Backdrop Studio (live painted thumbnails + Nitro swatches + tuning sliders)
        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &th, "Backdrop & mood", "Layered backgrounds auto-throttle while a game is running");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.lib.fx.bg_style != BgStyle::None {
                        badge_pill(ui, &th, "Auto-throttle active", th.accent_alt);
                    }
                });
            });
            ui.add_space(10.0);

            // Live miniature backdrop style picker tiles
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for &(st, label) in BgStyle::ALL {
                    let selected = self.lib.fx.bg_style == st;
                    let (rect, resp) = ui.allocate_exact_size(vec2(106.0, 62.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let r = Rounding::same((th.control_rounding() * 0.85).max(5.0));

                    // Thumbnail canvas clipped to tile
                    let inner = rect.shrink(1.5);
                    let tp = ui.painter_at(inner);
                    paint_effect_layer(&tp, inner, st, self.lib.fx.nitro_preset, &th, time * 0.4, 1.0, 0.0, true);

                    // Bottom label scrim for legible text on every theme
                    let scrim = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 22.0), inner.right_bottom());
                    let scrim_col = if th.is_light() { with_alpha(th.card, 0.86) } else { with_alpha(Color32::BLACK, 0.62) };
                    tp.rect_filled(scrim, Rounding::ZERO, scrim_col);
                    tp.text(
                        pos2(scrim.left() + 8.0, scrim.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        fid(&th, 11.0),
                        if selected { th.accent } else { th.text },
                    );
                    if selected {
                        paint_icon(&tp, pos2(scrim.right() - 12.0, scrim.center().y), 11.0, Icon::Check, th.accent, 2.0);
                    }

                    let op = ui.painter();
                    if selected && th.glow_strength > 0.1 {
                        op.rect_stroke(rect.expand(1.5), r, Stroke::new(1.5_f32, th.glow(th.accent, 0.34)));
                    }
                    op.rect_stroke(
                        rect,
                        r,
                        Stroke::new(
                            if selected { 2.0_f32 } else if resp.hovered() { 1.4_f32 } else { 1.0_f32 },
                            if selected { th.accent } else if resp.hovered() { th.border_strong() } else { th.border() },
                        ),
                    );
                    if resp.clicked() {
                        self.lib.fx.bg_style = st;
                    }
                }
            });

            if self.lib.fx.bg_style == BgStyle::NitroGradient {
                ui.add_space(10.0);
                ui.label(RichText::new("NITRO MOOD PALETTE").font(fid(&th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for &(preset, name, c_prim, c_deep) in NitroPreset::ALL {
                        let selected = self.lib.fx.nitro_preset == preset;
                        let (rect, resp) = ui.allocate_exact_size(vec2(148.0, 34.0), Sense::click());
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        let r = Rounding::same(99.0);
                        let pp = ui.painter();
                        pp.rect_filled(rect, r, mix(th.cell(), c_deep, if th.is_light() { 0.16 } else { 0.65 }));

                        // Dual-tone gradient orb swatch
                        let sw_c = pos2(rect.left() + 17.0, rect.center().y);
                        pp.circle_filled(sw_c, 9.5, c_deep);
                        paint_soft_orb(pp, pos2(sw_c.x - 2.5, sw_c.y - 2.5), 11.0, c_prim, 255.0);
                        pp.circle_stroke(sw_c, 9.5, Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.28)));

                        let text_col = if selected { th.text } else { mix(th.text, th.muted, 0.35) };
                        pp.text(pos2(rect.left() + 33.0, rect.center().y), Align2::LEFT_CENTER, name, fid(&th, 11.5), text_col);
                        if selected {
                            paint_icon(pp, pos2(rect.right() - 14.0, rect.center().y), 11.0, Icon::Check, c_prim, 2.0);
                        }
                        pp.rect_stroke(
                            rect,
                            r,
                            Stroke::new(
                                if selected { 1.8_f32 } else { 1.0_f32 },
                                if selected { c_prim } else if resp.hovered() { with_alpha(c_prim, 0.6) } else { th.border() },
                            ),
                        );
                        if resp.clicked() {
                            self.lib.fx.nitro_preset = preset;
                        }
                    }
                });
            }

            if self.lib.fx.bg_style == BgStyle::Wallpaper || self.lib.fx.bg.is_some() {
                ui.add_space(10.0);
                card_well(ui, &th, 10.0, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(ref p) = self.lib.fx.bg {
                            let (thumb, _) = ui.allocate_exact_size(vec2(72.0, 42.0), Sense::hover());
                            let img_ui = ui.new_child(egui::UiBuilder::new().max_rect(thumb));
                            egui::Image::from_uri(media::uri(p))
                                .rounding(Rounding::same(5.0))
                                .fit_to_exact_size(thumb.size())
                                .paint_at(&img_ui, thumb);
                            ui.painter().rect_stroke(thumb, Rounding::same(5.0), Stroke::new(1.0_f32, th.border_strong()));
                        }
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if self.lib.fx.bg.is_some() { "Custom wallpaper loaded" } else { "No wallpaper image selected" })
                                    .font(fid(&th, 12.0))
                                    .strong()
                                    .color(th.text),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if icon_button(ui, &th, Some(Icon::Folder), "Choose image...", false) {
                                    pick_wallpaper = true;
                                }
                                if self.lib.fx.bg.is_some() && icon_button(ui, &th, Some(Icon::Trash), "Remove", false) {
                                    clear_wallpaper = true;
                                }
                            });
                        });
                    });
                });
            } else {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if icon_button(ui, &th, Some(Icon::Folder), "Import custom wallpaper...", false) {
                        pick_wallpaper = true;
                    }
                });
            }

            if self.lib.fx.bg_style != BgStyle::None {
                ui.add_space(10.0);
                ui.columns(2, |sc| {
                    if self.lib.fx.bg_style == BgStyle::Wallpaper {
                        sc[0].add(egui::Slider::new(&mut self.lib.fx.bg_dim, 0.05..=0.95).text("Wallpaper dim").step_by(0.01));
                    } else {
                        sc[0].add(egui::Slider::new(&mut self.lib.fx.bg_intensity, 0.2..=1.6).text("Effect intensity").step_by(0.02));
                    }
                    sc[1].add(egui::Slider::new(&mut self.lib.fx.bg_vignette, 0.0..=0.85).text("Edge vignette").step_by(0.01));
                });
                if matches!(self.lib.fx.bg_style, BgStyle::Aurora | BgStyle::CyberGrid | BgStyle::Starfield | BgStyle::NitroGradient) {
                    ui.add_space(4.0);
                    ui.add(egui::Slider::new(&mut self.lib.fx.bg_speed, 0.2..=2.5).text("Motion speed").suffix("x").step_by(0.05));
                }
            }
        });
        ui.add_space(th.gap());

        // 3. Library Layout, Density & Card Geometry (with live mockup preview)
        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &th, "Library layout & poster geometry", "Tune how game posters and cards behave in your library");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, &th, Some(Icon::Reset), "Reset layout", false) {
                        reset_layout = true;
                    }
                });
            });
            ui.add_space(10.0);

            let wide = ui.available_width() >= 660.0;
            if wide {
                ui.columns(2, |cols| {
                    layout_controls(&mut cols[0], &th, &mut self.lib.fx);
                    poster_geometry_preview(&mut cols[1], &th, &self.lib.fx);
                });
            } else {
                layout_controls(ui, &th, &mut self.lib.fx);
                ui.add_space(8.0);
                poster_geometry_preview(ui, &th, &self.lib.fx);
            }
        });
        ui.add_space(th.gap());

        // 4. Automatic Cover Art & SteamGridDB
        card(ui, &th, |ui| {
            let has_key = !self.lib.fx.sgdb_key.trim().is_empty();
            ui.horizontal(|ui| {
                section_header(ui, &th, "Automatic cover art & SteamGridDB", "Fetches official vertical posters from Epic, Wikipedia, Steam & SteamGridDB");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    badge_pill(
                        ui,
                        &th,
                        if has_key { "SteamGridDB Key Active" } else { "Public Sources" },
                        if has_key { th.success() } else { th.muted },
                    );
                });
            });
            ui.add_space(8.0);
            toggle_row(
                ui,
                &th,
                "Auto-fetch game cover art",
                "Automatically download posters when a new game is launched or added",
                &mut self.lib.fx.auto_cover,
            );
            ui.add_space(8.0);

            let show_key_id = Id::new("fx_show_sgdb_key");
            let mut show_key: bool = ctx.data(|d| d.get_temp(show_key_id)).unwrap_or(false);

            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.fx.sgdb_key)
                        .password(!show_key)
                        .desired_width(270.0)
                        .hint_text("Optional SteamGridDB API key..."),
                );
                if icon_button(ui, &th, Some(Icon::Eye), if show_key { "Hide" } else { "Show" }, show_key) {
                    show_key = !show_key;
                    ctx.data_mut(|d| d.insert_temp(show_key_id, show_key));
                }
                if has_key && secondary_button(ui, &th, "Clear") {
                    self.lib.fx.sgdb_key.clear();
                }
                if icon_button(ui, &th, Some(Icon::Reset), "Re-fetch all covers", false) {
                    refetch_covers = true;
                }
            });
        });

        // Side effects executed cleanly outside closures
        if pick_wallpaper {
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Choose background image")
                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                .pick_file()
            {
                let out = media::media_dir(&self.data_dir).join("backdrop.jpg");
                // Resizing a large picture takes a while, so it runs in the background.
                self.lib.fx.bg = Some(out.clone());
                self.lib.fx.bg_style = BgStyle::Wallpaper;
                let src = p.clone();
                let dst = out.clone();
                crate::library::spawn_job(&mut self.lib, &ctx, "backdrop", 0, move || {
                    media::save_optimized_jpeg(&src, &dst, 1920, 1080, 84).map(|_| "ok".to_string())
                });
                self.toast("Applying wallpaper…");
            }
        }
        if clear_wallpaper {
            if let Some(p) = self.lib.fx.bg.take() {
                ctx.forget_image(&media::uri(&p));
                let _ = std::fs::remove_file(p);
            }
            if self.lib.fx.bg_style == BgStyle::Wallpaper {
                self.lib.fx.bg_style = BgStyle::None;
            }
            self.toast("Wallpaper removed");
        }
        if reset_layout {
            let def = Fx::default();
            self.lib.fx.density = def.density;
            self.lib.fx.poster_aspect = def.poster_aspect;
            self.lib.fx.poster_info = def.poster_info;
            self.lib.fx.card_surface = def.card_surface;
            self.lib.fx.poster_w = def.poster_w;
            self.lib.fx.grid_gap = def.grid_gap;
            self.lib.fx.card_round = def.card_round;
            self.lib.fx.chameleon = def.chameleon;
            self.toast("Library layout reset to defaults");
        }
        if refetch_covers {
            self.refetch_all_game_covers(&ctx);
        }

        if self.lib.fx != before {
            self.lib.fx.save(&self.db);
        }
    }
}

// ---------------------------------------------------------------- sub-panels

fn profile_controls(ui: &mut Ui, th: &Theme, fx: &mut Fx, time: f32, animate: bool) {
    ui.label(RichText::new("DISPLAY NAME").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    ui.add(egui::TextEdit::singleline(&mut fx.profile_name).desired_width(ui.available_width().min(320.0)).hint_text("Your gamer tag"));
    ui.add_space(8.0);

    ui.label(RichText::new("CUSTOM STATUS").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    ui.add(egui::TextEdit::singleline(&mut fx.custom_status).desired_width(ui.available_width().min(320.0)).hint_text("e.g. Grinding Silksong"));
    ui.add_space(10.0);

    ui.label(RichText::new("PRESENCE STATUS").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for &st in UserStatus::ALL {
            let sel = fx.user_status == st;
            let font = fid(th, 11.5);
            let gal = ui.painter().layout_no_wrap(st.short_label().to_string(), font, th.text);
            let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 30.0, 26.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(st.label());
            let r = Rounding::same(99.0);
            let bg = if sel { with_alpha(st.color(), if th.is_light() { 0.16 } else { 0.22 }) } else if resp.hovered() { th.hover_fill() } else { th.cell() };
            let p = ui.painter();
            p.rect_filled(rect, r, bg);
            p.rect_stroke(rect, r, Stroke::new(1.0_f32, if sel { st.color() } else { th.border() }));
            paint_status_badge(p, pos2(rect.left() + 13.0, rect.center().y), 4.8, st, bg);
            p.galley(pos2(rect.left() + 23.0, rect.center().y - gal.size().y * 0.5), gal, if sel { th.text } else { th.muted });
            if resp.clicked() {
                fx.user_status = st;
            }
        }
    });
    ui.add_space(10.0);

    ui.label(RichText::new("AVATAR RING").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for &(ring, label) in AvatarRing::ALL {
            let sel = fx.avatar_ring == ring;
            let font = fid(th, 11.5);
            let gal = ui.painter().layout_no_wrap(label.to_string(), font, th.text);
            let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 36.0, 30.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let r = Rounding::same(99.0);
            let bg = if sel { th.active_fill() } else if resp.hovered() { th.hover_fill() } else { th.cell() };
            let p = ui.painter();
            p.rect_filled(rect, r, bg);
            p.rect_stroke(rect, r, Stroke::new(1.0_f32, if sel { th.accent } else { th.border() }));
            let ac = pos2(rect.left() + 15.0, rect.center().y);
            p.circle_filled(ac, 7.0, mix(th.accent, th.card, 0.45));
            paint_avatar_ring(p, ac, 9.0, ring, time, animate);
            p.galley(pos2(rect.left() + 29.0, rect.center().y - gal.size().y * 0.5), gal, if sel { th.text } else { th.muted });
            if resp.clicked() {
                fx.avatar_ring = ring;
            }
        }
    });
}

fn profile_preview(ui: &mut Ui, th: &Theme, fx: &Fx, time: f32, animate: bool) {
    ui.label(RichText::new("LIVE SIDEBAR PREVIEW").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(4.0);

    let (banner_c0, banner_c1) = if fx.bg_style == BgStyle::NitroGradient {
        fx.nitro_preset.colors()
    } else {
        (th.accent, mix(th.accent_alt, th.game, 0.4))
    };

    card_well(ui, th, 0.0, |ui| {
        // Mini Nitro/accent banner strip
        let (br, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let bp = ui.painter_at(br);
        bp.rect_filled(br, Rounding { nw: th.control_rounding(), ne: th.control_rounding(), sw: 0.0, se: 0.0 }, banner_c1);
        paint_soft_orb(&bp, pos2(br.left() + br.width() * 0.25, br.center().y), br.width() * 0.48, banner_c0, 210.0);
        paint_soft_orb(&bp, pos2(br.right() - br.width() * 0.20, br.bottom()), br.width() * 0.36, th.game, 110.0);

        ui.add_space(4.0);
        egui::Frame::none().inner_margin(Margin::symmetric(14.0, 10.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (av_rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                let center = av_rect.center();
                let av_fill = mix(th.accent, th.card, 0.22);
                ui.painter().circle_filled(center, 20.5, av_fill);
                paint_avatar_ring(ui.painter(), center, 23.0, fx.avatar_ring, time, animate);
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    crate::library::initials(&fx.profile_name),
                    fid(th, 15.0),
                    contrast(av_fill),
                );
                paint_status_badge(ui.painter(), av_rect.right_bottom() - vec2(9.0, 9.0), 6.2, fx.user_status, th.cell());

                ui.add_space(4.0);
                ui.vertical(|ui| {
                    let display_name = if fx.profile_name.trim().is_empty() { "Player One" } else { fx.profile_name.trim() };
                    ui.add(egui::Label::new(RichText::new(display_name).font(fid(th, 15.0)).strong().color(th.text)).truncate());
                    let status_line = if !fx.custom_status.trim().is_empty() {
                        fx.custom_status.trim().to_string()
                    } else {
                        fx.user_status.label().to_string()
                    };
                    ui.add(egui::Label::new(RichText::new(status_line).font(fid(th, 12.0)).color(th.muted)).truncate());
                    ui.add_space(2.0);
                    badge_pill(ui, th, "Playing demo session", th.success());
                });
            });
        });
    });

    if animate {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }
}

fn layout_controls(ui: &mut Ui, th: &Theme, fx: &mut Fx) {
    ui.label(RichText::new("DISPLAY DENSITY").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    if let Some(d) = segmented_control(ui, th, "fx_density_seg", Density::ITEMS, fx.density) {
        fx.density = d;
    }
    ui.add_space(8.0);

    ui.label(RichText::new("POSTER ASPECT").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    if let Some(a) = segmented_control(ui, th, "fx_aspect_seg", PosterAspect::ITEMS, fx.poster_aspect) {
        fx.poster_aspect = a;
    }
    ui.add_space(8.0);

    ui.label(RichText::new("OVERLAY INFO").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    if let Some(i) = segmented_control(ui, th, "fx_info_seg", PosterInfo::ITEMS, fx.poster_info) {
        fx.poster_info = i;
    }
    ui.add_space(8.0);

    ui.label(RichText::new("CARD SURFACE").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
    if let Some(s) = segmented_control(ui, th, "fx_surface_seg", CardSurface::ITEMS, fx.card_surface) {
        fx.card_surface = s;
    }
    ui.add_space(10.0);

    ui.add(egui::Slider::new(&mut fx.poster_w, 145.0..=270.0).text("Poster width").suffix(" px"));
    ui.add(egui::Slider::new(&mut fx.grid_gap, 8.0..=24.0).text("Grid spacing").suffix(" px"));
    ui.add(egui::Slider::new(&mut fx.card_round, 2.0..=22.0).text("Card corner radius").suffix(" px"));
    ui.add_space(6.0);
    toggle_row(ui, th, "Chameleon accents", "Tint the selected game hero using its cover art", &mut fx.chameleon);
    ui.add_space(2.0);
    toggle_row(ui, th, "Ambient motion & pulse", "Smooth animations, status rings, and backdrop drift", &mut fx.animate);
}

fn poster_geometry_preview(ui: &mut Ui, th: &Theme, fx: &Fx) {
    ui.label(RichText::new("LIVE LIBRARY PREVIEW").font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(4.0);

    let (canvas, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
    let cr = Rounding::same(th.control_rounding());
    let p = ui.painter_at(canvas);
    p.rect_filled(canvas, cr, th.bg);
    if fx.bg_style != BgStyle::None {
        paint_effect_layer(&p, canvas, fx.bg_style, fx.nitro_preset, th, 8.0, 0.75, 0.0, true);
    }
    p.rect_stroke(canvas, cr, Stroke::new(1.0_f32, with_alpha(th.border(), 0.9)));

    // Scale card geometry cleanly to fit preview box while reflecting real ratios
    let scale = 0.56_f32;
    let pw = (fx.poster_w * scale).clamp(64.0, (canvas.width() - 40.0) * 0.44);
    let ph = fx.poster_aspect.height_for(pw).clamp(48.0, canvas.height() - 56.0);
    let gap = ((fx.grid_gap + fx.density.gap_boost()).max(4.0) * scale).clamp(4.0, 20.0);
    let card_r = Rounding::same((fx.card_round * scale).clamp(1.0, 14.0));
    let info_h = match fx.poster_info {
        PosterInfo::Full => 32.0,
        PosterInfo::Compact => 20.0,
        PosterInfo::PureArt => 0.0,
    };

    let total_w = pw * 2.0 + gap;
    let total_h = ph + info_h;
    let start_x = canvas.center().x - total_w * 0.5;
    let start_y = canvas.center().y - total_h * 0.5;

    let demos = [
        ("Cyberpunk", "42h 15m", if fx.chameleon { th.game } else { th.accent }, true),
        ("Silksong", "18h 40m", th.accent_alt, false),
    ];

    for (i, (title, dur, tint, active)) in demos.iter().enumerate() {
        let pos = pos2(start_x + i as f32 * (pw + gap), start_y);
        let card_rect = Rect::from_min_size(pos, vec2(pw, total_h));
        let art_rect = Rect::from_min_size(pos, vec2(pw, ph));

        let (fill, stroke) = match fx.card_surface {
            CardSurface::Solid => (th.card, Stroke::new(1.0_f32, if *active { *tint } else { th.border() })),
            CardSurface::Glass => (with_alpha(th.card, 0.70), Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.22))),
            CardSurface::Minimal => (Color32::TRANSPARENT, Stroke::new(1.0_f32, if *active { *tint } else { with_alpha(th.border(), 0.55) })),
        };
        if *active && th.glow_strength > 0.1 {
            p.rect_stroke(card_rect.expand(1.5), card_r, Stroke::new(1.5_f32, th.glow(*tint, 0.30)));
        }
        p.rect_filled(card_rect, card_r, fill);

        let art_r = if info_h > 0.0 {
            Rounding { nw: card_r.nw, ne: card_r.ne, sw: 0.0, se: 0.0 }
        } else {
            card_r
        };
        let ap = ui.painter_at(art_rect);
        ap.rect_filled(art_rect, art_r, mix(th.card, *tint, 0.35));
        paint_soft_orb(&ap, art_rect.center() - vec2(pw * 0.15, ph * 0.15), pw * 0.85, *tint, 175.0);
        paint_icon(&ap, art_rect.center(), (pw * 0.24).clamp(16.0, 26.0), Icon::Games, with_alpha(Color32::WHITE, 0.82), 1.6);

        if *active {
            let dot_pos = art_rect.left_top() + vec2(10.0, 10.0);
            ap.circle_filled(dot_pos, 3.8, th.success());
        }

        if info_h > 0.0 {
            p.text(pos2(card_rect.left() + 8.0, art_rect.bottom() + 10.0), Align2::LEFT_CENTER, *title, fid(th, 10.5), th.text);
            if fx.poster_info == PosterInfo::Full {
                p.text(pos2(card_rect.left() + 8.0, art_rect.bottom() + 23.0), Align2::LEFT_CENTER, *dur, fid(th, 9.0), th.muted);
            }
        }
        p.rect_stroke(card_rect, card_r, stroke);
    }

    p.text(
        pos2(canvas.right() - 10.0, canvas.bottom() - 8.0),
        Align2::RIGHT_BOTTOM,
        format!("{:.0}x{:.0}px  r={:.0}", fx.poster_w, fx.poster_aspect.height_for(fx.poster_w), fx.card_round),
        FontId::monospace(9.5 * th.font_scale),
        with_alpha(th.muted, 0.85),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_round_trips() {
        for v in 0..=5 {
            assert_eq!(BgStyle::from_u32(v).as_u32(), v);
            assert_eq!(NitroPreset::from_u32(v).as_u32(), v);
        }
        for v in 0..=3 {
            assert_eq!(UserStatus::from_u32(v).as_u32(), v);
            assert_eq!(AvatarRing::from_u32(v).as_u32(), v);
        }
        for v in 0..=2 {
            assert_eq!(Density::from_u32(v).as_u32(), v);
            assert_eq!(CardSurface::from_u32(v).as_u32(), v);
            assert_eq!(PosterAspect::from_u32(v).as_u32(), v);
            assert_eq!(PosterInfo::from_u32(v).as_u32(), v);
        }
    }
}