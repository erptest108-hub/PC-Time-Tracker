//! Application shell: grouped navigation, live presence card, command palette,
//! Overview, History heatmap, Insights analytics, Appearance studio, and Settings.
//! The Games and Apps library views live in library.rs.

use chrono::{Datelike, Duration as CDur, Local, NaiveDate};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Margin, Rect,
    RichText, Rounding, Sense, Stroke, Ui,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::db::{AppRow, Db, RecentSession, ALL_FROM, ALL_TO};
use crate::library::{fmt_ts, LibState};
use crate::system::{self, Tray};
use crate::theme::{contrast, lighten, mix, wcag_ratio, with_alpha, Density, SurfaceStyle, Theme, ThemeGroup};
use crate::tracker::{LiveSession, TrackerState};
use crate::widgets::*;

pub const GOOD: Color32 = Color32::from_rgb(74, 222, 128);
pub const WARN: Color32 = Color32::from_rgb(239, 68, 68);

fn ds(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(total.div_euclid(12), (total.rem_euclid(12) + 1) as u32, 1).unwrap_or(d)
}

fn first_of_month(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d)
}

fn fid(th: &Theme, size: f32) -> FontId {
    FontId::proportional((size * th.font_scale).max(8.5))
}

// ---------------------------------------------------------------- settings

#[derive(Clone, PartialEq)]
pub(crate) struct Cfg {
    pub idle_minutes: u64,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub autostart: bool,
    pub week_monday: bool,
    pub game_limit_min: u64,
    pub total_limit_min: u64,
    pub limit_popup: bool,
}

impl Cfg {
    pub(crate) fn load(db: &Db) -> Cfg {
        let b = |k: &str, d: bool| db.get_setting(k).map(|v| v == "1").unwrap_or(d);
        let n = |k: &str, d: u64| db.get_setting(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Cfg {
            idle_minutes: n("idle_minutes", 5),
            close_to_tray: b("close_to_tray", true),
            start_minimized: b("start_minimized", true),
            autostart: system::autostart_enabled(),
            week_monday: b("week_monday", true),
            game_limit_min: n("game_limit_min", 0),
            total_limit_min: n("total_limit_min", 0),
            limit_popup: b("limit_popup", true),
        }
    }

    fn save(&self, db: &Db) {
        let f = |b: bool| if b { "1" } else { "0" };
        let _ = db.set_setting("idle_minutes", &self.idle_minutes.to_string());
        let _ = db.set_setting("close_to_tray", f(self.close_to_tray));
        let _ = db.set_setting("start_minimized", f(self.start_minimized));
        let _ = db.set_setting("week_monday", f(self.week_monday));
        let _ = db.set_setting("game_limit_min", &self.game_limit_min.to_string());
        let _ = db.set_setting("total_limit_min", &self.total_limit_min.to_string());
        let _ = db.set_setting("limit_popup", f(self.limit_popup));
    }

    pub(crate) fn push_to_tracker(&self, st: &TrackerState) {
        st.idle_threshold_secs.store(self.idle_minutes * 60, Ordering::Relaxed);
        st.game_limit_secs.store(self.game_limit_min * 60, Ordering::Relaxed);
        st.total_limit_secs.store(self.total_limit_min * 60, Ordering::Relaxed);
        st.limit_popup.store(self.limit_popup, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------- enums

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Tab {
    Overview,
    Games,
    Apps,
    Social,
    Chat,
    History,
    Insights,
    Appearance,
    Overlay,
    Settings,
}

impl Tab {
    const MAIN: [Tab; 5] = [Tab::Overview, Tab::Games, Tab::Apps, Tab::Social, Tab::Chat];
    const ANALYTICS: [Tab; 2] = [Tab::History, Tab::Insights];
    const SYSTEM: [Tab; 3] = [Tab::Appearance, Tab::Overlay, Tab::Settings];

    fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Games => "Games",
            Tab::Apps => "Apps",
            Tab::Social => "Friends",
            Tab::Chat => "Chat",
            Tab::History => "History",
            Tab::Insights => "Insights",
            Tab::Appearance => "Appearance",
            Tab::Overlay => "Overlay",
            Tab::Settings => "Settings",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Tab::Overview => "Live activity summary, trends, and daily limits",
            Tab::Games => "Your game library, playtime cards, and launch controls",
            Tab::Apps => "Desktop software usage and categorization",
            Tab::Social => "Online presence, friends, privacy controls, and synced notes",
            Tab::Chat => "Direct messages, group chats, reactions, and shared stats cards",
            Tab::History => "Day-by-day calendar heatmap and session breakdown",
            Tab::Insights => "Habits, streaks, peak hours, and top programs",
            Tab::Appearance => "Presets, surface materials, tokens, and visual effects",
            Tab::Overlay => "In-game HUD style, layout, and positioning",
            Tab::Settings => "Background tracking, limits, ignored apps, and storage",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Overview => Icon::Overview,
            Tab::Games => Icon::Games,
            Tab::Apps => Icon::Apps,
            Tab::Social => Icon::Friends,
            Tab::Chat => Icon::Chat,
            Tab::History => Icon::History,
            Tab::Insights => Icon::Insights,
            Tab::Appearance => Icon::Appearance,
            Tab::Overlay => Icon::Overlay,
            Tab::Settings => Icon::Settings,
        }
    }

    fn has_range(self) -> bool {
        matches!(self, Tab::Overview | Tab::Games | Tab::Apps | Tab::Insights)
    }
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Range {
    Today,
    Week,
    Month,
    Quarter,
    Year,
    All,
}

impl Range {
    const ITEMS: [(Range, &'static str); 6] = [
        (Range::Today, "1D"),
        (Range::Week, "7D"),
        (Range::Month, "30D"),
        (Range::Quarter, "90D"),
        (Range::Year, "1Y"),
        (Range::All, "All"),
    ];

    fn label(self) -> &'static str {
        match self {
            Range::Today => "Today",
            Range::Week => "7 days",
            Range::Month => "30 days",
            Range::Quarter => "90 days",
            Range::Year => "1 year",
            Range::All => "All time",
        }
    }

    fn days_back(self) -> Option<i64> {
        match self {
            Range::Today => Some(1),
            Range::Week => Some(7),
            Range::Month => Some(30),
            Range::Quarter => Some(90),
            Range::Year => Some(365),
            Range::All => None,
        }
    }

    fn bounds(self) -> (String, String) {
        let today = Local::now().date_naive();
        match self.days_back() {
            Some(n) => (ds(today - CDur::days(n - 1)), ds(today)),
            None => (ALL_FROM.to_string(), ds(today)),
        }
    }

    fn prev_bounds(self) -> Option<(String, String)> {
        let n = self.days_back()?;
        let today = Local::now().date_naive();
        Some((ds(today - CDur::days(2 * n - 1)), ds(today - CDur::days(n))))
    }

    fn chart_days(self) -> i64 {
        match self {
            Range::Today | Range::Week => 7,
            Range::Month => 30,
            _ => 90,
        }
    }
}

// ---------------------------------------------------------------- app state

pub struct App {
    pub(crate) db: Db,
    pub(crate) state: Arc<TrackerState>,
    pub(crate) data_dir: PathBuf,
    pub(crate) theme: Theme,
    pub(crate) cfg: Cfg,
    pub(crate) tray: Option<Tray>,

    pub(crate) tab: Tab,
    pub(crate) range: Range,
    pub(crate) rows: Vec<AppRow>,
    pub(crate) recent: Vec<RecentSession>,
    pub(crate) live: Option<LiveSession>,
    pub(crate) prev_total: Option<i64>,
    pub(crate) days: HashMap<String, (i64, i64)>,
    pub(crate) hourly: [i64; 24],
    pub(crate) ignored: Vec<AppRow>,
    pub(crate) lib: LibState,

    pub(crate) cal_month: NaiveDate,
    pub(crate) selected: NaiveDate,
    pub(crate) day_rows: Vec<AppRow>,

    pub(crate) renaming: Option<(i64, String)>,
    pub(crate) confirm_erase: bool,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) last_refresh: Instant,
}

impl App {
    pub fn new(db: Db, state: Arc<TrackerState>, data_dir: PathBuf, theme: Theme, cfg: Cfg, tray: Option<Tray>) -> Self {
        let today = Local::now().date_naive();
        let mut app = App {
            db,
            state,
            data_dir,
            theme,
            cfg,
            tray,
            tab: Tab::Overview,
            range: Range::Week,
            rows: Vec::new(),
            recent: Vec::new(),
            live: None,
            prev_total: None,
            days: HashMap::new(),
            hourly: [0; 24],
            ignored: Vec::new(),
            lib: LibState::default(),
            cal_month: first_of_month(today),
            selected: today,
            day_rows: Vec::new(),
            renaming: None,
            confirm_erase: false,
            toast: None,
            last_refresh: Instant::now(),
        };
        app.refresh();
        app
    }

    pub(crate) fn refresh(&mut self) {
        let (f, t) = self.range.bounds();
        self.rows = self.db.list_usage(&f, &t).unwrap_or_default();
        self.prev_total = self.range.prev_bounds().map(|(pf, pt)| self.db.total_seconds(&pf, &pt));
        self.hourly = self.db.hourly(&f, &t);
        self.days = self
            .db
            .daily_totals(ALL_FROM, ALL_TO)
            .unwrap_or_default()
            .into_iter()
            .map(|(d, g, a)| (d, (g, a)))
            .collect();
        self.day_rows = self
            .db
            .list_usage(&ds(self.selected), &ds(self.selected))
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.seconds > 0)
            .collect();
        self.ignored = self.db.list_ignored().unwrap_or_default();
        self.recent = self.db.recent_sessions(12).unwrap_or_default();
        self.live = self.state.live.lock().ok().and_then(|l| l.clone());
        self.last_refresh = Instant::now();
    }

    pub(crate) fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn select_day(&mut self, d: NaiveDate) {
        self.selected = d;
        self.cal_month = first_of_month(d);
        self.refresh();
    }

    fn day_total(&self, d: NaiveDate) -> (i64, i64) {
        self.days.get(&ds(d)).copied().unwrap_or((0, 0))
    }

    fn jump_to_row(&mut self, id: i64, is_game: bool) {
        if is_game {
            self.tab = Tab::Games;
            self.select_game(id);
        } else {
            self.tab = Tab::Apps;
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        if files.is_empty() {
            return;
        }
        let cat = if self.tab == Tab::Apps { "app" } else { "game" };
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.path).collect();
        self.add_paths(paths, cat);
    }

    fn open_quick_switcher(ctx: &egui::Context) {
        let open_id = Id::new("quick_switcher_open");
        let q_id = Id::new("quick_switcher_query");
        ctx.data_mut(|d| {
            d.insert_temp(open_id, true);
            d.insert_temp(q_id, String::new());
        });
    }

    // ------------------------------------------------------------ sidebar & header

    fn sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();
        let has_backdrop = crate::fx::has_custom_backdrop(&self.lib.fx);
        let side_fill = crate::ui_kit::rail_fill(&th, has_backdrop);
        let mut next_tab: Option<Tab> = None;

        egui::SidePanel::left("nav")
            .exact_width(if ctx.screen_rect().width() < 1040.0 { 204.0 } else { 228.0 })
            .resizable(false)
            .frame(egui::Frame::none().fill(side_fill).inner_margin(Margin::symmetric(12.0, 11.0)))
            .show(ctx, |ui| {
                // Brand mark
                let time = ui.input(|i| i.time) as f32;
                ui.horizontal(|ui| {
                    let (logo_rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    crate::media::paint_app_logo(
                        ui.painter(),
                        logo_rect.center(),
                        15.5,
                        th.accent,
                        th.game,
                        time,
                        self.lib.fx.animate && !th.reduce_motion,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("PC Time").font(fid(&th, 15.5)).strong().color(th.text));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Tracker").font(fid(&th, 11.5)).color(th.muted));
                            badge_pill(ui, &th, "PRO", th.accent_alt);
                        });
                    });
                });
                ui.add_space(8.0);

