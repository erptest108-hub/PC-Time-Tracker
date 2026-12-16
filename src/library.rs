//! The gamer shelf: painted poster cards (footer with Play and menu), now-playing banner,
//! hero panel, card menu, and the Apps page. Slow work (icons, covers, names) runs in
//! background threads and is applied on the UI thread each frame.

use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, vec2, Align, Align2, Color32, FontId, Layout, Margin, Mesh, Order, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Ui};
use egui::ecolor::Hsva;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::app::{App, GOOD, WARN};
use crate::db::AppRow;
use crate::detect;
use crate::fx::{cover_h, Fx, FOOTER_H};
use crate::media;
use crate::theme::{contrast, mix, Theme};
use crate::tracker::LiveSession;
use crate::widgets::*;

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum LibView {
    Grid,
    List,
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Filter {
    All,
    Favorites,
    Running,
    Unplayed,
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum SortBy {
    LastPlayed,
    MostPlayed,
    Name,
    Sessions,
}

/// Result of a background job, applied on the UI thread.
pub(crate) struct Done {
    key: String,
    kind: &'static str,
    id: i64,
    res: Result<String, String>,
}

/// Open card menu: game id, screen position, time it opened.
pub(crate) type MenuState = Option<(i64, Pos2, f64)>;

pub(crate) struct LibState {
    pub view: LibView,
    pub filter: Filter,
    pub sort: SortBy,
    pub search: String,
    pub show_system: bool,
    pub name_input: String,
    pub app_sort_name: bool,
    pub selected: Option<i64>,
    pub rename_buf: String,
    pub cover_term: String,
    pub note_buf: String,
    pub confirm_delete: Option<i64>,
    pub menu: MenuState,
    pub busy: HashSet<String>,
    pub failed_icons: HashSet<i64>,
    pub done: Arc<Mutex<Vec<Done>>>,
    pub fx: Fx,
    pub fx_loaded: bool,
}

impl Default for LibState {
    fn default() -> Self {
        Self {
            view: LibView::Grid,
            filter: Filter::All,
            sort: SortBy::LastPlayed,
            search: String::new(),
            show_system: false,
            name_input: String::new(),
            app_sort_name: false,
            selected: None,
            rename_buf: String::new(),
            cover_term: String::new(),
            note_buf: String::new(),
            confirm_delete: None,
            menu: None,
            busy: HashSet::new(),
            failed_icons: HashSet::new(),
            done: Arc::new(Mutex::new(Vec::new())),
            fx: Fx::default(),
            fx_loaded: false,
        }
    }
}

/// Status tags a game can carry: value stored in the database, label shown to you.
pub(crate) const STATUSES: &[(&str, &str)] = &[
    ("", "No status"),
    ("playing", "Playing"),
    ("backlog", "Backlog"),
    ("on_hold", "On hold"),
    ("completed", "Completed"),
    ("endless", "Endless"),
    ("dropped", "Dropped"),
];

fn status_label(s: &str) -> &'static str {
    STATUSES.iter().find(|(v, _)| *v == s).map(|(_, l)| *l).unwrap_or("No status")
}

pub(crate) enum Action {
    Select(i64),
    SetCategory(i64, String),
    AskDelete(i64),
    Delete(i64),
    Ignore(i64),
    Rename(i64, String),
    SaveName(i64, String),
    Favorite(i64, bool),
    Launch(String),
    PickCover(i64),
    FindCover(i64, String),
    RemoveCover(i64),
    RefreshNames(Vec<(i64, String, String)>),
    SaveNote(i64, String),
    SetStatus(i64, String),
}

// ------------------------------------------------------------ helpers

pub(crate) fn now_ts() -> i64 {
    Local::now().timestamp()
}

pub(crate) fn ago(ts: i64) -> String {
    if ts <= 0 {
        return "never".into();
    }
    let d = now_ts() - ts;
    if d < 90 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86_400 {
        format!("{} h ago", d / 3600)
    } else if d < 2 * 86_400 {
        "yesterday".into()
    } else {
        format!("{} days ago", d / 86_400)
    }
}

pub(crate) fn fmt_ts(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).format("%d %b, %H:%M").to_string())
        .unwrap_or_default()
}

fn hms(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

fn plural(n: i64, word: &str) -> String {
    if n == 1 { format!("{n} {word}") } else { format!("{n} {word}s") }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

fn sort_label(s: SortBy) -> &'static str {
    match s {
        SortBy::LastPlayed => "Sort: Last played",
        SortBy::MostPlayed => "Sort: Most played",
        SortBy::Name => "Sort: Name",
        SortBy::Sessions => "Sort: Sessions",
    }
}

fn hash(s: &str) -> u32 {
    s.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619))
}

/// Two colours per title, derived from its name, so every game without a cover gets its own look.
fn palette(name: &str) -> (Color32, Color32) {
    let h = (hash(name) % 360) as f32 / 360.0;
    let c = |hue: f32, s: f32, v: f32| {
        let [r, g, b] = Hsva::new(hue.rem_euclid(1.0), s, v, 1.0).to_srgb();
        Color32::from_rgb(r, g, b)
    };
    (c(h, 0.65, 0.75), c(h + 0.09, 0.9, 0.24))
}

fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let s: String = match words.len() {
        0 => "?".into(),
        1 => words[0].chars().take(2).collect(),
        _ => words.iter().take(2).filter_map(|w| w.chars().next()).collect(),
    };
    s.to_uppercase()
}

