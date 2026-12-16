//! Overlay: precision-clipped two-mode gamer HUD & tactical command drawer.
//! - Uses Win32 `CreateRoundRectRgn` + `SetWindowRgn` so secondary viewports have crisp
//!   rounded edges with zero rectangular corner bleed.
//! - Displays the PC Time Tracker vector emblem + active cover art / extracted .exe icon /
//!   gradient monogram, sticky active-session memory, cursor-dodge fade, and inline notes.

use chrono::{Duration as CDur, Local, Timelike};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Id, Layout, Margin, Pos2, Rect, RichText, Rounding,
    Sense, Shape, Stroke, Ui, ViewportBuilder, ViewportCommand, ViewportId,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, MonitorFromPoint, SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetCursorPos, PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

use crate::app::{App, GOOD, WARN};
use crate::db::Db;
use crate::library::{initials, palette};
use crate::media;
use crate::system;
use crate::theme::{mix, Theme};
use crate::tracker::{self, TrackerState};
use crate::widgets::*;

const HOTKEY_ID: i32 = 0x5043;

static ON: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(false);
static HOTKEY: AtomicU64 = AtomicU64::new(0);
static HOTKEY_VER: AtomicU32 = AtomicU32::new(0);
static HOTKEY_FAILED: AtomicBool = AtomicBool::new(false);
static CORNER: AtomicU32 = AtomicU32::new(0); // 0 top-right, 1 top-left, 2 bottom-left, 3 bottom-right
static AUTO_OPEN: AtomicBool = AtomicBool::new(false);
static CLICK_THROUGH: AtomicBool = AtomicBool::new(true);
static OPACITY_PCT: AtomicU32 = AtomicU32::new(94);
static WIDGETS: AtomicU32 = AtomicU32::new(0b11111);
static MODE: AtomicU32 = AtomicU32::new(2);
static FORCE_MODE: AtomicU32 = AtomicU32::new(0);
static BREAK_MIN: AtomicU64 = AtomicU64::new(0);
static EYE_MIN: AtomicU64 = AtomicU64::new(0);
static GOAL_MIN: AtomicU64 = AtomicU64::new(0);
static BED_HOUR: AtomicU32 = AtomicU32::new(0);
static LAST_START: AtomicI64 = AtomicI64::new(0);

static BREAK: Mutex<(i64, i64)> = Mutex::new((0, 0));
static EYE: Mutex<(i64, i64)> = Mutex::new((0, 0));
static BED_DAY: Mutex<String> = Mutex::new(String::new());
static CUSTOM_POS: Mutex<Option<Pos2>> = Mutex::new(None);
static LAUNCH_TOAST_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
static DRAWER_NOTE: Mutex<(i64, String)> = Mutex::new((0, String::new()));

#[derive(Clone)]
struct CachedActive {
    app_id: Option<i64>,
    name: String,
    cover: Option<PathBuf>,
    icon: Option<PathBuf>,
    note: String,
    start: i64,
    is_game: bool,
    seen_at: Instant,
}

static STICKY_ACTIVE: Mutex<Option<CachedActive>> = Mutex::new(None);

pub(crate) const HOTKEYS: &[(&str, u32, u32)] = &[
    ("Ctrl+Shift+O", 0x2 | 0x4, 0x4F),
    ("Ctrl+Alt+O", 0x2 | 0x1, 0x4F),
    ("Alt+`", 0x1, 0xC0),
    ("F9", 0, 0x78),
    ("F10", 0, 0x79),
];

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
        if let Ok(mut t) = LAUNCH_TOAST_UNTIL.lock() {
            *t = None;
        }
    }
}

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

