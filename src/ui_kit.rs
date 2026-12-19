//! Unified Obsidian Glass Design System (Theme-driven, WCAG-safe, zero black boxes).
//! Shared across Chat, Friends, Leaderboard, Modals, and Sidebar polish.

use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontFamily, FontId, Margin, Pos2, Rect, RichText, Rounding,
    Sense, Shape, Stroke, TextFormat, Ui, Vec2,
};

use crate::theme::{contrast, darken, lighten, mix, wcag_ratio, with_alpha, Theme};

// ---------------------------------------------------------------- Color & contrast math

/// Guarantees readable ink against `bg` (targets WCAG AA 4.5:1).
pub fn ensure_readable_fg(fg: Color32, bg: Color32) -> Color32 {
    if wcag_ratio(fg, bg) >= 4.5 {
        return fg;
    }
    let anchor = contrast(bg);
    for i in 1..=6 {
        let cur = mix(fg, anchor, i as f32 / 6.0);
        if wcag_ratio(cur, bg) >= 4.5 {
            return cur;
        }
    }
    anchor
}

/// Deep obsidian canvas shell — stays crisp over bright/busy wallpapers instead of washing mauve.
pub fn frosted_panel(th: &Theme, has_backdrop: bool, tint_strength: f32) -> Color32 {
    let base = if th.is_light() {
        mix(th.card, Color32::WHITE, 0.30 * tint_strength.clamp(0.0, 1.0))
    } else {
        let deep = darken(th.bg, 0.30);
        mix(deep, th.card, (tint_strength * 0.55).clamp(0.0, 0.85))
    };
    if has_backdrop {
        with_alpha(base, if th.is_light() { 0.94 } else { 0.91 })
    } else {
        base
    }
}

/// Side rail surface slightly darker/deeper than the main pane (matches Discord/Linear hierarchy).
#[allow(dead_code)]
pub fn rail_fill(th: &Theme, has_backdrop: bool) -> Color32 {
    let base = if th.is_light() {
        mix(th.side, Color32::from_rgb(235, 238, 244), 0.35)
    } else {
        darken(mix(th.bg, th.side, 0.65), 0.36)
    };
    if has_backdrop {
        with_alpha(base, if th.is_light() { 0.95 } else { 0.93 })
    } else {
        base
    }
}

/// Elevated card fill (stats cards, podium rows, floating popovers).
#[allow(dead_code)]
pub fn card_fill(th: &Theme, has_backdrop: bool) -> Color32 {
    let base = if th.is_light() {
        th.elevated()
    } else {
        mix(darken(th.card, 0.14), th.text, 0.03)
    };
    if has_backdrop {
        with_alpha(base, if th.is_light() { 0.96 } else { 0.94 })
    } else {
        base
    }
}

/// Recessed input / well surface — never pure #000000.
pub fn well_fill(th: &Theme, has_backdrop: bool) -> Color32 {
    let base = if th.is_light() {
        mix(th.card, Color32::from_rgb(220, 226, 236), 0.60)
    } else {
        darken(mix(th.bg, th.card, 0.32), 0.42)
    };
    if has_backdrop {
        with_alpha(base, if th.is_light() { 0.92 } else { 0.88 })
    } else {
        base
    }
}

/// Subtle hairline border using Theme tokens.
pub fn hairline(th: &Theme) -> Stroke {
    let c = if th.is_light() {
        with_alpha(Color32::BLACK, 0.10)
    } else {
        with_alpha(Color32::WHITE, 0.09)
    };
    Stroke::new(1.0_f32, mix(th.border(), c, 0.50))
}

/// Semantic presence color (uses `th.info()` cleanly).
#[allow(dead_code)]
pub fn presence_color(th: &Theme, state: &str) -> Color32 {
    match state {
        "playing" => th.game,
        "using" | "online" => th.success(),
        "idle" | "away" => th.warning(),
        "dnd" => th.danger(),
        "info" => th.info(),
        _ => with_alpha(th.muted, 0.65),
    }
}