                // Quick Jump pill (Ctrl+K)
                let (sr, sresp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                let sresp = sresp.on_hover_cursor(CursorIcon::PointingHand);
                let sfill = if sresp.hovered() { th.hover_fill() } else { th.cell() };
                let sborder = if sresp.hovered() { th.border_strong() } else { th.border() };
                let sp = ui.painter();
                sp.rect_filled(sr, Rounding::same(th.control_rounding()), sfill);
                sp.rect_stroke(sr, Rounding::same(th.control_rounding()), Stroke::new(1.0_f32, sborder));
                paint_icon(sp, pos2(sr.left() + 14.0, sr.center().y), 13.5, Icon::Search, th.muted, 1.5);
                sp.text(pos2(sr.left() + 28.0, sr.center().y), Align2::LEFT_CENTER, "Quick Jump...", fid(&th, 12.0), th.muted);
                let kgal = sp.layout_no_wrap("Ctrl+K".to_string(), fid(&th, 9.5), th.muted);
                let kr = Rect::from_min_size(pos2(sr.right() - kgal.size().x - 16.0, sr.center().y - 9.0), vec2(kgal.size().x + 10.0, 18.0));
                sp.rect_filled(kr, Rounding::same(4.0), th.elevated());
                sp.rect_stroke(kr, Rounding::same(4.0), Stroke::new(1.0_f32, th.border()));
                sp.galley(kr.center() - kgal.size() * 0.5, kgal, th.muted);
                if sresp.clicked() {
                    Self::open_quick_switcher(ctx);
                }
                ui.add_space(9.0);

                // Grouped navigation (scrolls gracefully on short viewports so footer card never clips)
                let footer_h_id = Id::new("sidebar_footer_h_v2");
                let est_footer_h = ctx.data(|d| d.get_temp::<f32>(footer_h_id)).unwrap_or(122.0);
                let footer_reserve = est_footer_h + 14.0;
                let nav_max_h = (ui.available_height() - footer_reserve).max(96.0);
                egui::ScrollArea::vertical()
                    .id_salt("sidebar_nav_scroll")
                    .max_height(nav_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let groups: [(&str, &[Tab]); 3] = [
                            ("LIBRARY", &Tab::MAIN),
                            ("ANALYTICS", &Tab::ANALYTICS),
                            ("WORKSPACE", &Tab::SYSTEM),
                        ];
                        let mut idx = 0usize;
                        ui.spacing_mut().item_spacing.y = 1.5;
                        for (heading, items) in groups {
                            ui.horizontal(|ui| {
                                ui.add_space(10.0);
                                ui.label(RichText::new(heading).font(fid(&th, 10.0)).strong().color(with_alpha(th.muted, 0.78)));
                            });
                            ui.add_space(2.0);
                            for &tab in items {
                                let count = match tab {
                                    Tab::Games => Some(self.rows.iter().filter(|r| r.category == "game" && r.seconds > 0).count()),
                                    Tab::Apps => Some(self.rows.iter().filter(|r| r.category == "app" && r.seconds > 0).count()),
                                    Tab::Chat => { let n = crate::chat::unread_total(); if n > 0 { Some(n as usize) } else { None } },
                                    _ => None,
                                };
                                if sidebar_nav_item(ui, &th, idx, tab, self.tab == tab, count) {
                                    next_tab = Some(tab);
                                }
                                idx += 1;
                            }
                            ui.add_space(3.0);
                        }
                    });


                // Bottom profile & live presence card (top_down + measured spacer = zero vertical stretch!)
                let top_gap = (ui.available_height() - est_footer_h - 6.0).max(6.0);
                ui.add_space(top_gap);
                let footer_resp = ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    let paused = self.state.paused.load(Ordering::Relaxed);
                    let live_row = self.live.as_ref().and_then(|l| self.rows.iter().find(|r| r.key == l.key)).cloned();
                    let (g, a) = self.day_total(Local::now().date_naive());
                    let fx = &self.lib.fx;
                    let online_id = crate::social::sidebar_identity();