fn ring(painter: &egui::Painter, c: Pos2, r: f32, frac: f32, color: Color32, track: Color32) {
    painter.circle_stroke(c, r, Stroke::new(3.5_f32, track));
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
    painter.add(Shape::line(pts, Stroke::new(3.5_f32, color)));
}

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
    CLICK_THROUGH.store(db.get_setting("overlay_passthrough").map(|v| v == "1").unwrap_or(true), Relaxed);
    OPACITY_PCT.store(db.get_setting("overlay_opacity").and_then(|v| v.parse().ok()).unwrap_or(94).clamp(25, 100), Relaxed);
    WIDGETS.store(db.get_setting("overlay_widgets").and_then(|v| v.parse().ok()).unwrap_or(0b11111), Relaxed);
    MODE.store(db.get_setting("overlay_mode").and_then(|v| v.parse().ok()).unwrap_or(2), Relaxed);
    BREAK_MIN.store(db.get_setting("break_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    EYE_MIN.store(db.get_setting("eye_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    GOAL_MIN.store(db.get_setting("daily_goal_min").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    BED_HOUR.store(db.get_setting("bed_hour").and_then(|v| v.parse().ok()).unwrap_or(0), Relaxed);
    thread::spawn(move || hotkey_loop(ctx));
}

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

pub(crate) fn tick(app: &mut App, ctx: &egui::Context) {
    if PRESSED.swap(false, Relaxed) {
        toggle();
    }
    session_watch(app);

    let expired_toast = LAUNCH_TOAST_UNTIL
        .lock()
        .ok()
        .and_then(|t| *t)
        .map(|until| Instant::now() >= until)
        .unwrap_or(false);
    if expired_toast {
        if let Ok(mut t) = LAUNCH_TOAST_UNTIL.lock() {
            *t = None;
        }
        if !AUTO_OPEN.load(Relaxed) && FORCE_MODE.load(Relaxed) == 1 {
            set_on(false);
        }
    }

    if ON.load(Relaxed) {
        show(app, ctx);
    }
}

fn session_watch(app: &mut App) {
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
    let has_note = row.map(|r| !r.note.trim().is_empty()).unwrap_or(false);

    if l.start != LAST_START.load(Relaxed) {
        LAST_START.store(l.start, Relaxed);
        if is_game && (AUTO_OPEN.load(Relaxed) || has_note) {
            if !AUTO_OPEN.load(Relaxed) {
                if let Ok(mut t) = LAUNCH_TOAST_UNTIL.lock() {
                    *t = Some(Instant::now() + Duration::from_secs(6));
                }
            }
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
    if interval_fire(&EYE, l.start, EYE_MIN.load(Relaxed) as i64 * 60, elapsed) {
        app.toast("Eye break: look at something about 6 metres away for 20 seconds.");
    }
}

struct Snap {
    th: Theme,
    animate: bool,
    app_id: Option<i64>,
    name: Option<String>,
    cover: Option<PathBuf>,
    icon: Option<PathBuf>,
    note: String,
    start: Option<i64>,
    is_live_now: bool,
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
    let paused = app.state.paused.load(Relaxed);

    let active: Option<(CachedActive, bool)> = if paused {
        if let Ok(mut s) = STICKY_ACTIVE.lock() {
            *s = None;
        }
        None
    } else if let Some(l) = app.live.as_ref() {
        let row = app.rows.iter().find(|r| r.key == l.key);
        let fallback_name = app
            .state
            .current
            .lock()
            .ok()
            .map(|s| s.clone())
            .filter(|s| s != "-" && s != "Idle" && s != "Paused")
            .unwrap_or_else(|| "Active Window".to_string());
        let icon = row.and_then(|r| {
            let p = media::icon_path(&app.data_dir, r.id);
            p.exists().then_some(p)
        });
        let cached = CachedActive {
            app_id: row.map(|r| r.id),
            name: row.map(|r| r.name.clone()).unwrap_or(fallback_name),
            cover: row.and_then(|r| media::cover_path(&app.data_dir, r.id)),
            icon,
            note: row.map(|r| r.note.clone()).unwrap_or_default(),
            start: l.start,
            is_game: row.map(|r| r.category == "game").unwrap_or(false),
            seen_at: Instant::now(),
        };
        if let Ok(mut s) = STICKY_ACTIVE.lock() {
            *s = Some(cached.clone());
        }
        Some((cached, true))
    } else {
        STICKY_ACTIVE
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .filter(|c| c.seen_at.elapsed() <= Duration::from_secs(12))
            .map(|c| (c, false))
    };

    let week: Vec<(String, i64)> = (0..7i64)
        .rev()
        .map(|i| {
            let d = now.date_naive() - CDur::days(i);
            let total = app.days.get(&d.format("%Y-%m-%d").to_string()).map(|(g, a)| g + a).unwrap_or(0);
            (d.format("%a").to_string(), total)
        })
        .collect();

    let (app_id, name, cover, icon, note, start, is_live_now) = match active {
        Some((c, live_now)) => (c.app_id, Some(c.name), c.cover, c.icon, c.note, Some(c.start), live_now),
        None => (None, None, None, None, String::new(), None, false),
    };

    Snap {
        th: app.theme.clone(),
        animate: app.lib.fx.animate,
        app_id,
        name,
        cover,
        icon,
        note,
        start,
        is_live_now,
        today: tg + ta,
        games: tg,
        week,
        limit_min: app.cfg.game_limit_min,
        goal_min: GOAL_MIN.load(Relaxed),
        paused,
        wid: WIDGETS.load(Relaxed),
    }
}

/// Clips the Windows HWND directly to a rounded rectangle in physical pixels so
/// secondary viewports have zero dark/jagged rectangular corner bleed.
fn clip_window_rounded(title: PCWSTR, w_pts: f32, h_pts: f32, radius_pts: f32, ppp: f32) {
    let scale = ppp.max(0.5);
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), title) {
            if !hwnd.0.is_null() {
                let pw = (w_pts * scale).round() as i32;
                let ph = (h_pts * scale).round() as i32;
                let dia = (radius_pts * 2.0 * scale).round() as i32;
                let rgn = CreateRoundRectRgn(0, 0, pw + 1, ph + 1, dia, dia);
                if !rgn.is_invalid() {
                    let _ = SetWindowRgn(hwnd, rgn, true);
                }
            }
        }
    }
}

fn desktop_work_area(ppp: f32) -> Rect {
    let scale = ppp.max(0.5);
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let w = info.rcWork;
            return Rect::from_min_max(
                pos2(w.left as f32 / scale, w.top as f32 / scale),
                pos2(w.right as f32 / scale, w.bottom as f32 / scale),
            );
        }
    }
    Rect::from_min_size(Pos2::ZERO, vec2(1920.0 / scale, 1080.0 / scale))
}

