//! Overlay: a compact pill or a full panel on a global shortcut, plus quiet reminders.
//! Compact pill (default when the app opens it by itself): a daily-goal ring, the running game and
//! its live timer. Double-click it to open the full panel. Full panel (default for the shortcut):
//! today's totals, the 7-day strip, the game's "left off" note, and Pause and Open app buttons.
//! Reminders: long-session breaks (Windows alert, opens the full panel), 20-20-20 eye breaks
//! (quiet toast), and a bedtime nudge once a day. The shortcut thread wakes every 40 ms.

use chrono::{Duration as CDur, Local, Timelike};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Id, Layout, Margin, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Ui, ViewportBuilder, ViewportCommand, ViewportId};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

use crate::app::{App, GOOD, WARN};
use crate::db::Db;
use crate::media;
use crate::system;
use crate::theme::Theme;
use crate::tracker::{self, TrackerState};
use crate::widgets::*;

const HOTKEY_ID: i32 = 0x5043;

static ON: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(false);
static HOTKEY: AtomicU64 = AtomicU64::new(0); // (modifiers << 32) | virtual key
static HOTKEY_VER: AtomicU32 = AtomicU32::new(0);
static HOTKEY_FAILED: AtomicBool = AtomicBool::new(false);
static CORNER: AtomicU32 = AtomicU32::new(0); // 0 top-right, 1 top-left, 2 bottom-left, 3 bottom-right
static AUTO_OPEN: AtomicBool = AtomicBool::new(false);
static WIDGETS: AtomicU32 = AtomicU32::new(0b11111); // bit 0 now, 1 today, 2 week, 3 limit, 4 buttons
static MODE: AtomicU32 = AtomicU32::new(2); // what the shortcut opens: 1 pill, 2 full panel
static FORCE_MODE: AtomicU32 = AtomicU32::new(0); // set by reminders and auto-open; 0 = use MODE
static BREAK_MIN: AtomicU64 = AtomicU64::new(0);
static EYE_MIN: AtomicU64 = AtomicU64::new(0);
static GOAL_MIN: AtomicU64 = AtomicU64::new(0);
static BED_HOUR: AtomicU32 = AtomicU32::new(0); // 0 = off
static LAST_START: AtomicI64 = AtomicI64::new(0);
/// (session start, last level) for each kind of interval reminder.
static BREAK: Mutex<(i64, i64)> = Mutex::new((0, 0));
static EYE: Mutex<(i64, i64)> = Mutex::new((0, 0));
static BED_DAY: Mutex<String> = Mutex::new(String::new());

/// Shortcut presets: (label, modifiers, virtual key). Modifiers: Alt 1, Ctrl 2, Shift 4.
pub(crate) const HOTKEYS: &[(&str, u32, u32)] = &[
    ("Ctrl+Shift+O", 0x2 | 0x4, 0x4F),
    ("Ctrl+Alt+O", 0x2 | 0x1, 0x4F),
    ("Alt+`", 0x1, 0xC0),
    ("F9", 0, 0x78),
    ("F10", 0, 0x79),
];

/// Shortcut press: show the overlay if hidden, hide it if shown.
pub(crate) fn toggle() {
    if ON.load(Relaxed) {
        set_on(false);
    } else {
        show_as(0);
    }
}

pub(crate) fn set_on(v: bool) {
    ON.store(v, Relaxed);
    if !v {
        FORCE_MODE.store(0, Relaxed);
    }
}

/// Shows the overlay in a given mode: 1 pill, 2 full panel, 0 = the user's chosen mode.
pub(crate) fn show_as(mode: u32) {
    FORCE_MODE.store(mode, Relaxed);
    ON.store(true, Relaxed);
}

fn pack(mods: u32, vk: u32) -> u64 {
    ((mods as u64) << 32) | vk as u64
}