                    card_styled(ui, &th, 8.0, if live_row.is_some() && !paused { Some(th.success()) } else { None }, false, |ui| {
                        ui.horizontal(|ui| {
                            let (av_rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                            let center = av_rect.center();
                            let av_bg = online_id.as_ref().map(|(_, _, c)| *c).unwrap_or_else(|| mix(th.accent, th.card, 0.25));
                            ui.painter().circle_filled(center, 13.5, av_bg);
                            match fx.avatar_ring {
                                crate::fx::AvatarRing::None => {}
                                crate::fx::AvatarRing::Nitro => { ui.painter().circle_stroke(center, 15.0, Stroke::new(1.8_f32, Color32::from_rgb(168, 85, 247))); }
                                crate::fx::AvatarRing::Cyber => { ui.painter().circle_stroke(center, 15.0, Stroke::new(1.8_f32, Color32::from_rgb(56, 189, 248))); }
                                crate::fx::AvatarRing::Gold => { ui.painter().circle_stroke(center, 15.0, Stroke::new(1.8_f32, Color32::GOLD)); }
                            }
                            ui.painter().text(
                                center,
                                Align2::CENTER_CENTER,
                                crate::library::initials(online_id.as_ref().map(|(n, _, _)| n.as_str()).unwrap_or(&fx.profile_name)),
                                fid(&th, 10.5),
                                contrast(av_bg),
                            );
                            let badge_pos = av_rect.right_bottom() - vec2(4.0, 4.0);
                            ui.painter().circle_filled(badge_pos, 5.2, th.card);
                            let status_col = if paused { th.warning() } else { fx.user_status.color() };
                            ui.painter().circle_filled(badge_pos, 3.8, status_col);

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.5;
                                let disp_name = online_id.as_ref().map(|(n, _, _)| n.as_str()).unwrap_or(&fx.profile_name);
                                ui.horizontal(|ui| {
                                    let share_info = crate::social::sidebar_sharing_status();
                                    let pill_reserve = if share_info.is_some() { 58.0 } else { 0.0 };
                                    ui.allocate_ui(vec2((ui.available_width() - pill_reserve).max(40.0), 16.0), |ui| {
                                        ui.add(egui::Label::new(RichText::new(disp_name).font(fid(&th, 12.5)).strong().color(th.text)).truncate());
                                    });
                                    if let Some((sharing_on, s_label, s_col)) = share_info {
                                        let short_lbl = if sharing_on {
                                            "Live"
                                        } else if s_label.to_ascii_uppercase().contains("PAUSE") {
                                            "Paused"
                                        } else {
                                            "Hidden"
                                        };
                                        let pill_fg = if th.is_light() { mix(s_col, Color32::BLACK, 0.35) } else { mix(s_col, Color32::WHITE, 0.40) };
                                        let (pr, presp) = ui.allocate_exact_size(vec2(52.0, 16.0), Sense::click());
                                        let presp = presp.on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(format!("Sharing: {s_label} (click to open privacy)"));
                                        ui.painter().rect_filled(pr, Rounding::same(99.0), with_alpha(s_col, if presp.hovered() { 0.24 } else { 0.14 }));
                                        ui.painter().rect_stroke(pr, Rounding::same(99.0), Stroke::new(1.0_f32, with_alpha(s_col, if presp.hovered() { 0.65 } else { 0.38 })));
                                        ui.painter().circle_filled(pos2(pr.left() + 8.0, pr.center().y), 2.6, s_col);
                                        ui.painter().text(pos2(pr.left() + 14.0, pr.center().y), Align2::LEFT_CENTER, short_lbl, fid(&th, 9.2), pill_fg);
                                        if presp.clicked() {
                                            next_tab = Some(Tab::Social);
                                        }
                                    }
                                });
                                let (sub, sub_col) = if paused {
                                    ("Tracking paused".to_string(), th.warning())
                                } else if let Some(ref r) = live_row {
                                    (format!("Active: {}", r.name), th.success())
                                } else if !fx.custom_status.trim().is_empty() {
                                    (fx.custom_status.clone(), th.muted)
                                } else if let Some((_, ref handle, _)) = online_id {
                                    (handle.clone(), th.muted)
                                } else {
                                    (fx.user_status.label().to_string(), th.muted)
                                };
                                ui.add(egui::Label::new(RichText::new(sub).font(fid(&th, 10.5)).color(sub_col)).truncate());
                            });
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Today").font(fid(&th, 11.0)).color(th.muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(fmt_dur(g + a)).font(fid(&th, 11.5)).strong().color(th.text));
                            });
                        });
                        if self.cfg.total_limit_min > 0 {
                            ui.add_space(2.0);
                            let lim = (self.cfg.total_limit_min * 60) as f32;
                            let frac = ((g + a) as f32 / lim).clamp(0.0, 1.0);
                            let c0 = if frac >= 1.0 { th.danger() } else { th.accent };
                            let c1 = if frac >= 1.0 { th.warning() } else { th.accent_alt };
                            bar_gradient(ui, &th, frac, c0, c1, ui.available_width(), 5.0);
                        }
                        ui.add_space(6.0);
                        let lbl = if paused { "Resume Tracking" } else { "Pause Tracking" };
                        let ic = if paused { Icon::Play } else { Icon::Pause };
                        let (br, bresp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                        let bresp = bresp.on_hover_cursor(CursorIcon::PointingHand);
                        let bfill = if paused {
                            with_alpha(th.warning(), if bresp.hovered() { 0.28 } else { 0.18 })
                        } else if bresp.hovered() {
                            th.hover_fill()
                        } else {
                            th.cell()
                        };
                        let bborder = if paused {
                            with_alpha(th.warning(), 0.65)
                        } else if bresp.hovered() {
                            th.border_strong()
                        } else {
                            th.border()
                        };
                        let bfg = if paused {
                            if th.is_light() { mix(th.warning(), Color32::BLACK, 0.35) } else { mix(th.warning(), Color32::WHITE, 0.35) }
                        } else {
                            th.text
                        };
                        let bp = ui.painter();
                        bp.rect_filled(br, Rounding::same(th.control_rounding()), bfill);
                        bp.rect_stroke(br, Rounding::same(th.control_rounding()), Stroke::new(1.0_f32, bborder));
                        let gal = bp.layout_no_wrap(lbl.to_string(), fid(&th, 11.5), bfg);
                        let total_w = 18.0 + gal.size().x;
                        let sx = br.center().x - total_w * 0.5;
                        paint_icon(bp, pos2(sx + 6.0, br.center().y), 12.5, ic, bfg, 1.7);
                        bp.galley(pos2(sx + 18.0, br.center().y - gal.size().y * 0.5), gal, bfg);
                        if bresp.clicked() {
                            self.state.paused.store(!paused, Ordering::Relaxed);
                        }
                    });
                });
                let measured_fh = footer_resp.response.rect.height().clamp(72.0, 260.0);
                if (measured_fh - est_footer_h).abs() > 1.0 {
                    ctx.data_mut(|d| d.insert_temp(footer_h_id, measured_fh));
                    ctx.request_repaint();
                }

                // Crisp vertical hairline divider separating sidebar from workspace.
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [pos2(r.right() + 12.0, r.top() - 11.0), pos2(r.right() + 12.0, r.bottom() + 11.0)],
                    Stroke::new(1.0_f32, with_alpha(th.border(), 0.9)),
                );
            });

        if let Some(tab) = next_tab {
            self.tab = tab;
            self.refresh();
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let stack_range = self.tab.has_range() && ui.available_width() < 640.0;
        let render_title = |ui: &mut Ui, th: &Theme, tab: Tab, paused: bool, is_live: bool| {
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tab.title()).font(fid(th, 25.0)).strong().color(th.text));
                    if paused {
                        badge_pill(ui, th, "PAUSED", th.warning());
                    } else if is_live {
                        live_dot(ui, th, th.success(), 3.8, true);
                        badge_pill(ui, th, "LIVE", th.success());
                    }
                });
                ui.label(RichText::new(tab.subtitle()).font(fid(th, 12.0)).color(th.muted));
            });
        };
        let paused = self.state.paused.load(Ordering::Relaxed);
        let is_live = self.live.is_some();

        if stack_range {
            render_title(ui, &th, self.tab, paused, is_live);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if let Some(r) = segmented_control(ui, &th, "global_range", &Range::ITEMS, self.range) {
                    self.range = r;
                    self.refresh();
                }
            });
        } else {
            ui.horizontal(|ui| {
                render_title(ui, &th, self.tab, paused, is_live);
                if self.tab.has_range() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(r) = segmented_control(ui, &th, "global_range", &Range::ITEMS, self.range) {
                            self.range = r;
                            self.refresh();
                        }
                    });
                }
            });
        }
        ui.add_space(th.gap());
    }

    // ------------------------------------------------------------ overview

    fn chart_series(&self) -> Vec<(NaiveDate, i64, i64)> {
        let today = Local::now().date_naive();
        (0..self.range.chart_days())
            .rev()
            .map(|i| {
                let d = today - CDur::days(i);
                let (g, a) = self.day_total(d);
                (d, g, a)
            })
            .collect()
    }

    fn goals_card(&self, ui: &mut Ui, th: &Theme) {
        let (g, a) = self.day_total(Local::now().date_naive());
        let goals = [
            ("Games today", g, self.cfg.game_limit_min * 60, th.game, lighten(th.game, 0.2)),
            ("Screen time today", g + a, self.cfg.total_limit_min * 60, th.accent, th.accent_alt),
        ];
        if goals.iter().all(|x| x.2 == 0) {
            return;
        }
        card(ui, th, |ui| {
            section_header(ui, th, "Daily limits", "Soft targets to keep your sessions balanced");
            ui.add_space(6.0);
            for (name, used, limit, c0, c1) in goals {
                if limit == 0 {
                    continue;
                }
                let frac = used as f32 / limit as f32;
                let over = frac >= 1.0;
                ui.horizontal(|ui| {
                    ui.add_sized([155.0, 20.0], egui::Label::new(RichText::new(name).font(fid(th, 12.5)).color(th.muted)));
                    let w = (ui.available_width() - 180.0).max(60.0);
                    let (bc0, bc1) = if over { (th.danger(), th.warning()) } else { (c0, c1) };
                    bar_gradient(ui, th, frac, bc0, bc1, w, 11.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let txt = format!("{} / {}", fmt_dur(used), fmt_dur(limit as i64));
                        ui.label(RichText::new(txt).font(fid(th, 12.0)).strong().color(if over { th.danger() } else { th.text }));
                    });
                });
            }
        });
        ui.add_space(th.gap());
    }

    fn page_overview(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let games: i64 = self.rows.iter().filter(|r| r.category == "game").map(|r| r.seconds).sum();
        let apps: i64 = self.rows.iter().filter(|r| r.category == "app").map(|r| r.seconds).sum();
        let total = games + apps;

        crate::perf::mark("overview: goals");
        self.goals_card(ui, &th);

        crate::perf::mark("overview: series");
        let series = self.chart_series();
        let total_spark: Vec<f32> = series.iter().map(|(_, g, a)| (g + a) as f32).collect();
        let game_spark: Vec<f32> = series.iter().map(|(_, g, _)| *g as f32).collect();
        let app_spark: Vec<f32> = series.iter().map(|(_, _, a)| *a as f32).collect();

        let delta = self.prev_total.filter(|p| *p > 0).map(|p| {
            let pct = (total - p) as f32 / p as f32 * 100.0;
            if pct >= 0.0 {
                (format!("+{pct:.0}% vs prev"), th.warning())
            } else {
                (format!("{pct:.0}% vs prev"), th.success())
            }
        });
        let g_sub = format!("{} of total", fmt_pct(games, total));
        let a_sub = format!("{} of total", fmt_pct(apps, total));

        ui.columns(3, |c| {
            let d = delta.as_ref().map(|(t, col)| (t.as_str(), *col));
            kpi_card(&mut c[0], &th, "Total Screen Time", &fmt_dur(total), th.accent, Icon::Clock, d, &total_spark);
            kpi_card(&mut c[1], &th, "Games", &fmt_dur(games), th.game, Icon::Games, Some((&g_sub, th.game)), &game_spark);
            kpi_card(&mut c[2], &th, "Apps", &fmt_dur(apps), th.app, Icon::Apps, Some((&a_sub, th.app)), &app_spark);
        });
        ui.add_space(th.gap());

        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &th, &format!("Activity — last {} days", series.len()), "");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    legend_dot(ui, th.app, "Apps".into(), &th);
                    legend_dot(ui, th.game, "Games".into(), &th);
                });
            });
            ui.add_space(4.0);
            crate::perf::mark("overview: day chart");
            day_chart(ui, &th, &series, 185.0);
        });
        ui.add_space(th.gap());

        let rows = self.rows.clone();
        let live_key = self.live.as_ref().map(|l| l.key.clone());
        let mut clicked: Option<(i64, bool)> = None;
        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_header(ui, &th, &format!("Top activities ({})", self.range.label()), "Click any row to open it");
                ui.add_space(6.0);
                crate::perf::mark("overview: top activities");
                if let Some(hit) = self.activity_list(ui, &th, &rows, 8, live_key.as_deref()) {
                    clicked = Some(hit);
                }
            });
            card(&mut c[1], &th, |ui| {
                section_header(ui, &th, "Games vs apps split", "Proportion of total tracked time");
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    crate::perf::mark("overview: donut");
                    donut(ui, &th, games, apps, 158.0);
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(16.0);
                        legend_dot(ui, th.game, format!("Games  {}", fmt_dur(games)), &th);
                        ui.label(RichText::new(format!("{} share", fmt_pct(games, total))).font(fid(&th, 11.0)).color(th.muted));
                        ui.add_space(10.0);
                        legend_dot(ui, th.app, format!("Apps  {}", fmt_dur(apps)), &th);
                        ui.label(RichText::new(format!("{} share", fmt_pct(apps, total))).font(fid(&th, 11.0)).color(th.muted));
                    });
                });
            });
        });
        ui.add_space(th.gap());

        card(ui, &th, |ui| {
            crate::perf::mark("overview: recent");
            section_header(ui, &th, "Recent sessions", "Latest recorded launches and durations");
            ui.add_space(6.0);
            if self.recent.is_empty() {
                empty_state(ui, &th, Icon::Clock, "No sessions recorded yet", "Launch any game or desktop app and it will show up here.");
            } else {
                for s in &self.recent {
                    let is_game = s.category == "game";
                    let col = if is_game { th.game } else { th.app };
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, col);
                        ui.add_sized([220.0, 22.0], egui::Label::new(RichText::new(&s.name).font(fid(&th, 12.5)).color(th.text)).truncate());
                        badge_pill(ui, &th, if is_game { "GAME" } else { "APP" }, col);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_sized([74.0, 20.0], egui::Label::new(RichText::new(fmt_dur((s.end - s.start).max(0))).font(fid(&th, 12.0)).strong().color(th.text)));
                            ui.label(RichText::new(fmt_ts(s.start)).font(fid(&th, 11.5)).color(th.muted));
                        });
                    });
                }
            }
        });

        if let Some((id, is_game)) = clicked {
            self.jump_to_row(id, is_game);
        }
    }

    // ------------------------------------------------------------ history

    fn page_history(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let today = Local::now().date_naive();
        let mut goto: Option<NaiveDate> = None;
        let mut pick: Option<NaiveDate> = None;
        let mut clicked_row: Option<(i64, bool)> = None;

        ui.horizontal(|ui| {
            if icon_button(ui, &th, Some(Icon::ChevronLeft), "Prev", false) {
                goto = Some(add_months(self.cal_month, -1));
            }
            ui.add_space(4.0);
            ui.label(RichText::new(self.cal_month.format("%B %Y").to_string()).font(fid(&th, 19.0)).strong().color(th.text));
            ui.add_space(4.0);
            if icon_button(ui, &th, Some(Icon::ChevronRight), "Next", false) {
                goto = Some(add_months(self.cal_month, 1));
            }
            ui.add_space(8.0);
            if secondary_button(ui, &th, "This month") {
                pick = Some(today);
            }
            let first_rec = self.days.keys().min().and_then(|k| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok());
            if let Some(f) = first_rec {
                if secondary_button(ui, &th, "First recorded day") {
                    pick = Some(f);
                }
            }
        });
        ui.add_space(th.gap());

        let first = self.cal_month;
        let dim = (add_months(first, 1) - first).num_days() as u32;
        let month_days: Vec<(NaiveDate, i64)> = (0..dim)
            .map(|i| {
                let d = first + CDur::days(i as i64);
                let (g, a) = self.day_total(d);
                (d, g + a)
            })
            .collect();
        let month_total: i64 = month_days.iter().map(|x| x.1).sum();
        let active = month_days.iter().filter(|x| x.1 > 0).count() as i64;
        let max_day = month_days.iter().map(|x| x.1).max().unwrap_or(0);
        let best_day_lbl = month_days
            .iter()
            .max_by_key(|x| x.1)
            .filter(|x| x.1 > 0)
            .map(|x| x.0.format("%a %d %b").to_string());
        let act_lbl = format!("{active} active day(s)");
        let spark: Vec<f32> = month_days.iter().map(|x| x.1 as f32).collect();

        ui.columns(3, |c| {
            kpi_card(&mut c[0], &th, "Month Total", &fmt_dur(month_total), th.accent, Icon::History, None, &spark);
            kpi_card(
                &mut c[1],
                &th,
                "Active-Day Average",
                &fmt_dur(if active > 0 { month_total / active } else { 0 }),
                th.app,
                Icon::Clock,
                Some((&act_lbl, th.muted)),
                &[],
            );
            let bd = best_day_lbl.as_deref().map(|s| (s, th.game));
            kpi_card(&mut c[2], &th, "Busiest Day", &fmt_dur(max_day), th.game, Icon::Flame, bd, &[]);
        });
        ui.add_space(th.gap());

        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                let offset = (if self.cfg.week_monday {
                    first.weekday().num_days_from_monday()
                } else {
                    first.weekday().num_days_from_sunday()
                }) as usize;
                let names = if self.cfg.week_monday {
                    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                } else {
                    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                };
                let gap = 5.0;
                let cw = ((ui.available_width() - gap * 6.0) / 7.0).floor().max(30.0);
                let ch = (cw * 0.85).max(44.0);
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                ui.horizontal(|ui| {
                    for n in names {
                        ui.add_sized([cw, 16.0], egui::Label::new(RichText::new(n).font(fid(&th, 11.0)).color(th.muted)));
                    }
                });
                let weeks = (offset + dim as usize + 6) / 7;
                for w in 0..weeks {
                    ui.horizontal(|ui| {
                        for col in 0..7 {
                            let idx = w * 7 + col;
                            if idx < offset || idx >= offset + dim as usize {
                                ui.allocate_exact_size(vec2(cw, ch), Sense::hover());
                                continue;
                            }
                            let d = first + CDur::days((idx - offset) as i64);
                            let (g, a) = self.day_total(d);
                            let tot = g + a;
                            let (rect, resp) = ui.allocate_exact_size(vec2(cw, ch), Sense::click());
                            let frac = if max_day > 0 { (tot as f32 / max_day as f32).sqrt() } else { 0.0 };
                            let fill = th.heat_color(frac);
                            let r = Rounding::same((th.rounding * 0.7).max(4.0));
                            let p = ui.painter();
                            p.rect_filled(rect, r, fill);
                            if d == self.selected {
                                p.rect_stroke(rect, r, Stroke::new(2.0_f32, th.text));
                            } else if d == today {
                                p.rect_stroke(rect, r, Stroke::new(1.5_f32, th.accent));
                            } else if resp.hovered() {
                                p.rect_stroke(rect, r, Stroke::new(1.2_f32, th.border_strong()));
                            }
                            let ink = if tot > 0 { contrast(fill) } else { th.text };
                            p.text(rect.left_top() + vec2(7.0, 5.0), Align2::LEFT_TOP, d.day().to_string(), fid(&th, 12.0), ink);
                            if tot > 0 {
                                p.text(rect.center_bottom() - vec2(0.0, 5.0), Align2::CENTER_BOTTOM, fmt_hm(tot), fid(&th, 10.5), ink);
                            }
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!(
                                "{}\nTotal {}  |  Games {}  |  Apps {}",
                                d.format("%A, %d %B %Y"),
                                fmt_dur(tot),
                                fmt_dur(g),
                                fmt_dur(a)
                            ));
                            if resp.clicked() {
                                pick = Some(d);
                            }
                        }
                    });
                }
            });

            card(&mut c[1], &th, |ui| {
                let (g, a) = self.day_total(self.selected);
                section_header(ui, &th, &self.selected.format("%A, %d %B %Y").to_string(), "Selected day breakdown");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(fmt_dur(g + a)).font(fid(&th, 26.0)).strong().color(th.accent));
                    ui.add_space(6.0);
                    badge_pill(ui, &th, &format!("G {}", fmt_dur(g)), th.game);
                    badge_pill(ui, &th, &format!("A {}", fmt_dur(a)), th.app);
                });
                ui.add_space(8.0);
                if self.day_rows.is_empty() {
                    empty_state(ui, &th, Icon::History, "Quiet day", "No activity was recorded on this date.");
                } else if let Some(hit) = self.activity_list(ui, &th, &self.day_rows.clone(), 30, None) {
                    clicked_row = Some(hit);
                }
            });
        });
        ui.add_space(th.gap());

        // Past-year contribution heatmap with legend
        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_header(ui, &th, "Past year at a glance", "Click any square to inspect that day");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("More").font(fid(&th, 10.5)).color(th.muted));
                    for step in (0..=4).rev() {
                        let (sr, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().rect_filled(sr, Rounding::same(2.0), th.heat_color(step as f32 / 4.0));
                    }
                    ui.label(RichText::new("Less").font(fid(&th, 10.5)).color(th.muted));
                });
            });
            ui.add_space(8.0);
            let idx_of = |d: NaiveDate| -> i64 {
                (if self.cfg.week_monday { d.weekday().num_days_from_monday() } else { d.weekday().num_days_from_sunday() }) as i64
            };
            let start = today - CDur::days(idx_of(today) + 52 * 7);
            let cols = 53.0;
            let gap = 2.0;
            let cs = ((ui.available_width() - 4.0) / cols - gap).clamp(7.0, 16.0);
            let (rect, _) = ui.allocate_exact_size(vec2(cols * (cs + gap), 7.0 * (cs + gap) + 16.0), Sense::hover());
            let total_days = (today - start).num_days();
            let maxv = (0..=total_days)
                .map(|i| {
                    let (g, a) = self.day_total(start + CDur::days(i));
                    g + a
                })
                .max()
                .unwrap_or(0)
                .max(1);
            for i in 0..=total_days {
                let d = start + CDur::days(i);
                let col = (i / 7) as f32;
                let row = (i % 7) as f32;
                let cell = Rect::from_min_size(pos2(rect.left() + col * (cs + gap), rect.top() + 16.0 + row * (cs + gap)), vec2(cs, cs));
                let (g, a) = self.day_total(d);
                let tot = g + a;
                let fill = th.heat_color(if tot > 0 { (tot as f32 / maxv as f32).sqrt() } else { 0.0 });
                ui.painter().rect_filled(cell, Rounding::same(2.0), fill);
                if d == self.selected {
                    ui.painter().rect_stroke(cell, Rounding::same(2.0), Stroke::new(1.5_f32, th.text));
                }
                if row == 0.0 && d.day() <= 7 {
                    ui.painter().text(pos2(cell.left(), rect.top()), Align2::LEFT_TOP, d.format("%b").to_string(), fid(&th, 10.0), th.muted);
                }
                let resp = ui.interact(cell, ui.id().with(("hm", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    pick = Some(d);
                }
                resp.on_hover_text(format!("{}: {}", d.format("%a %d %b %Y"), fmt_dur(tot)));
            }
        });

        if let Some(g) = goto {
            self.cal_month = g;
        }
        if let Some(d) = pick {
            self.select_day(d);
        }
        if let Some((id, is_game)) = clicked_row {
            self.jump_to_row(id, is_game);
        }
    }

    // ------------------------------------------------------------ insights

    fn page_insights(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let mut dates: Vec<(NaiveDate, i64)> = self
            .days
            .iter()
            .filter_map(|(k, (g, a))| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok().map(|d| (d, g + a)))
            .filter(|x| x.1 > 0)
            .collect();
        dates.sort();
        let total: i64 = dates.iter().map(|x| x.1).sum();
        let avg = if dates.is_empty() { 0 } else { total / dates.len() as i64 };
        let best = dates.iter().max_by_key(|x| x.1).cloned();

        let (mut longest, mut run, mut prev): (i64, i64, Option<NaiveDate>) = (0, 0, None);
        for (d, _) in &dates {
            run = if prev.map(|p| *d - p == CDur::days(1)).unwrap_or(false) { run + 1 } else { 1 };
            longest = longest.max(run);
            prev = Some(*d);
        }
        let today = Local::now().date_naive();
        let current = match prev {
            Some(p) if today - p <= CDur::days(1) => run,
            _ => 0,
        };
        let game_sessions: i64 = self.rows.iter().filter(|r| r.category == "game").map(|r| r.sessions).sum();

        let days_lbl = format!("{} days recorded", dates.len());
        let sess_lbl = format!("{game_sessions} game sessions");
        let rec_lbl = best.map(|(d, _)| d.format("%d %b %Y").to_string());
        let str_lbl = format!("Longest: {longest}d");
        let streak_val = format!("{current}d");

        ui.columns(4, |c| {
            kpi_card(&mut c[0], &th, "All-Time Tracked", &fmt_dur(total), th.accent, Icon::Zap, Some((&days_lbl, th.muted)), &[]);
            kpi_card(&mut c[1], &th, "Daily Average", &fmt_dur(avg), th.app, Icon::Clock, Some((&sess_lbl, th.app)), &[]);
            kpi_card(&mut c[2], &th, "Record Day", &fmt_dur(best.map(|x| x.1).unwrap_or(0)), th.game, Icon::Target, rec_lbl.as_deref().map(|s| (s, th.game)), &[]);
            kpi_card(&mut c[3], &th, "Current Streak", &streak_val, th.warning(), Icon::Flame, Some((&str_lbl, th.warning())), &[]);
        });
        ui.add_space(th.gap());

        let mut sums = [0i64; 7];
        let mut counts = [0i64; 7];
        for (d, t) in &dates {
            let i = d.weekday().num_days_from_monday() as usize;
            sums[i] += t;
            counts[i] += 1;
        }
        let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let wk: Vec<(String, i64)> = (0..7).map(|i| (names[i].to_string(), if counts[i] > 0 { sums[i] / counts[i] } else { 0 })).collect();
        let hr: Vec<(String, i64)> = (0..24).map(|h| (format!("{h}"), self.hourly[h])).collect();

        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_header(ui, &th, "Average by weekday", "All-time active-day averages");
                ui.add_space(6.0);
                simple_bars(ui, &th, &wk, th.accent, 160.0, 1);
            });
            card(&mut c[1], &th, |ui| {
                section_header(ui, &th, &format!("Busiest hours ({})", self.range.label()), "When you are most active on this PC");
                ui.add_space(6.0);
                simple_bars(ui, &th, &hr, th.game, 160.0, 3);
            });
        });
        ui.add_space(th.gap());

        let rows = self.rows.clone();
        let live_key = self.live.as_ref().map(|l| l.key.clone());
        let mut clicked = None;
        card(ui, &th, |ui| {
            section_header(ui, &th, &format!("Most used ({})", self.range.label()), "Click any item to jump to its page");
            ui.add_space(6.0);
            clicked = self.activity_list(ui, &th, &rows, 10, live_key.as_deref());
        });
        if let Some((id, is_game)) = clicked {
            self.jump_to_row(id, is_game);
        }
    }

    fn activity_list(
        &self,
        ui: &mut Ui,
        th: &Theme,
        rows: &[AppRow],
        limit: usize,
        live_key: Option<&str>,
    ) -> Option<(i64, bool)> {
        let shown: Vec<&AppRow> = rows.iter().filter(|r| r.seconds > 0).take(limit).collect();
        if shown.is_empty() {
            empty_state(ui, th, Icon::Clock, "Nothing recorded yet", "Tracked usage for this range will appear here.");
            return None;
        }
        let max = shown[0].seconds.max(1);
        let mut clicked = None;
        for (i, r) in shown.iter().enumerate() {
            let is_game = r.category == "game";
            let is_live = live_key == Some(r.key.as_str());
            if activity_bar_row(ui, th, i + 1, &r.name, is_game, r.seconds, max, is_live) {
                clicked = Some((r.id, is_game));
            }
        }
        clicked
    }

    // ------------------------------------------------------------ appearance studio

    fn save_theme(&mut self, ctx: &egui::Context) {
        self.theme.apply(ctx);
        let _ = self.db.set_setting("theme", &self.theme.serialize());
    }

    pub(crate) fn page_appearance(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();

        // Preset browser with vibe group filtering & mini UI-mockup swatches
        card(ui, &th, |ui| {
            let group_id = Id::new("preset_group_filter");
            let mut active_group: Option<ThemeGroup> = ctx.data(|d| d.get_temp(group_id)).unwrap_or(None);

            ui.horizontal(|ui| {
                section_header(ui, &th, "Theme library", "20 curated palettes — pick a base, then tune every token below");
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if chip(ui, &th, "All (20)", active_group.is_none()) {
                    active_group = None;
                }
                for g in ThemeGroup::ALL {
                    if chip(ui, &th, g.label(), active_group == Some(g)) {
                        active_group = Some(g);
                    }
                }
            });
            ctx.data_mut(|d| d.insert_temp(group_id, active_group));
            ui.add_space(8.0);

            let mut chosen: Option<Theme> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                for p in Theme::presets() {
                    if let Some(g) = active_group {
                        if Theme::group_of(&p.name) != g {
                            continue;
                        }
                    }
                    let (rect, resp) = ui.allocate_exact_size(vec2(162.0, 86.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let pr = Rounding::same(th.control_rounding().clamp(4.0, 14.0));
                    let selected = th.name == p.name;
                    let pt = ui.painter();

                    if selected && th.glow_strength > 0.1 {
                        pt.rect_stroke(rect.expand(2.0), pr, Stroke::new(2.0_f32, with_alpha(p.accent, 0.42)));
                    }
                    pt.rect_filled(rect, pr, p.bg);
                    // Mini sidebar strip
                    pt.rect_filled(
                        Rect::from_min_size(rect.min, vec2(26.0, rect.height())),
                        Rounding { nw: pr.nw, sw: pr.sw, ne: 0.0, se: 0.0 },
                        p.side,
                    );
                    pt.rect_filled(Rect::from_min_size(rect.min + vec2(6.0, 10.0), vec2(14.0, 5.0)), Rounding::same(2.0), p.accent);
                    pt.rect_filled(Rect::from_min_size(rect.min + vec2(6.0, 20.0), vec2(12.0, 4.0)), Rounding::same(2.0), with_alpha(p.muted, 0.65));
                    pt.rect_filled(Rect::from_min_size(rect.min + vec2(6.0, 28.0), vec2(12.0, 4.0)), Rounding::same(2.0), with_alpha(p.muted, 0.45));
                    // Mini card preview with palette dots & accent bar
                    let cr = Rect::from_min_size(rect.min + vec2(34.0, 9.0), vec2(118.0, 42.0));
                    pt.rect_filled(cr, Rounding::same(6.0), p.card);
                    pt.rect_stroke(cr, Rounding::same(6.0), Stroke::new(1.0_f32, mix(p.card, p.text, 0.12)));
                    for (i, col) in [p.accent, p.accent_alt, p.game, p.app].iter().enumerate() {
                        pt.circle_filled(cr.min + vec2(13.0 + i as f32 * 16.0, 15.0), 5.0, *col);
                    }
                    pt.rect_filled(Rect::from_min_size(cr.min + vec2(8.0, 27.0), vec2(62.0, 5.0)), Rounding::same(2.5), p.accent);
                    pt.rect_filled(Rect::from_min_size(cr.min + vec2(74.0, 27.0), vec2(34.0, 5.0)), Rounding::same(2.5), p.game);

                    pt.text(rect.min + vec2(34.0, 69.0), Align2::LEFT_CENTER, &p.name, fid(&th, 12.5), p.text);
                    if selected {
                        paint_icon(pt, pos2(rect.right() - 14.0, rect.min.y + 69.0), 13.0, Icon::Check, p.accent, 2.0);
                    }
                    pt.rect_stroke(
                        rect,
                        pr,
                        Stroke::new(
                            if selected { 2.0_f32 } else if resp.hovered() { 1.5_f32 } else { 1.0_f32 },
                            if selected { th.accent } else if resp.hovered() { p.accent } else { th.border() },
                        ),
                    );
                    if resp.clicked() {
                        chosen = Some(p);
                    }
                }
            });

            if let Some(p) = chosen {
                self.theme = p;
                self.save_theme(&ctx);
            }
        });
        ui.add_space(th.gap());

        let before = self.theme.clone();
        let mut copied_toast: Option<String> = None;
        ui.columns(2, |c| {
            // Surface, material & layout controls
            card(&mut c[0], &th, |ui| {
                section_header(ui, &th, "Surface & layout", "Control depth, spacing, glass, and motion");
                ui.add_space(8.0);

                ui.label(RichText::new("Card surface style").font(fid(&th, 12.0)).color(th.muted));
                let surface_items: Vec<(SurfaceStyle, &str)> = SurfaceStyle::ALL.iter().map(|&s| (s, s.label())).collect();
                if let Some(s) = segmented_control(ui, &th, "surface_style", &surface_items, self.theme.surface) {
                    self.theme.surface = s;
                }
                ui.add_space(8.0);

                ui.label(RichText::new("Layout density").font(fid(&th, 12.0)).color(th.muted));
                let density_items: Vec<(Density, &str)> = Density::ALL.iter().map(|&d| (d, d.label())).collect();
                if let Some(d) = segmented_control(ui, &th, "layout_density", &density_items, self.theme.effective_density()) {
                    self.theme.set_density(d);
                }
                ui.add_space(10.0);

                ui.add(egui::Slider::new(&mut self.theme.rounding, 0.0..=24.0).text("Corner roundness").suffix(" px"));
                ui.add(egui::Slider::new(&mut self.theme.font_scale, 0.8..=1.4).text("Text scale").step_by(0.02));
                ui.add(egui::Slider::new(&mut self.theme.card_opacity, 0.45..=1.0).text("Card opacity (backdrop)").step_by(0.01));
                ui.add(egui::Slider::new(&mut self.theme.glow_strength, 0.0..=1.0).text("Accent glow").step_by(0.02));
                ui.add(egui::Slider::new(&mut self.theme.border_strength, 0.0..=1.0).text("Border contrast").step_by(0.02));
                ui.add_space(6.0);
                toggle_row(ui, &th, "Reduce motion", "Disable pulsing dots and sliding animations", &mut self.theme.reduce_motion);
            });

            // Color tokens + live WCAG contrast checker
            card(&mut c[1], &th, |ui| {
                let ratio = wcag_ratio(self.theme.text, self.theme.card);
                let muted_ratio = wcag_ratio(self.theme.muted, self.theme.card);
                let accent_ratio = wcag_ratio(contrast(self.theme.accent), self.theme.accent);
                let (grade, grade_col) = if ratio >= 7.0 {
                    (format!("AAA  {ratio:.1}:1"), th.success())
                } else if ratio >= 4.5 {
                    (format!("AA  {ratio:.1}:1"), th.accent_alt)
                } else {
                    (format!("LOW  {ratio:.1}:1"), th.danger())
                };

                ui.horizontal(|ui| {
                    section_header(ui, &th, "Color tokens", "");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let tip = format!(
                            "WCAG 2.1 Contrast\nText on Card: {ratio:.1}:1\nMuted on Card: {muted_ratio:.1}:1\nOn-Accent Text: {accent_ratio:.1}:1"
                        );
                        let resp = ui.scope(|ui| {
                            badge_pill(ui, &th, &grade, grade_col);
                        }).response;
                        resp.on_hover_text(tip);
                    });
                });
                ui.label(RichText::new("Click a swatch to edit or a hex value to copy. Saves automatically.").font(fid(&th, 11.5)).color(th.muted));
                ui.add_space(8.0);

                // Live palette spectrum strip
                let strip_cols = [
                    self.theme.bg,
                    self.theme.side,
                    self.theme.card,
                    self.theme.accent,
                    self.theme.accent_alt,
                    self.theme.game,
                    self.theme.app,
                ];
                let (sr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                let sw = sr.width() / strip_cols.len() as f32;
                let sp = ui.painter();
                for (i, col) in strip_cols.iter().enumerate() {
                    let seg = Rect::from_min_size(
                        pos2(sr.left() + i as f32 * sw, sr.top()),
                        vec2(if i == strip_cols.len() - 1 { sr.right() - (sr.left() + i as f32 * sw) } else { sw + 0.5 }, sr.height()),
                    );
                    let rr = if i == 0 {
                        Rounding { nw: 4.0, sw: 4.0, ne: 0.0, se: 0.0 }
                    } else if i == strip_cols.len() - 1 {
                        Rounding { nw: 0.0, sw: 0.0, ne: 4.0, se: 4.0 }
                    } else {
                        Rounding::ZERO
                    };
                    sp.rect_filled(seg, rr, *col);
                }
                sp.rect_stroke(sr, Rounding::same(4.0), Stroke::new(1.0_f32, with_alpha(th.text, 0.14)));
                ui.add_space(10.0);

                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let wide_surfaces = ui.available_width() >= 420.0 && th.font_scale <= 1.2;

                token_group_label(ui, &th, "SURFACES");
                if wide_surfaces {
                    ui.columns(3, |tc| {
                        if let Some(m) = token_tile(&mut tc[0], &th, "Background", &mut self.theme.bg) { copied_toast = Some(m); }
                        if let Some(m) = token_tile(&mut tc[1], &th, "Sidebar", &mut self.theme.side) { copied_toast = Some(m); }
                        if let Some(m) = token_tile(&mut tc[2], &th, "Cards", &mut self.theme.card) { copied_toast = Some(m); }
                    });
                } else {
                    ui.columns(2, |tc| {
                        if let Some(m) = token_tile(&mut tc[0], &th, "Background", &mut self.theme.bg) { copied_toast = Some(m); }
                        if let Some(m) = token_tile(&mut tc[1], &th, "Sidebar", &mut self.theme.side) { copied_toast = Some(m); }
                    });
                    ui.add_space(4.0);
                    ui.columns(2, |tc| {
                        if let Some(m) = token_tile(&mut tc[0], &th, "Cards", &mut self.theme.card) { copied_toast = Some(m); }
                    });
                }
                ui.add_space(8.0);

                token_group_label(ui, &th, "TYPOGRAPHY");
                ui.columns(2, |tc| {
                    if let Some(m) = token_tile(&mut tc[0], &th, "Text", &mut self.theme.text) { copied_toast = Some(m); }
                    if let Some(m) = token_tile(&mut tc[1], &th, "Muted text", &mut self.theme.muted) { copied_toast = Some(m); }
                });
                ui.add_space(8.0);

                token_group_label(ui, &th, "ACCENTS & CHARTS");
                ui.columns(2, |tc| {
                    if let Some(m) = token_tile(&mut tc[0], &th, "Accent", &mut self.theme.accent) { copied_toast = Some(m); }
                    if let Some(m) = token_tile(&mut tc[1], &th, "Secondary accent", &mut self.theme.accent_alt) { copied_toast = Some(m); }
                });
                ui.add_space(4.0);
                ui.columns(2, |tc| {
                    if let Some(m) = token_tile(&mut tc[0], &th, "Games", &mut self.theme.game) { copied_toast = Some(m); }
                    if let Some(m) = token_tile(&mut tc[1], &th, "Apps", &mut self.theme.app) { copied_toast = Some(m); }
                });

                ui.add_space(10.0);
                let (sep, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().line_segment([sep.left_center(), sep.right_center()], Stroke::new(1.0_f32, with_alpha(th.border(), 0.85)));
                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    if icon_button(ui, &th, Some(Icon::Dice), "Surprise me", false) {
                        let seed = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.subsec_nanos())
                            .unwrap_or(1_234_567);
                        self.theme = self.theme.random_from(seed);
                    }
                    if icon_button(ui, &th, Some(Icon::Reset), "Default (Neon Arcade)", false) {
                        self.theme = Theme::default_theme();
                    }
                    if secondary_button(ui, &th, "Midnight") {
                        if let Some(m) = Theme::by_name("Midnight") {
                            self.theme = m;
                        }
                    }
                });
            });
        });

        if let Some(msg) = copied_toast {
            self.toast(msg);
        }

        let colors_changed = self.theme.bg != before.bg
            || self.theme.side != before.side
            || self.theme.card != before.card
            || self.theme.text != before.text
            || self.theme.muted != before.muted
            || self.theme.accent != before.accent
            || self.theme.accent_alt != before.accent_alt
            || self.theme.game != before.game
            || self.theme.app != before.app;
        if self.theme != before {
            if colors_changed && self.theme.name == before.name {
                self.theme.name = "Custom".to_string();
            }
            self.save_theme(&ctx);
        }
        ui.add_space(th.gap());
    }

    // ------------------------------------------------------------ settings

    fn page_settings(&mut self, ui: &mut Ui) {
        self.page_account(ui);
        let th = self.theme.clone();
        let before = self.cfg.clone();

        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_header(ui, &th, "Background & startup", "Keep tracking smoothly in the system tray");
                ui.add_space(8.0);
                toggle_row(ui, &th, "Close to tray", "Hide the window instead of quitting when you click X", &mut self.cfg.close_to_tray);
                ui.add_space(4.0);
                toggle_row(ui, &th, "Start with Windows", "Launch automatically on sign-in", &mut self.cfg.autostart);
                ui.add_space(4.0);
                ui.add_enabled_ui(self.cfg.autostart, |ui| {
                    toggle_row(ui, &th, "Start minimized", "Begin hidden in the tray on startup", &mut self.cfg.start_minimized);
                });
                if self.tray.is_none() {
                    ui.add_space(6.0);
                    badge_pill(ui, &th, "Tray icon unavailable — window closes normally", th.warning());
                }
            });

            card(&mut c[1], &th, |ui| {
                section_header(ui, &th, "Tracking rules", "Idle timeout, pause switch, and calendar start");
                ui.add_space(8.0);
                let mut paused = self.state.paused.load(Ordering::Relaxed);
                if toggle_row(ui, &th, "Pause tracking", "Temporarily stop recording active windows", &mut paused) {
                    self.state.paused.store(paused, Ordering::Relaxed);
                }
                ui.add_space(4.0);
                toggle_row(ui, &th, "Weeks start on Monday", "Used by the History calendar and year heatmap", &mut self.cfg.week_monday);
                ui.add_space(8.0);
                ui.add(egui::Slider::new(&mut self.cfg.idle_minutes, 1..=60).text("Idle timeout").suffix(" min"));
            });
        });
        ui.add_space(th.gap());

        card(ui, &th, |ui| {
            section_header(ui, &th, "Daily limits", "Set to 0 to disable — warns once per day when exceeded");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut self.cfg.game_limit_min, 0..=720).text("Games per day").suffix(" min"));
                ui.add_space(16.0);
                ui.add(egui::Slider::new(&mut self.cfg.total_limit_min, 0..=1440).text("Total screen time").suffix(" min"));
            });
            ui.add_space(6.0);
            toggle_row(ui, &th, "Pop-up warning", "Show a reminder notification once a daily limit is reached", &mut self.cfg.limit_popup);
        });

        if self.cfg != before {
            self.cfg.save(&self.db);
            self.cfg.push_to_tracker(&self.state);
            let auto_changed = self.cfg.autostart != before.autostart
                || (self.cfg.autostart && self.cfg.start_minimized != before.start_minimized);
            if auto_changed {
                if let Err(e) = system::set_autostart(self.cfg.autostart, self.cfg.start_minimized) {
                    self.toast(format!("Could not change startup entry: {e}"));
                }
            }
        }
        ui.add_space(th.gap());

        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_header(ui, &th, "Ignored programs", "Excluded from tracking and charts");
                ui.add_space(8.0);
                if self.ignored.is_empty() {
                    ui.label(RichText::new("No programs are currently ignored.").font(fid(&th, 12.0)).color(th.muted));
                } else {
                    let mut undo: Option<i64> = None;
                    for r in &self.ignored {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.name).font(fid(&th, 12.5)).color(th.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if secondary_button(ui, &th, "Track again") {
                                    undo = Some(r.id);
                                }
                            });
                        });
                    }
                    if let Some(id) = undo {
                        let _ = self.db.set_ignored(id, false);
                        self.refresh();
                    }
                }
            });

            card(&mut c[1], &th, |ui| {
                section_header(ui, &th, "Local data & storage", "100% offline — nothing ever leaves your PC");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if icon_button(ui, &th, Some(Icon::Folder), "Data folder", false) {
                        system::open_folder(&self.data_dir);
                    }
                    if icon_button(ui, &th, Some(Icon::Download), "Export sync summary", false) {
                        self.export_sync_payload();
                    }
                    if icon_button(ui, &th, Some(Icon::Download), "Export CSV", false) {
                        self.export_csv();
                    }
                    if icon_button(ui, &th, Some(Icon::Zap), "Optimize DB", false) {
                        match self.db.optimize_storage() {
                            Ok(_) => self.toast("Database compacted and optimized"),
                            Err(e) => self.toast(format!("Optimization failed: {e}")),
                        }
                    }
                    if icon_button(ui, &th, Some(Icon::Database), "Back up DB", false) {
                        self.backup();
                    }
                });
            });
        });
        ui.add_space(th.gap());

        card_styled(ui, &th, th.card_pad(), Some(th.danger()), false, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        paint_icon(ui.painter(), ir.center(), 16.0, Icon::Warning, th.danger(), 1.8);
                        ui.label(RichText::new("Danger zone").font(fid(&th, 14.5)).strong().color(th.danger()));
                    });
                    ui.label(RichText::new("Permanently remove all recorded usage history, days, and sessions.").font(fid(&th, 12.0)).color(th.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if danger_button(ui, &th, "Erase all history...") {
                        self.confirm_erase = true;
                    }
                });
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("PC Time Tracker v{}", env!("CARGO_PKG_VERSION"))).font(fid(&th, 11.0)).color(th.muted));
            badge_pill(ui, &th, "Local SQLite", th.accent_alt);
        });
    }

    fn export_csv(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("pc-time-tracker-history.csv")
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        let mut out = String::from("\u{feff}date,program,category,seconds,duration\n");
        for (d, n, c, s) in self.db.export_rows().unwrap_or_default() {
            out.push_str(&format!("{},\"{}\",{},{},{}\n", d, n.replace('"', "\"\""), c, s, fmt_dur(s)));
        }
        match std::fs::write(&path, out) {
            Ok(_) => self.toast("History exported to CSV"),
            Err(e) => self.toast(format!("Export failed: {e}")),
        }
    }

    fn backup(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("usage-backup.db")
            .add_filter("Database", &["db"])
            .save_file()
        else {
            return;
        };
        match self.db.backup_to(&path) {
            Ok(_) => self.toast("Database backup saved"),
            Err(e) => self.toast(format!("Backup failed: {e}")),
        }
    }

    // ------------------------------------------------------------ popups & toast

    fn popups(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();

        if let Some((id, mut name)) = self.renaming.take() {
            let (mut keep, mut save) = (true, false);
            egui::Window::new("Rename entry")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let resp = ui.add(egui::TextEdit::singleline(&mut name).desired_width(290.0));
                    resp.request_focus();
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, &th, "Save name") || enter {
                            save = true;
                            keep = false;
                        }
                        if secondary_button(ui, &th, "Cancel") || esc {
                            keep = false;
                        }
                    });
                });
            if save && !name.trim().is_empty() {
                let _ = self.db.rename_app(id, name.trim());
                self.toast("Entry renamed");
                self.refresh();
            }
            if keep {
                self.renaming = Some((id, name));
            }
        }

        if self.confirm_erase {
            let mut close = false;
            egui::Window::new("Erase all history?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new("This permanently deletes ALL recorded usage, days, programs, and sessions.").color(th.text));
                    ui.label(RichText::new("Tip: use Back up DB first if you want a safety copy.").font(fid(&th, 11.5)).color(th.muted));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if danger_button(ui, &th, "Yes, erase everything") {
                            let _ = self.db.erase_usage();
                            self.toast("All usage history erased");
                            close = true;
                        }
                        if secondary_button(ui, &th, "Cancel") || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    });
                });
            if close {
                self.confirm_erase = false;
                self.refresh();
            }
        }

        let expired = self.toast.as_ref().map(|(_, t)| t.elapsed() >= Duration::from_millis(3800)).unwrap_or(false);
        if expired {
            self.toast = None;
        }
        if let Some((msg, _)) = self.toast.clone() {
            egui::Area::new(Id::new("toast"))
                .order(egui::Order::Foreground)
                .anchor(Align2::RIGHT_BOTTOM, [-22.0, -22.0])
                .show(ctx, |ui| {
                    card_styled(ui, &th, 12.0, Some(th.accent), false, |ui| {
                        ui.set_max_width(360.0);
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            paint_icon(ui.painter(), ir.center(), 14.0, Icon::Check, th.accent, 2.0);
                            ui.label(RichText::new(msg).font(fid(&th, 12.5)).color(th.text));
                        });
                    });
                });
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }
}

