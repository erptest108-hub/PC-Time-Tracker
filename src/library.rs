//! Games and Apps library views: poster grid, art-rich collector shelf,
//! interactive online artwork gallery (SteamGridDB + Steam CDN), and hero showcase.

use chrono::{Local, TimeZone};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Margin, Order, Rect, RichText, Rounding, Sense, Stroke, Ui};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::app::{App, GOOD, WARN};
use crate::db::AppRow;
use crate::detect;
use crate::fx::{CardSurface, Fx, PosterInfo};
use crate::media::{self, CoverCandidate};
use crate::theme::{contrast, mix, Theme};
use crate::tracker::LiveSession;
use crate::widgets::*;

const FOOTER_H: f32 = 52.0;

#[derive(PartialEq, Clone, Copy)]
pub enum Filter {
    All,
    Favorites,
    Playing,
    Backlog,
    Completed,
    Running,
    Unplayed,
}

#[derive(PartialEq, Clone, Copy)]
pub enum SortBy {
    LastPlayed,
    MostPlayed,
    Name,
    Sessions,
}

#[derive(PartialEq, Clone, Copy)]
pub enum LibView {
    Grid,
    Shelf,
    List,
}

fn sort_label(s: SortBy) -> &'static str {
    match s {
        SortBy::LastPlayed => "Last played",
        SortBy::MostPlayed => "Most played",
        SortBy::Name => "Name",
        SortBy::Sessions => "Most sessions",
    }
}

pub const STATUSES: &[(&str, &str)] = &[
    ("", "No status"),
    ("playing", "Playing"),
    ("backlog", "Backlog"),
    ("completed", "Completed"),
    ("dropped", "Dropped"),
];

pub fn status_label(s: &str) -> &'static str {
    STATUSES.iter().find(|(v, _)| *v == s).map(|(_, l)| *l).unwrap_or("No status")
}

type MenuState = Option<(i64, egui::Pos2, f64)>;

struct Done {
    key: String,
    kind: &'static str,
    id: i64,
    res: Result<String, String>,
}

pub struct GalleryState {
    pub app_id: i64,
    pub game_name: String,
    pub query: String,
    pub loading: bool,
    pub items: Vec<CoverCandidate>,
    pub thumbs: HashMap<usize, PathBuf>,
    pub failed: HashSet<usize>,
}

pub struct LibState {
    pub filter: Filter,
    pub sort: SortBy,
    pub view: LibView,
    pub search: String,
    pub selected: Option<i64>,
    pub rename_buf: String,
    pub cover_term: String,
    pub note_buf: String,
    pub name_input: String,
    pub app_sort_name: bool,
    pub show_system: bool,
    pub confirm_delete: Option<i64>,
    pub menu: MenuState,
    pub fx: Fx,
    pub gallery: Option<GalleryState>,
    busy: HashSet<String>,
    failed_icons: HashSet<i64>,
    auto_cover_tried: HashSet<i64>,
    done: Arc<Mutex<Vec<Done>>>,
    gallery_done: Arc<Mutex<Option<(i64, Result<Vec<CoverCandidate>, String>)>>>,
}

impl Default for LibState {
    fn default() -> Self {
        Self {
            filter: Filter::All,
            sort: SortBy::LastPlayed,
            view: LibView::Grid,
            search: String::new(),
            selected: None,
            rename_buf: String::new(),
            cover_term: String::new(),
            note_buf: String::new(),
            name_input: String::new(),
            app_sort_name: false,
            show_system: false,
            confirm_delete: None,
            menu: None,
            fx: Fx::default(),
            gallery: None,
            busy: HashSet::new(),
            failed_icons: HashSet::new(),
            auto_cover_tried: HashSet::new(),
            done: Arc::new(Mutex::new(Vec::new())),
            gallery_done: Arc::new(Mutex::new(None)),
        }
    }
}

enum Action {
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
    RemoveCover(i64),
    FindCover(i64, String),
    OpenGallery(i64, String),
    ApplyGalleryUrl(i64, String),
    SaveNote(i64, String),
    SetStatus(i64, String),
    RefreshNames(Vec<(i64, String, String)>),
}

// ------------------------------------------------------------ formatting

fn now_ts() -> i64 {
    Local::now().timestamp()
}

pub(crate) fn hms(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

fn ago(ts: i64) -> String {
    if ts <= 0 {
        return "never".to_string();
    }
    let d = (now_ts() - ts).max(0);
    match d {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{}m ago", d / 60),
        3600..=86_399 => format!("{}h ago", d / 3600),
        86_400..=2_591_999 => format!("{}d ago", d / 86_400),
        _ => Local
            .timestamp_opt(ts, 0)
            .single()
            .map(|t| t.format("%d %b %Y").to_string())
            .unwrap_or_else(|| "a while ago".to_string()),
    }
}

pub(crate) fn fmt_ts(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|t| t.format("%d %b  %H:%M").to_string())
        .unwrap_or_default()
}

fn plural(n: i64, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

pub(crate) fn initials(name: &str) -> String {
    let out: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| w.chars().next())
        .take(3)
        .collect::<String>()
        .to_uppercase();
    if out.is_empty() {
        "?".to_string()
    } else {
        out
    }
}

