//! Overlay: a small always-on-top panel toggled by a global shortcut, plus session reminders.
//! Quiet by design: it appears only when you press the shortcut, or when you turn on
//! "open when a game starts". It redraws about once a second and does nothing while hidden.
//! The shortcut is registered on a small background thread with RegisterHotKey, so it works
//! while a game has focus.

use chrono::{Duration as CDur, Local};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Margin, Rect, RichText, Rounding, Sense, Stroke, Ui, ViewportBuilder, ViewportCommand, ViewportId};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

use crate::app::{App, GOOD, WARN};
use crate::db::Db;
use crate::media;
use crate::system;
use crate::tracker;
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
static BREAK_MIN: AtomicU64 = AtomicU64::new(0);
static LAST_START: AtomicI64 = AtomicI64::new(0);
/// (session start, last reminder level) for the session currently running.
static REMINDER: Mutex<(i64, i64)> = Mutex::new((0, 0));

/// Shortcut presets: (label, modifiers, virtual key). Modifiers: Alt 1, Ctrl 2, Shift 4.
pub(crate) const HOTKEYS: &[(&str, u32, u32)] = &[
    ("Ctrl+Shift+O", 0x2 | 0x4, 0x4F),
    ("Ctrl+Alt+O", 0x2 | 0x1, 0x4F),
    ("Alt+`", 0x1, 0xC0),
    ("F9", 0, 0x78),
    ("F10", 0, 0x79),
];

pub(crate) fn toggle() {
    ON.fetch_xor(true, Relaxed);
}

