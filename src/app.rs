//! Application shell: state, navigation, overview, history, insights,
//! appearance and settings. The Games and Apps pages live in library.rs.

use chrono::{Datelike, Duration as CDur, Local, NaiveDate};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Margin, RichText, Rounding, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::db::{AppRow, Db, RecentSession, ALL_FROM, ALL_TO};
use crate::library::{fmt_ts, LibState};
use crate::system::{self, Tray};
use crate::theme::{contrast, mix, Theme};
use crate::tracker::{LiveSession, TrackerState};
use crate::widgets::*;

pub const GOOD: Color32 = Color32::from_rgb(74, 222, 128);
pub const WARN: Color32 = Color32::from_rgb(239, 68, 68);
const UP: Color32 = Color32::from_rgb(251, 146, 60);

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
    History,
    Insights,
    Appearance,
    Overlay,
    Settings,
}

impl Tab {
    const ALL: [Tab; 8] = [Tab::Overview, Tab::Games, Tab::Apps, Tab::History, Tab::Insights, Tab::Appearance, Tab::Overlay, Tab::Settings];

    fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Games => "Games",
            Tab::Apps => "Apps",
            Tab::History => "History",
            Tab::Insights => "Insights",
            Tab::Appearance => "Appearance",
            Tab::Overlay => "Overlay",
            Tab::Settings => "Settings",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Overview => "📊",
            Tab::Games => "🎮",
            Tab::Apps => "💻",
            Tab::History => "📅",
            Tab::Insights => "💡",
            Tab::Appearance => "🎨",
            Tab::Overlay => "🎯",
            Tab::Settings => "⚙",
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
    const ALL: [Range; 6] = [Range::Today, Range::Week, Range::Month, Range::Quarter, Range::Year, Range::All];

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

