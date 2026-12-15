#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! PC Time Tracker - shows how long you use each program, split into
//! Games, Apps and an Overview of everything.

mod db;
mod detect;
mod tracker;

use chrono::{Duration as ChronoDuration, Local};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Vec2};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use db::{AppRow, Db};
use tracker::TrackerState;

const GAME_COLOR: Color32 = Color32::from_rgb(168, 85, 247); // purple
const APP_COLOR: Color32 = Color32::from_rgb(45, 212, 191); // teal

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Overview,
    Games,
    Apps,
    Settings,
}

#[derive(PartialEq, Clone, Copy)]
enum Range {
    Today,
    Week,
    Month,
}

impl Range {
    fn label(self) -> &'static str {
        match self {
            Range::Today => "Today",
            Range::Week => "7 days",
            Range::Month => "30 days",
        }
    }

    /// (from, to) as YYYY-MM-DD strings, inclusive.
    fn bounds(self) -> (String, String) {
        let today = Local::now().date_naive();
        let back = match self {
            Range::Today => 0,
            Range::Week => 6,
            Range::Month => 29,
        };
        let from = today - ChronoDuration::days(back);
        (
            from.format("%Y-%m-%d").to_string(),
            today.format("%Y-%m-%d").to_string(),
        )
    }
}

enum Action {
    SetCategory(i64, String),
    Delete(i64),
}

struct App {
    db: Db,
    state: Arc<TrackerState>,
    data_dir: PathBuf,
    tab: Tab,
    range: Range,
    rows: Vec<AppRow>,
    week: Vec<(String, i64, i64)>,
    new_input: String,
    idle_minutes: u64,
    last_refresh: Instant,
}

impl App {
    fn refresh(&mut self) {
        let (from, to) = self.range.bounds();
        self.rows = self.db.list_usage(&from, &to).unwrap_or_default();
        let (wf, wt) = Range::Week.bounds();
        self.week = self.db.daily_totals(&wf, &wt).unwrap_or_default();
        self.last_refresh = Instant::now();
    }

    fn add_manual(&mut self, category: &str) {
        let input = self.new_input.trim().trim_matches('"').to_string();
        // Accept either a full path ("C:\Games\X\x.exe") or just a name ("x.exe")
        let (exe, path) = if input.contains('\\') || input.contains('/') {
            (detect::exe_key(&input), input.clone())
        } else {
            (input.to_lowercase(), String::new())
        };
        let exe = if exe.ends_with(".exe") { exe } else { format!("{exe}.exe") };
        if let Ok(id) = self.db.ensure_app(&exe, &path) {
            let _ = self.db.set_category(id, category);
        }
        self.new_input.clear();
        self.refresh();
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        let games: i64 = self.rows.iter().filter(|r| r.category == "game").map(|r| r.seconds).sum();
        let apps: i64 = self.rows.iter().filter(|r| r.category == "app").map(|r| r.seconds).sum();

        ui.columns(3, |cols| {
            stat_card(&mut cols[0], "Total screen time", games + apps, Color32::WHITE);
            stat_card(&mut cols[1], "Games", games, GAME_COLOR);
            stat_card(&mut cols[2], "Apps", apps, APP_COLOR);
        });

        ui.add_space(12.0);
        ui.label(RichText::new("Last 7 days").strong());
        draw_week_chart(ui, &self.week);

        ui.add_space(12.0);
        ui.label(RichText::new(format!("Top activities ({})", self.range.label())).strong());
        let max = self.rows.first().map(|r| r.seconds).unwrap_or(1).max(1);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in self.rows.iter().filter(|r| r.seconds > 0).take(20) {
                ui.horizontal(|ui| {
                    let color = if r.category == "game" { GAME_COLOR } else { APP_COLOR };
                    ui.add_sized([200.0, 22.0], egui::Label::new(RichText::new(&r.name).strong()).truncate());
                    ui.add(
                        egui::ProgressBar::new(r.seconds as f32 / max as f32)
                            .fill(color)
                            .desired_width(ui.available_width() - 90.0)
                            .text(fmt_dur(r.seconds)),
                    );
                });
            }
        });
    }

    /// Shared screen for the Games and Apps tabs.
    fn category_tab(&mut self, ui: &mut egui::Ui, category: &'static str) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_input)
                    .hint_text("Add manually: eldenring.exe or the full path to the .exe")
                    .desired_width(420.0),
            );
            if ui.button("Add").clicked() && !self.new_input.trim().is_empty() {
                self.add_manual(category);
            }
        });
        let hint = if category == "game" {
            "Games are auto-detected from Steam, Epic, GOG, EA and Xbox folders. Add others by hand."
        } else {
            "Every other program you use is tracked here automatically."
        };
        ui.label(RichText::new(hint).small().weak());
        ui.separator();

        let rows: Vec<AppRow> = self.rows.iter().filter(|r| r.category == category).cloned().collect();
        let max = rows.iter().map(|r| r.seconds).max().unwrap_or(1).max(1);
        let mut action: Option<Action> = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            for r in &rows {
                ui.horizontal(|ui| {
                    let color = if r.category == "game" { GAME_COLOR } else { APP_COLOR };
                    ui.add_sized([200.0, 22.0], egui::Label::new(RichText::new(&r.name).strong()).truncate());
                    ui.add(
                        egui::ProgressBar::new(r.seconds as f32 / max as f32)
                            .fill(color)
                            .desired_width(240.0)
                            .text(fmt_dur(r.seconds)),
                    );

                    let mut cat = r.category.clone();
                    egui::ComboBox::from_id_source(("cat", r.id))
                        .selected_text(if cat == "game" { "Game" } else { "App" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut cat, "game".to_string(), "Game");
                            ui.selectable_value(&mut cat, "app".to_string(), "App");
                        });
                    if cat != r.category {
                        action = Some(Action::SetCategory(r.id, cat));
                    }

                    if r.suggested {
                        ui.label(RichText::new("fullscreen - maybe a game?").small().color(Color32::YELLOW));
                    }
                    if ui.small_button("Delete").on_hover_text("Delete this entry and its history").clicked() {
                        action = Some(Action::Delete(r.id));
                    }
                });
            }
            if rows.is_empty() {
                ui.add_space(20.0);
                ui.label("Nothing here yet.");
            }
        });

        if let Some(a) = action {
            match a {
                Action::SetCategory(id, cat) => {
                    let _ = self.db.set_category(id, &cat);
                }
                Action::Delete(id) => {
                    let _ = self.db.delete_app(id);
                }
            }
            self.refresh();
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.add_space(8.0);

        let mut paused = self.state.paused.load(Ordering::Relaxed);
        if ui.checkbox(&mut paused, "Pause tracking").changed() {
            self.state.paused.store(paused, Ordering::Relaxed);
        }

        if ui
            .add(egui::Slider::new(&mut self.idle_minutes, 1..=30).text("Stop counting after idle for (minutes)"))
            .changed()
        {
            self.state.idle_threshold_secs.store(self.idle_minutes * 60, Ordering::Relaxed);
            let _ = self.db.set_setting("idle_minutes", &self.idle_minutes.to_string());
        }

        ui.add_space(12.0);
        ui.label(format!("Data is stored in: {}", self.data_dir.display()));
        ui.label(RichText::new("Tip: to start with Windows, press Win+R, type shell:startup, and put a shortcut to the .exe there.").small().weak());

        ui.add_space(24.0);
        ui.label(RichText::new("Danger zone").color(Color32::LIGHT_RED));
        if ui.button("Erase all usage history (keeps app list)").clicked() {
            let _ = self.db.erase_usage();
            self.refresh();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh();
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("PC Time Tracker");
                ui.separator();
                for (tab, name) in [
                    (Tab::Overview, "Overview"),
                    (Tab::Games, "Games"),
                    (Tab::Apps, "Apps"),
                    (Tab::Settings, "Settings"),
                ] {
                    if ui.selectable_label(self.tab == tab, name).clicked() {
                        self.tab = tab;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let now = self.state.current.lock().map(|s| s.clone()).unwrap_or_default();
                    ui.label(RichText::new(format!("Now: {now}")).weak());
                });
            });
            if self.tab != Tab::Settings {
                ui.horizontal(|ui| {
                    for r in [Range::Today, Range::Week, Range::Month] {
                        if ui.selectable_label(self.range == r, r.label()).clicked() {
                            self.range = r;
                            self.refresh();
                        }
                    }
                });
            }
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Overview => self.overview(ui),
            Tab::Games => self.category_tab(ui, "game"),
            Tab::Apps => self.category_tab(ui, "app"),
            Tab::Settings => self.settings(ui),
        });

        // Low-power: redraw every 2 seconds instead of constantly
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}

