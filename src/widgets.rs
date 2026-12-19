//! Reusable painted widgets: vector icons, surface-aware cards, KPI tiles,
//! sparklines, segmented controls, toggles, interactive charts, and donut.

#![allow(dead_code)]

use chrono::{Datelike, NaiveDate};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Margin, Pos2, Rect, RichText,
    Rounding, Sense, Shape, Stroke, Ui,
};

use crate::theme::{contrast, lighten, mix, with_alpha, SurfaceStyle, Theme};

// ---------------------------------------------------------------- backdrop context flag

fn backdrop_flag_id() -> Id {
    Id::new("ui_has_backdrop")
}

/// Call once per frame from `app.rs` so all cards automatically frost over custom backdrops.
pub fn set_backdrop_flag(ctx: &egui::Context, has_backdrop: bool) {
    ctx.data_mut(|d| d.insert_temp(backdrop_flag_id(), has_backdrop));
}

pub fn has_backdrop_flag(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(backdrop_flag_id())).unwrap_or(false)
}

fn fid(th: &Theme, size: f32) -> FontId {
    FontId::proportional((size * th.font_scale).max(8.5))
}

// ---------------------------------------------------------------- formatters

pub fn fmt_dur(secs: i64) -> String {
    let s = secs.max(0);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {sec:02}s")
    } else {
        format!("{sec}s")
    }
}