pub(crate) fn palette(name: &str) -> (Color32, Color32) {
    const PAIR: &[(Color32, Color32)] = &[
        (Color32::from_rgb(88, 101, 242), Color32::from_rgb(30, 27, 75)),
        (Color32::from_rgb(16, 185, 129), Color32::from_rgb(6, 78, 59)),
        (Color32::from_rgb(245, 158, 11), Color32::from_rgb(120, 53, 15)),
        (Color32::from_rgb(236, 72, 153), Color32::from_rgb(131, 24, 67)),
        (Color32::from_rgb(14, 165, 233), Color32::from_rgb(12, 74, 110)),
        (Color32::from_rgb(168, 85, 247), Color32::from_rgb(88, 28, 135)),
        (Color32::from_rgb(239, 68, 68), Color32::from_rgb(127, 29, 29)),
        (Color32::from_rgb(20, 184, 166), Color32::from_rgb(19, 78, 74)),
    ];
    let h = name.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    PAIR[h % PAIR.len()]
}

fn art(ui: &mut Ui, rect: Rect, cover: Option<PathBuf>, name: &str) {
    if let Some(p) = cover {
        egui::Image::from_uri(media::uri(&p)).fit_to_exact_size(rect.size()).paint_at(ui, rect);
        return;
    }
    let (top, bottom) = palette(name);
    let p = ui.painter();
    p.rect_filled(rect, Rounding::ZERO, bottom);
    let half = Rect::from_min_max(rect.min, pos2(rect.right(), rect.center().y + rect.height() * 0.1));
    p.rect_filled(half, Rounding::ZERO, mix(top, bottom, 0.35));
    let sz = (rect.width() * 0.32).clamp(16.0, 52.0);
    p.text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, initials(name), FontId::proportional(sz), Color32::from_white_alpha(230));
}

/// Paints a smooth multi-step gradient scrim at the bottom of a poster so cover art blends cleanly.
fn paint_bottom_scrim(painter: &egui::Painter, poster: Rect, height: f32, max_alpha: u8) {
    let steps = 8;
    let h = height.min(poster.height());
    let step_h = h / steps as f32;
    let top_y = poster.bottom() - h;
    for i in 0..steps {
        let t = (i + 1) as f32 / steps as f32;
        let a = (max_alpha as f32 * t * t) as u8;
        let band = Rect::from_min_max(
            pos2(poster.left(), top_y + i as f32 * step_h),
            pos2(poster.right(), top_y + (i + 1) as f32 * step_h + 0.5),
        );
        painter.rect_filled(band, Rounding::ZERO, Color32::from_black_alpha(a));
    }
}

fn pulse(ui: &Ui, animate: bool) -> f32 {
    if !animate {
        return 1.0;
    }
    let t = ui.input(|i| i.time) as f32;
    0.5 + 0.5 * (t * 4.0).sin()
}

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

fn running_pill(ui: &mut Ui, th: &Theme, elapsed: i64, w: f32, animate: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(w.max(90.0), 30.0), Sense::hover());
    let a = pulse(ui, animate);
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(8.0), mix(th.card, GOOD, 0.22));
    p.circle_filled(rect.left_center() + vec2(14.0, 0.0), 4.0 + a, GOOD);
    p.text(rect.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, "Running", FontId::proportional(13.0), GOOD);
    p.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, hms(elapsed), FontId::monospace(14.0), th.text);
}