// ---------------------------------------------------------------- eframe glue

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_t = Instant::now();
        self.fx_ready();
        self.poll_online_messages();
        {
            let idle_now = self.state.paused.load(Ordering::Relaxed) || self.state.effective_idle_secs() >= self.state.idle_threshold_secs.load(Ordering::Relaxed);
            let act = if idle_now {
                crate::social::LiveActivity { state: "idle", program_name: None, category: None, started_at: None }
            } else if let Some(l) = self.live.as_ref() {
                let (prog, cat) = self.rows.iter().find(|r| r.key == l.key).map(|r| (Some(r.name.clone()), Some(if r.category.eq_ignore_ascii_case("game") { "game" } else { "app" }))).unwrap_or((Some(l.key.clone()), Some("app")));
                let state = if cat == Some("game") { "playing" } else { "using" };
                crate::social::LiveActivity { state, program_name: prog, category: cat, started_at: crate::social::unix_to_rfc3339(l.start) }
            } else {
                crate::social::LiveActivity { state: "idle", program_name: None, category: None, started_at: None }
            };
            crate::social::tick(ctx, &self.db, act);
        crate::chat::tick(ctx);
        }
        crate::perf::mark("update: jobs");
        self.process_jobs(ctx);
        crate::perf::mark("update: auto covers");
        self.ensure_auto_covers(ctx);
        crate::perf::mark("update: overlay");
        crate::overlay::tick(self, ctx);

        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh();
        }
        if let Some(l) = self.live.clone() {
            if let Some(r) = self.rows.iter().find(|r| r.key == l.key).cloned() {
                self.ensure_icon(ctx, &r);
            }
        }
        crate::perf::mark("update: drops");
        self.handle_drops(ctx);

        if ctx.input(|i| i.viewport().close_requested()) && self.cfg.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            system::hide_main_window();
        }

        let paused = self.state.paused.load(Ordering::Relaxed);
        let (g, a) = self.day_total(Local::now().date_naive());
        let tip = if paused {
            "PC Time Tracker - paused".to_string()
        } else {
            format!("PC Time Tracker - today {}", fmt_dur(g + a))
        };
        if let Some(t) = self.tray.as_mut() {
            t.sync(paused, &tip);
        }

        let gaming_throttle = self
            .live
            .as_ref()
            .and_then(|l| self.rows.iter().find(|r| r.key == l.key))
            .map(|r| r.category == "game")
            .unwrap_or(false);

        crate::perf::mark("update: background");
        crate::fx::paint_background(ctx, &self.lib.fx, &self.theme, gaming_throttle);
        let has_backdrop = crate::fx::has_custom_backdrop(&self.lib.fx);
        set_backdrop_flag(ctx, has_backdrop);

        crate::perf::mark("update: sidebar");
        let side_t = Instant::now();
        self.sidebar(ctx);
        crate::perf::slow("sidebar", side_t);
        let th = self.theme.clone();
        let page_t = Instant::now();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(if has_backdrop { Color32::TRANSPARENT } else { th.bg })
                    .inner_margin(Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                crate::perf::mark("page: header");
                self.header(ui);
                if self.tab == Tab::Chat {
                    crate::perf::mark("page: chat");
                    self.page_chat(ui);
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    match self.tab {
                        Tab::Overview => { crate::perf::mark("page: overview"); self.page_overview(ui) }
                        Tab::Games => { crate::perf::mark("page: games"); self.page_games(ui) }
                        Tab::Apps => { crate::perf::mark("page: apps"); self.page_apps(ui) }
                        Tab::Social => { crate::perf::mark("page: social"); self.page_social(ui); if crate::social::take_open_chat() { self.tab = Tab::Chat; } }
            Tab::Chat => { crate::perf::mark("page: chat"); self.page_chat(ui) }
                        Tab::History => { crate::perf::mark("page: history"); self.page_history(ui) }
                        Tab::Insights => { crate::perf::mark("page: insights"); self.page_insights(ui) }
                        Tab::Appearance => {
                            self.page_appearance(ui);
                            self.page_fx(ui);
                        }
                        Tab::Overlay => { crate::perf::mark("page: overlay"); self.page_overlay(ui) }
                        Tab::Settings => { crate::perf::mark("page: settings"); self.page_settings(ui) }
                    }
                    ui.add_space(20.0);
                });
                }
            });

        // Ctrl+K Quick Switcher v2 (Actions + Chats + Games & Apps + Arrow Navigation)
        let quick_open_id = Id::new("quick_switcher_open");
        let quick_q_id = Id::new("quick_switcher_query");
        let quick_sel_id = Id::new("quick_switcher_sel");
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::K)) {
            let open = ctx.data_mut(|d| *d.get_temp_mut_or_default::<bool>(quick_open_id));
            ctx.data_mut(|d| {
                d.insert_temp(quick_open_id, !open);
                if !open {
                    d.insert_temp(quick_q_id, String::new());
                    d.insert_temp(quick_sel_id, 0usize);
                }
            });
        }
        if ctx.data_mut(|d| *d.get_temp_mut_or_default::<bool>(quick_open_id)) {
            enum QkEntry {
                Chat { cid: String, name: String, kind: String },
                Row { id: i64, name: String, is_game: bool, seconds: i64, path: String },
                TogglePause { currently_paused: bool },
                OpenTab { label: &'static str, tab: Tab },
            }

            let mut q = ctx.data_mut(|d| d.get_temp_mut_or_default::<String>(quick_q_id).clone());
            let mut sel = ctx.data_mut(|d| *d.get_temp_mut_or_default::<usize>(quick_sel_id));
            let mut close = false;
            let mut jump: Option<(i64, bool)> = None;
            let mut jump_chat: Option<String> = None;
            let mut jump_tab: Option<Tab> = None;
            let mut toggle_pause = false;
            let mut to_launch: Option<String> = None;

            // Click-outside dimmed backdrop
            egui::Area::new(Id::new("quick_switcher_dim"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos2(0.0, 0.0))
                .show(ctx, |ui| {
                    let sr = ctx.screen_rect();
                    let resp = ui.allocate_rect(sr, Sense::click());
                    ui.painter().rect_filled(sr, Rounding::ZERO, Color32::from_black_alpha(145));
                    if resp.clicked() {
                        close = true;
                    }
                });

            egui::Window::new("Quick Switcher")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_TOP, [0.0, 76.0])
                .fixed_size([528.0_f32.min((ctx.screen_rect().width() - 28.0).max(280.0)), 392.0_f32.min((ctx.screen_rect().height() - 110.0).max(220.0))])
                .frame(
                    egui::Frame::none()
                        .fill(crate::ui_kit::frosted_panel(&th, false, 0.92))
                        .rounding(Rounding::same(14.0))
                        .stroke(crate::ui_kit::hairline(&th))
                        .inner_margin(Margin::same(14.0)),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    let prev_q = q.clone();
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        crate::ui_kit::paint_ui_icon(ui.painter(), ir.center(), 15.0, crate::ui_kit::UiIcon::Search, th.accent);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut q)
                                .frame(false)
                                .desired_width(ui.available_width() - 52.0)
                                .hint_text("Jump to chats, games, apps, or actions..."),
                        );
                        if ui.memory(|m| m.focused().is_none()) || resp.gained_focus() {
                            resp.request_focus();
                        }
                        kbd_pill(ui, &th, "ESC");
                    });
                    if q != prev_q {
                        sel = 0;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    crate::ui_kit::divider(ui, &th);

                    let ql = q.trim().to_lowercase();
                    let cur_paused = self.state.paused.load(Ordering::Relaxed);
                    let mut entries: Vec<QkEntry> = Vec::new();

                    // Quick actions
                    let action_specs: [(&str, Option<Tab>); 5] = [
                        (if cur_paused { "Resume Tracking" } else { "Pause Tracking" }, None),
                        ("Open Chat", Some(Tab::Chat)),
                        ("Open Friends", Some(Tab::Social)),
                        ("Open Games", Some(Tab::Games)),
                        ("Open Settings", Some(Tab::Settings)),
                    ];
                    for (lbl, tab_opt) in action_specs {
                        if ql.is_empty() || lbl.to_lowercase().contains(&ql) || "action".contains(&ql) {
                            match tab_opt {
                                None => entries.push(QkEntry::TogglePause { currently_paused: cur_paused }),
                                Some(tab) => entries.push(QkEntry::OpenTab { label: lbl, tab }),
                            }
                        }
                    }

                    // DMs & Group Chats
                    for (cid, name, kind) in crate::chat::quick_jump_items() {
                        if ql.is_empty() || name.to_lowercase().contains(&ql) || kind.contains(&ql) || "chat".contains(&ql) {
                            entries.push(QkEntry::Chat { cid, name, kind });
                            if entries.len() >= 14 {
                                break;
                            }
                        }
                    }

                    // Games & Apps
                    for r in &self.rows {
                        if ql.is_empty() || r.name.to_lowercase().contains(&ql) || r.exe.to_lowercase().contains(&ql) {
                            entries.push(QkEntry::Row {
                                id: r.id,
                                name: r.name.clone(),
                                is_game: r.category == "game",
                                seconds: r.seconds,
                                path: r.path.clone(),
                            });
                            if entries.len() >= 22 {
                                break;
                            }
                        }
                    }

                    let max_idx = entries.len().saturating_sub(1);
                    if sel > max_idx {
                        sel = max_idx;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) && !entries.is_empty() {
                        sel = (sel + 1) % entries.len();
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) && !entries.is_empty() {
                        sel = if sel == 0 { max_idx } else { sel - 1 };
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some(e) = entries.get(sel) {
                            match e {
                                QkEntry::Chat { cid, .. } => jump_chat = Some(cid.clone()),
                                QkEntry::Row { id, is_game, .. } => jump = Some((*id, *is_game)),
                                QkEntry::TogglePause { .. } => toggle_pause = true,
                                QkEntry::OpenTab { tab, .. } => jump_tab = Some(*tab),
                            }
                            close = true;
                        }
                    }

                    egui::ScrollArea::vertical().id_salt("qk_scroll_v2").show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                        if entries.is_empty() {
                            empty_state(ui, &th, Icon::Search, "No matches", "Try a chat, game, app, or action name.");
                        }
                        for (i, entry) in entries.into_iter().enumerate() {
                            let is_sel = i == sel;
                            let (row_rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let p = ui.painter();
                            let accent_col = match &entry {
                                QkEntry::Chat { .. } => th.accent,
                                QkEntry::Row { is_game, .. } => if *is_game { th.game } else { th.app },
                                QkEntry::TogglePause { currently_paused } => if *currently_paused { th.success() } else { th.warning() },
                                QkEntry::OpenTab { .. } => th.accent_alt,
                            };
                            if resp.hovered() || is_sel {
                                p.rect_filled(row_rect, Rounding::same(8.0), with_alpha(accent_col, if resp.hovered() { 0.22 } else { 0.14 }));
                            }
                            if resp.hovered() {
                                sel = i;
                            }

                            match entry {
                                QkEntry::TogglePause { currently_paused } => {
                                    crate::ui_kit::paint_ui_icon(p, pos2(row_rect.left() + 15.0, row_rect.center().y), 13.0, crate::ui_kit::UiIcon::Spark, accent_col);
                                    p.text(pos2(row_rect.left() + 32.0, row_rect.center().y), Align2::LEFT_CENTER, if currently_paused { "Resume Tracking" } else { "Pause Tracking" }, fid(&th, 13.0), th.text);
                                    p.text(pos2(row_rect.right() - 10.0, row_rect.center().y), Align2::RIGHT_CENTER, "ACTION", fid(&th, 9.5), th.muted);
                                    if resp.clicked() {
                                        toggle_pause = true;
                                        close = true;
                                    }
                                }
                                QkEntry::OpenTab { label, tab } => {
                                    crate::ui_kit::paint_ui_icon(p, pos2(row_rect.left() + 15.0, row_rect.center().y), 13.0, crate::ui_kit::UiIcon::Hash, accent_col);
                                    p.text(pos2(row_rect.left() + 32.0, row_rect.center().y), Align2::LEFT_CENTER, label, fid(&th, 13.0), th.text);
                                    p.text(pos2(row_rect.right() - 10.0, row_rect.center().y), Align2::RIGHT_CENTER, "JUMP", fid(&th, 9.5), th.muted);
                                    if resp.clicked() {
                                        jump_tab = Some(tab);
                                        close = true;
                                    }
                                }
                                QkEntry::Chat { cid, name, kind } => {
                                    let ic = if kind == "group" { crate::ui_kit::UiIcon::Users } else { crate::ui_kit::UiIcon::Hash };
                                    crate::ui_kit::paint_ui_icon(p, pos2(row_rect.left() + 15.0, row_rect.center().y), 13.5, ic, accent_col);
                                    let name_rect = Rect::from_min_max(pos2(row_rect.left() + 32.0, row_rect.top()), pos2(row_rect.right() - 68.0, row_rect.bottom()));
                                    ui.painter_at(name_rect).text(pos2(name_rect.left(), name_rect.center().y), Align2::LEFT_CENTER, &name, fid(&th, 13.0), th.text);
                                    p.text(pos2(row_rect.right() - 10.0, row_rect.center().y), Align2::RIGHT_CENTER, if kind == "group" { "GROUP" } else { "DM" }, fid(&th, 9.5), th.muted);
                                    if resp.clicked() {
                                        jump_chat = Some(cid);
                                        close = true;
                                    }
                                }
                                QkEntry::Row { id, name, is_game, seconds, path } => {
                                    paint_icon(p, pos2(row_rect.left() + 15.0, row_rect.center().y), 14.0, if is_game { Icon::Games } else { Icon::Apps }, accent_col, 1.5);
                                    let name_right = row_rect.right() - if path.is_empty() { 80.0 } else { 150.0 };
                                    let name_rect = Rect::from_min_max(pos2(row_rect.left() + 32.0, row_rect.top()), pos2(name_right.max(row_rect.left() + 80.0), row_rect.bottom()));
                                    ui.painter_at(name_rect).text(pos2(name_rect.left(), name_rect.center().y), Align2::LEFT_CENTER, &name, fid(&th, 13.0), th.text);
                                    p.text(pos2(row_rect.right() - if path.is_empty() { 10.0 } else { 78.0 }, row_rect.center().y), Align2::RIGHT_CENTER, fmt_dur(seconds), fid(&th, 11.5), th.muted);

                                    if !path.is_empty() {
                                        let play_rect = Rect::from_min_size(pos2(row_rect.right() - 68.0, row_rect.center().y - 11.0), vec2(60.0, 22.0));
                                        let presp = ui.interact(play_rect, ui.id().with(("qk_play", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                                        p.rect_filled(play_rect, Rounding::same(6.0), if presp.hovered() { th.accent } else { crate::ui_kit::well_fill(&th, false) });
                                        let pfg = if presp.hovered() { contrast(th.accent) } else { th.text };
                                        paint_icon(p, pos2(play_rect.left() + 13.0, play_rect.center().y), 9.0, Icon::Play, pfg, 1.4);
                                        p.text(pos2(play_rect.left() + 23.0, play_rect.center().y), Align2::LEFT_CENTER, "Play", fid(&th, 11.0), pfg);
                                        if presp.clicked() {
                                            to_launch = Some(path);
                                            close = true;
                                        }
                                    }
                                    if resp.clicked() && to_launch.is_none() {
                                        jump = Some((id, is_game));
                                        close = true;
                                    }
                                }
                            }
                        }
                    });
                    crate::ui_kit::divider(ui, &th);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("↑↓ navigate   ↵ open   ESC close").font(fid(&th, 10.0)).color(th.muted));
                    });
                });

            if let Some(path) = to_launch {
                match crate::library::launch(&path) {
                    Ok(_) => self.toast("Launching..."),
                    Err(e) => self.toast(format!("Could not start it: {e}")),
                }
            }
            if toggle_pause {
                let next = !self.state.paused.load(Ordering::Relaxed);
                self.state.paused.store(next, Ordering::Relaxed);
                self.toast(if next { "Tracking paused." } else { "Tracking resumed." });
            }
            if let Some(tab) = jump_tab {
                self.tab = tab;
            }
            if let Some(cid) = jump_chat {
                self.tab = Tab::Chat;
                crate::chat::select_conversation(ctx, &cid);
            }
            if let Some((id, is_game)) = jump {
                self.jump_to_row(id, is_game);
            }
            ctx.data_mut(|d| {
                d.insert_temp(quick_q_id, q);
                d.insert_temp(quick_sel_id, sel);
                if close {
                    d.insert_temp(quick_open_id, false);
                }
            });
        }

        crate::perf::slow(&format!("page: {}", self.tab.title()), page_t);
        crate::perf::mark("update: popups");
        self.popups(ctx);
        crate::perf::slow("whole frame", frame_t);
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::social::send_offline_sync(&self.db);
        self.state.quit.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1200));
    }
}