/// Readable "3h 42m", "5h 09m", "4m", "0m" formatting for cards & chat.
#[allow(dead_code)]
pub fn fmt_hm_nice(secs: i64) -> String {
    let m = secs.max(0) / 60;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

// ---------------------------------------------------------------- Vector icons (self-contained)

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UiIcon {
    Refresh,
    Plus,
    Close,
    Info,
    Send,
    Smile,
    Reply,
    Edit,
    Trash,
    Pin,
    Chart,
    Search,
    ArrowDown,
    Users,
    Check,
    Hash,
    Mute,
    Spark,
}

pub fn paint_ui_icon(painter: &egui::Painter, c: Pos2, size: f32, icon: UiIcon, color: Color32) {
    let r = size * 0.42;
    let st = Stroke::new((size * 0.105).clamp(1.2, 2.0), color);
    let p = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);

    match icon {
        UiIcon::Plus => {
            painter.line_segment([p(-0.85, 0.0), p(0.85, 0.0)], st);
            painter.line_segment([p(0.0, -0.85), p(0.0, 0.85)], st);
        }
        UiIcon::Close => {
            painter.line_segment([p(-0.70, -0.70), p(0.70, 0.70)], st);
            painter.line_segment([p(0.70, -0.70), p(-0.70, 0.70)], st);
        }
        UiIcon::Check => {
            painter.line_segment([p(-0.82, 0.05), p(-0.22, 0.65)], st);
            painter.line_segment([p(-0.22, 0.65), p(0.85, -0.58)], st);
        }
        UiIcon::ArrowDown => {
            painter.line_segment([p(0.0, -0.78), p(0.0, 0.68)], st);
            painter.line_segment([p(-0.62, 0.12), p(0.0, 0.74)], st);
            painter.line_segment([p(0.62, 0.12), p(0.0, 0.74)], st);
        }
        UiIcon::Search => {
            painter.circle_stroke(p(-0.18, -0.18), r * 0.58, st);
            painter.line_segment([p(0.24, 0.24), p(0.82, 0.82)], st);
        }
        UiIcon::Refresh => {
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let ang = -0.35 + (i as f32 / 14.0) * 5.0;
                    p(ang.cos() * 0.78, ang.sin() * 0.78)
                })
                .collect();
            painter.add(Shape::line(pts, st));
            painter.line_segment([p(0.42, -0.82), p(0.78, -0.30)], st);
            painter.line_segment([p(0.95, -0.70), p(0.78, -0.30)], st);
        }
        UiIcon::Info => {
            painter.circle_stroke(c, r * 0.88, st);
            painter.circle_filled(p(0.0, -0.38), (r * 0.14).max(1.0), color);
            painter.line_segment([p(0.0, -0.04), p(0.0, 0.50)], st);
        }
        UiIcon::Send => {
            let pts = vec![p(-0.85, -0.72), p(0.92, 0.0), p(-0.85, 0.72), p(-0.48, 0.0), p(-0.85, -0.72)];
            painter.add(Shape::line(pts, st));
            painter.line_segment([p(-0.48, 0.0), p(0.42, 0.0)], st);
        }
        UiIcon::Smile => {
            painter.circle_stroke(c, r * 0.86, st);
            painter.circle_filled(p(-0.32, -0.22), (r * 0.13).max(1.0), color);
            painter.circle_filled(p(0.32, -0.22), (r * 0.13).max(1.0), color);
            let arc: Vec<Pos2> = (0..=8)
                .map(|i| {
                    let a = 0.25 + (i as f32 / 8.0) * (std::f32::consts::PI - 0.5);
                    p(a.cos() * 0.44, a.sin() * 0.42)
                })
                .collect();
            painter.add(Shape::line(arc, st));
        }
        UiIcon::Reply => {
            painter.line_segment([p(-0.78, -0.18), p(-0.26, -0.68)], st);
            painter.line_segment([p(-0.78, -0.18), p(-0.26, 0.32)], st);
            painter.line_segment([p(-0.78, -0.18), p(0.42, -0.18)], st);
            painter.line_segment([p(0.42, -0.18), p(0.76, 0.18)], st);
            painter.line_segment([p(0.76, 0.18), p(0.76, 0.68)], st);
        }
        UiIcon::Edit => {
            painter.line_segment([p(-0.72, 0.74), p(-0.18, 0.64)], st);
            painter.line_segment([p(-0.72, 0.74), p(-0.62, 0.20)], st);
            painter.line_segment([p(-0.62, 0.20), p(0.38, -0.80)], st);
            painter.line_segment([p(-0.18, 0.64), p(0.82, -0.36)], st);
            painter.line_segment([p(0.38, -0.80), p(0.82, -0.36)], st);
        }
        UiIcon::Trash => {
            painter.line_segment([p(-0.78, -0.45), p(0.78, -0.45)], st);
            painter.line_segment([p(-0.32, -0.78), p(0.32, -0.78)], st);
            painter.line_segment([p(-0.56, -0.45), p(-0.44, 0.80)], st);
            painter.line_segment([p(0.56, -0.45), p(0.44, 0.80)], st);
            painter.line_segment([p(-0.44, 0.80), p(0.44, 0.80)], st);
        }
        UiIcon::Pin => {
            painter.line_segment([p(-0.42, -0.78), p(0.42, -0.78)], st);
            painter.line_segment([p(-0.26, -0.78), p(-0.44, 0.12)], st);
            painter.line_segment([p(0.26, -0.78), p(0.44, 0.12)], st);
            painter.line_segment([p(-0.62, 0.12), p(0.62, 0.12)], st);
            painter.line_segment([p(0.0, 0.12), p(0.0, 0.84)], st);
        }
        UiIcon::Chart => {
            painter.line_segment([p(-0.82, 0.72), p(0.82, 0.72)], st);
            painter.line_segment([p(-0.46, 0.72), p(-0.46, -0.10)], st);
            painter.line_segment([p(0.0, 0.72), p(0.0, -0.68)], st);
            painter.line_segment([p(0.46, 0.72), p(0.46, 0.18)], st);
        }
        UiIcon::Users => {
            painter.circle_stroke(p(-0.26, -0.34), (r * 0.28).max(1.5), st);
            painter.line_segment([p(-0.78, 0.70), p(-0.62, 0.20)], st);
            painter.line_segment([p(-0.62, 0.20), p(0.10, 0.20)], st);
            painter.line_segment([p(0.10, 0.20), p(0.26, 0.70)], st);
            painter.circle_stroke(p(0.42, -0.40), (r * 0.21).max(1.2), st);
            painter.line_segment([p(0.32, 0.10), p(0.76, 0.10)], st);
            painter.line_segment([p(0.76, 0.10), p(0.86, 0.56)], st);
        }
        UiIcon::Hash => {
            painter.line_segment([p(-0.78, -0.26), p(0.78, -0.26)], st);
            painter.line_segment([p(-0.78, 0.26), p(0.78, 0.26)], st);
            painter.line_segment([p(-0.26, -0.78), p(-0.42, 0.78)], st);
            painter.line_segment([p(0.38, -0.78), p(0.22, 0.78)], st);
        }
        UiIcon::Mute => {
            painter.line_segment([p(-0.78, -0.78), p(0.78, 0.78)], st);
            painter.circle_stroke(c, r * 0.58, st);
        }
        UiIcon::Spark => {
            painter.line_segment([p(0.0, -0.88), p(0.0, 0.88)], st);
            painter.line_segment([p(-0.88, 0.0), p(0.88, 0.0)], st);
            painter.line_segment([p(-0.46, -0.46), p(0.46, 0.46)], st);
            painter.line_segment([p(0.46, -0.46), p(-0.46, 0.46)], st);
        }
    }
}

