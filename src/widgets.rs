//! Reusable painted widgets: cards, stat tiles, bars, charts, donut.

use chrono::{Datelike, NaiveDate};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Margin, Rect, RichText, Rounding, Sense, Shape, Stroke, Ui};

use crate::theme::{mix, Theme};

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

/// Compact "2h 05m" form (no seconds) for tight spaces like calendar cells.
pub fn fmt_hm(secs: i64) -> String {
    let m = secs.max(0) / 60;
    if m >= 60 {
        format!("{}h{:02}", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

pub fn card_with<R>(ui: &mut Ui, th: &Theme, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(th.card)
        .rounding(Rounding::same(th.rounding + 2.0))
        .stroke(Stroke::new(1.0, th.border()))
        .inner_margin(Margin::same(margin))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn card<R>(ui: &mut Ui, th: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, th, 16.0, add)
}

pub fn section_title(ui: &mut Ui, th: &Theme, text: &str) {
    ui.label(RichText::new(text).size(15.0).strong().color(th.text));
}

pub fn stat_card(ui: &mut Ui, th: &Theme, title: &str, secs: i64, color: Color32, sub: Option<(String, Color32)>) {
    card(ui, th, |ui| {
        ui.label(RichText::new(title).small().color(th.muted));
        ui.label(RichText::new(fmt_dur(secs)).size(28.0).strong().color(color));
        match sub {
            Some((t, c)) => ui.label(RichText::new(t).small().color(c)),
            None => ui.label(RichText::new(" ").small()),
        };
    });
}

/// Rounded progress bar. Returns nothing; purely visual.
pub fn bar(ui: &mut Ui, th: &Theme, frac: f32, color: Color32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(10.0), height), Sense::hover());
    let r = Rounding::same(height / 2.0);
    ui.painter().rect_filled(rect, r, th.cell());
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let w = (rect.width() * f).max(height.min(rect.width()));
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, height)), r, color);
    }
}