/// Compact "2h05" form (no seconds) for tight spaces like calendar cells and axes.
pub fn fmt_hm(secs: i64) -> String {
    let m = secs.max(0) / 60;
    if m >= 60 {
        format!("{}h{:02}", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

pub fn fmt_short(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{:.1}h", s as f32 / 3600.0)
    } else if s >= 60 {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

pub fn fmt_pct(part: i64, total: i64) -> String {
    if total <= 0 {
        "0%".to_string()
    } else {
        format!("{:.0}%", (part.max(0) as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
    }
}

// ---------------------------------------------------------------- vector icons

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Overview,
    Games,
    Apps,
    History,
    Insights,
    Appearance,
    Overlay,
    Settings,
    Search,
    Play,
    Pause,
    Clock,
    Flame,
    Sparkles,
    ChevronLeft,
    ChevronRight,
    Folder,
    Download,
    Database,
    Trash,
    Dice,
    Reset,
    Check,
    Warning,
    Target,
    Zap,
    Shield,
    Sliders,
    Eye,
    Friends,
    Chat,
}

pub fn paint_icon(painter: &egui::Painter, c: Pos2, size: f32, icon: Icon, color: Color32, width: f32) {
    let r = size * 0.42;
    let st = Stroke::new(width, color);
    let p = |x: f32, y: f32| pos2(c.x + x * r, c.y + y * r);

    match icon {
        Icon::Friends => {
            painter.circle_stroke(p(-0.26, -0.34), (r * 0.28).max(1.5), st);
            painter.line_segment([p(-0.82, 0.72), p(-0.70, 0.24)], st);
            painter.line_segment([p(-0.70, 0.24), p(0.18, 0.24)], st);
            painter.line_segment([p(0.18, 0.24), p(0.30, 0.72)], st);
            painter.circle_stroke(p(0.42, -0.44), (r * 0.21).max(1.2), st);
            painter.line_segment([p(0.34, 0.08), p(0.76, 0.08)], st);
            painter.line_segment([p(0.76, 0.08), p(0.86, 0.56)], st);
        }
        Icon::Chat => {
            painter.rect_stroke(Rect::from_min_max(p(-0.86, -0.72), p(0.86, 0.36)), Rounding::same(r * 0.30), st);
            painter.line_segment([p(-0.42, 0.36), p(-0.62, 0.78)], st);
            painter.line_segment([p(-0.62, 0.78), p(-0.02, 0.36)], st);
            painter.line_segment([p(-0.46, -0.32), p(0.46, -0.32)], st);
            painter.line_segment([p(-0.46, 0.02), p(0.16, 0.02)], st);
        }
        Icon::Overview => {
            let g = 0.14;
            let s = 0.78;
            painter.rect_stroke(Rect::from_min_max(p(-0.92, -0.92), p(-0.92 + s, -0.92 + s)), Rounding::same(2.0), st);
            painter.rect_stroke(Rect::from_min_max(p(g, -0.92), p(0.92, -0.92 + s)), Rounding::same(2.0), st);
            painter.rect_stroke(Rect::from_min_max(p(-0.92, g), p(-0.92 + s, 0.92)), Rounding::same(2.0), st);
            painter.rect_stroke(Rect::from_min_max(p(g, g), p(0.92, 0.92)), Rounding::same(2.0), st);
        }
        Icon::Games => {
            painter.rect_stroke(Rect::from_min_max(p(-0.95, -0.52), p(0.95, 0.62)), Rounding::same(r * 0.46), st);
            painter.line_segment([p(-0.56, 0.05), p(-0.18, 0.05)], st);
            painter.line_segment([p(-0.37, -0.14), p(-0.37, 0.24)], st);
            painter.circle_filled(p(0.36, -0.12), (r * 0.13).max(1.2), color);
            painter.circle_filled(p(0.58, 0.18), (r * 0.13).max(1.2), color);
        }
        Icon::Apps => {
            painter.rect_stroke(Rect::from_min_max(p(-0.92, -0.78), p(0.92, 0.78)), Rounding::same(2.5), st);
            painter.line_segment([p(-0.92, -0.26), p(0.92, -0.26)], st);
            painter.circle_filled(p(-0.56, -0.52), (r * 0.10).max(1.0), color);
            painter.circle_filled(p(-0.26, -0.52), (r * 0.10).max(1.0), color);
        }
        Icon::History => {
            painter.rect_stroke(Rect::from_min_max(p(-0.88, -0.66), p(0.88, 0.88)), Rounding::same(2.5), st);
            painter.line_segment([p(-0.88, -0.18), p(0.88, -0.18)], st);
            painter.line_segment([p(-0.42, -0.92), p(-0.42, -0.44)], st);
            painter.line_segment([p(0.42, -0.92), p(0.42, -0.44)], st);
            painter.rect_filled(Rect::from_min_max(p(-0.48, 0.18), p(-0.14, 0.50)), Rounding::same(1.0), color);
        }
        Icon::Insights => {
            painter.line_segment([p(-0.85, 0.82), p(0.85, 0.82)], st);
            painter.line_segment([p(-0.56, 0.82), p(-0.56, 0.18)], Stroke::new(width + 0.5, color));
            painter.line_segment([p(0.0, 0.82), p(0.0, -0.35)], Stroke::new(width + 0.5, color));
            painter.line_segment([p(0.56, 0.82), p(0.56, -0.78)], Stroke::new(width + 0.5, color));
        }
        Icon::Appearance => {
            painter.circle_stroke(c, r * 0.88, st);
            painter.circle_filled(p(-0.34, -0.28), (r * 0.14).max(1.2), color);
            painter.circle_filled(p(0.18, -0.42), (r * 0.14).max(1.2), color);
            painter.circle_filled(p(0.46, 0.05), (r * 0.14).max(1.2), color);
            painter.circle_filled(p(-0.14, 0.42), (r * 0.14).max(1.2), color);
        }
        Icon::Overlay => {
            painter.rect_stroke(Rect::from_min_max(p(-0.92, -0.76), p(0.92, 0.76)), Rounding::same(2.5), st);
            painter.rect_filled(Rect::from_min_max(p(0.02, -0.42), p(0.66, 0.12)), Rounding::same(1.5), color);
        }
        Icon::Settings => {
            painter.circle_stroke(c, r * 0.34, st);
            painter.circle_stroke(c, r * 0.68, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                painter.line_segment(
                    [pos2(c.x + a.cos() * r * 0.68, c.y + a.sin() * r * 0.68), pos2(c.x + a.cos() * r * 0.96, c.y + a.sin() * r * 0.96)],
                    st,
                );
            }
        }
        Icon::Search => {
            painter.circle_stroke(p(-0.18, -0.18), r * 0.56, st);
            painter.line_segment([p(0.24, 0.24), p(0.86, 0.86)], st);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![p(-0.46, -0.76), p(0.80, 0.0), p(-0.46, 0.76)], color, Stroke::NONE));
        }
        Icon::Pause => {
            painter.rect_filled(Rect::from_min_max(p(-0.56, -0.72), p(-0.18, 0.72)), Rounding::same(1.2), color);
            painter.rect_filled(Rect::from_min_max(p(0.18, -0.72), p(0.56, 0.72)), Rounding::same(1.2), color);
        }
        Icon::Clock => {
            painter.circle_stroke(c, r * 0.88, st);
            painter.line_segment([c, p(0.0, -0.52)], st);
            painter.line_segment([c, p(0.42, 0.16)], st);
        }
        Icon::Flame => {
            let pts = vec![
                p(0.0, -0.92), p(0.48, -0.25), p(0.70, 0.28),
                p(0.42, 0.78), p(0.0, 0.90), p(-0.42, 0.78),
                p(-0.70, 0.28), p(-0.42, -0.12), p(-0.18, -0.45), p(0.0, -0.92),
            ];
            painter.add(Shape::line(pts, st));
            painter.circle_filled(p(0.0, 0.36), (r * 0.20).max(1.4), color);
        }
        Icon::Sparkles => {
            let star = vec![
                p(0.0, -0.92), p(0.24, -0.24), p(0.92, 0.0), p(0.24, 0.24),
                p(0.0, 0.92), p(-0.24, 0.24), p(-0.92, 0.0), p(-0.24, -0.24), p(0.0, -0.92),
            ];
            painter.add(Shape::line(star, st));
        }
        Icon::ChevronLeft => {
            painter.add(Shape::line(vec![p(0.32, -0.68), p(-0.38, 0.0), p(0.32, 0.68)], st));
        }
        Icon::ChevronRight => {
            painter.add(Shape::line(vec![p(-0.32, -0.68), p(0.38, 0.0), p(-0.32, 0.68)], st));
        }
        Icon::Folder => {
            let pts = vec![
                p(-0.92, 0.74), p(-0.92, -0.68), p(-0.22, -0.68),
                p(0.0, -0.40), p(0.92, -0.40), p(0.92, 0.74), p(-0.92, 0.74),
            ];
            painter.add(Shape::line(pts, st));
        }
        Icon::Download => {
            painter.line_segment([p(0.0, -0.82), p(0.0, 0.36)], st);
            painter.add(Shape::line(vec![p(-0.46, -0.10), p(0.0, 0.38), p(0.46, -0.10)], st));
            painter.line_segment([p(-0.80, 0.78), p(0.80, 0.78)], st);
        }
        Icon::Database => {
            painter.rect_stroke(Rect::from_min_max(p(-0.76, -0.78), p(0.76, 0.78)), Rounding::same(r * 0.36), st);
            painter.line_segment([p(-0.76, -0.22), p(0.76, -0.22)], st);
            painter.line_segment([p(-0.76, 0.28), p(0.76, 0.28)], st);
        }
        Icon::Trash => {
            painter.line_segment([p(-0.80, -0.52), p(0.80, -0.52)], st);
            painter.line_segment([p(-0.30, -0.82), p(0.30, -0.82)], st);
            painter.add(Shape::line(vec![p(-0.60, -0.52), p(-0.48, 0.84), p(0.48, 0.84), p(0.60, -0.52)], st));
            painter.line_segment([p(0.0, -0.22), p(0.0, 0.56)], st);
        }
        Icon::Dice => {
            painter.rect_stroke(Rect::from_min_max(p(-0.82, -0.82), p(0.82, 0.82)), Rounding::same(r * 0.30), st);
            for (x, y) in [(-0.38, -0.38), (0.38, 0.38), (0.0, 0.0)] {
                painter.circle_filled(p(x, y), (r * 0.14).max(1.2), color);
            }
        }
        Icon::Reset => {
            arc(painter, c, r * 0.74, -2.5, 1.7, st);
            painter.add(Shape::line(vec![p(-0.88, -0.68), p(-0.56, -0.22), p(-0.14, -0.54)], st));
        }
        Icon::Check => {
            painter.add(Shape::line(vec![p(-0.74, 0.05), p(-0.20, 0.58), p(0.78, -0.52)], st));
        }
        Icon::Warning => {
            painter.add(Shape::line(vec![p(0.0, -0.84), p(0.88, 0.74), p(-0.88, 0.74), p(0.0, -0.84)], st));
            painter.line_segment([p(0.0, -0.24), p(0.0, 0.24)], st);
            painter.circle_filled(p(0.0, 0.50), (r * 0.10).max(1.1), color);
        }
        Icon::Target => {
            painter.circle_stroke(c, r * 0.88, st);
            painter.circle_stroke(c, r * 0.48, st);
            painter.circle_filled(c, (r * 0.17).max(1.5), color);
        }
        Icon::Zap => {
            painter.add(Shape::line(vec![p(0.18, -0.90), p(-0.56, 0.06), p(0.04, 0.06), p(-0.18, 0.90), p(0.56, -0.06), p(-0.04, -0.06), p(0.18, -0.90)], st));
        }
        Icon::Shield => {
            painter.add(Shape::line(vec![p(0.0, -0.90), p(0.78, -0.52), p(0.68, 0.28), p(0.0, 0.90), p(-0.68, 0.28), p(-0.78, -0.52), p(0.0, -0.90)], st));
        }
        Icon::Sliders => {
            for (y, kx) in [(-0.52, -0.28), (0.0, 0.36), (0.52, -0.10)] {
                painter.line_segment([p(-0.86, y), p(0.86, y)], st);
                painter.circle_filled(p(kx, y), (r * 0.20).max(1.6), color);
            }
        }
        Icon::Eye => {
            painter.add(Shape::line(vec![p(-0.92, 0.0), p(-0.36, -0.52), p(0.36, -0.52), p(0.92, 0.0), p(0.36, 0.52), p(-0.36, 0.52), p(-0.92, 0.0)], st));
            painter.circle_filled(c, (r * 0.24).max(1.6), color);
        }
    }
}

// ---------------------------------------------------------------- cards & surfaces

pub fn card_styled<R>(
    ui: &mut Ui,
    th: &Theme,
    margin: f32,
    accent_override: Option<Color32>,
    top_bar: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let has_backdrop = has_backdrop_flag(ui.ctx());
    let cr = th.card_rounding();
    let accent = accent_override.unwrap_or(th.accent);
    let fill = th.card_fill(has_backdrop);
    let border_col = if accent_override.is_some() {
        mix(th.border(), accent, 0.55)
    } else {
        th.border()
    };
    let border_w = match th.surface {
        SurfaceStyle::Outlined => 1.25_f32,
        SurfaceStyle::Neon => 1.15_f32,
        SurfaceStyle::Flat => 0.75_f32,
        _ => 1.0_f32,
    };

    let out = egui::Frame::none()
        .fill(fill)
        .rounding(Rounding::same(cr))
        .stroke(Stroke::new(border_w, border_col))
        .inner_margin(Margin::same(margin))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(ui.available_width());
                add(ui)
            })
            .inner
        });

    let rect = out.response.rect;
    let p = ui.painter();

    // Soft outer rim glow for Neon style or explicit accent cards.
    if (th.surface == SurfaceStyle::Neon || accent_override.is_some()) && th.glow_strength > 0.05 {
        p.rect_stroke(rect.expand(1.5), Rounding::same(cr + 1.5), Stroke::new(1.5_f32, th.glow(accent, 0.26)));
        p.rect_stroke(rect.expand(3.5), Rounding::same(cr + 3.5), Stroke::new(2.0_f32, th.glow(accent, 0.10)));
    }

    // Top specular glass highlight for Elevated & Glass surfaces.
    if matches!(th.surface, SurfaceStyle::Elevated | SurfaceStyle::Glass) {
        let hi_alpha = if th.is_light() { 0.55 } else { 0.10 };
        let inset = cr.max(6.0).min(rect.width() * 0.4);
        p.line_segment(
            [pos2(rect.left() + inset, rect.top() + 0.9), pos2(rect.right() - inset, rect.top() + 0.9)],
            Stroke::new(1.0_f32, with_alpha(Color32::WHITE, hi_alpha)),
        );
    }

    // Optional slim accent top bar for KPI / hero cards.
    if top_bar {
        let inset = (cr * 0.9).max(8.0).min(rect.width() * 0.35);
        p.line_segment(
            [pos2(rect.left() + inset, rect.top() + 1.0), pos2(rect.right() - inset, rect.top() + 1.0)],
            Stroke::new(2.2_f32, accent),
        );
    }

    out.inner
}