fn hotkey_label() -> String {
    let packed = HOTKEY.load(Relaxed);
    let (mods, vk) = ((packed >> 32) as u32, packed as u32);
    HOTKEYS
        .iter()
        .find(|h| h.1 == mods && h.2 == vk)
        .map(|h| h.0.to_string())
        .unwrap_or_else(|| "custom".to_string())
}

fn hms(secs: i64) -> String {
    let s = secs.max(0);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// Draws a progress ring: a track circle and an arc from the top, clockwise.
fn ring(painter: &egui::Painter, c: Pos2, r: f32, frac: f32, color: Color32, track: Color32) {
    painter.circle_stroke(c, r, Stroke::new(4.0_f32, track));
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.001 {
        return;
    }
    let steps = 48;
    let start = -std::f32::consts::FRAC_PI_2;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + std::f32::consts::TAU * f * i as f32 / steps as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(4.0_f32, color)));
}

/// Returns true once per `every_secs` of a session (level 1, 2, 3...), resetting for each session.
fn interval_fire(slot: &Mutex<(i64, i64)>, start: i64, every_secs: i64, elapsed: i64) -> bool {
    if every_secs <= 0 {
        return false;
    }
    let level = elapsed / every_secs;
    let Ok(mut r) = slot.lock() else { return false };
    if r.0 != start {
        *r = (start, 0);
    }
    if level >= 1 && level > r.1 {
        r.1 = level;
        true
    } else {
        false
    }
}