fn row_menu(ui: &mut Ui, r: &AppRow, actions: &mut Vec<Action>) {
    ui.menu_button("···", |ui| {
        if ui.button("Rename…").clicked() {
            actions.push(Action::Rename(r.id, r.name.clone()));
            ui.close_menu();
        }
        if ui.button("🎨 Browse art online…").clicked() {
            actions.push(Action::OpenGallery(r.id, r.name.clone()));
            ui.close_menu();
        }
        if ui.button("Set cover from file…").clicked() {
            actions.push(Action::PickCover(r.id));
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

fn card_fill_for(th: &Theme, surface: CardSurface) -> Color32 {
    match surface {
        CardSurface::Solid => th.card,
        CardSurface::Glass => Color32::from_rgba_unmultiplied(th.card.r(), th.card.g(), th.card.b(), 205),
        CardSurface::Minimal => th.bg,
    }
}

// ------------------------------------------------------------ poster card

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
    let ch = fx.poster_aspect.height_for(w);
    let (rect, _) = ui.allocate_exact_size(vec2(w, ch + FOOTER_H), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);

    let poster = Rect::from_min_size(rect.min, vec2(w, ch));
    let footer = Rect::from_min_max(rect.left_top() + vec2(0.0, ch), rect.right_bottom());
    let round = Rounding::same(fx.card_round);
    let painter = ui.painter().clone();
    let pulse_v = pulse(ui, fx.animate);
    let now = now_ts();

    let card_accent = if fx.chameleon {
        cover.as_deref().and_then(media::dominant_color).unwrap_or(th.accent)
    } else {
        th.accent
    };

    let fill = card_fill_for(th, fx.card_surface);
    painter.rect_filled(rect, round, fill);

    art(ui, poster, cover, &r.name);
    let pr = ui
        .interact(poster, ui.id().with(("poster", r.id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if pr.clicked() {
        actions.push(Action::Select(r.id));
    }

    let name_chars = ((w - 22.0) / 8.8).max(8.0) as usize;
    match fx.poster_info {
        PosterInfo::PureArt => {}
        PosterInfo::Compact => {
            paint_bottom_scrim(&painter, poster, 56.0, 225);
            painter.text(
                poster.left_bottom() + vec2(10.0, -18.0),
                Align2::LEFT_CENTER,
                truncate(&r.name, name_chars),
                FontId::proportional(14.5),
                Color32::WHITE,
            );
        }
        PosterInfo::Full => {
            paint_bottom_scrim(&painter, poster, 98.0, 238);
            painter.text(
                poster.left_bottom() + vec2(11.0, -56.0),
                Align2::LEFT_CENTER,
                truncate(&r.name, name_chars),
                FontId::proportional(15.0),
                Color32::WHITE,
            );
            if !r.status.is_empty() {
                painter.text(
                    poster.right_bottom() + vec2(-10.0, -56.0),
                    Align2::RIGHT_CENTER,
                    status_label(&r.status),
                    FontId::proportional(10.5),
                    card_accent,
                );
            }
            painter.text(
                poster.left_bottom() + vec2(11.0, -37.0),
                Align2::LEFT_CENTER,
                format!("{} · {}", fmt_dur(r.seconds), plural(r.sessions, "session")),
                FontId::proportional(11.5),
                Color32::from_white_alpha(220),
            );
            painter.text(
                poster.left_bottom() + vec2(11.0, -19.0),
                Align2::LEFT_CENTER,
                format!("last played {}", ago(r.last_ts)),
                FontId::proportional(10.5),
                Color32::from_white_alpha(165),
            );
        }
    }

    if live_start.is_some() {
        let badge = Rect::from_min_size(poster.left_top() + vec2(8.0, 8.0), vec2(64.0, 22.0));
        let a = (175.0 + 80.0 * pulse_v) as u8;
        painter.rect_filled(badge, Rounding::same(6.0), Color32::from_rgba_unmultiplied(74, 222, 128, a));
        painter.text(badge.center(), Align2::CENTER_CENTER, "LIVE", FontId::proportional(11.5), Color32::BLACK);
    }

    if hovered && live_start.is_none() {
        let art_btn = Rect::from_min_size(poster.left_top() + vec2(8.0, 8.0), vec2(54.0, 24.0));
        let ar = ui
            .interact(art_btn, ui.id().with(("art_pick", r.id)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        painter.rect_filled(art_btn, Rounding::same(6.0), Color32::from_black_alpha(180));
        painter.text(art_btn.center(), Align2::CENTER_CENTER, "🎨 Art", FontId::proportional(11.5), Color32::WHITE);
        if ar.clicked() {
            actions.push(Action::OpenGallery(r.id, r.name.clone()));
        }
    }

    let star_rect = Rect::from_min_size(poster.right_top() + vec2(-38.0, 8.0), vec2(28.0, 28.0));
    let sr = ui
        .interact(star_rect, ui.id().with(("star", r.id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    painter.circle_filled(star_rect.center(), 14.0, Color32::from_black_alpha(145));
    let star_col = if r.favorite { Color32::GOLD } else { Color32::from_white_alpha(230) };
    painter.text(
        star_rect.center(),
        Align2::CENTER_CENTER,
        if r.favorite { "★" } else { "☆" },
        FontId::proportional(16.0),
        star_col,
    );
    if sr.clicked() {
        actions.push(Action::Favorite(r.id, !r.favorite));
    }

    let footer_round = Rounding { nw: 0.0, ne: 0.0, sw: fx.card_round, se: fx.card_round };
    painter.rect_filled(footer, footer_round, fill);
    let play_rect = Rect::from_min_size(footer.left_top() + vec2(10.0, 9.0), vec2(102.0, 32.0));
    if let Some(start) = live_start {
        painter.rect_filled(play_rect, Rounding::same(8.0), mix(fill, GOOD, 0.25));
        painter.text(play_rect.center(), Align2::CENTER_CENTER, hms(now - start), FontId::monospace(13.5), GOOD);
    } else if !r.path.is_empty() {
        let pl = ui
            .interact(play_rect, ui.id().with(("play", r.id)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let btn_fill = if pl.hovered() { mix(card_accent, Color32::WHITE, 0.14) } else { card_accent };
        painter.rect_filled(play_rect, Rounding::same(8.0), btn_fill);
        painter.text(play_rect.center(), Align2::CENTER_CENTER, "▶  Play", FontId::proportional(13.5), contrast(card_accent));
        if pl.clicked() {
            actions.push(Action::Launch(r.path.clone()));
        }
    }

    let menu_rect = Rect::from_min_size(footer.right_top() + vec2(-42.0, 9.0), vec2(32.0, 32.0));
    let mr = ui
        .interact(menu_rect, ui.id().with(("menu", r.id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    painter.rect_filled(menu_rect, Rounding::same(8.0), if mr.hovered() { card_accent } else { th.cell() });
    painter.text(menu_rect.center(), Align2::CENTER_CENTER, "···", FontId::proportional(15.0), th.text);
    if mr.clicked() {
        let pos = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(menu_rect.left_bottom());
        *menu = Some((r.id, pos, ui.input(|i| i.time)));
    }

    let border = if selected {
        card_accent
    } else if hovered {
        mix(th.border(), card_accent, 0.55)
    } else {
        th.border()
    };
    painter.rect_stroke(rect, round, Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border));
}

// ------------------------------------------------------------ Art-Rich Collector Game Shelf

fn collector_shelf(
    ui: &mut Ui,
    th: &Theme,
    fx: &Fx,
    list: &[AppRow],
    live: Option<&LiveSession>,
    covers: &HashMap<i64, PathBuf>,
    selected_id: Option<i64>,
    actions: &mut Vec<Action>,
) {
    let case_w = 136.0_f32;
    let case_h = 196.0_f32;
    let gap = (fx.grid_gap + fx.density.gap_boost()).max(8.0);
    let avail_w = ui.available_width();
    let per_shelf = (((avail_w - 24.0 + gap) / (case_w + gap)).floor() as usize).max(1);

    for shelf_row in list.chunks(per_shelf) {
        card_with(ui, th, 12.0, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for r in shelf_row {
                    let (rect, _) = ui.allocate_exact_size(vec2(case_w, case_h), Sense::hover());
                    let hov = ui.rect_contains_pointer(rect);
                    let resp = ui
                        .interact(rect, ui.id().with(("shelf_case", r.id)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        actions.push(Action::Select(r.id));
                    }

                    let cover = covers.get(&r.id).cloned();
                    let accent = if fx.chameleon {
                        cover.as_deref().and_then(media::dominant_color).unwrap_or(th.accent)
                    } else {
                        th.accent
                    };

                    let round = Rounding::same(6.0);
                    let spine_w = 10.0_f32;
                    let spine_rect = Rect::from_min_size(rect.min, vec2(spine_w, case_h));
                    let art_rect = Rect::from_min_max(rect.min + vec2(spine_w, 0.0), rect.max);

                    art(ui, art_rect, cover, &r.name);
                    let p = ui.painter();
                    p.rect_filled(
                        spine_rect,
                        Rounding { nw: 6.0, ne: 0.0, sw: 6.0, se: 0.0 },
                        mix(accent, Color32::BLACK, 0.25),
                    );
                    p.line_segment(
                        [pos2(art_rect.left(), rect.top()), pos2(art_rect.left(), rect.bottom())],
                        Stroke::new(1.0_f32, Color32::from_white_alpha(45)),
                    );

                    paint_bottom_scrim(p, art_rect, 62.0, 235);
                    p.text(
                        art_rect.left_bottom() + vec2(7.0, -28.0),
                        Align2::LEFT_CENTER,
                        truncate(&r.name, 14),
                        FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                    let is_live = live.map(|l| l.key == r.key).unwrap_or(false);
                    let sub_text = if is_live {
                        "● LIVE".to_string()
                    } else if r.seconds > 0 {
                        fmt_dur(r.seconds)
                    } else {
                        "Unplayed".to_string()
                    };
                    p.text(
                        art_rect.left_bottom() + vec2(7.0, -12.0),
                        Align2::LEFT_CENTER,
                        sub_text,
                        FontId::proportional(10.5),
                        if is_live { GOOD } else { Color32::from_white_alpha(185) },
                    );

                    if r.favorite {
                        p.circle_filled(art_rect.right_top() + vec2(-14.0, 14.0), 10.0, Color32::from_black_alpha(150));
                        p.text(art_rect.right_top() + vec2(-14.0, 14.0), Align2::CENTER_CENTER, "★", FontId::proportional(12.0), Color32::GOLD);
                    }

                    if hov {
                        let art_btn = Rect::from_min_size(art_rect.left_top() + vec2(6.0, 6.0), vec2(46.0, 20.0));
                        let ar = ui
                            .interact(art_btn, ui.id().with(("shelf_art", r.id)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        p.rect_filled(art_btn, Rounding::same(4.0), Color32::from_black_alpha(185));
                        p.text(art_btn.center(), Align2::CENTER_CENTER, "🎨 Art", FontId::proportional(10.5), Color32::WHITE);
                        if ar.clicked() {
                            actions.push(Action::OpenGallery(r.id, r.name.clone()));
                        }
                    }

                    let sel = selected_id == Some(r.id);
                    p.rect_stroke(
                        rect,
                        round,
                        Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel || hov { accent } else { th.border() }),
                    );
                    resp.on_hover_text(format!("{}\n{} · {}", r.name, fmt_dur(r.seconds), status_label(&r.status)));
                }
            });

            ui.add_space(4.0);
            let (plank, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(plank, Rounding::same(4.0), mix(th.card, th.accent, 0.22));
            p.line_segment(
                [plank.left_top() + vec2(4.0, 1.0), plank.right_top() + vec2(-4.0, 1.0)],
                Stroke::new(1.0_f32, Color32::from_white_alpha(30)),
            );
        });
        ui.add_space(10.0);
    }
}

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
                ui.set_min_width(205.0);
                ui.label(RichText::new(truncate(&r.name, 28)).strong().color(th.text));
                ui.separator();
                if !r.path.is_empty() && ui.button("▶  Play").clicked() {
                    actions.push(Action::Launch(r.path.clone()));
                    close = true;
                }
                if ui.button("🎨  Browse art online…").clicked() {
                    actions.push(Action::OpenGallery(r.id, r.name.clone()));
                    close = true;
                }
                if ui.button("Set cover from file…").clicked() {
                    actions.push(Action::PickCover(r.id));
                    close = true;
                }
                if ui.button("Remove cover").clicked() {
                    actions.push(Action::RemoveCover(r.id));
                    close = true;
                }
                if ui.button("Rename…").clicked() {
                    actions.push(Action::Rename(r.id, r.name.clone()));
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
                    if !r.note.trim().is_empty() {
                        ui.label(RichText::new(format!("📌 Left off: {}", r.note)).small().color(th.accent));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(hms(elapsed)).monospace().size(34.0).strong().color(GOOD));
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn hero(
    ui: &mut Ui,
    th: &Theme,
    fx: &Fx,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    rename_buf: &mut String,
    cover_term: &mut String,
    note_buf: &mut String,
    actions: &mut Vec<Action>,
) {
    let hero_accent = if fx.chameleon {
        cover.as_deref().and_then(media::dominant_color).unwrap_or(th.accent)
    } else {
        th.accent
    };

    egui::Frame::none()
        .fill(mix(th.card, hero_accent, 0.09))
        .rounding(Rounding::same(fx.card_round + 2.0))
        .stroke(Stroke::new(1.5_f32, hero_accent))
        .inner_margin(Margin::same(18.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(170.0, 250.0), Sense::hover());
                art(ui, rect, cover, &r.name);
                ui.add_space(22.0);
                ui.vertical(|ui| {
                    let tag = if live_start.is_some() { "● PLAYING NOW" } else { "SELECTED GAME" };
                    ui.label(RichText::new(tag).small().strong().color(if live_start.is_some() { GOOD } else { hero_accent }));
                    ui.label(RichText::new(&r.name).size(30.0).strong().color(th.text));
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
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut *rename_buf).desired_width(220.0).hint_text("Custom name"));
                        if ui.button("Save name").clicked() {
                            actions.push(Action::SaveName(r.id, rename_buf.clone()));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut *cover_term).desired_width(220.0).hint_text("Game title to search covers"));
                        if primary_button(ui, th, "🎨 Browse Art Gallery") {
                            actions.push(Action::OpenGallery(r.id, cover_term.clone()));
                        }
                        if ui.button("Auto-fetch").clicked() {
                            actions.push(Action::FindCover(r.id, cover_term.clone()));
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if !r.path.is_empty() && primary_button(ui, th, "▶  Play") {
                            actions.push(Action::Launch(r.path.clone()));
                        }
                        if ui.button("Set cover file…").clicked() {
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
                    ui.label(RichText::new("Where I left off").small().strong().color(hero_accent));
                    ui.add(egui::TextEdit::singleline(&mut *note_buf).desired_width(380.0).hint_text("One line: boss defeated, next quest, or build goal"));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Status").small().color(th.muted));
                        let mut st = r.status.clone();
                        egui::ComboBox::from_id_salt(("status", r.id))
                            .width(150.0)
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
                    ui.add_sized([220.0, 20.0], egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate());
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

// ------------------------------------------------------------ background jobs & Online Art Gallery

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

fn forget_entity_images(ctx: &egui::Context, data_dir: &std::path::Path, id: i64) {
    ctx.forget_image(&media::uri(&media::icon_path(data_dir, id)));
    let dir = media::media_dir(data_dir);
    for ext in ["jpg", "png", "jpeg", "webp", "bmp"] {
        let p = dir.join(format!("cover_{id}.{ext}"));
        media::invalidate_color(&p);
        ctx.forget_image(&media::uri(&p));
    }
}

impl App {
    fn start_gallery_search(&mut self, ctx: &egui::Context, app_id: i64, game_name: String, query: String) {
        self.lib.gallery = Some(GalleryState {
            app_id,
            game_name,
            query: query.clone(),
            loading: true,
            items: Vec::new(),
            thumbs: HashMap::new(),
            failed: HashSet::new(),
        });
        let slot = self.lib.gallery_done.clone();
        let sgdb = self.lib.fx.sgdb_key.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = media::search_covers(&query, &sgdb);
            if let Ok(mut s) = slot.lock() {
                *s = Some((app_id, res));
            }
            ctx.request_repaint();
        });
    }

    pub(crate) fn process_jobs(&mut self, ctx: &egui::Context) {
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
                ("icon", Ok(_)) => forget_entity_images(ctx, &self.data_dir, d.id),
                ("cover", Ok(name)) => {
                    forget_entity_images(ctx, &self.data_dir, d.id);
                    self.toast(format!("Cover set from {name}"));
                }
                ("cover", Err(e)) => self.toast(e),
                ("autocover", Ok(_)) => forget_entity_images(ctx, &self.data_dir, d.id),
                ("autocover", Err(_)) => {}
                ("gthumb", Ok(path_str)) => {
                    if let Some(gal) = self.lib.gallery.as_mut() {
                        let p = PathBuf::from(&path_str);
                        ctx.forget_image(&media::uri(&p));
                        gal.thumbs.insert(d.id as usize, p);
                    }
                }
                ("gthumb", Err(_)) => {
                    if let Some(gal) = self.lib.gallery.as_mut() {
                        gal.failed.insert(d.id as usize);
                    }
                }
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

        let gal_res = self.lib.gallery_done.lock().ok().and_then(|mut s| s.take());
        if let Some((app_id, res)) = gal_res {
            match res {
                Ok(items) => {
                    if let Some(gal) = self.lib.gallery.as_mut() {
                        if gal.app_id == app_id {
                            gal.loading = false;
                            gal.items = items.clone();
                        }
                    }
                    let dir = media::media_dir(&self.data_dir);
                    for (idx, cand) in items.into_iter().enumerate() {
                        let out = dir.join(format!("gal_thumb_{idx}.jpg"));
                        let url = cand.url;
                        spawn_job(&mut self.lib, ctx, "gthumb", idx as i64, move || {
                            media::download_cover_url(&url, &out)?;
                            Ok(out.to_string_lossy().to_string())
                        });
                    }
                }
                Err(e) => {
                    if let Some(gal) = self.lib.gallery.as_mut() {
                        gal.loading = false;
                    }
                    self.toast(e);
                }
            }
        }
    }

    pub(crate) fn refetch_all_game_covers(&mut self, ctx: &egui::Context) {
        let game_ids: Vec<i64> = self.rows.iter().filter(|r| r.category == "game").map(|r| r.id).collect();
        for id in game_ids {
            media::remove_cover(&self.data_dir, id);
            forget_entity_images(ctx, &self.data_dir, id);
        }
        self.lib.auto_cover_tried.clear();
        self.lib.fx.auto_cover = true;
        self.toast("Re-fetching vertical cover art for all games…");
    }

    pub(crate) fn ensure_auto_covers(&mut self, ctx: &egui::Context) {
        if !self.lib.fx.auto_cover {
            return;
        }
        let live_key = self.live.as_ref().map(|l| l.key.clone());
        let mut candidates: Vec<(bool, i64, String)> = self
            .rows
            .iter()
            .filter(|r| r.category == "game")
            .filter(|r| !self.lib.auto_cover_tried.contains(&r.id))
            .filter(|r| media::cover_path(&self.data_dir, r.id).is_none())
            .map(|r| {
                let is_live = live_key.as_deref() == Some(r.key.as_str());
                (is_live, r.id, r.name.clone())
            })
            .collect();

        // Prioritize the currently running game first
        candidates.sort_by(|a, b| b.0.cmp(&a.0));

        for (_is_live, id, raw_name) in candidates {
            if self.lib.busy.iter().filter(|k| k.starts_with("autocover:")).count() >= 2 {
                break;
            }
            self.lib.auto_cover_tried.insert(id);
            let term = media::clean_search_term(&raw_name);
            if term.is_empty() {
                continue;
            }
            let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
            let dd = self.data_dir.clone();
            let key = self.lib.fx.sgdb_key.clone();
            spawn_job(&mut self.lib, ctx, "autocover", id, move || {
                if media::cover_path(&dd, id).is_some() {
                    return Ok("exists".to_string());
                }
                media::find_cover(&term, &out, &key)
            });
        }
    }

    pub(crate) fn ensure_icon(&mut self, ctx: &egui::Context, r: &AppRow) {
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
                    forget_entity_images(ctx, &self.data_dir, id);
                    self.toast("Cover updated (compressed to compact JPEG)");
                }
                Err(e) => self.toast(e),
            }
        }
    }

    pub(crate) fn select_game(&mut self, id: i64) {
        self.lib.selected = Some(id);
        let name = self.rows.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default();
        self.lib.rename_buf = name.clone();
        self.lib.cover_term = name;
        self.lib.note_buf = self.rows.iter().find(|r| r.id == id).map(|r| r.note.clone()).unwrap_or_default();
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
                        self.select_game(id);
                    }
                }
                Action::SetCategory(id, c) => {
                    let _ = self.db.set_category(id, &c);
                    if c == "game" {
                        self.lib.auto_cover_tried.remove(&id);
                    }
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
                    forget_entity_images(ctx, &self.data_dir, id);
                    self.toast("Cover removed");
                }
                Action::OpenGallery(id, name) => {
                    self.start_gallery_search(ctx, id, name.clone(), name);
                }
                Action::ApplyGalleryUrl(id, url) => {
                    let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
                    let dd = self.data_dir.clone();
                    spawn_job(&mut self.lib, ctx, "cover", id, move || {
                        media::remove_cover(&dd, id);
                        media::download_cover_url(&url, &out)
                    });
                    self.lib.gallery = None;
                    self.toast("Applying selected cover artwork…");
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

    fn show_art_gallery(&mut self, ctx: &egui::Context, th: &Theme, actions: &mut Vec<Action>) {
        let Some(mut gal) = self.lib.gallery.take() else { return };
        let mut keep_open = true;
        let mut trigger_search: Option<String> = None;

        let max_w = (ctx.screen_rect().width() - 48.0).clamp(360.0, 740.0);
        let max_h = (ctx.screen_rect().height() - 64.0).clamp(320.0, 500.0);

        egui::Window::new(format!("🎨 Online Artwork Gallery — {}", gal.game_name))
            .collapsible(false)
            .resizable(false)
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([max_w, max_h])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut gal.query)
                            .desired_width(290.0)
                            .hint_text("Search game title on SteamGridDB & Steam…"),
                    );
                    if primary_button(ui, th, "Search") {
                        trigger_search = Some(gal.query.clone());
                    }
                    if ui.button("Close").clicked() {
                        keep_open = false;
                    }
                });
                ui.add_space(6.0);

                if gal.loading {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Searching SteamGridDB & Steam Store artwork…").color(th.muted));
                    });
                } else {
                    let visible: Vec<(usize, &CoverCandidate)> = gal
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(idx, _)| !gal.failed.contains(idx))
                        .collect();

                    if visible.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("No available artwork previews matched. Try a shorter title above.").color(th.muted));
                        });
                    } else {
                        let cols = ((max_w - 20.0) / 168.0).floor().max(1.0) as usize;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for chunk in visible.chunks(cols) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for &(idx, cand) in chunk {
                                        egui::Frame::none()
                                            .fill(th.card)
                                            .rounding(Rounding::same(8.0))
                                            .stroke(Stroke::new(1.0_f32, th.border()))
                                            .inner_margin(Margin::same(8.0))
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    let (rect, resp) = ui.allocate_exact_size(vec2(138.0, 192.0), Sense::click());
                                                    if let Some(p) = gal.thumbs.get(&idx) {
                                                        egui::Image::from_uri(media::uri(p)).fit_to_exact_size(rect.size()).paint_at(ui, rect);
                                                    } else {
                                                        ui.painter().rect_filled(rect, Rounding::same(4.0), th.cell());
                                                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Fetching…", FontId::proportional(11.0), th.muted);
                                                    }
                                                    ui.add_space(4.0);
                                                    ui.label(RichText::new(&cand.source).small().strong().color(th.accent));
                                                    ui.label(RichText::new(truncate(&cand.label, 19)).small().color(th.muted));
                                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                                                        || primary_button(ui, th, "Use Cover")
                                                    {
                                                        actions.push(Action::ApplyGalleryUrl(gal.app_id, cand.url.clone()));
                                                    }
                                                });
                                            });
                                    }
                                });
                                ui.add_space(10.0);
                            }
                        });
                    }
                }
            });

        if let Some(q) = trigger_search {
            self.start_gallery_search(ctx, gal.app_id, gal.game_name, q);
        } else if keep_open {
            self.lib.gallery = Some(gal);
        }
    }

    // -------------------------------------------------------- Games page

    pub(crate) fn page_games(&mut self, ui: &mut Ui) {
        self.fx_ready();
        self.process_jobs(ui.ctx());
        let th = self.theme.clone();
        let fx = self.lib.fx.clone();
        let live = self.live.clone();
        let mut actions = Vec::new();

        if fx.animate && live.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }

        let all_games: Vec<AppRow> = self.rows.iter().filter(|r| r.category == "game").cloned().collect();
        let total_game_secs: i64 = all_games.iter().map(|r| r.seconds).sum();

        for r in &all_games {
            self.ensure_icon(ui.ctx(), r);
        }

        let q = self.lib.search.trim().to_lowercase();
        let mut games: Vec<AppRow> = all_games
            .iter()
            .filter(|r| match self.lib.filter {
                Filter::All => true,
                Filter::Favorites => r.favorite,
                Filter::Playing => r.status == "playing",
                Filter::Backlog => r.status == "backlog",
                Filter::Completed => r.status == "completed",
                Filter::Running => live.as_ref().map(|l| l.key == r.key).unwrap_or(false),
                Filter::Unplayed => r.seconds == 0,
            })
            .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.note.to_lowercase().contains(&q))
            .cloned()
            .collect();

        match self.lib.sort {
            SortBy::LastPlayed => games.sort_by(|a, b| b.last_ts.cmp(&a.last_ts).then_with(|| b.seconds.cmp(&a.seconds))),
            SortBy::MostPlayed => games.sort_by(|a, b| b.seconds.cmp(&a.seconds)),
            SortBy::Name => games.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortBy::Sessions => games.sort_by(|a, b| b.sessions.cmp(&a.sessions)),
        }

        let mut covers: HashMap<i64, PathBuf> = HashMap::new();
        for r in &all_games {
            if let Some(p) = media::cover_path(&self.data_dir, r.id) {
                covers.insert(r.id, p);
            }
        }

        ui.add_space(12.0);

        // Responsive, zero-overlap command header
        card_with(ui, &th, 14.0, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Game Library").size(24.0).strong().color(th.text));
                    ui.label(
                        RichText::new(format!(
                            "{} · {} total playtime",
                            plural(all_games.len() as i64, "game"),
                            fmt_dur(total_game_secs)
                        ))
                        .small()
                        .color(th.muted),
                    );
                });
                ui.add_space(12.0);
                for (mode, label) in [(LibView::Grid, "⊞ Grid"), (LibView::Shelf, "📚 Art Shelf"), (LibView::List, "☰ List")] {
                    if chip(ui, &th, label, self.lib.view == mode) {
                        self.lib.view = mode;
                    }
                }
                if ui
                    .button("🎲 Backlog Roulette")
                    .on_hover_text("Pick a random game from your Backlog or uncompleted titles")
                    .clicked()
                {
                    let pool: Vec<&AppRow> = {
                        let bl: Vec<&AppRow> = all_games.iter().filter(|g| g.status == "backlog").collect();
                        if bl.is_empty() {
                            all_games.iter().filter(|g| g.status != "completed" && g.status != "dropped").collect()
                        } else {
                            bl
                        }
                    };
                    if let Some(pick) = pool.get((now_ts().unsigned_abs() as usize) % pool.len().max(1)) {
                        let id = pick.id;
                        let name = pick.name.clone();
                        actions.push(Action::Select(id));
                        self.toast(format!("🎲 Roulette picked: {name}"));
                    } else {
                        self.toast("Add some games first to spin Backlog Roulette!");
                    }
                }
                if primary_button(ui, &th, "+ Add game…") {
                    self.browse("game");
                }
            });

            ui.add_space(8.0);

            // Row 2: Filter chips (wraps cleanly)
            ui.horizontal_wrapped(|ui| {
                for (f, label) in [
                    (Filter::All, "All"),
                    (Filter::Favorites, "★ Favorites"),
                    (Filter::Playing, "Playing"),
                    (Filter::Backlog, "Backlog"),
                    (Filter::Completed, "Completed"),
                    (Filter::Running, "● Live"),
                    (Filter::Unplayed, "Unplayed"),
                ] {
                    if chip(ui, &th, label, self.lib.filter == f) {
                        self.lib.filter = f;
                    }
                }
            });

            ui.add_space(6.0);

            // Row 3: Sort & Search (never overlaps chips on narrow windows)
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Sort:").small().color(th.muted));
                egui::ComboBox::from_id_salt("game_sort")
                    .width(145.0)
                    .selected_text(sort_label(self.lib.sort))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.lib.sort, SortBy::LastPlayed, "Last played");
                        ui.selectable_value(&mut self.lib.sort, SortBy::MostPlayed, "Most played");
                        ui.selectable_value(&mut self.lib.sort, SortBy::Name, "Name (A–Z)");
                        ui.selectable_value(&mut self.lib.sort, SortBy::Sessions, "Most sessions");
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.search)
                        .desired_width(220.0)
                        .hint_text("Search games or notes…"),
                );
                if !self.lib.search.is_empty() && ui.small_button("✕").clicked() {
                    self.lib.search.clear();
                }
            });
        });

        ui.add_space(10.0);

        if let Some(ref l) = live {
            if let Some(r) = all_games.iter().find(|r| r.key == l.key) {
                now_playing(ui, &th, r, now_ts() - l.start, covers.get(&r.id).cloned(), fx.animate);
                ui.add_space(10.0);
            }
        }

        if let Some(del_id) = self.lib.confirm_delete {
            if let Some(r) = all_games.iter().find(|r| r.id == del_id) {
                egui::Frame::none()
                    .fill(mix(th.card, WARN, 0.18))
                    .rounding(Rounding::same(th.rounding))
                    .stroke(Stroke::new(1.2_f32, WARN))
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("Delete '{}' and all its recorded sessions permanently?", r.name))
                                    .strong()
                                    .color(th.text),
                            );
                            if ui.add(egui::Button::new(RichText::new("Yes, delete").color(WARN))).clicked() {
                                actions.push(Action::Delete(del_id));
                                self.lib.confirm_delete = None;
                            }
                            if ui.button("Cancel").clicked() {
                                self.lib.confirm_delete = None;
                            }
                        });
                    });
                ui.add_space(10.0);
            }
        }

        if let Some(sel_id) = self.lib.selected {
            if let Some(r) = all_games.iter().find(|r| r.id == sel_id) {
                let live_start = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                hero(
                    ui,
                    &th,
                    &fx,
                    r,
                    live_start,
                    covers.get(&r.id).cloned(),
                    &mut self.lib.rename_buf,
                    &mut self.lib.cover_term,
                    &mut self.lib.note_buf,
                    &mut actions,
                );
                ui.add_space(12.0);
            }
        }

        if games.is_empty() {
            card(ui, &th, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    ui.label(RichText::new("No games match this view").size(18.0).strong().color(th.text));
                    ui.label(
                        RichText::new("Drop any .exe onto this window, click '+ Add game…', or type an executable name below.")
                            .small()
                            .color(th.muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.lib.name_input)
                                .desired_width(240.0)
                                .hint_text("e.g. WutheringWaves.exe"),
                        );
                        if primary_button(ui, &th, "Add by name") {
                            self.add_by_name("game");
                        }
                    });
                    ui.add_space(18.0);
                });
            });
        } else {
            let eff_gap = (fx.grid_gap + fx.density.gap_boost()).max(6.0);
            match self.lib.view {
                LibView::Grid => {
                    let avail = ui.available_width();
                    let step = fx.poster_w + eff_gap;
                    let cols = ((avail + eff_gap) / step).floor().max(1.0) as usize;
                    for chunk in games.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = eff_gap;
                            for r in chunk {
                                let live_start = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                                game_card(
                                    ui,
                                    &th,
                                    &fx,
                                    r,
                                    live_start,
                                    covers.get(&r.id).cloned(),
                                    self.lib.selected == Some(r.id),
                                    &mut actions,
                                    &mut self.lib.menu,
                                );
                            }
                        });
                        ui.add_space(eff_gap);
                    }
                    card_menu(ui.ctx(), &th, &mut self.lib.menu, &all_games, &mut actions);
                }
                LibView::Shelf => {
                    collector_shelf(
                        ui,
                        &th,
                        &fx,
                        &games,
                        live.as_ref(),
                        &covers,
                        self.lib.selected,
                        &mut actions,
                    );
                }
                LibView::List => {
                    for r in &games {
                        let live_start = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                        game_row(
                            ui,
                            &th,
                            r,
                            live_start,
                            covers.get(&r.id).cloned(),
                            self.lib.selected == Some(r.id),
                            fx.animate,
                            &mut actions,
                        );
                        ui.add_space(6.0);
                    }
                }
            }
        }

        let ctx = ui.ctx().clone();
        self.show_art_gallery(&ctx, &th, &mut actions);
        self.apply_actions(&ctx, actions);
    }

    // -------------------------------------------------------- Apps page

    pub(crate) fn page_apps(&mut self, ui: &mut Ui) {
        self.process_jobs(ui.ctx());
        let th = self.theme.clone();
        let mut actions = Vec::new();

        let q = self.lib.search.trim().to_lowercase();
        let mut apps: Vec<AppRow> = self
            .rows
            .iter()
            .filter(|r| r.category != "game")
            .filter(|r| self.lib.show_system || !detect::is_system_exe(&r.exe))
            .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.exe.to_lowercase().contains(&q))
            .cloned()
            .collect();

        if self.lib.app_sort_name {
            apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        } else {
            apps.sort_by(|a, b| b.seconds.cmp(&a.seconds));
        }

        let total_secs: i64 = apps.iter().map(|r| r.seconds).sum();
        let max_secs = apps.iter().map(|r| r.seconds).max().unwrap_or(1).max(1);

        ui.add_space(12.0);
        card_with(ui, &th, 14.0, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Tracked Apps").size(24.0).strong().color(th.text));
                    ui.label(
                        RichText::new(format!(
                            "{} · {} total screen time",
                            plural(apps.len() as i64, "app"),
                            fmt_dur(total_secs)
                        ))
                        .small()
                        .color(th.muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_button(ui, &th, "+ Add app…") {
                        self.browse("app");
                    }
                    if ui.button("Refresh names").clicked() {
                        let list: Vec<(i64, String, String)> = apps
                            .iter()
                            .filter(|r| !r.path.is_empty())
                            .map(|r| (r.id, r.path.clone(), r.exe.clone()))
                            .collect();
                        actions.push(Action::RefreshNames(list));
                    }
                    ui.checkbox(&mut self.lib.show_system, "Show system");
                    if chip(ui, &th, "A–Z", self.lib.app_sort_name) {
                        self.lib.app_sort_name = !self.lib.app_sort_name;
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.lib.search).desired_width(180.0).hint_text("Search apps…"));
                });
            });
        });

        ui.add_space(10.0);
        for r in &apps {
            self.ensure_icon(ui.ctx(), r);
            let icon = {
                let p = media::icon_path(&self.data_dir, r.id);
                p.exists().then_some(p)
            };
            app_row(ui, &th, r, max_secs, icon, &mut actions);
            ui.add_space(6.0);
        }

        self.apply_actions(ui.ctx(), actions);
    }
}