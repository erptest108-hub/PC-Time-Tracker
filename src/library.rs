//! Games and Apps library views: Chameleon spotlight hero, responsive poster grid
//! (Solid / Glass / Minimal + Full / Compact / PureArt), collector shelf, high-density
//! list, Focus analytics strip, adaptive docked/modal tabbed Inspector, vector icons,
//! drag-and-drop cue, and lossless merge / de-merge.

use chrono::{Local, TimeZone};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Margin, Order, Pos2,
    Rect, RichText, Rounding, Sense, Shape, Stroke, Ui,
};
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::app::{App, GOOD, WARN};
use crate::db::AppRow;
use crate::detect;
use crate::fx::{CardSurface, Fx, PosterInfo};
use crate::media::{self, CoverCandidate};
use crate::theme::{contrast, lighten, mix, with_alpha, Theme};
use crate::tracker::LiveSession;
use crate::widgets::fmt_dur;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const DOCK_BREAKPOINT: f32 = 960.0;
const WIDE_TOOLBAR_BP: f32 = 760.0;
const NO_STROKE: Stroke = Stroke { width: 0.0, color: Color32::TRANSPARENT };

// ------------------------------------------------------------ Semantic Surface Tokens

#[derive(Clone, Copy)]
struct Pal {
    is_light: bool,
    scale: f32,
    glow_strength: f32,
    reduce_motion: bool,
    panel: Color32,
    card: Color32,
    card_hover: Color32,
    well: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent_alt: Color32,
    accent_fg: Color32,
    good: Color32,
    warn: Color32,
    danger: Color32,
    rounding: f32,
}

impl Pal {
    fn from_theme(th: &Theme) -> Self {
        let is_light = th.is_light();
        let base_bg = Color32::from_rgb(th.bg.r(), th.bg.g(), th.bg.b());
        let base_card = Color32::from_rgb(th.card.r(), th.card.g(), th.card.b());

        let panel_rgb = if !is_light {
            mix(base_bg, base_card, 0.78)
        } else {
            mix(base_card, base_bg, 0.20)
        };
        let well_rgb = th.cell();
        let card_hover = mix(base_card, th.text, if !is_light { 0.065 } else { 0.035 });

        let good = if is_light {
            mix(GOOD, Color32::from_rgb(10, 92, 42), 0.35)
        } else {
            GOOD
        };
        let warn = if is_light {
            mix(WARN, Color32::from_rgb(142, 76, 0), 0.38)
        } else {
            WARN
        };

        Self {
            is_light,
            scale: th.font_scale.clamp(0.85, 1.35),
            glow_strength: th.glow_strength,
            reduce_motion: th.reduce_motion,
            panel: with_alpha(panel_rgb, 0.96),
            card: with_alpha(base_card, 0.98),
            card_hover,
            well: well_rgb,
            border: th.border(),
            border_strong: th.border_strong(),
            text: th.text,
            muted: th.muted,
            accent: th.accent,
            accent_alt: th.accent_alt,
            accent_fg: contrast(th.accent),
            good,
            warn,
            danger: th.danger(),
            rounding: th.control_rounding().clamp(4.0, 12.0),
        }
    }

    fn fid(&self, size: f32) -> FontId {
        FontId::proportional((size * self.scale).max(8.5))
    }

    fn mono(&self, size: f32) -> FontId {
        FontId::monospace((size * self.scale).max(8.5))
    }

    fn geom(&self, v: f32) -> f32 {
        v * self.scale.clamp(0.88, 1.28)
    }

    fn glow(&self, color: Color32, alpha: f32) -> Color32 {
        with_alpha(color, (alpha * self.glow_strength).clamp(0.0, 1.0))
    }

    fn status_color(&self, status: &str) -> Color32 {
        match status {
            "playing" => self.good,
            "backlog" => self.accent_alt,
            "completed" => self.accent,
            "dropped" => self.muted,
            _ => self.muted,
        }
    }
}

// ------------------------------------------------------------ Vector Iconography

fn ico_play(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let r = s * 0.44;
    let pts = vec![
        pos2(c.x - r * 0.56, c.y - r * 0.92),
        pos2(c.x + r * 1.02, c.y),
        pos2(c.x - r * 0.56, c.y + r * 0.92),
    ];
    p.add(Shape::convex_polygon(pts, col, NO_STROKE));
}

fn ico_close(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let r = s * 0.34;
    let st = Stroke::new(1.5_f32, col);
    p.line_segment([pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)], st);
    p.line_segment([pos2(c.x + r, c.y - r), pos2(c.x - r, c.y + r)], st);
}

fn ico_search(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.4_f32, col);
    let r = s * 0.28;
    let cc = pos2(c.x - s * 0.08, c.y - s * 0.08);
    p.circle_stroke(cc, r, st);
    p.line_segment([cc + vec2(r * 0.72, r * 0.72), pos2(c.x + s * 0.36, c.y + s * 0.36)], st);
}

fn ico_star(p: &egui::Painter, c: Pos2, s: f32, col: Color32, filled: bool) {
    let outer = s * 0.45;
    let inner = outer * 0.44;
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rad = if i % 2 == 0 { outer } else { inner };
        pts.push(pos2(c.x + rad * ang.cos(), c.y + rad * ang.sin()));
    }
    if filled {
        p.add(Shape::convex_polygon(pts.clone(), col, NO_STROKE));
    }
    p.add(Shape::closed_line(pts, Stroke::new(1.25_f32, col)));
}

fn ico_grid(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let half = s * 0.38;
    let sq = s * 0.30;
    let gap = half - sq;
    let st = Stroke::new(1.3_f32, col);
    for (dx, dy) in [(-half, -half), (gap, -half), (-half, gap), (gap, gap)] {
        let r = Rect::from_min_size(pos2(c.x + dx, c.y + dy), vec2(sq, sq));
        p.rect_stroke(r, Rounding::same(1.5), st);
    }
}

fn ico_shelf(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.3_f32, col);
    let top = c.y - s * 0.34;
    let bot = c.y + s * 0.24;
    for dx in [-s * 0.28, -s * 0.04, s * 0.20] {
        let r = Rect::from_min_max(pos2(c.x + dx, top), pos2(c.x + dx + s * 0.14, bot));
        p.rect_stroke(r, Rounding::same(1.0), st);
    }
    p.line_segment([pos2(c.x - s * 0.4, bot + s * 0.12), pos2(c.x + s * 0.4, bot + s * 0.12)], st);
}

fn ico_list(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.4_f32, col);
    for dy in [-s * 0.26, 0.0, s * 0.26] {
        p.line_segment([pos2(c.x - s * 0.36, c.y + dy), pos2(c.x + s * 0.36, c.y + dy)], st);
    }
}

fn ico_more(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let r = (s * 0.095).max(1.35);
    for dx in [-s * 0.28, 0.0, s * 0.28] {
        p.circle_filled(pos2(c.x + dx, c.y), r, col);
    }
}

fn ico_check(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let pts = vec![
        pos2(c.x - s * 0.30, c.y + s * 0.02),
        pos2(c.x - s * 0.06, c.y + s * 0.26),
        pos2(c.x + s * 0.34, c.y - s * 0.24),
    ];
    p.add(Shape::line(pts, Stroke::new(1.7_f32, col)));
}

fn ico_chevron(p: &egui::Painter, c: Pos2, s: f32, col: Color32, expanded: bool) {
    let st = Stroke::new(1.4_f32, col);
    let r = s * 0.24;
    let pts = if expanded {
        vec![pos2(c.x - r, c.y - r * 0.55), pos2(c.x, c.y + r * 0.55), pos2(c.x + r, c.y - r * 0.55)]
    } else {
        vec![pos2(c.x - r * 0.55, c.y - r), pos2(c.x + r * 0.55, c.y), pos2(c.x - r * 0.55, c.y + r)]
    };
    p.add(Shape::line(pts, st));
}

fn ico_link(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.35_f32, col);
    let rw = s * 0.44;
    let rh = s * 0.30;
    let left = Rect::from_center_size(pos2(c.x - s * 0.14, c.y), vec2(rw, rh));
    let right = Rect::from_center_size(pos2(c.x + s * 0.14, c.y), vec2(rw, rh));
    p.rect_stroke(left, Rounding::same(rh * 0.5), st);
    p.rect_stroke(right, Rounding::same(rh * 0.5), st);
}

fn ico_folder(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let st = Stroke::new(1.3_f32, col);
    let x0 = c.x - s * 0.38;
    let x1 = c.x + s * 0.38;
    let y0 = c.y - s * 0.28;
    let y1 = c.y + s * 0.30;
    let pts = vec![
        pos2(x0, y0),
        pos2(x0 + s * 0.28, y0),
        pos2(x0 + s * 0.38, y0 + s * 0.12),
        pos2(x1, y0 + s * 0.12),
        pos2(x1, y1),
        pos2(x0, y1),
    ];
    p.add(Shape::closed_line(pts, st));
}

fn paint_soft_orb(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, max_alpha: f32) {
    let bands = 10usize;
    for step in (1..=bands).rev() {
        let frac = step as f32 / bands as f32;
        let falloff = (1.0 - frac).powf(2.0);
        let a = (max_alpha * falloff / (bands as f32 * 0.26)).clamp(0.0, 255.0) as u8;
        if a > 0 {
            painter.circle_filled(
                center,
                radius * frac,
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a),
            );
        }
    }
}

// ------------------------------------------------------------ Core Primitives

fn ui_btn(ui: &mut Ui, pal: &Pal, label: &str, fill: Color32, fg: Color32, border: Color32, h: f32) -> bool {
    let btn = egui::Button::new(RichText::new(label).font(pal.fid(12.2)).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(pal.rounding.min(8.0)))
        .min_size(vec2(0.0, h));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn btn_primary(ui: &mut Ui, pal: &Pal, label: &str) -> bool {
    let btn = egui::Button::new(RichText::new(label).font(pal.fid(12.2)).strong().color(pal.accent_fg))
        .fill(pal.accent)
        .stroke(NO_STROKE)
        .rounding(Rounding::same(pal.rounding.min(8.0)))
        .min_size(vec2(0.0, 29.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn btn_primary_tint(ui: &mut Ui, pal: &Pal, label: &str, tint: Color32, draw_play: bool) -> bool {
    let fg = contrast(tint);
    let font = pal.fid(12.5);
    let gal = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let w = (gal.size().x + if draw_play { 42.0 } else { 28.0 }).max(74.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let r = Rounding::same(pal.rounding.min(8.0));
    let fill = if resp.hovered() { mix(tint, Color32::WHITE, 0.14) } else { tint };
    let p = ui.painter();
    if resp.hovered() && pal.glow_strength > 0.1 {
        p.rect_stroke(rect.expand(1.5), r, Stroke::new(1.6_f32, pal.glow(tint, 0.36)));
    }
    p.rect_filled(rect, r, fill);
    if draw_play {
        ico_play(p, pos2(rect.left() + 16.0, rect.center().y), 11.5, fg);
        p.galley(pos2(rect.left() + 28.0, rect.center().y - gal.size().y * 0.5), gal, fg);
    } else {
        p.galley(pos2(rect.center().x - gal.size().x * 0.5, rect.center().y - gal.size().y * 0.5), gal, fg);
    }
    resp.clicked()
}

fn btn_secondary(ui: &mut Ui, pal: &Pal, label: &str) -> bool {
    ui_btn(ui, pal, label, pal.well, pal.text, pal.border, 29.0)
}

fn btn_danger(ui: &mut Ui, pal: &Pal, label: &str) -> bool {
    ui_btn(
        ui,
        pal,
        label,
        mix(pal.well, pal.danger, 0.14),
        pal.danger,
        with_alpha(pal.danger, 0.52),
        29.0,
    )
}

fn filter_tab(ui: &mut Ui, pal: &Pal, label: &str, active: bool) -> bool {
    let (fill, fg, border) = if active {
        (with_alpha(pal.accent, if pal.is_light { 0.14 } else { 0.20 }), pal.text, with_alpha(pal.accent, 0.62))
    } else {
        (Color32::TRANSPARENT, pal.muted, Color32::TRANSPARENT)
    };
    let btn = egui::Button::new(RichText::new(label).font(pal.fid(11.8)).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(99.0))
        .min_size(vec2(0.0, 25.0));
    ui.add(btn).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn icon_btn(
    ui: &mut Ui,
    pal: &Pal,
    size: f32,
    active: bool,
    tip: &str,
    draw: impl FnOnce(&egui::Painter, Pos2, f32, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    let fill = if active {
        with_alpha(pal.accent, if pal.is_light { 0.16 } else { 0.22 })
    } else if resp.hovered() {
        pal.card_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active { pal.accent } else if resp.hovered() { pal.text } else { pal.muted };
    let p = ui.painter();
    let r = Rounding::same(6.0);
    p.rect_filled(rect, r, fill);
    if active {
        p.rect_stroke(rect, r, Stroke::new(1.0_f32, with_alpha(pal.accent, 0.55)));
    }
    draw(p, rect.center(), size * 0.58, fg);
    resp.clicked()
}

fn search_field(ui: &mut Ui, pal: &Pal, id: &str, buf: &mut String, hint: &str, width: f32) {
    crate::perf::mark("search: frame");
    let w = width.clamp(120.0, 420.0);
    egui::Frame::none()
        .fill(pal.well)
        .rounding(Rounding::same(pal.rounding.min(8.0)))
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(Margin::symmetric(8.0, 4.0))
        .show(ui, |ui| {
            ui.set_width(w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ico_search(ui.painter(), ir.center(), 14.0, pal.muted);
                crate::perf::mark("search: text edit");
                let edit_w = (w - 44.0).max(60.0);
                ui.add(
                    egui::TextEdit::singleline(buf)
                        .id(Id::new(id))
                        .frame(false)
                        .desired_width(edit_w)
                        .hint_text(RichText::new(hint).font(pal.fid(12.0)).color(with_alpha(pal.muted, 0.8))),
                );
                crate::perf::mark("search: after edit");
                if !buf.is_empty() {
                    let (cr, cresp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                    if cresp.hovered() {
                        ui.painter().circle_filled(cr.center(), 8.0, with_alpha(pal.text, 0.10));
                    }
                    ico_close(ui.painter(), cr.center(), 11.0, if cresp.hovered() { pal.text } else { pal.muted });
                    if cresp.clicked() {
                        buf.clear();
                    }
                }
            });
        });
}

fn metric_bar(ui: &mut Ui, pal: &Pal, frac: f32, color: Color32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(16.0), height), Sense::hover());
    let p = ui.painter();
    let r = Rounding::same(height * 0.5);
    p.rect_filled(rect, r, with_alpha(pal.text, if pal.is_light { 0.08 } else { 0.07 }));
    let f = frac.clamp(0.0, 1.0);
    if f > 0.008 {
        let fill_rect = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(height * 0.8), rect.height()));
        p.rect_filled(fill_rect, r, color);
    }
}

fn panel_frame(pal: &Pal, padding: f32) -> egui::Frame {
    egui::Frame::none()
        .fill(pal.panel)
        .rounding(Rounding::same(11.0))
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(Margin::same(padding))
}

fn drop_overlay(ctx: &egui::Context, pal: &Pal, target_label: &str) {
    let count = ctx.input(|i| i.raw.hovered_files.len());
    if count == 0 {
        return;
    }
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("lib_drop_overlay")));
    p.rect_filled(screen, Rounding::ZERO, with_alpha(Color32::BLACK, 0.52));
    let box_rect = Rect::from_center_size(screen.center(), vec2(380.0, 130.0));
    let r = Rounding::same(14.0);
    p.rect_filled(box_rect, r, pal.panel);
    p.rect_stroke(box_rect, r, Stroke::new(2.0_f32, pal.accent));
    ico_folder(&p, pos2(box_rect.center().x, box_rect.top() + 42.0), 30.0, pal.accent);
    p.text(
        pos2(box_rect.center().x, box_rect.top() + 80.0),
        Align2::CENTER_CENTER,
        format!("Drop {count} file(s) to add to {target_label}"),
        pal.fid(15.0),
        pal.text,
    );
    p.text(
        pos2(box_rect.center().x, box_rect.top() + 104.0),
        Align2::CENTER_CENTER,
        "Executable (.exe) files are tracked automatically",
        pal.fid(11.5),
        pal.muted,
    );
}

// ------------------------------------------------------------ Public Types & State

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

#[derive(PartialEq, Clone, Copy, Default)]
enum InspectorTab {
    #[default]
    Overview,
    Launch,
    Artwork,
    Notes,
}

fn sort_label(s: SortBy) -> &'static str {
    match s {
        SortBy::LastPlayed => "Last played",
        SortBy::MostPlayed => "Most played",
        SortBy::Name => "Name (A-Z)",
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

pub const TAGS: &[(&str, &str)] = &[
    ("", "Neutral"),
    ("focus", "Focus"),
    ("distraction", "Distraction"),
];

pub fn tag_label(t: &str) -> &'static str {
    TAGS.iter().find(|(v, _)| *v == t).map(|(_, l)| *l).unwrap_or("Neutral")
}

type MenuState = Option<(i64, Pos2, f64)>;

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
    pub expanded_app: Option<i64>,
    pub selected_many: HashSet<i64>,
    pub select_mode: bool,
    pub show_shelves: bool,
    pub show_merge_manager: bool,
    pub merge_source: Option<i64>,
    pub merge_target: Option<i64>,
    pub rename_buf: String,
    pub launch_path_buf: String,
    pub launch_args_buf: String,
    pub target_hours_buf: String,
    pub cover_term: String,
    pub note_buf: String,
    pub name_input: String,
    pub app_sort_name: bool,
    pub show_system: bool,
    pub confirm_delete: Option<i64>,
    pub menu: MenuState,
    pub fx: Fx,
    pub gallery: Option<GalleryState>,
    inspector_tab: InspectorTab,
    busy: HashSet<String>,
    failed_icons: HashSet<i64>,
    auto_cover_tried: HashSet<i64>,
    done: Arc<Mutex<Vec<Done>>>,
    scan_slot: Arc<Mutex<Option<Vec<media::DiscoveredGame>>>>,
    scan_running: bool,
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
            expanded_app: None,
            selected_many: HashSet::new(),
            select_mode: false,
            show_shelves: true,
            show_merge_manager: false,
            merge_source: None,
            merge_target: None,
            rename_buf: String::new(),
            launch_path_buf: String::new(),
            launch_args_buf: String::new(),
            target_hours_buf: String::new(),
            cover_term: String::new(),
            note_buf: String::new(),
            name_input: String::new(),
            app_sort_name: false,
            show_system: false,
            confirm_delete: None,
            menu: None,
            fx: Fx::default(),
            gallery: None,
            inspector_tab: InspectorTab::Overview,
            busy: HashSet::new(),
            failed_icons: HashSet::new(),
            auto_cover_tried: HashSet::new(),
            done: Arc::new(Mutex::new(Vec::new())),
            scan_slot: Arc::new(Mutex::new(None)),
            scan_running: false,
            gallery_done: Arc::new(Mutex::new(None)),
        }
    }
}

