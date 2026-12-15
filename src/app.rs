//! The application: state, sidebar, and every page.

use chrono::{Datelike, Duration as CDur, Local, NaiveDate};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Margin, RichText, Rounding, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::db::{AppRow, Db, ALL_FROM};
use crate::system::{self, Tray};
use crate::theme::{contrast, mix, Theme};
use crate::tracker::TrackerState;
use crate::widgets::*;

const WARN: Color32 = Color32::from_rgb(239, 68, 68);
const GOOD: Color32 = Color32::from_rgb(74, 222, 128);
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
pub struct Cfg {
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
    pub fn load(db: &Db) -> Cfg {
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

    pub fn push_to_tracker(&self, st: &TrackerState) {
        st.idle_threshold_secs.store(self.idle_minutes * 60, Ordering::Relaxed);
        st.game_limit_secs.store(self.game_limit_min * 60, Ordering::Relaxed);
        st.total_limit_secs.store(self.total_limit_min * 60, Ordering::Relaxed);
        st.limit_popup.store(self.limit_popup, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------- enums

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Overview,
    Games,
    Apps,
    History,
    Insights,
    Appearance,
    Settings,
}

impl Tab {
    const ALL: [Tab; 7] = [Tab::Overview, Tab::Games, Tab::Apps, Tab::History, Tab::Insights, Tab::Appearance, Tab::Settings];
    fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Games => "Games",
            Tab::Apps => "Apps",
            Tab::History => "History",
            Tab::Insights => "Insights",
            Tab::Appearance => "Appearance",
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
            Tab::Settings => "⚙",
        }
    }
    fn has_range(self) -> bool {
        matches!(self, Tab::Overview | Tab::Games | Tab::Apps | Tab::Insights)
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Range {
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

enum Action {
    SetCategory(i64, String),
    Delete(i64),
    Ignore(i64),
    Rename(i64, String),
}

// ---------------------------------------------------------------- app state

pub struct App {
    pub db: Db,
    pub state: Arc<TrackerState>,
    pub data_dir: PathBuf,
    pub theme: Theme,
    pub cfg: Cfg,
    pub tray: Option<Tray>,

    tab: Tab,
    range: Range,
    rows: Vec<AppRow>,
    prev_total: Option<i64>,
    days: HashMap<String, (i64, i64)>, // every day ever recorded: (games, apps)
    hourly: [i64; 24],
    ignored: Vec<AppRow>,

    search: String,
    sort_by_name: bool,
    new_input: String,
    cal_month: NaiveDate,
    selected: NaiveDate,
    day_rows: Vec<AppRow>,

    renaming: Option<(i64, String)>,
    confirm_erase: bool,
    toast: Option<(String, Instant)>,
    last_refresh: Instant,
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
            range: Range::Today,
            rows: Vec::new(),
            prev_total: None,
            days: HashMap::new(),
            hourly: [0; 24],
            ignored: Vec::new(),
            search: String::new(),
            sort_by_name: false,
            new_input: String::new(),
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

    fn refresh(&mut self) {
        let (f, t) = self.range.bounds();
        self.rows = self.db.list_usage(&f, &t).unwrap_or_default();
        self.prev_total = self.range.prev_bounds().map(|(pf, pt)| self.db.total_seconds(&pf, &pt));
        self.hourly = self.db.hourly(&f, &t);
        self.days = self
            .db
            .daily_totals(ALL_FROM, "9999-12-31")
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
        self.last_refresh = Instant::now();
    }

    fn toast(&mut self, msg: impl Into<String>) {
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

    // ------------------------------------------------------------ adding programs

    fn browse(&mut self, category: &str) {
        let title = if category == "game" { "Select game program(s) (.exe)" } else { "Select program(s) (.exe)" };
        if let Some(files) = rfd::FileDialog::new().set_title(title).add_filter("Programs (.exe)", &["exe"]).pick_files() {
            self.add_paths(files, category);
        }
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, category: &str) {
        let (mut added, mut skipped) = (0, 0);
        for p in paths {
            let s = p.to_string_lossy().to_string();
            if !s.to_lowercase().ends_with(".exe") {
                skipped += 1;
                continue;
            }
            if let Ok(id) = self.db.ensure_app(&detect_key(&s), &s) {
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

    fn add_by_name(&mut self, category: &str) {
        let input = self.new_input.trim().trim_matches('"').to_string();
        if input.is_empty() {
            return;
        }
        let (exe, path) = if input.contains('\\') || input.contains('/') {
            (detect_key(&input), input.clone())
        } else {
            (input.to_lowercase(), String::new())
        };
        let exe = if exe.ends_with(".exe") { exe } else { format!("{exe}.exe") };
        if let Ok(id) = self.db.ensure_app(&exe, &path) {
            let _ = self.db.set_category(id, category);
        }
        self.new_input.clear();
        self.toast(format!("Added {exe}"));
        self.refresh();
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

    fn apply_actions(&mut self, actions: Vec<Action>) {
        if actions.is_empty() {
            return;
        }
        for a in actions {
            match a {
                Action::SetCategory(id, c) => {
                    let _ = self.db.set_category(id, &c);
                }
                Action::Delete(id) => {
                    let _ = self.db.delete_app(id);
                }
                Action::Ignore(id) => {
                    let _ = self.db.set_ignored(id, true);
                    self.toast("Won't be tracked anymore. Undo it in Settings > Not tracked.");
                }
                Action::Rename(id, name) => self.renaming = Some((id, name)),
            }
        }
        self.refresh();
    }

    // ------------------------------------------------------------ sidebar & header

    fn sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();
        egui::SidePanel::left("nav")
            .exact_width(216.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(th.side).inner_margin(Margin::same(14.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("◔").size(30.0).color(th.accent));
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.label(RichText::new("PC Time").size(16.0).strong().color(th.text));
                        ui.label(RichText::new("Tracker").size(12.0).color(th.muted));
                    });
                });
                ui.add_space(18.0);

                for tab in Tab::ALL {
                    if nav_item(ui, &th, &format!("{}   {}", tab.icon(), tab.title()), self.tab == tab) {
                        self.tab = tab;
                        self.refresh();
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let paused = self.state.paused.load(Ordering::Relaxed);
                    let now = self.state.current.lock().map(|s| s.clone()).unwrap_or_default();
                    let (dot, text) = match now.as_str() {
                        "Paused" => (UP, "Paused".to_string()),
                        "Idle" => (th.muted, "Idle".to_string()),
                        "-" => (th.muted, "Nothing tracked".to_string()),
                        s => (GOOD, s.to_string()),
                    };
                    let (g, a) = self.day_total(Local::now().date_naive());
                    card_with(ui, &th, 12.0, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(rect.center(), 5.0, dot);
                            ui.add(egui::Label::new(RichText::new(text).strong().color(th.text)).truncate());
                        });
                        ui.label(RichText::new(format!("Today: {}", fmt_dur(g + a))).small().color(th.muted));
                        ui.add_space(4.0);
                        let label = if paused { "Resume tracking" } else { "Pause tracking" };
                        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(label)).clicked() {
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
        let goals = [("Games today", g, self.cfg.game_limit_min * 60, th.game), ("Screen time today", g + a, self.cfg.total_limit_min * 60, th.accent)];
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
                    bar(ui, th, used as f32 / limit as f32, if over { WARN } else { color }, (ui.available_width() - 160.0).max(60.0), 12.0);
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
    }

    // ------------------------------------------------------------ games / apps

    fn category_tab(&mut self, ui: &mut Ui, category: &'static str) {
        let th = self.theme.clone();
        let is_game = category == "game";

        card(ui, &th, |ui| {
            ui.horizontal(|ui| {
                let label = if is_game { "＋  Browse for game…" } else { "＋  Browse for program…" };
                if primary_button(ui, &th, label) {
                    self.browse(category);
                }
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search…").desired_width(200.0));
                egui::ComboBox::from_id_source("sort")
                    .selected_text(if self.sort_by_name { "Sort: Name" } else { "Sort: Most time" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.sort_by_name, false, "Most time");
                        ui.selectable_value(&mut self.sort_by_name, true, "Name");
                    });
            });
            ui.label(
                RichText::new(if is_game {
                    "Tip: you can also drag & drop .exe files onto this window. Games from Steam, Epic, GOG, EA, Xbox, Riot and Rockstar are found automatically."
                } else {
                    "Every other program you use is tracked here automatically. Drag & drop an .exe to add one by hand."
                })
                .small()
                .color(th.muted),
            );
            egui::CollapsingHeader::new("Add by name or path instead").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_input).hint_text("eldenring.exe  or  D:\\Games\\X\\x.exe").desired_width(340.0));
                    if ui.button("Add").clicked() {
                        self.add_by_name(category);
                    }
                });
            });
        });
        ui.add_space(10.0);

        let q = self.search.to_lowercase();
        let mut rows: Vec<AppRow> = self
            .rows
            .iter()
            .filter(|r| r.category == category && (q.is_empty() || r.name.to_lowercase().contains(&q)))
            .cloned()
            .collect();
        if self.sort_by_name {
            rows.sort_by_key(|r| r.name.to_lowercase());
        }
        let max = rows.iter().map(|r| r.seconds).max().unwrap_or(1).max(1);
        let color = if is_game { th.game } else { th.app };
        let mut actions: Vec<Action> = Vec::new();

        for r in &rows {
            card_with(ui, &th, 10.0, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 5.0, color);
                    ui.add_sized([190.0, 22.0], egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate())
                        .on_hover_text(if r.path.is_empty() { r.exe.clone() } else { r.path.clone() });
                    bar(ui, &th, r.seconds as f32 / max as f32, color, (ui.available_width() - 270.0).max(60.0), 12.0);
                    ui.add_sized([74.0, 22.0], egui::Label::new(RichText::new(fmt_dur(r.seconds)).color(th.text)));

                    if r.suggested && !is_game {
                        if ui.small_button("Mark as game?").on_hover_text("Seen running fullscreen").clicked() {
                            actions.push(Action::SetCategory(r.id, "game".into()));
                        }
                    }
                    let mut cat = r.category.clone();
                    egui::ComboBox::from_id_source(("cat", r.id))
                        .width(70.0)
                        .selected_text(if cat == "game" { "Game" } else { "App" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut cat, "game".to_string(), "Game");
                            ui.selectable_value(&mut cat, "app".to_string(), "App");
                        });
                    if cat != r.category {
                        actions.push(Action::SetCategory(r.id, cat));
                    }
                    ui.menu_button("⋮", |ui| {
                        if ui.button("Rename…").clicked() {
                            actions.push(Action::Rename(r.id, r.name.clone()));
                            ui.close_menu();
                        }
                        if ui.button("Stop tracking this program").clicked() {
                            actions.push(Action::Ignore(r.id));
                            ui.close_menu();
                        }
                        if ui.button("Delete (and its history)").clicked() {
                            actions.push(Action::Delete(r.id));
                            ui.close_menu();
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
        if rows.is_empty() {
            card(ui, &th, |ui| {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(if is_game { "No games yet" } else { "Nothing here yet" }).size(18.0).strong().color(th.text));
                    ui.label(RichText::new(if is_game { "Click “Browse for game…” or drop a game's .exe here." } else { "Programs appear as you use them." }).color(th.muted));
                });
                ui.add_space(14.0);
            });
        }
        self.apply_actions(actions);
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
                if ui.button("Jump to first day").on_hover_text(format!("Your history starts {}", f.format("%d %b %Y"))).clicked() {
                    pick = Some(f);
                }
            }
        });
        ui.add_space(6.0);

        // month summary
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
            stat_card(&mut c[1], &th, "Average per active day", if active > 0 { month_total / active } else { 0 }, th.app, Some((format!("{active} active day(s)"), th.muted)));
            let best = month_days.iter().max_by_key(|x| x.1).filter(|x| x.1 > 0).map(|x| (format!("Busiest: {}", x.0.format("%a %d %b")), th.muted));
            stat_card(&mut c[2], &th, "Busiest day", max_day, th.game, best);
        });
        ui.add_space(10.0);

        ui.columns(2, |c| {
            // ---- calendar
            card(&mut c[0], &th, |ui| {
                let offset = if self.cfg.week_monday { first.weekday().num_days_from_monday() } else { first.weekday().num_days_from_sunday() } as usize;
                let names = if self.cfg.week_monday { ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] } else { ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] };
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
                                p.rect_stroke(rect, Rounding::same(th.rounding * 0.7), Stroke::new(2.0, th.text));
                            } else if d == today {
                                p.rect_stroke(rect, Rounding::same(th.rounding * 0.7), Stroke::new(1.5, th.accent));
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

            // ---- selected day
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

        // ---- year heatmap
        card(ui, &th, |ui| {
            section_title(ui, &th, "Past year at a glance");
            ui.label(RichText::new("Darker = more screen time. Click any square to open that day.").small().color(th.muted));
            ui.add_space(6.0);
            let idx_of = |d: NaiveDate| if self.cfg.week_monday { d.weekday().num_days_from_monday() } else { d.weekday().num_days_from_sunday() } as i64;
            let start = today - CDur::days(idx_of(today) + 52 * 7);
            let cols = 53.0;
            let gap = 2.0;
            let cs = ((ui.available_width() - 4.0) / cols - gap).clamp(7.0, 16.0);
            let (rect, _) = ui.allocate_exact_size(vec2(cols * (cs + gap), 7.0 * (cs + gap) + 16.0), Sense::hover());
            let total_days = (today - start).num_days();
            let maxv = (0..=total_days).map(|i| { let (g, a) = self.day_total(start + CDur::days(i)); g + a }).max().unwrap_or(0).max(1);
            for i in 0..=total_days {
                let d = start + CDur::days(i);
                let col = (i / 7) as f32;
                let row = (i % 7) as f32;
                let cell = egui::Rect::from_min_size(pos2(rect.left() + col * (cs + gap), rect.top() + 16.0 + row * (cs + gap)), vec2(cs, cs));
                let (g, a) = self.day_total(d);
                let tot = g + a;
                let fill = if tot > 0 { mix(th.cell(), th.accent, 0.25 + 0.75 * (tot as f32 / maxv as f32).sqrt()) } else { th.cell() };
                ui.painter().rect_filled(cell, Rounding::same(2.0), fill);
                if d == self.selected {
                    ui.painter().rect_stroke(cell, Rounding::same(2.0), Stroke::new(1.5, th.text));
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

        ui.columns(4, |c| {
            stat_card(&mut c[0], &th, "Total tracked (all time)", total, th.accent, Some((format!("{} days recorded", dates.len()), th.muted)));
            stat_card(&mut c[1], &th, "Average per active day", avg, th.app, None);
            let b = best.map(|(d, _)| (d.format("%d %b %Y").to_string(), th.muted));
            stat_card(&mut c[2], &th, "Record day", best.map(|x| x.1).unwrap_or(0), th.game, b);
            card(&mut c[3], &th, |ui| {
                ui.label(RichText::new("Streak (days with activity)").small().color(th.muted));
                ui.label(RichText::new(format!("{current} 🔥")).size(28.0).strong().color(th.accent));
                ui.label(RichText::new(format!("Longest: {longest} day(s)")).small().color(th.muted));
            });
        });
        ui.add_space(10.0);

        // average per weekday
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

    fn page_appearance(&mut self, ui: &mut Ui) {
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
                    ui.painter().rect_stroke(rect, pr, Stroke::new(if selected { 2.5 } else { 1.0 }, if selected { th.accent } else { th.border() }));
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
            if self.theme.name == before.name && !(self.theme.rounding != before.rounding && false) {
                // edited by hand (not a preset click): mark as custom unless the reset/random already renamed it
                if self.theme.name != "Midnight" && self.theme.name != "Surprise" {
                    self.theme.name = "Custom".to_string();
                }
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
            ui.add(egui::Slider::new(&mut self.cfg.idle_minutes, 1..=60).text("Stop counting after idle (minutes)"));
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
            let auto_changed = self.cfg.autostart != before.autostart || (self.cfg.autostart && self.cfg.start_minimized != before.start_minimized);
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
            ui.label(RichText::new(format!("Stored locally in {}", self.data_dir.display())).small().color(th.muted));
            ui.label(RichText::new("Nothing ever leaves your PC. History is kept forever unless you erase it.").small().color(th.muted));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open data folder").clicked() {
                    system::open_folder(&self.data_dir);
                }
                if ui.button("Export history to CSV…").clicked() {
                    self.export_csv();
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
        let Some(path) = rfd::FileDialog::new().set_file_name("pc-time-tracker-history.csv").add_filter("CSV", &["csv"]).save_file() else {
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
        let Some(path) = rfd::FileDialog::new().set_file_name("usage-backup.db").add_filter("Database", &["db"]).save_file() else {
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
            egui::Window::new("Rename").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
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
            egui::Window::new("Erase history?").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.label("This permanently deletes ALL recorded usage, every day, every program.");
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

        if let Some((msg, t)) = &self.toast {
            if t.elapsed() < Duration::from_millis(3800) {
                let msg = msg.clone();
                egui::Area::new(egui::Id::new("toast")).anchor(Align2::RIGHT_BOTTOM, [-20.0, -20.0]).show(ctx, |ui| {
                    card_with(ui, &th, 12.0, |ui| {
                        ui.set_max_width(360.0);
                        ui.label(RichText::new(msg).color(th.text));
                    });
                });
                ctx.request_repaint_after(Duration::from_millis(500));
            } else {
                self.toast = None;
            }
        }
    }
}

// ---------------------------------------------------------------- eframe glue

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh();
        }
        self.handle_drops(ctx);

        // The X button hides the window to the tray instead of quitting.
        if ctx.input(|i| i.viewport().close_requested()) && self.cfg.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            system::hide_main_window();
        }

        let paused = self.state.paused.load(Ordering::Relaxed);
        let (g, a) = self.day_total(Local::now().date_naive());
        if let Some(t) = self.tray.as_mut() {
            t.sync(paused, &format!("PC Time Tracker - today {}", fmt_dur(g + a)));
        }

        self.sidebar(ctx);
        let th = self.theme.clone();
        egui::CentralPanel::default().frame(egui::Frame::none().fill(th.bg).inner_margin(Margin::symmetric(24.0, 18.0))).show(ctx, |ui| {
            self.header(ui);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                match self.tab {
                    Tab::Overview => self.page_overview(ui),
                    Tab::Games => self.category_tab(ui, "game"),
                    Tab::Apps => self.category_tab(ui, "app"),
                    Tab::History => self.page_history(ui),
                    Tab::Insights => self.page_insights(ui),
                    Tab::Appearance => self.page_appearance(ui),
                    Tab::Settings => self.page_settings(ui),
                }
                ui.add_space(20.0);
            });
        });
        self.popups(ctx);

        // Low power: redraw every 2 seconds (input events still repaint instantly).
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Ask the tracker to save its last few seconds, then give it a moment.
        self.state.quit.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1500));
    }
}

// ---------------------------------------------------------------- helpers

fn detect_key(path: &str) -> String {
    crate::detect::exe_key(path)
}

fn pct_of(part: i64, total: i64) -> String {
    if total <= 0 {
        "0% of total".to_string()
    } else {
        format!("{:.0}% of total", part as f32 / total as f32 * 100.0)
    }
}

fn nav_item(ui: &mut Ui, th: &Theme, label: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = Rounding::same(th.rounding);
    if selected {
        ui.painter().rect_filled(rect, r, mix(th.side, th.accent, 0.28));
        ui.painter().rect_filled(egui::Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(4.0, rect.height() - 16.0)), Rounding::same(2.0), th.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, r, mix(th.side, th.text, 0.07));
    }
    let color = if selected { th.text } else { th.muted };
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
            ui.add_sized([150.0, 20.0], egui::Label::new(RichText::new(&r.name).color(th.text)).truncate());
            bar(ui, th, r.seconds as f32 / max as f32, color, (ui.available_width() - 80.0).max(40.0), 10.0);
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
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1234567);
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
