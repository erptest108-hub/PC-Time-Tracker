//! Online social layer (Discord-style 2-pane UI + live presence + privacy + history + synced notes).
//! DMs & group chats live in src/chat.rs.

use chrono::{DateTime, Duration as CDur, Local, NaiveDate, Utc};
use eframe::egui::{self, Align2, Color32, FontId, Margin, RichText, Rounding, Sense, Stroke, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::app::{App, Tab};
use crate::db::Db;
use crate::online;
use crate::widgets::*;

const HEARTBEAT_SECS: u64 = 45;
const SWITCH_DEBOUNCE_SECS: u64 = 3;
const TOTALS_SYNC_SECS: u64 = 300;
const DIR_POLL_ACTIVE_SECS: u64 = 25;
const DIR_POLL_BG_SECS: u64 = 90;
const LOCAL_REFRESH_SECS: u64 = 5;
const DEFAULT_REDACTED: &str =
    "keepass\nbitwarden\n1password\nlastpass\ndashlane\nbank\npaypal\nincognito\ninprivate";
const ACCENT_PALETTE: [&str; 8] = [
    "#7c5cff", "#22c55e", "#3b82f6", "#f59e0b",
    "#ec4899", "#14b8a6", "#ef4444", "#a855f7",
];

// Theme-synced Obsidian Glass palette (adapts to dark, warm, and light themes automatically)
#[derive(Clone, Copy)]
struct SocialPal {
    panel: Color32,
    card: Color32,
    row_hover: Color32,
    row_sel: Color32,
    well: Color32,
    border: Color32,
    accent: Color32,
}
thread_local! {
    static SOCIAL_PAL: std::cell::Cell<SocialPal> = const {
        std::cell::Cell::new(SocialPal {
            panel: Color32::from_rgba_premultiplied(16, 18, 26, 224),
            card: Color32::from_rgba_premultiplied(22, 25, 36, 232),
            row_hover: Color32::from_rgba_premultiplied(14, 14, 14, 14),
            row_sel: Color32::from_rgba_premultiplied(24, 18, 46, 46),
            well: Color32::from_rgba_premultiplied(9, 11, 17, 195),
            border: Color32::from_rgba_premultiplied(24, 24, 24, 24),
            accent: Color32::from_rgb(124, 92, 255),
        })
    };
}
fn sync_social_palette(th: &crate::theme::Theme, has_bg: bool) {
    SOCIAL_PAL.with(|p| {
        p.set(SocialPal {
            panel: crate::ui_kit::frosted_panel(th, has_bg, 0.72),
            card: crate::ui_kit::card_fill(th, has_bg),
            row_hover: crate::theme::with_alpha(th.text, if th.is_light() { 0.055 } else { 0.065 }),
            row_sel: crate::theme::with_alpha(th.accent, if th.is_light() { 0.16 } else { 0.22 }),
            well: crate::ui_kit::well_fill(th, has_bg),
            border: crate::ui_kit::hairline(th).color,
            accent: th.accent,
        });
    });
}
#[inline] fn bg_panel() -> Color32 { SOCIAL_PAL.with(|p| p.get().panel) }
#[inline] fn bg_card() -> Color32 { SOCIAL_PAL.with(|p| p.get().card) }
#[inline] fn bg_row_hover() -> Color32 { SOCIAL_PAL.with(|p| p.get().row_hover) }
#[inline] fn bg_row_sel() -> Color32 { SOCIAL_PAL.with(|p| p.get().row_sel) }
#[inline] fn bg_well() -> Color32 { SOCIAL_PAL.with(|p| p.get().well) }
#[inline] fn border_subtle() -> Color32 { SOCIAL_PAL.with(|p| p.get().border) }
#[inline] fn ui_accent() -> Color32 { SOCIAL_PAL.with(|p| p.get().accent) }
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const CRIMSON: Color32 = Color32::from_rgb(239, 68, 68);
const BLURPLE: Color32 = Color32::from_rgb(124, 92, 255);
const GAMES_COL: Color32 = Color32::from_rgb(34, 197, 94);
const APPS_COL: Color32 = Color32::from_rgb(59, 130, 246);

#[derive(Clone, Debug, Default)]
pub(crate) struct LiveActivity {
    pub state: &'static str, // "playing" | "using" | "idle" | "offline"
    pub program_name: Option<String>,
    pub category: Option<&'static str>, // "game" | "app"
    pub started_at: Option<String>,     // RFC3339
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct MyProfile {
    #[allow(dead_code)]
    user_id: String,
    username: String,
    display_name: String,
    bio: String,
    custom_status: String,
    status_emoji: String,
    status_expires_at: Option<String>,
    accent_color: String,
    profile_visibility: String,
    share_totals: bool,
    share_presence: bool,
    share_program_names: bool,
    share_status_note: bool,
    share_streak: bool,
    invisible_mode: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct DirectoryEntry {
    user_id: String,
    username: String,
    display_name: String,
    bio: String,
    accent_color: String,
    profile_visibility: String,
    relation: String,
    effective_state: String,
    program_name: Option<String>,
    category: Option<String>,
    started_at: Option<String>,
    #[allow(dead_code)]
    updated_at: Option<String>,
    custom_status: String,
    status_emoji: String,
    today_games_seconds: Option<i64>,
    today_apps_seconds: Option<i64>,
    streak_days: Option<i64>,
    is_pinned: bool,
    my_note: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct PendingRequest {
    other_user_id: String,
    username: String,
    display_name: String,
    direction: String, // "incoming" | "outgoing"
    #[allow(dead_code)]
    created_at: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct BlockedUser {
    user_id: String,
    username: String,
    display_name: String,
    #[allow(dead_code)]
    blocked_at: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct DayTotal {
    day: String,
    games_seconds: i64,
    apps_seconds: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct UserNote {
    id: String,
    day: String,
    title: String,
    body: String,
    app_name: Option<String>,
    pinned: bool,
    #[allow(dead_code)]
    updated_at: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SocialSubTab {
    Friends,
    Discover,
    Leaderboard,
    Requests,
    Privacy,
    Notes,
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusFilter {
    All,
    Online,
    Playing,
    Active,
    Offline,
}

struct SocialState {
    bound_uid: Option<String>,
    subtab: SocialSubTab,
    filter: StatusFilter,
    search: String,
    add_username: String,
    // Server snapshots
    profile: Option<MyProfile>,
    profile_draft: Option<MyProfile>,
    status_expiry_choice: u8, // 0=keep, 1=never, 2=1h, 3=4h, 4=24h
    friends: Vec<DirectoryEntry>,
    public_dir: Vec<DirectoryEntry>,
    requests: Vec<PendingRequest>,
    blocked: Vec<BlockedUser>,
    notes: Vec<UserNote>,
    // Local SQLite cache for accurate YOU card & local history preview
    local_history: Vec<DayTotal>,
    local_loaded_at: Option<Instant>,
    my_live_state: &'static str,
    my_live_program: Option<String>,
    my_live_category: Option<&'static str>,
    my_live_started_at: Option<String>,
    // Right-pane inspector state
    selected_uid: Option<String>,
    detail_days: i64,
    detail_history: Vec<DayTotal>,
    detail_loading: bool,
    detail_note_buf: String,
    detail_note_pinned: bool,
    confirm_block_uid: Option<String>,
    confirm_remove_uid: Option<String>,
    // Quick custom status editor on YOU inspector
    quick_status_buf: String,
    quick_emoji_buf: String,
    quick_status_init: bool,
    // Notes 2-pane state
    note_edit_id: Option<String>,
    note_title: String,
    note_day: String,
    note_app: String,
    note_body: String,
    note_pinned: bool,
    note_search: String,
    confirm_delete_note: Option<String>,
    // Privacy local buffers
    redacted_buf: Option<String>,
    confirm_clear_online: bool,
    // Sync bookkeeping
    last_sent_sig: String,
    last_presence_at: Option<Instant>,
    last_totals_at: Option<Instant>,
    last_dir_poll_at: Option<Instant>,
    last_synced_label: String,
    last_sync_err: Option<String>,
    ui_open_at: Option<Instant>,
    pause_loaded: bool,
    pause_sharing: bool,
    did_initial_totals_backfill: bool,
}

static SOCIAL: Mutex<SocialState> = Mutex::new(SocialState {
    bound_uid: None,
    subtab: SocialSubTab::Friends,
    filter: StatusFilter::All,
    search: String::new(),
    add_username: String::new(),
    profile: None,
    profile_draft: None,
    status_expiry_choice: 0,
    friends: Vec::new(),
    public_dir: Vec::new(),
    requests: Vec::new(),
    blocked: Vec::new(),
    notes: Vec::new(),
    local_history: Vec::new(),
    local_loaded_at: None,
    my_live_state: "idle",
    my_live_program: None,
    my_live_category: None,
    my_live_started_at: None,
    selected_uid: None,
    detail_days: 7,
    detail_history: Vec::new(),
    detail_loading: false,
    detail_note_buf: String::new(),
    detail_note_pinned: false,
    confirm_block_uid: None,
    confirm_remove_uid: None,
    quick_status_buf: String::new(),
    quick_emoji_buf: String::new(),
    quick_status_init: false,
    note_edit_id: None,
    note_title: String::new(),
    note_day: String::new(),
    note_app: String::new(),
    note_body: String::new(),
    note_pinned: false,
    note_search: String::new(),
    confirm_delete_note: None,
    redacted_buf: None,
    confirm_clear_online: false,
    last_sent_sig: String::new(),
    last_presence_at: None,
    last_totals_at: None,
    last_dir_poll_at: None,
    last_synced_label: String::new(),
    last_sync_err: None,
    ui_open_at: None,
    pause_loaded: false,
    pause_sharing: false,
    did_initial_totals_backfill: false,
});

static DIR_BUSY: AtomicBool = AtomicBool::new(false);
static PRESENCE_BUSY: AtomicBool = AtomicBool::new(false);
static ACTION_BUSY: AtomicBool = AtomicBool::new(false);

fn social_slot() -> MutexGuard<'static, SocialState> {
    SOCIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn today_str() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

fn friendly_name(display_name: &str, username: &str) -> String {
    let d = display_name.trim();
    if d.is_empty() || d.eq_ignore_ascii_case(username) {
        username.to_string()
    } else {
        d.to_string()
    }
}

fn initials(name: &str) -> String {
    let chars: Vec<char> = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect();
    if chars.is_empty() {
        "?".to_string()
    } else {
        chars.into_iter().collect::<String>().to_uppercase()
    }
}

fn parse_hex_color(hex: &str) -> Color32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    BLURPLE
}

fn state_label(state: &str) -> &'static str {
    match state {
        "playing" => "PLAYING",
        "using" => "ACTIVE",
        "idle" => "IDLE",
        _ => "OFFLINE",
    }
}

fn vis_label(vis: &str) -> &'static str {
    match vis {
        "public" => "PUBLIC",
        "friends" => "FRIENDS",
        _ => "PRIVATE",
    }
}

fn vis_color(vis: &str) -> Color32 {
    match vis {
        "public" => GAMES_COL,
        "friends" => APPS_COL,
        _ => BLURPLE,
    }
}

fn state_color(th: &crate::theme::Theme, state: &str, accent: Color32) -> Color32 {
    match state {
        "playing" => th.success(),
        "using" => accent,
        "idle" => AMBER,
        _ => Color32::from_rgb(107, 114, 128),
    }
}

fn elapsed_since_rfc3339(s: &str) -> Option<i64> {
    let dt = DateTime::parse_from_rfc3339(s).ok()?;
    Some((Utc::now().timestamp() - dt.timestamp()).max(0))
}

fn compute_streak_local(rows: &[DayTotal]) -> i64 {
    let today = Local::now().date_naive();
    let has_day = |d: NaiveDate| -> bool {
        let ds = d.format("%Y-%m-%d").to_string();
        rows.iter()
            .any(|r| r.day == ds && (r.games_seconds + r.apps_seconds) > 0)
    };
    let mut cur = if has_day(today) {
        today
    } else {
        today - CDur::days(1)
    };
    let mut count = 0i64;
    for _ in 0..90 {
        if has_day(cur) {
            count += 1;
            cur -= CDur::days(1);
        } else {
            break;
        }
    }
    count
}

fn is_redacted_text(blocklist: &str, name: &str) -> bool {
    let low = name.to_lowercase();
    blocklist
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .any(|pat| low.contains(&pat))
}

fn load_redacted_raw(db: &Db) -> String {
    db.get_setting("social_redacted_apps")
        .unwrap_or_else(|| DEFAULT_REDACTED.to_string())
}

fn load_pause_sharing(db: &Db) -> bool {
    db.get_setting("social_pause_sharing")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn read_local_30d(db: &Db) -> Vec<DayTotal> {
    let today = Local::now().date_naive();
    let start = today - CDur::days(29);
    db.daily_totals(
        &start.format("%Y-%m-%d").to_string(),
        &today.format("%Y-%m-%d").to_string(),
    )
    .unwrap_or_default()
    .into_iter()
    .map(|(day, games_seconds, apps_seconds)| DayTotal {
        day,
        games_seconds,
        apps_seconds,
    })
    .collect()
}

pub(crate) fn unix_to_rfc3339(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    let secs = if ts > 1_000_000_000_000 { ts / 1000 } else { ts };
    DateTime::<Utc>::from_timestamp(secs, 0).map(|dt| dt.to_rfc3339())
}

fn reset_for_signout(st: &mut SocialState) {
    st.bound_uid = None;
    st.profile = None;
    st.profile_draft = None;
    st.status_expiry_choice = 0;
    st.friends.clear();
    st.public_dir.clear();
    st.requests.clear();
    st.blocked.clear();
    st.notes.clear();
    st.selected_uid = None;
    st.detail_history.clear();
    st.detail_loading = false;
    st.detail_note_buf.clear();
    st.confirm_block_uid = None;
    st.confirm_remove_uid = None;
    st.quick_status_init = false;
    st.quick_status_buf.clear();
    st.quick_emoji_buf.clear();
    st.confirm_clear_online = false;
    st.last_sent_sig.clear();
    st.last_presence_at = None;
    st.last_totals_at = None;
    st.last_dir_poll_at = None;
    st.last_synced_label.clear();
    st.last_sync_err = None;
    st.note_edit_id = None;
    st.note_title.clear();
    st.note_app.clear();
    st.note_body.clear();
    st.confirm_delete_note = None;
    st.did_initial_totals_backfill = false;
}

// ------------------------------------------------------------ UI building blocks

fn panel_frame<R>(ui: &mut Ui, fill: Color32, border: Color32, pad: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(10.0_f32))
        .inner_margin(Margin::same(pad))
        .show(ui, add)
        .inner
}

fn avatar_badge(ui: &mut Ui, name: &str, accent: Color32, dot_color: Color32, radius: f32) {
    let size = radius * 2.0 + 4.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let c = rect.center();
    ui.painter().circle_filled(c, radius, accent);
    ui.painter().circle_stroke(
        c,
        radius,
        Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
    );
    ui.painter().text(
        c,
        Align2::CENTER_CENTER,
        initials(name),
        FontId::proportional((radius * 0.82).max(10.0)),
        Color32::WHITE,
    );
    let dot_pos = egui::pos2(c.x + radius * 0.68, c.y + radius * 0.68);
    let dot_r = (radius * 0.30).clamp(4.0, 7.5);
    ui.painter().circle_filled(dot_pos, dot_r + 2.0, Color32::from_rgb(16, 18, 26));
    ui.painter().circle_filled(dot_pos, dot_r, dot_color);
}

fn kpi_tile(ui: &mut Ui, th: &crate::theme::Theme, label: &str, value: &str, color: Color32, width: f32) {
    egui::Frame::none()
        .fill(bg_well())
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .rounding(Rounding::same(8.0_f32))
        .inner_margin(Margin::symmetric(10.0_f32, 7.0_f32))
        .show(ui, |ui| {
            ui.set_min_width((width - 22.0).max(60.0));
            ui.label(RichText::new(label).size(10.5).color(th.muted));
            ui.label(RichText::new(value).size(15.5).strong().color(color));
        });
}

fn mini_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(4.0_f32))
        .inner_margin(Margin::symmetric(5.0_f32, 2.0_f32))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(10.0).strong().color(fg)).wrap_mode(egui::TextWrapMode::Extend));
        });
}