enum Action {
    Select(i64),
    CloseHero,
    ToggleExpandApp(i64),
    ToggleMulti(i64),
    BulkFavorite(bool),
    BulkStatus(String),
    BulkCategory(String),
    BulkRefetchCovers,
    ClearMulti,
    ScanStores,
    AddByName(&'static str),
    OpenMerge(i64),
    OpenMergeManager,
    MergeApps(i64, i64),
    DemergeApp(i64),
    BrowseLaunchTarget(i64),
    AutoFindLauncher(i64),
    SaveLaunchTarget(i64, String, String),
    ClearLaunchTarget(i64),
    SaveTargetHours(i64, String),
    SetTag(i64, String),
    OpenFolder(String),
    SetCategory(i64, String),
    AskDelete(i64),
    Delete(i64),
    Ignore(i64),
    Rename(i64, String),
    SaveName(i64, String),
    Favorite(i64, bool),
    LaunchTarget(String, String),
    PickCover(i64),
    RemoveCover(i64),
    FindCover(i64, String),
    OpenGallery(i64, String),
    ApplyGalleryUrl(i64, String),
    SaveNote(i64, String),
    SetStatus(i64, String),
    RefreshNames(Vec<(i64, String, String)>),
}

// ------------------------------------------------------------ Formatting & Launching

fn now_ts() -> i64 {
    Local::now().timestamp()
}

pub(crate) fn hms(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

fn ago(ts: i64) -> String {
    if ts <= 0 {
        return "Never".to_string();
    }
    let d = (now_ts() - ts).max(0);
    match d {
        0..=59 => "Just now".to_string(),
        60..=3599 => format!("{}m ago", d / 60),
        3600..=86_399 => format!("{}h ago", d / 3600),
        86_400..=2_591_999 => format!("{}d ago", d / 86_400),
        _ => Local
            .timestamp_opt(ts, 0)
            .single()
            .map(|t| t.format("%d %b %Y").to_string())
            .unwrap_or_else(|| "Older".to_string()),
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
        format!("{}...", s.chars().take(max.saturating_sub(3)).collect::<String>())
    }
}

pub(crate) fn initials(name: &str) -> String {
    let out: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| w.chars().next())
        .take(3)
        .collect::<String>()
        .to_uppercase();
    if out.is_empty() { "?".to_string() } else { out }
}

pub(crate) fn palette(name: &str) -> (Color32, Color32) {
    const PAIR: &[(Color32, Color32)] = &[
        (Color32::from_rgb(76, 88, 148), Color32::from_rgb(24, 27, 42)),
        (Color32::from_rgb(42, 118, 98), Color32::from_rgb(16, 36, 32)),
        (Color32::from_rgb(138, 96, 48), Color32::from_rgb(40, 28, 18)),
        (Color32::from_rgb(132, 58, 94), Color32::from_rgb(40, 20, 32)),
        (Color32::from_rgb(44, 102, 142), Color32::from_rgb(16, 32, 46)),
        (Color32::from_rgb(98, 70, 144), Color32::from_rgb(28, 22, 44)),
        (Color32::from_rgb(138, 58, 58), Color32::from_rgb(42, 20, 22)),
        (Color32::from_rgb(40, 114, 118), Color32::from_rgb(16, 36, 38)),
    ];
    let h = name.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    PAIR[h % PAIR.len()]
}

fn art_rounded(ui: &mut Ui, rect: Rect, cover: Option<PathBuf>, name: &str, rounding: Rounding) {
    if let Some(p) = cover {
        egui::Image::from_uri(media::uri(&p))
            .rounding(rounding)
            .fit_to_exact_size(rect.size())
            .paint_at(ui, rect);
        return;
    }
    let (top, bottom) = palette(name);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, rounding, bottom);
    // Subtle ambient orb centered safely inside the rounded frame
    let orb_r = rect.width().min(rect.height()) * 0.48;
    paint_soft_orb(&p, rect.center() - vec2(0.0, rect.height() * 0.08), orb_r * 1.15, lighten(top, 0.14), 190.0);
    // Minimal hairline inner frame
    p.rect_stroke(rect.shrink(4.0), Rounding::same((rounding.nw - 2.0).max(2.0)), Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.08)));

    let sz = (rect.width() * 0.28).clamp(13.0, 42.0);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        FontId::proportional(sz),
        Color32::from_white_alpha(215),
    );
}

fn pulse(ui: &Ui, animate: bool, reduce_motion: bool) -> f32 {
    if !animate || reduce_motion {
        return 1.0;
    }
    let t = ui.input(|i| i.time) as f32;
    0.5 + 0.5 * (t * 3.5).sin()
}

pub(crate) fn launch(target: &str) -> Result<(), String> {
    launch_with_args(target, "")
}

/// Smart Windows launcher: direct `.exe` (with shell fallback), `.lnk` / `.url`, `.bat`/`.cmd`, and URIs.
pub(crate) fn launch_with_args(target: &str, args: &str) -> Result<(), String> {
    let target = target.trim().trim_matches('"');
    if target.is_empty() {
        return Err("No launch path configured".to_string());
    }
    let args = args.trim();
    crate::perf::note(&format!("launch: target={target} args={args}"));
    let lower = target.to_lowercase();
    let is_uri = target.contains("://");
    let is_shell_doc = lower.ends_with(".lnk")
        || lower.ends_with(".url")
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd");

    if is_uri || is_shell_doc {
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/C", "start", "", target]);
        if !args.is_empty() {
            cmd.args(args.split_whitespace());
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        return cmd.spawn().map(|_| ()).map_err(|e| e.to_string());
    }

    let p = Path::new(target);
    let mut cmd = std::process::Command::new(p);
    if let Some(dir) = p.parent() {
        if dir.exists() {
            cmd.current_dir(dir);
        }
    }
    if !args.is_empty() {
        cmd.args(args.split_whitespace());
    }
    match cmd.spawn() {
        Ok(_) => Ok(()),
        Err(_) => {
            let mut shell = std::process::Command::new("cmd.exe");
            shell.args(["/C", "start", "", target]);
            if !args.is_empty() {
                shell.args(args.split_whitespace());
            }
            shell.creation_flags(CREATE_NO_WINDOW);
            shell.spawn().map(|_| ()).map_err(|e| e.to_string())
        }
    }
}

fn detect_launcher_for_game(tracked_exe: &str, game_name: &str) -> Option<String> {
    let exe_path = Path::new(tracked_exe);
    let exe_lower = tracked_exe.to_lowercase();

    let mut cur = exe_path.parent();
    for _ in 0..4 {
        let Some(dir) = cur else { break };
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut found_launchers: Vec<PathBuf> = Vec::new();
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
                if fname.ends_with(".exe")
                    && p.to_string_lossy().to_lowercase() != exe_lower
                    && (fname == "launcher.exe" || fname.contains("launcher") || fname.contains("bootstrap"))
                    && !fname.contains("unins")
                    && !fname.contains("crash")
                {
                    found_launchers.push(p);
                }
            }
            found_launchers.sort_by_key(|p| {
                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if n == "launcher.exe" { 0 } else { 1 }
            });
            if let Some(first) = found_launchers.into_iter().next() {
                return Some(first.to_string_lossy().to_string());
            }
        }
        cur = dir.parent();
    }

    let clean = media::clean_search_term(game_name).to_lowercase();
    let tokens: Vec<&str> = clean.split_whitespace().filter(|w| w.len() >= 3).collect();
    if !tokens.is_empty() {
        let mut shortcut_dirs = Vec::new();
        if let Ok(up) = std::env::var("USERPROFILE") {
            shortcut_dirs.push(PathBuf::from(&up).join("Desktop"));
            shortcut_dirs.push(PathBuf::from(&up).join(r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs"));
        }
        if let Ok(pd) = std::env::var("PUBLIC") {
            shortcut_dirs.push(PathBuf::from(&pd).join("Desktop"));
        }
        if let Ok(ad) = std::env::var("ProgramData") {
            shortcut_dirs.push(PathBuf::from(&ad).join(r"Microsoft\Windows\Start Menu\Programs"));
        }
        for sdir in shortcut_dirs {
            let Ok(entries) = std::fs::read_dir(&sdir) else { continue };
            for entry in entries.flatten() {
                let p = entry.path();
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                if ext == "lnk" || ext == "url" {
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                    if tokens.iter().all(|tok| stem.contains(tok)) {
                        return Some(p.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    None
}

#[allow(dead_code)]
pub(crate) fn pill(ui: &mut Ui, th: &Theme, text: &str, color: Color32) {
    let pal = Pal::from_theme(th);
    pill_pal(ui, &pal, text, color);
}

fn pill_pal(ui: &mut Ui, pal: &Pal, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(with_alpha(color, if pal.is_light { 0.12 } else { 0.16 }))
        .rounding(Rounding::same(99.0))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 0.38)))
        .inner_margin(Margin::symmetric(8.0, 2.5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(pal.fid(11.0)).strong().color(color));
        });
}

fn row_menu(ui: &mut Ui, r: &AppRow, merged_count: usize, actions: &mut Vec<Action>) {
    ui.menu_button("More", |ui| {
        if ui.button("Rename...").clicked() {
            actions.push(Action::Rename(r.id, r.name.clone()));
            ui.close_menu();
        }
        if ui.button("Change launch path...").clicked() {
            actions.push(Action::BrowseLaunchTarget(r.id));
            ui.close_menu();
        }
        if ui.button("Merge into another...").clicked() {
            actions.push(Action::OpenMerge(r.id));
            ui.close_menu();
        }
        if merged_count > 0 && ui.button(format!("De-merge entries ({merged_count})...")).clicked() {
            actions.push(Action::OpenMergeManager);
            ui.close_menu();
        }
        if ui.button("Browse artwork...").clicked() {
            actions.push(Action::OpenGallery(r.id, r.name.clone()));
            ui.close_menu();
        }
        if ui.button("Set cover from file...").clicked() {
            actions.push(Action::PickCover(r.id));
            ui.close_menu();
        }
        let other = if r.category == "game" { "app" } else { "game" };
        let label = if other == "game" { "Move to Games" } else { "Move to Apps" };
        if ui.button(label).clicked() {
            actions.push(Action::SetCategory(r.id, other.to_string()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Stop tracking").clicked() {
            actions.push(Action::Ignore(r.id));
            ui.close_menu();
        }
        if ui.button("Delete history").clicked() {
            actions.push(Action::AskDelete(r.id));
            ui.close_menu();
        }
    });
}

// ------------------------------------------------------------ Hero Spotlight & Recent Strip

#[allow(clippy::too_many_arguments)]
fn hero_spotlight(
    ui: &mut Ui,
    pal: &Pal,
    fx: &Fx,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    total_game_secs: i64,
    actions: &mut Vec<Action>,
) {
    let tint = if live_start.is_some() {
        pal.good
    } else if fx.chameleon {
        cover.as_deref().and_then(media::dominant_color).unwrap_or(pal.accent)
    } else {
        pal.accent
    };
    let a = pulse(ui, fx.animate, pal.reduce_motion);
    let r_outer = Rounding::same(12.0);
    let is_live = live_start.is_some();
    let eyebrow = if is_live {
        "LIVE SESSION"
    } else if r.last_ts > 0 && now_ts() - r.last_ts <= 14 * 86_400 {
        "JUMP BACK IN"
    } else if r.favorite {
        "PINNED FAVORITE"
    } else {
        "SPOTLIGHT"
    };

    let bg_fill = mix(pal.panel, tint, if pal.is_light { 0.08 } else { 0.16 });
    let frame = egui::Frame::none()
        .fill(bg_fill)
        .rounding(r_outer)
        .stroke(Stroke::new(1.0_f32, with_alpha(tint, if is_live { 0.56 } else { 0.34 })))
        .inner_margin(Margin::symmetric(14.0, 12.0))
        .show(ui, |ui| {
            let full_rect = ui.max_rect().expand2(vec2(14.0, 12.0));
            let bp = ui.painter_at(full_rect);
            let g_rect = full_rect.shrink(1.5);
            let mut left_wash = egui::Mesh::default();
            let c_l = with_alpha(tint, if pal.is_light { 0.10 } else { 0.16 });
            let mid_x = g_rect.left() + g_rect.width() * 0.55;
            left_wash.colored_vertex(g_rect.left_top(), c_l);
            left_wash.colored_vertex(pos2(mid_x, g_rect.top()), Color32::TRANSPARENT);
            left_wash.colored_vertex(pos2(mid_x, g_rect.bottom()), Color32::TRANSPARENT);
            left_wash.colored_vertex(g_rect.left_bottom(), c_l);
            left_wash.add_triangle(0, 1, 2);
            left_wash.add_triangle(0, 2, 3);
            bp.add(egui::Shape::mesh(left_wash));

            let mut right_wash = egui::Mesh::default();
            let c_r = with_alpha(pal.accent_alt, if pal.is_light { 0.05 } else { 0.09 });
            let rx = g_rect.right() - g_rect.width() * 0.42;
            right_wash.colored_vertex(pos2(rx, g_rect.top()), Color32::TRANSPARENT);
            right_wash.colored_vertex(g_rect.right_top(), c_r);
            right_wash.colored_vertex(g_rect.right_bottom(), Color32::TRANSPARENT);
            right_wash.colored_vertex(pos2(rx, g_rect.bottom()), Color32::TRANSPARENT);
            right_wash.add_triangle(0, 1, 2);
            right_wash.add_triangle(0, 2, 3);
            bp.add(egui::Shape::mesh(right_wash));

            ui.horizontal(|ui| {
                let (thumb, _) = ui.allocate_exact_size(vec2(60.0, 84.0), Sense::click());
                art_rounded(ui, thumb, cover, &r.name, Rounding::same(7.0));
                ui.painter().rect_stroke(thumb, Rounding::same(7.0), Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.20)));

                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        let dot_col = if is_live {
                            with_alpha(pal.good, 0.65 + 0.35 * a)
                        } else {
                            tint
                        };
                        ui.painter().circle_filled(dot.center(), 3.6, dot_col);
                        ui.label(RichText::new(eyebrow).font(pal.fid(10.0)).strong().color(if is_live { pal.good } else { tint }));
                        if r.favorite {
                            let (sr, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            ico_star(ui.painter(), sr.center(), 11.0, Color32::from_rgb(250, 204, 21), true);
                        }
                        if !r.status.is_empty() {
                            pill_pal(ui, pal, status_label(&r.status), pal.status_color(&r.status));
                        }
                    });
                    ui.add_space(2.0);
                    let title_w = (ui.available_width() - 190.0).max(120.0);
                    ui.allocate_ui_with_layout(
                        vec2(title_w, pal.geom(26.0)),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(egui::Label::new(RichText::new(&r.name).font(pal.fid(20.0)).strong().color(pal.text)).truncate());
                        },
                    );
                    ui.add_space(3.0);
                    let meta_col = mix(pal.muted, pal.text, 0.22);
                    let sep_col = with_alpha(pal.muted, 0.55);
                    ui.allocate_ui(vec2(title_w, 0.0), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                            ui.label(RichText::new(fmt_dur(r.seconds)).font(pal.fid(12.0)).strong().color(pal.text));
                            ui.label(RichText::new("\u{00b7}").font(pal.fid(12.0)).color(sep_col));
                            ui.label(RichText::new(plural(r.sessions, "session")).font(pal.fid(11.5)).color(meta_col));
                            if !is_live && r.last_ts > 0 {
                                ui.label(RichText::new("\u{00b7}").font(pal.fid(12.0)).color(sep_col));
                                ui.label(RichText::new(ago(r.last_ts)).font(pal.fid(11.5)).color(meta_col));
                            }
                            if total_game_secs > 0 && r.seconds > 0 {
                                let share = (r.seconds as f32 / total_game_secs as f32 * 100.0).round() as i32;
                                if share > 0 {
                                    ui.label(RichText::new("\u{00b7}").font(pal.fid(12.0)).color(sep_col));
                                    ui.label(RichText::new(format!("{share}% of library")).font(pal.fid(11.5)).color(meta_col));
                                }
                            }
                        });
                    });
                    if r.target_secs > 0 {
                        ui.add_space(6.0);
                        let pct = (r.seconds as f32 / r.target_secs as f32).clamp(0.0, 1.0);
                        metric_bar(ui, pal, pct, tint, (ui.available_width() - 190.0).clamp(90.0, 220.0), 5.0);
                    }
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if btn_secondary(ui, pal, "Inspect") {
                        actions.push(Action::Select(r.id));
                    }
                    if let Some(start) = live_start {
                        egui::Frame::none()
                            .fill(with_alpha(pal.good, if pal.is_light { 0.14 } else { 0.20 }))
                            .rounding(Rounding::same(pal.rounding.min(8.0)))
                            .stroke(Stroke::new(1.0_f32, with_alpha(pal.good, 0.55)))
                            .inner_margin(Margin::symmetric(12.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(hms(now_ts() - start)).font(pal.mono(15.0)).strong().color(pal.good));
                            });
                    } else if r.has_launch_target() && btn_primary_tint(ui, pal, "Play", tint, true) {
                        actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
                    }
                });
            });
        });
    if is_live && pal.glow_strength > 0.1 {
        ui.painter().rect_stroke(frame.response.rect.expand(1.5), r_outer, Stroke::new(1.6_f32, pal.glow(pal.good, 0.28)));
    }
    ui.add_space(12.0);
}