    /// The period of the same length right before this one (for "vs previous").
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
    pub(crate) days: HashMap<String, (i64, i64)>, // every day ever recorded: (games, apps)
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
            tab: Tab::Games,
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

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        if files.is_empty() {
            return;
        }
        let cat = if self.tab == Tab::Apps { "app" } else { "game" };
        let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.path).collect();
        self.add_paths(paths, cat);
    }

    // ------------------------------------------------------------ shell

    fn sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();
        let has_backdrop = crate::fx::has_custom_backdrop(&self.lib.fx);
        let side_fill = if has_backdrop {
            Color32::from_rgba_unmultiplied(th.side.r(), th.side.g(), th.side.b(), 218)
        } else {
            th.side
        };
        egui::SidePanel::left("nav")
            .exact_width(228.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(side_fill).inner_margin(Margin::same(14.0)))
            .show(ctx, |ui| {
                let time = ui.input(|i| i.time) as f32;
                ui.horizontal(|ui| {
                    let (logo_rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    crate::media::paint_app_logo(
                        ui.painter(),
                        logo_rect.center(),
                        15.0,
                        th.accent,
                        th.game,
                        time,
                        self.lib.fx.animate,
                    );
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("PC Time").size(16.0).strong().color(th.text));
                        ui.label(RichText::new("Tracker").size(12.0).color(th.muted));
                    });
                });
                ui.add_space(10.0);

                // Quick Switcher trigger pill (Ctrl+K)
                if ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(RichText::new("🔍 Quick Jump   Ctrl+K").small().color(th.muted))
                            .fill(th.cell())
                            .stroke(Stroke::new(1.0_f32, th.border())),
                    )
                    .clicked()
                {
                    let quick_open_id = egui::Id::new("quick_switcher_open");
                    let quick_q_id = egui::Id::new("quick_switcher_query");
                    ctx.data_mut(|d| {
                        d.insert_temp(quick_open_id, true);
                        d.insert_temp(quick_q_id, String::new());
                    });
                }
                ui.add_space(12.0);

                for (idx, tab) in Tab::ALL.iter().enumerate() {
                    if nav_item(
                        ui,
                        &th,
                        idx,
                        &format!("{}   {}", tab.icon(), tab.title()),
                        self.tab == *tab,
                        self.lib.fx.animate,
                    ) {
                        self.tab = *tab;
                        self.refresh();
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let paused = self.state.paused.load(Ordering::Relaxed);
                    let live_row = self.live.as_ref().and_then(|l| self.rows.iter().find(|r| r.key == l.key)).cloned();
                    let (g, a) = self.day_total(Local::now().date_naive());
                    let fx = &self.lib.fx;

                    card_with(ui, &th, 10.0, |ui| {
                        // Discord-style User Profile + Avatar Decoration + Status Dot
                        ui.horizontal(|ui| {
                            let (av_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                            let center = av_rect.center();
                            ui.painter().circle_filled(center, 14.0, mix(th.accent, th.card, 0.35));
                            match fx.avatar_ring {
                                crate::fx::AvatarRing::None => {}
                                crate::fx::AvatarRing::Nitro => {
                                    ui.painter().circle_stroke(center, 15.5, Stroke::new(2.0_f32, Color32::from_rgb(168, 85, 247)));
                                }
                                crate::fx::AvatarRing::Cyber => {
                                    ui.painter().circle_stroke(center, 15.5, Stroke::new(2.0_f32, Color32::from_rgb(56, 189, 248)));
                                }
                                crate::fx::AvatarRing::Gold => {
                                    ui.painter().circle_stroke(center, 15.5, Stroke::new(2.0_f32, Color32::GOLD));
                                }
                            }
                            ui.painter().text(
                                center,
                                Align2::CENTER_CENTER,
                                crate::library::initials(&fx.profile_name),
                                FontId::proportional(11.5),
                                Color32::WHITE,
                            );
                            let badge_pos = av_rect.right_bottom() - vec2(5.0, 5.0);
                            ui.painter().circle_filled(badge_pos, 5.5, th.card);
                            let status_col = if paused { UP } else { fx.user_status.color() };
                            ui.painter().circle_filled(badge_pos, 4.0, status_col);

                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&fx.profile_name).strong().color(th.text)).truncate());
                                let sub = if paused {
                                    "Tracking paused".to_string()
                                } else if let Some(ref r) = live_row {
                                    format!("Playing {}", r.name)
                                } else if !fx.custom_status.trim().is_empty() {
                                    fx.custom_status.clone()
                                } else {
                                    fx.user_status.label().to_string()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(sub)
                                            .small()
                                            .color(if live_row.is_some() && !paused { GOOD } else { th.muted }),
                                    )
                                    .truncate(),
                                );
                            });
                        });

                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("Today: {}", fmt_dur(g + a))).small().color(th.muted));
                        ui.add_space(4.0);
                        let label = if paused { "Resume tracking" } else { "Pause tracking" };
                        if ui.add_sized([ui.available_width(), 26.0], egui::Button::new(label)).clicked() {
                            self.state.paused.store(!paused, Ordering::Relaxed);
                        }
                    });
                });
            });
    }

    fn header(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.tab.title()).size(26.0).strong().color(th.text));
            if self.tab.has_range() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for r in Range::ALL.iter().rev() {
                        if chip(ui, &th, r.label(), self.range == *r) {
                            self.range = *r;
                            self.refresh();
                        }
                    }
                });
            }
        });
        ui.add_space(8.0);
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
            ("Games today", g, self.cfg.game_limit_min * 60, th.game),
            ("Screen time today", g + a, self.cfg.total_limit_min * 60, th.accent),
        ];
        if goals.iter().all(|x| x.2 == 0) {
            return;
        }
        card(ui, th, |ui| {
            section_title(ui, th, "Daily limits");
            for (name, used, limit, color) in goals {
                if limit == 0 {
                    continue;
                }
                let over = used >= limit as i64;
                ui.horizontal(|ui| {
                    ui.add_sized([150.0, 20.0], egui::Label::new(RichText::new(name).color(th.muted)));
                    let w = (ui.available_width() - 160.0).max(60.0);
                    bar(ui, th, used as f32 / limit as f32, if over { WARN } else { color }, w, 12.0);
                    let txt = format!("{} / {}", fmt_dur(used), fmt_dur(limit as i64));
                    ui.label(RichText::new(txt).color(if over { WARN } else { th.text }));
                });
            }
        });
        ui.add_space(10.0);
    }

    fn page_overview(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let games: i64 = self.rows.iter().filter(|r| r.category == "game").map(|r| r.seconds).sum();
        let apps: i64 = self.rows.iter().filter(|r| r.category == "app").map(|r| r.seconds).sum();
        let total = games + apps;

        self.goals_card(ui, &th);

        let delta = self.prev_total.filter(|p| *p > 0).map(|p| {
            let pct = (total - p) as f32 / p as f32 * 100.0;
            if pct >= 0.0 {
                (format!("▲ {:.0}% vs previous period", pct), UP)
            } else {
                (format!("▼ {:.0}% vs previous period", -pct), GOOD)
            }
        });
        ui.columns(3, |c| {
            stat_card(&mut c[0], &th, "Total screen time", total, th.accent, delta.clone());
            stat_card(&mut c[1], &th, "Games", games, th.game, Some((pct_of(games, total), th.muted)));
            stat_card(&mut c[2], &th, "Apps", apps, th.app, Some((pct_of(apps, total), th.muted)));
        });
        ui.add_space(10.0);

        let series = self.chart_series();
        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                section_title(ui, &th, &format!("Last {} days", series.len()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    legend_dot(ui, th.app, "Apps".into(), &th);
                    legend_dot(ui, th.game, "Games".into(), &th);
                });
            });
            day_chart(ui, &th, &series, 170.0);
        });
        ui.add_space(10.0);

        let rows = self.rows.clone();
        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_title(ui, &th, &format!("Top activities ({})", self.range.label()));
                ui.add_space(4.0);
                activity_list(ui, &th, &rows, 8);
            });
            card(&mut c[1], &th, |ui| {
                section_title(ui, &th, "Games vs apps");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    donut(ui, &th, games, apps, 150.0);
                    ui.vertical(|ui| {
                        legend_dot(ui, th.game, format!("Games  {}", fmt_dur(games)), &th);
                        legend_dot(ui, th.app, format!("Apps  {}", fmt_dur(apps)), &th);
                    });
                });
            });
        });
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Recent sessions");
            ui.add_space(4.0);
            if self.recent.is_empty() {
                ui.label(RichText::new("No sessions yet. Open a game or app and they will appear here.").color(th.muted));
            }
            for s in &self.recent {
                ui.horizontal(|ui| {
                    let color = if s.category == "game" { th.game } else { th.app };
                    let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.5, color);
                    ui.add_sized([240.0, 20.0], egui::Label::new(RichText::new(&s.name).color(th.text)).truncate());
                    ui.add_sized([150.0, 20.0], egui::Label::new(RichText::new(fmt_ts(s.start)).color(th.muted)));
                    ui.label(RichText::new(fmt_dur((s.end - s.start).max(0))).color(th.text));
                });
            }
        });
    }

    // ------------------------------------------------------------ history

    fn page_history(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let today = Local::now().date_naive();
        let mut goto: Option<NaiveDate> = None;
        let mut pick: Option<NaiveDate> = None;

        ui.horizontal(|ui| {
            if ui.button("◀").clicked() {
                goto = Some(add_months(self.cal_month, -1));
            }
            ui.label(RichText::new(self.cal_month.format("%B %Y").to_string()).size(20.0).strong().color(th.text));
            if ui.button("▶").clicked() {
                goto = Some(add_months(self.cal_month, 1));
            }
            if ui.button("This month").clicked() {
                pick = Some(today);
            }
            let first = self.days.keys().min().and_then(|k| NaiveDate::parse_from_str(k, "%Y-%m-%d").ok());
            if let Some(f) = first {
                if ui
                    .button("Jump to first day")
                    .on_hover_text(format!("Your history starts {}", f.format("%d %b %Y")))
                    .clicked()
                {
                    pick = Some(f);
                }
            }
        });
        ui.add_space(6.0);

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
        ui.columns(3, |c| {
            stat_card(&mut c[0], &th, "Month total", month_total, th.accent, None);
            stat_card(
                &mut c[1],
                &th,
                "Average per active day",
                if active > 0 { month_total / active } else { 0 },
                th.app,
                Some((format!("{active} active day(s)"), th.muted)),
            );
            let best = month_days
                .iter()
                .max_by_key(|x| x.1)
                .filter(|x| x.1 > 0)
                .map(|x| (format!("Busiest: {}", x.0.format("%a %d %b")), th.muted));
            stat_card(&mut c[2], &th, "Busiest day", max_day, th.game, best);
        });
        ui.add_space(10.0);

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
                        ui.add_sized([cw, 16.0], egui::Label::new(RichText::new(n).small().color(th.muted)));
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
                            let frac = if max_day > 0 { tot as f32 / max_day as f32 } else { 0.0 };
                            let fill = if tot > 0 { mix(th.cell(), th.accent, 0.25 + 0.65 * frac.sqrt()) } else { th.cell() };
                            let p = ui.painter();
                            p.rect_filled(rect, Rounding::same(th.rounding * 0.7), fill);
                            if d == self.selected {
                                p.rect_stroke(rect, Rounding::same(th.rounding * 0.7), Stroke::new(2.0_f32, th.text));
                            } else if d == today {
                                p.rect_stroke(rect, Rounding::same(th.rounding * 0.7), Stroke::new(1.5_f32, th.accent));
                            }
                            let ink = if tot > 0 { contrast(fill) } else { th.text };
                            p.text(rect.left_top() + vec2(7.0, 5.0), Align2::LEFT_TOP, d.day().to_string(), FontId::proportional(13.0), ink);
                            if tot > 0 {
                                p.text(rect.center_bottom() - vec2(0.0, 5.0), Align2::CENTER_BOTTOM, fmt_hm(tot), FontId::proportional(11.0), ink);
                            }
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!(
                                "{}\nTotal {}  •  Games {}  •  Apps {}",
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
                ui.label(RichText::new(self.selected.format("%A, %d %B %Y").to_string()).size(17.0).strong().color(th.text));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(fmt_dur(g + a)).size(26.0).strong().color(th.accent));
                    ui.label(RichText::new(format!("Games {}  •  Apps {}", fmt_dur(g), fmt_dur(a))).color(th.muted));
                });
                ui.add_space(6.0);
                if self.day_rows.is_empty() {
                    ui.label(RichText::new("No activity recorded on this day.").color(th.muted));
                } else {
                    activity_list(ui, &th, &self.day_rows, 30);
                }
            });
        });
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Past year at a glance");
            ui.label(RichText::new("Darker = more screen time. Click any square to open that day.").small().color(th.muted));
            ui.add_space(6.0);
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
                let cell = egui::Rect::from_min_size(
                    pos2(rect.left() + col * (cs + gap), rect.top() + 16.0 + row * (cs + gap)),
                    vec2(cs, cs),
                );
                let (g, a) = self.day_total(d);
                let tot = g + a;
                let fill = if tot > 0 {
                    mix(th.cell(), th.accent, 0.25 + 0.75 * (tot as f32 / maxv as f32).sqrt())
                } else {
                    th.cell()
                };
                ui.painter().rect_filled(cell, Rounding::same(2.0), fill);
                if d == self.selected {
                    ui.painter().rect_stroke(cell, Rounding::same(2.0), Stroke::new(1.5_f32, th.text));
                }
                if row == 0.0 && d.day() <= 7 {
                    ui.painter().text(pos2(cell.left(), rect.top()), Align2::LEFT_TOP, d.format("%b").to_string(), FontId::proportional(10.0), th.muted);
                }
                let resp = ui.interact(cell, ui.id().with(("hm", i)), Sense::click());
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
        ui.columns(4, |c| {
            stat_card(&mut c[0], &th, "Total tracked (all time)", total, th.accent, Some((format!("{} days recorded", dates.len()), th.muted)));
            stat_card(&mut c[1], &th, "Average per active day", avg, th.app, Some((format!("{game_sessions} game sessions in range"), th.muted)));
            let b = best.map(|(d, _)| (d.format("%d %b %Y").to_string(), th.muted));
            stat_card(&mut c[2], &th, "Record day", best.map(|x| x.1).unwrap_or(0), th.game, b);
            card(&mut c[3], &th, |ui| {
                ui.label(RichText::new("Streak (days with activity)").small().color(th.muted));
                ui.label(RichText::new(format!("{current} 🔥")).size(28.0).strong().color(th.accent));
                ui.label(RichText::new(format!("Longest: {longest} day(s)")).small().color(th.muted));
            });
        });
        ui.add_space(10.0);

        let mut sums = [0i64; 7];
        let mut counts = [0i64; 7];
        for (d, t) in &dates {
            let i = d.weekday().num_days_from_monday() as usize;
            sums[i] += t;
            counts[i] += 1;
        }
        let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let wk: Vec<(String, i64)> = (0..7)
            .map(|i| (names[i].to_string(), if counts[i] > 0 { sums[i] / counts[i] } else { 0 }))
            .collect();
        let hr: Vec<(String, i64)> = (0..24).map(|h| (format!("{h}"), self.hourly[h])).collect();

        ui.columns(2, |c| {
            card(&mut c[0], &th, |ui| {
                section_title(ui, &th, "Average by weekday (all time)");
                simple_bars(ui, &th, &wk, th.accent, 150.0, 1);
            });
            card(&mut c[1], &th, |ui| {
                section_title(ui, &th, &format!("Busiest hours ({})", self.range.label()));
                simple_bars(ui, &th, &hr, th.game, 150.0, 3);
            });
        });
        ui.add_space(10.0);
        card(ui, &th, |ui| {
            section_title(ui, &th, &format!("Most used ({})", self.range.label()));
            ui.add_space(4.0);
            activity_list(ui, &th, &self.rows, 10);
        });
    }

    // ------------------------------------------------------------ appearance

    fn save_theme(&mut self, ctx: &egui::Context) {
        self.theme.apply(ctx);
        let _ = self.db.set_setting("theme", &self.theme.serialize());
    }

    pub(crate) fn page_appearance(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();

        card(ui, &th, |ui| {
            section_title(ui, &th, "Theme presets");
            ui.label(RichText::new("Pick a vibe. Everything below can then be tweaked.").small().color(th.muted));
            ui.add_space(6.0);
            let mut chosen: Option<Theme> = None;
            ui.horizontal_wrapped(|ui| {
                for p in Theme::presets() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(150.0, 74.0), Sense::click());
                    let pr = Rounding::same(th.rounding);
                    ui.painter().rect_filled(rect, pr, p.bg);
                    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(134.0, 28.0)), Rounding::same(6.0), p.card);
                    for (i, col) in [p.accent, p.game, p.app].iter().enumerate() {
                        ui.painter().circle_filled(rect.min + vec2(22.0 + i as f32 * 20.0, 22.0), 6.0, *col);
                    }
                    ui.painter().text(rect.left_bottom() + vec2(10.0, -8.0), Align2::LEFT_BOTTOM, &p.name, FontId::proportional(14.0), p.text);
                    let selected = th.name == p.name;
                    ui.painter().rect_stroke(
                        rect,
                        pr,
                        Stroke::new(if selected { 2.5_f32 } else { 1.0_f32 }, if selected { th.accent } else { th.border() }),
                    );
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        chosen = Some(p);
                    }
                }
            });
            if let Some(p) = chosen {
                self.theme = p;
                self.save_theme(&ctx);
            }
        });
        ui.add_space(10.0);

        let before = self.theme.clone();
        card(ui, &th, |ui| {
            section_title(ui, &th, "Customize colours");
            ui.add_space(6.0);
            egui::Grid::new("colors").num_columns(4).spacing([18.0, 10.0]).show(ui, |ui| {
                color_row(ui, "Background", &mut self.theme.bg);
                color_row(ui, "Sidebar", &mut self.theme.side);
                ui.end_row();
                color_row(ui, "Cards", &mut self.theme.card);
                color_row(ui, "Text", &mut self.theme.text);
                ui.end_row();
                color_row(ui, "Muted text", &mut self.theme.muted);
                color_row(ui, "Accent", &mut self.theme.accent);
                ui.end_row();
                color_row(ui, "Games colour", &mut self.theme.game);
                color_row(ui, "Apps colour", &mut self.theme.app);
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.add(egui::Slider::new(&mut self.theme.rounding, 0.0..=24.0).text("Corner roundness"));
            ui.add(egui::Slider::new(&mut self.theme.font_scale, 0.8..=1.4).text("Text size"));
            ui.checkbox(&mut self.theme.compact, "Compact spacing");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("🎲  Surprise me").on_hover_text("Generate a random colour scheme").clicked() {
                    self.theme = random_theme(&self.theme);
                }
                if ui.button("Reset to Midnight").clicked() {
                    self.theme = Theme::default_theme();
                }
            });
        });
        if self.theme != before {
            if self.theme.name == before.name {
                self.theme.name = "Custom".to_string();
            }
            self.save_theme(&ctx);
        }
    }

    // ------------------------------------------------------------ settings

    fn page_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let before = self.cfg.clone();

        card(ui, &th, |ui| {
            section_title(ui, &th, "Background & startup");
            ui.add_space(4.0);
            ui.checkbox(&mut self.cfg.close_to_tray, "Closing the window keeps tracking in the system tray");
            ui.checkbox(&mut self.cfg.autostart, "Start with Windows");
            ui.add_enabled(self.cfg.autostart, egui::Checkbox::new(&mut self.cfg.start_minimized, "…and start hidden in the tray"));
            if self.tray.is_none() {
                ui.label(RichText::new("The tray icon could not be created, so the window will close normally.").small().color(WARN));
            }
        });
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Tracking");
            ui.add_space(4.0);
            let mut paused = self.state.paused.load(Ordering::Relaxed);
            if ui.checkbox(&mut paused, "Pause tracking").changed() {
                self.state.paused.store(paused, Ordering::Relaxed);
            }
            ui.add(egui::Slider::new(&mut self.cfg.idle_minutes, 1..=60).text("A game/app session ends after idle (minutes)"));
            ui.checkbox(&mut self.cfg.week_monday, "Weeks start on Monday");
        });
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Daily limits (0 = off)");
            ui.label(RichText::new("A warning pops up once per day when you pass a limit.").small().color(th.muted));
            ui.add_space(4.0);
            ui.add(egui::Slider::new(&mut self.cfg.game_limit_min, 0..=720).text("Games per day (min)"));
            ui.add(egui::Slider::new(&mut self.cfg.total_limit_min, 0..=1440).text("Total screen time per day (min)"));
            ui.checkbox(&mut self.cfg.limit_popup, "Show a pop-up warning");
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
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Not tracked");
            ui.label(RichText::new("Programs you told the tracker to ignore.").small().color(th.muted));
            if self.ignored.is_empty() {
                ui.label(RichText::new("None").color(th.muted));
            }
            let mut undo: Option<i64> = None;
            for r in &self.ignored {
                ui.horizontal(|ui| {
                    ui.label(&r.name);
                    if ui.small_button("Track again").clicked() {
                        undo = Some(r.id);
                    }
                });
            }
            if let Some(id) = undo {
                let _ = self.db.set_ignored(id, false);
                self.refresh();
            }
        });
        ui.add_space(10.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Your data");
            ui.label(RichText::new("Nothing ever leaves your PC. History is kept forever unless you erase it.").small().color(th.muted));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open data folder").clicked() {
                    system::open_folder(&self.data_dir);
                }
                if ui.button("Export history to CSV…").clicked() {
                    self.export_csv();
                }
                if ui.button("Optimize database storage").on_hover_text("Compacts SQLite free space and WAL logs without losing any history").clicked() {
                    match self.db.optimize_storage() {
                        Ok(_) => self.toast("Database compacted and optimized"),
                        Err(e) => self.toast(format!("Optimization failed: {e}")),
                    }
                }
                if ui.button("Back up database…").clicked() {
                    self.backup();
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("Danger zone").color(WARN));
            if ui.button("Erase all usage history…").clicked() {
                self.confirm_erase = true;
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(format!("PC Time Tracker v{}", env!("CARGO_PKG_VERSION"))).small().color(th.muted));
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
            Ok(_) => self.toast("History exported"),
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
            Ok(_) => self.toast("Backup saved"),
            Err(e) => self.toast(format!("Backup failed: {e}")),
        }
    }

    // ------------------------------------------------------------ popups

    fn popups(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();

        if let Some((id, mut name)) = self.renaming.take() {
            let (mut keep, mut save) = (true, false);
            egui::Window::new("Rename")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let resp = ui.add(egui::TextEdit::singleline(&mut name).desired_width(280.0));
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if primary_button(ui, &th, "Save") || enter {
                            save = true;
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
            if save && !name.trim().is_empty() {
                let _ = self.db.rename_app(id, name.trim());
                self.refresh();
            }
            if keep {
                self.renaming = Some((id, name));
            }
        }

        if self.confirm_erase {
            let mut close = false;
            egui::Window::new("Erase history?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("This permanently deletes ALL recorded usage, every day, every program and session.");
                    ui.label(RichText::new("Tip: use “Back up database…” first.").small().color(th.muted));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Yes, erase everything").color(Color32::WHITE)).fill(WARN)).clicked() {
                            let _ = self.db.erase_usage();
                            close = true;
                        }
                        if ui.button("Cancel").clicked() {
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
            egui::Area::new(egui::Id::new("toast"))
                .anchor(Align2::RIGHT_BOTTOM, [-20.0, -20.0])
                .show(ctx, |ui| {
                    card_with(ui, &th, 12.0, |ui| {
                        ui.set_max_width(360.0);
                        ui.label(RichText::new(msg).color(th.text));
                    });
                });
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

// ---------------------------------------------------------------- eframe glue

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fx_ready();
        self.process_jobs(ctx);
        self.ensure_auto_covers(ctx);
        crate::overlay::tick(self, ctx);

        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh();
        }
        // Automatically extract the .exe icon of the live running program so the overlay always shows its logo.
        if let Some(l) = self.live.clone() {
            if let Some(r) = self.rows.iter().find(|r| r.key == l.key).cloned() {
                self.ensure_icon(ctx, &r);
            }
        }
        self.handle_drops(ctx);

        // The X button hides the window to the tray instead of quitting.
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

        crate::fx::paint_background(ctx, &self.lib.fx, &self.theme, gaming_throttle);
        self.sidebar(ctx);
        let th = self.theme.clone();
        let has_backdrop = crate::fx::has_custom_backdrop(&self.lib.fx);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(if has_backdrop { Color32::TRANSPARENT } else { th.bg })
                    .inner_margin(Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                self.header(ui);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    match self.tab {
                        Tab::Overview => self.page_overview(ui),
                        Tab::Games => self.page_games(ui),
                        Tab::Apps => self.page_apps(ui),
                        Tab::History => self.page_history(ui),
                        Tab::Insights => self.page_insights(ui),
                        Tab::Appearance => {
                            self.page_appearance(ui);
                            self.page_fx(ui);
                        }
                        Tab::Overlay => self.page_overlay(ui),
                        Tab::Settings => self.page_settings(ui),
                    }
                    ui.add_space(20.0);
                });
            });

        // Ctrl+K Quick Switcher & Instant Launcher
        let quick_open_id = egui::Id::new("quick_switcher_open");
        let quick_q_id = egui::Id::new("quick_switcher_query");
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::K)) {
            let open = ctx.data_mut(|d| *d.get_temp_mut_or_default::<bool>(quick_open_id));
            ctx.data_mut(|d| {
                d.insert_temp(quick_open_id, !open);
                if !open {
                    d.insert_temp(quick_q_id, String::new());
                }
            });
        }
        if ctx.data_mut(|d| *d.get_temp_mut_or_default::<bool>(quick_open_id)) {
            let mut q = ctx.data_mut(|d| d.get_temp_mut_or_default::<String>(quick_q_id).clone());
            let mut close = false;
            egui::Window::new("Quick Switcher")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_TOP, [0.0, 90.0])
                .fixed_size([450.0, 320.0])
                .show(ctx, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut q)
                            .desired_width(f32::INFINITY)
                            .hint_text("Type a game or app name to jump or launch… (Esc to close)"),
                    );
                    resp.request_focus();
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    ui.separator();
                    let ql = q.trim().to_lowercase();
                    let matches: Vec<(i64, String, String, i64, String)> = self
                        .rows
                        .iter()
                        .filter(|r| ql.is_empty() || r.name.to_lowercase().contains(&ql) || r.exe.to_lowercase().contains(&ql))
                        .take(12)
                        .map(|r| (r.id, r.name.clone(), r.category.clone(), r.seconds, r.path.clone()))
                        .collect();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (id, name, category, seconds, path) in matches {
                            ui.horizontal(|ui| {
                                let badge = if category == "game" { "🎮" } else { "💻" };
                                if ui
                                    .selectable_label(false, format!("{badge}  {}  ({})", name, fmt_dur(seconds)))
                                    .clicked()
                                {
                                    if category == "game" {
                                        self.tab = Tab::Games;
                                        self.select_game(id);
                                    } else {
                                        self.tab = Tab::Apps;
                                    }
                                    close = true;
                                }
                                if !path.is_empty() {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("▶ Play").clicked() {
                                            match crate::library::launch(&path) {
                                                Ok(_) => self.toast("Starting…"),
                                                Err(e) => self.toast(format!("Could not start it: {e}")),
                                            }
                                            close = true;
                                        }
                                    });
                                }
                            });
                        }
                    });
                });
            ctx.data_mut(|d| {
                d.insert_temp(quick_q_id, q);
                if close {
                    d.insert_temp(quick_open_id, false);
                }
            });
        }

        self.popups(ctx);

        // Low power, but fast enough that the "Running" timers tick every second.
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Ask the tracker to save its last few seconds, then give it a moment.
        self.state.quit.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1200));
    }
}
// ---------------------------------------------------------------- helpers

