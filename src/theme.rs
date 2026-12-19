//! Design-token theme engine: 20 grouped presets, surface styles, density modes,
//! dual-accent gradients, WCAG contrast helpers, and v1/v2 DB serialization.

use eframe::egui::{self, ecolor::Hsva, vec2, Color32, Margin, Rounding, Stroke, TextStyle, Visuals};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeGroup {
    Signature,
    Neon,
    Stealth,
    Light,
}

impl ThemeGroup {
    pub const ALL: [ThemeGroup; 4] = [
        ThemeGroup::Signature,
        ThemeGroup::Neon,
        ThemeGroup::Stealth,
        ThemeGroup::Light,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeGroup::Signature => "Signature",
            ThemeGroup::Neon => "Gaming & Neon",
            ThemeGroup::Stealth => "Stealth & OLED",
            ThemeGroup::Light => "Light Studio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Comfortable,
    Balanced,
    Compact,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Comfortable, Density::Balanced, Density::Compact];

    pub fn label(self) -> &'static str {
        match self {
            Density::Comfortable => "Spacious",
            Density::Balanced => "Balanced",
            Density::Compact => "Compact",
        }
    }

    fn code(self) -> u8 {
        match self {
            Density::Comfortable => 0,
            Density::Balanced => 1,
            Density::Compact => 2,
        }
    }

    fn from_code(s: &str) -> Self {
        match s {
            "0" => Density::Comfortable,
            "2" => Density::Compact,
            _ => Density::Balanced,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceStyle {
    Elevated,
    Flat,
    Glass,
    Neon,
    Outlined,
}

impl SurfaceStyle {
    pub const ALL: [SurfaceStyle; 5] = [
        SurfaceStyle::Elevated,
        SurfaceStyle::Flat,
        SurfaceStyle::Glass,
        SurfaceStyle::Neon,
        SurfaceStyle::Outlined,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SurfaceStyle::Elevated => "Elevated",
            SurfaceStyle::Flat => "Flat",
            SurfaceStyle::Glass => "Glass",
            SurfaceStyle::Neon => "Neon Rim",
            SurfaceStyle::Outlined => "Hairline",
        }
    }

    fn code(self) -> u8 {
        match self {
            SurfaceStyle::Elevated => 0,
            SurfaceStyle::Flat => 1,
            SurfaceStyle::Glass => 2,
            SurfaceStyle::Neon => 3,
            SurfaceStyle::Outlined => 4,
        }
    }

    fn from_code(s: &str) -> Self {
        match s {
            "1" => SurfaceStyle::Flat,
            "2" => SurfaceStyle::Glass,
            "3" => SurfaceStyle::Neon,
            "4" => SurfaceStyle::Outlined,
            _ => SurfaceStyle::Elevated,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub bg: Color32,          // main canvas background
    pub side: Color32,        // sidebar background
    pub card: Color32,        // card / panel surface
    pub text: Color32,        // primary text
    pub muted: Color32,       // secondary text
    pub accent: Color32,      // primary highlight / CTA / selection
    pub accent_alt: Color32,  // secondary gradient accent
    pub game: Color32,        // "Games" series color
    pub app: Color32,         // "Apps" series color
    pub rounding: f32,
    pub font_scale: f32,
    pub compact: bool,        // kept synced with density for compatibility
    pub density: Density,
    pub surface: SurfaceStyle,
    pub card_opacity: f32,    // 0.45..=1.0
    pub glow_strength: f32,   // 0.0..=1.0
    pub border_strength: f32, // 0.0..=1.0
    pub reduce_motion: bool,
}

// ---------------------------------------------------------------- color math

pub fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn lighten(c: Color32, t: f32) -> Color32 {
    mix(c, Color32::WHITE, t)
}

pub fn darken(c: Color32, t: f32) -> Color32 {
    mix(c, Color32::BLACK, t)
}

fn srgb_to_linear(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// WCAG 2.1 relative luminance in [0.0, 1.0].
pub fn luminance(c: Color32) -> f32 {
    0.2126 * srgb_to_linear(c.r())
        + 0.7152 * srgb_to_linear(c.g())
        + 0.0722 * srgb_to_linear(c.b())
}

/// WCAG 2.1 contrast ratio in [1.0, 21.0].
pub fn wcag_ratio(a: Color32, b: Color32) -> f32 {
    let (hi, lo) = {
        let la = luminance(a);
        let lb = luminance(b);
        if la > lb { (la, lb) } else { (lb, la) }
    };
    (hi + 0.05) / (lo + 0.05)
}

/// High-contrast dark or light ink with the higher WCAG ratio over `bg`.
pub fn contrast(bg: Color32) -> Color32 {
    let dark = Color32::from_rgb(16, 18, 26);
    let light = Color32::from_rgb(246, 247, 252);
    if wcag_ratio(dark, bg) >= wcag_ratio(light, bg) { dark } else { light }
}

fn hex(c: Color32) -> String {
    format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn unhex(s: &str) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16).ok().map(rgb)
}

#[allow(clippy::too_many_arguments)]
fn preset(
    name: &str,
    bg: u32,
    side: u32,
    card: u32,
    text: u32,
    muted: u32,
    accent: u32,
    accent_alt: u32,
    game: u32,
    app: u32,
    surface: SurfaceStyle,
    glow_strength: f32,
    border_strength: f32,
) -> Theme {
    Theme {
        name: name.to_string(),
        bg: rgb(bg),
        side: rgb(side),
        card: rgb(card),
        text: rgb(text),
        muted: rgb(muted),
        accent: rgb(accent),
        accent_alt: rgb(accent_alt),
        game: rgb(game),
        app: rgb(app),
        rounding: 10.0,
        font_scale: 1.0,
        compact: false,
        density: Density::Balanced,
        surface,
        card_opacity: if surface == SurfaceStyle::Glass { 0.78 } else { 0.94 },
        glow_strength,
        border_strength,
        reduce_motion: false,
    }
}

// ---------------------------------------------------------------- theme api

impl Theme {
    pub fn presets() -> Vec<Theme> {
        vec![
            // Signature Dark
            preset("Linear Slate", 0x0b0d12, 0x080a0e, 0x131720, 0xedf0f7, 0x8a93a6, 0x6e7bff, 0x22d3ee, 0x8b5cf6, 0x2dd4bf, SurfaceStyle::Elevated, 0.42, 0.58),
            preset("Midnight",     0x0f1117, 0x0b0d12, 0x171a23, 0xe6e8ee, 0x8b90a0, 0x7c5cff, 0x2dd4bf, 0xa855f7, 0x2dd4bf, SurfaceStyle::Elevated, 0.35, 0.52),
            preset("Catppuccin",   0x1e1e2e, 0x181825, 0x26273a, 0xcdd6f4, 0x9399b2, 0xcba6f7, 0x89b4fa, 0xf38ba8, 0x94e2d5, SurfaceStyle::Elevated, 0.30, 0.50),
            preset("Ocean",        0x08141f, 0x050d15, 0x0f2233, 0xe0f2ff, 0x7fa3bd, 0x22b8f0, 0x38ef7d, 0x3b82f6, 0x14e0c4, SurfaceStyle::Glass,    0.45, 0.55),
            preset("Forest",       0x0e1511, 0x09100c, 0x16211a, 0xe4f1e8, 0x87a090, 0x4ade80, 0xa3e635, 0x22c55e, 0xa3e635, SurfaceStyle::Elevated, 0.30, 0.50),
            preset("Sunset",       0x1a1020, 0x120a18, 0x261634, 0xffeef8, 0xb995c9, 0xff7a59, 0xff4d8d, 0xff4d8d, 0xffb347, SurfaceStyle::Glass,    0.48, 0.52),
            // Gaming & Neon
            preset("Neon Arcade",  0x07040f, 0x0b0617, 0x150d2b, 0xf4ecff, 0x9d8fc4, 0x00f5d4, 0xff2e97, 0xff2e97, 0xfee440, SurfaceStyle::Neon,     0.72, 0.65),
            preset("Cyberpunk",    0x0a0a18, 0x06060f, 0x14142b, 0xf0f0ff, 0x8888bb, 0xfcee0a, 0x05d9e8, 0xff2a6d, 0x05d9e8, SurfaceStyle::Neon,     0.75, 0.70),
            preset("Synthwave",    0x14061f, 0x0e0417, 0x1f0b33, 0xffe9ff, 0xb388c9, 0xff3cac, 0x6ee7ff, 0xff3cac, 0x6ee7ff, SurfaceStyle::Neon,     0.78, 0.65),
            preset("Valorant Red", 0x0b0c10, 0x080a0d, 0x141821, 0xece8e1, 0x8b8f98, 0xff4655, 0x00c2d1, 0xff4655, 0x00c2d1, SurfaceStyle::Outlined, 0.45, 0.72),
            preset("Cyber Mint",   0x05110e, 0x030c0a, 0x0b1f1a, 0xd9fff3, 0x6fa597, 0x2dffb2, 0x7af0ff, 0x2dffb2, 0x7af0ff, SurfaceStyle::Neon,     0.65, 0.60),
            preset("Ember Lobby",  0x0c0705, 0x080403, 0x1d100b, 0xfff1e6, 0xb3917f, 0xff7a00, 0xffd60a, 0xff3d00, 0xffd60a, SurfaceStyle::Elevated, 0.55, 0.55),
            preset("Fiery",        0x140a08, 0x0d0504, 0x211210, 0xffeee6, 0xb08a7e, 0xff5a1f, 0xffb703, 0xff3d00, 0xffb703, SurfaceStyle::Elevated, 0.50, 0.55),
            // Stealth & OLED
            preset("OLED Void",    0x000000, 0x000000, 0x0a0b0e, 0xf2f4f8, 0x757c8a, 0x38bdf8, 0x818cf8, 0x38bdf8, 0x34d399, SurfaceStyle::Outlined, 0.35, 0.68),
            preset("Badass",       0x050505, 0x000000, 0x111111, 0xe8e8e8, 0x777777, 0xff1744, 0x00e676, 0xff1744, 0x00e676, SurfaceStyle::Outlined, 0.48, 0.70),
            preset("Mono",         0x121212, 0x0a0a0a, 0x1c1c1c, 0xeaeaea, 0x888888, 0xffffff, 0x9ca3af, 0xcfcfcf, 0x7a7a7a, SurfaceStyle::Flat,     0.12, 0.58),
            preset("Gold",         0x0d0c09, 0x080706, 0x1a1812, 0xf6efdc, 0xa99f84, 0xf5c542, 0xf97316, 0xf5c542, 0x9ca3af, SurfaceStyle::Elevated, 0.40, 0.56),
            // Light Studio
            preset("Daylight",     0xf5f6fa, 0xffffff, 0xffffff, 0x1a1d29, 0x6b7280, 0x3b82f6, 0x8b5cf6, 0x8b5cf6, 0x10b981, SurfaceStyle::Elevated, 0.20, 0.55),
            preset("Lavender",     0xf4f0ff, 0xe9e2ff, 0xffffff, 0x2d2450, 0x786ea1, 0x7c3aed, 0x0ea5e9, 0xa78bfa, 0x38bdf8, SurfaceStyle::Elevated, 0.22, 0.52),
            preset("Bubblegum",    0xfff0f6, 0xffe0ee, 0xffffff, 0x5a2a45, 0x9a6582, 0xec4899, 0xa855f7, 0xff7eb6, 0xc084fc, SurfaceStyle::Elevated, 0.25, 0.52),
        ]
    }

    pub fn group_of(name: &str) -> ThemeGroup {
        match name {
            "Neon Arcade" | "Cyberpunk" | "Synthwave" | "Valorant Red" | "Cyber Mint" | "Ember Lobby" | "Fiery" => ThemeGroup::Neon,
            "OLED Void" | "Badass" | "Mono" | "Gold" => ThemeGroup::Stealth,
            "Daylight" | "Lavender" | "Bubblegum" => ThemeGroup::Light,
            _ => ThemeGroup::Signature,
        }
    }

    pub fn by_name(name: &str) -> Option<Theme> {
        Self::presets().into_iter().find(|t| t.name == name)
    }

    pub fn default_theme() -> Theme {
        Self::by_name("Neon Arcade").unwrap_or_else(|| Self::presets().remove(0))
    }

    pub fn set_density(&mut self, d: Density) {
        self.density = d;
        self.compact = d == Density::Compact;
    }

    pub fn effective_density(&self) -> Density {
        if self.compact { Density::Compact } else { self.density }
    }

    pub fn is_light(&self) -> bool {
        luminance(self.bg) > 0.42
    }

    pub fn anim_time(&self, base: f32) -> f32 {
        if self.reduce_motion { 0.01 } else { base }
    }

    // ---- semantic surface & stroke tokens ----

    pub fn border(&self) -> Color32 {
        let base_t = match self.surface {
            SurfaceStyle::Flat => 0.05,
            SurfaceStyle::Outlined => 0.20,
            SurfaceStyle::Neon => 0.16,
            SurfaceStyle::Glass => 0.14,
            SurfaceStyle::Elevated => 0.11,
        };
        let t = base_t * (0.3 + 1.4 * self.border_strength.clamp(0.0, 1.0));
        if self.surface == SurfaceStyle::Neon {
            mix(mix(self.card, self.text, t * 0.55), self.accent, 0.24 * self.glow_strength)
        } else {
            mix(self.card, self.text, t)
        }
    }

    pub fn border_strong(&self) -> Color32 {
        mix(self.border(), self.accent, 0.55)
    }

    /// Subtle fill for calendar cells, inactive chips, and input wells.
    pub fn cell(&self) -> Color32 {
        let amt = if self.is_light() { 0.045 } else { 0.065 };
        mix(self.card, self.text, amt)
    }

    pub fn elevated(&self) -> Color32 {
        if self.is_light() {
            mix(self.card, Color32::WHITE, 0.6)
        } else {
            mix(self.card, self.text, 0.055)
        }
    }

    pub fn hover_fill(&self) -> Color32 {
        mix(self.card, self.accent, if self.is_light() { 0.12 } else { 0.20 })
    }

    pub fn active_fill(&self) -> Color32 {
        mix(self.card, self.accent, if self.is_light() { 0.20 } else { 0.34 })
    }

    pub fn card_fill(&self, has_backdrop: bool) -> Color32 {
        let mut op = self.card_opacity.clamp(0.45, 1.0);
        if self.surface == SurfaceStyle::Glass && has_backdrop {
            op = op.min(0.76);
        } else if !has_backdrop && self.surface != SurfaceStyle::Glass {
            op = 1.0;
        }
        if op >= 0.99 { self.card } else { with_alpha(self.card, op) }
    }

    #[allow(dead_code)]
    pub fn side_fill(&self, has_backdrop: bool) -> Color32 {
        if has_backdrop {
            let op = (self.card_opacity * 0.92).clamp(0.70, 0.94);
            with_alpha(self.side, op)
        } else {
            self.side
        }
    }

    pub fn glow(&self, color: Color32, intensity: f32) -> Color32 {
        with_alpha(color, (self.glow_strength * intensity).clamp(0.0, 0.85))
    }

    pub fn grad_accent(&self, t: f32) -> Color32 {
        mix(self.accent, self.accent_alt, t)
    }

    /// 5-stop perceptual heatmap ramp for the calendar and year contribution grid.
    pub fn heat_color(&self, frac: f32) -> Color32 {
        let t = frac.clamp(0.0, 1.0);
        if t <= 0.001 {
            return self.cell();
        }
        let low = mix(self.cell(), self.accent_alt, 0.30);
        let mid = mix(self.accent_alt, self.accent, 0.55);
        let high = self.accent;
        let peak = mix(self.accent, self.text, if self.is_light() { 0.14 } else { 0.34 });
        if t < 0.33 {
            mix(low, mid, t / 0.33)
        } else if t < 0.66 {
            mix(mid, high, (t - 0.33) / 0.33)
        } else {
            mix(high, peak, (t - 0.66) / 0.34)
        }
    }

    pub fn success(&self) -> Color32 {
        if self.is_light() { rgb(0x16a34a) } else { rgb(0x4ade80) }
    }

    pub fn warning(&self) -> Color32 {
        if self.is_light() { rgb(0xd97706) } else { rgb(0xfb923c) }
    }

    pub fn danger(&self) -> Color32 {
        if self.is_light() { rgb(0xdc2626) } else { rgb(0xf87171) }
    }

    pub fn info(&self) -> Color32 {
        self.accent_alt
    }

    pub fn card_rounding(&self) -> f32 {
        (self.rounding + 2.0).clamp(0.0, 26.0)
    }

    pub fn control_rounding(&self) -> f32 {
        self.rounding.clamp(0.0, 20.0)
    }

    pub fn gap(&self) -> f32 {
        match self.effective_density() {
            Density::Comfortable => 14.0,
            Density::Balanced => 10.0,
            Density::Compact => 6.0,
        }
    }

    pub fn card_pad(&self) -> f32 {
        match self.effective_density() {
            Density::Comfortable => 18.0,
            Density::Balanced => 14.0,
            Density::Compact => 10.0,
        }
    }

    // ---- harmonic randomizer ----

    pub fn random_from(&self, seed: u32) -> Theme {
        let h = ((seed.wrapping_mul(2_654_435_761)) % 10_000) as f32 / 10_000.0;
        let light = (seed & 7) == 0;
        let hsv = |hue: f32, s: f32, v: f32| {
            let [r, g, b] = Hsva::new(hue.rem_euclid(1.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0), 1.0).to_srgb();
            Color32::from_rgb(r, g, b)
        };
        if light {
            Theme {
                name: "Surprise".to_string(),
                bg: hsv(h, 0.08, 0.97),
                side: hsv(h, 0.10, 0.93),
                card: Color32::WHITE,
                text: hsv(h, 0.45, 0.18),
                muted: hsv(h, 0.22, 0.48),
                accent: hsv(h, 0.72, 0.85),
                accent_alt: hsv(h + 0.14, 0.68, 0.88),
                game: hsv(h + 0.09, 0.74, 0.82),
                app: hsv(h + 0.48, 0.65, 0.78),
                ..self.clone()
            }
        } else {
            Theme {
                name: "Surprise".to_string(),
                bg: hsv(h, 0.42, 0.07),
                side: hsv(h, 0.45, 0.05),
                card: hsv(h, 0.36, 0.12),
                text: hsv(h, 0.07, 0.95),
                muted: hsv(h, 0.18, 0.65),
                accent: hsv(h, 0.74, 1.0),
                accent_alt: hsv(h + 0.16, 0.72, 0.96),
                game: hsv(h + 0.08, 0.72, 0.98),
                app: hsv(h + 0.48, 0.62, 0.94),
                ..self.clone()
            }
        }
    }

    // ---- serialization (v2 + backward-compatible v1) ----

    pub fn serialize(&self) -> String {
        format!(
            "v2|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:.2}|{:.2}|{}|{}|{:.2}|{:.2}|{:.2}|{}",
            self.name.replace('|', " "),
            hex(self.bg),
            hex(self.side),
            hex(self.card),
            hex(self.text),
            hex(self.muted),
            hex(self.accent),
            hex(self.accent_alt),
            hex(self.game),
            hex(self.app),
            self.rounding,
            self.font_scale,
            self.effective_density().code(),
            self.surface.code(),
            self.card_opacity,
            self.glow_strength,
            self.border_strength,
            self.reduce_motion as u8
        )
    }

    pub fn deserialize(s: &str) -> Option<Theme> {
        let p: Vec<&str> = s.split('|').collect();
        if p.len() == 19 && p[0] == "v2" {
            let density = Density::from_code(p[13]);
            return Some(Theme {
                name: p[1].to_string(),
                bg: unhex(p[2])?,
                side: unhex(p[3])?,
                card: unhex(p[4])?,
                text: unhex(p[5])?,
                muted: unhex(p[6])?,
                accent: unhex(p[7])?,
                accent_alt: unhex(p[8])?,
                game: unhex(p[9])?,
                app: unhex(p[10])?,
                rounding: p[11].parse::<f32>().ok()?.clamp(0.0, 24.0),
                font_scale: p[12].parse::<f32>().ok()?.clamp(0.75, 1.5),
                compact: density == Density::Compact,
                density,
                surface: SurfaceStyle::from_code(p[14]),
                card_opacity: p[15].parse::<f32>().ok()?.clamp(0.45, 1.0),
                glow_strength: p[16].parse::<f32>().ok()?.clamp(0.0, 1.0),
                border_strength: p[17].parse::<f32>().ok()?.clamp(0.0, 1.0),
                reduce_motion: p[18] == "1",
            });
        }
        // Legacy v1 (12-field) fallback so existing databases migrate seamlessly.
        if p.len() == 12 {
            let accent = unhex(p[6])?;
            let game = unhex(p[7])?;
            let compact = p[11] == "1";
            return Some(Theme {
                name: p[0].to_string(),
                bg: unhex(p[1])?,
                side: unhex(p[2])?,
                card: unhex(p[3])?,
                text: unhex(p[4])?,
                muted: unhex(p[5])?,
                accent,
                accent_alt: mix(accent, game, 0.45),
                game,
                app: unhex(p[8])?,
                rounding: p[9].parse::<f32>().ok()?.clamp(0.0, 24.0),
                font_scale: p[10].parse::<f32>().ok()?.clamp(0.75, 1.5),
                compact,
                density: if compact { Density::Compact } else { Density::Balanced },
                surface: SurfaceStyle::Elevated,
                card_opacity: 0.94,
                glow_strength: 0.42,
                border_strength: 0.55,
                reduce_motion: false,
            });
        }
        None
    }

    /// Push all design tokens into egui's global Style.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = egui::Style::default();
        let mut v = if self.is_light() { Visuals::light() } else { Visuals::dark() };
        let r = Rounding::same(self.control_rounding());
        let border = self.border();
        let hover_bg = self.hover_fill();
        let active_bg = self.active_fill();

        v.override_text_color = Some(self.text);
        v.panel_fill = self.bg;
        v.window_fill = self.elevated();
        v.extreme_bg_color = self.side;
        v.faint_bg_color = self.cell();
        v.hyperlink_color = self.accent;
        v.warn_fg_color = self.warning();
        v.error_fg_color = self.danger();
        v.window_stroke = Stroke::new(1.0_f32, self.border_strong());
        v.window_rounding = Rounding::same(self.card_rounding());
        v.menu_rounding = r;
        v.window_shadow.color = if self.is_light() {
            Color32::from_black_alpha(38)
        } else {
            Color32::from_black_alpha(150)
        };
        v.popup_shadow.color = if self.is_light() {
            Color32::from_black_alpha(30)
        } else {
            Color32::from_black_alpha(135)
        };
        v.selection.bg_fill = with_alpha(self.accent, if self.is_light() { 0.25 } else { 0.40 });
        v.selection.stroke = Stroke::new(1.0_f32, self.accent);

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.card;
        w.noninteractive.weak_bg_fill = self.card;
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text);
        w.noninteractive.rounding = r;

        w.inactive.bg_fill = self.cell();
        w.inactive.weak_bg_fill = self.cell();
        w.inactive.bg_stroke = Stroke::new(1.0_f32, border);
        w.inactive.fg_stroke = Stroke::new(1.0_f32, self.text);
        w.inactive.rounding = r;

        w.hovered.bg_fill = hover_bg;
        w.hovered.weak_bg_fill = hover_bg;
        w.hovered.bg_stroke = Stroke::new(1.0_f32, mix(border, self.accent, 0.72));
        w.hovered.fg_stroke = Stroke::new(1.2_f32, self.text);
        w.hovered.rounding = r;
        w.hovered.expansion = 0.5;

        w.active.bg_fill = active_bg;
        w.active.weak_bg_fill = active_bg;
        w.active.bg_stroke = Stroke::new(1.2_f32, self.accent);
        w.active.fg_stroke = Stroke::new(1.4_f32, self.text);
        w.active.rounding = r;
        w.active.expansion = 0.5;

        w.open.bg_fill = self.elevated();
        w.open.weak_bg_fill = self.elevated();
        w.open.bg_stroke = Stroke::new(1.0_f32, self.accent);
        w.open.fg_stroke = Stroke::new(1.0_f32, self.text);
        w.open.rounding = r;

        style.visuals = v;
        style.animation_time = if self.reduce_motion { 0.0 } else { 0.14 };

        for (ts, font) in style.text_styles.iter_mut() {
            let base = match ts {
                TextStyle::Heading => 20.0,
                TextStyle::Body => 13.5,
                TextStyle::Button => 13.5,
                TextStyle::Monospace => 12.5,
                TextStyle::Small => 11.0,
                TextStyle::Name(_) => font.size,
            };
            font.size = base * self.font_scale;
        }

        match self.effective_density() {
            Density::Comfortable => {
                style.spacing.item_spacing = vec2(12.0, 10.0);
                style.spacing.button_padding = vec2(14.0, 7.0);
                style.spacing.window_margin = Margin::same(16.0);
                style.spacing.menu_margin = Margin::same(8.0);
                style.spacing.interact_size = vec2(44.0, 26.0);
            }
            Density::Balanced => {
                style.spacing.item_spacing = vec2(10.0, 8.0);
                style.spacing.button_padding = vec2(12.0, 6.0);
                style.spacing.window_margin = Margin::same(14.0);
                style.spacing.menu_margin = Margin::same(6.0);
                style.spacing.interact_size = vec2(40.0, 22.0);
            }
            Density::Compact => {
                style.spacing.item_spacing = vec2(6.0, 4.0);
                style.spacing.button_padding = vec2(8.0, 3.0);
                style.spacing.window_margin = Margin::same(10.0);
                style.spacing.menu_margin = Margin::same(5.0);
                style.spacing.interact_size = vec2(34.0, 18.0);
            }
        }

        ctx.set_style(style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrips_through_string() {
        for mut t in Theme::presets() {
            t.set_density(Density::Comfortable);
            t.surface = SurfaceStyle::Glass;
            t.card_opacity = 0.72;
            t.glow_strength = 0.85;
            t.border_strength = 0.40;
            t.reduce_motion = true;
            let back = Theme::deserialize(&t.serialize()).expect("parse v2");
            assert!(back == t, "{} did not round-trip", t.name);
        }
    }

    #[test]
    fn legacy_v1_theme_still_parses() {
        let old = "Midnight|0f1117|0b0d12|171a23|e6e8ee|8b90a0|7c5cff|a855f7|2dd4bf|10|1|1";
        let t = Theme::deserialize(old).expect("parse v1");
        assert_eq!(t.name, "Midnight");
        assert!(t.compact);
        assert_eq!(t.density, Density::Compact);
    }

    #[test]
    fn bad_theme_string_is_rejected() {
        assert!(Theme::deserialize("garbage").is_none());
        assert!(Theme::deserialize("v2|only|three").is_none());
    }

    #[test]
    fn contrast_picks_higher_wcag_ratio() {
        assert!(wcag_ratio(contrast(rgb(0x000000)), rgb(0x000000)) > 12.0);
        assert!(wcag_ratio(contrast(rgb(0xffffff)), rgb(0xffffff)) > 12.0);
    }
}