fn recent_strip(
    ui: &mut Ui,
    pal: &Pal,
    all_games: &[AppRow],
    covers: &HashMap<i64, PathBuf>,
    selected_id: Option<i64>,
    skip_id: Option<i64>,
    actions: &mut Vec<Action>,
) {
    let now = now_ts();
    let mut recent: Vec<&AppRow> = all_games
        .iter()
        .filter(|g| Some(g.id) != skip_id)
        .filter(|g| g.last_ts > 0 && now - g.last_ts <= 14 * 86_400)
        .collect();
    recent.sort_by(|a, b| b.last_ts.cmp(&a.last_ts));
    recent.truncate(8);

    let using_recent = !recent.is_empty();
    if recent.is_empty() {
        let mut favs: Vec<&AppRow> = all_games
            .iter()
            .filter(|g| Some(g.id) != skip_id)
            .filter(|g| g.favorite && g.status != "completed" && g.status != "dropped")
            .collect();
        favs.sort_by(|a, b| b.seconds.cmp(&a.seconds));
        favs.truncate(8);
        recent = favs;
    }
    if recent.is_empty() {
        return;
    }

    ui.label(
        RichText::new(if using_recent { "RECENTLY PLAYED" } else { "PINNED FAVORITES" })
            .font(pal.fid(10.0))
            .strong()
            .color(with_alpha(pal.muted, 0.88)),
    );
    ui.add_space(6.0);
    egui::ScrollArea::horizontal()
        .id_salt("recent_games_strip")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for r in recent {
                    let title_gal = ui.painter().layout_no_wrap(r.name.clone(), pal.fid(12.2), pal.text);
                    let chip_w = (title_gal.size().x + 58.0).clamp(204.0, 300.0);
                    let (tile, resp) = ui.allocate_exact_size(vec2(chip_w, 52.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let is_sel = selected_id == Some(r.id);
                    let bg = if resp.hovered() { pal.card_hover } else { pal.card };
                    let stroke = if is_sel {
                        pal.accent
                    } else if resp.hovered() {
                        pal.border_strong
                    } else {
                        pal.border
                    };
                    let rr = Rounding::same(8.0);
                    ui.painter().rect_filled(tile, rr, bg);
                    ui.painter().rect_stroke(tile, rr, Stroke::new(1.0_f32, stroke));

                    let thumb = Rect::from_min_size(tile.min + vec2(6.0, 6.0), vec2(28.0, 40.0));
                    art_rounded(ui, thumb, covers.get(&r.id).cloned(), &r.name, Rounding::same(4.0));

                    let text_clip = Rect::from_min_max(tile.min + vec2(42.0, 4.0), tile.right_bottom() - vec2(8.0, 4.0));
                    let p = ui.painter_at(text_clip);
                    p.text(
                        pos2(text_clip.left(), tile.top() + 18.0),
                        Align2::LEFT_CENTER,
                        truncate(&r.name, 34),
                        pal.fid(12.2),
                        pal.text,
                    );
                    p.text(
                        pos2(text_clip.left(), tile.top() + 35.0),
                        Align2::LEFT_CENTER,
                        format!("{}  \u{00b7}  {}", fmt_dur(r.seconds), ago(r.last_ts)),
                        pal.fid(10.8),
                        pal.muted,
                    );
                    if resp.clicked() {
                        actions.push(Action::Select(r.id));
                    }
                }
            });
        });
    ui.add_space(12.0);
}

fn bulk_bar(ui: &mut Ui, pal: &Pal, count: usize, actions: &mut Vec<Action>) {
    egui::Frame::none()
        .fill(mix(pal.panel, pal.accent, if pal.is_light { 0.08 } else { 0.16 }))
        .rounding(Rounding::same(9.0))
        .stroke(Stroke::new(1.0_f32, with_alpha(pal.accent, 0.55)))
        .inner_margin(Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                pill_pal(ui, pal, &format!("{count} selected"), pal.accent);
                if btn_secondary(ui, pal, "Favorite") {
                    actions.push(Action::BulkFavorite(true));
                }
                ui.menu_button("Set status", |ui| {
                    for (val, label) in STATUSES {
                        if ui.button(*label).clicked() {
                            actions.push(Action::BulkStatus(val.to_string()));
                            ui.close_menu();
                        }
                    }
                });
                if btn_secondary(ui, pal, "Refresh covers") {
                    actions.push(Action::BulkRefetchCovers);
                }
                if btn_secondary(ui, pal, "Move to Apps") {
                    actions.push(Action::BulkCategory("app".to_string()));
                }
                if btn_secondary(ui, pal, "Done") {
                    actions.push(Action::ClearMulti);
                }
            });
        });
    ui.add_space(12.0);
}

// ------------------------------------------------------------ Poster Card (Honors CardSurface + PosterInfo)

