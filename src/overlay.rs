//! Two-mode Windows overlay HUD: click-through ambient pill + tactical drawer.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Duration as CDur, Local};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Id, Layout, Margin, Pos2, Rect, RichText,
    Rounding, Sense, Stroke, Ui, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, HGDIOBJ, SetWindowRgn};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey, VK_F8, VK_F9, VK_F10, VK_G, VK_O, VK_T,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetCursorPos, GetSystemMetrics, MSG, PM_REMOVE, PeekMessageW,
    SM_CXSCREEN, SM_CYSCREEN, TranslateMessage, WM_HOTKEY,
};
use windows::core::{PCWSTR, w};

use crate::app::App;
use crate::db::Db;
use crate::theme::Theme;
use crate::tracker::TrackerState;
use crate::{media, system};

// ------------------------------------------------------------ Constants & State

const TOAST_DUR: Duration = Duration::from_secs(7);

const fn pack(mods: u32, vk: u32) -> u64 {
    ((mods as u64) << 32) | (vk as u64)
}

const HOTKEYS: &[(&str, u32, u32)] = &[
    ("Ctrl+Shift+O", MOD_CONTROL.0 | MOD_SHIFT.0, VK_O.0 as u32),
    ("Ctrl+Shift+G", MOD_CONTROL.0 | MOD_SHIFT.0, VK_G.0 as u32),
    ("Ctrl+Alt+T", MOD_CONTROL.0 | MOD_ALT.0, VK_T.0 as u32),
    ("Ctrl+Alt+O", MOD_CONTROL.0 | MOD_ALT.0, VK_O.0 as u32),
    ("Alt+Shift+O", MOD_ALT.0 | MOD_SHIFT.0, VK_O.0 as u32),
    ("Ctrl+Shift+F9", MOD_CONTROL.0 | MOD_SHIFT.0, VK_F9.0 as u32),
    ("F8", 0, VK_F8.0 as u32),
    ("F9", 0, VK_F9.0 as u32),
    ("F10", 0, VK_F10.0 as u32),
];

static ON: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU32 = AtomicU32::new(2); // 1 = pill, 2 = drawer
static FORCE_MODE: AtomicU32 = AtomicU32::new(0); // 0 = use MODE
static CLICK_THROUGH: AtomicBool = AtomicBool::new(true);
static OPACITY_PCT: AtomicU32 = AtomicU32::new(88);
static CORNER: AtomicU32 = AtomicU32::new(0); // 0=TR, 1=TL, 2=BL, 3=BR
static WIDGETS: AtomicU32 = AtomicU32::new(0b1_1111);
static AUTO_OPEN: AtomicBool = AtomicBool::new(false);

static GOAL_MIN: AtomicU32 = AtomicU32::new(0);
static BREAK_MIN: AtomicU32 = AtomicU32::new(0);
static EYE_MIN: AtomicU32 = AtomicU32::new(0);
static BED_HOUR: AtomicU32 = AtomicU32::new(0);

static HOTKEY: AtomicU64 = AtomicU64::new(pack(MOD_CONTROL.0 | MOD_SHIFT.0, VK_O.0 as u32));
static HOTKEY_VER: AtomicU32 = AtomicU32::new(0);
static HOTKEY_FAILED: AtomicBool = AtomicBool::new(false);

static PILL_NEEDS_POS: AtomicBool = AtomicBool::new(true);
static DRAWER_NEEDS_POS: AtomicBool = AtomicBool::new(true);

static PILL_ALPHA: Mutex<f32> = Mutex::new(0.88);
static LAUNCH_TOAST_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
static DRAWER_NOTE: Mutex<(i64, String, bool)> = Mutex::new((-1, String::new(), false));
static LAST_DRAWER_SIZE: Mutex<(u32, u32)> = Mutex::new((0, 0));
static CUSTOM_POS: Mutex<Option<Pos2>> = Mutex::new(None);
static CTX: Mutex<Option<egui::Context>> = Mutex::new(None);
static LAST_CLIP: Mutex<[(isize, i32, i32, i32); 2]> = Mutex::new([(0, 0, 0, 0); 2]);

// ------------------------------------------------------------ Snapshot & Palette

struct Snap {
    th: Theme,
    animate: bool,
    chameleon: bool,
    app_id: Option<i64>,
    name: Option<String>,
    cover: Option<String>,
    icon: Option<String>,
    note: String,
    start: Option<i64>,
    is_live_now: bool,
    is_game: bool,
    today: i64,
    games: i64,
    week: Vec<(String, i64)>,
    limit_min: u32,
    goal_min: u32,
    paused: bool,
    wid: u32,
}

impl Snap {
    fn tint(&self, pal: &Pal) -> Color32 {
        if self.is_game {
            if self.chameleon {
                mix(pal.game, pal.accent_alt, 0.22)
            } else {
                pal.game
            }
        } else {
            pal.accent
        }
    }

