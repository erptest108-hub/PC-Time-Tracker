//! Games library and Apps page.
//! Games: cover tiles (grid) or rows (list) with favourites, session stats,
//! a live "Running" timer and a Play button that starts the program.
//! Apps: a compact list with friendly names; Windows shell processes are hidden.

use chrono::{DateTime, Local, Utc};
use eframe::egui::{self, vec2, Align, Align2, Color32, FontId, Layout, Margin, Mesh, Rect, RichText, Rounding, Sense, Shape, Stroke, Ui};
use egui::ecolor::Hsva;
use std::path::PathBuf;

use crate::app::{App, GOOD};
use crate::db::AppRow;
use crate::detect;
use crate::theme::{mix, Theme};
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

pub(crate) struct LibState {
    pub view: LibView,
    pub filter: Filter,
    pub sort: SortBy,
    pub search: String,
    pub show_system: bool,
    pub name_input: String,
    pub app_sort_name: bool,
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
        }
    }
}

pub(crate) enum Action {
    SetCategory(i64, String),
    Delete(i64),
    Ignore(i64),
    Rename(i64, String),
    Favorite(i64, bool),
    Launch(String),
}

// ------------------------------------------------------------ small helpers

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

/// Two colours per title, derived from its name, so every game gets its own cover.
fn palette(name: &str) -> (Color32, Color32) {
    let h = (hash(name) % 360) as f32 / 360.0;
    let c = |hue: f32, s: f32, v: f32| {
        let [r, g, b] = Hsva::new(hue.rem_euclid(1.0), s, v, 1.0).to_srgb();
        Color32::from_rgb(r, g, b)
    };
    (c(h, 0.6, 0.7), c(h + 0.09, 0.85, 0.22))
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

/// Generated cover art: gradient + soft circles + initials. Works fully offline.
pub(crate) fn cover(ui: &mut Ui, rect: Rect, name: &str, big: bool) {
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
    let k = rect.height();
    painter.circle_filled(c + vec2(rect.width() * 0.26, -k * 0.22), k * 0.36, Color32::from_white_alpha(26));
    painter.circle_filled(c + vec2(-rect.width() * 0.32, k * 0.34), k * 0.24, Color32::from_white_alpha(20));
    painter.text(
        c,
        Align2::CENTER_CENTER,
        initials(name),
        FontId::proportional(if big { 48.0 } else { 18.0 }),
        Color32::from_white_alpha(240),
    );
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
        .stroke(Stroke::new(1.0, th.border()))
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

/// Green "Running" strip with a live elapsed timer.
fn running_pill(ui: &mut Ui, th: &Theme, elapsed: i64, w: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w.max(90.0), 30.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(8.0), mix(th.card, GOOD, 0.22));
    p.circle_filled(rect.left_center() + vec2(14.0, 0.0), 4.5, GOOD);
    p.text(rect.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, "Running", FontId::proportional(13.0), GOOD);
    p.text(
        rect.right_center() - vec2(10.0, 0.0),
        Align2::RIGHT_CENTER,
        hms(elapsed),
        FontId::monospace(14.0),
        th.text,
    );
}

fn fav_button(ui: &mut Ui, th: &Theme, r: &AppRow, actions: &mut Vec<Action>) {
    let on = r.favorite;
    let text = RichText::new(if on { "★" } else { "☆" })
        .size(16.0)
        .color(if on { Color32::GOLD } else { th.muted });
    if ui.add(egui::Button::new(text).frame(false)).on_hover_text("Favourite").clicked() {
        actions.push(Action::Favorite(r.id, !on));
    }
}

fn row_menu(ui: &mut Ui, r: &AppRow, actions: &mut Vec<Action>) {
    ui.menu_button("⋮", |ui| {
        if ui.button("Rename…").clicked() {
            actions.push(Action::Rename(r.id, r.name.clone()));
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
            actions.push(Action::Delete(r.id));
            ui.close_menu();
        }
    });
}

fn footer(ui: &mut Ui, th: &Theme, r: &AppRow, running: Option<&LiveSession>, now: i64, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if let Some(l) = running {
            running_pill(ui, th, now - l.start, ui.available_width() - 36.0);
        } else if !r.path.is_empty() && primary_button(ui, th, "▶  Play") {
            actions.push(Action::Launch(r.path.clone()));
        }
        row_menu(ui, r, actions);
    });
}