#[allow(clippy::too_many_arguments)]
fn game_card(
    ui: &mut Ui,
    pal: &Pal,
    fx: &Fx,
    card_w: f32,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    selected: bool,
    multi_selected: bool,
    select_mode: bool,
    merged_count: usize,
    actions: &mut Vec<Action>,
    menu: &mut MenuState,
) {
    let art_h = fx.poster_aspect.height_for(card_w);
    let footer_h = match fx.poster_info {
        PosterInfo::Full => pal.geom(54.0),
        PosterInfo::Compact => pal.geom(34.0),
        PosterInfo::PureArt => 0.0,
    };
    let total_h = art_h + footer_h;
    let round_r = fx.card_round.clamp(2.0, 22.0);
    let round = Rounding::same(round_r);
    let art_round = if footer_h > 0.0 {
        Rounding { nw: round_r, ne: round_r, sw: 0.0, se: 0.0 }
    } else {
        round
    };

    let (rect, _) = ui.allocate_exact_size(vec2(card_w, total_h), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);
    let poster = Rect::from_min_size(rect.min, vec2(card_w, art_h));
    let footer = Rect::from_min_max(pos2(rect.left(), poster.bottom()), rect.right_bottom());

    let card_accent = if fx.chameleon {
        cover.as_deref().and_then(media::dominant_color).unwrap_or(pal.accent)
    } else {
        pal.accent
    };

    // Card surface fill honoring fx.card_surface
    let card_fill = match fx.card_surface {
        CardSurface::Solid => {
            if hovered { pal.card_hover } else { pal.card }
        }
        CardSurface::Glass => {
            with_alpha(if hovered { pal.card_hover } else { pal.card }, if pal.is_light { 0.80 } else { 0.68 })
        }
        CardSurface::Minimal => {
            if hovered || selected || multi_selected {
                with_alpha(pal.card, 0.35)
            } else {
                Color32::TRANSPARENT
            }
        }
    };
    if card_fill.a() > 0 {
        ui.painter().rect_filled(rect, round, card_fill);
    }

    // Cover artwork
    art_rounded(ui, poster, cover, &r.name, art_round);

    // Subtle completion progress strip along bottom edge of poster art
    if r.target_secs > 0 && !hovered {
        let pct = (r.seconds as f32 / r.target_secs as f32).clamp(0.0, 1.0);
        let strip_h = 3.0_f32;
        let bg_bar = Rect::from_min_max(pos2(poster.left(), poster.bottom() - strip_h), poster.right_bottom());
        ui.painter().rect_filled(bg_bar, Rounding::ZERO, Color32::from_black_alpha(150));
        let fg_bar = Rect::from_min_size(bg_bar.min, vec2(bg_bar.width() * pct, strip_h));
        ui.painter().rect_filled(fg_bar, Rounding::ZERO, card_accent);
    }

    // Sub-interactions registered BEFORE fallback card click guard
    let mut sub_clicked = false;
    let p = ui.painter().clone();
    let now = now_ts();
    let pulse_v = pulse(ui, fx.animate, pal.reduce_motion);

    // Top-left state badge: Select checkbox, LIVE pill, or Merged badge
    if multi_selected || select_mode {
        let chk = Rect::from_min_size(poster.left_top() + vec2(8.0, 8.0), vec2(22.0, 22.0));
        let cr = ui
            .interact(chk, ui.id().with(("mchk", r.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        p.rect_filled(chk, Rounding::same(6.0), if multi_selected { pal.accent } else { Color32::from_black_alpha(180) });
        p.rect_stroke(chk, Rounding::same(6.0), Stroke::new(1.25_f32, Color32::from_white_alpha(220)));
        if multi_selected {
            ico_check(&p, chk.center(), 15.0, pal.accent_fg);
        }
        if cr.clicked() {
            sub_clicked = true;
            actions.push(Action::ToggleMulti(r.id));
        }
    } else if live_start.is_some() {
        let badge = Rect::from_min_size(poster.left_top() + vec2(8.0, 8.0), vec2(52.0, 20.0));
        p.rect_filled(badge, Rounding::same(5.0), Color32::from_black_alpha(210));
        p.rect_stroke(badge, Rounding::same(5.0), Stroke::new(1.0_f32, with_alpha(pal.good, 0.7)));
        p.circle_filled(badge.left_center() + vec2(10.0, 0.0), 3.3, with_alpha(GOOD, 0.65 + 0.35 * pulse_v));
        p.text(badge.left_center() + vec2(18.0, 0.0), Align2::LEFT_CENTER, "LIVE", FontId::proportional(10.0), Color32::WHITE);
    } else if merged_count > 0 {
        let badge = Rect::from_min_size(poster.left_top() + vec2(8.0, 8.0), vec2(44.0, 20.0));
        let br = ui
            .interact(badge, ui.id().with(("mbdg", r.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Click to manage merged entries");
        p.rect_filled(badge, Rounding::same(5.0), Color32::from_black_alpha(215));
        p.rect_stroke(badge, Rounding::same(5.0), Stroke::new(1.0_f32, WARN));
        ico_link(&p, badge.left_center() + vec2(12.0, 0.0), 11.0, WARN);
        p.text(badge.left_center() + vec2(23.0, 0.0), Align2::LEFT_CENTER, format!("+{merged_count}"), FontId::proportional(10.5), WARN);
        if br.clicked() {
            sub_clicked = true;
            actions.push(Action::OpenMergeManager);
        }
    }

    // Favorite toggle (visible when favorited or hovered)
    if r.favorite || hovered {
        let star_rect = Rect::from_min_size(poster.right_top() + vec2(-32.0, 8.0), vec2(24.0, 24.0));
        let sr = ui
            .interact(star_rect, ui.id().with(("star", r.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        p.circle_filled(star_rect.center(), 12.0, Color32::from_black_alpha(if sr.hovered() { 220 } else { 175 }));
        ico_star(
            &p,
            star_rect.center(),
            13.0,
            if r.favorite { Color32::from_rgb(250, 204, 21) } else { Color32::from_white_alpha(230) },
            r.favorite,
        );
        if sr.clicked() {
            sub_clicked = true;
            actions.push(Action::Favorite(r.id, !r.favorite));
        }
    }

    // Hover action dock on bottom of poster
    if hovered || live_start.is_some() {
        let dock_h = if fx.poster_info == PosterInfo::PureArt && hovered { 68.0_f32 } else { 44.0_f32 };
        let scrim = Rect::from_min_max(pos2(poster.left(), poster.bottom() - dock_h), poster.right_bottom());
        let scrim_round = if footer_h > 0.0 {
            Rounding::ZERO
        } else {
            Rounding { nw: 0.0, ne: 0.0, sw: round_r, se: round_r }
        };
        p.rect_filled(scrim, scrim_round, Color32::from_black_alpha(178));

        if fx.poster_info == PosterInfo::PureArt && hovered {
            let tc = Rect::from_min_max(pos2(scrim.left() + 8.0, scrim.top() + 4.0), pos2(scrim.right() - 8.0, scrim.top() + 26.0));
            let tp = ui.painter_at(tc);
            let chars = ((card_w - 18.0) / (7.0 * pal.scale)).max(7.0) as usize;
            tp.text(tc.left_center(), Align2::LEFT_CENTER, truncate(&r.name, chars), pal.fid(12.2), Color32::WHITE);
        }

        if let Some(start) = live_start {
            let live_pill = Rect::from_min_size(poster.left_bottom() + vec2(8.0, -34.0), vec2(88.0, 26.0));
            p.rect_filled(live_pill, Rounding::same(6.0), Color32::from_rgba_unmultiplied(16, 46, 28, 238));
            p.rect_stroke(live_pill, Rounding::same(6.0), Stroke::new(1.0_f32, with_alpha(GOOD, 0.45)));
            p.text(live_pill.center(), Align2::CENTER_CENTER, hms(now - start), FontId::monospace(11.5), GOOD);
        } else if r.has_launch_target() && hovered {
            let play_rect = Rect::from_min_size(poster.left_bottom() + vec2(8.0, -34.0), vec2(74.0, 26.0));
            let pl = ui
                .interact(play_rect, ui.id().with(("play", r.id)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let pfill = if pl.hovered() { mix(card_accent, Color32::WHITE, 0.14) } else { card_accent };
            p.rect_filled(play_rect, Rounding::same(6.0), pfill);
            let pfg = contrast(card_accent);
            ico_play(&p, play_rect.left_center() + vec2(15.0, 0.0), 11.0, pfg);
            p.text(play_rect.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, "Play", FontId::proportional(12.0), pfg);
            if pl.clicked() {
                sub_clicked = true;
                actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
            }
        }

        if hovered {
            let menu_rect = Rect::from_min_size(poster.right_bottom() + vec2(-34.0, -34.0), vec2(26.0, 26.0));
            let mr = ui
                .interact(menu_rect, ui.id().with(("menu", r.id)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            p.rect_filled(
                menu_rect,
                Rounding::same(6.0),
                if mr.hovered() { Color32::from_white_alpha(52) } else { Color32::from_black_alpha(185) },
            );
            ico_more(&p, menu_rect.center(), 13.0, Color32::WHITE);
            if mr.clicked() {
                sub_clicked = true;
                let pos = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(menu_rect.left_bottom());
                *menu = Some((r.id, pos, ui.input(|i| i.time)));
            }
        }
    }

    // Click handler for card body (guarded so sub-buttons don't double-fire)
    let cr = ui
        .interact(rect, ui.id().with(("card_body", r.id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if cr.clicked() && !sub_clicked {
        let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if ctrl || select_mode {
            actions.push(Action::ToggleMulti(r.id));
        } else {
            actions.push(Action::Select(r.id));
        }
    }

    // Footer metadata (clipped to footer rect; scales cleanly with font_scale)
    if footer_h > 0.0 {
        let fp = ui.painter_at(footer);
        let div_alpha = match fx.card_surface {
            CardSurface::Minimal => 0.35,
            _ => 0.90,
        };
        fp.line_segment(
            [pos2(footer.left(), footer.top()), pos2(footer.right(), footer.top())],
            Stroke::new(1.0_f32, with_alpha(pal.border, div_alpha)),
        );

        let chars = ((card_w - 22.0) / (6.9 * pal.scale)).max(7.0) as usize;
        let has_dot = !r.status.is_empty() && fx.poster_info != PosterInfo::PureArt;
        let title_y = if fx.poster_info == PosterInfo::Compact {
            footer.center().y
        } else {
            footer.top() + pal.geom(17.5)
        };
        fp.text(
            pos2(footer.left() + 10.0, title_y),
            Align2::LEFT_CENTER,
            truncate(&r.name, if has_dot { chars.saturating_sub(2) } else { chars }),
            pal.fid(12.6),
            pal.text,
        );
        if has_dot {
            fp.circle_filled(pos2(footer.right() - 12.0, title_y), 3.4, pal.status_color(&r.status));
        }
        if fx.poster_info == PosterInfo::Full {
            let sub = if r.seconds > 0 {
                format!("{} | {}", fmt_dur(r.seconds), ago(r.last_ts))
            } else if !r.status.is_empty() {
                status_label(&r.status).to_string()
            } else {
                "Unplayed".to_string()
            };
            fp.text(
                pos2(footer.left() + 10.0, footer.top() + pal.geom(36.5)),
                Align2::LEFT_CENTER,
                truncate(&sub, chars + 4),
                pal.fid(10.8),
                pal.muted,
            );
        }
    }

    // Borders + elevation glow honoring CardSurface & glow_strength
    let active_accent = if multi_selected { pal.accent } else { card_accent };
    if (selected || multi_selected || (hovered && fx.card_surface != CardSurface::Minimal)) && pal.glow_strength > 0.1 {
        let ga = if selected || multi_selected { 0.34 } else { 0.14 };
        p.rect_stroke(rect.expand(1.5), round, Stroke::new(1.8_f32, pal.glow(active_accent, ga)));
    }
    let border_col = if multi_selected {
        pal.accent
    } else if selected {
        card_accent
    } else if hovered {
        with_alpha(card_accent, 0.55)
    } else if fx.card_surface == CardSurface::Glass {
        with_alpha(Color32::WHITE, if pal.is_light { 0.32 } else { 0.18 })
    } else if fx.card_surface == CardSurface::Minimal {
        with_alpha(pal.border, 0.38)
    } else {
        pal.border
    };
    p.rect_stroke(
        rect,
        round,
        Stroke::new(if selected || multi_selected { 1.85_f32 } else { 1.0_f32 }, border_col),
    );
}

// ------------------------------------------------------------ Collector Shelf View

fn collector_shelf(
    ui: &mut Ui,
    pal: &Pal,
    avail_w: f32,
    list: &[AppRow],
    live: Option<&LiveSession>,
    covers: &HashMap<i64, PathBuf>,
    selected_id: Option<i64>,
    actions: &mut Vec<Action>,
) {
    let gap = 14.0_f32;
    let target_w = if avail_w >= 960.0 { 164.0_f32 } else { 142.0_f32 };
    let per_row = ((avail_w + gap) / (target_w + gap)).floor().max(1.0) as usize;
    let case_w = ((avail_w - gap * (per_row as f32 - 1.0) - 1.0) / per_row as f32).clamp(118.0, 206.0);
    let case_h = case_w * 1.44;

    for shelf_row in list.chunks(per_row) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for r in shelf_row {
                let (rect, resp) = ui.allocate_exact_size(vec2(case_w, case_h + pal.geom(26.0)), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    actions.push(Action::Select(r.id));
                }

                let case_rect = Rect::from_min_size(rect.min, vec2(case_w, case_h));
                let spine_w = 9.0_f32;
                let spine_rect = Rect::from_min_size(case_rect.min, vec2(spine_w, case_h));
                let art_rect = Rect::from_min_max(pos2(case_rect.left() + spine_w, case_rect.top()), case_rect.max);
                let cover = covers.get(&r.id).cloned();
                let is_sel = selected_id == Some(r.id);

                // Subtle shelf shadow directly beneath case
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(case_rect.left() + 4.0, case_rect.bottom() - 2.0), pos2(case_rect.right() - 2.0, case_rect.bottom() + 4.0)),
                    Rounding::same(3.0),
                    with_alpha(Color32::BLACK, 0.25),
                );

                art_rounded(ui, art_rect, cover, &r.name, Rounding { nw: 0.0, ne: 6.0, sw: 0.0, se: 6.0 });

                let p = ui.painter();
                p.rect_filled(
                    spine_rect,
                    Rounding { nw: 6.0, ne: 0.0, sw: 6.0, se: 0.0 },
                    mix(pal.panel, pal.text, 0.10),
                );
                p.line_segment(
                    [pos2(art_rect.left(), case_rect.top()), pos2(art_rect.left(), case_rect.bottom())],
                    Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.18)),
                );
                if (is_sel || resp.hovered()) && pal.glow_strength > 0.1 {
                    p.rect_stroke(case_rect.expand(1.5), Rounding::same(6.0), Stroke::new(1.5_f32, pal.glow(pal.accent, if is_sel { 0.34 } else { 0.16 })));
                }
                p.rect_stroke(
                    case_rect,
                    Rounding::same(6.0),
                    Stroke::new(
                        if is_sel { 1.8_f32 } else { 1.0_f32 },
                        if is_sel { pal.accent } else if resp.hovered() { pal.border_strong } else { pal.border },
                    ),
                );

                let is_live = live.map(|l| l.key == r.key).unwrap_or(false);
                if is_live {
                    p.circle_filled(art_rect.right_top() + vec2(-10.0, 10.0), 4.2, pal.good);
                } else if r.favorite {
                    ico_star(p, art_rect.right_top() + vec2(-11.0, 11.0), 11.0, Color32::from_rgb(250, 204, 21), true);
                }

                let chars = ((case_w - 6.0) / (6.8 * pal.scale)).max(7.0) as usize;
                let lp = ui.painter_at(Rect::from_min_max(pos2(rect.left(), case_rect.bottom()), rect.right_bottom()));
                lp.text(
                    pos2(rect.left() + 2.0, case_rect.bottom() + pal.geom(14.0)),
                    Align2::LEFT_CENTER,
                    truncate(&r.name, chars),
                    pal.fid(11.8),
                    if is_live { pal.good } else { pal.text },
                );

                resp.on_hover_text(format!("{} | {}", r.name, fmt_dur(r.seconds)));
            }
        });
        ui.add_space(4.0);
        let (line, _) = ui.allocate_exact_size(vec2(avail_w, 3.0), Sense::hover());
        ui.painter().rect_filled(line, Rounding::same(1.5), pal.border_strong);
        ui.add_space(14.0);
    }
}

// ------------------------------------------------------------ Card Context Menu

fn card_menu(
    ctx: &egui::Context,
    pal: &Pal,
    menu: &mut MenuState,
    games: &[AppRow],
    merged_counts: &HashMap<i64, usize>,
    actions: &mut Vec<Action>,
) {
    let Some((id, raw_pos, opened)) = *menu else { return };
    let Some(r) = games.iter().find(|r| r.id == id) else {
        *menu = None;
        return;
    };
    let screen = ctx.screen_rect();
    let pos = pos2(
        raw_pos.x.min((screen.right() - 236.0).max(screen.left())),
        raw_pos.y.min((screen.bottom() - 310.0).max(screen.top())),
    );
    let mc = merged_counts.get(&r.id).copied().unwrap_or(0);
    let mut close = false;
    let area = egui::Area::new(Id::new("card_menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(pal.panel)
                .rounding(Rounding::same(9.0))
                .stroke(Stroke::new(1.0_f32, pal.border_strong))
                .inner_margin(Margin::same(6.0))
                .show(ui, |ui| {
                    ui.set_min_width(216.0);
                    ui.label(RichText::new(truncate(&r.name, 26)).font(pal.fid(12.2)).strong().color(pal.text));
                    ui.separator();
                    if r.has_launch_target() && ui.button("Play").clicked() {
                        actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
                        close = true;
                    }
                    if ui.button("Change launch path...").clicked() {
                        actions.push(Action::BrowseLaunchTarget(r.id));
                        close = true;
                    }
                    if ui.button("Merge into another...").clicked() {
                        actions.push(Action::OpenMerge(r.id));
                        close = true;
                    }
                    if mc > 0 && ui.button(format!("De-merge entries ({mc})...")).clicked() {
                        actions.push(Action::OpenMergeManager);
                        close = true;
                    }
                    ui.separator();
                    if ui.button("Browse artwork...").clicked() {
                        actions.push(Action::OpenGallery(r.id, r.name.clone()));
                        close = true;
                    }
                    if ui.button("Set cover from file...").clicked() {
                        actions.push(Action::PickCover(r.id));
                        close = true;
                    }
                    if ui.button("Remove cover").clicked() {
                        actions.push(Action::RemoveCover(r.id));
                        close = true;
                    }
                    ui.separator();
                    if ui.button("Rename...").clicked() {
                        actions.push(Action::Rename(r.id, r.name.clone()));
                        close = true;
                    }
                    if ui.button(if r.favorite { "Remove favorite" } else { "Favorite" }).clicked() {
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
                    if ui.add(egui::Button::new(RichText::new("Delete history").color(pal.danger))).clicked() {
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

// ------------------------------------------------------------ Adaptive Tabbed Game Inspector

#[allow(clippy::too_many_arguments)]
fn inspector_contents(
    ui: &mut Ui,
    pal: &Pal,
    fx: &Fx,
    r: &AppRow,
    merged_children: &[AppRow],
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    total_game_secs: i64,
    tab: &mut InspectorTab,
    rename_buf: &mut String,
    launch_path_buf: &mut String,
    launch_args_buf: &mut String,
    target_hours_buf: &mut String,
    cover_term: &mut String,
    note_buf: &mut String,
    actions: &mut Vec<Action>,
) {
    let display_longest = if r.seconds > 0 { r.longest.min(r.seconds) } else { r.longest };
    let avg_session = if r.sessions > 0 { r.seconds / r.sessions.max(1) } else { 0 };
    let tint = if live_start.is_some() {
        pal.good
    } else if fx.chameleon {
        cover.as_deref().and_then(media::dominant_color).unwrap_or(pal.accent)
    } else {
        pal.accent
    };

    // Chameleon ambient header band
    let band_r = Rounding::same(9.0);
    egui::Frame::none()
        .fill(mix(pal.well, tint, if pal.is_light { 0.12 } else { 0.22 }))
        .rounding(band_r)
        .stroke(Stroke::new(1.0_f32, with_alpha(tint, 0.30)))
        .inner_margin(Margin::same(10.0))
        .show(ui, |ui| {
            let full = ui.max_rect().expand(10.0);
            paint_soft_orb(&ui.painter_at(full), pos2(full.left() + 44.0, full.center().y), 96.0, tint, if pal.is_light { 24.0 } else { 42.0 });

            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(58.0, 82.0), Sense::hover());
                art_rounded(ui, rect, cover, &r.name, Rounding::same(6.0));
                ui.painter().rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 0.22)));
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if icon_btn(ui, pal, 24.0, false, "Close (Esc)", ico_close) {
                                actions.push(Action::CloseHero);
                            }
                        });
                    });
                    ui.add_space(-22.0);
                    let title_w = (ui.available_width() - 28.0).max(80.0);
                    ui.add_sized(
                        [title_w, pal.geom(22.0)],
                        egui::Label::new(RichText::new(&r.name).font(pal.fid(16.5)).strong().color(pal.text)).truncate(),
                    );
                    ui.add_space(3.0);
                    if let Some(start) = live_start {
                        pill_pal(ui, pal, &format!("LIVE  {}", hms(now_ts() - start)), pal.good);
                    } else if !r.status.is_empty() {
                        pill_pal(ui, pal, status_label(&r.status), pal.status_color(&r.status));
                    } else {
                        ui.label(RichText::new(format!("Last played {}", ago(r.last_ts))).font(pal.fid(11.2)).color(pal.muted));
                    }
                    if total_game_secs > 0 && r.seconds > 0 {
                        ui.add_space(3.0);
                        let share = (r.seconds as f32 / total_game_secs as f32 * 100.0).round() as i32;
                        ui.label(RichText::new(format!("{share}% of game library")).font(pal.fid(10.5)).color(with_alpha(pal.muted, 0.9)));
                    }
                });
            });
        });

    ui.add_space(10.0);

    // Primary launch/running action
    if let Some(start) = live_start {
        egui::Frame::none()
            .fill(with_alpha(pal.good, if pal.is_light { 0.12 } else { 0.16 }))
            .rounding(Rounding::same(pal.rounding.min(8.0)))
            .stroke(Stroke::new(1.0_f32, with_alpha(pal.good, 0.48)))
            .inner_margin(Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Running now").font(pal.fid(12.5)).strong().color(pal.good));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(hms(now_ts() - start)).font(pal.mono(14.0)).strong().color(pal.text));
                    });
                });
            });
    } else if r.has_launch_target() {
        let fg = contrast(tint);
        let play = egui::Button::new(RichText::new("Play now").font(pal.fid(13.0)).strong().color(fg))
            .fill(tint)
            .stroke(NO_STROKE)
            .rounding(Rounding::same(pal.rounding.min(8.0)))
            .min_size(vec2(ui.available_width(), 34.0));
        if ui.add(play).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
        }
    } else {
        let cfg = egui::Button::new(RichText::new("Set launch path").font(pal.fid(12.5)).strong().color(pal.accent_fg))
            .fill(pal.accent)
            .stroke(NO_STROKE)
            .rounding(Rounding::same(pal.rounding.min(8.0)))
            .min_size(vec2(ui.available_width(), 32.0));
        if ui.add(cfg).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            actions.push(Action::BrowseLaunchTarget(r.id));
        }
    }

    ui.add_space(10.0);

    // Compact Tab Strip
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (t, label) in [
            (InspectorTab::Overview, "Overview"),
            (InspectorTab::Launch, "Launch"),
            (InspectorTab::Artwork, "Artwork"),
            (InspectorTab::Notes, "Notes"),
        ] {
            if filter_tab(ui, pal, label, *tab == t) {
                *tab = t;
            }
        }
    });
    ui.add_space(4.0);
    let (sep, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(sep, Rounding::ZERO, pal.border);
    ui.add_space(10.0);

    match *tab {
        InspectorTab::Overview => {
            if !merged_children.is_empty() {
                egui::Frame::none()
                    .fill(with_alpha(pal.warn, if pal.is_light { 0.10 } else { 0.15 }))
                    .rounding(Rounding::same(8.0))
                    .stroke(Stroke::new(1.0_f32, with_alpha(pal.warn, 0.55)))
                    .inner_margin(Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Merged entries ({})", merged_children.len()))
                                .font(pal.fid(11.8))
                                .strong()
                                .color(pal.warn),
                        );
                        ui.add_space(6.0);
                        for child in merged_children {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(truncate(&child.name, 20)).font(pal.fid(12.2)).strong().color(pal.text));
                                    ui.label(
                                        RichText::new(format!("{} | {}", fmt_dur(child.seconds), plural(child.sessions, "session")))
                                            .font(pal.fid(10.8))
                                            .color(pal.muted),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if btn_primary(ui, pal, "De-merge") {
                                        actions.push(Action::DemergeApp(child.id));
                                    }
                                });
                            });
                        }
                    });
                ui.add_space(10.0);
            }

            let col_w = ((ui.available_width() - 8.0) * 0.5).max(80.0);
            let kpi = |ui: &mut Ui, label: &str, val: String| {
                egui::Frame::none()
                    .fill(pal.well)
                    .rounding(Rounding::same(7.0))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::symmetric(10.0, 7.0))
                    .show(ui, |ui| {
                        ui.set_min_width((col_w - 22.0).max(56.0));
                        ui.label(RichText::new(label).font(pal.fid(10.5)).color(pal.muted));
                        ui.label(RichText::new(val).font(pal.fid(13.8)).strong().color(pal.text));
                    });
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                kpi(ui, "Total playtime", fmt_dur(r.seconds));
                kpi(ui, "Sessions", r.sessions.to_string());
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                kpi(ui, "Longest session", fmt_dur(display_longest));
                kpi(ui, "Avg session", if avg_session > 0 { fmt_dur(avg_session) } else { "-".to_string() });
            });

            if r.target_secs > 0 {
                ui.add_space(12.0);
                let pct = (r.seconds as f32 / r.target_secs as f32).clamp(0.0, 1.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Completion goal").font(pal.fid(11.5)).color(pal.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} / {}h ({}%)",
                                fmt_dur(r.seconds),
                                r.target_secs / 3600,
                                (pct * 100.0).round() as i32
                            ))
                            .font(pal.fid(11.2))
                            .strong()
                            .color(pal.text),
                        );
                    });
                });
                ui.add_space(4.0);
                metric_bar(ui, pal, pct, tint, ui.available_width(), 6.0);
            }

            if !r.note.trim().is_empty() {
                ui.add_space(12.0);
                egui::Frame::none()
                    .fill(pal.well)
                    .rounding(Rounding::same(7.0))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("WHERE I LEFT OFF").font(pal.fid(9.8)).strong().color(pal.muted));
                        ui.add_space(2.0);
                        ui.label(RichText::new(&r.note).font(pal.fid(12.2)).color(pal.text));
                    });
            }

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                if btn_secondary(ui, pal, if r.favorite { "Unfavorite" } else { "Favorite" }) {
                    actions.push(Action::Favorite(r.id, !r.favorite));
                }
                if !r.path.is_empty() && btn_secondary(ui, pal, "Open folder") {
                    actions.push(Action::OpenFolder(r.path.clone()));
                }
                if btn_secondary(ui, pal, "Merge") {
                    actions.push(Action::OpenMerge(r.id));
                }
                if btn_secondary(ui, pal, "Move to Apps") {
                    actions.push(Action::SetCategory(r.id, "app".to_string()));
                }
            });
        }

        InspectorTab::Launch => {
            ui.label(RichText::new("LAUNCH TARGET").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(launch_path_buf)
                    .desired_width(ui.available_width())
                    .hint_text("Uses tracked exe"),
            );
            ui.add_space(8.0);
            ui.label(RichText::new("ARGUMENTS").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(launch_args_buf)
                    .desired_width(ui.available_width())
                    .hint_text("-dx11"),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                if btn_primary(ui, pal, "Save") {
                    actions.push(Action::SaveLaunchTarget(r.id, launch_path_buf.clone(), launch_args_buf.clone()));
                }
                if btn_secondary(ui, pal, "Browse...") {
                    actions.push(Action::BrowseLaunchTarget(r.id));
                }
                if !r.path.is_empty() && btn_secondary(ui, pal, "Auto-find") {
                    actions.push(Action::AutoFindLauncher(r.id));
                }
                if !r.launch_path.is_empty() && btn_secondary(ui, pal, "Reset") {
                    actions.push(Action::ClearLaunchTarget(r.id));
                }
            });
            ui.add_space(12.0);
            ui.label(RichText::new("TRACKED EXECUTABLE").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.label(
                RichText::new(if r.path.is_empty() { "Unknown" } else { r.path.as_str() })
                    .font(pal.mono(10.5))
                    .color(pal.muted),
            );
        }

        InspectorTab::Artwork => {
            ui.label(RichText::new("SEARCH TITLE").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(cover_term)
                    .desired_width(ui.available_width())
                    .hint_text("Game title"),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                if btn_primary(ui, pal, "Browse gallery") {
                    actions.push(Action::OpenGallery(r.id, cover_term.clone()));
                }
                if btn_secondary(ui, pal, "Auto-fetch") {
                    actions.push(Action::FindCover(r.id, cover_term.clone()));
                }
                if btn_secondary(ui, pal, "From file...") {
                    actions.push(Action::PickCover(r.id));
                }
                if btn_danger(ui, pal, "Remove") {
                    actions.push(Action::RemoveCover(r.id));
                }
            });
        }

        InspectorTab::Notes => {
            ui.label(RichText::new("DISPLAY NAME").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let iw = (ui.available_width() - 62.0).max(80.0);
                ui.add(egui::TextEdit::singleline(rename_buf).desired_width(iw).hint_text("Custom name"));
                if btn_secondary(ui, pal, "Save") {
                    actions.push(Action::SaveName(r.id, rename_buf.clone()));
                }
            });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("STATUS").font(pal.fid(10.0)).strong().color(pal.muted));
                    let mut st = r.status.clone();
                    egui::ComboBox::from_id_salt(("status", r.id))
                        .width(136.0)
                        .selected_text(status_label(&st))
                        .show_ui(ui, |ui| {
                            for (v, l) in STATUSES {
                                ui.selectable_value(&mut st, v.to_string(), *l);
                            }
                        });
                    if st != r.status {
                        actions.push(Action::SetStatus(r.id, st));
                    }
                });
                ui.vertical(|ui| {
                    ui.label(RichText::new("GOAL (HOURS)").font(pal.fid(10.0)).strong().color(pal.muted));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(target_hours_buf).desired_width(54.0).hint_text("40"));
                        if btn_secondary(ui, pal, "Set") {
                            actions.push(Action::SaveTargetHours(r.id, target_hours_buf.clone()));
                        }
                    });
                });
            });

            ui.add_space(10.0);
            ui.label(RichText::new("WHERE I LEFT OFF").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let iw = (ui.available_width() - 62.0).max(80.0);
                ui.add(egui::TextEdit::singleline(note_buf).desired_width(iw).hint_text("Next objective"));
                if btn_secondary(ui, pal, "Save") {
                    actions.push(Action::SaveNote(r.id, note_buf.clone()));
                }
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("DANGER ZONE").font(pal.fid(10.0)).strong().color(pal.danger));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if btn_secondary(ui, pal, "Stop tracking") {
                    actions.push(Action::Ignore(r.id));
                }
                if btn_danger(ui, pal, "Delete history") {
                    actions.push(Action::AskDelete(r.id));
                }
            });
        }
    }
}