/// Generated poster used when a game has no cover yet.
fn gradient_cover(ui: &mut Ui, rect: Rect, name: &str) {
    let (top, bottom) = palette(name);
    let painter = ui.painter_at(rect);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(Shape::mesh(mesh));
    let c = rect.center();
    let k = rect.height().min(rect.width());
    painter.circle_filled(c + vec2(rect.width() * 0.24, -k * 0.24), k * 0.34, Color32::from_white_alpha(28));
    painter.circle_filled(c + vec2(-rect.width() * 0.30, k * 0.36), k * 0.22, Color32::from_white_alpha(22));
    painter.text(c, Align2::CENTER_CENTER, initials(name), FontId::proportional(k * 0.22), Color32::from_white_alpha(235));
}

/// Paints the chosen picture into `rect`, or the generated poster when there is none.
fn art(ui: &mut Ui, rect: Rect, path: Option<PathBuf>, name: &str) {
    match path {
        Some(p) => {
            egui::Image::from_uri(media::uri(&p)).fit_to_exact_size(rect.size()).paint_at(ui, rect);
        }
        None => gradient_cover(ui, rect, name),
    }
}

/// Pulsing 0..1 value for live indicators (constant when animations are off).
fn pulse(ui: &Ui, animate: bool) -> f32 {
    if !animate {
        return 1.0;
    }
    let t = ui.input(|i| i.time) as f32;
    0.5 + 0.5 * (t * 5.0).sin()
}

/// Starts the program directly from its folder (works for Steam/Epic games that run without a launcher).
pub(crate) fn launch(path: &str) -> Result<(), String> {
    let p = std::path::Path::new(path);
    let mut cmd = std::process::Command::new(p);
    if let Some(dir) = p.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub(crate) fn pill(ui: &mut Ui, th: &Theme, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(th.cell())
        .rounding(Rounding::same(99.0))
        .stroke(Stroke::new(1.0_f32, th.border()))
        .inner_margin(Margin::symmetric(12.0, 5.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(13.0).color(color));
        });
}

fn stat(ui: &mut Ui, th: &Theme, value: &str, label: &str) {
    ui.allocate_ui(vec2(96.0, 40.0), |ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(value).strong().color(th.text));
            ui.label(RichText::new(label).small().color(th.muted));
        });
    });
}

/// Green strip with a live elapsed timer.
fn running_pill(ui: &mut Ui, th: &Theme, elapsed: i64, w: f32, animate: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(w.max(90.0), 30.0), Sense::hover());
    let a = pulse(ui, animate);
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(8.0), mix(th.card, GOOD, 0.22));
    p.circle_filled(rect.left_center() + vec2(14.0, 0.0), 4.0 + a, GOOD);
    p.text(rect.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, "Running", FontId::proportional(13.0), GOOD);
    p.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, hms(elapsed), FontId::monospace(14.0), th.text);
}

/// Menu used by list and app rows (cards use the popup menu below).
fn row_menu(ui: &mut Ui, r: &AppRow, actions: &mut Vec<Action>) {
    ui.menu_button("···", |ui| {
        if ui.button("Rename…").clicked() {
            actions.push(Action::Rename(r.id, r.name.clone()));
            ui.close_menu();
        }
        if ui.button("Set cover…").clicked() {
            actions.push(Action::PickCover(r.id));
            ui.close_menu();
        }
        if ui.button("Find cover online").clicked() {
            actions.push(Action::FindCover(r.id, r.name.clone()));
            ui.close_menu();
        }
        let other = if r.category == "game" { "app" } else { "game" };
        let label = if other == "game" { "Move to Games" } else { "Move to Apps" };
        if ui.button(label).clicked() {
            actions.push(Action::SetCategory(r.id, other.to_string()));
            ui.close_menu();
        }
        if ui.button("Stop tracking").clicked() {
            actions.push(Action::Ignore(r.id));
            ui.close_menu();
        }
        if ui.button("Delete (and its history)").clicked() {
            actions.push(Action::AskDelete(r.id));
            ui.close_menu();
        }
    });
}

// ------------------------------------------------------------ poster card (painted)