/// Pill-shaped selectable chip. Returns true when clicked.
pub fn chip(ui: &mut Ui, th: &Theme, label: &str, selected: bool) -> bool {
    let (fill, txt) = if selected { (th.accent, crate::theme::contrast(th.accent)) } else { (th.cell(), th.text) };
    ui.add(
        egui::Button::new(RichText::new(label).color(txt).size(13.0))
            .fill(fill)
            .stroke(Stroke::new(1.0, if selected { th.accent } else { th.border() }))
            .rounding(Rounding::same(99.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

pub fn primary_button(ui: &mut Ui, th: &Theme, label: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(crate::theme::contrast(th.accent)))
            .fill(th.accent)
            .stroke(Stroke::NONE),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

/// Stacked games/apps bars per day, with hover tooltips.
pub fn day_chart(ui: &mut Ui, th: &Theme, data: &[(NaiveDate, i64, i64)], height: f32) {
    let n = data.len().max(1);
    let max = data.iter().map(|(_, g, a)| g + a).max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let left = 44.0;
    let base = rect.bottom() - 22.0;
    let avail = rect.height() - 32.0;
    let slot = (rect.width() - left) / n as f32;

    for i in 0..=2 {
        let y = base - avail * i as f32 / 2.0;
        painter.line_segment([pos2(rect.left() + left, y), pos2(rect.right(), y)], Stroke::new(1.0, th.border()));
        painter.text(
            pos2(rect.left() + left - 6.0, y),
            Align2::RIGHT_CENTER,
            fmt_hm((max as i64) * i / 2),
            FontId::proportional(11.0),
            th.muted,
        );
    }

    let step = ((n as f32 / 8.0).ceil() as usize).max(1);
    let r = (slot * 0.18).min(5.0);
    for (i, (day, g, a)) in data.iter().enumerate() {
        let bw = (slot * 0.64).max(2.0);
        let x = rect.left() + left + slot * i as f32 + (slot - bw) / 2.0;
        let ah = avail * *a as f32 / max;
        let gh = avail * *g as f32 / max;
        if *a > 0 {
            painter.rect_filled(Rect::from_min_size(pos2(x, base - ah), vec2(bw, ah)), Rounding::same(r), th.app);
        }
        if *g > 0 {
            painter.rect_filled(Rect::from_min_size(pos2(x, base - ah - gh), vec2(bw, gh)), Rounding::same(r), th.game);
        }
        if i % step == 0 || n <= 7 {
            let label = if n <= 7 { day.format("%a").to_string() } else { format!("{} {}", day.day(), day.format("%b")) };
            painter.text(pos2(x + bw / 2.0, base + 5.0), Align2::CENTER_TOP, label, FontId::proportional(11.0), th.muted);
        }
        let hit = Rect::from_min_max(pos2(rect.left() + left + slot * i as f32, rect.top()), pos2(rect.left() + left + slot * (i + 1) as f32, base));
        ui.interact(hit, ui.id().with(("daybar", i)), Sense::hover()).on_hover_text(format!(
            "{}\nTotal {}\nGames {}\nApps {}",
            day.format("%a, %d %b %Y"),
            fmt_dur(g + a),
            fmt_dur(*g),
            fmt_dur(*a)
        ));
    }
}

/// Simple single-colour bar chart with labels (weekday averages, hour of day).
pub fn simple_bars(ui: &mut Ui, th: &Theme, data: &[(String, i64)], color: Color32, height: f32, label_every: usize) {
    let n = data.len().max(1);
    let max = data.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect);
    let base = rect.bottom() - 20.0;
    let avail = rect.height() - 26.0;
    let slot = rect.width() / n as f32;
    for (i, (label, v)) in data.iter().enumerate() {
        let bw = (slot * 0.7).max(2.0);
        let x = rect.left() + slot * i as f32 + (slot - bw) / 2.0;
        let h = avail * *v as f32 / max;
        painter.rect_filled(Rect::from_min_size(pos2(x, base - avail), vec2(bw, avail)), Rounding::same(3.0), th.cell());
        if *v > 0 {
            let t = *v as f32 / max;
            painter.rect_filled(Rect::from_min_size(pos2(x, base - h), vec2(bw, h)), Rounding::same(3.0), mix(color, th.accent, 0.0 + 0.0 * t));
        }
        if i % label_every.max(1) == 0 {
            painter.text(pos2(x + bw / 2.0, base + 4.0), Align2::CENTER_TOP, label, FontId::proportional(11.0), th.muted);
        }
        let hit = Rect::from_min_max(pos2(rect.left() + slot * i as f32, rect.top()), pos2(rect.left() + slot * (i + 1) as f32, base));
        ui.interact(hit, ui.id().with(("sbar", i)), Sense::hover()).on_hover_text(format!("{label}: {}", fmt_dur(*v)));
    }
}

fn arc(painter: &egui::Painter, c: egui::Pos2, r: f32, a0: f32, a1: f32, stroke: Stroke) {
    let steps = (((a1 - a0).abs() * r) / 3.0).ceil().max(2.0) as usize;
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

/// Donut showing games vs apps with the total in the middle.
pub fn donut(ui: &mut Ui, th: &Theme, games: i64, apps: i64, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let w = size * 0.13;
    let r = size / 2.0 - w;
    painter.circle_stroke(c, r, Stroke::new(w, th.cell()));
    let total = (games + apps).max(0) as f32;
    if total > 0.0 {
        let start = -std::f32::consts::FRAC_PI_2;
        let g = std::f32::consts::TAU * games as f32 / total;
        if games > 0 {
            arc(&painter, c, r, start, start + g - if apps > 0 { 0.03 } else { 0.0 }, Stroke::new(w, th.game));
        }
        if apps > 0 {
            arc(&painter, c, r, start + g, start + std::f32::consts::TAU - if games > 0 { 0.03 } else { 0.0 }, Stroke::new(w, th.app));
        }
    }
    painter.text(c - vec2(0.0, 7.0), Align2::CENTER_CENTER, fmt_dur((games + apps) as i64), FontId::proportional(size * 0.13), th.text);
    painter.text(c + vec2(0.0, size * 0.1), Align2::CENTER_CENTER, "total", FontId::proportional(11.0), th.muted);
}

pub fn legend_dot(ui: &mut Ui, color: Color32, text: String, th: &Theme) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 5.0, color);
        ui.label(RichText::new(text).color(th.text));
    });
}