    fn ring_progress(&self, now_ts: i64) -> f32 {
        if let Some(start) = self.start {
            if self.is_game && self.limit_min > 0 {
                return (self.games as f32 / (self.limit_min as f32 * 60.0)).clamp(0.0, 1.0);
            }
            if self.goal_min > 0 {
                return (self.today as f32 / (self.goal_min as f32 * 60.0)).clamp(0.0, 1.0);
            }
            return (((now_ts - start).max(0) % 3600) as f32 / 3600.0).clamp(0.04, 1.0);
        }
        if self.goal_min > 0 {
            (self.today as f32 / (self.goal_min as f32 * 60.0)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

struct Pal {
    is_light: bool,
    glow_strength: f32,
    reduce_motion: bool,
    scale: f32,
    rounding: f32,
    card: Color32,
    well: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent_alt: Color32,
    game: Color32,
    good: Color32,
    warn: Color32,
}

impl Pal {
    // VERIFY: Map these fields to your exact `crate::theme::Theme` fields from `src/theme.rs`.
    fn from_theme(th: &Theme) -> Self {
        let is_light = {
            let [r, g, b, _] = th.bg.to_srgba_unmultiplied();
            0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 140.0
        };
        Self {
            is_light,
            glow_strength: 0.75,
            reduce_motion: false,
            scale: 1.0,
            rounding: 12.0,
            card: th.card,
            well: if is_light {
                mix(th.card, Color32::BLACK, 0.05)
            } else {
                mix(th.card, Color32::WHITE, 0.04)
            },
            border: th.border(),
            text: th.text,
            muted: th.muted,
            accent: th.accent,
            accent_alt: mix(th.accent, th.game, 0.5),
            game: th.game,
            good: Color32::from_rgb(56, 200, 128),
            warn: Color32::from_rgb(245, 168, 62),
        }
    }

    fn glow(&self, col: Color32, a: f32) -> Color32 {
        with_alpha(col, a * self.glow_strength.clamp(0.0, 1.0))
    }

    fn fid(&self, sz: f32) -> FontId {
        FontId::proportional(sz * self.scale)
    }

    fn mono(&self, sz: f32) -> FontId {
        FontId::monospace(sz * self.scale)
    }
}

// ------------------------------------------------------------ Public Entrypoints

pub fn start(db: &Db, ctx: egui::Context) {
    if let Some(v) = db.get_setting("overlay_mode").and_then(|s| s.parse::<u32>().ok()) {
        MODE.store(v.clamp(1, 2), Relaxed);
    }
    if let Some(v) = db.get_setting("overlay_passthrough") {
        CLICK_THROUGH.store(v == "1", Relaxed);
    }
    if let Some(v) = db.get_setting("overlay_opacity").and_then(|s| s.parse::<u32>().ok()) {
        OPACITY_PCT.store(v.clamp(25, 100), Relaxed);
        if let Ok(mut a) = PILL_ALPHA.lock() {
            *a = v.clamp(25, 100) as f32 / 100.0;
        }
    }
    if let Some(v) = db.get_setting("overlay_hotkey") {
        let mut parts = v.split(':');
        if let (Some(m), Some(k)) = (
            parts.next().and_then(|s| s.parse::<u32>().ok()),
            parts.next().and_then(|s| s.parse::<u32>().ok()),
        ) {
            HOTKEY.store(pack(m, k), Relaxed);
        }
    }
    if let Some(v) = db.get_setting("overlay_corner").and_then(|s| s.parse::<u32>().ok()) {
        CORNER.store(v.min(3), Relaxed);
    }
    if let Some(v) = db.get_setting("overlay_widgets").and_then(|s| s.parse::<u32>().ok()) {
        WIDGETS.store(v, Relaxed);
    }
    if let Some(v) = db.get_setting("overlay_auto") {
        AUTO_OPEN.store(v == "1", Relaxed);
    }
    if let Some(v) = db.get_setting("daily_goal_min").and_then(|s| s.parse::<u32>().ok()) {
        GOAL_MIN.store(v.min(480), Relaxed);
    }
    if let Some(v) = db.get_setting("break_min").and_then(|s| s.parse::<u32>().ok()) {
        BREAK_MIN.store(v.min(180), Relaxed);
    }
    if let Some(v) = db.get_setting("eye_min").and_then(|s| s.parse::<u32>().ok()) {
        EYE_MIN.store(v.min(60), Relaxed);
    }
    if let Some(v) = db.get_setting("bed_hour").and_then(|s| s.parse::<u32>().ok()) {
        BED_HOUR.store(v.min(23), Relaxed);
    }

    if let Ok(mut slot) = CTX.lock() {
        *slot = Some(ctx);
    }

    std::thread::spawn(hotkey_loop);
}

pub fn tick(app: &mut App, ctx: &egui::Context) {
    let toast_active = LAUNCH_TOAST_UNTIL
        .lock()
        .ok()
        .and_then(|mut t| {
            if let Some(until) = *t {
                if Instant::now() < until {
                    return Some(true);
                }
                *t = None;
            }
            Some(false)
        })
        .unwrap_or(false);

    if ON.load(Relaxed) {
        show(app, ctx);
        return;
    }

    if toast_active || AUTO_OPEN.load(Relaxed) {
        let snap = gather(app);
        if toast_active || (snap.is_live_now && snap.is_game) {
            show_compact(ctx, &snap);
        }
    }
}

// ------------------------------------------------------------ Controls & Hotkey Thread

fn request_repaint() {
    if let Ok(guard) = CTX.lock() {
        if let Some(ctx) = guard.as_ref() {
            ctx.request_repaint();
        }
    }
}

fn set_on(on: bool) {
    ON.store(on, Relaxed);
    if on {
        PILL_NEEDS_POS.store(true, Relaxed);
        DRAWER_NEEDS_POS.store(true, Relaxed);
    } else {
        FORCE_MODE.store(0, Relaxed);
        if let Ok(mut t) = LAUNCH_TOAST_UNTIL.lock() {
            *t = None;
        }
    }
    request_repaint();
}

fn show_as(mode: u32) {
    FORCE_MODE.store(mode, Relaxed);
    ON.store(true, Relaxed);
    if mode == 1 {
        PILL_NEEDS_POS.store(true, Relaxed);
    } else {
        DRAWER_NEEDS_POS.store(true, Relaxed);
    }
    request_repaint();
}

fn toggle() {
    if ON.load(Relaxed) {
        set_on(false);
    } else {
        FORCE_MODE.store(0, Relaxed);
        ON.store(true, Relaxed);
        if MODE.load(Relaxed) == 1 {
            PILL_NEEDS_POS.store(true, Relaxed);
        } else {
            DRAWER_NEEDS_POS.store(true, Relaxed);
        }
        request_repaint();
    }
}

fn hotkey_label() -> String {
    let cur = HOTKEY.load(Relaxed);
    for (label, mods, vk) in HOTKEYS {
        if pack(*mods, *vk) == cur {
            return (*label).to_string();
        }
    }
    "Ctrl+Shift+O".to_string()
}

fn invalidate_viewport_caches() {
    if let Ok(mut s) = LAST_DRAWER_SIZE.lock() {
        *s = (0, 0);
    }
    if let Ok(mut c) = LAST_CLIP.lock() {
        *c = [(0, 0, 0, 0); 2];
    }
    PILL_NEEDS_POS.store(true, Relaxed);
    DRAWER_NEEDS_POS.store(true, Relaxed);
}

fn register_current_hotkey() -> bool {
    let packed = HOTKEY.load(Relaxed);
    let mods = (packed >> 32) as u32;
    let vk = (packed & 0xFFFF_FFFF) as u32;
    unsafe {
        let _ = UnregisterHotKey(HWND::default(), 1);
        let ok = RegisterHotKey(HWND::default(), 1, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, vk).is_ok();
        HOTKEY_FAILED.store(!ok, Relaxed);
        crate::perf::note(&format!("overlay: shortcut mods={mods} vk={vk:#x} registered={ok}"));
        ok
    }
}

fn hotkey_loop() {
    let mut ver = HOTKEY_VER.load(Relaxed);
    register_current_hotkey();
    let mut msg = MSG::default();
    loop {
        let cur_ver = HOTKEY_VER.load(Relaxed);
        if cur_ver != ver {
            ver = cur_ver;
            register_current_hotkey();
        }
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY && msg.wParam.0 == 1 {
                    crate::perf::note("overlay: shortcut pressed");
                    toggle();
                } else {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

// ------------------------------------------------------------ Win32 Window Helpers

fn clip_window_rounded(title: PCWSTR, w: f32, h: f32, radius: f32, ppp: f32) {
    let ppp = ppp.max(1.0);
    let pw = (w * ppp).round() as i32;
    let ph = (h * ppp).round() as i32;
    let diam = (radius * 2.0 * ppp).round() as i32;
    let slot = if w < 350.0 { 0 } else { 1 };

    let hwnd = match unsafe { FindWindowW(PCWSTR::null(), title) } {
        Ok(h) if !h.0.is_null() => h,
        _ => return,
    };

    let key = (hwnd.0 as isize, pw, ph, diam);
    let changed = LAST_CLIP
        .lock()
        .map(|mut prev| {
            if prev[slot] == key {
                false
            } else {
                prev[slot] = key;
                true
            }
        })
        .unwrap_or(true);
    if !changed {
        return;
    }

    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, pw + 1, ph + 1, diam, diam);
        if !rgn.0.is_null() && SetWindowRgn(hwnd, rgn, true) == 0 {
            let _ = DeleteObject(HGDIOBJ(rgn.0));
        }
    }
}

fn target_pos(ctx: &egui::Context, w: f32, h: f32) -> Pos2 {
    if let Ok(c) = CUSTOM_POS.lock() {
        if let Some(p) = *c {
            return p;
        }
    }
    let ppp = ctx.pixels_per_point().max(1.0);
    let (sw, sh) = ctx
        .input(|i| i.viewport().monitor_size)
        .map(|s| (s.x, s.y))
        .unwrap_or_else(|| unsafe {
            (GetSystemMetrics(SM_CXSCREEN) as f32 / ppp, GetSystemMetrics(SM_CYSCREEN) as f32 / ppp)
        });
    let m = 20.0_f32;
    let bm = 56.0_f32;
    match CORNER.load(Relaxed) {
        1 => pos2(m, m),
        2 => pos2(m, (sh - h - bm).max(m)),
        3 => pos2((sw - w - m).max(m), (sh - h - bm).max(m)),
        _ => pos2((sw - w - m).max(m), m),
    }
}

fn cursor_near(rect: Rect, ppp: f32) -> bool {
    let ppp = ppp.max(1.0);
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        rect.expand(24.0).contains(pos2(pt.x as f32 / ppp, pt.y as f32 / ppp))
    } else {
        false
    }
}

// ------------------------------------------------------------ Data Gather

/// Reads the live state of the app: the running program, today's totals, the last seven days,
/// and the limits. Called every time the overlay draws, so it stays current.
fn gather(app: &App) -> Snap {
    let now = Local::now();
    let (games_secs, apps_secs) = app
        .days
        .get(&now.format("%Y-%m-%d").to_string())
        .copied()
        .unwrap_or((0, 0));

    let live = app.live.clone();
    let row = live.as_ref().and_then(|l| app.rows.iter().find(|r| r.key == l.key));

    let week: Vec<(String, i64)> = (0..7i64)
        .rev()
        .map(|i| {
            let d = now.date_naive() - CDur::days(i);
            let total = app
                .days
                .get(&d.format("%Y-%m-%d").to_string())
                .map(|(g, a)| g + a)
                .unwrap_or(0);
            (d.format("%a").to_string(), total)
        })
        .collect();

    Snap {
        th: app.theme.clone(),
        animate: app.lib.fx.animate,
        chameleon: false,
        app_id: row.map(|r| r.id),
        name: row.map(|r| r.name.clone()),
        cover: row
            .and_then(|r| media::cover_path(&app.data_dir, r.id))
            .map(|p| p.to_string_lossy().to_string()),
        icon: row
            .map(|r| media::icon_path(&app.data_dir, r.id).to_string_lossy().to_string())
            .filter(|p| std::path::Path::new(p).exists()),
        note: row.map(|r| r.note.clone()).unwrap_or_default(),
        start: live.as_ref().map(|l| l.start),
        is_live_now: live.is_some(),
        is_game: row.map(|r| r.category == "game").unwrap_or(false),
        today: games_secs + apps_secs,
        games: games_secs,
        week,
        limit_min: app.cfg.game_limit_min as u32,
        goal_min: GOAL_MIN.load(Relaxed),
        paused: app.state.paused.load(Relaxed),
        wid: WIDGETS.load(Relaxed),
    }
}

// ------------------------------------------------------------ Drawing & UI Helpers

fn with_alpha(c: Color32, mul: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let na = ((a as f32) * mul.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, na)
}

fn fade(c: Color32, alpha: f32) -> Color32 {
    with_alpha(c, alpha)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(lerp(ar, br), lerp(ag, bg), lerp(ab, bb), lerp(aa, ba))
}

fn contrast(c: Color32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    if 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 155.0 {
        Color32::from_rgb(16, 18, 24)
    } else {
        Color32::WHITE
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().count() <= max {
        s.to_string()
    } else if max == 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

fn hms(secs: i64) -> String {
    let s = secs.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
}

fn fmt_dur(secs: i64) -> String {
    let s = secs.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    if h > 0 && m > 0 {
        format!("{h}h {m}m")
    } else if h > 0 {
        format!("{h}h")
    } else if m > 0 {
        format!("{m}m")
    } else {
        format!("{s}s")
    }
}

fn fmt_mins(mins: u64) -> String {
    if mins == 0 {
        "Off".to_string()
    } else if mins >= 60 {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 { format!("{h}h") } else { format!("{h}h {m}m") }
    } else {
        format!("{mins}m")
    }
}

fn paint_soft_orb(p: &egui::Painter, c: Pos2, radius: f32, col: Color32, max_alpha: f32) {
    let [r, g, b, _] = col.to_srgba_unmultiplied();
    let steps = 6;
    for i in (1..=steps).rev() {
        let t = i as f32 / steps as f32;
        let a = (max_alpha * (1.0 - t * 0.72) * 0.35).clamp(0.0, 255.0) as u8;
        p.circle_filled(c, radius * t, Color32::from_rgba_unmultiplied(r, g, b, a));
    }
}

fn ring(
    p: &egui::Painter,
    c: Pos2,
    r: f32,
    frac: f32,
    fg: Color32,
    bg: Color32,
    glow: Option<Color32>,
) {
    let sw = 3.4_f32;
    p.circle_stroke(c, r, Stroke::new(sw, bg));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.002 {
        return;
    }
    let segs = ((frac * 48.0).ceil() as usize).max(4);
    let start = -std::f32::consts::FRAC_PI_2;
    let span = frac * std::f32::consts::TAU;
    let pts: Vec<Pos2> = (0..=segs)
        .map(|i| {
            let a = start + span * (i as f32 / segs as f32);
            pos2(c.x + a.cos() * r, c.y + a.sin() * r)
        })
        .collect();
    if let Some(gc) = glow {
        p.add(egui::Shape::line(pts.clone(), Stroke::new(sw + 4.0, gc)));
    }
    p.add(egui::Shape::line(pts, Stroke::new(sw, fg)));
}

fn paint_entity_media(ui: &mut Ui, rect: Rect, pal: &Pal, snap: &Snap, tint: Color32, rounding: f32) {
    let r = Rounding::same(rounding);
    ui.painter().rect_filled(rect, r, pal.well);
    let path = snap.cover.as_deref().or(snap.icon.as_deref());
    if let Some(raw) = path.filter(|s| !s.trim().is_empty()) {
        let uri = if raw.starts_with("file://") {
            raw.to_string()
        } else {
            format!("file://{}", raw.replace('\\', "/"))
        };
        egui::Image::from_uri(uri)
            .fit_to_exact_size(rect.size())
            .rounding(r)
            .paint_at(ui, rect);
    } else {
        let t = ui.input(|i| i.time) as f32;
        media::paint_app_logo(
            ui.painter(),
            rect.center(),
            (rect.width().min(rect.height()) * 0.34).max(10.0),
            tint,
            pal.game,
            t,
            snap.animate && !pal.reduce_motion && snap.is_live_now,
        );
    }
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0_f32, with_alpha(tint, 0.35)));
}

fn ico_play(p: &egui::Painter, c: Pos2, sz: f32, col: Color32) {
    let r = sz * 0.44;
    let pts = vec![pos2(c.x - r * 0.7, c.y - r), pos2(c.x + r, c.y), pos2(c.x - r * 0.7, c.y + r)];
    p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

fn ico_pause(p: &egui::Painter, c: Pos2, sz: f32, col: Color32) {
    let bw = (sz * 0.22).max(2.0);
    let bh = sz * 0.76;
    let gap = sz * 0.14;
    p.rect_filled(Rect::from_center_size(pos2(c.x - gap - bw * 0.5, c.y), vec2(bw, bh)), Rounding::same(1.0), col);
    p.rect_filled(Rect::from_center_size(pos2(c.x + gap + bw * 0.5, c.y), vec2(bw, bh)), Rounding::same(1.0), col);
}

fn ico_close(p: &egui::Painter, c: Pos2, sz: f32, col: Color32) {
    let r = sz * 0.34;
    let st = Stroke::new(1.6_f32, col);
    p.line_segment([pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)], st);
    p.line_segment([pos2(c.x + r, c.y - r), pos2(c.x - r, c.y + r)], st);
}

fn ico_expand(p: &egui::Painter, c: Pos2, sz: f32, col: Color32) {
    let r = sz * 0.34;
    let st = Stroke::new(1.4_f32, col);
    p.line_segment([pos2(c.x - r, c.y + r), pos2(c.x + r, c.y - r)], st);
    p.line_segment([pos2(c.x + r, c.y - r), pos2(c.x + r * 0.15, c.y - r)], st);
    p.line_segment([pos2(c.x + r, c.y - r), pos2(c.x + r, c.y - r * 0.15)], st);
    p.line_segment([pos2(c.x - r, c.y + r), pos2(c.x - r * 0.15, c.y + r)], st);
    p.line_segment([pos2(c.x - r, c.y + r), pos2(c.x - r, c.y + r * 0.15)], st);
}

fn ico_pin(p: &egui::Painter, c: Pos2, sz: f32, col: Color32) {
    let r = sz * 0.36;
    p.circle_filled(pos2(c.x, c.y - r * 0.35), r * 0.52, col);
    p.line_segment([pos2(c.x, c.y + r * 0.1), pos2(c.x, c.y + r * 1.15)], Stroke::new(1.4_f32, col));
}

fn panel_frame(pal: &Pal, pad: f32) -> egui::Frame {
    egui::Frame::none()
        .fill(pal.card)
        .rounding(Rounding::same(pal.rounding.max(10.0)))
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(Margin::same(pad))
}

fn pill_badge(ui: &mut Ui, pal: &Pal, text: &str, col: Color32) {
    egui::Frame::none()
        .fill(with_alpha(col, if pal.is_light { 0.14 } else { 0.18 }))
        .rounding(Rounding::same(999.0))
        .stroke(Stroke::new(1.0_f32, with_alpha(col, 0.38)))
        .inner_margin(Margin::symmetric(8.0, 2.5))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(pal.fid(10.0)).strong().color(col));
        });
}

fn filter_chip(ui: &mut Ui, pal: &Pal, label: &str, active: bool) -> bool {
    let fg = if active { contrast(pal.accent) } else { pal.text };
    let gal = ui.painter().layout_no_wrap(label.to_string(), pal.fid(11.4), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 18.0, 24.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if active {
        if resp.hovered() { mix(pal.accent, Color32::WHITE, 0.12) } else { pal.accent }
    } else if resp.hovered() {
        mix(pal.well, pal.text, 0.08)
    } else {
        pal.well
    };
    let border = if active { pal.accent } else { pal.border };
    ui.painter().rect_filled(rect, Rounding::same(999.0), bg);
    ui.painter().rect_stroke(rect, Rounding::same(999.0), Stroke::new(1.0_f32, border));
    ui.painter().galley(pos2(rect.left() + 9.0, rect.center().y - gal.size().y * 0.5), gal, fg);
    resp.clicked()
}

fn btn_primary_tint(ui: &mut Ui, pal: &Pal, label: &str, tint: Color32) -> bool {
    let fg = contrast(tint);
    let gal = ui.painter().layout_no_wrap(label.to_string(), pal.fid(12.0), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 22.0, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if resp.hovered() { mix(tint, Color32::WHITE, 0.14) } else { tint };
    ui.painter().rect_filled(rect, Rounding::same(pal.rounding.min(8.0)), bg);
    ui.painter().galley(pos2(rect.left() + 11.0, rect.center().y - gal.size().y * 0.5), gal, fg);
    resp.clicked()
}

fn btn_secondary(ui: &mut Ui, pal: &Pal, label: &str) -> bool {
    let fg = pal.text;
    let gal = ui.painter().layout_no_wrap(label.to_string(), pal.fid(12.0), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(gal.size().x + 20.0, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if resp.hovered() { mix(pal.well, pal.text, 0.08) } else { pal.well };
    ui.painter().rect_filled(rect, Rounding::same(pal.rounding.min(8.0)), bg);
    ui.painter().rect_stroke(rect, Rounding::same(pal.rounding.min(8.0)), Stroke::new(1.0_f32, pal.border));
    ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - gal.size().y * 0.5), gal, fg);
    resp.clicked()
}

fn icon_btn(
    ui: &mut Ui,
    pal: &Pal,
    size: f32,
    tip: &str,
    draw: fn(&egui::Painter, Pos2, f32, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(6.0), with_alpha(pal.text, 0.12));
    }
    draw(ui.painter(), rect.center(), size * 0.52, if resp.hovered() { pal.text } else { pal.muted });
    resp.clicked()
}

fn metric_bar(ui: &mut Ui, pal: &Pal, frac: f32, col: Color32, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(40.0), height), Sense::hover());
    let r = Rounding::same(height * 0.5);
    ui.painter().rect_filled(rect, r, with_alpha(pal.text, if pal.is_light { 0.08 } else { 0.10 }));
    let w = (rect.width() * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { height } else { 0.0 });
    if w > 0.0 {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), r, col);
    }
}