fn target_pos(ctx: &egui::Context, w: f32, h: f32) -> Pos2 {
    if let Ok(custom) = CUSTOM_POS.lock() {
        if let Some(p) = *custom {
            return p;
        }
    }
    let s = desktop_work_area(ctx.pixels_per_point());
    let m = 18.0_f32;
    match CORNER.load(Relaxed) {
        1 => pos2(s.left() + m, s.top() + m),
        2 => pos2(s.left() + m, s.bottom() - h - m),
        3 => pos2(s.right() - w - m, s.bottom() - h - m),
        _ => pos2(s.right() - w - m, s.top() + m),
    }
}

fn cursor_near(rect_screen: Rect, ppp: f32) -> bool {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return false;
    }
    let scale = ppp.max(0.5);
    let cursor = pos2(pt.x as f32 / scale, pt.y as f32 / scale);
    rect_screen.expand(14.0).contains(cursor)
}

fn with_alpha(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * alpha.clamp(0.05, 1.0)) as u8)
}

/// Paints cover art -> extracted .exe icon -> vibrant gradient monogram (never a blank grey box).
fn paint_entity_media(ui: &mut Ui, rect: Rect, th: &Theme, snap: &Snap, rounding: f32) {
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(rounding), mix(th.card, th.accent, 0.14));

    if let Some(p) = &snap.cover {
        egui::Image::from_uri(media::uri(p))
            .rounding(Rounding::same(rounding))
            .fit_to_exact_size(rect.size())
            .paint_at(ui, rect);
        painter.rect_stroke(rect, Rounding::same(rounding), Stroke::new(1.0_f32, th.accent));
        return;
    }

    if let Some(p) = &snap.icon {
        let icon_sz = rect.width().min(rect.height()) * 0.62;
        let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_sz, icon_sz));
        egui::Image::from_uri(media::uri(p)).fit_to_exact_size(icon_rect.size()).paint_at(ui, icon_rect);
        painter.rect_stroke(rect, Rounding::same(rounding), Stroke::new(1.0_f32, th.border()));
        return;
    }

    let title = snap.name.as_deref().unwrap_or("PC");
    let (top, bottom) = palette(title);
    painter.rect_filled(rect, Rounding::same(rounding), mix(top, bottom, 0.45));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(title),
        FontId::proportional(rect.width().min(rect.height()) * 0.36),
        Color32::WHITE,
    );
    painter.rect_stroke(rect, Rounding::same(rounding), Stroke::new(1.0_f32, th.border()));
}