fn member_row(
    ui: &mut Ui,
    th: &crate::theme::Theme,
    entry: &DirectoryEntry,
    selected: bool,
    is_you: bool,
    my_live_prog: &str,
    local_override_today: Option<(i64, i64)>,
) -> bool {
    let acc = parse_hex_color(&entry.accent_color);
    let sc = state_color(th, &entry.effective_state, acc);
    let disp = friendly_name(&entry.display_name, &entry.username);
    let row_fill = if selected { bg_row_sel() } else { Color32::from_rgba_unmultiplied(255, 255, 255, 6) };
    let border = if selected { acc } else { border_subtle() };

    let resp = egui::Frame::none()
        .fill(row_fill)
        .stroke(Stroke::new(if selected { 1.3_f32 } else { 1.0_f32 }, border))
        .rounding(Rounding::same(9.0_f32))
        .inner_margin(Margin::symmetric(10.0_f32, 8.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                avatar_badge(ui, &disp, acc, sc, 18.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&disp).strong().color(th.text));
                        if disp != entry.username {
                            ui.label(RichText::new(format!("@{}", entry.username)).small().color(th.muted));
                        }
                        if is_you {
                            mini_pill(ui, "YOU", Color32::WHITE, vis_color(&entry.profile_visibility));
                        } else if entry.is_pinned {
                            mini_pill(ui, "PIN", crate::theme::contrast(ui_accent()), ui_accent());
                        }
                        if let Some(streak) = entry.streak_days {
                            if streak > 0 {
                                mini_pill(ui, &format!("{streak}d"), Color32::BLACK, AMBER);
                            }
                        }
                    });

                    // Second line: live activity / status / today summary
                    if let Some(prog) = &entry.program_name {
                        ui.horizontal_wrapped(|ui| {
                            let verb = if entry.category.as_deref() == Some("game") {
                                "Playing"
                            } else {
                                "Using"
                            };
                            let el = entry
                                .started_at
                                .as_deref()
                                .and_then(elapsed_since_rfc3339)
                                .map(|s| format!(" · {}", fmt_short(s)))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("{verb} {prog}{el}"))
                                    .small()
                                    .color(if entry.effective_state == "playing" { th.success() } else { th.text }),
                            );
                            if !is_you && !my_live_prog.is_empty() && prog.to_lowercase() == my_live_prog {
                                mini_pill(ui, "SAME", Color32::BLACK, th.success());
                            }
                        });
                    } else if !entry.custom_status.is_empty() {
                        let txt = if entry.status_emoji.is_empty() {
                            entry.custom_status.clone()
                        } else {
                            format!("{} {}", entry.status_emoji, entry.custom_status)
                        };
                        ui.label(RichText::new(txt).small().color(th.muted));
                    } else {
                        let sub = match entry.effective_state.as_str() {
                            "playing" => "Playing a game",
                            "using" => "Active on PC",
                            "idle" => "Idle",
                            _ => "Offline",
                        };
                        ui.label(RichText::new(sub).small().color(th.muted));
                    }
                });

                // Right-aligned today total pill
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let totals = local_override_today.or_else(|| {
                        match (entry.today_games_seconds, entry.today_apps_seconds) {
                            (Some(g), Some(a)) => Some((g, a)),
                            _ => None,
                        }
                    });
                    match totals {
                        Some((g, a)) => {
                            let col = if local_override_today.is_some() { AMBER } else { th.text };
                            let lbl = if local_override_today.is_some() {
                                format!("{}*", fmt_hm(g + a))
                            } else {
                                fmt_hm(g + a)
                            };
                            ui.label(RichText::new(lbl).small().strong().color(col));
                        }
                        None => {
                            {
    let lbl = "LOCKED";
    let gal = ui.painter().layout_no_wrap(lbl.to_string(), FontId::proportional(9.5), Color32::from_rgb(226, 232, 240));
    let sz = egui::vec2(gal.size().x + 12.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(4.0_f32), Color32::from_rgb(48, 54, 70));
    ui.painter().rect_stroke(rect, Rounding::same(4.0_f32), Stroke::new(1.0_f32, Color32::from_rgb(96, 106, 128)));
    ui.painter().galley(
        egui::pos2(rect.center().x - gal.size().x * 0.5, rect.center().y - gal.size().y * 0.5),
        gal,
        Color32::from_rgb(226, 232, 240),
    );
}
                        }
                    }
                });
            });
        })
        .response;

    let interact = ui.interact(resp.rect, ui.make_persistent_id(("soc_row", &entry.user_id, is_you)), Sense::click());
    if interact.hovered() && !selected {
        ui.painter().rect_filled(resp.rect, Rounding::same(9.0_f32), bg_row_hover());
    }
    if interact.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    interact.clicked()
}

fn render_discord_profile_preview(ui: &mut Ui, th: &crate::theme::Theme, p: &MyProfile, local_today: (i64, i64), local_streak: i64) {
    let acc = parse_hex_color(&p.accent_color);
    let disp = friendly_name(&p.display_name, &p.username);
    let live_state = if p.invisible_mode || !p.share_presence { "offline" } else { "playing" };
    let sc = state_color(th, live_state, acc);

    egui::Frame::none()
        .fill(bg_card())
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .rounding(Rounding::same(12.0_f32))
        .inner_margin(Margin::same(0.0_f32))
        .show(ui, |ui| {
            // Accent banner
            let w = ui.available_width();
            let (banner_rect, _) = ui.allocate_exact_size(egui::vec2(w, 54.0), Sense::hover());
            ui.painter().rect_filled(
                banner_rect,
                Rounding { nw: 12.0, ne: 12.0, sw: 0.0, se: 0.0 },
                acc,
            );
            egui::Frame::none()
                .inner_margin(Margin::same(14.0_f32))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        avatar_badge(ui, &disp, acc, sc, 24.0);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&disp).size(17.0).strong().color(th.text));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("@{}", p.username)).small().color(th.muted));
                                mini_pill(ui, vis_label(&p.profile_visibility), Color32::WHITE, vis_color(&p.profile_visibility));
                            });
                        });
                    });

                    ui.add_space(8.0);
                    if p.share_status_note && !p.invisible_mode && !p.custom_status.is_empty() {
                        let s = if p.status_emoji.is_empty() {
                            p.custom_status.clone()
                        } else {
                            format!("{} {}", p.status_emoji, p.custom_status)
                        };
                        panel_frame(ui, bg_well(), border_subtle(), 7.0, |ui| {
                            ui.label(RichText::new(s).small().color(th.text));
                        });
                        ui.add_space(6.0);
                    }
                    if !p.bio.is_empty() {
                        ui.label(RichText::new("ABOUT ME").size(10.0).strong().color(th.muted));
                        ui.label(RichText::new(&p.bio).small().color(th.text));
                        ui.add_space(6.0);
                    }
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(RichText::new("WHAT OTHERS SEE").size(10.0).strong().color(th.muted));
                    ui.add_space(4.0);
                    let seen_by = match p.profile_visibility.as_str() {
                        "public" => "Everyone on Discover Public + Friends",
                        "friends" => "Accepted Friends only",
                        _ => "Nobody (Only you)",
                    };
                    ui.label(RichText::new(format!("Audience: {seen_by}")).small().color(th.text));
                    if p.profile_visibility == "private" {
                        ui.label(RichText::new("• Offline • History locked • Status hidden").small().color(th.muted));
                    } else {
                        let pres = if !p.share_presence || p.invisible_mode {
                            "Offline (hidden)"
                        } else if p.share_program_names {
                            "Live + game/app name"
                        } else {
                            "Live status only (name hidden)"
                        };
                        let tot = if p.share_totals {
                            format!("{} today (visible)", fmt_hm(local_today.0 + local_today.1))
                        } else {
                            "Hidden".to_string()
                        };
                        let strk = if p.share_streak {
                            format!("{local_streak}d visible")
                        } else {
                            "Hidden".to_string()
                        };
                        ui.label(RichText::new(format!("• Presence: {pres}")).small().color(th.text));
                        ui.label(RichText::new(format!("• Screen time: {tot}")).small().color(th.text));
                        ui.label(RichText::new(format!("• Streak: {strk}")).small().color(th.text));
                    }
                });
        });
}

// ------------------------------------------------------------ Background jobs

fn spawn_refresh_all(ctx: &egui::Context, include_public: bool, include_notes: bool, quiet: bool) {
    if DIR_BUSY.swap(true, Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let today = today_str();
        let mut first_err: Option<String> = None;

        match online::rpc("get_my_profile", json!({})) {
            Ok(v) => {
                if let Ok(mut rows) = serde_json::from_value::<Vec<MyProfile>>(v) {
                    if let Some(p) = rows.pop() {
                        let mut st = social_slot();
                        if st.profile_draft.is_none() {
                            st.profile_draft = Some(p.clone());
                        }
                        if !st.quick_status_init {
                            st.quick_status_buf = p.custom_status.clone();
                            st.quick_emoji_buf = p.status_emoji.clone();
                            st.quick_status_init = true;
                        }
                        st.profile = Some(p);
                    }
                }
            }
            Err(e) => first_err = Some(e),
        }

        match online::rpc("get_online_directory", json!({ "p_scope": "friends", "p_today": today })) {
            Ok(v) => {
                if let Ok(rows) = serde_json::from_value::<Vec<DirectoryEntry>>(v) {
                    social_slot().friends = rows;
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }

        if let Ok(v) = online::rpc("get_pending_requests", json!({})) {
            if let Ok(rows) = serde_json::from_value::<Vec<PendingRequest>>(v) {
                social_slot().requests = rows;
            }
        }

        if let Ok(v) = online::rpc("get_blocked_users", json!({})) {
            if let Ok(rows) = serde_json::from_value::<Vec<BlockedUser>>(v) {
                social_slot().blocked = rows;
            }
        }

        if include_public {
            if let Ok(v) = online::rpc("get_online_directory", json!({ "p_scope": "public", "p_today": today })) {
                if let Ok(rows) = serde_json::from_value::<Vec<DirectoryEntry>>(v) {
                    social_slot().public_dir = rows;
                }
            }
        }

        if include_notes {
            if let Ok(v) = online::rest_get(
                "/rest/v1/user_notes?select=id,day,title,body,app_name,pinned,updated_at&order=pinned.desc,day.desc,updated_at.desc",
            ) {
                if let Ok(rows) = serde_json::from_value::<Vec<UserNote>>(v) {
                    social_slot().notes = rows;
                }
            }
        }

        {
            let mut st = social_slot();
            st.last_dir_poll_at = Some(Instant::now());
            if let Some(err) = first_err {
                st.last_sync_err = Some(err.clone());
                if !quiet {
                    online::notify(err);
                }
            } else {
                st.last_sync_err = None;
                st.last_synced_label = Local::now().format("%H:%M:%S").to_string();
            }
        }

        DIR_BUSY.store(false, Relaxed);
        ctx.request_repaint();
    });
}

fn spawn_presence_push(
    ctx: &egui::Context,
    client_key: String,
    dev_name: String,
    act: LiveActivity,
    sig: String,
) {
    if PRESENCE_BUSY.swap(true, Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let res = online::rpc(
            "upsert_presence",
            json!({
                "p_client_key": client_key,
                "p_device_name": dev_name,
                "p_state": act.state,
                "p_program_name": act.program_name,
                "p_category": act.category,
                "p_started_at": act.started_at,
            }),
        );
        let mut st = social_slot();
        match res {
            Ok(_) => {
                st.last_sent_sig = sig;
                st.last_presence_at = Some(Instant::now());
                st.last_sync_err = None;
                st.last_synced_label = Local::now().format("%H:%M:%S").to_string();
            }
            Err(e) => st.last_sync_err = Some(e),
        }
        PRESENCE_BUSY.store(false, Relaxed);
        ctx.request_repaint();
    });
}

fn spawn_totals_push(
    ctx: &egui::Context,
    client_key: String,
    dev_name: String,
    entries: Vec<(String, i64, i64)>,
    notify_on_done: bool,
) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let mut err_msg: Option<String> = None;
        for (day, g, a) in entries {
            let g_clamped = g.clamp(0, 86400);
            let a_clamped = a.clamp(0, 86400 - g_clamped);
            if let Err(e) = online::rpc(
                "upsert_daily_total",
                json!({
                    "p_client_key": client_key,
                    "p_device_name": dev_name,
                    "p_day": day,
                    "p_games_seconds": g_clamped,
                    "p_apps_seconds": a_clamped,
                }),
            ) {
                err_msg = Some(e);
                break;
            }
        }
        let mut st = social_slot();
        match err_msg {
            Some(e) => {
                st.last_sync_err = Some(e.clone());
                if notify_on_done {
                    online::notify(format!("Screen-time sync failed: {e}"));
                }
            }
            None => {
                st.last_totals_at = Some(Instant::now());
                st.last_synced_label = Local::now().format("%H:%M:%S").to_string();
                st.last_sync_err = None;
                if notify_on_done {
                    online::notify("Synced live presence & 30-day screen time.");
                }
            }
        }
        ctx.request_repaint();
    });
}