// ------------------------------------------------------------ High-Density List & App Rows

#[allow(clippy::too_many_arguments)]
fn game_list_row(
    ui: &mut Ui,
    pal: &Pal,
    avail_w: f32,
    r: &AppRow,
    live_start: Option<i64>,
    cover: Option<PathBuf>,
    selected: bool,
    merged_count: usize,
    actions: &mut Vec<Action>,
) {
    let display_longest = if r.seconds > 0 { r.longest.min(r.seconds) } else { r.longest };
    let show_longest = avail_w >= 860.0;
    let show_sessions = avail_w >= 700.0;
    let show_last = avail_w >= 560.0;

    egui::Frame::none()
        .fill(if selected { mix(pal.card, pal.accent, if pal.is_light { 0.08 } else { 0.14 }) } else { pal.card })
        .rounding(Rounding::same(9.0))
        .stroke(Stroke::new(1.0_f32, if selected { pal.accent } else { pal.border }))
        .inner_margin(Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 46.0), Sense::click());
                art_rounded(ui, rect, cover, &r.name, Rounding::same(5.0));
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    actions.push(Action::Select(r.id));
                }
                ui.add_space(10.0);

                let name_w = (avail_w - 230.0
                    - if show_longest { 92.0 } else { 0.0 }
                    - if show_sessions { 84.0 } else { 0.0 }
                    - if show_last { 96.0 } else { 0.0 })
                    .clamp(110.0, 320.0);

                ui.vertical(|ui| {
                    let lbl = ui
                        .add_sized(
                            [name_w, pal.geom(20.0)],
                            egui::Label::new(RichText::new(&r.name).font(pal.fid(13.2)).strong().color(pal.text))
                                .truncate()
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if lbl.clicked() {
                        actions.push(Action::Select(r.id));
                    }
                    ui.horizontal(|ui| {
                        let sub = if merged_count > 0 {
                            format!("{} | {} merged", fmt_dur(r.seconds), merged_count)
                        } else {
                            fmt_dur(r.seconds)
                        };
                        ui.label(RichText::new(sub).font(pal.fid(11.2)).color(pal.muted));
                        if !r.status.is_empty() {
                            pill_pal(ui, pal, status_label(&r.status), pal.status_color(&r.status));
                        }
                    });
                });

                if show_sessions {
                    ui.add_sized([76.0, 20.0], egui::Label::new(RichText::new(plural(r.sessions, "session")).font(pal.fid(11.2)).color(pal.muted)));
                }
                if show_longest {
                    ui.add_sized([84.0, 20.0], egui::Label::new(RichText::new(fmt_dur(display_longest)).font(pal.fid(11.2)).color(pal.muted)));
                }
                if show_last {
                    ui.add_sized([88.0, 20.0], egui::Label::new(RichText::new(ago(r.last_ts)).font(pal.fid(11.2)).color(pal.muted)));
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    row_menu(ui, r, merged_count, actions);
                    if let Some(start) = live_start {
                        ui.label(RichText::new(hms(now_ts() - start)).font(pal.mono(12.2)).strong().color(pal.good));
                    } else if r.has_launch_target() && btn_primary(ui, pal, "Play") {
                        actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
                    }
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn app_list_row(
    ui: &mut Ui,
    pal: &Pal,
    avail_w: f32,
    r: &AppRow,
    max_secs: i64,
    total_secs: i64,
    icon: Option<PathBuf>,
    expanded: bool,
    contexts: &[(String, i64)],
    merged_children: &[AppRow],
    merged_count: usize,
    launch_path_buf: &mut String,
    launch_args_buf: &mut String,
    actions: &mut Vec<Action>,
) {
    let show_last = avail_w >= 900.0;
    let show_tag = avail_w >= 740.0;
    let show_bar = avail_w >= 580.0;
    let share_pct = if total_secs > 0 {
        ((r.seconds as f64 / total_secs as f64) * 100.0).round() as i32
    } else {
        0
    };
    let bar_col = match r.tag.as_str() {
        "focus" => pal.good,
        "distraction" => pal.danger,
        _ => pal.accent,
    };

    egui::Frame::none()
        .fill(if expanded { pal.panel } else { pal.card })
        .rounding(Rounding::same(9.0))
        .stroke(Stroke::new(1.0_f32, if expanded { pal.border_strong } else { pal.border }))
        .inner_margin(Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if icon_btn(ui, pal, 22.0, false, if expanded { "Collapse" } else { "Expand" }, |p, c, s, col| {
                    ico_chevron(p, c, s, col, expanded);
                }) {
                    actions.push(Action::ToggleExpandApp(r.id));
                }

                let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                match icon {
                    Some(p) => {
                        egui::Image::from_uri(media::uri(&p)).fit_to_exact_size(vec2(20.0, 20.0)).paint_at(ui, rect);
                    }
                    None => {
                        ui.painter().circle_filled(rect.center(), 4.8, bar_col);
                    }
                }

                let fixed_right = 76.0
                    + 64.0
                    + 112.0
                    + if show_last { 82.0 } else { 0.0 }
                    + if show_tag { 104.0 } else { 0.0 };
                let flex_w = (avail_w - fixed_right - 90.0).max(110.0);
                let name_w = if show_bar { (flex_w * 0.46).clamp(110.0, 230.0) } else { flex_w.clamp(110.0, 280.0) };

                let label_txt = if merged_count > 0 {
                    format!("{} (+{merged_count})", r.name)
                } else {
                    r.name.clone()
                };
                let name = ui
                    .add_sized(
                        [name_w, 20.0],
                        egui::Label::new(RichText::new(label_txt).font(pal.fid(12.8)).strong().color(pal.text))
                            .truncate()
                            .sense(Sense::click()),
                    )
                    .on_hover_text(if r.path.is_empty() { r.exe.clone() } else { r.path.clone() });
                if name.clicked() {
                    actions.push(Action::ToggleExpandApp(r.id));
                }
                if name.double_clicked() {
                    actions.push(Action::Rename(r.id, r.name.clone()));
                }

                if show_bar {
                    let bar_w = (flex_w - name_w - 16.0).clamp(40.0, 260.0);
                    metric_bar(ui, pal, r.seconds as f32 / max_secs.max(1) as f32, bar_col, bar_w, 7.0);
                }

                ui.add_sized([68.0, 20.0], egui::Label::new(RichText::new(fmt_dur(r.seconds)).font(pal.fid(11.8)).strong().color(pal.text)));
                ui.add_sized([36.0, 20.0], egui::Label::new(RichText::new(format!("{share_pct}%")).font(pal.fid(10.8)).color(pal.muted)));
                if show_last {
                    ui.add_sized([74.0, 20.0], egui::Label::new(RichText::new(ago(r.last_ts)).font(pal.fid(10.8)).color(pal.muted)));
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    row_menu(ui, r, merged_count, actions);
                    let mut cat = r.category.clone();
                    egui::ComboBox::from_id_salt(("acat", r.id))
                        .width(68.0)
                        .selected_text(if cat == "game" { "Game" } else { "App" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut cat, "game".to_string(), "Game");
                            ui.selectable_value(&mut cat, "app".to_string(), "App");
                        });
                    if cat != r.category {
                        actions.push(Action::SetCategory(r.id, cat));
                    }
                    if show_tag {
                        let mut tg = r.tag.clone();
                        egui::ComboBox::from_id_salt(("atag", r.id))
                            .width(92.0)
                            .selected_text(tag_label(&tg))
                            .show_ui(ui, |ui| {
                                for (v, l) in TAGS {
                                    ui.selectable_value(&mut tg, v.to_string(), *l);
                                }
                            });
                        if tg != r.tag {
                            actions.push(Action::SetTag(r.id, tg));
                        }
                    }
                });
            });

            if expanded {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                if !contexts.is_empty() {
                    ui.label(RichText::new("TOP WINDOW CONTEXTS").font(pal.fid(10.0)).strong().color(pal.muted));
                    ui.add_space(4.0);
                    let top_ctx_sec = contexts.first().map(|(_, s)| *s).unwrap_or(1).max(1);
                    for (title, secs) in contexts {
                        ui.horizontal(|ui| {
                            let tw = (avail_w * 0.45).clamp(110.0, 280.0);
                            ui.add_sized([tw, 18.0], egui::Label::new(RichText::new(title).font(pal.fid(11.4)).color(pal.text)).truncate());
                            if avail_w >= 620.0 {
                                metric_bar(ui, pal, *secs as f32 / top_ctx_sec as f32, bar_col, 140.0, 6.0);
                            }
                            ui.label(RichText::new(fmt_dur(*secs)).font(pal.fid(10.8)).color(pal.muted));
                        });
                    }
                    ui.add_space(8.0);
                }

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    ui.add(egui::TextEdit::singleline(launch_path_buf).desired_width(220.0).hint_text("Launch target"));
                    ui.add(egui::TextEdit::singleline(launch_args_buf).desired_width(90.0).hint_text("Args"));
                    if btn_secondary(ui, pal, "Browse...") {
                        actions.push(Action::BrowseLaunchTarget(r.id));
                    }
                    if !r.path.is_empty() && btn_secondary(ui, pal, "Auto-find") {
                        actions.push(Action::AutoFindLauncher(r.id));
                    }
                    if btn_primary(ui, pal, "Save") {
                        actions.push(Action::SaveLaunchTarget(r.id, launch_path_buf.clone(), launch_args_buf.clone()));
                    }
                    if !r.launch_path.is_empty() && btn_secondary(ui, pal, "Reset") {
                        actions.push(Action::ClearLaunchTarget(r.id));
                    }
                    if r.has_launch_target() && btn_secondary(ui, pal, "Launch") {
                        actions.push(Action::LaunchTarget(r.effective_launch().to_string(), r.launch_args.clone()));
                    }
                    if btn_secondary(ui, pal, "Merge") {
                        actions.push(Action::OpenMerge(r.id));
                    }
                });

                if !merged_children.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(with_alpha(pal.warn, if pal.is_light { 0.10 } else { 0.15 }))
                        .rounding(Rounding::same(6.0))
                        .stroke(Stroke::new(1.0_f32, with_alpha(pal.warn, 0.50)))
                        .inner_margin(Margin::same(8.0))
                        .show(ui, |ui| {
                            for child in merged_children {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Merged: {} ({}) | {} | {}",
                                            child.name,
                                            child.exe,
                                            fmt_dur(child.seconds),
                                            plural(child.sessions, "session")
                                        ))
                                        .font(pal.fid(11.4))
                                        .color(pal.text),
                                    );
                                    if btn_primary(ui, pal, "De-merge") {
                                        actions.push(Action::DemergeApp(child.id));
                                    }
                                });
                            }
                        });
                }
            }
        });
}