/// Square icon-only button with hover background, active tint, and tooltip.
#[allow(dead_code)]
pub fn icon_btn(ui: &mut Ui, th: &Theme, icon: UiIcon, active: bool, size: f32, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let fill = if active {
        with_alpha(th.accent, 0.24)
    } else if resp.hovered() {
        with_alpha(th.text, 0.10)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(6.0), fill);
    }
    if active {
        ui.painter().rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, with_alpha(th.accent, 0.55)));
    }
    let col = if active {
        ensure_readable_fg(th.accent, fill)
    } else if resp.hovered() {
        th.text
    } else {
        th.muted
    };
    paint_ui_icon(ui.painter(), rect.center(), size * 0.62, icon, col);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

// ---------------------------------------------------------------- Pills, Buttons, Avatars

/// Compact pill badge with guaranteed readable contrast.
pub fn pill(ui: &mut Ui, th: &Theme, text: &str, color: Color32, solid: bool) {
    let fill = if solid { color } else { with_alpha(color, 0.18) };
    let approx_bg = if solid { color } else { mix(th.card, color, 0.20) };
    let fg = if solid { contrast(color) } else { ensure_readable_fg(lighten(color, if th.is_light() { 0.0 } else { 0.28 }), approx_bg) };
    let stroke = if solid { Stroke::NONE } else { Stroke::new(1.0_f32, with_alpha(color, 0.45)) };
    let gal = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(9.5), fg);
    let sz = egui::vec2(gal.size().x + 12.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(9.0_f32), fill);
    if stroke != Stroke::NONE {
        ui.painter().rect_stroke(rect, Rounding::same(9.0_f32), stroke);
    }
    ui.painter().galley(
        Pos2::new(rect.center().x - gal.size().x * 0.5, rect.center().y - gal.size().y * 0.5),
        gal,
        fg,
    );
}