fn show(app: &mut App, ctx: &egui::Context) {
    let snap = gather(app);
    let force = FORCE_MODE.load(Relaxed);
    let mode = if force != 0 { force } else { MODE.load(Relaxed) };
    let state = app.state.clone();
    if mode == 1 {
        show_compact(ctx, &snap);
    } else if let Some(saved_note) = show_full(ctx, &snap, &state) {
        if let Some(id) = snap.app_id {
            let _ = app.db.set_note(id, saved_note.trim());
            app.toast("Saved 'Left off' note from overlay");
            app.refresh();
        }
    }
}

fn show_compact(ctx: &egui::Context, snap: &Snap) {
    let th = snap.th.clone();
    let has_note = !snap.note.trim().is_empty();
    let (w, h) = if has_note { (324.0_f32, 88.0_f32) } else { (308.0_f32, 68.0_f32) };
    let radius = 18.0_f32;
    let pos = target_pos(ctx, w, h);
    let passthrough = CLICK_THROUGH.load(Relaxed);
    let base_alpha = OPACITY_PCT.load(Relaxed) as f32 / 100.0;

    let dodge = passthrough && cursor_near(Rect::from_min_size(pos, vec2(w, h)), ctx.pixels_per_point());
    let alpha = if dodge { 0.18 } else { base_alpha };

    let mut vb = ViewportBuilder::default()
        .with_title("PC Time Tracker pill")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_resizable(false)
        .with_mouse_passthrough(passthrough)
        .with_inner_size([w, h]);
    if CUSTOM_POS.lock().map(|c| c.is_none()).unwrap_or(true) {
        vb = vb.with_position(pos);
    }

    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay"), vb, |vctx, _class| {
        clip_window_rounded(w!("PC Time Tracker pill"), w, h, radius, vctx.pixels_per_point());
        if vctx.input(|i| i.viewport().close_requested()) {
            set_on(false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(with_alpha(th.card, alpha))
                    .rounding(Rounding::same(radius))
                    .stroke(Stroke::new(1.5_f32, with_alpha(th.accent, alpha)))
                    .inner_margin(Margin::same(0.0)),
            )
            .show(vctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                if !passthrough {
                    if resp.dragged() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        if let Some(outer) = vctx.input(|i| i.viewport().outer_rect) {
                            if let Ok(mut c) = CUSTOM_POS.lock() {
                                *c = Some(outer.min);
                            }
                        }
                    }
                    if resp.double_clicked() {
                        show_as(2);
                    }
                }
                let p = ui.painter().clone();
                let time = ui.input(|i| i.time) as f32;
                let top_cy = rect.top() + 34.0;
                let frac = if snap.goal_min > 0 { snap.today as f32 / (snap.goal_min as f32 * 60.0) } else { 0.68 };
                let c = pos2(rect.left() + 34.0, top_cy);

                // Daily goal ring + custom PC Time Tracker emblem inside
                ring(&p, c, 21.0, frac, with_alpha(th.accent, alpha), with_alpha(th.cell(), alpha));
                media::paint_app_logo(
                    &p,
                    c,
                    14.5,
                    with_alpha(th.accent, alpha),
                    with_alpha(th.game, alpha),
                    time,
                    snap.animate && snap.is_live_now,
                );

                let x = rect.left() + 66.0;
                let clock = Local::now().format("%I:%M %p").to_string();
                match (&snap.name, snap.start) {
                    (Some(name), Some(start)) => {
                        let pulse = if snap.animate { (time * 5.0).sin() * 0.5 + 0.5 } else { 0.6 };
                        let status_col = if snap.is_live_now { GOOD } else { th.accent };
                        p.circle_filled(pos2(x + 4.0, top_cy - 10.0), 3.5 + pulse, with_alpha(status_col, alpha));
                        p.text(
                            pos2(x + 14.0, top_cy - 10.0),
                            Align2::LEFT_CENTER,
                            name.chars().take(19).collect::<String>(),
                            FontId::proportional(13.5),
                            with_alpha(th.text, alpha),
                        );
                        p.text(
                            pos2(x, top_cy + 11.0),
                            Align2::LEFT_CENTER,
                            hms(Local::now().timestamp() - start),
                            FontId::monospace(14.5),
                            with_alpha(status_col, alpha),
                        );
                        p.text(
                            pos2(rect.right() - 14.0, top_cy + 11.0),
                            Align2::RIGHT_CENTER,
                            clock,
                            FontId::proportional(11.5),
                            with_alpha(th.muted, alpha),
                        );
                    }
                    _ => {
                        p.text(
                            pos2(x, top_cy - 10.0),
                            Align2::LEFT_CENTER,
                            if snap.paused { "Tracking Paused" } else { "PC Time Tracker" },
                            FontId::proportional(13.0),
                            with_alpha(th.muted, alpha),
                        );
                        p.text(
                            pos2(x, top_cy + 11.0),
                            Align2::LEFT_CENTER,
                            format!("Today {}", fmt_dur(snap.today)),
                            FontId::proportional(13.5),
                            with_alpha(th.text, alpha),
                        );
                        p.text(
                            pos2(rect.right() - 14.0, top_cy + 11.0),
                            Align2::RIGHT_CENTER,
                            clock,
                            FontId::proportional(11.5),
                            with_alpha(th.muted, alpha),
                        );
                    }
                }

                if has_note {
                    let note_line: String = snap.note.trim().chars().take(40).collect();
                    p.text(
                        pos2(rect.left() + 16.0, rect.bottom() - 13.0),
                        Align2::LEFT_CENTER,
                        format!("📌 {note_line}"),
                        FontId::proportional(11.5),
                        with_alpha(th.accent, alpha),
                    );
                }

                if !passthrough {
                    let xr = Rect::from_min_size(rect.right_top() + vec2(-24.0, 6.0), vec2(18.0, 18.0));
                    let xresp = ui.interact(xr, Id::new("ov_close"), Sense::click());
                    p.text(xr.center(), Align2::CENTER_CENTER, "×", FontId::proportional(14.0), with_alpha(th.muted, alpha));
                    if xresp.clicked() {
                        set_on(false);
                    }
                }
            });
    });
}