pub(crate) fn set_on(v: bool) {
    ON.store(v, Relaxed);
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
    BREAK_MIN.store(db.get_setting("break_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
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

/// Called every frame from the app. Handles the shortcut, reminders, auto-open, and drawing.
pub(crate) fn tick(app: &mut App, ctx: &egui::Context) {
    if PRESSED.swap(false, Relaxed) {
        toggle();
    }
    session_watch(app);
    if ON.load(Relaxed) {
        show(app, ctx);
    }
}

/// Auto-open when a game starts, and break reminders for long sessions.
fn session_watch(app: &mut App) {
    let Some(l) = app.live.clone() else {
        if let Ok(mut r) = REMINDER.lock() {
            *r = (0, 0);
        }
        return;
    };
    let row = app.rows.iter().find(|r| r.key == l.key);
    let name = row.map(|r| r.name.clone()).unwrap_or_else(|| "Session".to_string());
    let is_game = row.map(|r| r.category == "game").unwrap_or(false);

    if l.start != LAST_START.load(Relaxed) {
        LAST_START.store(l.start, Relaxed);
        if AUTO_OPEN.load(Relaxed) && is_game {
            set_on(true);
        }
    }

    let every = BREAK_MIN.load(Relaxed) as i64 * 60;
    if every <= 0 {
        return;
    }
    let elapsed = Local::now().timestamp() - l.start;
    let mut reminder: Option<String> = None;
    if let Ok(mut r) = REMINDER.lock() {
        if r.0 != l.start {
            *r = (l.start, 0);
        }
        let level = elapsed / every;
        if level >= 1 && level > r.1 {
            r.1 = level;
            reminder = Some(format!("{name}: {} min in. Time for a short break.", elapsed / 60));
        }
    }
    if let Some(msg) = reminder {
        app.toast(msg.clone());
        tracker::popup("Break reminder", &msg);
        set_on(true);
    }
}

/// Draws the overlay in its own small always-on-top window.
fn show(app: &mut App, ctx: &egui::Context) {
    let th = app.theme.clone();
    let screen = ctx.screen_rect();
    let (w, h) = (330.0_f32, 300.0_f32);
    let m = 18.0_f32;
    let pos = match CORNER.load(Relaxed) {
        1 => pos2(screen.left() + m, screen.top() + m),
        2 => pos2(screen.left() + m, screen.bottom() - h - m),
        3 => pos2(screen.right() - w - m, screen.bottom() - h - m),
        _ => pos2(screen.right() - w - m, screen.top() + m),
    };

    let now = Local::now();
    let today = now.format("%Y-%m-%d").to_string();
    let (tg, ta) = app.days.get(&today).copied().unwrap_or((0, 0));
    let live = app.live.clone();
    let live_row = live.as_ref().and_then(|l| app.rows.iter().find(|r| r.key == l.key));
    let live_name = live_row.map(|r| r.name.clone());
    let live_cover = live_row.and_then(|r| media::cover_path(&app.data_dir, r.id));
    let week: Vec<(String, i64)> = (0..7i64)
        .rev()
        .map(|i| {
            let d = now.date_naive() - CDur::days(i);
            let total = app.days.get(&d.format("%Y-%m-%d").to_string()).map(|(g, a)| g + a).unwrap_or(0);
            (d.format("%a").to_string(), total)
        })
        .collect();
    let limit_min = app.cfg.game_limit_min;
    let paused = app.state.paused.load(Relaxed);
    let state = app.state.clone();
    let wid = WIDGETS.load(Relaxed);
    let on = move |bit: u32| wid & (1u32 << bit) != 0;

    let viewport = ViewportBuilder::default()
        .with_title("PC Time Tracker overlay")
        .with_decorations(false)
        .with_always_on_top()
        .with_resizable(false)
        .with_inner_size([w, h])
        .with_position([pos.x, pos.y]);

    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay"), viewport, |vctx, _class| {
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
                // Header: drag it by the title, hide it with the button.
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
                    });
                });
                ui.add_space(8.0);

                if on(0) {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(52.0, 72.0), Sense::hover());
                        match &live_cover {
                            Some(p) => {
                                egui::Image::from_uri(media::uri(p)).fit_to_exact_size(rect.size()).paint_at(ui, rect);
                            }
                            None => {
                                ui.painter().rect_filled(rect, Rounding::same(6.0), th.cell());
                            }
                        }
                        ui.add_space(10.0);
                        ui.vertical(|ui| match (&live_name, &live) {
                            (Some(name), Some(l)) => {
                                let a = ui.input(|i| (i.time as f32 * 5.0).sin() * 0.5 + 0.5);
                                ui.label(
                                    RichText::new("● NOW")
                                        .small()
                                        .strong()
                                        .color(Color32::from_rgba_unmultiplied(74, 222, 128, (170.0 + 85.0 * a) as u8)),
                                );
                                let short: String = name.chars().take(22).collect();
                                ui.label(RichText::new(short).strong().size(16.0).color(th.text));
                                ui.label(
                                    RichText::new(hms(Local::now().timestamp() - l.start))
                                        .monospace()
                                        .size(24.0)
                                        .color(GOOD),
                                );
                            }
                            _ => {
                                ui.label(RichText::new("Nothing running").color(th.muted));
                                ui.label(
                                    RichText::new(if paused { "Tracking is paused" } else { "Waiting for a game or app" })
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
                        stat_box(ui, &th, "Today", &fmt_dur(tg + ta));
                        stat_box(ui, &th, "Games", &fmt_dur(tg));
                    });
                    ui.add_space(8.0);
                }

                if on(2) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                    let painter = ui.painter();
                    let max = week.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;
                    let slot = rect.width() / week.len() as f32;
                    let base = rect.bottom() - 14.0;
                    let full = rect.height() - 16.0;
                    for (i, (label, v)) in week.iter().enumerate() {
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

                if on(3) && limit_min > 0 {
                    let lim = limit_min as i64 * 60;
                    let frac = (tg as f32 / lim as f32).clamp(0.0, 1.0);
                    ui.label(
                        RichText::new(format!("Games limit: {} of {}", fmt_dur(tg), fmt_dur(lim)))
                            .small()
                            .color(th.muted),
                    );
                    let w_bar = ui.available_width();
                    bar(ui, &th, frac, if tg >= lim { WARN } else { th.game }, w_bar, 10.0);
                    ui.add_space(8.0);
                }

                if on(4) {
                    ui.horizontal(|ui| {
                        let label = if paused { "Resume" } else { "Pause" };
                        if primary_button(ui, &th, label) {
                            state.paused.store(!paused, Relaxed);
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

fn stat_box(ui: &mut Ui, th: &crate::theme::Theme, label: &str, value: &str) {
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
    /// Overlay settings tab: shortcut, corner, what to show, reminders, and auto-open.
    pub(crate) fn page_overlay(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.add_space(14.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Overlay");
            ui.label(
                RichText::new("A small window that stays on top of your games. It stays hidden until you press the shortcut. It only opens by itself if you turn on the option below.")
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
            section_title(ui, &th, "What to show");
            ui.add_space(4.0);
            let mut wid = WIDGETS.load(Relaxed);
            let mut changed = false;
            for (bit, label) in [
                (0u32, "Now playing and live timer"),
                (1u32, "Today and games totals"),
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
            section_title(ui, &th, "Automatic");
            ui.add_space(4.0);
            let mut auto = AUTO_OPEN.load(Relaxed);
            if ui.checkbox(&mut auto, "Open the overlay when a game starts").changed() {
                AUTO_OPEN.store(auto, Relaxed);
                let _ = self.db.set_setting("overlay_auto", if auto { "1" } else { "0" });
            }
            let mut brk = BREAK_MIN.load(Relaxed);
            if ui
                .add(egui::Slider::new(&mut brk, 0..=180).text("Break reminder after this many minutes in one session (0 = off)"))
                .changed()
            {
                BREAK_MIN.store(brk, Relaxed);
                let _ = self.db.set_setting("break_min", &brk.to_string());
            }
            ui.label(
                RichText::new("A reminder shows a Windows alert with its sound, and opens the overlay.")
                    .small()
                    .color(th.muted),
            );
        });
        let _ = Align::Center;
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
}