/// Subtle ghost action button (fits seamlessly in headers & rails).
pub fn ghost_btn(ui: &mut Ui, th: &Theme, label: &str, active: bool) -> egui::Response {
    let fill = if active { with_alpha(th.accent, 0.22) } else { Color32::TRANSPARENT };
    let fg = if active { ensure_readable_fg(th.text, fill) } else { mix(th.text, th.muted, 0.35) };
    let stroke = if active { Stroke::new(1.0_f32, with_alpha(th.accent, 0.55)) } else { Stroke::NONE };
    let resp = ui.add(
        egui::Button::new(RichText::new(label).size(11.5).strong().color(fg))
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(th.control_rounding()))
            .min_size(Vec2::new(0.0, 26.0)),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Solid accent action button with crisp disabled state (never pale pink sludge).
pub fn accent_btn(ui: &mut Ui, th: &Theme, label: &str, enabled: bool) -> egui::Response {
    let (fill, fg, stroke) = if enabled {
        let g = th.grad_accent(0.18);
        (g, contrast(g), Stroke::NONE)
    } else {
        let bg = mix(th.card, th.text, 0.08);
        (bg, with_alpha(th.muted, 0.72), Stroke::new(1.0_f32, th.border()))
    };
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).size(12.0).strong().color(fg))
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(th.control_rounding()))
            .min_size(Vec2::new(0.0, 30.0)),
    );
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Circular avatar with initials + optional live presence dot.
pub fn avatar(ui: &mut Ui, th: &Theme, label: &str, accent: Color32, dot: Option<Color32>, radius: f32) -> Pos2 {
    let sz = radius * 2.0 + 4.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(sz, sz), Sense::hover());
    let c = rect.center();
    ui.painter().circle_filled(c, radius, accent);
    ui.painter().circle_stroke(c, radius, Stroke::new(1.0_f32, with_alpha(contrast(accent), 0.22)));
    let inits: String = label.chars().filter(|ch| ch.is_alphanumeric()).take(2).collect::<String>().to_uppercase();
    let inits = if inits.is_empty() { "?".to_string() } else { inits };
    ui.painter().text(
        c,
        Align2::CENTER_CENTER,
        inits,
        FontId::proportional((radius * 0.78).max(9.5)),
        contrast(accent),
    );
    if let Some(dc) = dot {
        let dp = Pos2::new(c.x + radius * 0.70, c.y + radius * 0.70);
        let dr = (radius * 0.30).clamp(4.0, 6.2);
        ui.painter().circle_filled(dp, dr + 1.8, darken(th.bg, 0.28));
        ui.painter().circle_filled(dp, dr, dc);
    }
    c
}

// ---------------------------------------------------------------- Inputs

/// Single-line rounded search/text input with crisp focus ring and zero #000000 box.
pub fn text_input(ui: &mut Ui, th: &Theme, text: &mut String, hint: &str, width: f32, has_backdrop: bool) -> egui::Response {
    let bg = well_fill(th, has_backdrop);
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::none()
        .rounding(Rounding::same(th.control_rounding()))
        .inner_margin(Margin::symmetric(10.0, 7.0))
        .show(ui, |ui| {
            ui.set_width((width - 20.0).max(40.0));
            ui.add(
                egui::TextEdit::singleline(text)
                    .frame(false)
                    .hint_text(RichText::new(hint).color(th.muted))
                    .desired_width(ui.available_width()),
            )
        });
    let st = if inner.inner.has_focus() {
        Stroke::new(1.2_f32, with_alpha(th.accent, 0.85))
    } else {
        hairline(th)
    };
    ui.painter().set(slot, Shape::rect_filled(inner.response.rect, Rounding::same(th.control_rounding()), bg));
    ui.painter().rect_stroke(inner.response.rect, Rounding::same(th.control_rounding()), st);
    inner.inner
}