fn spawn_load_history(ctx: &egui::Context, target_uid: String, days: i64) {
    {
        let mut st = social_slot();
        st.detail_loading = true;
        st.detail_history.clear();
        st.detail_days = days;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let today = Local::now().date_naive();
        let start = today - CDur::days(days - 1);
        let res = online::rpc(
            "get_user_screen_time",
            json!({
                "p_target": target_uid,
                "p_start_day": start.format("%Y-%m-%d").to_string(),
                "p_end_day": today.format("%Y-%m-%d").to_string(),
            }),
        );
        let mut st = social_slot();
        if let Ok(v) = res {
            if let Ok(rows) = serde_json::from_value::<Vec<DayTotal>>(v) {
                if st.selected_uid.as_deref() == Some(target_uid.as_str()) {
                    st.detail_history = rows;
                }
            }
        }
        st.detail_loading = false;
        ctx.request_repaint();
    });
}

fn spawn_social_action<F>(ctx: &egui::Context, work: F)
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    if ACTION_BUSY.swap(true, Relaxed) {
        online::notify("Please wait for the current online action to finish.");
        ctx.request_repaint();
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        match work() {
            Ok(msg) if !msg.is_empty() => online::notify(msg),
            Ok(_) => {}
            Err(e) => online::notify(e),
        }
        ACTION_BUSY.store(false, Relaxed);
        ctx.request_repaint();
    });
}

/// Called once per frame from App::update(). Cheap no-op when timers aren't due.
pub(crate) fn tick(ctx: &egui::Context, db: &Db, live: LiveActivity) {
    let uid = online::signed_in_user_id();
    let mut need_initial_fetch = false;
    let mut should_poll_dir = false;
    let mut include_pub = false;
    let mut include_notes = false;
    let mut presence_job: Option<(LiveActivity, String)> = None;
    let mut sync_days_back: Option<i64> = None;

    {
        let mut st = social_slot();
        if !st.pause_loaded {
            st.pause_sharing = load_pause_sharing(db);
            st.pause_loaded = true;
        }
        if st.bound_uid != uid {
            reset_for_signout(&mut st);
            st.bound_uid = uid.clone();
            if uid.is_some() {
                need_initial_fetch = true;
                st.selected_uid = uid.clone();
            }
        }
        st.my_live_state = live.state;
        st.my_live_program = live.program_name.clone();
        st.my_live_category = live.category;
        st.my_live_started_at = live.started_at.clone();

        if uid.is_none() {
            return;
        }

        let social_open = st
            .ui_open_at
            .map(|t| t.elapsed() < Duration::from_secs(3))
            .unwrap_or(false);

        if need_initial_fetch {
            include_pub = true;
            include_notes = true;
            should_poll_dir = true;
        } else {
            let poll_every = if social_open {
                Duration::from_secs(DIR_POLL_ACTIVE_SECS)
            } else {
                Duration::from_secs(DIR_POLL_BG_SECS)
            };
            if st.last_dir_poll_at.map(|t| t.elapsed() >= poll_every).unwrap_or(true) {
                should_poll_dir = true;
                include_pub = social_open && st.subtab == SocialSubTab::Discover;
                include_notes = social_open && st.subtab == SocialSubTab::Notes;
            }
        }

        if let Some(p) = st.profile.as_ref() {
            let allow_presence = p.share_presence && !p.invisible_mode && !st.pause_sharing;
            let effective = if !allow_presence {
                LiveActivity {
                    state: "offline",
                    program_name: None,
                    category: None,
                    started_at: None,
                }
            } else if !p.share_program_names {
                LiveActivity {
                    state: live.state,
                    program_name: None,
                    category: None,
                    started_at: live.started_at.clone(),
                }
            } else {
                let block = st.redacted_buf.clone().unwrap_or_else(|| load_redacted_raw(db));
                let prog = live.program_name.clone().filter(|n| !is_redacted_text(&block, n));
                let cat = if prog.is_some() { live.category } else { None };
                LiveActivity {
                    state: live.state,
                    program_name: prog,
                    category: cat,
                    started_at: live.started_at.clone(),
                }
            };

            let sig = format!(
                "{}|{}|{}",
                effective.state,
                effective.program_name.as_deref().unwrap_or(""),
                effective.category.unwrap_or("")
            );
            let elapsed = st.last_presence_at.map(|t| t.elapsed());
            let changed = sig != st.last_sent_sig;
            let due_heartbeat = elapsed
                .map(|e| e >= Duration::from_secs(HEARTBEAT_SECS))
                .unwrap_or(true);
            let due_change = changed
                && elapsed
                    .map(|e| e >= Duration::from_secs(SWITCH_DEBOUNCE_SECS))
                    .unwrap_or(true);

            if (due_heartbeat && allow_presence) || due_change {
                if !(!allow_presence && st.last_sent_sig == "offline||" && !due_change) {
                    presence_job = Some((effective, sig));
                }
            }

            if p.share_totals && !st.pause_sharing {
                let due = st
                    .last_totals_at
                    .map(|t| t.elapsed() >= Duration::from_secs(TOTALS_SYNC_SECS))
                    .unwrap_or(true);
                if due {
                    if !st.did_initial_totals_backfill {
                        st.did_initial_totals_backfill = true;
                        sync_days_back = Some(30);
                    } else {
                        sync_days_back = Some(2);
                    }
                }
            }
        }
    }

    if should_poll_dir {
        spawn_refresh_all(ctx, include_pub, include_notes, true);
    }
    if let Some((act, sig)) = presence_job {
        spawn_presence_push(ctx, online::device_id(db), online::device_name(db), act, sig);
    }
    if let Some(days) = sync_days_back {
        let today = Local::now().date_naive();
        let start = today - CDur::days(days - 1);
        let entries = db
            .daily_totals(
                &start.format("%Y-%m-%d").to_string(),
                &today.format("%Y-%m-%d").to_string(),
            )
            .unwrap_or_default();
        social_slot().last_totals_at = Some(Instant::now());
        if !entries.is_empty() {
            spawn_totals_push(ctx, online::device_id(db), online::device_name(db), entries, false);
        }
    }
}

/// Called from App::on_exit() to mark this PC offline immediately without hanging.
pub(crate) fn send_offline_sync(db: &Db) {
    if !online::is_signed_in() {
        return;
    }
    online::send_offline_http(&online::device_id(db), &online::device_name(db));
}

enum SocialAction {
    RefreshAll,
    SyncNow,
    SetVisibility(String),
    QuickEnableSharing(String), // "friends" | "public"
    QuickToggleField { field: &'static str, value: bool },
    TogglePause(bool),
    SaveQuickStatus { emoji: String, text: String, expiry_choice: u8 },
    AddFriend(String),
    AcceptRequest(String),
    RemoveFriendship(String, String),
    MessageUser(String),
    BlockUser(String),
    UnblockUser(String),
    SelectEntry(DirectoryEntry),
    LoadHistory(String, i64),
    SaveFriendNote { target_id: String, note: String, pinned: bool },
    #[allow(dead_code)]
    TogglePin { target_id: String, note: String, pinned: bool },
    SaveProfile { draft: MyProfile, expiry_choice: u8 },
    SaveRedacted(String),
    ClearOnlineData,
    CopyText(String, String),
    SaveNote {
        id: Option<String>,
        day: String,
        title: String,
        app_name: String,
        body: String,
        pinned: bool,
    },
    DeleteNote(String),
    JumpAccount,
}

impl App {
    pub(crate) fn page_social(&mut self, ui: &mut Ui) {
        sync_social_palette(&self.theme, crate::widgets::has_backdrop_flag(ui.ctx()));
        let chat_ctx = ui.ctx().clone();
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();
        self.poll_online_messages();

        if !online::is_signed_in() {
            panel_frame(ui, bg_panel(), border_subtle(), 20.0, |ui| {
                empty_state(
                    ui,
                    &th,
                    Icon::Overview,
                    "Sign in to unlock Friends, Live Presence & History",
                    "See what friends are playing, compare 7d/30d screen time, set custom statuses, and sync notes to your account. Everything stays private until you turn sharing on.",
                );
                ui.add_space(10.0);
                if primary_button(ui, &th, "Open Settings -> Account") {
                    self.tab = Tab::Settings;
                }
            });
            return;
        }

        // Refresh local 30-day SQLite snapshot every 5s (keeps YOU card accurate even while Private)
        let need_local = social_slot()
            .local_loaded_at
            .map(|t| t.elapsed() >= Duration::from_secs(LOCAL_REFRESH_SECS))
            .unwrap_or(true);
        if need_local {
            let local_rows = read_local_30d(&self.db);
            let mut st = social_slot();
            st.local_history = local_rows;
            st.local_loaded_at = Some(Instant::now());
        }

        let action_busy = ACTION_BUSY.load(Relaxed);
        let dir_busy = DIR_BUSY.load(Relaxed);
        let mut actions: Vec<SocialAction> = Vec::new();
        let avail_w = ui.available_width();

        {
            let mut st_guard = social_slot();
            st_guard.ui_open_at = Some(Instant::now());
            if st_guard.redacted_buf.is_none() {
                st_guard.redacted_buf = Some(load_redacted_raw(&self.db));
            }
            if st_guard.note_day.is_empty() {
                st_guard.note_day = today_str();
            }

            let st = &mut *st_guard;
            let me_uid = st.bound_uid.clone().unwrap_or_default();
            if st.selected_uid.is_none() && !me_uid.is_empty() {
                st.selected_uid = Some(me_uid.clone());
            }

            let today_s = today_str();
            let local_today: (i64, i64) = st
                .local_history
                .iter()
                .find(|r| r.day == today_s)
                .map(|r| (r.games_seconds, r.apps_seconds))
                .unwrap_or((0, 0));
            let local_streak = compute_streak_local(&st.local_history);
            let my_live_prog_low = st.my_live_program.clone().unwrap_or_default().to_lowercase();
            let incoming_count = st.requests.iter().filter(|r| r.direction == "incoming").count();

            // Separate YOU from real friends (fixes "0/2" counting yourself!)
            let real_friends: Vec<DirectoryEntry> = st
                .friends
                .iter()
                .filter(|f| f.user_id != me_uid && f.relation != "self")
                .cloned()
                .collect();
            let friends_online = real_friends.iter().filter(|f| f.effective_state != "offline").count();

            // Build an accurate local-aware DirectoryEntry for YOU
            let you_entry: Option<DirectoryEntry> = st.profile.as_ref().map(|p| {
                let server_self = st.friends.iter().find(|f| f.user_id == me_uid);
                let eff_state = if p.invisible_mode || st.pause_sharing {
                    "offline".to_string()
                } else {
                    st.my_live_state.to_string()
                };
                DirectoryEntry {
                    user_id: me_uid.clone(),
                    username: p.username.clone(),
                    display_name: p.display_name.clone(),
                    bio: p.bio.clone(),
                    accent_color: p.accent_color.clone(),
                    profile_visibility: p.profile_visibility.clone(),
                    relation: "self".to_string(),
                    effective_state: eff_state,
                    program_name: st.my_live_program.clone(),
                    category: st.my_live_category.map(|c| c.to_string()),
                    started_at: st.my_live_started_at.clone(),
                    updated_at: None,
                    custom_status: p.custom_status.clone(),
                    status_emoji: p.status_emoji.clone(),
                    today_games_seconds: Some(local_today.0),
                    today_apps_seconds: Some(local_today.1),
                    streak_days: Some(local_streak.max(server_self.and_then(|s| s.streak_days).unwrap_or(0))),
                    is_pinned: false,
                    my_note: String::new(),
                }
            });

            // -------------------------------------------------- 1. Clean 2-Row Discord Header
            panel_frame(ui, bg_panel(), border_subtle(), 10.0, |ui| {
                let has_bg = crate::widgets::has_backdrop_flag(ui.ctx());
                let ctrl_bg = crate::ui_kit::well_fill(&th, has_bg);
                let ctrl_border = crate::ui_kit::hairline(&th).color;

                // Row 1: Navigation tabs only (theme-matched, wraps cleanly across aspect ratios)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                    let f_lbl = format!("Friends ({friends_online}/{})", real_friends.len());
                    if chip(ui, &th, &f_lbl, st.subtab == SocialSubTab::Friends) {
                        st.subtab = SocialSubTab::Friends;
                    }
                    let chat_unread = crate::chat::unread_total();
                    let chat_lbl = if chat_unread > 0 { format!("Chat ({chat_unread})") } else { "Chat".to_string() };
                    let chat_fill = if chat_unread > 0 { th.danger() } else { crate::theme::with_alpha(th.accent, 0.22) };
                    let chat_fg = if chat_unread > 0 { crate::theme::contrast(chat_fill) } else { th.text };
                    let chat_stroke = if chat_unread > 0 { th.danger() } else { crate::theme::with_alpha(th.accent, 0.65) };
                    let chat_btn = egui::Button::new(RichText::new(chat_lbl).small().strong().color(chat_fg))
                        .fill(chat_fill)
                        .stroke(Stroke::new(1.0_f32, chat_stroke))
                        .rounding(Rounding::same(12.0_f32));
                    if ui.add(chat_btn).clicked() {
                        OPEN_CHAT_REQ.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if chip(ui, &th, "Discover", st.subtab == SocialSubTab::Discover) {
                        st.subtab = SocialSubTab::Discover;
                        if st.public_dir.is_empty() {
                            actions.push(SocialAction::RefreshAll);
                        }
                    }
                    if chip(ui, &th, "Leaderboard", st.subtab == SocialSubTab::Leaderboard) {
                        st.subtab = SocialSubTab::Leaderboard;
                    }
                    let r_lbl = if incoming_count > 0 {
                        format!("Requests ({incoming_count})")
                    } else {
                        "Requests".to_string()
                    };
                    if chip(ui, &th, &r_lbl, st.subtab == SocialSubTab::Requests) {
                        st.subtab = SocialSubTab::Requests;
                    }
                    if chip(ui, &th, "Privacy", st.subtab == SocialSubTab::Privacy) {
                        st.subtab = SocialSubTab::Privacy;
                    }
                    if chip(ui, &th, &format!("Notes ({})", st.notes.len()), st.subtab == SocialSubTab::Notes) {
                        st.subtab = SocialSubTab::Notes;
                    }
                    if chip(ui, &th, &format!("Blocked ({})", st.blocked.len()), st.subtab == SocialSubTab::Blocked) {
                        st.subtab = SocialSubTab::Blocked;
                    }
                    if dir_busy || action_busy {
                        ui.spinner();
                    }
                });

                ui.add_space(6.0);
                crate::ui_kit::divider(ui, &th);
                ui.add_space(6.0);

                // Row 2: Sharing status + Mode + Quick actions (no squeezing pills onto the same line)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                    if let Some(p) = st.profile.as_ref() {
                        let (_sharing_on, badge_lbl, _, badge_col) = compute_sharing_status(p, st.pause_sharing);
                        egui::Frame::none()
                            .fill(crate::theme::with_alpha(badge_col, 0.16))
                            .stroke(Stroke::new(1.0_f32, crate::theme::with_alpha(badge_col, 0.65)))
                            .rounding(Rounding::same(6.0_f32))
                            .inner_margin(Margin::symmetric(8.0_f32, 3.0_f32))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("SHARING  {badge_lbl}"))
                                            .size(10.5)
                                            .strong()
                                            .color(badge_col),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            });