fn pct_of(part: i64, total: i64) -> String {
    if total <= 0 {
        "0% of total".to_string()
    } else {
        format!("{:.0}% of total", part as f32 / total as f32 * 100.0)
    }
}

fn nav_item(ui: &mut Ui, th: &Theme, idx: usize, label: &str, selected: bool, animate: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = Rounding::same(th.rounding);
    let sel_t = ui.ctx().animate_bool_with_time(
        ui.id().with(("nav_sel", idx)),
        selected,
        if animate { 0.16 } else { 0.01 },
    );
    let hov_t = ui.ctx().animate_bool_with_time(
        ui.id().with(("nav_hov", idx)),
        resp.hovered() && !selected,
        if animate { 0.12 } else { 0.01 },
    );

    if sel_t > 0.01 {
        let fill = mix(th.side, th.accent, 0.28 * sel_t);
        ui.painter().rect_filled(rect, r, fill);
        let pill_h = (rect.height() - 16.0) * sel_t;
        let cy = rect.center().y;
        ui.painter().rect_filled(
            egui::Rect::from_min_size(pos2(rect.left(), cy - pill_h / 2.0), vec2(4.0, pill_h)),
            Rounding::same(2.0),
            th.accent,
        );
    } else if hov_t > 0.01 {
        ui.painter().rect_filled(rect, r, mix(th.side, th.text, 0.07 * hov_t));
    }
    let color = mix(th.muted, th.text, sel_t.max(hov_t * 0.65));
    ui.painter().text(rect.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(15.0), color);
    resp.clicked()
}