/// One poster card. Everything is painted into a fixed rectangle, so nothing can overlap or
/// spill sideways. Clicks are handled with explicit hit areas: poster selects, the footer
/// has Play and the menu button, the star toggles favourite.
#[allow(clippy::too_many_arguments)]
fn game_card(
    ui: &mut Ui,
    th: &Theme,
    fx: &Fx,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    selected: bool,
    actions: &mut Vec<Action>,
    menu: &mut MenuState,
) {
    let w = fx.poster_w;
    let ch = cover_h(fx);
    let (rect, _) = ui.allocate_exact_size(vec2(w, ch + FOOTER_H), Sense::hover());
    let poster = Rect::from_min_size(rect.min, vec2(w, ch));
    let footer = Rect::from_min_max(rect.left_top() + vec2(0.0, ch), rect.right_bottom());
    let round = Rounding::same(th.rounding + 2.0);
    let painter = ui.painter().clone();
    let hovered_now = ui.rect_contains_pointer(rect);
    let hover_t = ui.ctx().animate_bool_with_time(ui.id().with(("hover", r.id)), hovered_now, 0.14);
    let hovered = hovered_now;
    let pulse_v = pulse(ui, fx.animate);
    let now = now_ts();

    // Accent glow behind hovered or selected cards.
    let glow_t = if selected { 1.0 } else { hover_t };
    if glow_t > 0.02 && fx.glow > 0.01 {
        for i in 1..=4 {
            let a = ((90.0 / i as f32) * fx.glow * glow_t) as u8;
            let c = th.accent;
            let grow = i as f32 * 2.5 * (0.5 + fx.glow);
            painter.rect_stroke(rect.expand(grow), round, Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)));
        }
    }
    painter.rect_filled(rect, round, th.card);

    // Poster first, then its click area (registered before the buttons so buttons win).
    art(ui, poster, cover, &r.name);
    let pr = ui.interact(poster, ui.id().with(("poster", r.id)), Sense::click());
    if pr.clicked() {
        actions.push(Action::Select(r.id));
    }

    // Dark band with the title and stats.
    let band = Rect::from_min_max(poster.left_bottom() - vec2(0.0, 92.0), poster.right_bottom());
    painter.rect_filled(band, Rounding::ZERO, Color32::from_black_alpha(175));
    let name_chars = ((w - 24.0) / 9.0).max(8.0) as usize;
    painter.text(
        poster.left_bottom() + vec2(12.0, -66.0),
        Align2::LEFT_CENTER,
        truncate(&r.name, name_chars),
        FontId::proportional(16.0),
        Color32::WHITE,
    );
    if !r.status.is_empty() {
        painter.text(
            poster.right_bottom() + vec2(-12.0, -66.0),
            Align2::RIGHT_CENTER,
            status_label(&r.status),
            FontId::proportional(11.0),
            th.accent,
        );
    }
    if fx.show_stats {
        painter.text(
            poster.left_bottom() + vec2(12.0, -44.0),
            Align2::LEFT_CENTER,
            format!("{} · {}", fmt_dur(r.seconds), plural(r.sessions, "session")),
            FontId::proportional(12.0),
            Color32::from_white_alpha(215),
        );
        painter.text(
            poster.left_bottom() + vec2(12.0, -24.0),
            Align2::LEFT_CENTER,
            format!("last played {}", ago(r.last_ts)),
            FontId::proportional(11.0),
            Color32::from_white_alpha(150),
        );
    }

    // LIVE badge.
    let live = live_start.is_some();
    if live {
        let badge = Rect::from_min_size(poster.left_top() + vec2(10.0, 10.0), vec2(72.0, 24.0));
        let a = (150.0 + 105.0 * pulse_v) as u8;
        painter.rect_filled(badge, Rounding::same(6.0), Color32::from_rgba_unmultiplied(74, 222, 128, a));
        painter.text(badge.center(), Align2::CENTER_CENTER, "LIVE", FontId::proportional(12.0), Color32::BLACK);
    }

    // Favourite star (top-right of the poster).
    let star_rect = Rect::from_min_size(poster.right_top() + vec2(-42.0, 8.0), vec2(32.0, 32.0));
    let sr = ui.interact(star_rect, ui.id().with(("star", r.id)), Sense::click());
    painter.circle_filled(star_rect.center(), 16.0, Color32::from_black_alpha(130));
    let star_col = if r.favorite { Color32::GOLD } else { Color32::from_white_alpha(230) };
    painter.text(
        star_rect.center(),
        Align2::CENTER_CENTER,
        if r.favorite { "★" } else { "☆" },
        FontId::proportional(18.0),
        star_col,
    );
    if sr.clicked() {
        actions.push(Action::Favorite(r.id, !r.favorite));
    }

    // Footer: Play (or live timer) on the left, menu on the right.
    let footer_round = Rounding { nw: 0.0, ne: 0.0, sw: th.rounding + 2.0, se: th.rounding + 2.0 };
    painter.rect_filled(footer, footer_round, th.card);
    let play_rect = Rect::from_min_size(footer.left_top() + vec2(10.0, 11.0), vec2(108.0, 34.0));
    if let Some(start) = live_start {
        painter.rect_filled(play_rect, Rounding::same(8.0), mix(th.card, GOOD, 0.25));
        painter.text(
            play_rect.center(),
            Align2::CENTER_CENTER,
            hms(now - start),
            FontId::monospace(14.0),
            GOOD,
        );
    } else if !r.path.is_empty() {
        let pl = ui.interact(play_rect, ui.id().with(("play", r.id)), Sense::click());
        let fill = if pl.hovered() { mix(th.accent, Color32::WHITE, 0.18) } else { th.accent };
        painter.rect_filled(play_rect, Rounding::same(8.0), fill);
        painter.text(
            play_rect.center(),
            Align2::CENTER_CENTER,
            "▶  Play",
            FontId::proportional(14.0),
            contrast(th.accent),
        );
        if pl.clicked() {
            actions.push(Action::Launch(r.path.clone()));
        }
    }
    let menu_rect = Rect::from_min_size(footer.right_top() + vec2(-44.0, 11.0), vec2(34.0, 34.0));
    let mr = ui.interact(menu_rect, ui.id().with(("menu", r.id)), Sense::click());
    painter.rect_filled(menu_rect, Rounding::same(8.0), if mr.hovered() { th.accent } else { th.cell() });
    painter.text(menu_rect.center(), Align2::CENTER_CENTER, "···", FontId::proportional(16.0), th.text);
    if mr.clicked() {
        let pos = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(menu_rect.left_bottom());
        *menu = Some((r.id, pos, ui.input(|i| i.time)));
    }

    // Border last, so it sits on top of the card edges.
    let border = if selected {
        th.accent
    } else if hovered {
        mix(th.border(), th.accent, 0.6)
    } else {
        th.border()
    };
    painter.rect_stroke(rect, round, Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border));
}