fn stat_card(ui: &mut egui::Ui, title: &str, secs: i64, color: Color32) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(title).small().color(Color32::GRAY));
        ui.label(RichText::new(fmt_dur(secs)).size(26.0).strong().color(color));
    });
}

fn draw_week_chart(ui: &mut egui::Ui, week: &[(String, i64, i64)]) {
    let today = Local::now().date_naive();
    let max = week.iter().map(|(_, g, a)| g + a).max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 150.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let slot = rect.width() / 7.0;
    let base = rect.bottom() - 20.0;
    let avail = rect.height() - 30.0;

    for i in 0..7 {
        let day = today - ChronoDuration::days(6 - i);
        let key = day.format("%Y-%m-%d").to_string();
        let (g, a) = week
            .iter()
            .find(|(d, _, _)| *d == key)
            .map(|(_, g, a)| (*g, *a))
            .unwrap_or((0, 0));

        let x = rect.left() + slot * i as f32 + slot * 0.2;
        let bw = slot * 0.6;
        let app_h = avail * a as f32 / max;
        let game_h = avail * g as f32 / max;

        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, base - app_h), Vec2::new(bw, app_h)),
            4.0,
            APP_COLOR,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, base - app_h - game_h), Vec2::new(bw, game_h)),
            4.0,
            GAME_COLOR,
        );
        painter.text(
            egui::pos2(x + bw / 2.0, base + 4.0),
            Align2::CENTER_TOP,
            day.format("%a").to_string(),
            FontId::proportional(12.0),
            Color32::GRAY,
        );
    }
}

fn fmt_dur(secs: i64) -> String {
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

fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PCTimeTracker")
}

fn main() -> eframe::Result {
    let data_dir = data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let db_path = data_dir.join("usage.db");

    let db = Db::open(&db_path).expect("could not open the database");
    let idle_minutes: u64 = db
        .get_setting("idle_minutes")
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);

    let state = Arc::new(TrackerState::new(idle_minutes * 60));
    tracker::spawn(db_path, state.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 680.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "PC Time Tracker",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let mut app = App {
                db,
                state,
                data_dir,
                tab: Tab::Overview,
                range: Range::Today,
                rows: Vec::new(),
                week: Vec::new(),
                new_input: String::new(),
                idle_minutes,
                last_refresh: Instant::now(),
            };
            app.refresh();
            Ok(Box::new(app))
        }),
    )
}