fn game_card(ui: &mut Ui, th: &Theme, r: &AppRow, live: Option<&LiveSession>, now: i64, actions: &mut Vec<Action>) {
    let running = live.filter(|l| l.key == r.key);
    card_with(ui, th, 0.0, |ui| {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 150.0), Sense::hover());
        cover(ui, rect, &r.name, true);
        let star_rect = Rect::from_min_size(rect.right_top() + vec2(-36.0, 8.0), vec2(28.0, 28.0));
        let on = r.favorite;
        let star = RichText::new(if on { "★" } else { "☆" })
            .size(18.0)
            .color(if on { Color32::GOLD } else { Color32::WHITE });
        if ui.put(star_rect, egui::Button::new(star).frame(false)).clicked() {
            actions.push(Action::Favorite(r.id, !on));
        }
        egui::Frame::none().inner_margin(Margin::symmetric(12.0, 10.0)).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(&r.name).strong().size(15.0).color(th.text)).truncate());
            ui.label(
                RichText::new(format!("{} · {}", fmt_dur(r.seconds), plural(r.sessions, "session")))
                    .size(13.0)
                    .color(th.text),
            );
            ui.label(RichText::new(format!("Last played {}", ago(r.last_ts))).small().color(th.muted));
            ui.add_space(8.0);
            footer(ui, th, r, running.as_ref().copied(), now, actions);
        });
    });
}

fn game_row(ui: &mut Ui, th: &Theme, r: &AppRow, live: Option<&LiveSession>, now: i64, actions: &mut Vec<Action>) {
    let running = live.filter(|l| l.key == r.key);
    card_with(ui, th, 10.0, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            cover(ui, rect, &r.name, false);
            ui.vertical(|ui| {
                ui.add_sized(
                    [260.0, 20.0],
                    egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate(),
                );
                ui.label(RichText::new(format!("Last played {}", ago(r.last_ts))).small().color(th.muted));
            });
            ui.add_space(12.0);
            stat(ui, th, &fmt_dur(r.seconds), "played");
            stat(ui, th, &r.sessions.to_string(), "sessions");
            stat(ui, th, &fmt_dur(r.longest), "longest");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                row_menu(ui, r, actions);
                fav_button(ui, th, r, actions);
                if let Some(l) = running {
                    running_pill(ui, th, now - l.start, 150.0);
                } else if !r.path.is_empty() && primary_button(ui, th, "▶  Play") {
                    actions.push(Action::Launch(r.path.clone()));
                }
            });
        });
    });
}

fn app_row(ui: &mut Ui, th: &Theme, r: &AppRow, max: i64, actions: &mut Vec<Action>) {
    card_with(ui, th, 10.0, |ui| {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 5.0, th.app);
            ui.add_sized(
                [230.0, 22.0],
                egui::Label::new(RichText::new(&r.name).strong().color(th.text)).truncate(),
            )
            .on_hover_text(if r.path.is_empty() { r.exe.clone() } else { r.path.clone() });
            let w = (ui.available_width() - 360.0).max(60.0);
            bar(ui, th, r.seconds as f32 / max.max(1) as f32, th.app, w, 12.0);
            ui.add_sized([84.0, 22.0], egui::Label::new(RichText::new(fmt_dur(r.seconds)).color(th.text)));
            ui.add_sized([110.0, 22.0], egui::Label::new(RichText::new(ago(r.last_ts)).small().color(th.muted)));
            let mut cat = r.category.clone();
            egui::ComboBox::from_id_source(("acat", r.id))
                .width(84.0)
                .selected_text(if cat == "game" { "Game" } else { "App" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cat, "game".to_string(), "Game");
                    ui.selectable_value(&mut cat, "app".to_string(), "App");
                });
            if cat != r.category {
                actions.push(Action::SetCategory(r.id, cat));
            }
            row_menu(ui, r, actions);
        });
    });
}

impl App {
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