// ---------------------------------------------------------------- helpers

fn sidebar_nav_item(ui: &mut Ui, th: &Theme, idx: usize, tab: Tab, selected: bool, count: Option<usize>) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let r = Rounding::same(th.control_rounding().min(10.0));
    let sel_t = ui.ctx().animate_bool_with_time(ui.id().with(("nav_sel", idx)), selected, th.anim_time(0.15));
    let hov_t = ui.ctx().animate_bool_with_time(ui.id().with(("nav_hov", idx)), resp.hovered() && !selected, th.anim_time(0.10));
    let p = ui.painter();

    if sel_t > 0.01 {
        let fill = mix(th.side, th.accent, if th.is_light() { 0.14 * sel_t } else { 0.24 * sel_t });
        p.rect_filled(rect, r, fill);
        let pill_h = (rect.height() - 14.0) * sel_t;
        let cy = rect.center().y;
        let pill = Rect::from_min_size(pos2(rect.left() + 2.0, cy - pill_h * 0.5), vec2(3.2, pill_h));
        if th.glow_strength > 0.12 {
            p.rect_stroke(pill.expand(1.5), Rounding::same(2.0), Stroke::new(1.5_f32, th.glow(th.accent, 0.35 * sel_t)));
        }
        p.rect_filled(pill, Rounding::same(2.0), th.accent);
    } else if hov_t > 0.01 {
        p.rect_filled(rect, r, mix(th.side, th.text, 0.06 * hov_t));
    }

    let icon_col = if selected { th.accent } else { mix(th.muted, th.text, hov_t * 0.7) };
    let text_col = mix(th.muted, th.text, sel_t.max(hov_t * 0.75));
    paint_icon(p, pos2(rect.left() + 18.0, rect.center().y), 15.0, tab.icon(), icon_col, if selected { 1.8 } else { 1.5 });
    p.text(pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, tab.title(), fid(th, 13.5), text_col);

    if let Some(n) = count.filter(|&c| c > 0) {
        let badge_bg = if selected { th.accent } else { with_alpha(th.text, 0.10) };
        let badge_fg = if selected { contrast(th.accent) } else { mix(th.muted, th.text, 0.65) };
        let gal = p.layout_no_wrap(n.to_string(), fid(th, 10.0), badge_fg);
        let bw = (gal.size().x + 10.0).max(18.0);
        let br = Rect::from_min_size(pos2(rect.right() - bw - 8.0, rect.center().y - 8.5), vec2(bw, 17.0));
        p.rect_filled(br, Rounding::same(99.0), badge_bg);
        p.galley(br.center() - gal.size() * 0.5, gal, badge_fg);
    }
    resp.clicked()
}