/// Loads saved overlay settings and starts the shortcut thread. Call once at startup.
pub(crate) fn start(db: &Db, ctx: egui::Context) {
    let (mods, vk) = db
        .get_setting("overlay_hotkey")
        .and_then(|s| {
            let (a, b) = s.split_once(':')?;
            Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
        })
        .unwrap_or((0x2 | 0x4, 0x4F));
    HOTKEY.store(pack(mods, vk), Relaxed);
    CORNER.store(db.get_setting("overlay_corner").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    AUTO_OPEN.store(db.get_setting("overlay_auto").map(|v| v == "1").unwrap_or(false), Relaxed);
    WIDGETS.store(db.get_setting("overlay_widgets").and_then(|v| v.parse().ok()).unwrap_or(0b11111), Relaxed);
    MODE.store(db.get_setting("overlay_mode").and_then(|v| v.parse().ok()).unwrap_or(2), Relaxed);
    BREAK_MIN.store(db.get_setting("break_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    EYE_MIN.store(db.get_setting("eye_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    GOAL_MIN.store(db.get_setting("daily_goal_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    BED_HOUR.store(db.get_setting("bed_hour").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    thread::spawn(move || hotkey_loop(ctx));
}

/// Registers the shortcut on this thread and watches for WM_HOTKEY. Re-registers when the
/// shortcut changes (HOTKEY_VER is bumped by the settings page).
fn hotkey_loop(ctx: egui::Context) {
    let mut seen = u32::MAX;
    let mut registered = false;
    loop {
        let ver = HOTKEY_VER.load(Relaxed);
        if ver != seen {
            seen = ver;
            unsafe {
                if registered {
                    let _ = UnregisterHotKey(None, HOTKEY_ID);
                    registered = false;
                }
                let packed = HOTKEY.load(Relaxed);
                let (mods, vk) = ((packed >> 32) as u32, packed as u32);
                let ok = RegisterHotKey(None, HOTKEY_ID, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk).is_ok();
                registered = ok;
                HOTKEY_FAILED.store(!ok, Relaxed);
            }
        }
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY {
                    PRESSED.store(true, Relaxed);
                    ctx.request_repaint();
                }
            }
        }
        thread::sleep(Duration::from_millis(40));
    }
}

/// Called every frame from the app: shortcut, reminders, auto-open, and drawing.
pub(crate) fn tick(app: &mut App, ctx: &egui::Context) {
    if PRESSED.swap(false, Relaxed) {
        toggle();
    }
    session_watch(app);
    if ON.load(Relaxed) {
        show(app, ctx);
    }
}

fn session_watch(app: &mut App) {
    // Bedtime: once per day, at or after the chosen hour.
    let now = Local::now();
    let bed = BED_HOUR.load(Relaxed);
    if bed > 0 && now.hour() >= bed {
        let today = now.format("%Y-%m-%d").to_string();
        let mut fired = false;
        if let Ok(mut d) = BED_DAY.lock() {
            if *d != today {
                *d = today;
                fired = true;
            }
        }
        if fired {
            let msg = format!("Bedtime: it is {}. Save your game and rest.", now.format("%H:%M"));
            app.toast(msg.clone());
            show_as(1);
            tracker::popup("Bedtime", &msg);
        }
    }

    let Some(l) = app.live.clone() else {
        if let Ok(mut b) = BREAK.lock() {
            *b = (0, 0);
        }
        if let Ok(mut e) = EYE.lock() {
            *e = (0, 0);
        }
        return;
    };
    let row = app.rows.iter().find(|r| r.key == l.key);
    let name = row.map(|r| r.name.clone()).unwrap_or_else(|| "Session".to_string());
    let is_game = row.map(|r| r.category == "game").unwrap_or(false);

    if l.start != LAST_START.load(Relaxed) {
        LAST_START.store(l.start, Relaxed);
        if AUTO_OPEN.load(Relaxed) && is_game {
            show_as(1);
        }
    }

    let elapsed = now.timestamp() - l.start;
    if interval_fire(&BREAK, l.start, BREAK_MIN.load(Relaxed) as i64 * 60, elapsed) {
        let msg = format!("{name}: {} min in. Time for a short break.", elapsed / 60);
        app.toast(msg.clone());
        tracker::popup("Break reminder", &msg);
        show_as(2);
    }
    // 20-20-20: every 20 minutes, look about 6 m away for 20 s. Quiet: a toast only.
    if interval_fire(&EYE, l.start, EYE_MIN.load(Relaxed) as i64 * 60, elapsed) {
        app.toast("Eye break: look at something about 6 metres away for 20 seconds.");
    }
}

/// Everything the overlay needs, copied out of the app so the window can borrow it.
struct Snap {
    th: Theme,
    name: Option<String>,
    cover: Option<PathBuf>,
    note: String,
    start: Option<i64>,
    today: i64,
    games: i64,
    week: Vec<(String, i64)>,
    limit_min: u64,
    goal_min: u64,
    paused: bool,
    wid: u32,
}

fn gather(app: &App) -> Snap {
    let now = Local::now();
    let (tg, ta) = app.days.get(&now.format("%Y-%m-%d").to_string()).copied().unwrap_or((0, 0));
    let row = app.live.as_ref().and_then(|l| app.rows.iter().find(|r| r.key == l.key));
    let week: Vec<(String, i64)> = (0..7i64)
        .rev()
        .map(|i| {
            let d = now.date_naive() - CDur::days(i);
            let total = app.days.get(&d.format("%Y-%m-%d").to_string()).map(|(g, a)| g + a).unwrap_or(0);
            (d.format("%a").to_string(), total)
        })
        .collect();
    Snap {
        th: app.theme.clone(),
        name: row.map(|r| r.name.clone()),
        cover: row.and_then(|r| media::cover_path(&app.data_dir, r.id)),
        note: row.map(|r| r.note.clone()).unwrap_or_default(),
        start: app.live.as_ref().map(|l| l.start),
        today: tg + ta,
        games: tg,
        week,
        limit_min: app.cfg.game_limit_min,
        goal_min: GOAL_MIN.load(Relaxed),
        paused: app.state.paused.load(Relaxed),
        wid: WIDGETS.load(Relaxed),
    }
}

fn corner_pos(ctx: &egui::Context, w: f32, h: f32) -> Pos2 {
    let s = ctx.screen_rect();
    let m = 18.0_f32;
    match CORNER.load(Relaxed) {
        1 => pos2(s.left() + m, s.top() + m),
        2 => pos2(s.left() + m, s.bottom() - h - m),
        3 => pos2(s.right() - w - m, s.bottom() - h - m),
        _ => pos2(s.right() - w - m, s.top() + m),
    }
}

fn show(app: &mut App, ctx: &egui::Context) {
    let snap = gather(app);
    let force = FORCE_MODE.load(Relaxed);
    let mode = if force != 0 { force } else { MODE.load(Relaxed) };
    let state = app.state.clone();
    if mode == 1 {
        show_compact(ctx, &snap);
    } else {
        show_full(ctx, &snap, &state);
    }
}

fn show_compact(ctx: &egui::Context, snap: &Snap) {
    let th = snap.th.clone();
    let (w, h) = (270.0_f32, 68.0_f32);
    let vb = ViewportBuilder::default()
        .with_title("PC Time Tracker pill")
        .with_decorations(false)
        .with_always_on_top()
        .with_resizable(false)
        .with_inner_size([w, h])
        .with_position(corner_pos(ctx, w, h));
    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay"), vb, |vctx, _class| {
        if vctx.input(|i| i.viewport().close_requested()) {
            set_on(false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(th.card)
                    .rounding(Rounding::same(14.0))
                    .stroke(Stroke::new(1.0_f32, th.accent))
                    .inner_margin(Margin::same(0.0)),
            )
            .show(vctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                if resp.dragged() {
                    vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if resp.double_clicked() {
                    show_as(2);
                }
                let p = ui.painter().clone();
                let cy = rect.center().y;
                let frac = if snap.goal_min > 0 { snap.today as f32 / (snap.goal_min as f32 * 60.0) } else { 0.0 };
                let c = pos2(rect.left() + 36.0, cy);
                ring(&p, c, 21.0, frac, th.accent, th.cell());
                let label = if snap.goal_min > 0 { format!("{:.0}%", (frac * 100.0).min(999.0)) } else { "▶".to_string() };
                p.text(c, Align2::CENTER_CENTER, label, FontId::proportional(11.0), th.text);

                let x = rect.left() + 68.0;
                match (&snap.name, snap.start) {
                    (Some(name), Some(start)) => {
                        let a = ui.input(|i| (i.time as f32 * 5.0).sin() * 0.5 + 0.5);
                        p.circle_filled(pos2(x + 4.0, cy - 9.0), 3.5 + a, GOOD);
                        p.text(pos2(x + 14.0, cy - 9.0), Align2::LEFT_CENTER, name.chars().take(16).collect::<String>(), FontId::proportional(14.0), th.text);
                        p.text(pos2(x, cy + 11.0), Align2::LEFT_CENTER, hms(Local::now().timestamp() - start), FontId::monospace(14.0), GOOD);
                    }
                    _ => {
                        p.text(pos2(x, cy - 9.0), Align2::LEFT_CENTER, "Nothing running", FontId::proportional(13.0), th.muted);
                        p.text(pos2(x, cy + 11.0), Align2::LEFT_CENTER, format!("Today {}", fmt_dur(snap.today)), FontId::proportional(13.0), th.text);
                    }
                }

                // Close button, drawn over the drag area (registered after it, so it wins clicks).
                let xr = Rect::from_min_size(rect.right_top() + vec2(-24.0, 6.0), vec2(18.0, 18.0));
                let xresp = ui.interact(xr, Id::new("ov_close"), Sense::click());
                p.text(xr.center(), Align2::CENTER_CENTER, "×", FontId::proportional(14.0), th.muted);
                if xresp.clicked() {
                    set_on(false);
                }
            });
    });
}

fn show_full(ctx: &egui::Context, snap: &Snap, state: &Arc<TrackerState>) {
    let th = snap.th.clone();
    let (w, h) = (330.0_f32, 320.0_f32);
    let vb = ViewportBuilder::default()
        .with_title("PC Time Tracker overlay")
        .with_decorations(false)
        .with_always_on_top()
        .with_resizable(false)
        .with_inner_size([w, h])
        .with_position(corner_pos(ctx, w, h));
    let wid = snap.wid;
    let on = move |bit: u32| wid & (1u32 << bit) != 0;
    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay"), vb, |vctx, _class| {
        if vctx.input(|i| i.viewport().close_requested()) {
            set_on(false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(th.card)
                    .rounding(Rounding::same(14.0))
                    .stroke(Stroke::new(1.0_f32, th.accent))
                    .inner_margin(Margin::same(14.0)),
            )
            .show(vctx, |ui| {
                ui.horizontal(|ui| {
                    let grip = ui.add(
                        egui::Label::new(RichText::new("PC TIME  ::  OVERLAY").small().strong().color(th.accent)).sense(Sense::drag()),
                    );
                    if grip.dragged() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Hide").clicked() {
                            set_on(false);
                        }
                        if ui.small_button("Pill").on_hover_text("Switch to the small pill").clicked() {
                            show_as(1);
                        }
                    });
                });
                ui.add_space(8.0);

                if on(0) {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(52.0, 72.0), Sense::hover());
                        match &snap.cover {
                            Some(p) => {
                                egui::Image::from_uri(media::uri(p)).fit_to_exact_size(rect.size()).paint_at(ui, rect);
                            }
                            None => {
                                ui.painter().rect_filled(rect, Rounding::same(6.0), th.cell());
                            }
                        }
                        ui.add_space(10.0);
                        ui.vertical(|ui| match snap.start {
                            Some(start) => {
                                let a = ui.input(|i| (i.time as f32 * 5.0).sin() * 0.5 + 0.5);
                                ui.label(
                                    RichText::new("● NOW")
                                        .small()
                                        .strong()
                                        .color(Color32::from_rgba_unmultiplied(74, 222, 128, (170.0 + 85.0 * a) as u8)),
                                );
                                let name = snap.name.clone().unwrap_or_else(|| "Session".to_string());
                                ui.label(RichText::new(name.chars().take(22).collect::<String>()).strong().size(16.0).color(th.text));
                                ui.label(RichText::new(hms(Local::now().timestamp() - start)).monospace().size(24.0).color(GOOD));
                                if !snap.note.is_empty() {
                                    ui.label(RichText::new(format!("Left off: {}", snap.note)).small().color(th.muted));
                                }
                            }
                            None => {
                                ui.label(RichText::new("Nothing running").color(th.muted));
                                ui.label(
                                    RichText::new(if snap.paused { "Tracking is paused" } else { "Waiting for a game or app" })
                                        .small()
                                        .color(th.muted),
                                );
                            }
                        });
                    });
                    ui.add_space(8.0);
                }

                if on(1) {
                    ui.horizontal(|ui| {
                        stat_box(ui, &th, "Today", &fmt_dur(snap.today));
                        stat_box(ui, &th, "Games", &fmt_dur(snap.games));
                        if snap.goal_min > 0 {
                            let pct = snap.today as f32 / (snap.goal_min as f32 * 60.0) * 100.0;
                            stat_box(ui, &th, "Goal", &format!("{pct:.0}%"));
                        }
                    });
                    ui.add_space(8.0);
                }

                if on(2) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                    let painter = ui.painter();
                    let max = snap.week.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;
                    let slot = rect.width() / snap.week.len() as f32;
                    let base = rect.bottom() - 14.0;
                    let full = rect.height() - 16.0;
                    for (i, (label, v)) in snap.week.iter().enumerate() {
                        let x = rect.left() + slot * i as f32 + slot * 0.2;
                        let bw = slot * 0.6;
                        painter.rect_filled(Rect::from_min_size(pos2(x, base - full), vec2(bw, full)), Rounding::same(3.0), th.cell());
                        if *v > 0 {
                            let bh = full * (*v as f32 / max);
                            painter.rect_filled(Rect::from_min_size(pos2(x, base - bh), vec2(bw, bh)), Rounding::same(3.0), th.accent);
                        }
                        painter.text(pos2(x + bw / 2.0, rect.bottom()), Align2::CENTER_BOTTOM, label, FontId::proportional(10.0), th.muted);
                    }
                    ui.add_space(8.0);
                }

                if on(3) && snap.limit_min > 0 {
                    let lim = snap.limit_min as i64 * 60;
                    let frac = (snap.games as f32 / lim as f32).clamp(0.0, 1.0);
                    ui.label(RichText::new(format!("Games limit: {} of {}", fmt_dur(snap.games), fmt_dur(lim))).small().color(th.muted));
                    let w_bar = ui.available_width();
                    bar(ui, &th, frac, if snap.games >= lim { WARN } else { th.game }, w_bar, 10.0);
                    ui.add_space(8.0);
                }

                if on(4) {
                    ui.horizontal(|ui| {
                        let label = if snap.paused { "Resume" } else { "Pause" };
                        if primary_button(ui, &th, label) {
                            state.paused.store(!snap.paused, Relaxed);
                        }
                        if ui.button("Open app").clicked() {
                            system::show_main_window();
                        }
                    });
                }

                ui.add_space(6.0);
                ui.label(RichText::new(format!("Shortcut: {}", hotkey_label())).small().color(th.muted));
            });
    });
}