/// Multi-line rounded composer box with crisp focus ring.
pub fn composer_input(ui: &mut Ui, th: &Theme, text: &mut String, hint: &str, max_lines: usize, has_backdrop: bool) -> egui::Response {
    let bg = well_fill(th, has_backdrop);
    let slot = ui.painter().add(Shape::Noop);
    let r = Rounding::same(th.control_rounding() + 2.0);
    let max_h = (max_lines.max(1) as f32) * 19.0 + 4.0;
    let inner = egui::Frame::none()
        .rounding(r)
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt(("composer_scroll", ui.id()))
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .frame(false)
                            .desired_rows(1)
                            .hint_text(RichText::new(hint).color(th.muted))
                            .desired_width(ui.available_width())
                            .char_limit(2000)
                            .clip_text(false),
                    )
                })
                .inner
        });
    let st = if inner.inner.has_focus() {
        Stroke::new(1.3_f32, with_alpha(th.accent, 0.85))
    } else {
        hairline(th)
    };
    ui.painter().set(slot, Shape::rect_filled(inner.response.rect, r, bg));
    ui.painter().rect_stroke(inner.response.rect, r, st);
    inner.inner
}

// ---------------------------------------------------------------- Stacked Bars & Skeletons

/// Stacked Games + Apps progress bar with rounded caps and exact % hover tooltip.
#[allow(dead_code)]
pub fn stacked_bar(ui: &mut Ui, th: &Theme, games_secs: i64, apps_secs: i64, width: f32, height: f32) {
    let w = width.max(24.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, height), Sense::hover());
    let r = height * 0.5;
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(r), with_alpha(th.text, 0.10));

    let g = games_secs.max(0) as f32;
    let a = apps_secs.max(0) as f32;
    let total = g + a;
    if total > 0.5 {
        let gap = if g > 0.5 && a > 0.5 { 2.0 } else { 0.0 };
        let usable = (w - gap).max(height);
        let mut gw = if g > 0.5 { (usable * (g / total)).max(height.min(usable * 0.45)) } else { 0.0 };
        let mut aw = if a > 0.5 { usable - gw } else { 0.0 };
        if a > 0.5 && aw < height {
            aw = height.min(usable * 0.45);
            gw = (usable - aw).max(0.0);
        }
        let mut x = rect.left();
        if gw > 0.5 {
            let gr = Rect::from_min_size(Pos2::new(x, rect.top()), egui::vec2(gw, height));
            let rnd = if aw > 0.5 {
                Rounding { nw: r, sw: r, ne: 2.0, se: 2.0 }
            } else {
                Rounding::same(r)
            };
            p.rect_filled(gr, rnd, th.game);
            x += gw + gap;
        }
        if aw > 0.5 {
            let ar = Rect::from_min_size(Pos2::new(x, rect.top()), egui::vec2(aw, height));
            let rnd = if gw > 0.5 {
                Rounding { nw: 2.0, sw: 2.0, ne: r, se: r }
            } else {
                Rounding::same(r)
            };
            p.rect_filled(ar, rnd, th.app);
        }
        let gp = (g / total) * 100.0;
        let ap = (a / total) * 100.0;
        resp.on_hover_text(format!(
            "Games: {} ({gp:.0}%)  •  Apps: {} ({ap:.0}%)",
            fmt_hm_nice(games_secs),
            fmt_hm_nice(apps_secs)
        ));
    }
}

/// Shimmering skeleton message row shown while a conversation loads (never flashes "No messages yet").
#[allow(dead_code)]
pub fn skeleton_msg(ui: &mut Ui, th: &Theme, seed: usize) {
    let t = if th.reduce_motion {
        0.5
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        let sec = ui.input(|i| i.time) as f32;
        ((sec * 2.8 + seed as f32 * 0.7).sin() * 0.5 + 0.5).clamp(0.0, 1.0)
    };
    let bar_col = with_alpha(th.text, 0.06 + 0.07 * t);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (av, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::hover());
        ui.painter().circle_filled(av.center(), 15.0, bar_col);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let name_w = 88.0 + (seed % 3) as f32 * 24.0;
            let (r1, _) = ui.allocate_exact_size(egui::vec2(name_w, 10.0), Sense::hover());
            ui.painter().rect_filled(r1, Rounding::same(5.0), bar_col);
            let line_w = (ui.available_width() * (0.42 + (seed % 4) as f32 * 0.14)).clamp(120.0, 420.0);
            let (r2, _) = ui.allocate_exact_size(egui::vec2(line_w, 11.0), Sense::hover());
            ui.painter().rect_filled(r2, Rounding::same(5.5), bar_col);
        });
    });
}