fn show_full(ctx: &egui::Context, snap: &Snap, state: &Arc<TrackerState>) -> Option<String> {
    let th = snap.th.clone();
    let (w, h) = (368.0_f32, 396.0_f32);
    let radius = 18.0_f32;
    let pos = target_pos(ctx, w, h);
    let mut vb = ViewportBuilder::default()
        .with_title("PC Time Tracker overlay")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_resizable(false)
        .with_mouse_passthrough(false)
        .with_inner_size([w, h]);
    if CUSTOM_POS.lock().map(|c| c.is_none()).unwrap_or(true) {
        vb = vb.with_position(pos);
    }

    let wid = snap.wid;
    let on = move |bit: u32| wid & (1u32 << bit) != 0;
    let mut saved_note: Option<String> = None;

    if let Some(id) = snap.app_id {
        if let Ok(mut buf) = DRAWER_NOTE.lock() {
            if buf.0 != id {
                *buf = (id, snap.note.clone());
            }
        }
    }

    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay"), vb, |vctx, _class| {
        clip_window_rounded(w!("PC Time Tracker overlay"), w, h, radius, vctx.pixels_per_point());
        if vctx.input(|i| i.viewport().close_requested()) {
            set_on(false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(th.card)
                    .rounding(Rounding::same(radius))
                    .stroke(Stroke::new(1.5_f32, th.accent))
                    .inner_margin(Margin::same(16.0)),
            )
            .show(vctx, |ui| {
                let time = ui.input(|i| i.time) as f32;

                // Header with PC Time Tracker brand emblem + clock + mode controls
                ui.horizontal(|ui| {
                    let (logo_rect, grip_logo) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::drag());
                    media::paint_app_logo(
                        ui.painter(),
                        logo_rect.center(),
                        10.0,
                        th.accent,
                        th.game,
                        time,
                        snap.animate && snap.is_live_now,
                    );
                    let grip = ui.add(
                        egui::Label::new(RichText::new("PC TIME TRACKER").small().strong().color(th.accent)).sense(Sense::drag()),
                    );
                    if grip.dragged() || grip_logo.dragged() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        if let Some(outer) = vctx.input(|i| i.viewport().outer_rect) {
                            if let Ok(mut c) = CUSTOM_POS.lock() {
                                *c = Some(outer.min);
                            }
                        }
                    }
                    ui.label(RichText::new(Local::now().format("· %I:%M %p").to_string()).small().color(th.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Hide").clicked() {
                            set_on(false);
                        }
                        if ui.small_button("Pill").on_hover_text("Switch to click-through ambient pill").clicked() {
                            show_as(1);
                        }
                    });
                });
                ui.add_space(10.0);

                if on(0) {
                    egui::Frame::none()
                        .fill(mix(th.card, th.accent, 0.08))
                        .rounding(Rounding::same(12.0))
                        .stroke(Stroke::new(1.0_f32, th.border()))
                        .inner_margin(Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(vec2(54.0, 72.0), Sense::hover());
                                paint_entity_media(ui, rect, &th, snap, 8.0);
                                ui.add_space(12.0);
                                ui.vertical(|ui| match snap.start {
                                    Some(start) => {
                                        let a = if snap.animate { (time * 5.0).sin() * 0.5 + 0.5 } else { 0.7 };
                                        let badge = if snap.is_live_now { "● LIVE SESSION" } else { "◐ ACTIVE RECENTLY" };
                                        let col = if snap.is_live_now { GOOD } else { th.accent };
                                        ui.label(
                                            RichText::new(badge)
                                                .small()
                                                .strong()
                                                .color(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (175.0 + 80.0 * a) as u8)),
                                        );
                                        let name = snap.name.clone().unwrap_or_else(|| "Session".to_string());
                                        ui.label(RichText::new(name.chars().take(23).collect::<String>()).strong().size(16.0).color(th.text));
                                        ui.label(RichText::new(hms(Local::now().timestamp() - start)).monospace().size(24.0).strong().color(col));
                                    }
                                    None => {
                                        ui.label(RichText::new("Ready to track").strong().color(th.text));
                                        ui.label(
                                            RichText::new(if snap.paused { "Tracking is paused" } else { "Switch to any game or app" })
                                                .small()
                                                .color(th.muted),
                                        );
                                    }
                                });
                            });

                            if snap.app_id.is_some() {
                                ui.add_space(8.0);
                                if let Ok(mut buf) = DRAWER_NOTE.lock() {
                                    ui.horizontal(|ui| {
                                        let edit = ui.add(
                                            egui::TextEdit::singleline(&mut buf.1)
                                                .desired_width(244.0)
                                                .hint_text("Where I left off…"),
                                        );
                                        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        if primary_button(ui, &th, "Save") || enter {
                                            saved_note = Some(buf.1.clone());
                                        }
                                    });
                                }
                            }
                        });
                    ui.add_space(10.0);
                }

                if on(1) {
                    ui.horizontal(|ui| {
                        stat_box(ui, &th, "Today", &fmt_dur(snap.today));
                        stat_box(ui, &th, "Games", &fmt_dur(snap.games));
                        if snap.goal_min > 0 {
                            let pct = snap.today as f32 / (snap.goal_min as f32 * 60.0) * 100.0;
                            stat_box(ui, &th, "Daily Goal", &format!("{pct:.0}%"));
                        }
                    });
                    ui.add_space(10.0);
                }

                if on(2) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                    let painter = ui.painter();
                    let max = snap.week.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;
                    let slot = rect.width() / snap.week.len() as f32;
                    let base = rect.bottom() - 15.0;
                    let full = rect.height() - 18.0;
                    for (i, (label, v)) in snap.week.iter().enumerate() {
                        let x = rect.left() + slot * i as f32 + slot * 0.22;
                        let bw = slot * 0.56;
                        painter.rect_filled(Rect::from_min_size(pos2(x, base - full), vec2(bw, full)), Rounding::same(4.0), th.cell());
                        if *v > 0 {
                            let bh = (full * (*v as f32 / max)).max(4.0);
                            painter.rect_filled(Rect::from_min_size(pos2(x, base - bh), vec2(bw, bh)), Rounding::same(4.0), th.accent);
                        }
                        painter.text(pos2(x + bw / 2.0, rect.bottom()), Align2::CENTER_BOTTOM, label, FontId::proportional(10.5), th.muted);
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
                        let label = if snap.paused { "▶ Resume" } else { "⏸ Pause" };
                        if primary_button(ui, &th, label) {
                            state.paused.store(!snap.paused, Relaxed);
                        }
                        if ui.button("Open App").clicked() {
                            system::show_main_window();
                        }
                        if ui.small_button("Reset Pos").clicked() {
                            if let Ok(mut c) = CUSTOM_POS.lock() {
                                *c = None;
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                ui.label(RichText::new(format!("Global Hotkey: {}", hotkey_label())).small().color(th.muted));
            });
    });

    saved_note
}