// ------------------------------------------------------------ Viewport Rendering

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

fn paint_pill_contents(
    ui: &mut Ui,
    rect: Rect,
    pal: &Pal,
    snap: &Snap,
    tint: Color32,
    alpha: f32,
    interactive_controls: bool,
    toast_frac: Option<f32>,
    time: f32,
) -> (bool, bool) {
    let p = ui.painter().clone();
    let has_note = !snap.note.trim().is_empty();
    let top_cy = rect.top() + if has_note { 34.0 } else { rect.height() * 0.5 };
    let c = pos2(rect.left() + 34.0, top_cy);
    let now = Local::now();
    let frac = snap.ring_progress(now.timestamp());
    let live_glow = if snap.is_live_now && pal.glow_strength > 0.1 {
        Some(fade(pal.glow(tint, 0.28), alpha))
    } else {
        None
    };

    paint_soft_orb(
        &p,
        c,
        rect.height() * 0.72,
        tint,
        (if pal.is_light { 22.0 } else { 42.0 }) * alpha,
    );

    ring(&p, c, 20.5, frac, fade(tint, alpha), fade(with_alpha(pal.text, 0.14), alpha), live_glow);
    media::paint_app_logo(
        &p,
        c,
        13.5,
        fade(tint, alpha),
        fade(pal.game, alpha),
        time,
        snap.animate && !pal.reduce_motion && snap.is_live_now,
    );

    let x = rect.left() + 64.0;
    let right_pad = if interactive_controls { 50.0 } else { 14.0 };
    let text_right = (rect.right() - right_pad).max(x + 80.0);
    let clock = now.format("%I:%M %p").to_string();
    let clock_w = 56.0_f32;
    let title_clip = Rect::from_min_max(pos2(x, top_cy - 22.0), pos2(text_right, top_cy + 2.0));
    let sub_clip = Rect::from_min_max(pos2(x, top_cy + 1.0), pos2((text_right - clock_w).max(x + 40.0), top_cy + 22.0));

    match (&snap.name, snap.start) {
        (Some(name), Some(start)) => {
            let status_col = if snap.is_live_now { pal.good } else { tint };
            let pulse = if snap.animate && !pal.reduce_motion {
                0.55 + 0.45 * (time * 4.2).sin().abs()
            } else {
                1.0
            };
            p.circle_filled(pos2(x + 4.0, top_cy - 9.0), 3.4, fade(with_alpha(status_col, pulse), alpha));
            let tp = ui.painter_at(title_clip);
            let max_chars = ((title_clip.width() - 16.0) / (6.8 * pal.scale)).max(8.0) as usize;
            tp.text(
                pos2(x + 13.0, top_cy - 9.0),
                Align2::LEFT_CENTER,
                truncate_chars(name, max_chars),
                pal.fid(13.0),
                fade(pal.text, alpha),
            );
            let sp = ui.painter_at(sub_clip);
            sp.text(
                pos2(x, top_cy + 11.0),
                Align2::LEFT_CENTER,
                hms(now.timestamp() - start),
                pal.mono(13.8),
                fade(status_col, alpha),
            );
        }
        _ => {
            let tp = ui.painter_at(title_clip);
            tp.text(
                pos2(x, top_cy - 9.0),
                Align2::LEFT_CENTER,
                if snap.paused { "Tracking Paused" } else { "PC Time Tracker" },
                pal.fid(12.2),
                fade(pal.muted, alpha),
            );
            let sp = ui.painter_at(sub_clip);
            sp.text(
                pos2(x, top_cy + 11.0),
                Align2::LEFT_CENTER,
                format!("Today {}", fmt_dur(snap.today)),
                pal.fid(13.0),
                fade(pal.text, alpha),
            );
        }
    }

    p.text(
        pos2(text_right, top_cy + 11.0),
        Align2::RIGHT_CENTER,
        clock,
        pal.fid(10.8),
        fade(pal.muted, alpha),
    );

    if has_note {
        let div_y = rect.bottom() - 25.0;
        p.line_segment(
            [pos2(rect.left() + 14.0, div_y), pos2(rect.right() - 14.0, div_y)],
            Stroke::new(1.0_f32, fade(pal.border, alpha)),
        );
        ico_pin(&p, pos2(rect.left() + 19.0, rect.bottom() - 12.5), 11.5, fade(tint, alpha));
        let note_clip = Rect::from_min_max(pos2(rect.left() + 30.0, div_y + 2.0), pos2(rect.right() - 12.0, rect.bottom() - 2.0));
        let np = ui.painter_at(note_clip);
        let note_chars = (note_clip.width() / (6.3 * pal.scale)).max(12.0) as usize;
        np.text(
            note_clip.left_center(),
            Align2::LEFT_CENTER,
            truncate_chars(snap.note.trim(), note_chars),
            pal.fid(11.0),
            fade(mix(pal.text, tint, 0.35), alpha),
        );
    }

    // Launch-toast countdown progress strip along bottom edge
    if let Some(rem) = toast_frac {
        let strip_h = 2.5_f32;
        let bg = Rect::from_min_max(pos2(rect.left() + 16.0, rect.bottom() - strip_h - 1.0), pos2(rect.right() - 16.0, rect.bottom() - 1.0));
        p.rect_filled(bg, Rounding::same(1.5), fade(with_alpha(pal.text, 0.10), alpha));
        let fg = Rect::from_min_size(bg.min, vec2(bg.width() * rem.clamp(0.0, 1.0), strip_h));
        p.rect_filled(fg, Rounding::same(1.5), fade(tint, alpha));
    }

    let mut expand_clicked = false;
    let mut close_clicked = false;
    if interactive_controls {
        let er = Rect::from_min_size(rect.right_top() + vec2(-46.0, 7.0), vec2(18.0, 18.0));
        let eresp = ui.interact(er, Id::new("ov_pill_expand"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Open drawer");
        if eresp.hovered() {
            p.rect_filled(er, Rounding::same(5.0), with_alpha(pal.text, 0.12));
        }
        ico_expand(&p, er.center(), 11.5, fade(if eresp.hovered() { pal.text } else { pal.muted }, alpha));
        expand_clicked = eresp.clicked();

        let xr = Rect::from_min_size(rect.right_top() + vec2(-25.0, 7.0), vec2(18.0, 18.0));
        let xresp = ui.interact(xr, Id::new("ov_pill_close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Hide overlay");
        if xresp.hovered() {
            p.rect_filled(xr, Rounding::same(5.0), with_alpha(pal.text, 0.12));
        }
        ico_close(&p, xr.center(), 11.0, fade(if xresp.hovered() { pal.text } else { pal.muted }, alpha));
        close_clicked = xresp.clicked();
    }

    (expand_clicked, close_clicked)
}

fn show_compact(ctx: &egui::Context, snap: &Snap) {
    let pal = Pal::from_theme(&snap.th);
    let tint = snap.tint(&pal);
    let has_note = !snap.note.trim().is_empty();
    let (w, h) = if has_note { (336.0_f32, 94.0_f32) } else { (320.0_f32, 72.0_f32) };
    let radius = 18.0_f32;
    let pos = target_pos(ctx, w, h);
    let passthrough = CLICK_THROUGH.load(Relaxed);
    let base_alpha = OPACITY_PCT.load(Relaxed) as f32 / 100.0;

    let dodge = passthrough && cursor_near(Rect::from_min_size(pos, vec2(w, h)), ctx.pixels_per_point());
    let target_alpha = if dodge { 0.16 } else { base_alpha };
    let alpha = {
        let mut cur = PILL_ALPHA.lock().unwrap_or_else(|e| e.into_inner());
        if snap.animate && !pal.reduce_motion {
            *cur += (target_alpha - *cur) * 0.24;
            if (*cur - target_alpha).abs() < 0.01 {
                *cur = target_alpha;
            }
        } else {
            *cur = target_alpha;
        }
        *cur
    };

    let toast_frac = LAUNCH_TOAST_UNTIL.lock().ok().and_then(|t| *t).map(|until| {
        let rem = until.saturating_duration_since(Instant::now()).as_secs_f32();
        (rem / TOAST_DUR.as_secs_f32()).clamp(0.0, 1.0)
    });

    let mut vb = ViewportBuilder::default()
        .with_title("PC Time Tracker pill")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_resizable(false)
        .with_mouse_passthrough(passthrough)
        .with_inner_size([w, h]);
    let apply_pos = PILL_NEEDS_POS.swap(false, Relaxed);
    if apply_pos {
        vb = vb.with_position(pos);
    }

    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay_pill"), vb, |vctx, _class| {
        clip_window_rounded(w!("PC Time Tracker pill"), w, h, radius, vctx.pixels_per_point());
        if apply_pos {
            vctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
        if vctx.input(|i| i.viewport().close_requested()) {
            set_on(false);
        }

        // Keep timer, pulse, toast strip, and cursor-dodge responsive even when main window is hidden.
        let repaint_ms = if (alpha - target_alpha).abs() > 0.012 {
            30
        } else if passthrough {
            110
        } else if snap.animate && !pal.reduce_motion && snap.is_live_now {
            250
        } else {
            1000
        };
        vctx.request_repaint_after(Duration::from_millis(repaint_ms));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(fade(pal.card, alpha))
                    .rounding(Rounding::same(radius))
                    .stroke(Stroke::new(1.3_f32, fade(with_alpha(tint, 0.72), alpha)))
                    .inner_margin(Margin::same(0.0)),
            )
            .show(vctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                let time = ui.input(|i| i.time) as f32;
                let (expand_clicked, close_clicked) = paint_pill_contents(
                    ui,
                    rect,
                    &pal,
                    snap,
                    tint,
                    alpha,
                    !passthrough,
                    toast_frac,
                    time,
                );

                if expand_clicked {
                    show_as(2);
                } else if close_clicked {
                    set_on(false);
                } else if !passthrough {
                    if resp.dragged() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if resp.dragged() || resp.drag_stopped() {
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
            });
    });
}

fn show_full(ctx: &egui::Context, snap: &Snap, state: &Arc<TrackerState>) -> Option<String> {
    let pal = Pal::from_theme(&snap.th);
    let tint = snap.tint(&pal);
    let wid = snap.wid;
    let on = |bit: u32| wid & (1u32 << bit) != 0;

    let show_now = on(0);
    let show_stats = on(1);
    let show_week = on(2);
    let show_limit = on(3) && snap.limit_min > 0;
    let show_actions = on(4);
    let has_note_input = show_now && snap.app_id.is_some();

    let s = pal.scale.clamp(0.95, 1.25);
    let w = 382.0_f32;
    let mut h = 30.0 + 30.0 * s;
    if show_now {
        h += 102.0 * s + if has_note_input { 38.0 * s } else { 0.0 } + 10.0;
    }
    if show_stats {
        h += 60.0 * s + 10.0;
    }
    if show_week {
        h += 80.0 * s + 10.0;
    }
    if show_limit {
        h += 40.0 * s + 10.0;
    }
    if show_actions {
        h += 32.0 * s + 8.0;
    }
    h += 22.0 * s;
    h = h.clamp(112.0, 520.0);

    let radius = 16.0_f32;
    let pos = target_pos(ctx, w, h);
    let mut vb = ViewportBuilder::default()
        .with_title("PC Time Tracker overlay")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_resizable(false)
        .with_mouse_passthrough(false)
        .with_inner_size([w, h]);
    let apply_pos = DRAWER_NEEDS_POS.swap(false, Relaxed);
    if apply_pos {
        vb = vb.with_position(pos);
    }

    let mut saved_note: Option<String> = None;

    if let Some(id) = snap.app_id {
        if let Ok(mut buf) = DRAWER_NOTE.lock() {
            if buf.0 != id {
                *buf = (id, snap.note.clone(), false);
            } else if !buf.2 && buf.1 != snap.note {
                buf.1 = snap.note.clone();
            }
        }
    }

    ctx.show_viewport_immediate(ViewportId::from_hash_of("pc_time_overlay_drawer"), vb, |vctx, _class| {
        let size_key = (w.round() as u32, h.round() as u32);
        let size_changed = LAST_DRAWER_SIZE
            .lock()
            .map(|mut prev| {
                if *prev == size_key {
                    false
                } else {
                    *prev = size_key;
                    true
                }
            })
            .unwrap_or(false);
        if size_changed {
            vctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(w, h)));
        }
        if apply_pos {
            vctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }

        clip_window_rounded(w!("PC Time Tracker overlay"), w, h, radius, vctx.pixels_per_point());

        if vctx.input(|i| i.viewport().close_requested())
            || (!vctx.wants_keyboard_input() && vctx.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            set_on(false);
        }

        let repaint_ms = if snap.animate && !pal.reduce_motion && snap.is_live_now { 250 } else { 1000 };
        vctx.request_repaint_after(Duration::from_millis(repaint_ms));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(pal.card)
                    .rounding(Rounding::same(radius))
                    .stroke(Stroke::new(1.3_f32, with_alpha(tint, 0.65)))
                    .inner_margin(Margin::same(14.0)),
            )
            .show(vctx, |ui| {
                let time = ui.input(|i| i.time) as f32;

                // Drag handle header with emblem + clock + Pill / Hide controls
                ui.horizontal(|ui| {
                    let (logo_rect, grip_logo) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::drag());
                    media::paint_app_logo(
                        ui.painter(),
                        logo_rect.center(),
                        9.5,
                        tint,
                        pal.game,
                        time,
                        snap.animate && !pal.reduce_motion && snap.is_live_now,
                    );
                    let grip = ui.add(
                        egui::Label::new(RichText::new("TIME TRACKER").font(pal.fid(10.8)).strong().color(tint))
                            .sense(Sense::drag()),
                    );
                    if grip.dragged() || grip_logo.dragged() {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if grip.dragged() || grip.drag_stopped() || grip_logo.dragged() || grip_logo.drag_stopped() {
                        if let Some(outer) = vctx.input(|i| i.viewport().outer_rect) {
                            if let Ok(mut c) = CUSTOM_POS.lock() {
                                *c = Some(outer.min);
                            }
                        }
                    }
                    ui.label(
                        RichText::new(Local::now().format("%I:%M %p").to_string())
                            .font(pal.fid(10.8))
                            .color(pal.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if icon_btn(ui, &pal, 24.0, "Hide overlay (Esc)", ico_close) {
                            set_on(false);
                        }
                        if filter_chip(ui, &pal, "Pill", false) {
                            show_as(1);
                        }
                    });
                });

                ui.add_space(10.0);

                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if show_now {
                        egui::Frame::none()
                            .fill(mix(pal.well, tint, if pal.is_light { 0.10 } else { 0.20 }))
                            .rounding(Rounding::same(11.0))
                            .stroke(Stroke::new(1.0_f32, with_alpha(tint, 0.34)))
                            .inner_margin(Margin::same(10.0))
                            .show(ui, |ui| {
                                let full = ui.max_rect().expand(10.0);
                                paint_soft_orb(
                                    &ui.painter_at(full),
                                    pos2(full.left() + 42.0, full.center().y),
                                    90.0,
                                    tint,
                                    if pal.is_light { 22.0 } else { 38.0 },
                                );

                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(vec2(52.0, 72.0), Sense::hover());
                                    paint_entity_media(ui, rect, &pal, snap, tint, 7.0);
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| match snap.start {
                                        Some(start) => {
                                            let status_col = if snap.is_live_now { pal.good } else { tint };
                                            let badge_txt = if snap.is_live_now { "LIVE SESSION" } else { "RECENT" };
                                            ui.horizontal(|ui| {
                                                let (dr, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                                let pulse = if snap.animate && !pal.reduce_motion {
                                                    0.55 + 0.45 * (time * 4.2).sin().abs()
                                                } else {
                                                    1.0
                                                };
                                                ui.painter().circle_filled(dr.center(), 3.4, with_alpha(status_col, pulse));
                                                ui.label(RichText::new(badge_txt).font(pal.fid(9.8)).strong().color(status_col));
                                            });
                                            let name = snap.name.clone().unwrap_or_else(|| "Session".to_string());
                                            let nw = (ui.available_width() - 4.0).max(100.0);
                                            ui.add_sized(
                                                [nw, 21.0 * s],
                                                egui::Label::new(RichText::new(name).font(pal.fid(15.2)).strong().color(pal.text)).truncate(),
                                            );
                                            ui.label(
                                                RichText::new(hms(Local::now().timestamp() - start))
                                                    .font(pal.mono(22.0))
                                                    .strong()
                                                    .color(status_col),
                                            );
                                        }
                                        None => {
                                            ui.label(RichText::new("Ready to track").font(pal.fid(14.0)).strong().color(pal.text));
                                            ui.label(
                                                RichText::new(if snap.paused {
                                                    "Tracking is paused"
                                                } else {
                                                    "Switch to any game or app"
                                                })
                                                .font(pal.fid(11.5))
                                                .color(pal.muted),
                                            );
                                        }
                                    });
                                });

                                if has_note_input {
                                    ui.add_space(8.0);
                                    if let Ok(mut buf) = DRAWER_NOTE.lock() {
                                        ui.horizontal(|ui| {
                                            let iw = (ui.available_width() - 62.0).max(80.0);
                                            let edit = ui.add(
                                                egui::TextEdit::singleline(&mut buf.1)
                                                    .desired_width(iw)
                                                    .hint_text("Where I left off..."),
                                            );
                                            if edit.changed() {
                                                buf.2 = true;
                                            }
                                            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            let label = if buf.2 { "Save*" } else { "Save" };
                                            if btn_primary_tint(ui, &pal, label, tint) || enter {
                                                saved_note = Some(buf.1.clone());
                                                buf.2 = false;
                                            }
                                        });
                                    }
                                }
                            });
                        ui.add_space(10.0);
                    }

                    if show_stats {
                        let count = if snap.goal_min > 0 { 3 } else { 2 };
                        let gap = 8.0_f32;
                        let box_w = ((ui.available_width() - gap * (count as f32 - 1.0)) / count as f32).max(76.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            stat_box(ui, &pal, box_w, "Today", &fmt_dur(snap.today), pal.text);
                            stat_box(ui, &pal, box_w, "Games", &fmt_dur(snap.games), pal.game);
                            if snap.goal_min > 0 {
                                let pct = (snap.today as f32 / (snap.goal_min as f32 * 60.0) * 100.0).round() as i32;
                                stat_box(
                                    ui,
                                    &pal,
                                    box_w,
                                    "Goal",
                                    &format!("{pct}%"),
                                    if pct >= 100 { pal.good } else { tint },
                                );
                            }
                        });
                        ui.add_space(10.0);
                    }

                    if show_week {
                        let week_sum: i64 = snap.week.iter().map(|(_, v)| *v).sum();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("LAST 7 DAYS").font(pal.fid(9.8)).strong().color(pal.muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(fmt_dur(week_sum)).font(pal.fid(10.5)).strong().color(pal.text));
                            });
                        });
                        ui.add_space(4.0);
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
                        let painter = ui.painter().clone();
                        let max = snap.week.iter().map(|x| x.1).max().unwrap_or(1).max(1) as f32;
                        let len = snap.week.len();
                        let slot = rect.width() / len.max(1) as f32;
                        let base = rect.bottom() - 15.0;
                        let full = rect.height() - 18.0;
                        for (i, (label, v)) in snap.week.iter().enumerate() {
                            let is_today = i + 1 == len;
                            let x = rect.left() + slot * i as f32 + slot * 0.18;
                            let bw = slot * 0.64;
                            let col_rect = Rect::from_min_max(
                                pos2(rect.left() + slot * i as f32, rect.top()),
                                pos2(rect.left() + slot * (i + 1) as f32, rect.bottom()),
                            );
                            let resp = ui.interact(col_rect, Id::new(("ov_wk", i)), Sense::hover());
                            let bar_col = if is_today {
                                tint
                            } else {
                                with_alpha(tint, if resp.hovered() { 0.80 } else { 0.45 })
                            };
                            painter.rect_filled(
                                Rect::from_min_size(pos2(x, base - full), vec2(bw, full)),
                                Rounding::same(4.0),
                                with_alpha(pal.text, if pal.is_light { 0.06 } else { 0.05 }),
                            );
                            if *v > 0 {
                                let bh = (full * (*v as f32 / max)).max(4.0);
                                painter.rect_filled(
                                    Rect::from_min_size(pos2(x, base - bh), vec2(bw, bh)),
                                    Rounding::same(4.0),
                                    bar_col,
                                );
                            }
                            painter.text(
                                pos2(x + bw * 0.5, rect.bottom()),
                                Align2::CENTER_BOTTOM,
                                label,
                                pal.fid(10.0),
                                if is_today { pal.text } else { pal.muted },
                            );
                            resp.on_hover_text(format!("{label}: {}", fmt_dur(*v)));
                        }
                        ui.add_space(10.0);
                    }

                    if show_limit {
                        let lim = snap.limit_min as i64 * 60;
                        let frac = (snap.games as f32 / lim as f32).clamp(0.0, 1.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("GAMES LIMIT").font(pal.fid(9.8)).strong().color(pal.muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} / {}", fmt_dur(snap.games), fmt_dur(lim)))
                                        .font(pal.fid(10.5))
                                        .color(if snap.games >= lim { pal.warn } else { pal.text }),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        metric_bar(ui, &pal, frac, if snap.games >= lim { pal.warn } else { pal.game }, ui.available_width(), 7.0);
                        ui.add_space(10.0);
                    }

                    if show_actions {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let fg = contrast(tint);
                            let font = pal.fid(12.0);
                            let label = if snap.paused { "Resume" } else { "Pause" };
                            let gal = ui.painter().layout_no_wrap(label.to_string(), font, fg);
                            let bw = gal.size().x + 36.0;
                            let (br, bresp) = ui.allocate_exact_size(vec2(bw, 28.0), Sense::click());
                            let bresp = bresp.on_hover_cursor(CursorIcon::PointingHand);
                            ui.painter().rect_filled(
                                br,
                                Rounding::same(pal.rounding.min(8.0)),
                                if bresp.hovered() { mix(tint, Color32::WHITE, 0.14) } else { tint },
                            );
                            if snap.paused {
                                ico_play(ui.painter(), pos2(br.left() + 14.0, br.center().y), 11.0, fg);
                            } else {
                                ico_pause(ui.painter(), pos2(br.left() + 14.0, br.center().y), 11.0, fg);
                            }
                            ui.painter().galley(pos2(br.left() + 25.0, br.center().y - gal.size().y * 0.5), gal, fg);
                            if bresp.clicked() {
                                state.paused.store(!snap.paused, Relaxed);
                            }

                            if btn_secondary(ui, &pal, "Open App") {
                                system::show_main_window();
                            }
                            if CUSTOM_POS.lock().map(|c| c.is_some()).unwrap_or(false) && btn_secondary(ui, &pal, "Reset pos") {
                                if let Ok(mut c) = CUSTOM_POS.lock() {
                                    *c = None;
                                }
                                DRAWER_NEEDS_POS.store(true, Relaxed);
                                PILL_NEEDS_POS.store(true, Relaxed);
                            }
                        });
                        ui.add_space(8.0);
                    }

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Hotkey: {}  |  Esc to close", hotkey_label()))
                                .font(pal.fid(10.2))
                                .color(with_alpha(pal.muted, 0.85)),
                        );
                    });
                });
            });
    });

    saved_note
}