pub fn card_with<R>(ui: &mut Ui, th: &Theme, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_styled(ui, th, margin, None, false, add)
}

pub fn card<R>(ui: &mut Ui, th: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_styled(ui, th, th.card_pad(), None, false, add)
}

pub fn card_glow<R>(ui: &mut Ui, th: &Theme, color: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_styled(ui, th, th.card_pad(), Some(color), true, add)
}

pub fn card_well<R>(ui: &mut Ui, th: &Theme, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(th.cell())
        .rounding(Rounding::same(th.control_rounding()))
        .stroke(Stroke::new(1.0_f32, with_alpha(th.border(), 0.7)))
        .inner_margin(Margin::same(margin))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

// ---------------------------------------------------------------- typography & badges

pub fn section_title(ui: &mut Ui, th: &Theme, text: &str) {
    ui.label(RichText::new(text).font(fid(th, 14.5)).strong().color(th.text));
}

pub fn section_header(ui: &mut Ui, th: &Theme, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        let (tick, _) = ui.allocate_exact_size(vec2(3.0, 14.0 * th.font_scale), Sense::hover());
        ui.painter().rect_filled(tick, Rounding::same(2.0), th.accent);
        ui.label(RichText::new(title).font(fid(th, 15.0)).strong().color(th.text));
    });
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).font(fid(th, 11.5)).color(th.muted));
    }
}