                        ui.label(RichText::new("Mode:").size(10.5).color(th.muted));
                        for (val, lbl) in [("private", "Private"), ("friends", "Friends"), ("public", "Public")] {
                            let active = p.profile_visibility == val;
                            let fill = if active { vis_color(val) } else { ctrl_bg };
                            let fg = if active { crate::theme::contrast(fill) } else { th.muted };
                            let btn = egui::Button::new(RichText::new(lbl).small().color(fg))
                                .fill(fill)
                                .stroke(Stroke::new(1.0_f32, if active { vis_color(val) } else { ctrl_border }));
                            if ui.add_enabled(!action_busy, btn).clicked() && !active {
                                actions.push(SocialAction::SetVisibility(val.to_string()));
                            }
                        }

                        if p.profile_visibility != "private" {
                            let inv_lbl = if p.invisible_mode { "Appear Offline: ON" } else { "Appear Offline: OFF" };
                            let inv_fill = if p.invisible_mode { crate::theme::with_alpha(th.muted, 0.35) } else { ctrl_bg };
                            let inv_fg = if p.invisible_mode { crate::theme::contrast(inv_fill) } else { th.text };
                            let inv_btn = egui::Button::new(RichText::new(inv_lbl).small().color(inv_fg))
                                .fill(inv_fill)
                                .stroke(Stroke::new(1.0_f32, ctrl_border));
                            if ui.add_enabled(!action_busy, inv_btn).clicked() {
                                actions.push(SocialAction::QuickToggleField {
                                    field: "invisible_mode",
                                    value: !p.invisible_mode,
                                });
                            }
                        }

                        let pause_lbl = if st.pause_sharing { "Resume Sharing" } else { "Pause Sharing" };
                        let pause_fill = if st.pause_sharing { AMBER } else { ctrl_bg };
                        let pause_fg = if st.pause_sharing { Color32::BLACK } else { th.text };
                        let pause_btn = egui::Button::new(RichText::new(pause_lbl).small().color(pause_fg))
                            .fill(pause_fill)
                            .stroke(Stroke::new(1.0_f32, if st.pause_sharing { AMBER } else { ctrl_border }));
                        if ui.add(pause_btn).clicked() {
                            actions.push(SocialAction::TogglePause(!st.pause_sharing));
                        }
                    }