fn stat_box(ui: &mut Ui, pal: &Pal, w: f32, label: &str, value: &str, val_col: Color32) {
    egui::Frame::none()
        .fill(pal.well)
        .rounding(Rounding::same(8.0))
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(Margin::symmetric(10.0, 7.0))
        .show(ui, |ui| {
            ui.set_min_width((w - 22.0).max(52.0));
            ui.label(RichText::new(label).font(pal.fid(10.0)).color(pal.muted));
            ui.label(RichText::new(value).font(pal.fid(14.8)).strong().color(val_col));
        });
}

// ------------------------------------------------------------ Overlay Settings Page

impl App {
    pub(crate) fn page_overlay(&mut self, ui: &mut Ui) {
        let snap = gather(self);
        let pal = Pal::from_theme(&snap.th);
        let tint = snap.tint(&pal);
        let open = ON.load(Relaxed);
        let has_custom_pos = CUSTOM_POS.lock().map(|c| c.is_some()).unwrap_or(false);

        ui.add_space(10.0);

        // Header + Quick Toggle
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.label(RichText::new("Overlay HUD").font(pal.fid(20.0)).strong().color(pal.text));
                pill_badge(ui, &pal, if open { "ACTIVE" } else { "HIDDEN" }, if open { pal.good } else { pal.muted });
                pill_badge(ui, &pal, &hotkey_label(), pal.accent);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if btn_primary_tint(ui, &pal, if open { "Hide overlay" } else { "Show overlay" }, tint) {
                        toggle();
                    }
                    if btn_secondary(ui, &pal, "Pill") {
                        show_as(1);
                    }
                    if btn_secondary(ui, &pal, "Drawer") {
                        show_as(2);
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Precision-clipped click-through ambient pill and hotkey-summoned tactical drawer that float above games.")
                    .font(pal.fid(11.8))
                    .color(pal.muted),
            );
            if HOTKEY_FAILED.load(Relaxed) {
                ui.add_space(6.0);
                pill_badge(ui, &pal, "Shortcut already used by another app — pick a different one below", pal.warn);
            }
        });

        ui.add_space(12.0);

        // Live Inline Pill Preview
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("LIVE PILL PREVIEW").font(pal.fid(10.0)).strong().color(pal.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}% opacity  |  {}",
                            OPACITY_PCT.load(Relaxed),
                            if CLICK_THROUGH.load(Relaxed) { "Click-through" } else { "Interactive" }
                        ))
                        .font(pal.fid(10.5))
                        .color(pal.muted),
                    );
                });
            });
            ui.add_space(8.0);
            let demo_snap = if snap.start.is_some() {
                None
            } else {
                Some(Snap {
                    th: snap.th.clone(),
                    animate: snap.animate,
                    chameleon: snap.chameleon,
                    app_id: None,
                    name: Some("Elden Ring".to_string()),
                    cover: None,
                    icon: None,
                    note: if !snap.note.is_empty() { snap.note.clone() } else { "Explore Shadow Keep".to_string() },
                    start: Some(Local::now().timestamp() - 4925),
                    is_live_now: true,
                    is_game: true,
                    today: snap.today.max(3600),
                    games: snap.games.max(1800),
                    week: snap.week.clone(),
                    limit_min: snap.limit_min,
                    goal_min: snap.goal_min,
                    paused: false,
                    wid: snap.wid,
                })
            };
            let pv_snap = demo_snap.as_ref().unwrap_or(&snap);
            let pv_has_note = !pv_snap.note.trim().is_empty();
            let pw = ui.available_width().min(336.0);
            let ph = if pv_has_note { 94.0 } else { 72.0 };
            let alpha = OPACITY_PCT.load(Relaxed) as f32 / 100.0;
            let (rect, _) = ui.allocate_exact_size(vec2(pw, ph), Sense::hover());
            // Subtle backdrop pattern so opacity changes are immediately visible
            let bg = ui.painter();
            bg.rect_filled(rect, Rounding::same(18.0), with_alpha(pal.accent_alt, 0.14));
            bg.rect_filled(rect, Rounding::same(18.0), fade(pal.card, alpha));
            bg.rect_stroke(rect, Rounding::same(18.0), Stroke::new(1.3_f32, fade(with_alpha(tint, 0.72), alpha)));
            let t = ui.input(|i| i.time) as f32;
            paint_pill_contents(ui, rect, &pal, pv_snap, tint, alpha, !CLICK_THROUGH.load(Relaxed), None, t);
            if demo_snap.is_some() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Showing sample active session (live data appears automatically while tracking).")
                        .font(pal.fid(10.2))
                        .color(with_alpha(pal.muted, 0.8)),
                );
            }
        });

        ui.add_space(12.0);

        // Mode & Opacity
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.label(RichText::new("MODE & APPEARANCE").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(RichText::new("Hotkey opens").font(pal.fid(12.0)).color(pal.text));
                let m = MODE.load(Relaxed);
                if filter_chip(ui, &pal, "Tactical drawer", m == 2) {
                    MODE.store(2, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "2");
                }
                if filter_chip(ui, &pal, "Ambient pill", m == 1) {
                    MODE.store(1, Relaxed);
                    let _ = self.db.set_setting("overlay_mode", "1");
                }
            });
            ui.add_space(8.0);
            let mut pt = CLICK_THROUGH.load(Relaxed);
            if ui.checkbox(&mut pt, "Click-through pill mode (mouse passes through to game + cursor dodge)").changed() {
                CLICK_THROUGH.store(pt, Relaxed);
                invalidate_viewport_caches();
                let _ = self.db.set_setting("overlay_passthrough", if pt { "1" } else { "0" });
            }
            ui.add_space(4.0);
            let mut op = OPACITY_PCT.load(Relaxed);
            if ui.add(egui::Slider::new(&mut op, 25..=100).suffix("%").text("Pill opacity")).changed() {
                OPACITY_PCT.store(op, Relaxed);
                let _ = self.db.set_setting("overlay_opacity", &op.to_string());
            }
        });

        ui.add_space(12.0);

        // Shortcut & Corner
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.label(RichText::new("SHORTCUT & POSITION").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(6.0);
            ui.label(RichText::new("Global shortcut").font(pal.fid(11.8)).color(pal.muted));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let current = HOTKEY.load(Relaxed);
                for (label, mods, vk) in HOTKEYS.iter() {
                    if filter_chip(ui, &pal, label, current == pack(*mods, *vk)) {
                        HOTKEY.store(pack(*mods, *vk), Relaxed);
                        HOTKEY_VER.fetch_add(1, Relaxed);
                        let _ = self.db.set_setting("overlay_hotkey", &format!("{mods}:{vk}"));
                    }
                }
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(RichText::new("Default corner").font(pal.fid(11.8)).color(pal.muted));
                if has_custom_pos && btn_secondary(ui, &pal, "Reset custom position") {
                    if let Ok(mut pos) = CUSTOM_POS.lock() {
                        *pos = None;
                    }
                    PILL_NEEDS_POS.store(true, Relaxed);
                    DRAWER_NEEDS_POS.store(true, Relaxed);
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let c = CORNER.load(Relaxed);
                for (i, label) in ["Top right", "Top left", "Bottom left", "Bottom right"].iter().enumerate() {
                    if filter_chip(ui, &pal, label, c == i as u32 && !has_custom_pos) {
                        CORNER.store(i as u32, Relaxed);
                        if let Ok(mut pos) = CUSTOM_POS.lock() {
                            *pos = None;
                        }
                        PILL_NEEDS_POS.store(true, Relaxed);
                        DRAWER_NEEDS_POS.store(true, Relaxed);
                        let _ = self.db.set_setting("overlay_corner", &i.to_string());
                    }
                }
            });
        });

        ui.add_space(12.0);

        // Tactical Drawer Modules
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.label(RichText::new("TACTICAL DRAWER MODULES").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(6.0);
            let mut wid = WIDGETS.load(Relaxed);
            let mut changed = false;
            for (bit, label) in [
                (0u32, "Now playing, cover/icon, live timer and inline left-off note"),
                (1u32, "Today, games and daily goal KPI tiles"),
                (2u32, "Last 7 days mini bar chart with hover totals"),
                (3u32, "Games limit progress bar"),
                (4u32, "Pause/Resume, Open app and Reset position controls"),
            ] {
                let mut is_on = wid & (1u32 << bit) != 0;
                if ui.checkbox(&mut is_on, label).changed() {
                    wid = if is_on { wid | (1u32 << bit) } else { wid & !(1u32 << bit) };
                    changed = true;
                }
            }
            if changed {
                WIDGETS.store(wid, Relaxed);
                let _ = self.db.set_setting("overlay_widgets", &wid.to_string());
            }
        });

        ui.add_space(12.0);

        // Goals & Reminders
        panel_frame(&pal, 14.0).show(ui, |ui| {
            ui.label(RichText::new("GOALS & REMINDERS").font(pal.fid(10.0)).strong().color(pal.muted));
            ui.add_space(6.0);
            let mut auto = AUTO_OPEN.load(Relaxed);
            if ui.checkbox(&mut auto, "Keep ambient pill visible whenever a game is running").changed() {
                AUTO_OPEN.store(auto, Relaxed);
                let _ = self.db.set_setting("overlay_auto", if auto { "1" } else { "0" });
            }
            ui.add_space(6.0);

            let mut goal = GOAL_MIN.load(Relaxed);
            if ui
                .add(
                    egui::Slider::new(&mut goal, 0..=480)
                        .custom_formatter(|v, _| fmt_mins(v.round() as u64))
                        .text("Daily screen time goal"),
                )
                .changed()
            {
                GOAL_MIN.store(goal, Relaxed);
                let _ = self.db.set_setting("daily_goal_min", &goal.to_string());
            }

            let mut brk = BREAK_MIN.load(Relaxed);
            if ui
                .add(
                    egui::Slider::new(&mut brk, 0..=180)
                        .custom_formatter(|v, _| fmt_mins(v.round() as u64))
                        .text("Break reminder interval"),
                )
                .changed()
            {
                BREAK_MIN.store(brk, Relaxed);
                let _ = self.db.set_setting("break_min", &brk.to_string());
            }

            let mut eye = EYE_MIN.load(Relaxed);
            if ui
                .add(
                    egui::Slider::new(&mut eye, 0..=60)
                        .custom_formatter(|v, _| fmt_mins(v.round() as u64))
                        .text("Eye break interval (20-20-20)"),
                )
                .changed()
            {
                EYE_MIN.store(eye, Relaxed);
                let _ = self.db.set_setting("eye_min", &eye.to_string());
            }

            let mut bed = BED_HOUR.load(Relaxed);
            if ui
                .add(
                    egui::Slider::new(&mut bed, 0..=23)
                        .custom_formatter(|v, _| {
                            let h = v.round() as u32;
                            if h == 0 { "Off".to_string() } else { format!("{h:02}:00") }
                        })
                        .text("Bedtime reminder hour"),
                )
                .changed()
            {
                BED_HOUR.store(bed, Relaxed);
                let _ = self.db.set_setting("bed_hour", &bed.to_string());
            }
        });
    }
}