// ---------------------------------------------------------------- Inline Markdown Tokenizer

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdSpan {
    Plain(String),
    Bold(String),
    Italic(String),
    Code(String),
    Url(String),
}

/// Lightweight inline markdown parser: `**bold**`, `*italic*`, `` `code` ``, and `http(s)://` URLs.
pub fn parse_markdown_spans(input: &str) -> Vec<MdSpan> {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    let flush = |b: &mut String, out: &mut Vec<MdSpan>| {
        if !b.is_empty() {
            out.push(MdSpan::Plain(std::mem::take(b)));
        }
    };

    while i < len {
        // Inline URL
        let rest: String = chars[i..len.min(i + 8)].iter().collect();
        if rest.starts_with("https://") || rest.starts_with("http://") {
            let start = i;
            while i < len && !chars[i].is_whitespace() {
                i += 1;
            }
            let mut end = i;
            while end > start && matches!(chars[end - 1], '.' | ',' | ')' | '!' | '?' | ';') {
                end -= 1;
            }
            if end > start + 8 {
                flush(&mut buf, &mut out);
                out.push(MdSpan::Url(chars[start..end].iter().collect()));
                i = end;
                continue;
            }
            buf.extend(&chars[start..i]);
            continue;
        }
        // `code`
        if chars[i] == '`' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                if rel > 0 {
                    flush(&mut buf, &mut out);
                    out.push(MdSpan::Code(chars[i + 1..i + 1 + rel].iter().collect()));
                    i += rel + 2;
                    continue;
                }
            }
        }
        // **bold**
        if chars[i] == '*' && i + 1 < len && chars[i + 1] == '*' {
            let mut found = None;
            let mut j = i + 2;
            while j + 1 < len {
                if chars[j] == '*' && chars[j + 1] == '*' {
                    found = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(end) = found {
                if end > i + 2 {
                    flush(&mut buf, &mut out);
                    out.push(MdSpan::Bold(chars[i + 2..end].iter().collect()));
                    i = end + 2;
                    continue;
                }
            }
        }
        // *italic*
        if chars[i] == '*' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '*') {
                if rel > 0 && chars[i + 1] != ' ' {
                    flush(&mut buf, &mut out);
                    out.push(MdSpan::Italic(chars[i + 1..i + 1 + rel].iter().collect()));
                    i += rel + 2;
                    continue;
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush(&mut buf, &mut out);
    out
}

/// Renders rich inline markdown cleanly (single wrapping LayoutJob when no URLs; clickable links when URLs exist).
#[allow(dead_code)]
pub fn render_markdown(ui: &mut Ui, th: &Theme, text: &str, size: f32) {
    let spans = parse_markdown_spans(text);
    let has_url = spans.iter().any(|s| matches!(s, MdSpan::Url(_)));
    if !has_url {
        let mut job = LayoutJob::default();
        for s in spans {
            match s {
                MdSpan::Plain(t) => job.append(&t, 0.0, TextFormat { font_id: FontId::proportional(size), color: th.text, ..Default::default() }),
                MdSpan::Bold(t) => job.append(&t, 0.0, TextFormat { font_id: FontId::proportional(size), color: lighten(th.text, 0.06), ..Default::default() }),
                MdSpan::Italic(t) => job.append(&t, 0.0, TextFormat { font_id: FontId::proportional(size), color: mix(th.text, th.muted, 0.2), italics: true, ..Default::default() }),
                MdSpan::Code(t) => job.append(
                    &format!(" {t} "),
                    0.0,
                    TextFormat {
                        font_id: FontId::new((size - 0.8).max(10.0), FontFamily::Monospace),
                        color: ensure_readable_fg(th.accent, well_fill(th, false)),
                        background: with_alpha(th.text, 0.10),
                        ..Default::default()
                    },
                ),
                MdSpan::Url(_) => {}
            }
        }
        ui.add(egui::Label::new(job).wrap());
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            for s in spans {
                match s {
                    MdSpan::Plain(t) => { ui.label(RichText::new(t).size(size).color(th.text)); }
                    MdSpan::Bold(t) => { ui.label(RichText::new(t).size(size).strong().color(th.text)); }
                    MdSpan::Italic(t) => { ui.label(RichText::new(t).size(size).italics().color(th.text)); }
                    MdSpan::Code(t) => {
                        ui.label(
                            RichText::new(format!(" {t} "))
                                .monospace()
                                .size((size - 0.8).max(10.0))
                                .color(ensure_readable_fg(th.accent, well_fill(th, false)))
                                .background_color(with_alpha(th.text, 0.10)),
                        );
                    }
                    MdSpan::Url(u) => {
                        ui.hyperlink_to(RichText::new(&u).size(size).color(th.info()), &u);
                    }
                }
            }
        });
    }
}

