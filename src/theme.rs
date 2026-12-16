//! Theme engine: 12 presets + every colour editable. Saved to the DB as one string.

use eframe::egui::{self, vec2, Color32, Rounding, Stroke, Visuals};

#[derive(Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub bg: Color32,      // main background
    pub side: Color32,    // sidebar
    pub card: Color32,    // cards / panels
    pub text: Color32,
    pub muted: Color32,   // secondary text
    pub accent: Color32,  // highlights, buttons, selection
    pub game: Color32,    // "Games" colour in charts
    pub app: Color32,     // "Apps" colour in charts
    pub rounding: f32,
    pub font_scale: f32,
    pub compact: bool,
}

pub fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn luminance(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

/// Black or white, whichever is readable on `c`.
pub fn contrast(c: Color32) -> Color32 {
    if luminance(c) > 0.55 { Color32::from_rgb(20, 20, 28) } else { Color32::from_rgb(245, 245, 250) }
}

fn hex(c: Color32) -> String {
    format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn unhex(s: &str) -> Option<Color32> {
    u32::from_str_radix(s, 16).ok().map(rgb)
}

#[allow(clippy::too_many_arguments)]
fn preset(name: &str, bg: u32, side: u32, card: u32, text: u32, muted: u32, accent: u32, game: u32, app: u32) -> Theme {
    Theme {
        name: name.to_string(),
        bg: rgb(bg),
        side: rgb(side),
        card: rgb(card),
        text: rgb(text),
        muted: rgb(muted),
        accent: rgb(accent),
        game: rgb(game),
        app: rgb(app),
        rounding: 10.0,
        font_scale: 1.0,
        compact: false,
    }
}

impl Theme {
    pub fn presets() -> Vec<Theme> {
        vec![
            preset("Midnight", 0x0f1117, 0x0b0d12, 0x171a23, 0xe6e8ee, 0x8b90a0, 0x7c5cff, 0xa855f7, 0x2dd4bf),
            preset("Fiery", 0x140a08, 0x0d0504, 0x211210, 0xffeee6, 0xb08a7e, 0xff5a1f, 0xff3d00, 0xffb703),
            preset("Bubblegum", 0xfff0f6, 0xffe0ee, 0xffffff, 0x5a2a45, 0xa8758f, 0xff4fa3, 0xff7eb6, 0xc084fc),
            preset("Badass", 0x050505, 0x000000, 0x111111, 0xe8e8e8, 0x777777, 0xff1744, 0xff1744, 0x00e676),
            preset("Ocean", 0x08141f, 0x050d15, 0x0f2233, 0xe0f2ff, 0x7fa3bd, 0x22b8f0, 0x3b82f6, 0x14e0c4),
            preset("Forest", 0x0e1511, 0x09100c, 0x16211a, 0xe4f1e8, 0x87a090, 0x4ade80, 0x22c55e, 0xa3e635),
            preset("Sunset", 0x1a1020, 0x120a18, 0x261634, 0xffeef8, 0xb995c9, 0xff7a59, 0xff4d8d, 0xffb347),
            preset("Cyberpunk", 0x0a0a18, 0x06060f, 0x14142b, 0xf0f0ff, 0x8888bb, 0xfcee0a, 0xff2a6d, 0x05d9e8),
            preset("Lavender", 0xf4f0ff, 0xe9e2ff, 0xffffff, 0x2d2450, 0x8a80b0, 0x8b5cf6, 0xa78bfa, 0x38bdf8),
            preset("Daylight", 0xf5f6fa, 0xffffff, 0xffffff, 0x1a1d29, 0x6b7280, 0x3b82f6, 0x8b5cf6, 0x10b981),
            preset("Mono", 0x121212, 0x0a0a0a, 0x1c1c1c, 0xeaeaea, 0x888888, 0xffffff, 0xcfcfcf, 0x7a7a7a),
            preset("Gold", 0x0d0c09, 0x080706, 0x1a1812, 0xf6efdc, 0xa99f84, 0xf5c542, 0xf5c542, 0x9ca3af),
            preset("Neon Arcade", 0x07040f, 0x0b0617, 0x150d2b, 0xf4ecff, 0x9d8fc4, 0x00f5d4, 0xff2e97, 0xfee440),
            preset("Ember Lobby", 0x0c0705, 0x080403, 0x1d100b, 0xfff1e6, 0xb3917f, 0xff7a00, 0xff3d00, 0xffd60a),
            preset("Valorant Red", 0x0b0c10, 0x080a0d, 0x141821, 0xece8e1, 0x8b8f98, 0xff4655, 0xff4655, 0x00c2d1),
            preset("Cyber Mint", 0x05110e, 0x030c0a, 0x0b1f1a, 0xd9fff3, 0x6fa597, 0x2dffb2, 0x2dffb2, 0x7af0ff),
            preset("Synthwave", 0x14061f, 0x0e0417, 0x1f0b33, 0xffe9ff, 0xb388c9, 0xff3cac, 0xff3cac, 0x6ee7ff),
        ]
    }

    pub fn default_theme() -> Theme {
        Self::presets().into_iter().find(|t| t.name == "Neon Arcade").unwrap_or_else(|| Self::presets().remove(0))
    }

    pub fn is_light(&self) -> bool {
        luminance(self.bg) > 0.5
    }

    pub fn border(&self) -> Color32 {
        mix(self.card, self.text, 0.10)
    }

    /// Subtle fill for cells / inactive controls.
    pub fn cell(&self) -> Color32 {
        mix(self.card, self.text, 0.06)
    }

    pub fn serialize(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.name.replace('|', " "),
            hex(self.bg), hex(self.side), hex(self.card), hex(self.text), hex(self.muted),
            hex(self.accent), hex(self.game), hex(self.app),
            self.rounding, self.font_scale, self.compact as u8
        )
    }

    pub fn deserialize(s: &str) -> Option<Theme> {
        let p: Vec<&str> = s.split('|').collect();
        if p.len() != 12 {
            return None;
        }
        Some(Theme {
            name: p[0].to_string(),
            bg: unhex(p[1])?,
            side: unhex(p[2])?,
            card: unhex(p[3])?,
            text: unhex(p[4])?,
            muted: unhex(p[5])?,
            accent: unhex(p[6])?,
            game: unhex(p[7])?,
            app: unhex(p[8])?,
            rounding: p[9].parse::<f32>().ok()?.clamp(0.0, 30.0),
            font_scale: p[10].parse::<f32>().ok()?.clamp(0.7, 1.6),
            compact: p[11] == "1",
        })
    }

    /// Push this theme into egui's global style.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = egui::Style::default();
        let mut v = if self.is_light() { Visuals::light() } else { Visuals::dark() };
        let r = Rounding::same(self.rounding);
        let border = self.border();

        v.override_text_color = Some(self.text);
        v.panel_fill = self.bg;
        v.window_fill = self.card;
        v.extreme_bg_color = self.side;
        v.faint_bg_color = self.cell();
        v.window_stroke = Stroke::new(1.0_f32, border);
        v.window_rounding = Rounding::same(self.rounding + 4.0);
        v.menu_rounding = r;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = mix(self.card, self.accent, 0.45);
        v.selection.stroke = Stroke::new(1.0_f32, self.accent);

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.card;
        w.noninteractive.weak_bg_fill = self.card;
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
        w.noninteractive.rounding = r;

        w.inactive.bg_fill = self.cell();
        w.inactive.weak_bg_fill = self.cell();
        w.inactive.bg_stroke = Stroke::new(1.0_f32, border);
        w.inactive.rounding = r;

        w.hovered.bg_fill = mix(self.card, self.accent, 0.28);
        w.hovered.weak_bg_fill = mix(self.card, self.accent, 0.28);
        w.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent);
        w.hovered.rounding = r;

        w.active.bg_fill = mix(self.card, self.accent, 0.5);
        w.active.weak_bg_fill = mix(self.card, self.accent, 0.5);
        w.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        w.active.rounding = r;

        w.open.bg_fill = self.cell();
        w.open.weak_bg_fill = self.cell();
        w.open.rounding = r;

        style.visuals = v;
        for (_, font) in style.text_styles.iter_mut() {
            font.size *= self.font_scale;
        }
        style.spacing.item_spacing = if self.compact { vec2(6.0, 4.0) } else { vec2(10.0, 8.0) };
        style.spacing.button_padding = if self.compact { vec2(8.0, 3.0) } else { vec2(12.0, 6.0) };
        ctx.set_style(style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrips_through_string() {
        for t in Theme::presets() {
            let back = Theme::deserialize(&t.serialize()).expect("parse");
            assert!(back == t, "{} did not round-trip", t.name);
        }
    }

    #[test]
    fn bad_theme_string_is_rejected() {
        assert!(Theme::deserialize("garbage").is_none());
    }
}