pub fn badge_pill(ui: &mut Ui, th: &Theme, text: &str, color: Color32) {
    let font = fid(th, 10.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), color);
    let size = galley.size() + vec2(12.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let bg = with_alpha(color, if th.is_light() { 0.14 } else { 0.18 });
    ui.painter().rect_filled(rect, Rounding::same(99.0), bg);
    ui.painter().rect_stroke(rect, Rounding::same(99.0), Stroke::new(1.0_f32, with_alpha(color, 0.45)));
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, color);
}

pub fn kbd_pill(ui: &mut Ui, th: &Theme, keys: &str) {
    let font = fid(th, 10.0);
    let galley = ui.painter().layout_no_wrap(keys.to_string(), font, th.muted);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(5.0), th.elevated());
    ui.painter().rect_stroke(rect, Rounding::same(5.0), Stroke::new(1.0_f32, th.border()));
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, th.muted);
}

pub fn live_dot(ui: &mut Ui, th: &Theme, color: Color32, radius: f32, pulse: bool) {
    let side = (radius * 3.0).max(10.0);
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let c = rect.center();
    if pulse && !th.reduce_motion {
        let t = ui.input(|i| i.time) as f32;
        let wave = (t * 2.6).sin() * 0.5 + 0.5;
        ui.painter().circle_filled(c, radius + wave * radius * 0.85, with_alpha(color, 0.14 + 0.22 * (1.0 - wave)));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(90));
    }
    ui.painter().circle_filled(c, radius, color);
}

pub fn empty_state(ui: &mut Ui, th: &Theme, icon: Icon, title: &str, subtitle: &str) {
    ui.add_space(10.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter().rect_filled(rect, Rounding::same(12.0), th.cell());
        ui.painter().rect_stroke(rect, Rounding::same(12.0), Stroke::new(1.0_f32, th.border()));
        paint_icon(ui.painter(), rect.center(), 22.0, icon, th.muted, 1.7);
        ui.add_space(6.0);
        ui.label(RichText::new(title).font(fid(th, 13.5)).strong().color(th.text));
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).font(fid(th, 11.5)).color(th.muted));
        }
    });
    ui.add_space(10.0);
}

// ---------------------------------------------------------------- KPI & sparkline

pub fn stat_card(ui: &mut Ui, th: &Theme, title: &str, secs: i64, color: Color32, sub: Option<(String, Color32)>) {
    let delta = sub.as_ref().map(|(t, c)| (t.as_str(), *c));
    kpi_card(ui, th, title, &fmt_dur(secs), color, Icon::Clock, delta, &[]);
}

#[allow(clippy::too_many_arguments)]
pub fn kpi_card(
    ui: &mut Ui,
    th: &Theme,
    title: &str,
    value: &str,
    color: Color32,
    icon: Icon,
    delta: Option<(&str, Color32)>,
    spark: &[f32],
) {
    card_styled(ui, th, th.card_pad(), None, false, |ui| {
        // Subtle left-top corner accent bar for quick visual scanning.
        let rect = ui.max_rect();
        ui.painter().line_segment(
            [pos2(rect.left(), rect.top() - th.card_pad() + 1.0), pos2((rect.left() + 42.0).min(rect.right()), rect.top() - th.card_pad() + 1.0)],
            Stroke::new(2.2_f32, color),
        );

        ui.horizontal(|ui| {
            let (ib, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            ui.painter().rect_filled(ib, Rounding::same(7.0), with_alpha(color, if th.is_light() { 0.14 } else { 0.18 }));
            paint_icon(ui.painter(), ib.center(), 14.0, icon, color, 1.6);
            ui.label(RichText::new(title).font(fid(th, 12.0)).color(th.muted));
        });

        ui.add_space(6.0);
        ui.label(RichText::new(value).font(fid(th, 27.0)).strong().color(color));
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            if let Some((txt, col)) = delta {
                badge_pill(ui, th, txt, col);
            } else {
                ui.label(RichText::new(" ").font(fid(th, 11.0)));
            }
        });

        if spark.len() >= 2 {
            ui.add_space(6.0);
            sparkline(ui, th, spark, color, 26.0);
        }
    });
}