/// Popup menu for a poster card. Closes after an action or a click elsewhere.
fn card_menu(ctx: &egui::Context, th: &Theme, menu: &mut MenuState, games: &[AppRow], actions: &mut Vec<Action>) {
    let Some((id, pos, opened)) = *menu else { return };
    let Some(r) = games.iter().find(|r| r.id == id) else {
        *menu = None;
        return;
    };
    let mut close = false;
    let area = egui::Area::new(egui::Id::new("card_menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(200.0);
                ui.label(RichText::new(truncate(&r.name, 28)).strong().color(th.text));
                ui.separator();
                if !r.path.is_empty() && ui.button("Play").clicked() {
                    actions.push(Action::Launch(r.path.clone()));
                    close = true;
                }
                if ui.button("Rename…").clicked() {
                    actions.push(Action::Rename(r.id, r.name.clone()));
                    close = true;
                }
                if ui.button("Set cover…").clicked() {
                    actions.push(Action::PickCover(r.id));
                    close = true;
                }
                if ui.button("Find cover online").clicked() {
                    actions.push(Action::FindCover(r.id, r.name.clone()));
                    close = true;
                }
                if ui.button("Remove cover").clicked() {
                    actions.push(Action::RemoveCover(r.id));
                    close = true;
                }
                if ui.button(if r.favorite { "Unfavourite" } else { "Favourite" }).clicked() {
                    actions.push(Action::Favorite(r.id, !r.favorite));
                    close = true;
                }
                if ui.button("Move to Apps").clicked() {
                    actions.push(Action::SetCategory(r.id, "app".to_string()));
                    close = true;
                }
                if ui.button("Stop tracking").clicked() {
                    actions.push(Action::Ignore(r.id));
                    close = true;
                }
                if ui.add(egui::Button::new(RichText::new("Delete history").color(WARN))).clicked() {
                    actions.push(Action::AskDelete(r.id));
                    close = true;
                }
            });
        });
    let now = ctx.input(|i| i.time);
    if close || (area.response.clicked_elsewhere() && now - opened > 0.25) {
        *menu = None;
    }
}

// ------------------------------------------------------------ hero, banner, list

fn now_playing(ui: &mut Ui, th: &Theme, r: &AppRow, elapsed: i64, cover: Option<PathBuf>, animate: bool) {
    egui::Frame::none()
        .fill(mix(th.card, GOOD, 0.14))
        .rounding(Rounding::same(th.rounding + 4.0))
        .stroke(Stroke::new(1.5_f32, GOOD))
        .inner_margin(Margin::same(14.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(56.0, 78.0), Sense::hover());
                art(ui, rect, cover, &r.name);
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    let a = pulse(ui, animate);
                    ui.label(
                        RichText::new("● NOW PLAYING")
                            .small()
                            .strong()
                            .color(Color32::from_rgba_unmultiplied(74, 222, 128, (170.0 + 85.0 * a) as u8)),
                    );
                    ui.label(RichText::new(&r.name).size(24.0).strong().color(th.text));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(hms(elapsed)).monospace().size(34.0).strong().color(GOOD));
                });
            });
        });
}

/// Large panel for the selected game: cover, name, stats, and every action.
#[allow(clippy::too_many_arguments)]
fn hero(
    ui: &mut Ui,
    th: &Theme,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    rename_buf: &mut String,
    cover_term: &mut String,
    note_buf: &mut String,
    actions: &mut Vec<Action>,
) {
    egui::Frame::none()
        .fill(th.card)
        .rounding(Rounding::same(th.rounding + 4.0))
        .stroke(Stroke::new(1.0_f32, th.accent))
        .inner_margin(Margin::same(18.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(170.0, 250.0), Sense::hover());
                art(ui, rect, cover, &r.name);
                ui.add_space(22.0);
                ui.vertical(|ui| {
                    let tag = if live_start.is_some() { "● PLAYING NOW" } else { "SELECTED GAME" };
                    ui.label(RichText::new(tag).small().strong().color(if live_start.is_some() { GOOD } else { th.accent }));
                    ui.label(RichText::new(&r.name).size(32.0).strong().color(th.text));
                    if let Some(start) = live_start {
                        ui.label(RichText::new(format!("this session  {}", hms(now_ts() - start))).monospace().size(18.0).color(GOOD));
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        pill(ui, th, &format!("{} total", fmt_dur(r.seconds)), th.text);
                        pill(ui, th, &plural(r.sessions, "session"), th.text);
                        pill(ui, th, &format!("longest {}", fmt_dur(r.longest)), th.text);
                        pill(ui, th, &format!("last played {}", ago(r.last_ts)), th.text);
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut *rename_buf).desired_width(240.0).hint_text("Custom name"));
                        if ui.button("Save name").clicked() {
                            actions.push(Action::SaveName(r.id, rename_buf.clone()));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut *cover_term).desired_width(240.0).hint_text("Name to search for the cover"));
                        if ui.button("Find cover online").clicked() {
                            actions.push(Action::FindCover(r.id, cover_term.clone()));
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if !r.path.is_empty() && primary_button(ui, th, "▶  Play") {
                            actions.push(Action::Launch(r.path.clone()));
                        }
                        if ui.button("Set cover…").clicked() {
                            actions.push(Action::PickCover(r.id));
                        }
                        if ui.button("Remove cover").clicked() {
                            actions.push(Action::RemoveCover(r.id));
                        }
                        let fav = if r.favorite { "★ Favourite" } else { "☆ Favourite" };
                        if ui.button(fav).clicked() {
                            actions.push(Action::Favorite(r.id, !r.favorite));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Move to Apps").clicked() {
                            actions.push(Action::SetCategory(r.id, "app".to_string()));
                        }
                        if ui.button("Stop tracking").clicked() {
                            actions.push(Action::Ignore(r.id));
                        }
                        if ui.add(egui::Button::new(RichText::new("Delete history").color(WARN))).clicked() {
                            actions.push(Action::AskDelete(r.id));
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Left off").small().strong().color(th.accent));
                    ui.add(egui::TextEdit::singleline(&mut *note_buf).desired_width(420.0).hint_text("One line: where you stopped, or the next step"));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Status").small().color(th.muted));
                        let mut st = r.status.clone();
                        egui::ComboBox::from_id_salt(("status", r.id))
                            .width(160.0)
                            .selected_text(status_label(&st))
                            .show_ui(ui, |ui| {
                                for (v, l) in STATUSES.iter() {
                                    ui.selectable_value(&mut st, v.to_string(), *l);
                                }
                            });
                        if st != r.status {
                            actions.push(Action::SetStatus(r.id, st));
                        }
                        if ui.button("Save note").clicked() {
                            actions.push(Action::SaveNote(r.id, note_buf.clone()));
                        }
                    });
                    ui.add_space(6.0);
                    let path_text = if r.path.is_empty() { "Path unknown - add it with Add game…" } else { r.path.as_str() };
                    ui.label(RichText::new(path_text).small().color(th.muted));
                });
            });
        });
}