fn token_group_label(ui: &mut Ui, th: &Theme, title: &str) {
    ui.label(RichText::new(title).font(fid(th, 10.0)).strong().color(with_alpha(th.muted, 0.85)));
    ui.add_space(2.0);
}

fn token_tile(ui: &mut Ui, th: &Theme, label: &str, color: &mut Color32) -> Option<String> {
    let mut copied = None;
    let hx = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
    let r = Rounding::same((th.control_rounding() * 0.85).max(5.0));

    let frame = egui::Frame::none()
        .fill(th.cell())
        .rounding(r)
        .stroke(Stroke::new(1.0_f32, with_alpha(th.border(), 0.9)))
        .inner_margin(Margin::symmetric(8.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // Compact square color swatch with clear border even on pure black/white
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size = vec2(26.0, 24.0);
                    let resp = ui.color_edit_button_srgba(color);
                    ui.painter().rect_stroke(
                        resp.rect,
                        Rounding::same(5.0),
                        Stroke::new(1.0_f32, with_alpha(th.text, 0.22)),
                    );
                });

                // Painter-drawn label + monospace hex: never wraps or explodes row height
                let rem_w = ui.available_width().max(36.0);
                let (tr, tresp) = ui.allocate_exact_size(vec2(rem_w, 30.0), Sense::click());
                let tresp = tresp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{label}: {hx}\nClick to copy hex"));

                let p = ui.painter_at(tr);
                p.text(
                    pos2(tr.left(), tr.top() + 8.5),
                    Align2::LEFT_CENTER,
                    label,
                    fid(th, 12.0),
                    if tresp.hovered() { th.accent } else { th.text },
                );
                p.text(
                    pos2(tr.left(), tr.top() + 22.5),
                    Align2::LEFT_CENTER,
                    &hx,
                    FontId::monospace((10.0 * th.font_scale).max(8.5)),
                    if tresp.hovered() { th.text } else { th.muted },
                );

                if tresp.clicked() {
                    ui.ctx().output_mut(|o| o.copied_text = hx.clone());
                    copied = Some(format!("Copied {label} ({hx})"));
                }
            });
        });

    if frame.response.hovered() {
        ui.painter().rect_stroke(
            frame.response.rect,
            r,
            Stroke::new(1.0_f32, with_alpha(*color, 0.72)),
        );
    }
    copied
}