pub fn sparkline(ui: &mut Ui, th: &Theme, values: &[f32], color: Color32, height: f32) {
    if values.len() < 2 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter_at(rect);
    let max = values.iter().copied().fold(0.0_f32, f32::max).max(0.001);
    let pad = 3.0;
    let w = (rect.width() - pad * 2.0).max(1.0);
    let h = (rect.height() - pad * 2.0).max(1.0);

    let pts: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = rect.left() + pad + w * (i as f32 / (values.len() - 1) as f32);
            let y = rect.bottom() - pad - h * (v.clamp(0.0, max) / max);
            pos2(x, y)
        })
        .collect();

    // Soft area fill bands under each segment.
    let fill_col = with_alpha(color, if th.is_light() { 0.14 } else { 0.18 });
    for win in pts.windows(2) {
        let poly = vec![
            win[0],
            win[1],
            pos2(win[1].x, rect.bottom() - pad),
            pos2(win[0].x, rect.bottom() - pad),
        ];
        p.add(Shape::convex_polygon(poly, fill_col, Stroke::NONE));
    }
    p.add(Shape::line(pts.clone(), Stroke::new(1.8_f32, color)));
    if let Some(last) = pts.last() {
        p.circle_filled(*last, 3.0, color);
        p.circle_stroke(*last, 5.0, Stroke::new(1.0_f32, with_alpha(color, 0.35)));
    }
}

// ---------------------------------------------------------------- bars

pub fn bar(ui: &mut Ui, th: &Theme, frac: f32, color: Color32, width: f32, height: f32) {
    bar_gradient(ui, th, frac, color, lighten(color, 0.16), width, height);
}

pub fn bar_gradient(ui: &mut Ui, th: &Theme, frac: f32, c0: Color32, c1: Color32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(10.0), height), Sense::hover());
    let r = height / 2.0;
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(r), th.cell());

    let f = frac.clamp(0.0, 1.0);
    if f <= 0.001 {
        return;
    }
    let fw = (rect.width() * f).max(height.min(rect.width()));
    let fill_rect = Rect::from_min_size(rect.min, vec2(fw, height));

    if fw < 20.0 {
        p.rect_filled(fill_rect, Rounding::same(r), mix(c0, c1, 0.5));
    } else {
        let steps = ((fw / 14.0).ceil() as usize).clamp(2, 16);
        let sw = fw / steps as f32;
        for i in 0..steps {
            let t = i as f32 / (steps - 1) as f32;
            let x0 = fill_rect.left() + i as f32 * sw;
            let x1 = if i == steps - 1 { fill_rect.right() } else { x0 + sw + 0.6 };
            let rr = if i == 0 {
                Rounding { nw: r, sw: r, ne: 0.0, se: 0.0 }
            } else if i == steps - 1 {
                Rounding { nw: 0.0, sw: 0.0, ne: r, se: r }
            } else {
                Rounding::ZERO
            };
            p.rect_filled(Rect::from_min_max(pos2(x0, fill_rect.top()), pos2(x1, fill_rect.bottom())), rr, mix(c0, c1, t));
        }
    }

    if th.glow_strength > 0.15 && height >= 8.0 {
        p.rect_stroke(fill_rect, Rounding::same(r), Stroke::new(1.0_f32, th.glow(c1, 0.25)));
    }
}

// ---------------------------------------------------------------- interactive controls

pub fn chip(ui: &mut Ui, th: &Theme, label: &str, selected: bool) -> bool {
    let font = fid(th, 12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, th.text);
    let size = galley.size() + vec2(22.0, 10.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let sel_t = ui.ctx().animate_bool_with_time(resp.id.with("sel"), selected, th.anim_time(0.14));
    let hov_t = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered() && !selected, th.anim_time(0.10));

    let base_fill = mix(th.cell(), th.hover_fill(), hov_t);
    let fill = mix(base_fill, th.accent, sel_t);
    let border = mix(th.border(), th.accent, sel_t.max(hov_t * 0.6));
    let fg = mix(th.text, contrast(th.accent), sel_t);

    let p = ui.painter();
    if sel_t > 0.1 && th.glow_strength > 0.1 {
        p.rect_stroke(rect.expand(1.5), Rounding::same(99.0), Stroke::new(1.5_f32, th.glow(th.accent, 0.28 * sel_t)));
    }
    p.rect_filled(rect, Rounding::same(99.0), fill);
    p.rect_stroke(rect, Rounding::same(99.0), Stroke::new(1.0_f32, border));
    p.galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.clicked()
}