                    if ui.add_enabled(!action_busy, egui::Button::new("Sync 30d").small()).clicked() {
                        actions.push(SocialAction::SyncNow);
                    }
                    if ui.add_enabled(!dir_busy, egui::Button::new("Refresh").small()).clicked() {
                        actions.push(SocialAction::RefreshAll);
                    }
                });

                // Row 3: Dedicated non-wrapping visibility checklist (prevents vertical char wrap)
                if let Some(p) = st.profile.as_ref() {
                    let (sharing_on, _, _, _) = compute_sharing_status(p, st.pause_sharing);
                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        let state_word = if sharing_on { "Shared:" } else { "Hidden:" };
                        ui.label(RichText::new(state_word).size(10.0).strong().color(th.muted));
                        for (lbl, on) in [
                            ("Presence", p.share_presence && sharing_on),
                            ("Screen Time", p.share_totals && sharing_on),
                            ("Status", p.share_status_note && sharing_on),
                        ] {
                            let bg = if on {
                                crate::theme::with_alpha(GAMES_COL, 0.16)
                            } else {
                                ctrl_bg
                            };
                            let fg = if on { GAMES_COL } else { th.muted };
                            let brd = if on { crate::theme::with_alpha(GAMES_COL, 0.48) } else { ctrl_border };
                            egui::Frame::none()
                                .fill(bg)
                                .stroke(Stroke::new(1.0_f32, brd))
                                .rounding(Rounding::same(5.0_f32))
                                .inner_margin(Margin::symmetric(7.0_f32, 2.0_f32))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{lbl}: {}", if on { "ON" } else { "OFF" }))
                                                .size(10.0)
                                                .strong()
                                                .color(fg),
                                        )
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                    );
                                });
                        }
                    });
                }

                if let Some(err) = &st.last_sync_err {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Sync notice: {err}")).small().color(AMBER));
                }
            });

            // -------------------------------------------------- 2. Plain-English Sharing Action Strip
            if let Some(p) = st.profile.as_ref() {
                let (sharing_on, _, desc, strip_col) = compute_sharing_status(p, st.pause_sharing);
                if !sharing_on && matches!(st.subtab, SocialSubTab::Friends | SocialSubTab::Discover) {
                    ui.add_space(7.0);
                    let banner_fill = crate::theme::with_alpha(strip_col, 0.13);
                    panel_frame(ui, banner_fill, crate::theme::with_alpha(strip_col, 0.55), 8.0, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                            let local_txt = fmt_hm(local_today.0 + local_today.1);
                            ui.label(RichText::new(format!("{desc} Local today: {local_txt}.")).small().strong().color(th.text));
                            if st.pause_sharing {
                                if ui.button("Resume Sharing").clicked() {
                                    actions.push(SocialAction::TogglePause(false));
                                }
                            } else if p.invisible_mode && p.profile_visibility != "private" {
                                if ui.add_enabled(!action_busy, egui::Button::new("Go Visible")).clicked() {
                                    actions.push(SocialAction::QuickToggleField {
                                        field: "invisible_mode",
                                        value: false,
                                    });
                                }
                            } else {
                                if ui.add_enabled(!action_busy, egui::Button::new("Share with Friends")).clicked() {
                                    actions.push(SocialAction::QuickEnableSharing("friends".to_string()));
                                }
                                if ui.add_enabled(!action_busy, egui::Button::new("Go Public")).clicked() {
                                    actions.push(SocialAction::QuickEnableSharing("public".to_string()));
                                }
                            }
                            if ui.small_button("Customize Privacy").clicked() {
                                st.subtab = SocialSubTab::Privacy;
                            }
                        });
                    });
                }
            }

            ui.add_space(8.0);

            // -------------------------------------------------- 3. Active View
            match st.subtab {
                SocialSubTab::Friends | SocialSubTab::Discover => {
                    let is_public_view = st.subtab == SocialSubTab::Discover;
                    let source = if is_public_view { &st.public_dir } else { &real_friends };
                    let needle = st.search.trim().to_lowercase();

                    let filtered: Vec<DirectoryEntry> = source
                        .iter()
                        .filter(|e| match st.filter {
                            StatusFilter::All => true,
                            StatusFilter::Online => e.effective_state != "offline",
                            StatusFilter::Playing => e.effective_state == "playing",
                            StatusFilter::Active => e.effective_state == "using",
                            StatusFilter::Offline => e.effective_state == "offline",
                        })
                        .filter(|e| {
                            if needle.is_empty() {
                                return true;
                            }
                            e.username.to_lowercase().contains(&needle)
                                || e.display_name.to_lowercase().contains(&needle)
                                || e.custom_status.to_lowercase().contains(&needle)
                                || e.program_name.as_deref().unwrap_or("").to_lowercase().contains(&needle)
                        })
                        .cloned()
                        .collect();

                    // Resolve currently selected entry for the persistent right inspector
                    let sel_id = st.selected_uid.clone().unwrap_or_else(|| me_uid.clone());
                    let inspector_entry: Option<DirectoryEntry> = if sel_id == me_uid {
                        you_entry.clone()
                    } else {
                        real_friends
                            .iter()
                            .find(|e| e.user_id == sel_id)
                            .or_else(|| st.public_dir.iter().find(|e| e.user_id == sel_id))
                            .cloned()
                            .or_else(|| you_entry.clone())
                    };

                    let split_side_by_side = avail_w >= 690.0;
                    let left_w = if split_side_by_side {
                        (avail_w * 0.54).clamp(320.0, 560.0)
                    } else {
                        avail_w
                    };
                    let right_w = if split_side_by_side {
                        (avail_w - left_w - 14.0).max(290.0)
                    } else {
                        avail_w
                    };

                    let render_left = |ui: &mut Ui, st: &mut SocialState, actions: &mut Vec<SocialAction>| {
                        panel_frame(ui, bg_panel(), border_subtle(), 12.0, |ui| {
                            ui.set_width(ui.available_width());
                            // Compact search + inline Add Friend
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.search)
                                        .hint_text("Search friends or games...")
                                        .desired_width(175.0),
                                );
                                if !is_public_view {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut st.add_username)
                                            .hint_text("@username")
                                            .char_limit(20)
                                            .desired_width(120.0),
                                    );
                                    if ui.add_enabled(!action_busy, egui::Button::new("Add")).clicked() {
                                        let u = st.add_username.trim().trim_start_matches('@').to_lowercase();
                                        actions.push(SocialAction::AddFriend(u));
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                for (fl, lbl) in [
                                    (StatusFilter::All, "All"),
                                    (StatusFilter::Online, "Online"),
                                    (StatusFilter::Playing, "Playing"),
                                    (StatusFilter::Active, "Active"),
                                    (StatusFilter::Offline, "Offline"),
                                ] {
                                    if chip(ui, &th, lbl, st.filter == fl) {
                                        st.filter = fl;
                                    }
                                }
                            });
                            ui.add_space(10.0);

                            // Pinned YOU card (not counted inside Friends)
                            if let Some(you) = &you_entry {
                                if !is_public_view {
                                    ui.label(RichText::new("YOU").size(10.5).strong().color(th.muted));
                                    ui.add_space(3.0);
                                    let is_local_only = st.profile.as_ref().map(|p| !p.share_totals || p.profile_visibility == "private").unwrap_or(true);
                                    let ov = if is_local_only { Some(local_today) } else { None };
                                    if member_row(ui, &th, you, sel_id == me_uid, true, &my_live_prog_low, ov) {
                                        actions.push(SocialAction::SelectEntry(you.clone()));
                                    }
                                    if is_local_only {
                                        ui.label(
                                            RichText::new("* Local today (not shared with friends yet)")
                                                .size(10.0)
                                                .color(AMBER),
                                        );
                                    }
                                    ui.add_space(10.0);
                                }
                            }

                            let online_list: Vec<&DirectoryEntry> = filtered.iter().filter(|e| e.effective_state != "offline").collect();
                            let offline_list: Vec<&DirectoryEntry> = filtered.iter().filter(|e| e.effective_state == "offline").collect();

                            if filtered.is_empty() {
                                ui.add_space(8.0);
                                empty_state(
                                    ui,
                                    &th,
                                    Icon::Apps,
                                    if is_public_view { "No public profiles yet" } else { "No matching friends" },
                                    if is_public_view {
                                        "Switch your profile to Public to appear here, or wait for others to opt in."
                                    } else {
                                        "Add a friend by @username above or change your status filter."
                                    },
                                );
                            } else {
                                if !online_list.is_empty() {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} — {}",
                                            if is_public_view { "PUBLIC & ONLINE" } else { "ONLINE" },
                                            online_list.len()
                                        ))
                                        .size(10.5)
                                        .strong()
                                        .color(th.success()),
                                    );
                                    ui.add_space(4.0);
                                    for e in online_list {
                                        let is_you = e.user_id == me_uid;
                                        if member_row(ui, &th, e, sel_id == e.user_id, is_you, &my_live_prog_low, None) {
                                            actions.push(SocialAction::SelectEntry(e.clone()));
                                        }
                                        ui.add_space(4.0);
                                    }
                                    ui.add_space(8.0);
                                }
                                if !offline_list.is_empty() {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} — {}",
                                            if is_public_view { "PUBLIC & OFFLINE" } else { "OFFLINE" },
                                            offline_list.len()
                                        ))
                                        .size(10.5)
                                        .strong()
                                        .color(th.muted),
                                    );
                                    ui.add_space(4.0);
                                    for e in offline_list {
                                        let is_you = e.user_id == me_uid;
                                        if member_row(ui, &th, e, sel_id == e.user_id, is_you, &my_live_prog_low, None) {
                                            actions.push(SocialAction::SelectEntry(e.clone()));
                                        }
                                        ui.add_space(4.0);
                                    }
                                }
                            }
                            if !st.last_synced_label.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(format!("Synced {} · DMs & group chats live in the Chat tab", st.last_synced_label))
                                        .size(10.0)
                                        .color(th.muted),
                                );
                            }
                        });
                    };

                    let render_right = |ui: &mut Ui, st: &mut SocialState, actions: &mut Vec<SocialAction>| {
                        if let Some(detail) = &inspector_entry {
                            let is_you = detail.user_id == me_uid;
                            let acc = parse_hex_color(&detail.accent_color);
                            let sc = state_color(&th, &detail.effective_state, acc);
                            let disp = friendly_name(&detail.display_name, &detail.username);

                            egui::Frame::none()
                                .fill(bg_card())
                                .stroke(Stroke::new(1.0_f32, border_subtle()))
                                .rounding(Rounding::same(12.0_f32))
                                .inner_margin(Margin::same(0.0_f32))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    // Accent banner header
                                    let bw = ui.available_width();
                                    let (banner_rect, _) = ui.allocate_exact_size(egui::vec2(bw, 56.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        banner_rect,
                                        Rounding { nw: 12.0, ne: 12.0, sw: 0.0, se: 0.0 },
                                        acc,
                                    );

                                    egui::Frame::none()
                                        .inner_margin(Margin::same(14.0_f32))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                avatar_badge(ui, &disp, acc, sc, 26.0);
                                                ui.add_space(8.0);
                                                ui.vertical(|ui| {
                                                    ui.label(RichText::new(&disp).size(18.0).strong().color(th.text));
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label(RichText::new(format!("@{}", detail.username)).small().color(th.muted));
                                                        if ui.small_button("Copy").clicked() {
                                                            actions.push(SocialAction::CopyText(
                                                                format!("@{}", detail.username),
                                                                format!("Copied @{} to clipboard.", detail.username),
                                                            ));
                                                        }
                                                    });
                                                    ui.horizontal_wrapped(|ui| {
                                                        let self_hidden = is_you && st.profile.as_ref().map(|p| !compute_sharing_status(p, st.pause_sharing).0).unwrap_or(false);
                                                        let st_lbl = if self_hidden && detail.effective_state == "offline" { "HIDDEN" } else { state_label(&detail.effective_state) };
                                                        mini_pill(ui, st_lbl, crate::theme::contrast(sc), sc);
                                                        let vc = vis_color(&detail.profile_visibility);
                                                        mini_pill(ui, vis_label(&detail.profile_visibility), crate::theme::contrast(vc), vc);
                                                        if is_you {
                                                            mini_pill(ui, "YOU", crate::theme::contrast(ui_accent()), ui_accent());
                                                        }
                                                    });
                                                });
                                            });

                                            if !detail.custom_status.is_empty() {
                                                ui.add_space(8.0);
                                                let txt = if detail.status_emoji.is_empty() {
                                                    detail.custom_status.clone()
                                                } else {
                                                    format!("{} {}", detail.status_emoji, detail.custom_status)
                                                };
                                                panel_frame(ui, bg_well(), border_subtle(), 8.0, |ui| {
                                                    ui.label(RichText::new(txt).small().color(th.text));
                                                });
                                            }

                                            if !detail.bio.is_empty() {
                                                ui.add_space(8.0);
                                                ui.label(RichText::new("ABOUT ME").size(10.0).strong().color(th.muted));
                                                ui.label(RichText::new(&detail.bio).small().color(th.text));
                                            }

                                            // Live Activity box
                                            if let Some(prog) = &detail.program_name {
                                                ui.add_space(8.0);
                                                panel_frame(ui, bg_well(), sc, 9.0, |ui| {
                                                    let header = if detail.category.as_deref() == Some("game") {
                                                        "PLAYING A GAME"
                                                    } else {
                                                        "ACTIVE APP"
                                                    };
                                                    ui.label(RichText::new(header).size(10.0).strong().color(sc));
                                                    ui.label(RichText::new(prog).strong().color(th.text));
                                                    if let Some(el) = detail.started_at.as_deref().and_then(elapsed_since_rfc3339) {
                                                        ui.label(RichText::new(format!("{} elapsed", fmt_dur(el))).small().color(th.muted));
                                                    }
                                                });
                                            }

                                            ui.add_space(10.0);
                                            ui.separator();
                                            ui.add_space(8.0);

                                            // History section header
                                            ui.horizontal_wrapped(|ui| {
                                                ui.label(RichText::new("SCREEN TIME HISTORY").size(10.5).strong().color(th.muted));
                                                if is_you {
                                                    let synced = st.profile.as_ref().map(|p| p.share_totals && p.profile_visibility != "private").unwrap_or(false);
                                                    if synced {
                                                        mini_pill(ui, "SHARED", Color32::WHITE, GAMES_COL);
                                                    } else {
                                                        mini_pill(ui, "LOCAL ONLY", Color32::BLACK, AMBER);
                                                    }
                                                }
                                                if chip(ui, &th, "7d", st.detail_days == 7) {
                                                    if is_you {
                                                        st.detail_days = 7;
                                                    } else {
                                                        actions.push(SocialAction::LoadHistory(detail.user_id.clone(), 7));
                                                    }
                                                }
                                                if chip(ui, &th, "30d", st.detail_days == 30) {
                                                    if is_you {
                                                        st.detail_days = 30;
                                                    } else {
                                                        actions.push(SocialAction::LoadHistory(detail.user_id.clone(), 30));
                                                    }
                                                }
                                                if !is_you && st.detail_loading {
                                                    ui.spinner();
                                                }
                                            });
                                            ui.add_space(6.0);

                                            // Choose data source: local SQLite for YOU, server RPC for others
                                            let active_history: Vec<DayTotal> = if is_you {
                                                st.local_history.clone()
                                            } else {
                                                st.detail_history.clone()
                                            };
                                            let can_show_totals = is_you || detail.today_games_seconds.is_some() || !active_history.is_empty();

                                            if can_show_totals {
                                                let today_d = Local::now().date_naive();
                                                let mut chart_data: Vec<(NaiveDate, i64, i64)> = Vec::new();
                                                let mut sum_g = 0i64;
                                                let mut sum_a = 0i64;
                                                let mut active_days = 0i64;
                                                for offset in (0..st.detail_days).rev() {
                                                    let d = today_d - CDur::days(offset);
                                                    let ds = d.format("%Y-%m-%d").to_string();
                                                    let (g, a) = active_history
                                                        .iter()
                                                        .find(|r| r.day == ds)
                                                        .map(|r| (r.games_seconds, r.apps_seconds))
                                                        .unwrap_or((0, 0));
                                                    sum_g += g;
                                                    sum_a += a;
                                                    if g + a > 0 {
                                                        active_days += 1;
                                                    }
                                                    chart_data.push((d, g, a));
                                                }
                                                let sum_all = sum_g + sum_a;
                                                let today_pair = if is_you {
                                                    local_today
                                                } else {
                                                    (detail.today_games_seconds.unwrap_or(0), detail.today_apps_seconds.unwrap_or(0))
                                                };
                                                let avg = if active_days > 0 { sum_all / active_days } else { 0 };
                                                let tile_w = ((ui.available_width() - 12.0) / 3.0).max(78.0);

                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                                    kpi_tile(ui, &th, "TODAY", &fmt_hm(today_pair.0 + today_pair.1), th.text, tile_w);
                                                    kpi_tile(ui, &th, &format!("{}D TOTAL", st.detail_days), &fmt_hm(sum_all), acc, tile_w);
                                                    kpi_tile(ui, &th, "AVG/DAY", &fmt_hm(avg), GAMES_COL, tile_w);
                                                });
                                                ui.add_space(6.0);

                                                if sum_all > 0 {
                                                    let gf = sum_g as f32 / sum_all as f32;
                                                    let bw = ui.available_width();
                                                    bar(ui, &th, gf, GAMES_COL, bw, 7.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label(RichText::new(format!("Games: {} ({})", fmt_hm(sum_g), fmt_pct(sum_g, sum_all))).size(10.5).color(GAMES_COL));
                                                        ui.label(RichText::new(format!("Apps: {} ({})", fmt_hm(sum_a), fmt_pct(sum_a, sum_all))).size(10.5).color(APPS_COL));
                                                        if let Some(s) = detail.streak_days {
                                                            if s > 0 {
                                                                ui.label(RichText::new(format!("Streak: {s}d")).size(10.5).color(AMBER));
                                                            }
                                                        }
                                                    });
                                                    ui.add_space(6.0);
                                                    day_chart(ui, &th, &chart_data, 120.0);
                                                    ui.add_space(6.0);
                                                    // Exact recent day rows
                                                    for (d, g, a) in chart_data.iter().rev().take(7) {
                                                        if *g + *a == 0 {
                                                            continue;
                                                        }
                                                        ui.horizontal(|ui| {
                                                            ui.label(RichText::new(d.format("%a, %b %d").to_string()).size(11.0).color(th.muted));
                                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                ui.label(
                                                                    RichText::new(format!("{}  ({}g · {}a)", fmt_hm(g + a), fmt_short(*g), fmt_short(*a)))
                                                                        .size(11.0)
                                                                        .color(th.text),
                                                                );
                                                            });
                                                        });
                                                    }
                                                } else if !st.detail_loading {
                                                    panel_frame(ui, bg_well(), border_subtle(), 10.0, |ui| {
                                                        ui.label(RichText::new("No recorded screen time in this window yet.").small().color(th.muted));
                                                    });
                                                }
                                            } else {
                                                // Clear explanation why a friend's history is locked
                                                panel_frame(ui, bg_well(), border_subtle(), 12.0, |ui| {
                                                    ui.label(RichText::new("Screen time & history are private").strong().color(th.text));
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "@{} hasn't enabled \"Share daily screen time\" yet (and visibility must be Friends or Public).",
                                                            detail.username
                                                        ))
                                                        .small()
                                                        .color(th.muted),
                                                    );
                                                });
                                            }

                                            // Bottom area: Quick controls for YOU OR Note/Block for friend
                                            ui.add_space(10.0);
                                            ui.separator();
                                            ui.add_space(8.0);

                                            if is_you {
                                                ui.label(RichText::new("CUSTOM STATUS").size(10.0).strong().color(th.muted));
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut st.quick_emoji_buf)
                                                            .hint_text("Tag")
                                                            .char_limit(16)
                                                            .desired_width(58.0),
                                                    );
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut st.quick_status_buf)
                                                            .hint_text("What are you up to?")
                                                            .char_limit(100)
                                                            .desired_width((ui.available_width() - 62.0).max(100.0)),
                                                    );
                                                    if ui.add_enabled(!action_busy, egui::Button::new("Set")).clicked() {
                                                        actions.push(SocialAction::SaveQuickStatus {
                                                            emoji: st.quick_emoji_buf.trim().to_string(),
                                                            text: st.quick_status_buf.trim().to_string(),
                                                            expiry_choice: 3, // 4h default
                                                        });
                                                    }
                                                });
                                                ui.add_space(8.0);
                                                if let Some(p) = st.profile.clone() {
                                                    ui.label(RichText::new("QUICK PRIVACY SWITCHES").size(10.0).strong().color(th.muted));
                                                    ui.add_space(3.0);
                                                    let mut v_pres = p.share_presence;
                                                    let mut v_prog = p.share_program_names;
                                                    let mut v_tot = p.share_totals;
                                                    let mut v_strk = p.share_streak;
                                                    if ui.checkbox(&mut v_pres, "Share live online status").changed() {
                                                        actions.push(SocialAction::QuickToggleField { field: "share_presence", value: v_pres });
                                                    }
                                                    if ui.checkbox(&mut v_prog, "Share active game / app name").changed() {
                                                        actions.push(SocialAction::QuickToggleField { field: "share_program_names", value: v_prog });
                                                    }
                                                    if ui.checkbox(&mut v_tot, "Share daily screen time & history").changed() {
                                                        actions.push(SocialAction::QuickToggleField { field: "share_totals", value: v_tot });
                                                    }
                                                    if ui.checkbox(&mut v_strk, "Share activity streak").changed() {
                                                        actions.push(SocialAction::QuickToggleField { field: "share_streak", value: v_strk });
                                                    }
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        if ui.button("Full Privacy Studio").clicked() {
                                                            st.subtab = SocialSubTab::Privacy;
                                                        }
                                                        if ui.add_enabled(!action_busy, egui::Button::new("Sync 30d Now")).clicked() {
                                                            actions.push(SocialAction::SyncNow);
                                                        }
                                                    });
                                                }
                                            } else {
                                                // Friend / Public private note (Discord NOTE box)
                                                ui.label(RichText::new("PRIVATE NOTE (ONLY YOU SEE THIS)").size(10.0).strong().color(th.muted));
                                                ui.add(
                                                    egui::TextEdit::multiline(&mut st.detail_note_buf)
                                                        .hint_text("Click to add a note about this friend...")
                                                        .desired_rows(2)
                                                        .desired_width(ui.available_width())
                                                        .char_limit(500),
                                                );
                                                ui.checkbox(&mut st.detail_note_pinned, "Pin to top of Friends list");
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui.add_enabled(!action_busy, egui::Button::new("Save note")).clicked() {
                                                        actions.push(SocialAction::SaveFriendNote {
                                                            target_id: detail.user_id.clone(),
                                                            note: st.detail_note_buf.clone(),
                                                            pinned: st.detail_note_pinned,
                                                        });
                                                    }
                                                    if detail.relation == "public" {
                                                        if ui.add_enabled(!action_busy, egui::Button::new("Add friend")).clicked() {
                                                            actions.push(SocialAction::AddFriend(detail.username.clone()));
                                                        }
                                                    } else if detail.relation == "friend" {
                                                        if st.confirm_remove_uid.as_deref() == Some(detail.user_id.as_str()) {
                                                            if danger_button(ui, &th, "Confirm Remove") {
                                                                actions.push(SocialAction::RemoveFriendship(me_uid.clone(), detail.user_id.clone()));
                                                                st.confirm_remove_uid = None;
                                                            }
                                                            if ui.small_button("Cancel").clicked() {
                                                                st.confirm_remove_uid = None;
                                                            }
                                                        } else {
                                                            let msg_btn = egui::Button::new(
                                                                RichText::new("Message").small().strong().color(Color32::WHITE),
                                                            )
                                                            .fill(BLURPLE);
                                                            if ui.add(msg_btn).clicked() {
                                                                actions.push(SocialAction::MessageUser(detail.user_id.clone()));
                                                            }
                                                            if ui.small_button("Remove friend").clicked() {
                                                                st.confirm_remove_uid = Some(detail.user_id.clone());
                                                            }
                                                        }
                                                    }
                                                    if st.confirm_block_uid.as_deref() == Some(detail.user_id.as_str()) {
                                                        if danger_button(ui, &th, "Confirm Block") {
                                                            actions.push(SocialAction::BlockUser(detail.user_id.clone()));
                                                            st.confirm_block_uid = None;
                                                        }
                                                        if ui.small_button("Cancel").clicked() {
                                                            st.confirm_block_uid = None;
                                                        }
                                                    } else if secondary_button(ui, &th, "Block") {
                                                        st.confirm_block_uid = Some(detail.user_id.clone());
                                                    }
                                                });
                                            }
                                        });
                                });
                        }
                    };

                    if split_side_by_side {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(left_w);
                                ui.set_max_width(left_w);
                                render_left(ui, st, &mut actions);
                            });
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                ui.set_width(right_w);
                                ui.set_max_width(right_w);
                                render_right(ui, st, &mut actions);
                            });
                        });
                    } else {
                        render_left(ui, st, &mut actions);
                        ui.add_space(10.0);
                        render_right(ui, st, &mut actions);
                    }
                }

                SocialSubTab::Leaderboard => {
                    struct LbRow {
                        user_id: String,
                        name: String,
                        username: String,
                        is_you: bool,
                        shared: bool,
                        local_only: bool,
                        games: i64,
                        apps: i64,
                        streak: i64,
                        state: String,
                    }

                    let sort_id = egui::Id::new("social_lb_sort");
                    let sort_mode: u8 = ui.ctx().data(|d| d.get_temp::<u8>(sort_id)).unwrap_or(0);
                    let mut next_sort = sort_mode;

                    let mut rows: Vec<LbRow> = Vec::new();
                    let lb_me = st.bound_uid.clone().unwrap_or_default();

                    if let Some(p) = st.profile.as_ref() {
                        let disp = p.display_name.trim();
                        let (sharing_on, _, _, _) = compute_sharing_status(p, st.pause_sharing);
                        rows.push(LbRow {
                            user_id: lb_me,
                            name: if disp.is_empty() { p.username.clone() } else { disp.to_string() },
                            username: p.username.clone(),
                            is_you: true,
                            shared: true,
                            local_only: !(sharing_on && p.share_totals),
                            games: local_today.0.max(0),
                            apps: local_today.1.max(0),
                            streak: local_streak.max(0),
                            state: if sharing_on { "using".to_string() } else { "offline".to_string() },
                        });
                    }

                    for f in &real_friends {
                        let disp = f.display_name.trim();
                        let (shared, g, a) = match (f.today_games_seconds, f.today_apps_seconds) {
                            (Some(g), Some(a)) => (true, g.max(0), a.max(0)),
                            _ => (false, 0, 0),
                        };
                        rows.push(LbRow {
                            user_id: f.user_id.clone(),
                            name: if disp.is_empty() { f.username.clone() } else { disp.to_string() },
                            username: f.username.clone(),
                            is_you: false,
                            shared,
                            local_only: false,
                            games: g,
                            apps: a,
                            streak: f.streak_days.unwrap_or(0).max(0),
                            state: f.effective_state.clone(),
                        });
                    }

                    let metric_val = |r: &LbRow, mode: u8| -> i64 {
                        match mode {
                            1 => r.games,
                            2 => r.apps,
                            3 => r.streak,
                            _ => r.games + r.apps,
                        }
                    };

                    rows.sort_by(|a, b| {
                        let a_vis = a.shared || sort_mode == 3 && a.streak > 0;
                        let b_vis = b.shared || sort_mode == 3 && b.streak > 0;
                        b_vis
                            .cmp(&a_vis)
                            .then_with(|| metric_val(b, sort_mode).cmp(&metric_val(a, sort_mode)))
                            .then_with(|| a.username.cmp(&b.username))
                    });

                    let max_val = rows
                        .iter()
                        .filter(|r| r.shared || (sort_mode == 3 && r.streak > 0))
                        .map(|r| metric_val(r, sort_mode))
                        .max()
                        .unwrap_or(0)
                        .max(1);

                    panel_frame(ui, bg_panel(), border_subtle(), 12.0, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("FRIENDS LEADERBOARD").size(11.5).strong().color(th.text));
                            ui.label(RichText::new("Live today & streaks").small().color(th.muted));
                            ui.add_space(6.0);
                            for (idx, lbl) in [(0u8, "Total"), (1, "Games"), (2, "Apps"), (3, "Streak")] {
                                if chip(ui, &th, lbl, sort_mode == idx) {
                                    next_sort = idx;
                                }
                            }
                            if ui.add_enabled(!dir_busy, egui::Button::new("Refresh").small()).clicked() {
                                actions.push(SocialAction::RefreshAll);
                            }
                        });
                        if next_sort != sort_mode {
                            ui.ctx().data_mut(|d| d.insert_temp(sort_id, next_sort));
                        }
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        if rows.len() <= 1 {
                            ui.label(
                                RichText::new("Add accepted friends to compare screen time and streaks.")
                                    .small()
                                    .color(th.muted),
                            );
                        }

                        let mut rank_num: usize = 0;
                        for r in &rows {
                            let has_score = r.shared || (sort_mode == 3 && r.streak > 0);
                            let rank_lbl = if has_score {
                                rank_num += 1;
                                format!("#{rank_num}")
                            } else {
                                "-".to_string()
                            };
                            let medal_col = match (has_score, rank_num) {
                                (true, 1) => Color32::from_rgb(250, 204, 21),
                                (true, 2) => Color32::from_rgb(203, 213, 225),
                                (true, 3) => Color32::from_rgb(217, 119, 6),
                                _ => th.muted,
                            };
                            let border = if r.is_you { ui_accent() } else { border_subtle() };

                            panel_frame(ui, bg_well(), border, 9.0, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        egui::vec2(32.0, 22.0),
                                        egui::Label::new(RichText::new(&rank_lbl).size(13.5).strong().color(medal_col)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(&r.name).strong().color(th.text));
                                            ui.label(RichText::new(format!("@{}", r.username)).small().color(th.muted));
                                            if r.is_you {
                                                mini_pill(ui, "YOU", crate::theme::contrast(ui_accent()), ui_accent());
                                                if r.local_only {
                                                    mini_pill(ui, "LOCAL ONLY", Color32::WHITE, Color32::from_rgb(71, 85, 105));
                                                }
                                            } else if r.state == "playing" {
                                                mini_pill(ui, "PLAYING", Color32::BLACK, GAMES_COL);
                                            } else if r.state == "using" {
                                                mini_pill(ui, "ONLINE", Color32::WHITE, APPS_COL);
                                            }
                                            if !r.shared {
                                                mini_pill(ui, "HIDDEN", Color32::from_rgb(226, 232, 240), Color32::from_rgb(51, 65, 85));
                                            }
                                        });

                                        if r.shared && sort_mode != 3 {
                                            let bar_w = (ui.available_width() - 12.0).clamp(100.0, 360.0);
                                            let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, 7.0), Sense::hover());
                                            ui.painter().rect_filled(bar_rect, Rounding::same(3.5_f32), Color32::from_rgb(30, 35, 48));
                                            let val = metric_val(r, sort_mode) as f32;
                                            let fill_w = (bar_w * (val / max_val as f32)).clamp(0.0, bar_w);
                                            if sort_mode == 0 && (r.games + r.apps) > 0 {
                                                let g_w = fill_w * (r.games as f32 / (r.games + r.apps) as f32);
                                                if g_w > 0.5 {
                                                    let gr = egui::Rect::from_min_size(bar_rect.min, egui::vec2(g_w, bar_rect.height()));
                                                    ui.painter().rect_filled(gr, Rounding::same(3.5_f32), GAMES_COL);
                                                }
                                                let a_w = fill_w - g_w;
                                                if a_w > 0.5 {
                                                    let ar = egui::Rect::from_min_size(
                                                        egui::pos2(bar_rect.left() + g_w, bar_rect.top()),
                                                        egui::vec2(a_w, bar_rect.height()),
                                                    );
                                                    ui.painter().rect_filled(ar, Rounding::same(3.5_f32), APPS_COL);
                                                }
                                            } else if fill_w > 0.5 {
                                                let col = if sort_mode == 1 { GAMES_COL } else { APPS_COL };
                                                let fr = egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                                                ui.painter().rect_filled(fr, Rounding::same(3.5_f32), col);
                                            }
                                            ui.label(
                                                RichText::new(format!(
                                                    "Games {} · Apps {} · {}d streak",
                                                    fmt_hm(r.games),
                                                    fmt_hm(r.apps),
                                                    r.streak
                                                ))
                                                .size(10.0)
                                                .color(th.muted),
                                            );
                                        } else if sort_mode == 3 && r.streak > 0 {
                                            let bar_w = (ui.available_width() - 12.0).clamp(100.0, 360.0);
                                            let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, 7.0), Sense::hover());
                                            ui.painter().rect_filled(bar_rect, Rounding::same(3.5_f32), Color32::from_rgb(30, 35, 48));
                                            let fill_w = (bar_w * (r.streak as f32 / max_val as f32)).clamp(0.0, bar_w);
                                            let fr = egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                                            ui.painter().rect_filled(fr, Rounding::same(3.5_f32), AMBER);
                                        } else {
                                            ui.label(RichText::new("Screen time sharing is turned off.").size(10.0).color(th.muted));
                                        }
                                    });

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if !r.is_you {
                                            if ui.add_enabled(!action_busy, egui::Button::new("Message").small()).clicked() {
                                                actions.push(SocialAction::MessageUser(r.user_id.clone()));
                                            }
                                        }
                                        let stat_txt = if sort_mode == 3 {
                                            format!("{}d", r.streak)
                                        } else if r.shared {
                                            fmt_hm(metric_val(r, sort_mode))
                                        } else {
                                            "--".to_string()
                                        };
                                        let stat_col = if sort_mode == 3 { AMBER } else { th.text };
                                        ui.label(RichText::new(stat_txt).size(14.0).strong().color(stat_col));
                                    });
                                });
                            });
                            ui.add_space(5.0);
                        }
                    });
                }
                SocialSubTab::Requests => {
                    panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                        section_title(ui, &th, "Add a friend");
                        ui.label(RichText::new("Enter their exact @username. Mutual requests accept automatically.").small().color(th.muted));
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut st.add_username)
                                    .hint_text("Username (e.g. galbrena108)")
                                    .char_limit(20)
                                    .desired_width(260.0),
                            );
                            if ui.add_enabled(!action_busy, egui::Button::new("Send friend request")).clicked() {
                                let uname = st.add_username.trim().trim_start_matches('@').to_lowercase();
                                actions.push(SocialAction::AddFriend(uname));
                            }
                        });
                    });
                    ui.add_space(10.0);

                    panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                        section_header(ui, &th, "Pending requests", "Incoming requests can be accepted, declined, or blocked");
                        if st.requests.is_empty() {
                            ui.label(RichText::new("No pending friend requests right now.").small().color(th.muted));
                        } else {
                            for req in &st.requests {
                                panel_frame(ui, bg_well(), border_subtle(), 10.0, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let disp = friendly_name(&req.display_name, &req.username);
                                        avatar_badge(ui, &disp, ui_accent(), AMBER, 16.0);
                                        ui.label(RichText::new(format!("{disp} (@{})", req.username)).strong().color(th.text));
                                        mini_pill(
                                            ui,
                                            if req.direction == "incoming" { "INCOMING" } else { "OUTGOING" },
                                            Color32::WHITE,
                                            if req.direction == "incoming" { GAMES_COL } else { Color32::from_rgb(107, 114, 128) },
                                        );
                                        if req.direction == "incoming" {
                                            if ui.add_enabled(!action_busy, egui::Button::new("Accept")).clicked() {
                                                actions.push(SocialAction::AcceptRequest(req.other_user_id.clone()));
                                            }
                                            if ui.add_enabled(!action_busy, egui::Button::new("Decline")).clicked() {
                                                actions.push(SocialAction::RemoveFriendship(me_uid.clone(), req.other_user_id.clone()));
                                            }
                                            if ui.add_enabled(!action_busy, egui::Button::new("Block")).clicked() {
                                                actions.push(SocialAction::BlockUser(req.other_user_id.clone()));
                                            }
                                        } else if ui.add_enabled(!action_busy, egui::Button::new("Cancel")).clicked() {
                                            actions.push(SocialAction::RemoveFriendship(me_uid.clone(), req.other_user_id.clone()));
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                            }
                        }
                    });
                }

                SocialSubTab::Privacy => {
                    let split = avail_w >= 720.0;
                    let lw = if split { (avail_w * 0.60).max(380.0) } else { avail_w };
                    let rw = if split { (avail_w - lw - 14.0).max(260.0) } else { avail_w };

                    let render_editor = |ui: &mut Ui, st: &mut SocialState, actions: &mut Vec<SocialAction>| {
                        if let Some(draft) = st.profile_draft.as_mut() {
                            panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                                section_header(ui, &th, "Profile & Privacy Studio", "Controls exactly what friends and public profiles can see");
                                ui.label(RichText::new("WHO CAN SEE YOUR PROFILE").size(10.5).strong().color(th.muted));
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    for (val, title, sub) in [
                                        ("private", "Private", "Only you"),
                                        ("friends", "Friends Only", "Accepted friends"),
                                        ("public", "Public", "Discover + friends"),
                                    ] {
                                        let sel = draft.profile_visibility == val;
                                        let resp = egui::Frame::none()
                                            .fill(if sel { vis_color(val) } else { bg_well() })
                                            .stroke(Stroke::new(1.0_f32, if sel { Color32::WHITE } else { border_subtle() }))
                                            .rounding(Rounding::same(8.0_f32))
                                            .inner_margin(Margin::symmetric(12.0_f32, 8.0_f32))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(title).strong().color(Color32::WHITE));
                                                ui.label(RichText::new(sub).size(10.5).color(Color32::from_rgba_unmultiplied(255, 255, 255, 200)));
                                            })
                                            .response;
                                        if ui.interact(resp.rect, ui.make_persistent_id(("vis_card", val)), Sense::click()).clicked() {
                                            draft.profile_visibility = val.to_string();
                                        }
                                    }
                                });

                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                                ui.label(RichText::new("DISPLAY & STATUS").size(10.5).strong().color(th.muted));
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut draft.display_name).hint_text("Display name").char_limit(40).desired_width(210.0));
                                    ui.add(egui::TextEdit::singleline(&mut draft.status_emoji).hint_text("Tag (AFK/GRIND)").char_limit(16).desired_width(120.0));
                                });
                                ui.add_space(4.0);
                                ui.add(egui::TextEdit::singleline(&mut draft.custom_status).hint_text("Custom status note (e.g. Playing ranked till midnight)").char_limit(100).desired_width(ui.available_width()));
                                ui.add_space(4.0);
                                ui.add(egui::TextEdit::multiline(&mut draft.bio).hint_text("About me / bio (max 240 chars)").desired_rows(2).char_limit(240).desired_width(ui.available_width()));
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Status expiry:").small().color(th.muted));
                                    for (code, lbl) in [(0u8, "Keep"), (1u8, "Never"), (2u8, "1h"), (3u8, "4h"), (4u8, "24h")] {
                                        if chip(ui, &th, lbl, st.status_expiry_choice == code) {
                                            st.status_expiry_choice = code;
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Banner accent:").small().color(th.muted));
                                    for hex in ACCENT_PALETTE {
                                        let c = parse_hex_color(hex);
                                        let selected = draft.accent_color.eq_ignore_ascii_case(hex);
                                        let sz = if selected { 22.0 } else { 18.0 };
                                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(sz, sz), Sense::click());
                                        ui.painter().rect_filled(rect, Rounding::same(5.0_f32), c);
                                        if selected {
                                            ui.painter().rect_stroke(rect, Rounding::same(5.0_f32), Stroke::new(2.0_f32, Color32::WHITE));
                                        }
                                        if resp.clicked() {
                                            draft.accent_color = hex.to_string();
                                        }
                                    }
                                });

                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                                ui.label(RichText::new("SHARE SWITCHES (SERVER-ENFORCED)").size(10.5).strong().color(th.muted));
                                toggle_row(ui, &th, "Invisible mode", "Appear offline everywhere while still tracking locally", &mut draft.invisible_mode);
                                toggle_row(ui, &th, "Share daily screen time & history", "Uploads daily totals and unlocks 7d / 30d history charts", &mut draft.share_totals);
                                toggle_row(ui, &th, "Share live online status", "Shows playing / active / idle while app is open", &mut draft.share_presence);
                                toggle_row(ui, &th, "Share active game / app names", "Hidden names still obey your local blocklist below", &mut draft.share_program_names);
                                toggle_row(ui, &th, "Share custom status note", "Shows your status note on your card", &mut draft.share_status_note);
                                toggle_row(ui, &th, "Share activity streak", "Shows consecutive active days", &mut draft.share_streak);
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(!action_busy, egui::Button::new(RichText::new("Save profile & privacy").strong().color(crate::theme::contrast(ui_accent()))).fill(ui_accent())).clicked() {
                                        actions.push(SocialAction::SaveProfile {
                                            draft: draft.clone(),
                                            expiry_choice: st.status_expiry_choice,
                                        });
                                    }
                                    if ui.button("Reset changes").clicked() {
                                        if let Some(cur) = st.profile.clone() {
                                            *draft = cur;
                                        }
                                    }
                                });
                            });
                        } else {
                            panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                                ui.label(RichText::new("Loading profile settings...").color(th.muted));
                            });
                        }

                        ui.add_space(10.0);
                        panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                            section_header(ui, &th, "Local app redaction blocklist", "Programs matching any line never publish their name");
                            if let Some(buf) = st.redacted_buf.as_mut() {
                                ui.add(egui::TextEdit::multiline(buf).desired_rows(4).desired_width(ui.available_width()));
                                if ui.button("Save blocklist").clicked() {
                                    actions.push(SocialAction::SaveRedacted(buf.clone()));
                                }
                            }
                        });

                        ui.add_space(10.0);
                        panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                            section_header(ui, &th, "Data & account controls", "Reset cloud data or manage password / email");
                            ui.horizontal_wrapped(|ui| {
                                if st.confirm_clear_online {
                                    if danger_button(ui, &th, "Confirm wipe online data") {
                                        actions.push(SocialAction::ClearOnlineData);
                                        st.confirm_clear_online = false;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        st.confirm_clear_online = false;
                                    }
                                } else if danger_button(ui, &th, "Clear all online data") {
                                    st.confirm_clear_online = true;
                                }
                                if ui.button("Account security (password / email)").clicked() {
                                    actions.push(SocialAction::JumpAccount);
                                }
                            });
                        });
                    };

                    let render_preview = |ui: &mut Ui, st: &SocialState| {
                        ui.label(RichText::new("LIVE PREVIEW").size(10.5).strong().color(th.muted));
                        ui.add_space(4.0);
                        if let Some(draft) = &st.profile_draft {
                            render_discord_profile_preview(ui, &th, draft, local_today, local_streak);
                        }
                    };

                    if split {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(lw);
                                ui.set_max_width(lw);
                                render_editor(ui, st, &mut actions);
                            });
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                ui.set_width(rw);
                                ui.set_max_width(rw);
                                render_preview(ui, st);
                            });
                        });
                    } else {
                        render_preview(ui, st);
                        ui.add_space(10.0);
                        render_editor(ui, st, &mut actions);
                    }
                }

                SocialSubTab::Notes => {
                    let split = avail_w >= 690.0;
                    let lw = if split { (avail_w * 0.42).clamp(250.0, 380.0) } else { avail_w };
                    let rw = if split { (avail_w - lw - 14.0).max(300.0) } else { avail_w };

                    let q = st.note_search.trim().to_lowercase();
                    let filtered_notes: Vec<UserNote> = st
                        .notes
                        .iter()
                        .filter(|n| {
                            if q.is_empty() {
                                return true;
                            }
                            n.title.to_lowercase().contains(&q)
                                || n.body.to_lowercase().contains(&q)
                                || n.day.contains(&q)
                                || n.app_name.as_deref().unwrap_or("").to_lowercase().contains(&q)
                        })
                        .cloned()
                        .collect();

                    let render_list = |ui: &mut Ui, st: &mut SocialState| {
                        panel_frame(ui, bg_panel(), border_subtle(), 12.0, |ui| {
                            ui.horizontal(|ui| {
                                section_title(ui, &th, "My Notes");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("+ New").clicked() {
                                        st.note_edit_id = None;
                                        st.note_title.clear();
                                        st.note_app.clear();
                                        st.note_body.clear();
                                        st.note_day = today_str();
                                        st.note_pinned = false;
                                    }
                                });
                            });
                            ui.add(egui::TextEdit::singleline(&mut st.note_search).hint_text("Search notes...").desired_width(ui.available_width()));
                            ui.add_space(8.0);
                            if filtered_notes.is_empty() {
                                ui.label(RichText::new("No synced notes yet. Write one on the right.").small().color(th.muted));
                            } else {
                                for n in &filtered_notes {
                                    let active = st.note_edit_id.as_deref() == Some(n.id.as_str());
                                    let resp = egui::Frame::none()
                                        .fill(if active { bg_row_sel() } else { bg_well() })
                                        .stroke(Stroke::new(1.0_f32, if active { ui_accent() } else { border_subtle() }))
                                        .rounding(Rounding::same(8.0_f32))
                                        .inner_margin(Margin::same(8.0_f32))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal_wrapped(|ui| {
                                                if n.pinned {
                                                    mini_pill(ui, "PIN", crate::theme::contrast(ui_accent()), ui_accent());
                                                }
                                                let t = if n.title.is_empty() { "(Untitled)" } else { n.title.as_str() };
                                                ui.label(RichText::new(t).strong().color(th.text));
                                            });
                                            ui.label(
                                                RichText::new(match &n.app_name {
                                                    Some(a) if !a.is_empty() => format!("{} · {}", n.day, a),
                                                    _ => n.day.clone(),
                                                })
                                                .size(10.5)
                                                .color(th.muted),
                                            );
                                        })
                                        .response;
                                    if ui.interact(resp.rect, ui.make_persistent_id(("note_item", &n.id)), Sense::click()).clicked() {
                                        st.note_edit_id = Some(n.id.clone());
                                        st.note_title = n.title.clone();
                                        st.note_day = n.day.clone();
                                        st.note_app = n.app_name.clone().unwrap_or_default();
                                        st.note_body = n.body.clone();
                                        st.note_pinned = n.pinned;
                                    }
                                    ui.add_space(4.0);
                                }
                            }
                        });
                    };

                    let render_editor = |ui: &mut Ui, st: &mut SocialState, actions: &mut Vec<SocialAction>| {
                        panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                            let h = if st.note_edit_id.is_some() { "Edit synced note" } else { "New synced note" };
                            section_header(ui, &th, h, "Private to your Gmail-linked account across devices");
                            ui.add(egui::TextEdit::singleline(&mut st.note_title).hint_text("Title").char_limit(120).desired_width(ui.available_width()));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.note_day).hint_text("YYYY-MM-DD").char_limit(10).desired_width(110.0));
                                ui.add(egui::TextEdit::singleline(&mut st.note_app).hint_text("Game / app tag (optional)").char_limit(120).desired_width(210.0));
                                ui.checkbox(&mut st.note_pinned, "Pin");
                            });
                            ui.add_space(6.0);
                            ui.add(
                                egui::TextEdit::multiline(&mut st.note_body)
                                    .hint_text("Session notes, boss builds, study logs, reminders...")
                                    .desired_rows(9)
                                    .desired_width(ui.available_width())
                                    .char_limit(4000),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add_enabled(!action_busy, egui::Button::new("Save note")).clicked() {
                                    actions.push(SocialAction::SaveNote {
                                        id: st.note_edit_id.clone(),
                                        day: st.note_day.trim().to_string(),
                                        title: st.note_title.trim().to_string(),
                                        app_name: st.note_app.trim().to_string(),
                                        body: st.note_body.trim().to_string(),
                                        pinned: st.note_pinned,
                                    });
                                }
                                if let Some(eid) = st.note_edit_id.clone() {
                                    if st.confirm_delete_note.as_deref() == Some(eid.as_str()) {
                                        if danger_button(ui, &th, "Confirm delete") {
                                            actions.push(SocialAction::DeleteNote(eid));
                                            st.confirm_delete_note = None;
                                        }
                                        if ui.small_button("Cancel").clicked() {
                                            st.confirm_delete_note = None;
                                        }
                                    } else if secondary_button(ui, &th, "Delete") {
                                        st.confirm_delete_note = Some(eid);
                                    }
                                }
                            });
                        });
                    };

                    if split {
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(lw);
                                ui.set_max_width(lw);
                                render_list(ui, st);
                            });
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                ui.set_width(rw);
                                ui.set_max_width(rw);
                                render_editor(ui, st, &mut actions);
                            });
                        });
                    } else {
                        render_list(ui, st);
                        ui.add_space(10.0);
                        render_editor(ui, st, &mut actions);
                    }
                }

                SocialSubTab::Blocked => {
                    panel_frame(ui, bg_panel(), border_subtle(), 14.0, |ui| {
                        section_header(ui, &th, "Blocked users", "Blocked users cannot see your profile, presence, or send requests");
                        if st.blocked.is_empty() {
                            ui.label(RichText::new("No blocked users.").small().color(th.muted));
                        } else {
                            for b in &st.blocked {
                                panel_frame(ui, bg_well(), border_subtle(), 8.0, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let disp = friendly_name(&b.display_name, &b.username);
                                        avatar_badge(ui, &disp, CRIMSON, CRIMSON, 15.0);
                                        ui.label(RichText::new(format!("{disp} (@{})", b.username)).color(th.text));
                                        if ui.add_enabled(!action_busy, egui::Button::new("Unblock")).clicked() {
                                            actions.push(SocialAction::UnblockUser(b.user_id.clone()));
                                        }
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        }
                    });
                }
            }
        }

        // Execute deferred actions with zero locks held
        for act in actions {
            match act {
                SocialAction::CopyText(val, toast) => {
                    ui.output_mut(|o| o.copied_text = val);
                    self.toast(toast);
                }
                SocialAction::MessageUser(uid) => {
                    crate::chat::open_dm_with(&chat_ctx, &uid);
                    OPEN_CHAT_REQ.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                SocialAction::RefreshAll => {
                    let st = social_slot();
                    let pub_v = st.subtab == SocialSubTab::Discover;
                    let notes_v = st.subtab == SocialSubTab::Notes;
                    drop(st);
                    let rows = read_local_30d(&self.db);
                    social_slot().local_history = rows;
                    spawn_refresh_all(&ctx, pub_v, notes_v, false);
                }
                SocialAction::SyncNow => {
                    let local_rows = read_local_30d(&self.db);
                    let can_totals = {
                        let mut st = social_slot();
                        st.local_history = local_rows.clone();
                        st.last_presence_at = None;
                        st.last_totals_at = None;
                        st.profile.as_ref().map(|p| p.share_totals).unwrap_or(false) && !st.pause_sharing
                    };
                    if can_totals {
                        let entries: Vec<(String, i64, i64)> = local_rows
                            .into_iter()
                            .map(|r| (r.day, r.games_seconds, r.apps_seconds))
                            .collect();
                        spawn_totals_push(&ctx, online::device_id(&self.db), online::device_name(&self.db), entries, true);
                    } else {
                        online::notify("Turn on \"Share daily screen time\" (or click Share with Friends) to upload your history.");
                    }
                    spawn_refresh_all(&ctx, true, true, true);
                }
                SocialAction::SetVisibility(vis) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_patch(&format!("/rest/v1/profiles?id=eq.{uid}"), json!({ "profile_visibility": vis }))?;
                        {
                            let mut st = social_slot();
                            if let Some(p) = st.profile.as_mut() {
                                p.profile_visibility = vis.clone();
                            }
                            if let Some(p) = st.profile_draft.as_mut() {
                                p.profile_visibility = vis.clone();
                            }
                            st.last_presence_at = None;
                        }
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok(format!("Profile visibility set to {}.", vis_label(&vis)))
                    });
                }
                SocialAction::QuickEnableSharing(vis) => {
                    let _ = self.db.set_setting("social_pause_sharing", "0");
                    let local_rows = read_local_30d(&self.db);
                    let dev_key = online::device_id(&self.db);
                    let dev_name = online::device_name(&self.db);
                    let ctx2 = ctx.clone();
                    social_slot().pause_sharing = false;
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_patch(
                            &format!("/rest/v1/profiles?id=eq.{uid}"),
                            json!({
                                "profile_visibility": vis,
                                "share_totals": true,
                                "share_presence": true,
                                "share_program_names": true,
                                "share_status_note": true,
                                "share_streak": true,
                                "invisible_mode": false,
                            }),
                        )?;
                        {
                            let mut st = social_slot();
                            if let Some(p) = st.profile.as_mut() {
                                p.profile_visibility = vis.clone();
                                p.share_totals = true;
                                p.share_presence = true;
                                p.share_program_names = true;
                                p.share_status_note = true;
                                p.share_streak = true;
                                p.invisible_mode = false;
                            }
                            if let Some(p) = st.profile_draft.as_mut() {
                                p.profile_visibility = vis.clone();
                                p.share_totals = true;
                                p.share_presence = true;
                                p.share_program_names = true;
                                p.share_status_note = true;
                                p.share_streak = true;
                                p.invisible_mode = false;
                            }
                            st.last_presence_at = None;
                            st.last_totals_at = None;
                        }
                        let entries: Vec<(String, i64, i64)> = local_rows
                            .into_iter()
                            .map(|r| (r.day, r.games_seconds, r.apps_seconds))
                            .collect();
                        if !entries.is_empty() {
                            spawn_totals_push(&ctx2, dev_key, dev_name, entries, false);
                        }
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok(format!("Sharing enabled ({}) & syncing 30-day history!", vis_label(&vis)))
                    });
                }
                SocialAction::QuickToggleField { field, value } => {
                    let dev_key = online::device_id(&self.db);
                    let dev_name = online::device_name(&self.db);
                    let local_rows = if field == "share_totals" && value {
                        Some(read_local_30d(&self.db))
                    } else {
                        None
                    };
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        let mut body = serde_json::Map::new();
                        body.insert(field.to_string(), json!(value));
                        online::rest_patch(&format!("/rest/v1/profiles?id=eq.{uid}"), Value::Object(body))?;
                        {
                            let mut st = social_slot();
                            let st = &mut *st; for p in [st.profile.as_mut(), st.profile_draft.as_mut()].into_iter().flatten() {
                                match field {
                                    "invisible_mode" => p.invisible_mode = value,
                                    "share_presence" => p.share_presence = value,
                                    "share_program_names" => p.share_program_names = value,
                                    "share_totals" => p.share_totals = value,
                                    "share_status_note" => p.share_status_note = value,
                                    "share_streak" => p.share_streak = value,
                                    _ => {}
                                }
                            }
                            st.last_presence_at = None;
                        }
                        if let Some(rows) = local_rows {
                            let entries: Vec<(String, i64, i64)> = rows
                                .into_iter()
                                .map(|r| (r.day, r.games_seconds, r.apps_seconds))
                                .collect();
                            if !entries.is_empty() {
                                spawn_totals_push(&ctx2, dev_key, dev_name, entries, false);
                            }
                        }
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok("Privacy setting updated.".to_string())
                    });
                }
                SocialAction::TogglePause(val) => {
                    let _ = self.db.set_setting("social_pause_sharing", if val { "1" } else { "0" });
                    let mut st = social_slot();
                    st.pause_sharing = val;
                    st.last_presence_at = None;
                    drop(st);
                    self.toast(if val { "Online sharing paused on this PC." } else { "Online sharing resumed." });
                }
                SocialAction::SaveQuickStatus { emoji, text, expiry_choice } => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        let exp: Value = match expiry_choice {
                            2 => json!((Utc::now() + CDur::hours(1)).to_rfc3339()),
                            3 => json!((Utc::now() + CDur::hours(4)).to_rfc3339()),
                            4 => json!((Utc::now() + CDur::hours(24)).to_rfc3339()),
                            _ => Value::Null,
                        };
                        online::rest_patch(
                            &format!("/rest/v1/profiles?id=eq.{uid}"),
                            json!({
                                "status_emoji": emoji,
                                "custom_status": text,
                                "status_expires_at": exp,
                                "share_status_note": true,
                            }),
                        )?;
                        {
                            let mut st = social_slot();
                            let st = &mut *st; for p in [st.profile.as_mut(), st.profile_draft.as_mut()].into_iter().flatten() {
                                p.status_emoji = emoji.clone();
                                p.custom_status = text.clone();
                                p.status_expires_at = exp.as_str().map(|s| s.to_string());
                                p.share_status_note = true;
                            }
                        }
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok(if text.is_empty() { "Custom status cleared.".to_string() } else { "Custom status updated.".to_string() })
                    });
                }
                SocialAction::AddFriend(uname) => {
                    if !online::valid_username(&uname) {
                        self.toast("Enter a valid username (3-20 lowercase letters, numbers, or _).");
                        continue;
                    }
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let res = online::rpc("send_friend_request", json!({ "p_username": uname }))?;
                        let code = res.as_str().unwrap_or("");
                        if matches!(code, "sent" | "accepted") {
                            social_slot().add_username.clear();
                            spawn_refresh_all(&ctx2, false, false, true);
                        }
                        Ok(match code {
                            "sent" => format!("Friend request sent to @{uname}."),
                            "accepted" => format!("Mutual request accepted — you're now friends with @{uname}!"),
                            "already_friends" => format!("You are already friends with @{uname}."),
                            "already_pending" => format!("A request with @{uname} is already pending."),
                            "self" => "You cannot add yourself.".to_string(),
                            _ => format!("No available user found for @{uname}."),
                        })
                    });
                }
                SocialAction::AcceptRequest(other_id) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let me = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_patch(
                            &format!("/rest/v1/friendships?requester_id=eq.{other_id}&addressee_id=eq.{me}&status=eq.pending"),
                            json!({ "status": "accepted" }),
                        )?;
                        spawn_refresh_all(&ctx2, false, false, true);
                        Ok("Friend request accepted.".to_string())
                    });
                }
                SocialAction::RemoveFriendship(me_id, other_id) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        online::rest_delete(&format!(
                            "/rest/v1/friendships?or=(and(requester_id.eq.{me_id},addressee_id.eq.{other_id}),and(requester_id.eq.{other_id},addressee_id.eq.{me_id}))"
                        ))?;
                        let mut st = social_slot();
                        if st.selected_uid.as_deref() == Some(other_id.as_str()) {
                            st.selected_uid = Some(me_id.clone());
                        }
                        drop(st);
                        spawn_refresh_all(&ctx2, false, false, true);
                        Ok("Updated friend connection.".to_string())
                    });
                }
                SocialAction::BlockUser(target_id) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        online::rpc("block_user", json!({ "p_target": target_id }))?;
                        let mut st = social_slot();
                        if st.selected_uid.as_deref() == Some(target_id.as_str()) {
                            st.selected_uid = st.bound_uid.clone();
                        }
                        drop(st);
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok("User blocked.".to_string())
                    });
                }
                SocialAction::UnblockUser(target_id) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        online::rpc("unblock_user", json!({ "p_target": target_id }))?;
                        spawn_refresh_all(&ctx2, false, false, true);
                        Ok("User unblocked.".to_string())
                    });
                }
                SocialAction::SelectEntry(entry) => {
                    let uid = entry.user_id.clone();
                    let is_self = online::signed_in_user_id().as_deref() == Some(uid.as_str());
                    let days = {
                        let mut st = social_slot();
                        st.selected_uid = Some(uid.clone());
                        st.detail_note_buf = entry.my_note.clone();
                        st.detail_note_pinned = entry.is_pinned;
                        st.confirm_block_uid = None;
                        st.confirm_remove_uid = None;
                        st.detail_days
                    };
                    if !is_self {
                        spawn_load_history(&ctx, uid, days);
                    }
                }
                SocialAction::LoadHistory(uid, days) => {
                    spawn_load_history(&ctx, uid, days);
                }
                SocialAction::SaveFriendNote { target_id, note, pinned } => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let me = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_post(
                            "/rest/v1/friend_notes?on_conflict=owner_id,target_id",
                            json!({ "owner_id": me, "target_id": target_id, "note": note, "pinned": pinned }),
                            Some("resolution=merge-duplicates,return=minimal"),
                        )?;
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok("Friend note saved.".to_string())
                    });
                }
                SocialAction::TogglePin { target_id, note, pinned } => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let me = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_post(
                            "/rest/v1/friend_notes?on_conflict=owner_id,target_id",
                            json!({ "owner_id": me, "target_id": target_id, "note": note, "pinned": pinned }),
                            Some("resolution=merge-duplicates,return=minimal"),
                        )?;
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok(if pinned { "Pinned friend.".to_string() } else { "Unpinned friend.".to_string() })
                    });
                }
                SocialAction::SaveProfile { draft, expiry_choice } => {
                    let dev_key = online::device_id(&self.db);
                    let dev_name = online::device_name(&self.db);
                    let local_rows = if draft.share_totals {
                        Some(read_local_30d(&self.db))
                    } else {
                        None
                    };
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        let exp: Value = match expiry_choice {
                            1 => Value::Null,
                            2 => json!((Utc::now() + CDur::hours(1)).to_rfc3339()),
                            3 => json!((Utc::now() + CDur::hours(4)).to_rfc3339()),
                            4 => json!((Utc::now() + CDur::hours(24)).to_rfc3339()),
                            _ => match draft.status_expires_at.clone() {
                                Some(s) => json!(s),
                                None => Value::Null,
                            },
                        };
                        online::rest_patch(
                            &format!("/rest/v1/profiles?id=eq.{uid}"),
                            json!({
                                "display_name": draft.display_name.trim(),
                                "bio": draft.bio.trim(),
                                "custom_status": draft.custom_status.trim(),
                                "status_emoji": draft.status_emoji.trim(),
                                "status_expires_at": exp,
                                "accent_color": draft.accent_color,
                                "profile_visibility": draft.profile_visibility,
                                "share_totals": draft.share_totals,
                                "share_presence": draft.share_presence,
                                "share_program_names": draft.share_program_names,
                                "share_status_note": draft.share_status_note,
                                "share_streak": draft.share_streak,
                                "invisible_mode": draft.invisible_mode,
                            }),
                        )?;
                        {
                            let mut st = social_slot();
                            let mut saved = draft;
                            saved.status_expires_at = exp.as_str().map(|s| s.to_string());
                            st.quick_status_buf = saved.custom_status.clone();
                            st.quick_emoji_buf = saved.status_emoji.clone();
                            st.profile = Some(saved.clone());
                            st.profile_draft = Some(saved);
                            st.status_expiry_choice = 0;
                            st.last_presence_at = None;
                            st.last_totals_at = None;
                        }
                        if let Some(rows) = local_rows {
                            let entries: Vec<(String, i64, i64)> = rows
                                .into_iter()
                                .map(|r| (r.day, r.games_seconds, r.apps_seconds))
                                .collect();
                            if !entries.is_empty() {
                                spawn_totals_push(&ctx2, dev_key, dev_name, entries, false);
                            }
                        }
                        spawn_refresh_all(&ctx2, true, false, true);
                        Ok("Profile & privacy settings saved.".to_string())
                    });
                }
                SocialAction::SaveRedacted(raw) => {
                    let _ = self.db.set_setting("social_redacted_apps", &raw);
                    let mut st = social_slot();
                    st.redacted_buf = Some(raw);
                    st.last_presence_at = None;
                    drop(st);
                    self.toast("Local redaction blocklist saved.");
                }
                SocialAction::ClearOnlineData => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        online::rpc("clear_my_online_data", json!({}))?;
                        {
                            let mut st = social_slot();
                            st.profile_draft = None;
                            st.friends.clear();
                            st.public_dir.clear();
                            st.requests.clear();
                            st.notes.clear();
                            st.last_presence_at = None;
                            st.last_totals_at = None;
                            st.did_initial_totals_backfill = false;
                        }
                        spawn_refresh_all(&ctx2, true, true, true);
                        Ok("Online data cleared and profile reset to private.".to_string())
                    });
                }
                SocialAction::SaveNote { id, day, title, app_name, body, pinned } => {
                    if title.is_empty() && body.is_empty() {
                        self.toast("Write a title or note body first.");
                        continue;
                    }
                    if NaiveDate::parse_from_str(&day, "%Y-%m-%d").is_err() {
                        self.toast("Use YYYY-MM-DD format for the note date.");
                        continue;
                    }
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        let app_val = if app_name.is_empty() { Value::Null } else { json!(app_name) };
                        match id {
                            Some(note_id) => {
                                online::rest_patch(
                                    &format!("/rest/v1/user_notes?id=eq.{note_id}&user_id=eq.{uid}"),
                                    json!({ "day": day, "title": title, "body": body, "app_name": app_val, "pinned": pinned }),
                                )?;
                            }
                            None => {
                                online::rest_post(
                                    "/rest/v1/user_notes",
                                    json!({ "user_id": uid, "day": day, "title": title, "body": body, "app_name": app_val, "pinned": pinned }),
                                    Some("return=minimal"),
                                )?;
                            }
                        }
                        spawn_refresh_all(&ctx2, false, true, true);
                        Ok("Note saved & synced.".to_string())
                    });
                }
                SocialAction::DeleteNote(note_id) => {
                    let ctx2 = ctx.clone();
                    spawn_social_action(&ctx, move || {
                        let uid = online::signed_in_user_id().ok_or("Not signed in.")?;
                        online::rest_delete(&format!("/rest/v1/user_notes?id=eq.{note_id}&user_id=eq.{uid}"))?;
                        {
                            let mut st = social_slot();
                            if st.note_edit_id.as_deref() == Some(note_id.as_str()) {
                                st.note_edit_id = None;
                                st.note_title.clear();
                                st.note_app.clear();
                                st.note_body.clear();
                                st.note_day = today_str();
                                st.note_pinned = false;
                            }
                        }
                        spawn_refresh_all(&ctx2, false, true, true);
                        Ok("Note deleted.".to_string())
                    });
                }
                SocialAction::JumpAccount => {
                    self.tab = Tab::Settings;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_parses_and_falls_back() {
        assert_eq!(parse_hex_color("#22c55e"), Color32::from_rgb(34, 197, 94));
        assert_eq!(parse_hex_color("bad"), BLURPLE);
    }

    #[test]
    fn redaction_matches_case_insensitively() {
        let list = "Bitwarden\n  bank  \n\nincognito";
        assert!(is_redacted_text(list, "My Bank App"));
        assert!(is_redacted_text(list, "bitwarden.exe"));
        assert!(!is_redacted_text(list, "Phantom Blade Zero"));
    }

    #[test]
    fn friendly_name_avoids_duplicate_username() {
        assert_eq!(friendly_name("galbrena108", "galbrena108"), "galbrena108");
        assert_eq!(friendly_name("", "galb"), "galb");
        assert_eq!(friendly_name("Guru", "galbrena108"), "Guru");
    }
}