fn game_row(ui: &mut Ui, th: &Theme, r: &AppRow, live_start: Option<i64>, cover: Option<PathBuf>, selected: bool, animate: bool, actions: &mut Vec<Action>) {
    let frame = if selected { th.accent } else { th.border() };
    egui::Frame::none()
        .fill(th.card)
        .rounding(Rounding::same(th.rounding))
        .stroke(Stroke::new(1.0_f32, frame))
        .inner_margin(Margin::same(8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 60.0), Sense::click());
                art(ui, rect, cover, &r.name);
                if resp.clicked() {
                    actions.push(Action::Select(r.id));
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.add_sized([250.0, 20.0], egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate());
                    ui.label(RichText::new(format!("last played {}", ago(r.last_ts))).small().color(th.muted));
                });
                ui.add_space(8.0);
                stat(ui, th, &fmt_dur(r.seconds), "played");
                stat(ui, th, &r.sessions.to_string(), "sessions");
                stat(ui, th, &fmt_dur(r.longest), "longest");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    row_menu(ui, r, actions);
                    let on = r.favorite;
                    let star = RichText::new(if on { "★" } else { "☆" }).size(16.0).color(if on { Color32::GOLD } else { th.muted });
                    if ui.add(egui::Button::new(star).frame(false)).clicked() {
                        actions.push(Action::Favorite(r.id, !on));
                    }
                    if let Some(start) = live_start {
                        running_pill(ui, th, now_ts() - start, 150.0, animate);
                    } else if !r.path.is_empty() && primary_button(ui, th, "▶  Play") {
                        actions.push(Action::Launch(r.path.clone()));
                    }
                });
            });
        });
}

fn app_row(ui: &mut Ui, th: &Theme, r: &AppRow, max: i64, icon: Option<PathBuf>, actions: &mut Vec<Action>) {
    card_with(ui, th, 10.0, |ui| {
        ui.horizontal(|ui| {
            // Column widths follow the window, so the row never runs past the right edge.
            // Fixed parts: icon 30, time 84, combo 84, Rename ~64, menu ~36, gaps ~70 = about 370 px,
            // so the bar gets whatever is left (never less than 40 px).
            let avail = ui.available_width();
            let name_w = (avail * 0.24).clamp(130.0, 240.0);
            let show_last = avail > 760.0;
            let last_w = if show_last { 110.0 } else { 0.0 };
            let bar_w = (avail - 400.0 - name_w - last_w).max(40.0);

            let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            match icon {
                Some(p) => {
                    egui::Image::from_uri(media::uri(&p)).fit_to_exact_size(vec2(28.0, 28.0)).paint_at(ui, rect);
                }
                None => {
                    ui.painter().circle_filled(rect.center(), 6.0, th.app);
                }
            }
            let name = ui
                .add_sized(
                    [name_w, 22.0],
                    egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate().sense(Sense::click()),
                )
                .on_hover_text(if r.path.is_empty() { r.exe.clone() } else { r.path.clone() });
            if name.double_clicked() {
                actions.push(Action::Rename(r.id, r.name.clone()));
            }
            bar(ui, th, r.seconds as f32 / max.max(1) as f32, th.app, bar_w, 12.0);
            ui.add_sized([84.0, 22.0], egui::Label::new(RichText::new(fmt_dur(r.seconds)).color(th.text)));
            if show_last {
                ui.add_sized([last_w, 22.0], egui::Label::new(RichText::new(ago(r.last_ts)).small().color(th.muted)));
            }
            let mut cat = r.category.clone();
            egui::ComboBox::from_id_salt(("acat", r.id))
                .width(84.0)
                .selected_text(if cat == "game" { "Game" } else { "App" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cat, "game".to_string(), "Game");
                    ui.selectable_value(&mut cat, "app".to_string(), "App");
                });
            if cat != r.category {
                actions.push(Action::SetCategory(r.id, cat));
            }
            if ui.small_button("Rename").clicked() {
                actions.push(Action::Rename(r.id, r.name.clone()));
            }
            row_menu(ui, r, actions);
        });
    });
}

// ------------------------------------------------------------ background jobs

fn spawn_job(lib: &mut LibState, ctx: &egui::Context, kind: &'static str, id: i64, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
    let key = format!("{kind}:{id}");
    if !lib.busy.insert(key.clone()) {
        return;
    }
    let done = lib.done.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let res = work();
        if let Ok(mut d) = done.lock() {
            d.push(Done { key, kind, id, res });
        }
        ctx.request_repaint();
    });
}