pub fn primary_button(ui: &mut Ui, th: &Theme, label: &str) -> bool {
    let font = fid(th, 13.0);
    let fg = contrast(th.accent);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = vec2(galley.size().x + 26.0, galley.size().y + 13.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fill = if resp.is_pointer_button_down_on() {
        mix(th.accent, th.accent_alt, 0.45)
    } else if resp.hovered() {
        lighten(th.accent, 0.08)
    } else {
        th.accent
    };
    let r = Rounding::same(th.control_rounding());
    let p = ui.painter();
    if th.glow_strength > 0.1 {
        p.rect_stroke(rect.expand(if resp.hovered() { 2.5 } else { 1.2 }), r, Stroke::new(2.0_f32, th.glow(th.accent, if resp.hovered() { 0.36 } else { 0.18 })));
    }
    p.rect_filled(rect, r, fill);
    p.line_segment(
        [pos2(rect.left() + 8.0, rect.top() + 1.0), pos2(rect.right() - 8.0, rect.top() + 1.0)],
        Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.32)),
    );
    p.galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.clicked()
}

pub fn secondary_button(ui: &mut Ui, th: &Theme, label: &str) -> bool {
    icon_button(ui, th, None, label, false)
}

pub fn danger_button(ui: &mut Ui, th: &Theme, label: &str) -> bool {
    let col = th.danger();
    let fg = contrast(col);
    ui.add(
        egui::Button::new(RichText::new(label).strong().font(fid(th, 13.0)).color(fg))
            .fill(col)
            .stroke(Stroke::new(1.0_f32, lighten(col, 0.12)))
            .rounding(Rounding::same(th.control_rounding())),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}

pub fn icon_button(ui: &mut Ui, th: &Theme, icon: Option<Icon>, label: &str, active: bool) -> bool {
    let font = fid(th, 12.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, th.text);
    let extra_w = if icon.is_some() { 20.0 } else { 0.0 };
    let size = vec2(galley.size().x + extra_w + 22.0, (galley.size().y + 12.0).max(28.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let fill = if active {
        th.active_fill()
    } else if resp.hovered() {
        th.hover_fill()
    } else {
        th.cell()
    };
    let border = if active || resp.hovered() { th.border_strong() } else { th.border() };
    let r = Rounding::same(th.control_rounding());
    let p = ui.painter();
    p.rect_filled(rect, r, fill);
    p.rect_stroke(rect, r, Stroke::new(1.0_f32, border));

    let content_w = galley.size().x + extra_w;
    let start_x = rect.center().x - content_w * 0.5;
    let fg = if active { th.accent } else { th.text };
    if let Some(ic) = icon {
        paint_icon(p, pos2(start_x + 7.0, rect.center().y), 14.0, ic, fg, 1.5);
    }
    p.galley(pos2(start_x + extra_w, rect.center().y - galley.size().y * 0.5), galley, th.text);
    resp.clicked()
}

/// Sliding pill segmented control. Returns `Some(selected_value)` when changed.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    th: &Theme,
    id_salt: &str,
    items: &[(T, &str)],
    current: T,
) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let font = fid(th, 12.5);
    let max_label_w = items
        .iter()
        .map(|(_, l)| ui.painter().layout_no_wrap((*l).to_string(), font.clone(), th.text).size().x)
        .fold(40.0_f32, f32::max);
    let seg_w = (max_label_w + 20.0).max(56.0);
    let h = 28.0 * th.font_scale.max(0.95);
    let pad = 3.0;
    let total_w = seg_w * items.len() as f32 + pad * 2.0;

    let (outer, _) = ui.allocate_exact_size(vec2(total_w, h + pad * 2.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(outer, Rounding::same(99.0), th.cell());
    p.rect_stroke(outer, Rounding::same(99.0), Stroke::new(1.0_f32, th.border()));

    let active_idx = items.iter().position(|(v, _)| *v == current).unwrap_or(0);
    let anim_idx = ui.ctx().animate_value_with_time(ui.id().with(("seg", id_salt)), active_idx as f32, th.anim_time(0.16));
    let thumb = Rect::from_min_size(pos2(outer.left() + pad + anim_idx * seg_w, outer.top() + pad), vec2(seg_w, h));
    if th.glow_strength > 0.1 {
        p.rect_stroke(thumb.expand(1.0), Rounding::same(99.0), Stroke::new(1.4_f32, th.glow(th.accent, 0.25)));
    }
    p.rect_filled(thumb, Rounding::same(99.0), th.accent);

    let mut picked = None;
    for (i, (val, label)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(outer.left() + pad + i as f32 * seg_w, outer.top() + pad), vec2(seg_w, h));
        let resp = ui.interact(cell, ui.id().with(("seg_btn", id_salt, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let dist = (anim_idx - i as f32).abs().clamp(0.0, 1.0);
        let fg = mix(contrast(th.accent), if resp.hovered() { th.text } else { th.muted }, dist);
        let galley = p.layout_no_wrap((*label).to_string(), font.clone(), fg);
        p.galley(cell.center() - galley.size() * 0.5, galley, fg);
        if resp.clicked() && *val != current {
            picked = Some(*val);
        }
    }
    picked
}

pub fn toggle_switch(ui: &mut Ui, th: &Theme, on: &mut bool) -> egui::Response {
    let size = vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, th.anim_time(0.14));
    let track_fill = mix(th.cell(), th.accent, t);
    let border = mix(th.border(), th.accent, t);
    let p = ui.painter();
    if t > 0.1 && th.glow_strength > 0.1 {
        p.rect_stroke(rect.expand(1.2), Rounding::same(99.0), Stroke::new(1.2_f32, th.glow(th.accent, 0.25 * t)));
    }
    p.rect_filled(rect, Rounding::same(99.0), track_fill);
    p.rect_stroke(rect, Rounding::same(99.0), Stroke::new(1.0_f32, border));
    let r = (size.y - 6.0) * 0.5;
    let cx = rect.left() + 3.0 + r + t * (size.x - 6.0 - r * 2.0);
    let knob_col = if t > 0.5 { contrast(th.accent) } else { mix(th.muted, th.text, 0.55) };
    p.circle_filled(pos2(cx, rect.center().y), r, knob_col);
    resp
}

pub fn toggle_row(ui: &mut Ui, th: &Theme, title: &str, subtitle: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(fid(th, 13.0)).color(th.text));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).font(fid(th, 11.0)).color(th.muted));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, th, on).changed() {
                changed = true;
            }
        });
    });
    changed
}