// ------------------------------------------------------------ v2.0.0 Sharing Status Helpers
static OPEN_CHAT_REQ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn take_open_chat() -> bool {
    OPEN_CHAT_REQ.swap(false, std::sync::atomic::Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn request_open_chat() {
    OPEN_CHAT_REQ.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn compute_sharing_status(p: &MyProfile, paused: bool) -> (bool, &'static str, &'static str, Color32) {
    let slate = Color32::from_rgb(148, 163, 184);
    let crimson = Color32::from_rgb(239, 68, 68);
    let blue = Color32::from_rgb(59, 130, 246);
    if paused {
        (false, "OFF · PAUSED", "Sharing is paused on this PC — friends see you offline & locked.", AMBER)
    } else if p.profile_visibility == "private" {
        (false, "OFF · PRIVATE", "Your profile is PRIVATE — friends see you offline & locked.", crimson)
    } else if p.invisible_mode {
        (false, "OFF · INVISIBLE", "Invisible mode is ON — you appear offline everywhere while tracking locally.", slate)
    } else if !p.share_presence && !p.share_totals {
        (false, "OFF · ALL HIDDEN", "Profile is visible, but presence & screen time switches are OFF.", AMBER)
    } else if p.profile_visibility == "public" {
        (true, "ON · PUBLIC", "Sharing live status with Friends & Discover.", GAMES_COL)
    } else {
        (true, "ON · FRIENDS", "Sharing live status with accepted Friends only.", blue)
    }
}

pub(crate) fn sidebar_sharing_status() -> Option<(bool, &'static str, Color32)> {
    let st = social_slot();
    let p = st.profile.as_ref()?;
    let (on, label, _, col) = compute_sharing_status(p, st.pause_sharing);
    Some((on, label, col))
}

pub(crate) fn sidebar_identity() -> Option<(String, String, Color32)> {
    let st = social_slot();
    let p = st.profile.as_ref()?;
    let disp = p.display_name.trim();
    let name = if disp.is_empty() { p.username.clone() } else { disp.to_string() };
    let hex = p.accent_color.trim().trim_start_matches('#');
    let col = if hex.len() == 6 {
        match (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            (Ok(r), Ok(g), Ok(b)) => Color32::from_rgb(r, g, b),
            _ => BLURPLE,
        }
    } else {
        BLURPLE
    };
    Some((name, format!("@{}", p.username), col))
}