fn activity_list(ui: &mut Ui, th: &Theme, rows: &[AppRow], limit: usize) {
    let shown: Vec<&AppRow> = rows.iter().filter(|r| r.seconds > 0).take(limit).collect();
    if shown.is_empty() {
        ui.label(RichText::new("Nothing recorded yet.").color(th.muted));
        return;
    }
    let max = shown[0].seconds.max(1);
    for r in shown {
        ui.horizontal(|ui| {
            let color = if r.category == "game" { th.game } else { th.app };
            ui.add_sized([170.0, 20.0], egui::Label::new(RichText::new(&r.name).color(th.text)).truncate());
            let w = (ui.available_width() - 80.0).max(40.0);
            bar(ui, th, r.seconds as f32 / max as f32, color, w, 10.0);
            ui.add_sized([70.0, 20.0], egui::Label::new(RichText::new(fmt_dur(r.seconds)).color(th.muted)));
        });
    }
}

fn color_row(ui: &mut Ui, label: &str, color: &mut Color32) {
    ui.label(label);
    ui.color_edit_button_srgba(color);
}

fn random_theme(current: &Theme) -> Theme {
    use egui::ecolor::Hsva;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1_234_567);
    let h = (nanos % 1000) as f32 / 1000.0;
    let c = |h: f32, s: f32, v: f32| {
        let [r, g, b] = Hsva::new(h.rem_euclid(1.0), s, v, 1.0).to_srgb();
        Color32::from_rgb(r, g, b)
    };
    Theme {
        name: "Surprise".to_string(),
        bg: c(h, 0.45, 0.09),
        side: c(h, 0.5, 0.06),
        card: c(h, 0.4, 0.14),
        text: c(h, 0.08, 0.96),
        muted: c(h, 0.18, 0.68),
        accent: c(h, 0.75, 1.0),
        game: c(h + 0.08, 0.7, 1.0),
        app: c(h + 0.5, 0.6, 0.95),
        rounding: current.rounding,
        font_scale: current.font_scale,
        compact: current.compact,
    }
}