impl App {
    fn process_jobs(&mut self, ctx: &egui::Context) {
        let finished: Vec<Done> = match self.lib.done.lock() {
            Ok(mut d) => std::mem::take(&mut *d),
            Err(_) => Vec::new(),
        };
        for d in finished {
            self.lib.busy.remove(&d.key);
            match (d.kind, d.res) {
                ("icon", Err(_)) => {
                    self.lib.failed_icons.insert(d.id);
                }
                ("icon", Ok(_)) => ctx.forget_all_images(),
                ("cover", Ok(name)) => {
                    ctx.forget_all_images();
                    self.toast(format!("Cover set from {name}"));
                }
                ("cover", Err(e)) => self.toast(e),
                ("names", Ok(text)) => {
                    let mut n = 0;
                    for line in text.lines() {
                        if let Some((id, name)) = line.split_once('\t') {
                            if let Ok(id) = id.parse::<i64>() {
                                if self.db.set_auto_name(id, name).is_ok() {
                                    n += 1;
                                }
                            }
                        }
                    }
                    self.refresh();
                    self.toast(format!("Refreshed {n} program name(s)"));
                }
                ("names", Err(e)) => self.toast(format!("Name refresh failed: {e}")),
                _ => {}
            }
        }
    }

    /// Extracts a program's icon once, in the background (at most 3 at a time).
    fn ensure_icon(&mut self, ctx: &egui::Context, r: &AppRow) {
        if r.path.is_empty() || self.lib.failed_icons.contains(&r.id) {
            return;
        }
        let out = media::icon_path(&self.data_dir, r.id);
        if out.exists() || self.lib.busy.contains(&format!("icon:{}", r.id)) {
            return;
        }
        if self.lib.busy.iter().filter(|k| k.starts_with("icon:")).count() >= 3 {
            return;
        }
        let exe = PathBuf::from(&r.path);
        spawn_job(&mut self.lib, ctx, "icon", r.id, move || media::extract_icon(&exe, &out));
    }

    pub(crate) fn browse(&mut self, category: &str) {
        let title = if category == "game" { "Select game program(s) (.exe)" } else { "Select program(s) (.exe)" };
        if let Some(files) = rfd::FileDialog::new().set_title(title).add_filter("Programs (.exe)", &["exe"]).pick_files() {
            self.add_paths(files, category);
        }
    }

    pub(crate) fn add_paths(&mut self, paths: Vec<PathBuf>, category: &str) {
        let (mut added, mut skipped) = (0, 0);
        for p in paths {
            let s = p.to_string_lossy().to_string();
            if !s.to_lowercase().ends_with(".exe") {
                skipped += 1;
                continue;
            }
            let exe = detect::exe_key(&s);
            if let Ok(id) = self.db.ensure_app(&exe, &s) {
                let _ = self.db.set_category(id, category);
                added += 1;
            }
        }
        let mut msg = format!("Added {added} program(s)");
        if skipped > 0 {
            msg.push_str(&format!(" - skipped {skipped} (only .exe files work)"));
        }
        self.toast(msg);
        self.refresh();
    }

    pub(crate) fn add_by_name(&mut self, category: &str) {
        let input = self.lib.name_input.trim().trim_matches('"').to_string();
        if input.is_empty() {
            return;
        }
        let (exe, path) = if input.contains('\\') || input.contains('/') {
            (detect::exe_key(&input), input.clone())
        } else {
            (input.to_lowercase(), String::new())
        };
        let exe = if exe.ends_with(".exe") { exe } else { format!("{exe}.exe") };
        if let Ok(id) = self.db.ensure_app(&exe, &path) {
            let _ = self.db.set_category(id, category);
        }
        self.lib.name_input.clear();
        self.toast(format!("Added {exe}"));
        self.refresh();
    }