    pub(crate) fn apply_actions(&mut self, actions: Vec<Action>) {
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
                    self.toast("Stopped tracking. Undo it in Settings > Not tracked.");
                }
                Action::Rename(id, name) => self.renaming = Some((id, name)),
                Action::Favorite(id, on) => {
                    let _ = self.db.set_favorite(id, on);
                }
                Action::Launch(path) => match launch(&path) {
                    Ok(_) => self.toast("Starting…"),
                    Err(e) => self.toast(format!("Could not start it: {e}")),
                },
            }
        }
        self.refresh();
    }

    pub(crate) fn page_games(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let now = now_ts();
        let live: Option<LiveSession> = self.live.clone();
        let running_key: Option<String> = live.as_ref().map(|l| l.key.clone());

        let all: Vec<AppRow> = self.rows.iter().filter(|r| r.category == "game").cloned().collect();
        let played: i64 = all.iter().map(|r| r.seconds).sum();
        let sessions: i64 = all.iter().map(|r| r.sessions).sum();
        let running_name = running_key
            .as_ref()
            .and_then(|k| all.iter().find(|r| &r.key == k))
            .map(|r| r.name.clone());

        ui.horizontal_wrapped(|ui| {
            pill(ui, &th, &format!("{} games", all.len()), th.text);
            pill(ui, &th, &format!("{} played", fmt_dur(played)), th.text);
            pill(ui, &th, &format!("{} sessions", sessions), th.text);
            if let Some(n) = &running_name {
                pill(ui, &th, &format!("● Playing {n}"), GOOD);
            }
        });
        ui.add_space(10.0);

        let mut actions: Vec<Action> = Vec::new();
        card(ui, &th, |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, &th, "＋  Browse for game…") {
                    self.browse("game");
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.search)
                        .hint_text("Search games")
                        .desired_width(220.0),
                );
            });
            ui.label(
                RichText::new(
                    "Drag & drop .exe files onto the window. Steam, Epic, GOG, EA, Xbox, Riot, Rockstar and Unreal games are detected automatically.",
                )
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
                if chip(ui, &th, "▦ Grid", self.lib.view == LibView::Grid) {
                    self.lib.view = LibView::Grid;
                }
                if chip(ui, &th, "☰ List", self.lib.view == LibView::List) {
                    self.lib.view = LibView::List;
                }
                ui.add_space(12.0);
                egui::ComboBox::from_id_source("gsort")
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
        ui.add_space(10.0);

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

        if list.is_empty() {
            card(ui, &th, |ui| {
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    let (title, sub) = if all.is_empty() {
                        ("No games yet", "Browse for a game's .exe, or drop it onto the window. Steam and Epic games are found automatically.")
                    } else {
                        ("Nothing matches", "Try another filter or search.")
                    };
                    ui.label(RichText::new(title).size(18.0).strong().color(th.text));
                    ui.label(RichText::new(sub).color(th.muted));
                });
                ui.add_space(18.0);
            });
        } else if self.lib.view == LibView::Grid {
            let cw = 220.0;
            let gap = 14.0;
            let cols = (((ui.available_width() + gap) / (cw + gap)).floor() as usize).max(1);
            for chunk in list.chunks(cols) {
                ui.horizontal(|ui| {
                    for r in chunk {
                        ui.allocate_ui(vec2(cw, 290.0), |ui| {
                            game_card(ui, &th, r, live.as_ref(), now, &mut actions);
                        });
                    }
                });
                ui.add_space(gap);
            }
        } else {
            for r in &list {
                game_row(ui, &th, r, live.as_ref(), now, &mut actions);
                ui.add_space(6.0);
            }
        }
        self.apply_actions(actions);
    }

    pub(crate) fn page_apps(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let show_system = self.lib.show_system;
        let mut apps: Vec<AppRow> = self
            .rows
            .iter()
            .filter(|r| r.category == "app" && (show_system || !detect::is_system_exe(&r.exe)))
            .cloned()
            .collect();
        let total: i64 = apps.iter().map(|r| r.seconds).sum();
        let suggested: Vec<i64> = apps.iter().filter(|r| r.suggested).map(|r| r.id).collect();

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
            if !suggested.is_empty() {
                pill(ui, &th, &format!("{} may be games", suggested.len()), WARN_COLOR);
            }
        });
        ui.add_space(10.0);

        let mut actions: Vec<Action> = Vec::new();
        card(ui, &th, |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, &th, "＋  Browse for program…") {
                    self.browse("app");
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib.search)
                        .hint_text("Search programs")
                        .desired_width(200.0),
                );
                ui.checkbox(&mut self.lib.show_system, "Show Windows system programs");
                ui.checkbox(&mut self.lib.app_sort_name, "Sort by name");
            });
            ui.label(
                RichText::new("Programs are tracked while they are in the foreground. Windows shell processes (Explorer, Search, Start menu) are hidden.")
                    .small()
                    .color(th.muted),
            );
            if !suggested.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} program(s) ran fullscreen. They may be games.", suggested.len()))
                            .color(WARN_COLOR),
                    );
                    if ui.button("Move them to Games").clicked() {
                        for id in &suggested {
                            actions.push(Action::SetCategory(*id, "game".to_string()));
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
            app_row(ui, &th, r, max, &mut actions);
            ui.add_space(6.0);
        }
        self.apply_actions(actions);
    }
}

const WARN_COLOR: Color32 = Color32::from_rgb(239, 68, 68);