fn stat_box(ui: &mut Ui, th: &Theme, label: &str, value: &str) {
    egui::Frame::none()
        .fill(th.cell())
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::new(1.0_f32, th.border()))
        .inner_margin(Margin::symmetric(12.0, 7.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).small().color(th.muted));
                ui.label(RichText::new(value).strong().size(16.0).color(th.text));
            });
        });
}

impl App {
    pub(crate) fn page_overlay(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.add_space(14.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "Gamer Overlay HUD");
            ui.label(
                RichText::new("Precision-clipped click-through ambient pill + hotkey-summoned tactical drawer on top of your games.")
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
            ui.label(RichText::new("Shortcut opens").color(th.muted));
            ui.horizontal_wrapped(|ui| {
                let m = MODE.load(Relaxed);
                if chip(ui, &th, "Tactical drawer", m == 2) {
                    MODE.store(2, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "2");
                }
                if chip(ui, &th, "Ambient pill", m == 1) {
                    MODE.store(1, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "1");
                }
            });
            ui.add_space(6.0);
            let mut pt = CLICK_THROUGH.load(Relaxed);
            if ui.checkbox(&mut pt, "Click-through pill mode (mouse passes straight to game + cursor dodge)").changed() {
                CLICK_THROUGH.store(pt, Relaxed);
                let _ = self.db.set_setting("overlay_passthrough", if pt { "1" } else { "0" });
            }
            let mut op = OPACITY_PCT.load(Relaxed);
            if ui.add(egui::Slider::new(&mut op, 25..=100).text("Pill opacity (%)")).changed() {
                OPACITY_PCT.store(op, Relaxed);
                let _ = self.db.set_setting("overlay_opacity", &op.to_string());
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
                        if let Ok(mut pos) = CUSTOM_POS.lock() {
                            *pos = None;
                        }
                        let _ = self.db.set_setting("overlay_corner", &i.to_string());
                    }
                }
            });
        });
        ui.add_space(12.0);

        card(ui, &th, |ui| {
            section_title(ui, &th, "What the tactical drawer shows");
            ui.add_space(4.0);
            let mut wid = WIDGETS.load(Relaxed);
            let mut changed = false;
            for (bit, label) in [
                (0u32, "Now playing, icon/cover, live timer and inline left-off note"),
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
            if ui.checkbox(&mut auto, "Keep ambient pill visible whenever a game is running").changed() {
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
        });
    }
}