// ---------------------------------------------------------------- Chrome & Modals

/// Clean centered modal frame with dimmed backdrop, ESC close, and Theme-driven obsidian card.
pub fn modal_card(ctx: &egui::Context, th: &Theme, id: &str, title: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let mut keep_open = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let sr = ctx.screen_rect();
            let resp = ui.allocate_rect(sr, Sense::click());
            ui.painter().rect_filled(sr, Rounding::ZERO, Color32::from_black_alpha(165));
            if resp.clicked() {
                keep_open = false;
            }
        });

    egui::Window::new(title)
        .id(egui::Id::new(id))
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(width.min((ctx.screen_rect().width() - 32.0).max(260.0)), 0.0))
        .order(egui::Order::Foreground)
        .frame(
            egui::Frame::none()
                .fill(frosted_panel(th, false, 0.90))
                .stroke(hairline(th))
                .rounding(Rounding::same(14.0))
                .inner_margin(Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(15.5).strong().color(th.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn(ui, th, UiIcon::Close, false, 26.0, "Close (Esc)").clicked() {
                        keep_open = false;
                    }
                });
            });
            ui.add_space(6.0);
            divider(ui, th);
            ui.add_space(10.0);
            let max_h = (ctx.screen_rect().height() - 130.0).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt((id, "body_scroll"))
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    add(ui);
                });
        });
    keep_open
}

/// Draw a horizontal divider line with subtle theme tint.
pub fn divider(ui: &mut Ui, th: &Theme) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, Rounding::ZERO, hairline(th).color);
}

/// Render a tiny vertical active-accent bar along the left edge of a selected row.
pub fn active_left_bar(painter: &egui::Painter, rect: Rect, color: Color32) {
    let bar = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 7.0),
        Pos2::new(rect.left() + 4.0, rect.bottom() - 7.0),
    );
    painter.rect_filled(bar, Rounding::same(2.0), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_hm_nice_formats_cleanly() {
        assert_eq!(fmt_hm_nice(0), "0m");
        assert_eq!(fmt_hm_nice(240), "4m");
        assert_eq!(fmt_hm_nice(3 * 3600 + 42 * 60), "3h 42m");
        assert_eq!(fmt_hm_nice(5 * 3600 + 9 * 60), "5h 09m");
    }

    #[test]
    fn ensure_readable_fg_meets_wcag_aa() {
        let dark_bg = Color32::from_rgb(20, 22, 30);
        let fixed = ensure_readable_fg(Color32::from_rgb(40, 42, 65), dark_bg);
        assert!(wcag_ratio(fixed, dark_bg) >= 4.5);
    }

    #[test]
    fn markdown_parses_bold_italic_code_url() {
        let spans = parse_markdown_spans("Try **GG** and *nice* `cargo run` https://example.com!");
        assert_eq!(
            spans,
            vec![
                MdSpan::Plain("Try ".into()),
                MdSpan::Bold("GG".into()),
                MdSpan::Plain(" and ".into()),
                MdSpan::Italic("nice".into()),
                MdSpan::Plain(" ".into()),
                MdSpan::Code("cargo run".into()),
                MdSpan::Plain(" ".into()),
                MdSpan::Url("https://example.com".into()),
                MdSpan::Plain("!".into()),
            ]
        );
    }
}