    fn pick_cover(&mut self, ctx: &egui::Context, id: i64) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose a cover image")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_file()
        {
            match media::import_cover(&p, &self.data_dir, id) {
                Ok(_) => {
                    ctx.forget_all_images();
                    self.toast("Cover updated");
                }
                Err(e) => self.toast(e),
            }
        }
    }

    pub(crate) fn apply_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        if actions.is_empty() {
            return;
        }
        for a in actions {
            match a {
                Action::Select(id) => {
                    if self.lib.selected == Some(id) {
                        self.lib.selected = None;
                    } else {
                        self.lib.selected = Some(id);
                        let name = self.rows.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default();
                        self.lib.rename_buf = name.clone();
                        self.lib.cover_term = name;
                        self.lib.note_buf = self.rows.iter().find(|r| r.id == id).map(|r| r.note.clone()).unwrap_or_default();
                    }
                }
                Action::SetCategory(id, c) => {
                    let _ = self.db.set_category(id, &c);
                }
                Action::AskDelete(id) => self.lib.confirm_delete = Some(id),
                Action::Delete(id) => {
                    let _ = self.db.delete_app(id);
                    if self.lib.selected == Some(id) {
                        self.lib.selected = None;
                    }
                }
                Action::Ignore(id) => {
                    let _ = self.db.set_ignored(id, true);
                    self.toast("Stopped tracking. Undo it in Settings > Not tracked.");
                }
                Action::Rename(id, name) => self.renaming = Some((id, name)),
                Action::SaveName(id, name) => {
                    let n = name.trim().to_string();
                    if !n.is_empty() {
                        let _ = self.db.rename_app(id, &n);
                        self.toast("Name saved");
                    }
                }
                Action::Favorite(id, on) => {
                    let _ = self.db.set_favorite(id, on);
                }
                Action::Launch(path) => match launch(&path) {
                    Ok(_) => self.toast("Starting…"),
                    Err(e) => self.toast(format!("Could not start it: {e}")),
                },
                Action::PickCover(id) => self.pick_cover(ctx, id),
                Action::RemoveCover(id) => {
                    media::remove_cover(&self.data_dir, id);
                    ctx.forget_all_images();
                    self.toast("Cover removed");
                }
                Action::FindCover(id, term) => {
                    let term = term.trim().to_string();
                    if term.is_empty() {
                        self.toast("Type a name to search for");
                        continue;
                    }
                    let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
                    let dd = self.data_dir.clone();
                    let key = self.lib.fx.sgdb_key.clone();
                    spawn_job(&mut self.lib, ctx, "cover", id, move || {
                        media::remove_cover(&dd, id);
                        media::find_cover(&term, &out, &key)
                    });
                    self.toast("Searching for a cover…");
                }
                Action::SaveNote(id, note) => {
                    let _ = self.db.set_note(id, note.trim());
                    self.toast("Note saved");
                }
                Action::SetStatus(id, status) => {
                    let _ = self.db.set_status(id, &status);
                }
                Action::RefreshNames(list) => {
                    spawn_job(&mut self.lib, ctx, "names", 0, move || {
                        let mut out = String::new();
                        for (id, path, exe) in list {
                            let n = detect::resolve_name(&path, &exe);
                            out.push_str(&format!("{id}\t{n}\n"));
                        }
                        Ok(out)
                    });
                    self.toast("Reading program names from Windows in the background…");
                }
            }
        }
        self.refresh();
    }

    // -------------------------------------------------------- Games page

    pub(crate) fn page_games(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.process_jobs(&ctx);
        let th = self.theme.clone();
        let fx = self.lib.fx.clone();
        let now = now_ts();
        let live: Option<LiveSession> = self.live.clone();
        let running_key: Option<String> = live.as_ref().map(|l| l.key.clone());
        let data_dir = self.data_dir.clone();

        let all: Vec<AppRow> = self.rows.iter().filter(|r| r.category == "game").cloned().collect();
        let covers: HashMap<i64, PathBuf> = all
            .iter()
            .filter_map(|r| media::cover_path(&data_dir, r.id).map(|p| (r.id, p)))
            .collect();
        for r in &all {
            self.ensure_icon(&ctx, r);
        }
        let played: i64 = all.iter().map(|r| r.seconds).sum();
        let sessions: i64 = all.iter().map(|r| r.sessions).sum();
        let mut actions: Vec<Action> = Vec::new();

        // Now-playing banner
        let running_row = running_key.as_ref().and_then(|k| all.iter().find(|r| &r.key == k)).cloned();
        if let (Some(r), Some(l)) = (running_row.as_ref(), live.as_ref()) {
            now_playing(ui, &th, r, now - l.start, covers.get(&r.id).cloned(), fx.animate);
            ui.add_space(12.0);
            if fx.animate {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }

        ui.horizontal_wrapped(|ui| {
            pill(ui, &th, &format!("{} games", all.len()), th.text);
            pill(ui, &th, &format!("{} played", fmt_dur(played)), th.text);
            pill(ui, &th, &format!("{} sessions", sessions), th.text);
        });
        ui.add_space(12.0);

        // Hero panel for the selected game
        let selected = self.lib.selected.and_then(|id| all.iter().find(|r| r.id == id)).cloned();
        if let Some(r) = &selected {
            let ls = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
            hero(
                ui,
                &th,
                r,
                ls,
                covers.get(&r.id).cloned(),
                &mut self.lib.rename_buf,
                &mut self.lib.cover_term,
                &mut self.lib.note_buf,
                &mut actions,
            );
            ui.add_space(12.0);
        }

        // Toolbar
        card(ui, &th, |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, &th, "Add game…") {
                    self.browse("game");
                }
                ui.add(egui::TextEdit::singleline(&mut self.lib.search).hint_text("Search games").desired_width(220.0));
            });
            ui.label(
                RichText::new("Drag & drop .exe files onto the window. Steam, Epic, GOG, EA, Xbox, Riot, Rockstar and Unreal games are detected automatically. Click any poster to open it, or use its ··· menu.")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (f, label) in [
                    (Filter::All, "All"),
                    (Filter::Favorites, "★ Favorites"),
                    (Filter::Running, "● Running"),
                    (Filter::Unplayed, "Not played"),
                ] {
                    if chip(ui, &th, label, self.lib.filter == f) {
                        self.lib.filter = f;
                    }
                }
                ui.add_space(12.0);
                if chip(ui, &th, "Grid", self.lib.view == LibView::Grid) {
                    self.lib.view = LibView::Grid;
                }
                if chip(ui, &th, "List", self.lib.view == LibView::List) {
                    self.lib.view = LibView::List;
                }
                ui.add_space(12.0);
                egui::ComboBox::from_id_salt("gsort")
                    .selected_text(sort_label(self.lib.sort))
                    .show_ui(ui, |ui| {
                        for s in [SortBy::LastPlayed, SortBy::MostPlayed, SortBy::Name, SortBy::Sessions] {
                            ui.selectable_value(&mut self.lib.sort, s, sort_label(s));
                        }
                    });
            });
            ui.add_space(4.0);
            egui::CollapsingHeader::new("Add by file name or full path").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lib.name_input)
                            .hint_text("eldenring.exe  or  D:\\Games\\X\\x.exe")
                            .desired_width(380.0),
                    );
                    if ui.button("Add").clicked() {
                        self.add_by_name("game");
                    }
                });
            });
        });
        ui.add_space(14.0);

        // Filter and sort
        let q = self.lib.search.to_lowercase();
        let mut list: Vec<AppRow> = all
            .iter()
            .filter(|r| {
                let m = match self.lib.filter {
                    Filter::All => true,
                    Filter::Favorites => r.favorite,
                    Filter::Running => running_key.as_deref() == Some(r.key.as_str()),
                    Filter::Unplayed => r.seconds == 0,
                };
                m && (q.is_empty() || r.name.to_lowercase().contains(&q))
            })
            .cloned()
            .collect();
        match self.lib.sort {
            SortBy::LastPlayed => list.sort_by(|a, b| b.last_ts.cmp(&a.last_ts).then(b.seconds.cmp(&a.seconds))),
            SortBy::MostPlayed => list.sort_by(|a, b| b.seconds.cmp(&a.seconds)),
            SortBy::Name => list.sort_by_key(|r| r.name.to_lowercase()),
            SortBy::Sessions => list.sort_by(|a, b| b.sessions.cmp(&a.sessions)),
        }

        let mut menu = self.lib.menu;
        if list.is_empty() {
            card(ui, &th, |ui| {
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    let (title, sub) = if all.is_empty() {
                        ("No games yet", "Add a game's .exe, or drop it onto the window. Steam and Epic games are found automatically.")
                    } else {
                        ("Nothing matches", "Try another filter or search.")
                    };
                    ui.label(RichText::new(title).size(18.0).strong().color(th.text));
                    ui.label(RichText::new(sub).color(th.muted));
                });
                ui.add_space(18.0);
            });
        } else if self.lib.view == LibView::Grid {
            let w = fx.poster_w;
            let gap = fx.grid_gap;
            let cols = (((ui.available_width() + gap) / (w + gap)).floor() as usize).max(1);
            for chunk in list.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for r in chunk {
                        let ls = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                        let sel = self.lib.selected == Some(r.id);
                        let cover = covers.get(&r.id).cloned();
                        game_card(ui, &th, &fx, r, ls, cover, sel, &mut actions, &mut menu);
                    }
                });
                ui.add_space(gap);
            }
        } else {
            for r in &list {
                let ls = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                let sel = self.lib.selected == Some(r.id);
                game_row(ui, &th, r, ls, covers.get(&r.id).cloned(), sel, fx.animate, &mut actions);
                ui.add_space(6.0);
            }
        }
        card_menu(&ctx, &th, &mut menu, &all, &mut actions);
        self.lib.menu = menu;

        // Delete confirmation
        if let Some(id) = self.lib.confirm_delete {
            let name = self.rows.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default();
            let mut close = false;
            egui::Window::new("Delete history?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label(format!("This removes {name} with all its sessions and time. This cannot be undone."));
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Yes, delete").color(Color32::WHITE)).fill(WARN)).clicked() {
                            actions.push(Action::Delete(id));
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.lib.confirm_delete = None;
            }
        }
        self.apply_actions(&ctx, actions);
    }

    // -------------------------------------------------------- Apps page

    pub(crate) fn page_apps(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.process_jobs(&ctx);
        let th = self.theme.clone();
        let show_system = self.lib.show_system;
        let mut apps: Vec<AppRow> = self
            .rows
            .iter()
            .filter(|r| r.category == "app" && (show_system || !detect::is_system_exe(&r.exe)))
            .cloned()
            .collect();
        let total: i64 = apps.iter().map(|r| r.seconds).sum();
        let maybe_games: usize = apps.iter().filter(|r| r.suggested && !detect::is_known_app(&r.exe)).count();
        for r in &apps {
            self.ensure_icon(&ctx, r);
        }
        let icons: HashMap<i64, PathBuf> = apps
            .iter()
            .filter_map(|r| {
                let p = media::icon_path(&self.data_dir, r.id);
                p.exists().then_some((r.id, p))
            })
            .collect();

        let q = self.lib.search.to_lowercase();
        apps.retain(|r| q.is_empty() || r.name.to_lowercase().contains(&q));
        if self.lib.app_sort_name {
            apps.sort_by_key(|r| r.name.to_lowercase());
        } else {
            apps.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(a.name.cmp(&b.name)));
        }
        let max = apps.iter().map(|r| r.seconds).max().unwrap_or(1).max(1);

        ui.horizontal_wrapped(|ui| {
            pill(ui, &th, &format!("{} programs", apps.len()), th.text);
            pill(ui, &th, &format!("{} used in range", fmt_dur(total)), th.text);
            if maybe_games > 0 {
                pill(ui, &th, &format!("{maybe_games} may be games"), WARN);
            }
        });
        ui.add_space(10.0);

        let mut actions: Vec<Action> = Vec::new();
        card(ui, &th, |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, &th, "Add program…") {
                    self.browse("app");
                }
                ui.add(egui::TextEdit::singleline(&mut self.lib.search).hint_text("Search programs").desired_width(200.0));
                ui.checkbox(&mut self.lib.show_system, "Show Windows system programs");
                ui.checkbox(&mut self.lib.app_sort_name, "Sort by name");
                if ui
                    .button("Refresh names from Windows")
                    .on_hover_text("Re-reads each program's name from its file. Names you typed yourself are never changed.")
                    .clicked()
                {
                    let list: Vec<(i64, String, String)> = self
                        .rows
                        .iter()
                        .filter(|r| !r.path.is_empty())
                        .map(|r| (r.id, r.path.clone(), r.exe.clone()))
                        .collect();
                    actions.push(Action::RefreshNames(list));
                }
            });
            ui.label(
                RichText::new("Each program shows its own icon. Double-click a name, or press Rename, to change it.")
                    .small()
                    .color(th.muted),
            );
            if maybe_games > 0 {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{maybe_games} program(s) ran fullscreen. They may be games.")).color(WARN));
                    if ui.button("Move them to Games").clicked() {
                        for r in apps.iter().filter(|r| r.suggested && !detect::is_known_app(&r.exe)) {
                            actions.push(Action::SetCategory(r.id, "game".to_string()));
                        }
                    }
                });
            }
        });
        ui.add_space(10.0);

        if apps.is_empty() {
            card(ui, &th, |ui| {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Nothing here yet").size(18.0).strong().color(th.text));
                    ui.label(RichText::new("Programs appear here as you use them.").color(th.muted));
                });
                ui.add_space(14.0);
            });
        }
        for r in &apps {
            app_row(ui, &th, r, max, icons.get(&r.id).cloned(), &mut actions);
            ui.add_space(6.0);
        }
        self.apply_actions(&ctx, actions);
    }
}