// ---------------------------------------------------------------- charts & donut

pub fn day_chart(ui: &mut Ui, th: &Theme, data: &[(NaiveDate, i64, i64)], height: f32) {
    let n = data.len().max(1);
    let max = data.iter().map(|(_, g, a)| g + a).max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let left = 46.0;
    let base = rect.bottom() - 22.0;
    let avail = (rect.height() - 34.0).max(10.0);
    let slot = (rect.width() - left) / n as f32;

    for i in 0..=2 {
        let y = base - avail * i as f32 / 2.0;
        let col = if i == 0 { th.border_strong() } else { with_alpha(th.border(), 0.7) };
        painter.line_segment([pos2(rect.left() + left, y), pos2(rect.right(), y)], Stroke::new(1.0_f32, col));
        painter.text(
            pos2(rect.left() + left - 7.0, y),
            Align2::RIGHT_CENTER,
            fmt_hm((max as i64) * i / 2),
            fid(th, 10.5),
            th.muted,
        );
    }

    let step = ((n as f32 / 9.0).ceil() as usize).max(1);
    let r = (slot * 0.18).min(5.0);
    for (i, (day, g, a)) in data.iter().enumerate() {
        let col_rect = Rect::from_min_max(
            pos2(rect.left() + left + slot * i as f32, rect.top() + 4.0),
            pos2(rect.left() + left + slot * (i + 1) as f32, base),
        );
        let hovered = ui.rect_contains_pointer(col_rect);
        if hovered {
            painter.rect_filled(col_rect.shrink2(vec2(1.0, 0.0)), Rounding::same(4.0), with_alpha(th.accent, if th.is_light() { 0.08 } else { 0.10 }));
        }

        let bw = (slot * 0.62).max(2.0);
        let x = col_rect.center().x - bw * 0.5;
        let ah = avail * (*a as f32) / max;
        let gh = avail * (*g as f32) / max;
        let gap = if *a > 0 && *g > 0 && ah > 3.0 && gh > 3.0 { 2.0 } else { 0.0 };

        let app_col = if hovered { lighten(th.app, 0.12) } else { th.app };
        let game_col = if hovered { lighten(th.game, 0.12) } else { th.game };

        if *a > 0 {
            let h = ah.max(2.0);
            painter.rect_filled(Rect::from_min_size(pos2(x, base - h), vec2(bw, h)), Rounding::same(r.min(h * 0.4)), app_col);
        }
        if *g > 0 {
            let h = (gh - gap).max(2.0);
            painter.rect_filled(Rect::from_min_size(pos2(x, base - ah - gh), vec2(bw, h)), Rounding::same(r.min(h * 0.4)), game_col);
        }

        if i % step == 0 || n <= 7 || i == n - 1 {
            let label = if n <= 7 { day.format("%a").to_string() } else { format!("{} {}", day.day(), day.format("%b")) };
            painter.text(
                pos2(col_rect.center().x, base + 6.0),
                Align2::CENTER_TOP,
                label,
                fid(th, 10.5),
                if hovered { th.text } else { th.muted },
            );
        }

        ui.interact(col_rect, ui.id().with(("daybar", i)), Sense::hover()).on_hover_text(format!(
            "{}\nTotal  {}\nGames  {} ({})\nApps   {} ({})",
            day.format("%a, %d %b %Y"),
            fmt_dur(g + a),
            fmt_dur(*g),
            fmt_pct(*g, g + a),
            fmt_dur(*a),
            fmt_pct(*a, g + a),
        ));
    }
}

pub fn simple_bars(ui: &mut Ui, th: &Theme, data: &[(String, i64)], color: Color32, height: f32, label_every: usize) {
    let n = data.len().max(1);
    let max = data.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let base = rect.bottom() - 20.0;
    let avail = (rect.height() - 28.0).max(10.0);
    let slot = rect.width() / n as f32;

    for (i, (label, v)) in data.iter().enumerate() {
        let hit = Rect::from_min_max(pos2(rect.left() + slot * i as f32, rect.top()), pos2(rect.left() + slot * (i + 1) as f32, base));
        let hovered = ui.rect_contains_pointer(hit);
        let bw = (slot * 0.68).max(2.0);
        let x = hit.center().x - bw * 0.5;
        let h = avail * (*v as f32) / max;

        painter.rect_filled(Rect::from_min_size(pos2(x, base - avail), vec2(bw, avail)), Rounding::same(3.5), with_alpha(th.cell(), if hovered { 1.0 } else { 0.72 }));
        if *v > 0 {
            let bh = h.max(2.0);
            let bar_col = if hovered { lighten(color, 0.14) } else { color };
            let br = Rect::from_min_size(pos2(x, base - bh), vec2(bw, bh));
            painter.rect_filled(br, Rounding::same(3.5), bar_col);
            if hovered && th.glow_strength > 0.1 {
                painter.rect_stroke(br.expand(1.0), Rounding::same(4.0), Stroke::new(1.5_f32, th.glow(color, 0.35)));
            }
        }
        if i % label_every.max(1) == 0 {
            painter.text(pos2(hit.center().x, base + 4.0), Align2::CENTER_TOP, label, fid(th, 10.5), if hovered { th.text } else { th.muted });
        }
        ui.interact(hit, ui.id().with(("sbar", i)), Sense::hover()).on_hover_text(format!("{label}: {}", fmt_dur(*v)));
    }
}