// ------------------------------------------------------------ Background Jobs

pub(crate) fn spawn_job(
    lib: &mut LibState,
    ctx: &egui::Context,
    kind: &'static str,
    id: i64,
    work: impl FnOnce() -> Result<String, String> + Send + 'static,
) {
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

fn forget_entity_images(ctx: &egui::Context, data_dir: &Path, id: i64) {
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
                ("scan", Ok(_)) => {
                    self.lib.scan_running = false;
                    let found = self.lib.scan_slot.lock().ok().and_then(|mut s| s.take()).unwrap_or_default();
                    self.import_discovered(ctx, found);
                }
                ("scan", Err(e)) => {
                    self.lib.scan_running = false;
                    self.toast(e);
                }
                ("launcher", Ok(found)) => {
                    let args = self.rows.iter().find(|r| r.id == d.id).map(|r| r.launch_args.clone()).unwrap_or_default();
                    let _ = self.db.set_launch_target(d.id, &found, &args);
                    self.lib.launch_path_buf = found.clone();
                    self.toast(format!("Found {}", detect::exe_key(&found)));
                }
                ("launcher", Err(e)) => self.toast(e),
                ("cover_import", Ok(_)) => {
                    forget_entity_images(ctx, &self.data_dir, d.id);
                    self.toast("Cover updated");
                }
                ("cover_import", Err(e)) => self.toast(e),
                ("backdrop", Ok(_)) => {
                    let out = media::media_dir(&self.data_dir).join("backdrop.jpg");
                    ctx.forget_image(&media::uri(&out));
                    self.toast("Wallpaper applied");
                }
                ("backdrop", Err(e)) => self.toast(format!("Could not load wallpaper: {e}")),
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
                    self.toast(format!("Refreshed {n} name(s)"));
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
        self.toast("Refreshing covers for all games...");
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
            .map(|r| (live_key.as_deref() == Some(r.key.as_str()), r.id, r.name.clone()))
            .collect();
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

    fn scan_and_import_stores(&mut self, ctx: &egui::Context) {
        if self.lib.scan_running {
            self.toast("A scan is already running");
            return;
        }
        self.lib.scan_running = true;
        self.toast("Scanning Steam and Epic installs in the background…");
        let slot = self.lib.scan_slot.clone();
        spawn_job(&mut self.lib, ctx, "scan", 0, move || {
            let found = media::discover_installed_games();
            let n = found.len();
            if let Ok(mut s) = slot.lock() {
                *s = Some(found);
            }
            Ok(format!("{n}"))
        });
    }

    /// Imports scan results on the UI thread (database writes stay on one thread).
    pub(crate) fn import_discovered(&mut self, ctx: &egui::Context, discovered: Vec<media::DiscoveredGame>) {
        if discovered.is_empty() {
            self.toast("No Steam or Epic manifests found.");
            return;
        }
        let mut imported = 0;
        for g in discovered {
            let exe_key = detect::exe_key(&g.exe_path);
            if let Ok(id) = self.db.ensure_app(&exe_key, &g.exe_path) {
                let _ = self.db.set_category(id, "game");
                let _ = self.db.set_auto_name(id, &g.title);
                imported += 1;

                if let Some(appid) = g.steam_appid {
                    let existing_launch = self
                        .rows
                        .iter()
                        .find(|r| r.id == id)
                        .map(|r| r.launch_path.clone())
                        .unwrap_or_default();
                    if existing_launch.is_empty() {
                        let _ = self.db.set_launch_target(id, &format!("steam://rungameid/{appid}"), "");
                    }
                    if media::cover_path(&self.data_dir, id).is_none() {
                        self.lib.auto_cover_tried.insert(id);
                        let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
                        let url = format!(
                            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"
                        );
                        spawn_job(&mut self.lib, ctx, "autocover", id, move || {
                            media::download_cover_url(&url, &out)
                        });
                    }
                }
            }
        }
        self.refresh();
        self.toast(format!("Synced {imported} game(s) from Steam and Epic"));
    }

    pub(crate) fn browse(&mut self, category: &str) {
        let title = if category == "game" { "Select game executable" } else { "Select executable" };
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
            msg.push_str(&format!(" ({skipped} skipped)"));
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
            .set_title("Choose cover image")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_file()
        {
            // Decoding and re-encoding a large picture runs in the background.
            let dd = self.data_dir.clone();
            spawn_job(&mut self.lib, ctx, "cover_import", id, move || {
                media::import_cover(&p, &dd, id).map(|_| "ok".to_string())
            });
            self.toast("Importing cover…");
        }
    }

    pub(crate) fn select_game(&mut self, id: i64) {
        self.lib.selected = Some(id);
        if let Some(r) = self.rows.iter().find(|r| r.id == id).cloned() {
            self.lib.rename_buf = r.name.clone();
            self.lib.cover_term = r.name;
            self.lib.note_buf = r.note;
            self.lib.launch_path_buf = r.launch_path;
            self.lib.launch_args_buf = r.launch_args;
            self.lib.target_hours_buf = if r.target_secs > 0 {
                (r.target_secs / 3600).to_string()
            } else {
                String::new()
            };
        }
    }

    fn apply_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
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
                Action::CloseHero => {
                    self.lib.selected = None;
                }
                Action::ToggleExpandApp(id) => {
                    if self.lib.expanded_app == Some(id) {
                        self.lib.expanded_app = None;
                    } else {
                        self.lib.expanded_app = Some(id);
                        if let Some(r) = self.rows.iter().find(|r| r.id == id).cloned() {
                            self.lib.launch_path_buf = r.launch_path;
                            self.lib.launch_args_buf = r.launch_args;
                        }
                    }
                }
                Action::ToggleMulti(id) => {
                    if !self.lib.selected_many.remove(&id) {
                        self.lib.selected_many.insert(id);
                    }
                }
                Action::BulkFavorite(on) => {
                    let ids: Vec<i64> = self.lib.selected_many.iter().copied().collect();
                    for id in &ids {
                        let _ = self.db.set_favorite(*id, on);
                    }
                    self.toast(format!("Updated {} game(s)", ids.len()));
                }
                Action::BulkStatus(st) => {
                    let ids: Vec<i64> = self.lib.selected_many.iter().copied().collect();
                    for id in &ids {
                        let _ = self.db.set_status(*id, &st);
                    }
                    self.toast(format!("Updated status for {} game(s)", ids.len()));
                }
                Action::BulkCategory(cat) => {
                    let ids: Vec<i64> = self.lib.selected_many.drain().collect();
                    for id in &ids {
                        let _ = self.db.set_category(*id, &cat);
                    }
                    self.lib.select_mode = false;
                    self.toast(format!("Moved {} item(s)", ids.len()));
                }
                Action::BulkRefetchCovers => {
                    let ids: Vec<i64> = self.lib.selected_many.iter().copied().collect();
                    for id in &ids {
                        media::remove_cover(&self.data_dir, *id);
                        forget_entity_images(ctx, &self.data_dir, *id);
                        self.lib.auto_cover_tried.remove(id);
                    }
                    self.lib.fx.auto_cover = true;
                    self.toast(format!("Refreshing covers for {} game(s)...", ids.len()));
                }
                Action::ClearMulti => {
                    self.lib.selected_many.clear();
                    self.lib.select_mode = false;
                }
                Action::ScanStores => self.scan_and_import_stores(ctx),
                Action::AddByName(cat) => self.add_by_name(cat),
                Action::OpenMerge(src_id) => {
                    let src_cat = self
                        .rows
                        .iter()
                        .find(|r| r.id == src_id)
                        .map(|r| r.category.clone())
                        .unwrap_or_else(|| "game".to_string());
                    let default_target = self
                        .rows
                        .iter()
                        .filter(|r| r.category == src_cat && r.id != src_id)
                        .max_by_key(|r| r.seconds)
                        .map(|r| r.id)
                        .or_else(|| self.rows.iter().find(|r| r.id != src_id).map(|r| r.id));
                    if default_target.is_none() {
                        self.toast("Need at least two entries to merge.");
                    } else {
                        self.lib.merge_source = Some(src_id);
                        self.lib.merge_target = default_target;
                    }
                }
                Action::OpenMergeManager => {
                    self.lib.show_merge_manager = true;
                }
                Action::MergeApps(src_id, dst_id) => {
                    if media::cover_path(&self.data_dir, dst_id).is_none() {
                        if let Some(src_cov) = media::cover_path(&self.data_dir, src_id) {
                            let dst_cov = media::media_dir(&self.data_dir).join(format!("cover_{dst_id}.jpg"));
                            let _ = std::fs::copy(&src_cov, &dst_cov);
                        }
                    }
                    match self.db.merge_apps(src_id, dst_id) {
                        Ok(()) => {
                            forget_entity_images(ctx, &self.data_dir, dst_id);
                            self.lib.merge_source = None;
                            self.lib.merge_target = None;
                            if self.rows.iter().any(|r| r.id == dst_id && r.category == "game") {
                                self.select_game(dst_id);
                            }
                            self.toast("Merged. Restore anytime via Merged entries or the parent Overview.");
                        }
                        Err(e) => self.toast(format!("Merge failed: {e}")),
                    }
                }
                Action::DemergeApp(child_id) => {
                    let info = self.db.all_merged_pairs().into_iter().find(|p| p.child_id == child_id);
                    match self.db.demerge_app(child_id) {
                        Ok(()) => {
                            self.refresh();
                            if self.db.all_merged_pairs().is_empty() {
                                self.lib.show_merge_manager = false;
                            }
                            if let Some(p) = info {
                                self.toast(format!(
                                    "Restored '{}' ({} | {})",
                                    p.child_name,
                                    fmt_dur(p.child_secs),
                                    plural(p.child_sessions, "session")
                                ));
                            } else {
                                self.toast("Entry restored with full history.");
                            }
                            if self.rows.iter().any(|r| r.id == child_id && r.category == "game") {
                                self.select_game(child_id);
                            }
                        }
                        Err(e) => self.toast(format!("De-merge failed: {e}")),
                    }
                }
                Action::BrowseLaunchTarget(id) => {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Select launcher, shortcut, or executable")
                        .add_filter("Launchers & Shortcuts", &["exe", "lnk", "url", "bat", "cmd"])
                        .add_filter("All Files", &["*"])
                        .pick_file()
                    {
                        let s = p.to_string_lossy().to_string();
                        let args = self
                            .rows
                            .iter()
                            .find(|r| r.id == id)
                            .map(|r| r.launch_args.clone())
                            .unwrap_or_default();
                        let _ = self.db.set_launch_target(id, &s, &args);
                        self.lib.launch_path_buf = s;
                        self.toast("Launch path saved");
                    }
                }
                Action::AutoFindLauncher(id) => {
                    if let Some(r) = self.rows.iter().find(|r| r.id == id).cloned() {
                        let path = r.path.clone();
                        let name = r.name.clone();
                        spawn_job(&mut self.lib, ctx, "launcher", id, move || {
                            detect_launcher_for_game(&path, &name).ok_or_else(|| "No launcher found nearby. Use Browse instead.".to_string())
                        });
                        self.toast("Looking for a launcher in the background…");
                    }
                }
                Action::SaveLaunchTarget(id, path, args) => {
                    let _ = self.db.set_launch_target(id, &path, &args);
                    self.toast("Launch settings saved");
                }
                Action::ClearLaunchTarget(id) => {
                    let _ = self.db.set_launch_target(id, "", "");
                    self.lib.launch_path_buf.clear();
                    self.lib.launch_args_buf.clear();
                    self.toast("Reset to tracked executable");
                }
                Action::SaveTargetHours(id, hrs_str) => {
                    let hrs: i64 = hrs_str.trim().parse().unwrap_or(0).max(0);
                    let _ = self.db.set_target_secs(id, hrs * 3600);
                    self.toast(if hrs > 0 {
                        format!("Goal set to {hrs}h")
                    } else {
                        "Goal cleared".to_string()
                    });
                }
                Action::SetTag(id, tag) => {
                    let _ = self.db.set_tag(id, &tag);
                }
                Action::OpenFolder(path) => {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(format!("/select,{path}"))
                        .spawn();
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
                    self.toast("Stopped tracking. Undo in Settings.");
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
                Action::LaunchTarget(target, args) => match launch_with_args(&target, &args) {
                    Ok(_) => self.toast("Launching..."),
                    Err(e) => self.toast(format!("Launch failed: {e}")),
                },
                Action::PickCover(id) => self.pick_cover(ctx, id),
                Action::RemoveCover(id) => {
                    media::remove_cover(&self.data_dir, id);
                    forget_entity_images(ctx, &self.data_dir, id);
                    self.toast("Cover removed");
                }
                Action::OpenGallery(id, name) => self.start_gallery_search(ctx, id, name.clone(), name),
                Action::ApplyGalleryUrl(id, url) => {
                    let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
                    let dd = self.data_dir.clone();
                    spawn_job(&mut self.lib, ctx, "cover", id, move || {
                        media::remove_cover(&dd, id);
                        media::download_cover_url(&url, &out)
                    });
                    self.lib.gallery = None;
                    self.toast("Applying artwork...");
                }
                Action::FindCover(id, term) => {
                    let term = term.trim().to_string();
                    if term.is_empty() {
                        self.toast("Enter a search title");
                        continue;
                    }
                    let out = media::media_dir(&self.data_dir).join(format!("cover_{id}.jpg"));
                    let dd = self.data_dir.clone();
                    let key = self.lib.fx.sgdb_key.clone();
                    spawn_job(&mut self.lib, ctx, "cover", id, move || {
                        media::remove_cover(&dd, id);
                        media::find_cover(&term, &out, &key)
                    });
                    self.toast("Searching for artwork...");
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
                    self.toast("Refreshing program names...");
                }
            }
        }
        self.refresh();
    }

    // -------------------------------------------------------- Modals (Clamped to Screen)

    fn show_merge_manager(&mut self, ctx: &egui::Context, pal: &Pal, actions: &mut Vec<Action>) {
        if !self.lib.show_merge_manager {
            return;
        }
        let pairs = self.db.all_merged_pairs();
        let screen = ctx.screen_rect();
        let win_w = (screen.width() - 32.0).clamp(300.0, 520.0);
        let win_h = (screen.height() - 48.0).clamp(240.0, 340.0);
        let mut win_open = true;
        let mut close_clicked = false;

        egui::Window::new("Merged entries")
            .open(&mut win_open)
            .collapsible(false)
            .resizable(false)
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([win_w.min((ctx.screen_rect().width() - 32.0).max(260.0)), win_h.min((ctx.screen_rect().height() - 80.0).max(180.0))])
            .show(ctx, |ui| {
                if pairs.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No merged entries").color(pal.muted));
                    });
                } else {
                    ui.label(
                        RichText::new("Restore any entry below with its recorded playtime and sessions intact.")
                            .font(pal.fid(11.8))
                            .color(pal.muted),
                    );
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(win_h - 108.0).show(ui, |ui| {
                        for p in &pairs {
                            egui::Frame::none()
                                .fill(pal.well)
                                .rounding(Rounding::same(8.0))
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .inner_margin(Margin::same(10.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(format!("{}  ->  {}", p.child_name, p.parent_name))
                                                    .font(pal.fid(12.6))
                                                    .strong()
                                                    .color(pal.text),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} | {} | {}",
                                                    p.child_exe,
                                                    fmt_dur(p.child_secs),
                                                    plural(p.child_sessions, "session")
                                                ))
                                                .font(pal.fid(10.8))
                                                .color(pal.muted),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if btn_primary(ui, pal, "De-merge") {
                                                actions.push(Action::DemergeApp(p.child_id));
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
                }
                ui.add_space(8.0);
                if btn_secondary(ui, pal, "Close") {
                    close_clicked = true;
                }
            });

        if !win_open || close_clicked {
            self.lib.show_merge_manager = false;
        }
    }

    fn show_merge_modal(&mut self, ctx: &egui::Context, pal: &Pal, pool: &[AppRow], actions: &mut Vec<Action>) {
        let Some(src_id) = self.lib.merge_source else { return };
        let Some(src_item) = pool.iter().find(|g| g.id == src_id) else {
            self.lib.merge_source = None;
            return;
        };
        let others: Vec<&AppRow> = pool.iter().filter(|g| g.id != src_id).collect();
        if others.is_empty() {
            self.lib.merge_source = None;
            return;
        }

        let mut target_id = self.lib.merge_target.unwrap_or(others[0].id);
        if !others.iter().any(|g| g.id == target_id) {
            target_id = others[0].id;
        }

        let win_w = (ctx.screen_rect().width() - 32.0).clamp(300.0, 440.0);
        let mut win_open = true;
        let mut keep_open = true;

        egui::Window::new("Merge entry")
            .open(&mut win_open)
            .collapsible(false)
            .resizable(false)
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([win_w.min((ctx.screen_rect().width() - 32.0).max(260.0)), 224.0_f32.min((ctx.screen_rect().height() - 80.0).max(160.0))])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Combine '{}' ({}) into another entry. You can de-merge anytime.",
                        src_item.name,
                        fmt_dur(src_item.seconds)
                    ))
                    .font(pal.fid(11.8))
                    .color(pal.muted),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Target").font(pal.fid(12.2)).strong().color(pal.text));
                    let selected_name = others
                        .iter()
                        .find(|g| g.id == target_id)
                        .map(|g| g.name.as_str())
                        .unwrap_or("Select target");
                    egui::ComboBox::from_id_salt("merge_target_combo")
                        .width((win_w - 86.0).max(160.0))
                        .selected_text(selected_name)
                        .show_ui(ui, |ui| {
                            for g in &others {
                                ui.selectable_value(&mut target_id, g.id, format!("{} ({})", g.name, fmt_dur(g.seconds)));
                            }
                        });
                });

                if let Some(dst) = others.iter().find(|g| g.id == target_id) {
                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(pal.well)
                        .rounding(Rounding::same(6.0))
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .inner_margin(Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Combined total: {}", fmt_dur(dst.seconds + src_item.seconds)))
                                    .font(pal.fid(12.8))
                                    .strong()
                                    .color(pal.good),
                            );
                            ui.label(
                                RichText::new(plural(dst.sessions + src_item.sessions, "session"))
                                    .font(pal.fid(10.8))
                                    .color(pal.muted),
                            );
                        });
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if btn_primary(ui, pal, "Merge") {
                        actions.push(Action::MergeApps(src_id, target_id));
                        keep_open = false;
                    }
                    if btn_secondary(ui, pal, "Cancel") {
                        keep_open = false;
                    }
                });
            });

        if win_open && keep_open {
            self.lib.merge_target = Some(target_id);
        } else {
            self.lib.merge_source = None;
            self.lib.merge_target = None;
        }
    }

    fn show_art_gallery(&mut self, ctx: &egui::Context, pal: &Pal, actions: &mut Vec<Action>) {
        let Some(mut gal) = self.lib.gallery.take() else { return };
        let mut keep_open = true;
        let mut trigger_search: Option<String> = None;

        let max_w = (ctx.screen_rect().width() - 32.0).clamp(320.0, 740.0);
        let max_h = (ctx.screen_rect().height() - 48.0).clamp(280.0, 520.0);

        egui::Window::new(format!("Artwork - {}", gal.game_name))
            .collapsible(false)
            .resizable(false)
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([max_w.min((ctx.screen_rect().width() - 32.0).max(260.0)), max_h.min((ctx.screen_rect().height() - 80.0).max(180.0))])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    let sw = (max_w - 165.0).clamp(140.0, 360.0);
                    ui.add(egui::TextEdit::singleline(&mut gal.query).desired_width(sw).hint_text("Game title"));
                    if btn_primary(ui, pal, "Search") {
                        trigger_search = Some(gal.query.clone());
                    }
                    if btn_secondary(ui, pal, "Close") {
                        keep_open = false;
                    }
                });
                ui.add_space(8.0);

                if gal.loading {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Searching artwork...").color(pal.muted));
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
                            ui.label(RichText::new("No artwork matches found").color(pal.muted));
                        });
                    } else {
                        let cols = ((max_w - 20.0) / 160.0).floor().max(1.0) as usize;
                        let cw = ((max_w - 20.0 - 10.0 * (cols as f32 - 1.0)) / cols as f32).clamp(118.0, 160.0);
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for chunk in visible.chunks(cols) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    for &(idx, cand) in chunk {
                                        let card_resp = egui::Frame::none()
                                            .fill(pal.card)
                                            .rounding(Rounding::same(8.0))
                                            .stroke(Stroke::new(1.0_f32, pal.border))
                                            .inner_margin(Margin::same(6.0))
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    let iw = cw - 12.0;
                                                    let ih = iw * 1.4;
                                                    let (rect, resp) = ui.allocate_exact_size(vec2(iw, ih), Sense::click());
                                                    if let Some(p) = gal.thumbs.get(&idx) {
                                                        art_rounded(ui, rect, Some(p.clone()), &cand.label, Rounding::same(5.0));
                                                    } else {
                                                        ui.painter().rect_filled(rect, Rounding::same(5.0), pal.well);
                                                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Loading...", pal.fid(10.8), pal.muted);
                                                    }
                                                    ui.add_space(5.0);
                                                    pill_pal(ui, pal, &cand.source, pal.accent);
                                                    ui.label(RichText::new(truncate(&cand.label, 18)).font(pal.fid(10.8)).color(pal.muted));
                                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                                                        || btn_primary(ui, pal, "Apply")
                                                    {
                                                        actions.push(Action::ApplyGalleryUrl(gal.app_id, cand.url.clone()));
                                                    }
                                                });
                                            });
                                        if card_resp.response.hovered() {
                                            ui.painter().rect_stroke(card_resp.response.rect, Rounding::same(8.0), Stroke::new(1.4_f32, pal.accent));
                                        }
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

    // -------------------------------------------------------- Games Page

    pub(crate) fn page_games(&mut self, ui: &mut Ui) {
        self.fx_ready();
        self.process_jobs(ui.ctx());
        let th = self.theme.clone();
        let pal = Pal::from_theme(&th);
        let fx = self.lib.fx.clone();
        let live = self.live.clone();
        let mut actions = Vec::new();

        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.lib.show_merge_manager {
                self.lib.show_merge_manager = false;
            } else if self.lib.merge_source.is_some() {
                self.lib.merge_source = None;
                self.lib.merge_target = None;
            } else if self.lib.gallery.is_some() {
                self.lib.gallery = None;
            } else if self.lib.selected.is_some() && !ui.ctx().wants_keyboard_input() {
                self.lib.selected = None;
            }
        }

        if fx.animate && !pal.reduce_motion && live.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }

        crate::perf::mark("games: list");
        let all_games: Vec<AppRow> = self.rows.iter().filter(|r| r.category == "game").cloned().collect();
        let total_game_secs: i64 = all_games.iter().map(|r| r.seconds).sum();
        let merged_counts = self.db.merged_count_map();
        let total_merged: usize = merged_counts.values().sum();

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

        crate::perf::mark("games: covers");
        let mut covers: HashMap<i64, PathBuf> = HashMap::new();
        for r in &all_games {
            if let Some(p) = media::cover_path(&self.data_dir, r.id) {
                covers.insert(r.id, p);
            }
        }

        crate::perf::mark("games: header");
        let avail_w = ui.available_width();
        ui.add_space(10.0);

        // Adaptive Header Toolbar
        panel_frame(&pal, 12.0).show(ui, |ui| {
            let draw_controls = |ui: &mut Ui, lib: &mut LibState, acts: &mut Vec<Action>| {
                crate::perf::mark("toolbar: controls");
                if total_merged > 0
                    && ui_btn(
                        ui,
                        &pal,
                        &format!("Merged ({total_merged})"),
                        with_alpha(pal.warn, if pal.is_light { 0.12 } else { 0.16 }),
                        pal.warn,
                        with_alpha(pal.warn, 0.5),
                        29.0,
                    )
                {
                    acts.push(Action::OpenMergeManager);
                }

                crate::perf::mark("toolbar: library menu");
                ui.menu_button("Library", |ui| {
                    if ui.button("Scan Steam & Epic").clicked() {
                        acts.push(Action::ScanStores);
                        ui.close_menu();
                    }
                    if ui
                        .button(if lib.select_mode { "Exit select mode" } else { "Select multiple" })
                        .clicked()
                    {
                        lib.select_mode = !lib.select_mode;
                        if !lib.select_mode {
                            lib.selected_many.clear();
                        }
                        ui.close_menu();
                    }
                    if ui.button("Random pick").clicked() {
                        let pool: Vec<&AppRow> = {
                            let bl: Vec<&AppRow> = all_games.iter().filter(|g| g.status == "backlog").collect();
                            if bl.is_empty() {
                                all_games.iter().filter(|g| g.status != "completed" && g.status != "dropped").collect()
                            } else {
                                bl
                            }
                        };
                        if let Some(pick) = pool.get((now_ts().unsigned_abs() as usize) % pool.len().max(1)) {
                            acts.push(Action::Select(pick.id));
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui
                        .button(if lib.show_shelves { "Hide spotlight & recent" } else { "Show spotlight & recent" })
                        .clicked()
                    {
                        lib.show_shelves = !lib.show_shelves;
                        ui.close_menu();
                    }
                });

                crate::perf::mark("toolbar: view buttons");
                egui::Frame::none()
                    .fill(pal.well)
                    .rounding(Rounding::same(7.0))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(Margin::same(2.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icon_btn(ui, &pal, 24.0, lib.view == LibView::Grid, "Grid view", ico_grid) {
                                lib.view = LibView::Grid;
                            }
                            if icon_btn(ui, &pal, 24.0, lib.view == LibView::Shelf, "Shelf view", ico_shelf) {
                                lib.view = LibView::Shelf;
                            }
                            if icon_btn(ui, &pal, 24.0, lib.view == LibView::List, "List view", ico_list) {
                                lib.view = LibView::List;
                            }
                        });
                    });
            };

            crate::perf::mark("toolbar: count");
            let count_txt = if self.lib.filter != Filter::All || !q.is_empty() {
                format!("{} of {} | {}", games.len(), plural(all_games.len() as i64, "game"), fmt_dur(total_game_secs))
            } else {
                format!("{} | {}", plural(all_games.len() as i64, "game"), fmt_dur(total_game_secs))
            };

            crate::perf::mark("toolbar: layout");
            if avail_w >= WIDE_TOOLBAR_BP {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").font(pal.fid(20.0)).strong().color(pal.text));
                    ui.add_space(6.0);
                    ui.label(RichText::new(count_txt).font(pal.fid(11.8)).color(pal.muted));
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    if btn_primary(ui, &pal, "Add game") {
                        self.browse("game");
                    }
                    draw_controls(ui, &mut self.lib, &mut actions);
                    crate::perf::mark("toolbar: search");
                    search_field(ui, &pal, "games_search", &mut self.lib.search, "Search games...", 260.0);
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").font(pal.fid(19.0)).strong().color(pal.text));
                    ui.label(RichText::new(format!("({})", games.len())).font(pal.fid(11.8)).color(pal.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if btn_primary(ui, &pal, "Add game") {
                            self.browse("game");
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    let sw = (avail_w - 260.0).clamp(130.0, 260.0);
                    search_field(ui, &pal, "games_search", &mut self.lib.search, "Search games...", sw);
                    draw_controls(ui, &mut self.lib, &mut actions);
                });
            }

            ui.add_space(8.0);
            crate::perf::mark("toolbar: filters");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (f, label) in [
                    (Filter::All, "All"),
                    (Filter::Favorites, "Favorites"),
                    (Filter::Playing, "Playing"),
                    (Filter::Backlog, "Backlog"),
                    (Filter::Completed, "Completed"),
                    (Filter::Running, "Live"),
                    (Filter::Unplayed, "Unplayed"),
                ] {
                    if filter_tab(ui, &pal, label, self.lib.filter == f) {
                        self.lib.filter = f;
                    }
                }
                ui.add_space(6.0);
                crate::perf::mark("toolbar: sort");
                egui::ComboBox::from_id_salt("game_sort")
                    .width(126.0)
                    .selected_text(sort_label(self.lib.sort))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.lib.sort, SortBy::LastPlayed, "Last played");
                        ui.selectable_value(&mut self.lib.sort, SortBy::MostPlayed, "Most played");
                        ui.selectable_value(&mut self.lib.sort, SortBy::Name, "Name (A-Z)");
                        ui.selectable_value(&mut self.lib.sort, SortBy::Sessions, "Most sessions");
                    });
            });
        });

        ui.add_space(12.0);

        crate::perf::mark("games: bulk bar");
        if !self.lib.selected_many.is_empty() {
            bulk_bar(ui, &pal, self.lib.selected_many.len(), &mut actions);
        }

        // Featured / Live Spotlight Banner
        let selected_row = self.lib.selected.and_then(|id| all_games.iter().find(|r| r.id == id).cloned());
        let use_docked_inspector = selected_row.is_some() && avail_w >= DOCK_BREAKPOINT;

        let live_game = live.as_ref().and_then(|l| all_games.iter().find(|r| r.key == l.key));
        let spotlight_game = if let Some(lg) = live_game {
            Some((lg, live.as_ref().map(|l| l.start)))
        } else if self.lib.show_shelves && !use_docked_inspector && self.lib.filter == Filter::All && q.is_empty() {
            let mut recent_pick: Vec<&AppRow> = all_games.iter().filter(|g| g.last_ts > 0).collect();
            recent_pick.sort_by(|a, b| b.last_ts.cmp(&a.last_ts));
            recent_pick
                .into_iter()
                .next()
                .or_else(|| all_games.iter().find(|g| g.favorite))
                .map(|g| (g, None))
        } else {
            None
        };
        let spotlight_id = spotlight_game.map(|(g, _)| g.id);

        crate::perf::mark("games: spotlight");
        if let Some((sg, ls)) = spotlight_game {
            crate::perf::mark("games: hero");
            hero_spotlight(ui, &pal, &fx, sg, ls, covers.get(&sg.id).cloned(), total_game_secs, &mut actions);
        }

        crate::perf::mark("games: confirm delete");
        if let Some(del_id) = self.lib.confirm_delete {
            if let Some(r) = all_games.iter().find(|r| r.id == del_id) {
                egui::Frame::none()
                    .fill(mix(pal.panel, pal.danger, 0.14))
                    .rounding(Rounding::same(8.0))
                    .stroke(Stroke::new(1.0_f32, pal.danger))
                    .inner_margin(Margin::symmetric(12.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("Delete '{}' and its history permanently?", r.name))
                                    .font(pal.fid(12.2))
                                    .strong()
                                    .color(pal.text),
                            );
                            if btn_danger(ui, &pal, "Delete") {
                                actions.push(Action::Delete(del_id));
                                self.lib.confirm_delete = None;
                            }
                            if btn_secondary(ui, &pal, "Cancel") {
                                self.lib.confirm_delete = None;
                            }
                        });
                    });
                ui.add_space(12.0);
            }
        }

        let drawer_w = if avail_w >= 1340.0 { 392.0 } else { 356.0 };
        let content_w = if use_docked_inspector {
            (avail_w - drawer_w - 16.0).max(320.0)
        } else {
            avail_w
        };

        let render_library_body = |ui: &mut Ui, w: f32, lib: &mut LibState, acts: &mut Vec<Action>| {
            if lib.show_shelves && lib.filter == Filter::All && q.is_empty() && all_games.len() >= 3 {
                crate::perf::mark("games: recent strip");
                recent_strip(ui, &pal, &all_games, &covers, lib.selected, spotlight_id, acts);
            }

            if games.is_empty() {
                panel_frame(&pal, 26.0).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(if all_games.is_empty() { "Your game library is empty" } else { "No games match this filter" })
                                .font(pal.fid(16.0))
                                .strong()
                                .color(pal.text),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Scan Steam & Epic stores, drop .exe files here, or add one manually below.")
                                .font(pal.fid(12.0))
                                .color(pal.muted),
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if all_games.is_empty() && btn_primary(ui, &pal, "Scan Steam & Epic") {
                                acts.push(Action::ScanStores);
                            }
                            ui.add(egui::TextEdit::singleline(&mut lib.name_input).desired_width(210.0).hint_text("Game.exe"));
                            if btn_secondary(ui, &pal, "Add") {
                                acts.push(Action::AddByName("game"));
                            }
                        });
                    });
                });
            } else {
                let gap = (fx.grid_gap + fx.density.gap_boost()).clamp(6.0, 26.0);
                match lib.view {
                    LibView::Grid => {
                        let target_w = fx.poster_w.clamp(145.0, 270.0);
                        let cols = ((w + gap) / (target_w + gap)).floor().max(1.0) as usize;
                        let card_w = ((w - gap * (cols as f32 - 1.0) - 1.0) / cols as f32).clamp(132.0, 290.0);

                        for chunk in games.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for r in chunk {
                                    let live_start = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                                    let mc = merged_counts.get(&r.id).copied().unwrap_or(0);
                                    crate::perf::mark("games: card");
                                    game_card(
                                        ui,
                                        &pal,
                                        &fx,
                                        card_w,
                                        r,
                                        live_start,
                                        covers.get(&r.id).cloned(),
                                        lib.selected == Some(r.id),
                                        lib.selected_many.contains(&r.id),
                                        lib.select_mode,
                                        mc,
                                        acts,
                                        &mut lib.menu,
                                    );
                                }
                            });
                            ui.add_space(gap);
                        }
                    }
                    LibView::Shelf => {
                        crate::perf::mark("games: shelf");
                        collector_shelf(ui, &pal, w, &games, live.as_ref(), &covers, lib.selected, acts);
                    }
                    LibView::List => {
                        crate::perf::mark("games: list view");
                        for r in &games {
                            let live_start = live.as_ref().filter(|l| l.key == r.key).map(|l| l.start);
                            let mc = merged_counts.get(&r.id).copied().unwrap_or(0);
                            game_list_row(ui, &pal, w, r, live_start, covers.get(&r.id).cloned(), lib.selected == Some(r.id), mc, acts);
                            ui.add_space(6.0);
                        }
                    }
                }
            }
        };

        crate::perf::mark("games: inspector");
        if use_docked_inspector {
            let sel = selected_row.clone().unwrap();
            let merged_children = self.db.merged_children(sel.id);
            let live_start = live.as_ref().filter(|l| l.key == sel.key).map(|l| l.start);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.allocate_ui_with_layout(vec2(content_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(content_w);
                    render_library_body(ui, content_w, &mut self.lib, &mut actions);
                });
                ui.allocate_ui_with_layout(vec2(drawer_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(drawer_w);
                    panel_frame(&pal, 14.0).show(ui, |ui| {
                        inspector_contents(
                            ui,
                            &pal,
                            &fx,
                            &sel,
                            &merged_children,
                            live_start,
                            covers.get(&sel.id).cloned(),
                            total_game_secs,
                            &mut self.lib.inspector_tab,
                            &mut self.lib.rename_buf,
                            &mut self.lib.launch_path_buf,
                            &mut self.lib.launch_args_buf,
                            &mut self.lib.target_hours_buf,
                            &mut self.lib.cover_term,
                            &mut self.lib.note_buf,
                            &mut actions,
                        );
                    });
                });
            });
        } else {
            render_library_body(ui, content_w, &mut self.lib, &mut actions);
        }

        let ctx = ui.ctx().clone();

        if !use_docked_inspector {
            if let Some(sel) = selected_row {
                let merged_children = self.db.merged_children(sel.id);
                let live_start = live.as_ref().filter(|l| l.key == sel.key).map(|l| l.start);
                let screen = ctx.screen_rect();
                let mw = (screen.width() - 32.0).clamp(300.0, 480.0);
                let mh = (screen.height() - 48.0).clamp(340.0, 580.0);
                let mut open = true;
                egui::Window::new(&sel.name)
                    .title_bar(false)
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                    .fixed_size([mw.min((ctx.screen_rect().width() - 32.0).max(260.0)), mh.min((ctx.screen_rect().height() - 80.0).max(180.0))])
                    .frame(panel_frame(&pal, 16.0))
                    .show(&ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            inspector_contents(
                                ui,
                                &pal,
                                &fx,
                                &sel,
                                &merged_children,
                                live_start,
                                covers.get(&sel.id).cloned(),
                                total_game_secs,
                                &mut self.lib.inspector_tab,
                                &mut self.lib.rename_buf,
                                &mut self.lib.launch_path_buf,
                                &mut self.lib.launch_args_buf,
                                &mut self.lib.target_hours_buf,
                                &mut self.lib.cover_term,
                                &mut self.lib.note_buf,
                                &mut actions,
                            );
                        });
                    });
                if !open {
                    self.lib.selected = None;
                }
            }
        }

        drop_overlay(&ctx, &pal, "Games");
        card_menu(&ctx, &pal, &mut self.lib.menu, &all_games, &merged_counts, &mut actions);
        self.show_merge_modal(&ctx, &pal, &self.rows.clone(), &mut actions);
        self.show_merge_manager(&ctx, &pal, &mut actions);
        self.show_art_gallery(&ctx, &pal, &mut actions);
        self.apply_actions(&ctx, actions);
    }

    // -------------------------------------------------------- Apps Page (with Focus Analytics Strip)

    pub(crate) fn page_apps(&mut self, ui: &mut Ui) {
        self.process_jobs(ui.ctx());
        let th = self.theme.clone();
        let pal = Pal::from_theme(&th);
        let mut actions = Vec::new();

        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.lib.show_merge_manager {
                self.lib.show_merge_manager = false;
            } else if self.lib.merge_source.is_some() {
                self.lib.merge_source = None;
                self.lib.merge_target = None;
            }
        }

        let tag_filter_id = Id::new("lib_app_tag_filter");
        let mut tag_filter: u8 = ui.ctx().data(|d| d.get_temp(tag_filter_id)).unwrap_or(0);

        let merged_counts = self.db.merged_count_map();
        let total_merged: usize = merged_counts.values().sum();

        let q = self.lib.search.trim().to_lowercase();
        let base_apps: Vec<AppRow> = self
            .rows
            .iter()
            .filter(|r| r.category != "game")
            .filter(|r| self.lib.show_system || !detect::is_system_exe(&r.exe))
            .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.exe.to_lowercase().contains(&q))
            .cloned()
            .collect();

        let total_secs: i64 = base_apps.iter().map(|r| r.seconds).sum();
        let focus_secs: i64 = base_apps.iter().filter(|r| r.tag == "focus").map(|r| r.seconds).sum();
        let distract_secs: i64 = base_apps.iter().filter(|r| r.tag == "distraction").map(|r| r.seconds).sum();
        let untagged_secs: i64 = (total_secs - focus_secs - distract_secs).max(0);
        let tagged_total = focus_secs + distract_secs;

        let mut apps: Vec<AppRow> = base_apps
            .iter()
            .filter(|r| match tag_filter {
                1 => r.tag == "focus",
                2 => r.tag == "distraction",
                3 => r.tag.is_empty(),
                _ => true,
            })
            .cloned()
            .collect();

        if self.lib.app_sort_name {
            apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        } else {
            apps.sort_by(|a, b| b.seconds.cmp(&a.seconds));
        }

        let max_secs = apps.iter().map(|r| r.seconds).max().unwrap_or(1).max(1);
        let avail_w = ui.available_width();
        ui.add_space(10.0);

        panel_frame(&pal, 12.0).show(ui, |ui| {
            let draw_app_opts = |ui: &mut Ui, lib: &mut LibState, acts: &mut Vec<Action>| {
                if total_merged > 0
                    && ui_btn(
                        ui,
                        &pal,
                        &format!("Merged ({total_merged})"),
                        with_alpha(pal.warn, if pal.is_light { 0.12 } else { 0.16 }),
                        pal.warn,
                        with_alpha(pal.warn, 0.5),
                        29.0,
                    )
                {
                    acts.push(Action::OpenMergeManager);
                }
                ui.menu_button("Options", |ui| {
                    if ui.button(if lib.app_sort_name { "Sort by usage" } else { "Sort A-Z" }).clicked() {
                        lib.app_sort_name = !lib.app_sort_name;
                        ui.close_menu();
                    }
                    ui.checkbox(&mut lib.show_system, "Show system processes");
                    ui.separator();
                    if ui.button("Refresh names").clicked() {
                        let list: Vec<(i64, String, String)> = apps
                            .iter()
                            .filter(|r| !r.path.is_empty())
                            .map(|r| (r.id, r.path.clone(), r.exe.clone()))
                            .collect();
                        acts.push(Action::RefreshNames(list));
                        ui.close_menu();
                    }
                });
            };

            if avail_w >= WIDE_TOOLBAR_BP {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Apps").font(pal.fid(20.0)).strong().color(pal.text));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{} | {}", plural(apps.len() as i64, "app"), fmt_dur(total_secs)))
                            .font(pal.fid(11.8))
                            .color(pal.muted),
                    );
                    if tagged_total > 0 {
                        let score = ((focus_secs as f64 / tagged_total as f64) * 100.0).round() as i32;
                        ui.add_space(6.0);
                        pill_pal(ui, &pal, &format!("Focus {score}%"), pal.good);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if btn_primary(ui, &pal, "Add app") {
                            self.browse("app");
                        }
                        ui.add_space(4.0);
                        draw_app_opts(ui, &mut self.lib, &mut actions);
                        ui.add_space(4.0);
                        let sw = (avail_w - 500.0).clamp(130.0, 230.0);
                        search_field(ui, &pal, "apps_search", &mut self.lib.search, "Search apps...", sw);
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Apps").font(pal.fid(19.0)).strong().color(pal.text));
                    if tagged_total > 0 {
                        let score = ((focus_secs as f64 / tagged_total as f64) * 100.0).round() as i32;
                        pill_pal(ui, &pal, &format!("Focus {score}%"), pal.good);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if btn_primary(ui, &pal, "Add app") {
                            self.browse("app");
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    let sw = (avail_w - 200.0).clamp(130.0, 260.0);
                    search_field(ui, &pal, "apps_search", &mut self.lib.search, "Search apps...", sw);
                    draw_app_opts(ui, &mut self.lib, &mut actions);
                });
            }

            // Proportional Focus / Distraction / Untagged Breakdown Bar + Quick Filters
            if total_secs > 0 {
                ui.add_space(10.0);
                let (br, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                let bp = ui.painter();
                bp.rect_filled(br, Rounding::same(4.0), with_alpha(pal.text, 0.06));
                let total_f = total_secs as f32;
                let mut cx = br.left();
                for (secs, col) in [
                    (focus_secs, pal.good),
                    (distract_secs, pal.danger),
                    (untagged_secs, with_alpha(pal.muted, 0.35)),
                ] {
                    if secs > 0 {
                        let w = br.width() * (secs as f32 / total_f);
                        bp.rect_filled(Rect::from_min_size(pos2(cx, br.top()), vec2(w, br.height())), Rounding::same(2.0), col);
                        cx += w;
                    }
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (idx, lbl) in [
                        (0u8, format!("All ({})", base_apps.len())),
                        (1u8, format!("Focus  {}", fmt_dur(focus_secs))),
                        (2u8, format!("Distraction  {}", fmt_dur(distract_secs))),
                        (3u8, format!("Untagged  {}", fmt_dur(untagged_secs))),
                    ] {
                        if filter_tab(ui, &pal, &lbl, tag_filter == idx) {
                            tag_filter = idx;
                        }
                    }
                });
            }
        });

        ui.ctx().data_mut(|d| d.insert_temp(tag_filter_id, tag_filter));
        ui.add_space(12.0);

        if apps.is_empty() {
            panel_frame(&pal, 24.0).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No apps match this view").font(pal.fid(15.0)).strong().color(pal.text));
                    ui.add_space(8.0);
                    if btn_primary(ui, &pal, "Add app executable") {
                        self.browse("app");
                    }
                });
            });
        } else {
            for r in &apps {
                self.ensure_icon(ui.ctx(), r);
                let icon = {
                    let p = media::icon_path(&self.data_dir, r.id);
                    p.exists().then_some(p)
                };
                let expanded = self.lib.expanded_app == Some(r.id);
                let contexts = if expanded { self.db.top_contexts(r.id, 6) } else { Vec::new() };
                let merged_children = if expanded { self.db.merged_children(r.id) } else { Vec::new() };
                let mc = merged_counts.get(&r.id).copied().unwrap_or(0);
                app_list_row(
                    ui,
                    &pal,
                    avail_w,
                    r,
                    max_secs,
                    total_secs,
                    icon,
                    expanded,
                    &contexts,
                    &merged_children,
                    mc,
                    &mut self.lib.launch_path_buf,
                    &mut self.lib.launch_args_buf,
                    &mut actions,
                );
                ui.add_space(6.0);
            }
        }

        let ctx = ui.ctx().clone();
        drop_overlay(&ctx, &pal, "Apps");
        self.show_merge_modal(&ctx, &pal, &self.rows.clone(), &mut actions);
        self.show_merge_manager(&ctx, &pal, &mut actions);
        self.apply_actions(&ctx, actions);
    }
}