fn stat_box(ui: &mut Ui, th: &Theme, label: &str, value: &str) {
    egui::Frame::none()
        .fill(th.cell())
        .rounding(Rounding::same(th.rounding))
        .inner_margin(Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).small().color(th.muted));
                ui.label(RichText::new(value).strong().size(16.0).color(th.text));
            });
        });
}

impl App {
    /// Overlay settings: shortcut, corner, what to show, mode, goal, and reminders.
    pub(crate) fn page_overlay(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.add_space(14.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Overlay");
            ui.label(
                RichText::new("A small window on top of your games. Hidden until you press the shortcut. It only opens by itself if you turn on an option below.")
                    .small()
                    .color(th.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let open = ON.load(Relaxed);
                if primary_button(ui, &th, if open { "Hide overlay" } else { "Show overlay now" }) {
                    toggle();
                }
                ui.label(RichText::new(format!("Shortcut: {}", hotkey_label())).color(th.text));
            });
            if HOTKEY_FAILED.load(Relaxed) {
                ui.label(RichText::new("That shortcut is already used by another program. Pick a different one below.").color(WARN));
            }
            ui.add_space(6.0);
            ui.label(RichText::new("The shortcut opens").color(th.muted));
            ui.horizontal_wrapped(|ui| {
                let m = MODE.load(Relaxed);
                if chip(ui, &th, "Full panel", m == 2) {
                    MODE.store(2, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "2");
                }
                if chip(ui, &th, "Small pill", m == 1) {
                    MODE.store(1, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "1");
                }
            });
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Shortcut and position");
            ui.add_space(4.0);
            ui.label(RichText::new("Shortcut").color(th.muted));
            ui.horizontal_wrapped(|ui| {
                let current = HOTKEY.load(Relaxed);
                for (label, mods, vk) in HOTKEYS.iter() {
                    let selected = current == pack(*mods, *vk);
                    if chip(ui, &th, label, selected) {
                        HOTKEY.store(pack(*mods, *vk), Relaxed);
                        HOTKEY_VER.fetch_add(1, Relaxed);
                        let _ = self.db.set_setting("overlay_hotkey", &format!("{mods}:{vk}"));
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Corner").color(th.muted));
            ui.horizontal_wrapped(|ui| {
                let c = CORNER.load(Relaxed);
                for (i, label) in ["Top right", "Top left", "Bottom left", "Bottom right"].iter().enumerate() {
                    if chip(ui, &th, label, c == i as u32) {
                        CORNER.store(i as u32, Relaxed);
                        let _ = self.db.set_setting("overlay_corner", &i.to_string());
                    }
                }
            });
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "What the full panel shows");
            ui.add_space(4.0);
            let mut wid = WIDGETS.load(Relaxed);
            let mut changed = false;
            for (bit, label) in [
                (0u32, "Now playing, live timer and left-off note"),
                (1u32, "Today, games and goal totals"),
                (2u32, "Last 7 days"),
                (3u32, "Game limit bar"),
                (4u32, "Pause and Open app buttons"),
            ] {
                let mut on = wid & (1u32 << bit) != 0;
                if ui.checkbox(&mut on, label).changed() {
                    wid = if on { wid | (1u32 << bit) } else { wid & !(1u32 << bit) };
                    changed = true;
                }
            }
            if changed {
                WIDGETS.store(wid, Relaxed);
                let _ = self.db.set_setting("overlay_widgets", &wid.to_string());
            }
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Goals and reminders");
            ui.add_space(4.0);
            let mut auto = AUTO_OPEN.load(Relaxed);
            if ui.checkbox(&mut auto, "Show the small pill when a game starts").changed() {
                AUTO_OPEN.store(auto, Relaxed);
                let _ = self.db.set_setting("overlay_auto", if auto { "1" } else { "0" });
            }
            let mut goal = GOAL_MIN.load(Relaxed);
            if ui.add(egui::Slider::new(&mut goal, 0..=480).text("Daily goal in minutes of screen time (0 = off)")).changed() {
                GOAL_MIN.store(goal, Relaxed);
                let _ = self.db.set_setting("daily_goal_min", &goal.to_string());
            }
            let mut brk = BREAK_MIN.load(Relaxed);
            if ui.add(egui::Slider::new(&mut brk, 0..=180).text("Break reminder after this many minutes in one session (0 = off)")).changed() {
                BREAK_MIN.store(brk, Relaxed);
                let _ = self.db.set_setting("break_min", &brk.to_string());
            }
            let mut eye = EYE_MIN.load(Relaxed);
            if ui.add(egui::Slider::new(&mut eye, 0..=60).text("Eye break every this many minutes (20-20-20 rule, 0 = off)")).changed() {
                EYE_MIN.store(eye, Relaxed);
                let _ = self.db.set_setting("eye_min", &eye.to_string());
            }
            let mut bed = BED_HOUR.load(Relaxed);
            if ui.add(egui::Slider::new(&mut bed, 0..=23).text("Bedtime reminder at this hour (0 = off)")).changed() {
                BED_HOUR.store(bed, Relaxed);
                let _ = self.db.set_setting("bed_hour", &bed.to_string());
            }
            ui.label(
                RichText::new("Break reminders sound a Windows alert and open the full panel. Eye breaks and bedtime nudges are quieter.")
                    .small()
                    .color(th.muted),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_hotkey_round_trips() {
        let p = pack(0x2 | 0x4, 0x4F);
        assert_eq!((p >> 32) as u32, 0x6);
        assert_eq!(p as u32, 0x4F);
    }

    #[test]
    fn presets_are_unique() {
        for (i, a) in HOTKEYS.iter().enumerate() {
            for b in HOTKEYS.iter().skip(i + 1) {
                assert!(a.1 != b.1 || a.2 != b.2, "duplicate shortcut {}", a.0);
            }
        }
    }

    #[test]
    fn interval_reminders_fire_once_per_level() {
        let slot = Mutex::new((0i64, 0i64));
        assert!(!interval_fire(&slot, 100, 60, 30));
        assert!(interval_fire(&slot, 100, 60, 61));
        assert!(!interval_fire(&slot, 100, 60, 70));
        assert!(interval_fire(&slot, 100, 60, 125));
        assert!(interval_fire(&slot, 200, 60, 61), "a new session starts the count again");
    }
}