fn arc(painter: &egui::Painter, c: Pos2, r: f32, a0: f32, a1: f32, stroke: Stroke) {
    if a1 <= a0 {
        return;
    }
    let steps = (((a1 - a0).abs() * r) / 2.5).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

pub fn donut(ui: &mut Ui, th: &Theme, games: i64, apps: i64, size: f32) {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let w = size * 0.125;
    let r = size / 2.0 - w;
    painter.circle_stroke(c, r, Stroke::new(w, th.cell()));

    let total = (games + apps).max(0) as f32;
    if total > 0.0 {
        let start = -std::f32::consts::FRAC_PI_2;
        let g = std::f32::consts::TAU * games as f32 / total;
        let sep = if games > 0 && apps > 0 { 0.045 } else { 0.0 };
        if games > 0 {
            if th.glow_strength > 0.15 {
                arc(&painter, c, r, start, start + g - sep, Stroke::new(w + 5.0, th.glow(th.game, 0.22)));
            }
            arc(&painter, c, r, start, start + g - sep, Stroke::new(w, th.game));
        }
        if apps > 0 {
            if th.glow_strength > 0.15 {
                arc(&painter, c, r, start + g, start + std::f32::consts::TAU - sep, Stroke::new(w + 5.0, th.glow(th.app, 0.22)));
            }
            arc(&painter, c, r, start + g, start + std::f32::consts::TAU - sep, Stroke::new(w, th.app));
        }
    }

    painter.text(c - vec2(0.0, size * 0.055), Align2::CENTER_CENTER, fmt_dur(games + apps), fid(th, size * 0.125), th.text);
    let sub = if total > 0.0 {
        format!("G {} / A {}", fmt_pct(games, games + apps), fmt_pct(apps, games + apps))
    } else {
        "no data".to_string()
    };
    painter.text(c + vec2(0.0, size * 0.105), Align2::CENTER_CENTER, sub, fid(th, 10.5), th.muted);

    if total > 0.0 {
        resp.on_hover_text(format!("Games: {} ({})\nApps: {} ({})", fmt_dur(games), fmt_pct(games, games + apps), fmt_dur(apps), fmt_pct(apps, games + apps)));
    }
}

pub fn legend_dot(ui: &mut Ui, color: Color32, text: String, th: &Theme) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.5, color);
        ui.label(RichText::new(text).font(fid(th, 12.5)).color(th.text));
    });
}

#[allow(clippy::too_many_arguments)]
pub fn activity_bar_row(
    ui: &mut Ui,
    th: &Theme,
    rank: usize,
    name: &str,
    is_game: bool,
    secs: i64,
    max_secs: i64,
    is_live: bool,
) -> bool {
    let row_h = 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let color = if is_game { th.game } else { th.app };

    if resp.hovered() {
        p.rect_filled(rect, Rounding::same(6.0), with_alpha(color, if th.is_light() { 0.08 } else { 0.10 }));
    }

    p.text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, format!("{rank}."), fid(th, 11.5), th.muted);
    let dot_c = pos2(rect.left() + 30.0, rect.center().y);
    if is_live && !th.reduce_motion {
        let wave = ((ui.input(|i| i.time) as f32) * 3.0).sin() * 0.5 + 0.5;
        p.circle_filled(dot_c, 6.0 + wave * 2.5, with_alpha(th.success(), 0.25));
    }
    p.circle_filled(dot_c, 4.0, if is_live { th.success() } else { color });

    let name_w = (rect.width() * 0.34).clamp(110.0, 210.0);
    let name_rect = Rect::from_min_max(pos2(rect.left() + 42.0, rect.top()), pos2(rect.left() + 42.0 + name_w, rect.bottom()));
    ui.painter_at(name_rect).text(pos2(name_rect.left(), rect.center().y), Align2::LEFT_CENTER, name, fid(th, 12.5), th.text);

    let dur_w = 72.0;
    let bar_left = name_rect.right() + 10.0;
    let bar_right = rect.right() - dur_w - 8.0;
    if bar_right > bar_left + 20.0 {
        let frac = (secs.max(0) as f32 / max_secs.max(1) as f32).clamp(0.0, 1.0);
        let bh = 8.0;
        let track = Rect::from_min_size(pos2(bar_left, rect.center().y - bh * 0.5), vec2(bar_right - bar_left, bh));
        p.rect_filled(track, Rounding::same(bh * 0.5), th.cell());
        if frac > 0.001 {
            let fw = (track.width() * frac).max(bh.min(track.width()));
            p.rect_filled(Rect::from_min_size(track.min, vec2(fw, bh)), Rounding::same(bh * 0.5), if is_live { th.success() } else { color });
        }
    }

    p.text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, fmt_dur(secs), fid(th, 12.0), if resp.hovered() { th.text } else { th.muted });
    resp.clicked()
}