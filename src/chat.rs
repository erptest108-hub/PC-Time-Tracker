//! Production Direct Messages & Group Chats (v2 — Schema v3).
//! Features: instant memory+disk cache, parallel RPCs with generation counters (never drops clicks),
//! optimistic send/edit/delete/react with Retry, shimmer skeletons, pre-paint hover bars,
//! inline markdown, slash commands (/stats, /playing, /gg, /shrug), Ctrl+F search,
//! NEW MESSAGES divider, local pin/mute, load-older pagination, and Members + Stats Feed rail.

use chrono::{DateTime, Local};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Key, Layout, Margin, Modifiers, Pos2, Rect,
    RichText, Rounding, Sense, Shape, Stroke, Ui,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::app::{App, Tab};
use crate::online;
use crate::theme::{mix, with_alpha, Theme};
use crate::ui_kit::{self, UiIcon};
use crate::widgets::{badge_pill, danger_button, empty_state, has_backdrop_flag, primary_button, Icon};

const CONV_POLL_OPEN_SECS: u64 = 7;
const CONV_POLL_BG_SECS: u64 = 18;
const MSG_POLL_OPEN_SECS: u64 = 3;
const CACHE_MAX_CONVS: usize = 30;
const CACHE_MAX_MSGS_PER_CONV: usize = 50;

const ACCENT_PALETTE: [&str; 8] = [
    "#7c5cff", "#22c55e", "#3b82f6", "#f59e0b",
    "#ec4899", "#14b8a6", "#ef4444", "#a855f7",
];

// Clean crisp reaction tokens under egui default_fonts
const QUICK_REACTIONS: [&str; 5] = ["GG", "W", "+1", "\u{2665}", "\u{2605}"];

const SLASH_COMMANDS: [(&str, &str); 4] = [
    ("/stats", "Post today's screen-time card (optional caption)"),
    ("/playing", "Share what game or app you're active on right now"),
    ("/gg", "Drop a quick bold GG!"),
    ("/shrug", "Send a classic shrug with an optional note"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum LocalMsgState {
    #[default]
    Synced,
    Sending,
    Failed(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Conversation {
    conversation_id: String,
    kind: String, // "dm" | "group"
    title: String,
    accent_color: String,
    other_user_id: Option<String>,
    other_username: Option<String>,
    other_display_name: Option<String>,
    my_role: String,
    member_count: i64,
    last_message_at: Option<String>,
    last_message_preview: String,
    unread_count: i64,
    is_blocked_dm: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ChatMember {
    user_id: String,
    username: String,
    display_name: String,
    accent_color: String,
    role: String,
    joined_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Reaction {
    emoji: String,
    count: i64,
    mine: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ChatMessage {
    id: String,
    sender_id: Option<String>,
    sender_username: String,
    sender_display_name: String,
    sender_accent: String,
    msg_type: String, // "text" | "stats" | "system"
    body: String,
    meta: Value,
    reply_to_id: Option<String>,
    reply_preview: String,
    created_at: String,
    edited_at: Option<String>,
    deleted_at: Option<String>,
    reactions: Vec<Reaction>,
    #[serde(skip)]
    local_state: LocalMsgState,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct FriendOption {
    user_id: String,
    username: String,
    display_name: String,
    accent_color: String,
    relation: String,
    effective_state: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ChatDiskCache {
    conversations: Vec<Conversation>,
    messages: BTreeMap<String, Vec<ChatMessage>>,
    pinned_convs: BTreeSet<String>,
    muted_convs: BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvFilter {
    All,
    Dms,
    Groups,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Members,
    StatsFeed,
}

struct ChatState {
    bound_uid: Option<String>,
    cache_loaded_for: Option<String>,
    conversations: Vec<Conversation>,
    friends: Vec<FriendOption>,
    selected_conv_id: Option<String>,
    messages: Vec<ChatMessage>,
    members: Vec<ChatMember>,
    // Instant caches (0ms switch, zero "No messages yet" flash)
    msg_cache: BTreeMap<String, Vec<ChatMessage>>,
    member_cache: BTreeMap<String, Vec<ChatMember>>,
    loaded_convs: BTreeSet<String>,
    has_more_older: BTreeMap<String, bool>,
    loading_older: bool,
    pinned_convs: BTreeSet<String>,
    muted_convs: BTreeSet<String>,
    total_unread: i64,
    unread_snapshot: Option<(String, i64)>,
    // Left rail
    conv_filter: ConvFilter,
    conv_search: String,
    // In-chat search (Ctrl+F)
    show_chat_search: bool,
    chat_search: String,
    focus_chat_search: bool,
    // Composer / editing
    draft: String,
    focus_composer: bool,
    composer_focused: bool,
    reply_to: Option<(String, String)>,
    editing_msg_id: Option<String>,
    editing_buf: String,
    confirm_delete_msg: Option<String>,
    react_picker_for: Option<String>,
    hover_bar_lock: Option<(String, Rect)>,
    want_scroll_bottom: bool,
    // Stats share strip
    show_stats_prompt: bool,
    stats_caption: String,
    // Modals
    show_new_dm: bool,
    show_create_group: bool,
    group_title_buf: String,
    group_accent: String,
    group_selected_members: BTreeSet<String>,
    // Slide-out right inspector rail
    show_inspector: bool,
    inspector_tab: InspectorTab,
    rename_buf: String,
    rename_accent: String,
    rename_init_for: Option<String>,
    confirm_leave_conv: Option<String>,
    // Polling & requests
    last_conv_poll: Option<Instant>,
    last_msg_poll: Option<Instant>,
    last_error: Option<String>,
    ui_open_at: Option<Instant>,
}

static CHAT: Mutex<ChatState> = Mutex::new(ChatState {
    bound_uid: None,
    cache_loaded_for: None,
    conversations: Vec::new(),
    friends: Vec::new(),
    selected_conv_id: None,
    messages: Vec::new(),
    members: Vec::new(),
    msg_cache: BTreeMap::new(),
    member_cache: BTreeMap::new(),
    loaded_convs: BTreeSet::new(),
    has_more_older: BTreeMap::new(),
    loading_older: false,
    pinned_convs: BTreeSet::new(),
    muted_convs: BTreeSet::new(),
    total_unread: 0,
    unread_snapshot: None,
    conv_filter: ConvFilter::All,
    conv_search: String::new(),
    show_chat_search: false,
    chat_search: String::new(),
    focus_chat_search: false,
    draft: String::new(),
    focus_composer: false,
    composer_focused: false,
    reply_to: None,
    editing_msg_id: None,
    editing_buf: String::new(),
    confirm_delete_msg: None,
    react_picker_for: None,
    hover_bar_lock: None,
    want_scroll_bottom: false,
    show_stats_prompt: false,
    stats_caption: String::new(),
    show_new_dm: false,
    show_create_group: false,
    group_title_buf: String::new(),
    group_accent: String::new(),
    group_selected_members: BTreeSet::new(),
    show_inspector: false,
    inspector_tab: InspectorTab::Members,
    rename_buf: String::new(),
    rename_accent: String::new(),
    rename_init_for: None,
    confirm_leave_conv: None,
    last_conv_poll: None,
    last_msg_poll: None,
    last_error: None,
    ui_open_at: None,
});

static CONV_BUSY: AtomicBool = AtomicBool::new(false);
static ACTIVE_FETCH_GEN: AtomicU64 = AtomicU64::new(0);
static LOCAL_MSG_SEQ: AtomicU64 = AtomicU64::new(1);

fn chat_slot() -> MutexGuard<'static, ChatState> {
    CHAT.lock().unwrap_or_else(|e| e.into_inner())
}

fn today_str() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

fn parse_hex_color(hex: &str, fallback: Color32) -> Color32 {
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
    fallback
}

fn friendly_label(display_name: &str, username: &str) -> String {
    let d = display_name.trim();
    if d.is_empty() || d.eq_ignore_ascii_case(username) {
        username.to_string()
    } else {
        d.to_string()
    }
}

fn conv_display_name(c: &Conversation) -> String {
    if c.kind == "dm" {
        friendly_label(
            c.other_display_name.as_deref().unwrap_or(""),
            c.other_username.as_deref().unwrap_or("friend"),
        )
    } else if c.title.trim().is_empty() {
        "Group Chat".to_string()
    } else {
        c.title.clone()
    }
}

fn nice_preview(preview: &str) -> String {
    let p = preview.trim();
    if p.is_empty() {
        "No messages yet".to_string()
    } else if p.eq_ignore_ascii_case("[Shared daily screen time]") {
        "Daily screen-time card".to_string()
    } else {
        p.to_string()
    }
}

fn time_short(rfc3339: &str) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(rfc3339) else { return String::new() };
    dt.with_timezone(&Local).format("%H:%M").to_string()
}

fn day_bucket_label(rfc3339: &str) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(rfc3339) else { return String::new() };
    let d = dt.with_timezone(&Local).date_naive();
    let today = Local::now().date_naive();
    if d == today {
        "Today".to_string()
    } else if d == today.pred_opt().unwrap_or(today) {
        "Yesterday".to_string()
    } else {
        d.format("%b %d, %Y").to_string()
    }
}

fn rel_time_label(rfc3339: Option<&str>) -> String {
    let Some(s) = rfc3339 else { return String::new() };
    let Ok(dt) = DateTime::parse_from_rfc3339(s) else { return String::new() };
    let local = dt.with_timezone(&Local);
    let today = Local::now().date_naive();
    if local.date_naive() == today {
        local.format("%H:%M").to_string()
    } else if local.date_naive() == today.pred_opt().unwrap_or(today) {
        "Yest".to_string()
    } else {
        local.format("%b %d").to_string()
    }
}

fn sum_unread(convs: &[Conversation], muted: &BTreeSet<String>) -> i64 {
    convs
        .iter()
        .filter(|c| !muted.contains(&c.conversation_id))
        .map(|c| c.unread_count.max(0))
        .sum()
}

fn extract_stats_totals(meta: &Value) -> (i64, i64, i64) {
    let g = meta.get("games_seconds").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
    let a = meta.get("apps_seconds").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
    let t = meta.get("total_seconds").and_then(|v| v.as_i64()).unwrap_or(g + a).max(0);
    (t, g, a)
}

fn cache_path_for(uid: &str) -> Option<PathBuf> {
    let safe: String = uid.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    if safe.is_empty() {
        return None;
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    Some(base.join("PCTimeTracker").join(format!("chat_cache_{safe}.json")))
}

fn load_disk_cache(uid: &str) -> Option<ChatDiskCache> {
    let path = cache_path_for(uid)?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<ChatDiskCache>(&raw).ok()
}

fn save_disk_cache_bg(uid: String, cache: ChatDiskCache) {
    std::thread::spawn(move || {
        let Some(path) = cache_path_for(&uid) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(json_str) = serde_json::to_string(&cache) else { return };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json_str).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
}

fn snapshot_disk_cache(st: &ChatState) -> ChatDiskCache {
    let mut convs = st.conversations.clone();
    if convs.len() > CACHE_MAX_CONVS {
        convs.truncate(CACHE_MAX_CONVS);
    }
    let mut msgs = BTreeMap::new();
    for c in &convs {
        if let Some(list) = st.msg_cache.get(&c.conversation_id) {
            let synced: Vec<ChatMessage> = list
                .iter()
                .filter(|m| m.local_state == LocalMsgState::Synced)
                .cloned()
                .collect();
            let start = synced.len().saturating_sub(CACHE_MAX_MSGS_PER_CONV);
            msgs.insert(c.conversation_id.clone(), synced[start..].to_vec());
        }
    }
    ChatDiskCache {
        conversations: convs,
        messages: msgs,
        pinned_convs: st.pinned_convs.clone(),
        muted_convs: st.muted_convs.clone(),
    }
}

fn persist_cache_now(st: &ChatState) {
    if let Some(uid) = st.bound_uid.clone() {
        save_disk_cache_bg(uid, snapshot_disk_cache(st));
    }
}

fn merge_server_messages(existing: &[ChatMessage], server: Vec<ChatMessage>) -> Vec<ChatMessage> {
    let mut out = server;
    // Keep any in-flight optimistic or failed local sends so background polls never wipe them
    for m in existing {
        if matches!(m.local_state, LocalMsgState::Sending | LocalMsgState::Failed(_)) {
            out.push(m.clone());
        }
    }
    out
}

fn apply_optimistic_reaction(msgs: &mut [ChatMessage], msg_id: &str, emoji: &str) {
    let Some(msg) = msgs.iter_mut().find(|m| m.id == msg_id) else { return };
    if let Some(pos) = msg.reactions.iter().position(|r| r.emoji == emoji) {
        if msg.reactions[pos].mine {
            msg.reactions[pos].mine = false;
            msg.reactions[pos].count = (msg.reactions[pos].count - 1).max(0);
            if msg.reactions[pos].count == 0 {
                msg.reactions.remove(pos);
            }
        } else {
            msg.reactions[pos].mine = true;
            msg.reactions[pos].count += 1;
        }
    } else {
        msg.reactions.push(Reaction { emoji: emoji.to_string(), count: 1, mine: true });
    }
}

fn switch_to_conversation_locked(st: &mut ChatState, cid: String) {
    let unread = st
        .conversations
        .iter()
        .find(|c| c.conversation_id == cid)
        .map(|c| c.unread_count)
        .unwrap_or(0);
    st.unread_snapshot = if unread > 0 { Some((cid.clone(), unread)) } else { None };
    st.selected_conv_id = Some(cid.clone());
    // Instant hydration from memory cache (0ms swap, zero blank flash)
    st.messages = st.msg_cache.get(&cid).cloned().unwrap_or_default();
    st.members = st.member_cache.get(&cid).cloned().unwrap_or_default();
    st.reply_to = None;
    st.editing_msg_id = None;
    st.confirm_delete_msg = None;
    st.react_picker_for = None;
    st.hover_bar_lock = None;
    st.confirm_leave_conv = None;
    st.rename_init_for = None;
    st.focus_composer = true;
    st.want_scroll_bottom = true;
}

fn reset_for_signout(st: &mut ChatState) {
    ACTIVE_FETCH_GEN.fetch_add(1, Relaxed);
    st.bound_uid = None;
    st.cache_loaded_for = None;
    st.conversations.clear();
    st.friends.clear();
    st.selected_conv_id = None;
    st.messages.clear();
    st.members.clear();
    st.msg_cache.clear();
    st.member_cache.clear();
    st.loaded_convs.clear();
    st.has_more_older.clear();
    st.loading_older = false;
    st.pinned_convs.clear();
    st.muted_convs.clear();
    st.total_unread = 0;
    st.unread_snapshot = None;
    st.draft.clear();
    st.chat_search.clear();
    st.show_chat_search = false;
    st.reply_to = None;
    st.editing_msg_id = None;
    st.editing_buf.clear();
    st.confirm_delete_msg = None;
    st.react_picker_for = None;
    st.hover_bar_lock = None;
    st.show_stats_prompt = false;
    st.stats_caption.clear();
    st.show_new_dm = false;
    st.show_create_group = false;
    st.group_title_buf.clear();
    st.group_selected_members.clear();
    st.show_inspector = false;
    st.rename_init_for = None;
    st.confirm_leave_conv = None;
    st.last_conv_poll = None;
    st.last_msg_poll = None;
    st.last_error = None;
}

fn parse_slash_command(input: &str) -> Option<SlashCmd> {
    let s = input.trim();
    if !s.starts_with('/') {
        return None;
    }
    let mut parts = s.splitn(2, ' ');
    let cmd = parts.next()?.to_lowercase();
    let arg = parts.next().unwrap_or("").trim().to_string();
    match cmd.as_str() {
        "/stats" => Some(SlashCmd::Stats(arg)),
        "/playing" => Some(SlashCmd::Playing),
        "/gg" => Some(SlashCmd::SendText("**GG!**".to_string())),
        "/shrug" => Some(SlashCmd::SendText(if arg.is_empty() {
            "¯\\_(ツ)_/¯".to_string()
        } else {
            format!("{arg} ¯\\_(ツ)_/¯")
        })),
        _ => None,
    }
}

enum SlashCmd {
    Stats(String),
    Playing,
    SendText(String),
}

// ------------------------------------------------------------ Public hooks

pub(crate) fn unread_total() -> i64 {
    CHAT.try_lock().map(|s| s.total_unread).unwrap_or(0)
}

#[allow(dead_code)]
pub(crate) fn quick_jump_items() -> Vec<(String, String, String)> {
    let Ok(st) = CHAT.try_lock() else { return Vec::new() };
    st.conversations
        .iter()
        .map(|c| (c.conversation_id.clone(), conv_display_name(c), c.kind.clone()))
        .collect()
}

#[allow(dead_code)]
pub(crate) fn select_conversation(ctx: &egui::Context, conv_id: &str) {
    let cid = conv_id.to_string();
    {
        let mut st = chat_slot();
        switch_to_conversation_locked(&mut st, cid.clone());
    }
    spawn_refresh_messages(ctx, cid, true);
}

pub(crate) fn open_dm_with(ctx: &egui::Context, target_uid: &str) {
    let target = target_uid.to_string();
    let ctx_bg = ctx.clone();
    std::thread::spawn(move || {
        match online::rpc("get_or_create_dm", json!({ "p_target": target })) {
            Ok(v) => {
                if let Some(conv_id) = v.as_str().map(|s| s.to_string()) {
                    {
                        let mut st = chat_slot();
                        switch_to_conversation_locked(&mut st, conv_id.clone());
                        st.show_new_dm = false;
                        st.show_create_group = false;
                        st.show_inspector = false;
                        st.last_conv_poll = None;
                        st.last_msg_poll = None;
                    }
                    spawn_refresh_conversations(&ctx_bg, true);
                    spawn_refresh_messages(&ctx_bg, conv_id, true);
                }
            }
            Err(e) => online::notify(format!("Could not open DM: {e}")),
        }
        ctx_bg.request_repaint();
    });
}

pub(crate) fn tick(ctx: &egui::Context) {
    let uid = online::signed_in_user_id();
    let mut poll_convs = false;
    let mut include_friends = false;
    let mut poll_conv_id: Option<String> = None;

    {
        let mut st = chat_slot();
        if st.bound_uid != uid {
            reset_for_signout(&mut st);
            st.bound_uid = uid.clone();
            if let Some(ref u) = uid {
                // Hydrate disk cache immediately so first open is instant
                if let Some(cache) = load_disk_cache(u) {
                    st.pinned_convs = cache.pinned_convs;
                    st.muted_convs = cache.muted_convs;
                    st.msg_cache = cache.messages;
                    st.total_unread = sum_unread(&cache.conversations, &st.muted_convs);
                    st.selected_conv_id = cache.conversations.first().map(|c| c.conversation_id.clone());
                    if let Some(ref sel) = st.selected_conv_id {
                        st.messages = st.msg_cache.get(sel).cloned().unwrap_or_default();
                    }
                    st.conversations = cache.conversations;
                }
                st.cache_loaded_for = Some(u.clone());
                poll_convs = true;
                include_friends = true;
            }
        }
        if uid.is_none() {
            return;
        }
        let open = st.ui_open_at.map(|t| t.elapsed() < Duration::from_secs(3)).unwrap_or(false);
        let conv_every = if open {
            Duration::from_secs(CONV_POLL_OPEN_SECS)
        } else {
            Duration::from_secs(CONV_POLL_BG_SECS)
        };
        if st.last_conv_poll.map(|t| t.elapsed() >= conv_every).unwrap_or(true) {
            poll_convs = true;
            include_friends = open || st.friends.is_empty();
        }
        if open {
            if let Some(cid) = st.selected_conv_id.clone() {
                if st.last_msg_poll.map(|t| t.elapsed() >= Duration::from_secs(MSG_POLL_OPEN_SECS)).unwrap_or(true) {
                    poll_conv_id = Some(cid);
                }
            }
        }
    }

    if poll_convs {
        spawn_refresh_conversations(ctx, include_friends);
    }
    if let Some(cid) = poll_conv_id {
        spawn_refresh_messages(ctx, cid, false);
    }
}

// ------------------------------------------------------------ Parallel Background Jobs

fn spawn_refresh_conversations(ctx: &egui::Context, include_friends: bool) {
    if CONV_BUSY.swap(true, Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // Run conversations & friends directory in parallel
        let friends_handle = if include_friends {
            Some(std::thread::spawn(|| {
                online::rpc("get_online_directory", json!({ "p_scope": "friends", "p_today": today_str() }))
                    .ok()
                    .and_then(|v| serde_json::from_value::<Vec<FriendOption>>(v).ok())
                    .map(|rows| rows.into_iter().filter(|r| r.relation == "friend").collect::<Vec<_>>())
            }))
        } else {
            None
        };

        let mut auto_fetch_cid: Option<String> = None;
        match online::rpc("list_my_conversations", json!({})) {
            Ok(v) => {
                if let Ok(convs) = serde_json::from_value::<Vec<Conversation>>(v) {
                    let mut st = chat_slot();
                    if let Some(sel) = st.selected_conv_id.clone() {
                        if !convs.iter().any(|c| c.conversation_id == sel) {
                            let next = convs.first().map(|c| c.conversation_id.clone());
                            if let Some(nid) = next {
                                switch_to_conversation_locked(&mut st, nid.clone());
                                auto_fetch_cid = Some(nid);
                            } else {
                                st.selected_conv_id = None;
                                st.messages.clear();
                                st.members.clear();
                            }
                        }
                    } else if let Some(first) = convs.first() {
                        let cid = first.conversation_id.clone();
                        switch_to_conversation_locked(&mut st, cid.clone());
                        auto_fetch_cid = Some(cid);
                    }
                    st.total_unread = sum_unread(&convs, &st.muted_convs);
                    st.conversations = convs;
                    st.last_error = None;
                    persist_cache_now(&st);
                }
            }
            Err(e) => chat_slot().last_error = Some(e),
        }

        if let Some(jh) = friends_handle {
            if let Ok(Some(friends)) = jh.join() {
                chat_slot().friends = friends;
            }
        }

        chat_slot().last_conv_poll = Some(Instant::now());
        CONV_BUSY.store(false, Relaxed);
        if let Some(cid) = auto_fetch_cid {
            spawn_refresh_messages(&ctx, cid, false);
        }
        ctx.request_repaint();
    });
}

/// Never drops user clicks: every call bumps `ACTIVE_FETCH_GEN` and fetches messages + members in parallel.
fn spawn_refresh_messages(ctx: &egui::Context, conv_id: String, mark_read: bool) {
    let gen = ACTIVE_FETCH_GEN.fetch_add(1, Relaxed) + 1;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let cid_m = conv_id.clone();
        let members_jh = std::thread::spawn(move || {
            online::rpc("get_conversation_members", json!({ "p_conv": cid_m }))
        });
        let msgs_res = online::rpc("get_chat_messages", json!({ "p_conv": conv_id, "p_limit": 80 }));
        let mem_res = members_jh.join().ok();

        let mut unread_cleared = false;
        let should_apply_ui = ACTIVE_FETCH_GEN.load(Relaxed) == gen;
        {
            let mut st = chat_slot();
            if let Ok(v) = &msgs_res {
                if let Ok(rows) = serde_json::from_value::<Vec<ChatMessage>>(v.clone()) {
                    let has_more = rows.len() >= 80;
                    let existing_cached = st.msg_cache.get(&conv_id).cloned().unwrap_or_default();
                    let prev_tail = existing_cached.last().map(|m| m.id.clone());
                    let merged = merge_server_messages(
                        if st.selected_conv_id.as_deref() == Some(conv_id.as_str()) {
                            &st.messages
                        } else {
                            &existing_cached
                        },
                        rows.clone(),
                    );
                    if rows.last().map(|m| m.id.as_str()) != prev_tail.as_deref() {
                        unread_cleared = true;
                    }
                    st.msg_cache.insert(conv_id.clone(), rows);
                    st.has_more_older.insert(conv_id.clone(), has_more);
                    st.loaded_convs.insert(conv_id.clone());
                    if should_apply_ui && st.selected_conv_id.as_deref() == Some(conv_id.as_str()) {
                        st.messages = merged;
                        st.last_error = None;
                        st.last_msg_poll = Some(Instant::now());
                    }
                    persist_cache_now(&st);
                }
            } else if let Err(e) = msgs_res {
                if should_apply_ui && st.selected_conv_id.as_deref() == Some(conv_id.as_str()) {
                    st.last_error = Some(e);
                    st.loaded_convs.insert(conv_id.clone());
                    st.last_msg_poll = Some(Instant::now());
                }
            }

            if let Some(Ok(v)) = mem_res {
                if let Ok(rows) = serde_json::from_value::<Vec<ChatMember>>(v) {
                    st.member_cache.insert(conv_id.clone(), rows.clone());
                    if should_apply_ui && st.selected_conv_id.as_deref() == Some(conv_id.as_str()) {
                        st.members = rows;
                    }
                }
            }
        }

        if mark_read || (should_apply_ui && unread_cleared) {
            let _ = online::rpc("mark_conversation_read", json!({ "p_conv": conv_id }));
            let mut st = chat_slot();
            if let Some(c) = st.conversations.iter_mut().find(|c| c.conversation_id == conv_id) {
                c.unread_count = 0;
            }
            st.total_unread = sum_unread(&st.conversations, &st.muted_convs);
        }
        ctx.request_repaint();
    });
}

fn spawn_load_older(ctx: &egui::Context, conv_id: String, before_ts: String) {
    {
        let mut st = chat_slot();
        if st.loading_older {
            return;
        }
        st.loading_older = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        match online::rpc(
            "get_chat_messages",
            json!({ "p_conv": conv_id, "p_limit": 80, "p_before": before_ts }),
        ) {
            Ok(v) => {
                if let Ok(older) = serde_json::from_value::<Vec<ChatMessage>>(v) {
                    let has_more = older.len() >= 80;
                    let mut st = chat_slot();
                    st.has_more_older.insert(conv_id.clone(), has_more);
                    let seen: BTreeSet<String> = st.messages.iter().map(|m| m.id.clone()).collect();
                    let mut prep: Vec<ChatMessage> =
                        older.into_iter().filter(|m| !seen.contains(&m.id)).collect();
                    if st.selected_conv_id.as_deref() == Some(conv_id.as_str()) && !prep.is_empty() {
                        prep.extend(st.messages.drain(..));
                        st.messages = prep;
                    }
                }
            }
            Err(e) => online::notify(format!("Could not load older messages: {e}")),
        }
        chat_slot().loading_older = false;
        ctx.request_repaint();
    });
}

fn spawn_chat_action<F>(ctx: &egui::Context, work: F)
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        match work() {
            Ok(msg) if !msg.is_empty() => online::notify(msg),
            Ok(_) => {}
            Err(e) => online::notify(e),
        }
        ctx.request_repaint();
    });
}

fn make_local_msg(
    me_uid: &str,
    my_name: &str,
    my_username: &str,
    msg_type: &str,
    body: String,
    meta: Value,
    reply_to: Option<(String, String)>,
) -> ChatMessage {
    let seq = LOCAL_MSG_SEQ.fetch_add(1, Relaxed);
    ChatMessage {
        id: format!("local-{seq}"),
        sender_id: Some(me_uid.to_string()),
        sender_username: my_username.to_string(),
        sender_display_name: my_name.to_string(),
        sender_accent: String::new(),
        msg_type: msg_type.to_string(),
        body,
        meta,
        reply_to_id: reply_to.as_ref().map(|(id, _)| id.clone()),
        reply_preview: reply_to.map(|(_, p)| p).unwrap_or_default(),
        created_at: Local::now().to_rfc3339(),
        edited_at: None,
        deleted_at: None,
        reactions: Vec::new(),
        local_state: LocalMsgState::Sending,
    }
}

enum ChatAction {
    RefreshAll,
    SelectConv(String),
    TogglePinConv(String),
    ToggleMuteConv(String),
    LoadOlder { conv_id: String, before: String },
    StartDm(String),
    CreateGroup { title: String, accent: String, members: Vec<String> },
    InviteMember { conv_id: String, target_uid: String },
    RenameGroup { conv_id: String, title: String, accent: String },
    LeaveGroup(String),
    SendText { conv_id: String, body: String, reply_to: Option<(String, String)> },
    SendStats { conv_id: String, caption: String, reply_to: Option<(String, String)> },
    RetryLocal(String),
    DismissLocal(String),
    EditMsg { msg_id: String, body: String },
    DeleteMsg(String),
    ToggleReaction { msg_id: String, emoji: String },
    OpenFriends,
}

fn stats_card_ui(ui: &mut Ui, th: &Theme, msg: &ChatMessage, has_bg: bool) {
    let (total, g, a) = extract_stats_totals(&msg.meta);
    let day = msg.meta.get("day").and_then(|v| v.as_str()).unwrap_or("");
    let cur_prog = msg.meta.get("current_program").and_then(|v| v.as_str());
    let g_pct = if total > 0 { (g as f32 / total as f32 * 100.0).round() as i64 } else { 0 };
    let a_pct = if total > 0 { (a as f32 / total as f32 * 100.0).round() as i64 } else { 0 };

    egui::Frame::none()
        .fill(ui_kit::card_fill(th, has_bg))
        .stroke(Stroke::new(1.0_f32, with_alpha(th.accent, 0.35)))
        .rounding(Rounding::same(11.0))
        .inner_margin(Margin::symmetric(14.0, 12.0))
        .show(ui, |ui| {
            ui.set_max_width(356.0);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                ui_kit::pill(ui, th, "DAILY STATS", th.game, false);
                if !day.is_empty() {
                    ui.label(RichText::new(day).size(11.0).color(th.muted));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(ui_kit::fmt_hm_nice(total)).size(22.0).strong().color(th.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(p) = cur_prog {
                        if !p.is_empty() {
                            ui_kit::pill(ui, th, &format!("LIVE: {p}"), th.success(), false);
                        }
                    }
                });
            });
            ui_kit::stacked_bar(ui, th, g, a, ui.available_width().min(324.0), 8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (d, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), Sense::hover());
                    ui.painter().circle_filled(d.center(), 3.5, th.game);
                    ui.label(
                        RichText::new(format!("Games {} ({g_pct}%)", ui_kit::fmt_hm_nice(g)))
                            .size(11.5)
                            .strong()
                            .color(ui_kit::ensure_readable_fg(th.game, ui_kit::card_fill(th, has_bg))),
                    );
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (d, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), Sense::hover());
                    ui.painter().circle_filled(d.center(), 3.5, th.app);
                    ui.label(
                        RichText::new(format!("Apps {} ({a_pct}%)", ui_kit::fmt_hm_nice(a)))
                            .size(11.5)
                            .strong()
                            .color(ui_kit::ensure_readable_fg(th.app, ui_kit::card_fill(th, has_bg))),
                    );
                });
            });
        });
    if !msg.body.is_empty() {
        ui.add_space(4.0);
        ui_kit::render_markdown(ui, th, &msg.body, 13.0);
    }
}

impl App {
    pub(crate) fn page_chat(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let ctx = ui.ctx().clone();
        let has_bg = has_backdrop_flag(&ctx);
        self.poll_online_messages();

        // Ctrl+F toggles in-chat search bar
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F)) {
            let mut st = chat_slot();
            st.show_chat_search = true;
            st.focus_chat_search = true;
        }

        if !online::is_signed_in() {
            egui::Frame::none()
                .fill(ui_kit::frosted_panel(&th, has_bg, 0.85))
                .stroke(ui_kit::hairline(&th))
                .rounding(Rounding::same(14.0))
                .inner_margin(Margin::same(32.0))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                    empty_state(
                        ui,
                        &th,
                        Icon::Chat,
                        "Sign in to start chatting",
                        "Message friends 1:1, run group channels, react to messages, and share live screen-time cards.",
                    );
                    ui.add_space(8.0);
                    if primary_button(ui, &th, "Open Settings -> Account") {
                        self.tab = Tab::Settings;
                    }
                });
            return;
        }

        let conv_busy = CONV_BUSY.load(Relaxed);
        let mut actions: Vec<ChatAction> = Vec::new();
        let total_h = ui.available_height().max(320.0);
        let total_w = ui.available_width();
        let rail_w = if total_w < 580.0 {
            (total_w * 0.36).clamp(156.0, 212.0)
        } else {
            (total_w * 0.26).clamp(216.0, 300.0)
        };
        let (my_id_name, my_id_handle, _) = crate::social::sidebar_identity()
            .unwrap_or_else(|| ("You".to_string(), "@me".to_string(), th.accent));
        let my_handle_clean = my_id_handle.trim_start_matches('@').to_string();

        {
            let mut st_guard = chat_slot();
            let st = &mut *st_guard;
            st.ui_open_at = Some(Instant::now());
            if st.group_accent.is_empty() {
                st.group_accent = "#7c5cff".to_string();
            }
            let me_uid = st.bound_uid.clone().unwrap_or_default();

            let needle = st.conv_search.trim().to_lowercase();
            let mut filtered_convs: Vec<Conversation> = st
                .conversations
                .iter()
                .filter(|c| match st.conv_filter {
                    ConvFilter::All => true,
                    ConvFilter::Dms => c.kind == "dm",
                    ConvFilter::Groups => c.kind == "group",
                })
                .filter(|c| {
                    needle.is_empty()
                        || conv_display_name(c).to_lowercase().contains(&needle)
                        || c.last_message_preview.to_lowercase().contains(&needle)
                        || c.other_username.as_deref().unwrap_or("").to_lowercase().contains(&needle)
                })
                .cloned()
                .collect();
            // Pinned conversations always float to the top
            filtered_convs.sort_by(|a, b| {
                let ap = st.pinned_convs.contains(&a.conversation_id);
                let bp = st.pinned_convs.contains(&b.conversation_id);
                bp.cmp(&ap)
                    .then_with(|| b.last_message_at.cmp(&a.last_message_at))
            });

            let active_conv = st
                .selected_conv_id
                .as_deref()
                .and_then(|id| st.conversations.iter().find(|c| c.conversation_id == id))
                .cloned();
            let friends_snap = st.friends.clone();
            let members_snap = st.members.clone();
            let all_msgs_snap = st.messages.clone();
            let pinned_snap = st.pinned_convs.clone();
            let muted_snap = st.muted_convs.clone();

            let inspector_w = if st.show_inspector && active_conv.is_some() && total_w >= 840.0 {
                if total_w >= 1120.0 { 276.0 } else { 244.0 }
            } else {
                0.0
            };
            let main_w = (total_w - rail_w - if inspector_w > 0.0 { inspector_w + 2.0 } else { 1.0 }).max(220.0);

            // Outer Obsidian Glass Shell
            let shell_r = Rounding::same(14.0);
            let shell_slot = ui.painter().add(Shape::Noop);
            let shell_out = egui::Frame::none()
                .rounding(shell_r)
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(total_w, total_h));
                    // Zero spacing strictly for the 3-pane splitter row — EVERY child pane resets it immediately!
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                    ui.horizontal_top(|ui| {
                        // ==================== LEFT RAIL: Conversations ====================
                        ui.allocate_ui_with_layout(
                            egui::vec2(rail_w, total_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                let rail_rect = Rect::from_min_size(ui.cursor().min, egui::vec2(rail_w, total_h));
                                ui.painter().rect_filled(
                                    rail_rect,
                                    Rounding { nw: 14.0, sw: 14.0, ne: 0.0, se: 0.0 },
                                    ui_kit::rail_fill(&th, has_bg),
                                );
                                egui::Frame::none()
                                    .inner_margin(Margin::same(12.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                                        ui.set_min_height((total_h - 24.0).max(100.0));

                                        // Header
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(RichText::new("Messages").size(14.5).strong().color(th.text));
                                            if st.total_unread > 0 {
                                                badge_pill(ui, &th, &st.total_unread.to_string(), th.danger());
                                            }
                                            if conv_busy {
                                                ui.spinner();
                                            }
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.spacing_mut().item_spacing.x = 3.0;
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Refresh, false, 24.0, "Refresh chats").clicked() {
                                                    actions.push(ChatAction::RefreshAll);
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Users, false, 24.0, "New group chat").clicked() {
                                                    st.show_create_group = true;
                                                    st.show_new_dm = false;
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Plus, false, 24.0, "New direct message").clicked() {
                                                    st.show_new_dm = true;
                                                    st.show_create_group = false;
                                                }
                                            });
                                        });

                                        // Search
                                        ui_kit::text_input(
                                            ui,
                                            &th,
                                            &mut st.conv_search,
                                            "Search chats…",
                                            ui.available_width(),
                                            has_bg,
                                        );

                                        // Segmented Filter Pills
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for (f, lbl) in [
                                                (ConvFilter::All, "All"),
                                                (ConvFilter::Dms, "DMs"),
                                                (ConvFilter::Groups, "Groups"),
                                            ] {
                                                if ui_kit::ghost_btn(ui, &th, lbl, st.conv_filter == f).clicked() {
                                                    st.conv_filter = f;
                                                }
                                            }
                                        });

                                        ui_kit::divider(ui, &th);

                                        // List
                                        egui::ScrollArea::vertical()
                                            .id_salt("chat_rail_v2")
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                                                if filtered_convs.is_empty() {
                                                    ui.add_space(16.0);
                                                    ui.label(
                                                        RichText::new("No chats found. Use + for a DM or the people icon for a group.")
                                                            .size(11.5)
                                                            .color(th.muted),
                                                    );
                                                } else {
                                                    for c in &filtered_convs {
                                                        let selected = st.selected_conv_id.as_deref() == Some(c.conversation_id.as_str());
                                                        let is_pinned = pinned_snap.contains(&c.conversation_id);
                                                        let is_muted = muted_snap.contains(&c.conversation_id);
                                                        let acc = parse_hex_color(&c.accent_color, th.accent);
                                                        let name = conv_display_name(c);
                                                        let dot = if c.kind == "dm" {
                                                            let fs = c.other_user_id.as_deref()
                                                                .and_then(|id| friends_snap.iter().find(|f| f.user_id == id))
                                                                .map(|f| f.effective_state.as_str())
                                                                .unwrap_or("offline");
                                                            Some(ui_kit::presence_color(&th, fs))
                                                        } else {
                                                            None
                                                        };

                                                        let bg_slot = ui.painter().add(Shape::Noop);
                                                        let resp = egui::Frame::none()
                                                            .rounding(Rounding::same(9.0))
                                                            .inner_margin(Margin::symmetric(8.0, 8.0))
                                                            .show(ui, |ui| {
                                                                ui.set_width(ui.available_width());
                                                                ui.horizontal(|ui| {
                                                                    ui.spacing_mut().item_spacing.x = 8.0;
                                                                    ui_kit::avatar(ui, &th, &name, acc, dot, 16.0);
                                                                    ui.vertical(|ui| {
                                                                        ui.spacing_mut().item_spacing.y = 3.0;
                                                                        ui.horizontal(|ui| {
                                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                                            if is_pinned {
                                                                                let (pr, _) = ui.allocate_exact_size(egui::vec2(11.0, 11.0), Sense::hover());
                                                                                ui_kit::paint_ui_icon(ui.painter(), pr.center(), 10.5, UiIcon::Pin, th.accent);
                                                                            }
                                                                            ui.add(egui::Label::new(
                                                                                RichText::new(&name)
                                                                                    .size(13.0)
                                                                                    .strong()
                                                                                    .color(if selected { th.text } else { mix(th.text, th.muted, 0.14) }),
                                                                            ).truncate());
                                                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                                let ts = rel_time_label(c.last_message_at.as_deref());
                                                                                if !ts.is_empty() {
                                                                                    ui.label(RichText::new(ts).size(10.0).color(th.muted));
                                                                                }
                                                                            });
                                                                        });
                                                                        ui.horizontal(|ui| {
                                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                                            let prev = nice_preview(&c.last_message_preview);
                                                                            ui.add(egui::Label::new(
                                                                                RichText::new(prev).size(11.0).color(if c.unread_count > 0 && !is_muted { th.text } else { th.muted }),
                                                                            ).truncate());
                                                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                                if is_muted {
                                                                                    let (mr, _) = ui.allocate_exact_size(egui::vec2(11.0, 11.0), Sense::hover());
                                                                                    ui_kit::paint_ui_icon(ui.painter(), mr.center(), 10.0, UiIcon::Mute, th.muted);
                                                                                } else if c.unread_count > 0 {
                                                                                    ui_kit::pill(ui, &th, &c.unread_count.to_string(), th.danger(), true);
                                                                                }
                                                                            });
                                                                        });
                                                                    });
                                                                });
                                                            })
                                                            .response;

                                                        let click = ui.interact(
                                                            resp.rect,
                                                            ui.make_persistent_id(("chat_rail_row_v2", &c.conversation_id)),
                                                            Sense::click(),
                                                        ).on_hover_cursor(CursorIcon::PointingHand);

                                                        let row_fill = if selected {
                                                            with_alpha(acc, 0.20)
                                                        } else if click.hovered() {
                                                            with_alpha(th.text, 0.06)
                                                        } else {
                                                            Color32::TRANSPARENT
                                                        };
                                                        if row_fill != Color32::TRANSPARENT {
                                                            ui.painter().set(bg_slot, Shape::rect_filled(resp.rect, Rounding::same(9.0), row_fill));
                                                        }
                                                        if selected {
                                                            ui_kit::active_left_bar(ui.painter(), resp.rect, acc);
                                                        }
                                                        if click.clicked() {
                                                            actions.push(ChatAction::SelectConv(c.conversation_id.clone()));
                                                        }
                                                    }
                                                }
                                            });
                                    });
                            },
                        );

                        // Vertical hairline divider
                        let (vr, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), Sense::hover());
                        ui.painter().rect_filled(vr, Rounding::ZERO, ui_kit::hairline(&th).color);

                        // ==================== CENTER: Active Conversation ====================
                        ui.allocate_ui_with_layout(
                            egui::vec2(main_w, total_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                                let Some(conv) = active_conv.as_ref() else {
                                    ui.add_space(total_h * 0.28);
                                    empty_state(
                                        ui,
                                        &th,
                                        Icon::Chat,
                                        "Pick a conversation",
                                        "Select a chat on the left, start a DM, or create a group channel.",
                                    );
                                    return;
                                };

                                let conv_id = conv.conversation_id.clone();
                                let conv_acc = parse_hex_color(&conv.accent_color, th.accent);
                                let conv_name = conv_display_name(conv);
                                let is_pinned = pinned_snap.contains(&conv_id);
                                let is_muted = muted_snap.contains(&conv_id);
                                let is_loaded = st.loaded_convs.contains(&conv_id);
                                let has_more_older = st.has_more_older.get(&conv_id).copied().unwrap_or(false);

                                // ---- 1) Fixed Header ----
                                egui::Frame::none()
                                    .inner_margin(Margin::symmetric(16.0, 11.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;
                                            ui_kit::avatar(ui, &th, &conv_name, conv_acc, None, 17.0);
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 8.0;
                                                    ui.label(RichText::new(&conv_name).size(15.5).strong().color(th.text));
                                                    ui_kit::pill(ui, &th, if conv.kind == "group" { "GROUP" } else { "DM" }, conv_acc, false);
                                                    if conv.is_blocked_dm {
                                                        ui_kit::pill(ui, &th, "BLOCKED", th.danger(), false);
                                                    }
                                                });
                                                let sub = if conv.kind == "group" {
                                                    format!("{} members  •  {}", conv.member_count, conv.my_role)
                                                } else {
                                                    let handle = conv.other_username.as_deref().unwrap_or("friend");
                                                    let st_txt = conv.other_user_id.as_deref()
                                                        .and_then(|id| friends_snap.iter().find(|f| f.user_id == id))
                                                        .map(|f| f.effective_state.as_str())
                                                        .unwrap_or("offline");
                                                    format!("@{handle}  •  {st_txt}")
                                                };
                                                ui.label(RichText::new(sub).size(11.0).color(th.muted));
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Info, st.show_inspector, 28.0, "Members & Stats Feed").clicked() {
                                                    st.show_inspector = !st.show_inspector;
                                                    if st.show_inspector && st.rename_init_for.as_deref() != Some(conv_id.as_str()) {
                                                        st.rename_buf = conv.title.clone();
                                                        st.rename_accent = conv.accent_color.clone();
                                                        st.rename_init_for = Some(conv_id.clone());
                                                    }
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Search, st.show_chat_search, 28.0, "Search in chat (Ctrl+F)").clicked() {
                                                    st.show_chat_search = !st.show_chat_search;
                                                    if st.show_chat_search {
                                                        st.focus_chat_search = true;
                                                    } else {
                                                        st.chat_search.clear();
                                                    }
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Mute, is_muted, 28.0, if is_muted { "Unmute notifications" } else { "Mute unread badge" }).clicked() {
                                                    actions.push(ChatAction::ToggleMuteConv(conv_id.clone()));
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Pin, is_pinned, 28.0, if is_pinned { "Unpin chat" } else { "Pin chat to top" }).clicked() {
                                                    actions.push(ChatAction::TogglePinConv(conv_id.clone()));
                                                }
                                                if ui_kit::ghost_btn(ui, &th, "Share Stats", st.show_stats_prompt)
                                                    .on_hover_text("Post today's screen-time card")
                                                    .clicked()
                                                {
                                                    st.show_stats_prompt = !st.show_stats_prompt;
                                                }
                                            });
                                        });

                                        if st.show_chat_search {
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let sr = ui_kit::text_input(
                                                    ui,
                                                    &th,
                                                    &mut st.chat_search,
                                                    "Filter messages in this chat… (Esc to close)",
                                                    (ui.available_width() - 40.0).max(120.0),
                                                    has_bg,
                                                );
                                                if st.focus_chat_search {
                                                    sr.request_focus();
                                                    st.focus_chat_search = false;
                                                }
                                                if ui_kit::icon_btn(ui, &th, UiIcon::Close, false, 26.0, "Close search").clicked()
                                                    || ui.input(|i| i.key_pressed(Key::Escape))
                                                {
                                                    st.show_chat_search = false;
                                                    st.chat_search.clear();
                                                }
                                            });
                                        }

                                        if let Some(err) = &st.last_error {
                                            ui.label(RichText::new(format!("Sync notice: {err}")).size(10.5).color(th.warning()));
                                        }
                                    });
                                ui_kit::divider(ui, &th);

                                // ---- 2) Pinned Bottom Composer + Flex Timeline Above It ----
                                let body_h = ui.available_height().max(120.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), body_h),
                                    Layout::bottom_up(Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);

                                        // Composer (rendered first at bottom -> always visible)
                                        egui::Frame::none()
                                            .inner_margin(Margin::symmetric(16.0, 12.0))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);

                                                if conv.is_blocked_dm {
                                                    ui.label(
                                                        RichText::new("Messaging is disabled because one of you has blocked the other.")
                                                            .size(12.0)
                                                            .color(th.danger()),
                                                    );
                                                } else {
                                                    // Consume Enter BEFORE TextEdit so zero stray newline flashes on send
                                                    let mut send_hotkey = false;
                                                    if st.composer_focused && ui.input(|i| {
                                                        i.key_pressed(Key::Enter)
                                                            && !i.modifiers.shift
                                                            && !i.modifiers.ctrl
                                                            && !i.modifiers.alt
                                                    }) {
                                                        send_hotkey = true;
                                                        ui.input_mut(|i| {
                                                            i.consume_key(Modifiers::NONE, Key::Enter);
                                                        });
                                                    }

                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        let comp_w = (ui.available_width() - 92.0).max(120.0);
                                                        ui.allocate_ui(egui::vec2(comp_w, 0.0), |ui| {
                                                            let resp = ui_kit::composer_input(
                                                                ui,
                                                                &th,
                                                                &mut st.draft,
                                                                &format!("Message {conv_name}  •  / for commands"),
                                                                4,
                                                                has_bg,
                                                            );
                                                            if st.focus_composer {
                                                                resp.request_focus();
                                                                st.focus_composer = false;
                                                            }
                                                            st.composer_focused = resp.has_focus();
                                                        });
                                                        let trimmed = st.draft.trim().to_string();
                                                        let click_send = ui_kit::accent_btn(ui, &th, "Send", !trimmed.is_empty()).clicked();
                                                        if (send_hotkey || click_send) && !trimmed.is_empty() {
                                                            let reply_to = st.reply_to.clone();
                                                            if let Some(cmd) = parse_slash_command(&trimmed) {
                                                                match cmd {
                                                                    SlashCmd::Stats(cap) => actions.push(ChatAction::SendStats { conv_id: conv_id.clone(), caption: cap, reply_to }),
                                                                    SlashCmd::Playing => {
                                                                        let live_name = self.live.as_ref().and_then(|l| self.rows.iter().find(|r| r.key == l.key).map(|r| r.name.clone()));
                                                                        let msg_txt = match live_name {
                                                                            Some(n) => format!("Currently active on **{n}**"),
                                                                            None => "Currently idle / browsing.".to_string(),
                                                                        };
                                                                        actions.push(ChatAction::SendText { conv_id: conv_id.clone(), body: msg_txt, reply_to });
                                                                    }
                                                                    SlashCmd::SendText(t) => actions.push(ChatAction::SendText { conv_id: conv_id.clone(), body: t, reply_to }),
                                                                }
                                                            } else {
                                                                actions.push(ChatAction::SendText { conv_id: conv_id.clone(), body: trimmed, reply_to });
                                                            }
                                                            st.draft.clear();
                                                            st.reply_to = None;
                                                            st.focus_composer = true;
                                                        }
                                                    });

                                                    // Slash command autocomplete bar above composer
                                                    if st.draft.starts_with('/') && !st.draft.contains('\n') {
                                                        let q = st.draft.split_whitespace().next().unwrap_or("/").to_lowercase();
                                                        let matches: Vec<_> = SLASH_COMMANDS.iter().filter(|(c, _)| c.starts_with(&q)).collect();
                                                        if !matches.is_empty() {
                                                            egui::Frame::none()
                                                                .fill(ui_kit::card_fill(&th, has_bg))
                                                                .stroke(ui_kit::hairline(&th))
                                                                .rounding(Rounding::same(9.0))
                                                                .inner_margin(Margin::symmetric(10.0, 6.0))
                                                                .show(ui, |ui| {
                                                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                                                                    for (cmd, desc) in matches {
                                                                        ui.horizontal(|ui| {
                                                                            if ui_kit::ghost_btn(ui, &th, cmd, false).clicked() {
                                                                                st.draft = format!("{cmd} ");
                                                                                st.focus_composer = true;
                                                                            }
                                                                            ui.label(RichText::new(*desc).size(11.0).color(th.muted));
                                                                        });
                                                                    }
                                                                });
                                                        }
                                                    }
                                                }

                                                // Stats Card share strip above composer
                                                if st.show_stats_prompt {
                                                    egui::Frame::none()
                                                        .fill(ui_kit::card_fill(&th, has_bg))
                                                        .stroke(Stroke::new(1.0_f32, with_alpha(th.game, 0.50)))
                                                        .rounding(Rounding::same(9.0))
                                                        .inner_margin(Margin::symmetric(10.0, 8.0))
                                                        .show(ui, |ui| {
                                                            ui.spacing_mut().item_spacing.x = 8.0;
                                                            ui.horizontal(|ui| {
                                                                ui_kit::pill(ui, &th, "STATS", th.game, false);
                                                                let cw = (ui.available_width() - 148.0).max(100.0);
                                                                ui_kit::text_input(ui, &th, &mut st.stats_caption, "Optional caption…", cw, has_bg);
                                                                if ui_kit::accent_btn(ui, &th, "Post Card", !conv.is_blocked_dm).clicked() {
                                                                    actions.push(ChatAction::SendStats {
                                                                        conv_id: conv_id.clone(),
                                                                        caption: st.stats_caption.trim().to_string(),
                                                                        reply_to: st.reply_to.clone(),
                                                                    });
                                                                    st.show_stats_prompt = false;
                                                                    st.stats_caption.clear();
                                                                    st.reply_to = None;
                                                                    st.focus_composer = true;
                                                                }
                                                                if ui_kit::icon_btn(ui, &th, UiIcon::Close, false, 24.0, "Cancel").clicked() {
                                                                    st.show_stats_prompt = false;
                                                                }
                                                            });
                                                        });
                                                }

                                                // Reply banner
                                                if let Some((_, ref prev)) = st.reply_to.clone() {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        ui_kit::pill(ui, &th, "REPLYING", th.accent, false);
                                                        ui.add(egui::Label::new(RichText::new(prev).size(11.5).color(th.muted)).truncate());
                                                        if ui_kit::icon_btn(ui, &th, UiIcon::Close, false, 22.0, "Cancel reply").clicked() {
                                                            st.reply_to = None;
                                                        }
                                                    });
                                                }
                                            });
                                        ui_kit::divider(ui, &th);

                                        // Flex Message Timeline (occupies ALL remaining vertical space)
                                        let timeline_h = ui.available_height().max(80.0);
                                        let mut timeline_rect = Rect::NOTHING;
                                        let mut show_jump_btn = false;

                                        ui.allocate_ui_with_layout(
                                            egui::vec2(ui.available_width(), timeline_h),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                timeline_rect = ui.max_rect();
                                                let q = st.chat_search.trim().to_lowercase();
                                                let visible: Vec<ChatMessage> = if q.is_empty() {
                                                    all_msgs_snap.clone()
                                                } else {
                                                    all_msgs_snap
                                                        .iter()
                                                        .filter(|m| {
                                                            m.body.to_lowercase().contains(&q)
                                                                || m.sender_username.to_lowercase().contains(&q)
                                                                || m.msg_type == "stats"
                                                        })
                                                        .cloned()
                                                        .collect()
                                                };

                                                let new_divider_idx = match st.unread_snapshot.as_ref() {
                                                    Some((id, count)) if id == &conv_id && *count > 0 && (*count as usize) <= visible.len() && q.is_empty() => {
                                                        Some(visible.len() - (*count as usize))
                                                    }
                                                    _ => None,
                                                };

                                                let want_bottom = st.want_scroll_bottom;
                                                st.want_scroll_bottom = false;

                                                let scroll_out = egui::ScrollArea::vertical()
                                                    .id_salt(("chat_timeline_v3", &conv_id))
                                                    .auto_shrink([false, false])
                                                    .stick_to_bottom(true)
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        egui::Frame::none()
                                                            .inner_margin(Margin::symmetric(16.0, 12.0))
                                                            .show(ui, |ui| {
                                                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);

                                                                if has_more_older && q.is_empty() {
                                                                    ui.horizontal_centered(|ui| {
                                                                        if st.loading_older {
                                                                            ui.spinner();
                                                                        } else if let Some(first) = all_msgs_snap.first() {
                                                                            if ui_kit::ghost_btn(ui, &th, "Load older messages", false).clicked() {
                                                                                actions.push(ChatAction::LoadOlder {
                                                                                    conv_id: conv_id.clone(),
                                                                                    before: first.created_at.clone(),
                                                                                });
                                                                            }
                                                                        }
                                                                    });
                                                                    ui.add_space(6.0);
                                                                }

                                                                if visible.is_empty() && !is_loaded && q.is_empty() {
                                                                    // Shimmer skeleton rows (never flashes "No messages yet" while loading!)
                                                                    for seed in 0..5 {
                                                                        ui_kit::skeleton_msg(ui, &th, seed);
                                                                        ui.add_space(10.0);
                                                                    }
                                                                } else if visible.is_empty() {
                                                                    ui.add_space(38.0);
                                                                    empty_state(
                                                                        ui,
                                                                        &th,
                                                                        Icon::Chat,
                                                                        if q.is_empty() { "No messages yet" } else { "No matching messages" },
                                                                        if q.is_empty() {
                                                                            "Say hello or type /stats to share today's screen-time card."
                                                                        } else {
                                                                            "Try another keyword or clear the search box."
                                                                        },
                                                                    );
                                                                }

                                                                let mut last_day = String::new();
                                                                let mut last_sender: Option<String> = None;
                                                                let mut next_hover_lock: Option<(String, Rect)> = None;

                                                                for (idx, msg) in visible.iter().enumerate() {
                                                                    if new_divider_idx == Some(idx) {
                                                                        ui.add_space(6.0);
                                                                        ui.horizontal(|ui| {
                                                                            ui.spacing_mut().item_spacing.x = 8.0;
                                                                            let (r1, _) = ui.allocate_exact_size(egui::vec2((ui.available_width() - 104.0).max(20.0) * 0.5, 1.5), Sense::hover());
                                                                            ui.painter().rect_filled(r1, Rounding::ZERO, th.danger());
                                                                            ui.label(RichText::new("NEW MESSAGES").size(9.5).strong().color(th.danger()));
                                                                            let (r2, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.5), Sense::hover());
                                                                            ui.painter().rect_filled(r2, Rounding::ZERO, th.danger());
                                                                        });
                                                                        ui.add_space(4.0);
                                                                        last_sender = None;
                                                                    }

                                                                    let day_lbl = day_bucket_label(&msg.created_at);
                                                                    if !day_lbl.is_empty() && day_lbl != last_day {
                                                                        last_day = day_lbl.clone();
                                                                        last_sender = None;
                                                                        ui.add_space(8.0);
                                                                        ui.horizontal(|ui| {
                                                                            ui.spacing_mut().item_spacing.x = 10.0;
                                                                            let (r1, _) = ui.allocate_exact_size(egui::vec2((ui.available_width() - 100.0).max(20.0) * 0.5, 1.0), Sense::hover());
                                                                            ui.painter().rect_filled(r1, Rounding::ZERO, ui_kit::hairline(&th).color);
                                                                            ui.label(RichText::new(&day_lbl).size(10.0).strong().color(th.muted));
                                                                            let (r2, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
                                                                            ui.painter().rect_filled(r2, Rounding::ZERO, ui_kit::hairline(&th).color);
                                                                        });
                                                                        ui.add_space(6.0);
                                                                    }

                                                                    if msg.msg_type == "system" {
                                                                        last_sender = None;
                                                                        ui.horizontal_centered(|ui| {
                                                                            ui.label(
                                                                                RichText::new(format!("@{} {}", msg.sender_username, msg.body))
                                                                                    .size(11.0)
                                                                                    .italics()
                                                                                    .color(th.muted),
                                                                            );
                                                                        });
                                                                        ui.add_space(4.0);
                                                                        continue;
                                                                    }

                                                                    let is_mine = msg.sender_id.as_deref() == Some(me_uid.as_str());
                                                                    let is_deleted = msg.deleted_at.is_some();
                                                                    let is_local = msg.local_state != LocalMsgState::Synced;
                                                                    let grouped = last_sender.as_deref() == msg.sender_id.as_deref()
                                                                        && msg.reply_preview.is_empty();
                                                                    last_sender = msg.sender_id.clone();

                                                                    let s_acc = parse_hex_color(&msg.sender_accent, th.accent);
                                                                    let s_name = friendly_label(&msg.sender_display_name, &msg.sender_username);
                                                                    let picker_open = st.react_picker_for.as_deref() == Some(msg.id.as_str());
                                                                    let name_col = ui_kit::ensure_readable_fg(
                                                                        if is_mine { th.accent } else { s_acc },
                                                                        ui_kit::frosted_panel(&th, has_bg, 0.72),
                                                                    );

                                                                    // Pre-paint background slot so hover tint ALWAYS sits behind text!
                                                                    let row_bg_slot = ui.painter().add(Shape::Noop);
                                                                    let row_id = ui.make_persistent_id(("msg_v3", &msg.id));
                                                                    let row_resp = egui::Frame::none()
                                                                        .rounding(Rounding::same(8.0))
                                                                        .inner_margin(Margin::symmetric(10.0, if grouped { 2.5 } else { 6.0 }))
                                                                        .show(ui, |ui| {
                                                                            ui.set_width(ui.available_width());
                                                                            ui.horizontal_top(|ui| {
                                                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                                                if !grouped {
                                                                                    ui_kit::avatar(ui, &th, &s_name, if is_mine { th.accent } else { s_acc }, None, 16.0);
                                                                                } else {
                                                                                    ui.allocate_exact_size(egui::vec2(36.0, 1.0), Sense::hover());
                                                                                }
                                                                                ui.vertical(|ui| {
                                                                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 3.0);
                                                                                    if !grouped {
                                                                                        ui.horizontal(|ui| {
                                                                                            ui.spacing_mut().item_spacing.x = 8.0;
                                                                                            ui.label(RichText::new(&s_name).size(13.5).strong().color(name_col));
                                                                                            ui.label(RichText::new(time_short(&msg.created_at)).size(10.5).color(th.muted));
                                                                                            if msg.edited_at.is_some() && !is_deleted {
                                                                                                ui.label(RichText::new("(edited)").size(9.5).color(th.muted));
                                                                                            }
                                                                                            match &msg.local_state {
                                                                                                LocalMsgState::Sending => {
                                                                                                    ui.label(RichText::new("Sending…").size(10.0).color(th.muted));
                                                                                                }
                                                                                                LocalMsgState::Failed(err) => {
                                                                                                    ui.label(RichText::new(format!("Failed: {err}")).size(10.0).color(th.danger()));
                                                                                                }
                                                                                                LocalMsgState::Synced => {}
                                                                                            }
                                                                                        });
                                                                                    }

                                                                                    if !msg.reply_preview.is_empty() && !is_deleted {
                                                                                        ui.label(RichText::new(format!("↪ {}", msg.reply_preview)).size(11.0).color(th.muted));
                                                                                    }

                                                                                    if is_deleted {
                                                                                        ui.label(RichText::new("Message deleted").size(12.5).italics().color(th.muted));
                                                                                    } else if st.editing_msg_id.as_deref() == Some(msg.id.as_str()) {
                                                                                        ui_kit::text_input(ui, &th, &mut st.editing_buf, "Edit message…", ui.available_width().min(440.0), has_bg);
                                                                                        ui.horizontal(|ui| {
                                                                                            ui.spacing_mut().item_spacing.x = 6.0;
                                                                                            if ui_kit::accent_btn(ui, &th, "Save", !st.editing_buf.trim().is_empty()).clicked() {
                                                                                                actions.push(ChatAction::EditMsg {
                                                                                                    msg_id: msg.id.clone(),
                                                                                                    body: st.editing_buf.trim().to_string(),
                                                                                                });
                                                                                            }
                                                                                            if ui_kit::ghost_btn(ui, &th, "Cancel", false).clicked() {
                                                                                                st.editing_msg_id = None;
                                                                                                st.editing_buf.clear();
                                                                                            }
                                                                                        });
                                                                                    } else if msg.msg_type == "stats" {
                                                                                        stats_card_ui(ui, &th, msg, has_bg);
                                                                                    } else {
                                                                                        ui_kit::render_markdown(ui, &th, &msg.body, 13.5);
                                                                                    }

                                                                                    if let LocalMsgState::Failed(_) = msg.local_state {
                                                                                        ui.horizontal(|ui| {
                                                                                            ui.spacing_mut().item_spacing.x = 6.0;
                                                                                            if ui_kit::ghost_btn(ui, &th, "Retry", true).clicked() {
                                                                                                actions.push(ChatAction::RetryLocal(msg.id.clone()));
                                                                                            }
                                                                                            if ui_kit::ghost_btn(ui, &th, "Dismiss", false).clicked() {
                                                                                                actions.push(ChatAction::DismissLocal(msg.id.clone()));
                                                                                            }
                                                                                        });
                                                                                    }

                                                                                    if !msg.reactions.is_empty() && !is_deleted {
                                                                                        ui.horizontal_wrapped(|ui| {
                                                                                            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                                                                            for r in &msg.reactions {
                                                                                                let bg = if r.mine {
                                                                                                    with_alpha(th.accent, 0.28)
                                                                                                } else {
                                                                                                    ui_kit::well_fill(&th, has_bg)
                                                                                                };
                                                                                                let sc = if r.mine { th.accent } else { ui_kit::hairline(&th).color };
                                                                                                let btn = egui::Button::new(
                                                                                                    RichText::new(format!("{}  {}", r.emoji, r.count)).size(11.0).strong().color(th.text),
                                                                                                )
                                                                                                .fill(bg)
                                                                                                .stroke(Stroke::new(1.0_f32, sc))
                                                                                                .rounding(Rounding::same(11.0));
                                                                                                if ui.add_enabled(!is_local, btn).clicked() {
                                                                                                    actions.push(ChatAction::ToggleReaction {
                                                                                                        msg_id: msg.id.clone(),
                                                                                                        emoji: r.emoji.clone(),
                                                                                                    });
                                                                                                }
                                                                                            }
                                                                                        });
                                                                                    }

                                                                                    if picker_open && !is_deleted && !is_local {
                                                                                        ui.horizontal(|ui| {
                                                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                                                            for rx in QUICK_REACTIONS {
                                                                                                if ui_kit::ghost_btn(ui, &th, rx, false).clicked() {
                                                                                                    actions.push(ChatAction::ToggleReaction {
                                                                                                        msg_id: msg.id.clone(),
                                                                                                        emoji: rx.to_string(),
                                                                                                    });
                                                                                                    st.react_picker_for = None;
                                                                                                }
                                                                                            }
                                                                                        });
                                                                                    }
                                                                                });
                                                                            });
                                                                        })
                                                                        .response;

                                                                    let prev_bar_hit = st.hover_bar_lock.as_ref()
                                                                        .map(|(id, rect)| id == &msg.id && ui.rect_contains_pointer(*rect))
                                                                        .unwrap_or(false);
                                                                    let hovered = ui.rect_contains_pointer(row_resp.rect)
                                                                        || prev_bar_hit
                                                                        || picker_open
                                                                        || st.confirm_delete_msg.as_deref() == Some(msg.id.as_str());

                                                                    if hovered && !is_deleted {
                                                                        // Fill PRE-PAINT slot — sits cleanly BEHIND text!
                                                                        ui.painter().set(
                                                                            row_bg_slot,
                                                                            Shape::rect_filled(row_resp.rect, Rounding::same(8.0), with_alpha(th.text, 0.045)),
                                                                        );

                                                                        if !is_local {
                                                                            let bar_pos = Pos2::new(row_resp.rect.right() - 8.0, row_resp.rect.top() - 8.0);
                                                                            let area_resp = egui::Area::new(row_id.with("float_bar"))
                                                                                .order(egui::Order::Foreground)
                                                                                .fixed_pos(bar_pos)
                                                                                .pivot(Align2::RIGHT_TOP)
                                                                                .show(ui.ctx(), |ui| {
                                                                                    egui::Frame::none()
                                                                                        .fill(ui_kit::card_fill(&th, false))
                                                                                        .stroke(ui_kit::hairline(&th))
                                                                                        .rounding(Rounding::same(8.0))
                                                                                        .inner_margin(Margin::symmetric(4.0, 3.0))
                                                                                        .show(ui, |ui| {
                                                                                            ui.horizontal(|ui| {
                                                                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                                                                if ui_kit::icon_btn(ui, &th, UiIcon::Smile, picker_open, 24.0, "React").clicked() {
                                                                                                    st.react_picker_for = if picker_open { None } else { Some(msg.id.clone()) };
                                                                                                }
                                                                                                if ui_kit::icon_btn(ui, &th, UiIcon::Reply, false, 24.0, "Reply").clicked() {
                                                                                                    let sn = if msg.msg_type == "stats" {
                                                                                                        format!("@{}: [Stats Card]", msg.sender_username)
                                                                                                    } else {
                                                                                                        format!("@{}: {}", msg.sender_username, msg.body.chars().take(48).collect::<String>())
                                                                                                    };
                                                                                                    st.reply_to = Some((msg.id.clone(), sn));
                                                                                                    st.focus_composer = true;
                                                                                                }
                                                                                                if is_mine && msg.msg_type == "text" {
                                                                                                    if ui_kit::icon_btn(ui, &th, UiIcon::Edit, false, 24.0, "Edit").clicked() {
                                                                                                        st.editing_msg_id = Some(msg.id.clone());
                                                                                                        st.editing_buf = msg.body.clone();
                                                                                                    }
                                                                                                }
                                                                                                if is_mine {
                                                                                                    if st.confirm_delete_msg.as_deref() == Some(msg.id.as_str()) {
                                                                                                        if danger_button(ui, &th, "Del?") {
                                                                                                            actions.push(ChatAction::DeleteMsg(msg.id.clone()));
                                                                                                            st.confirm_delete_msg = None;
                                                                                                        }
                                                                                                        if ui_kit::icon_btn(ui, &th, UiIcon::Close, false, 22.0, "Cancel").clicked() {
                                                                                                            st.confirm_delete_msg = None;
                                                                                                        }
                                                                                                    } else if ui_kit::icon_btn(ui, &th, UiIcon::Trash, false, 24.0, "Delete").clicked() {
                                                                                                        st.confirm_delete_msg = Some(msg.id.clone());
                                                                                                    }
                                                                                                }
                                                                                            });
                                                                                        });
                                                                                });
                                                                            next_hover_lock = Some((msg.id.clone(), area_resp.response.rect.expand(4.0)));
                                                                        }
                                                                    }
                                                                }
                                                                st.hover_bar_lock = next_hover_lock;

                                                                let (bottom_anchor, _) = ui.allocate_exact_size(egui::vec2(1.0, 4.0), Sense::hover());
                                                                if want_bottom {
                                                                    ui.scroll_to_rect(bottom_anchor, Some(Align::BOTTOM));
                                                                }
                                                            });
                                                    });

                                                let max_off = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
                                                show_jump_btn = max_off > 120.0 && (max_off - scroll_out.state.offset.y) > 90.0;
                                            },
                                        );

                                        if show_jump_btn {
                                            let jpos = Pos2::new(timeline_rect.right() - 18.0, timeline_rect.bottom() - 16.0);
                                            egui::Area::new(egui::Id::new("chat_jump_latest"))
                                                .order(egui::Order::Foreground)
                                                .fixed_pos(jpos)
                                                .pivot(Align2::RIGHT_BOTTOM)
                                                .show(ui.ctx(), |ui| {
                                                    let btn = egui::Button::new(RichText::new("Jump to latest").size(11.0).strong().color(th.text))
                                                        .fill(ui_kit::card_fill(&th, false))
                                                        .stroke(Stroke::new(1.0_f32, with_alpha(th.accent, 0.55)))
                                                        .rounding(Rounding::same(14.0));
                                                    if ui.add(btn).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                                        st.want_scroll_bottom = true;
                                                    }
                                                });
                                        }
                                    },
                                );
                            },
                        );

                        // ==================== RIGHT INSPECTOR RAIL: Members + Stats Feed ====================
                        if inspector_w > 0.0 {
                            let (vr2, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), Sense::hover());
                            ui.painter().rect_filled(vr2, Rounding::ZERO, ui_kit::hairline(&th).color);

                            if let Some(conv) = active_conv.as_ref() {
                                let conv_id = conv.conversation_id.clone();
                                ui.allocate_ui_with_layout(
                                    egui::vec2(inspector_w, total_h),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        let r_rect = Rect::from_min_size(ui.cursor().min, egui::vec2(inspector_w, total_h));
                                        ui.painter().rect_filled(
                                            r_rect,
                                            Rounding { nw: 0.0, sw: 0.0, ne: 14.0, se: 14.0 },
                                            ui_kit::rail_fill(&th, has_bg),
                                        );
                                        egui::Frame::none()
                                            .inner_margin(Margin::same(14.0))
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    if ui_kit::ghost_btn(ui, &th, "Members", st.inspector_tab == InspectorTab::Members).clicked() {
                                                        st.inspector_tab = InspectorTab::Members;
                                                    }
                                                    if ui_kit::ghost_btn(ui, &th, "Stats", st.inspector_tab == InspectorTab::StatsFeed).clicked() {
                                                        st.inspector_tab = InspectorTab::StatsFeed;
                                                    }
                                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                        if ui_kit::icon_btn(ui, &th, UiIcon::Close, false, 24.0, "Close panel").clicked() {
                                                            st.show_inspector = false;
                                                        }
                                                    });
                                                });
                                                ui_kit::divider(ui, &th);

                                                egui::ScrollArea::vertical()
                                                    .id_salt(("chat_insp_v2", &conv_id))
                                                    .auto_shrink([false, false])
                                                    .show(ui, |ui| {
                                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                                                        match st.inspector_tab {
                                                            InspectorTab::Members => {
                                                                for m in &members_snap {
                                                                    let m_acc = parse_hex_color(&m.accent_color, th.accent);
                                                                    let m_name = friendly_label(&m.display_name, &m.username);
                                                                    let fs = friends_snap.iter().find(|f| f.user_id == m.user_id).map(|f| f.effective_state.as_str()).unwrap_or("offline");
                                                                    ui.horizontal(|ui| {
                                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                                        ui_kit::avatar(ui, &th, &m_name, m_acc, Some(ui_kit::presence_color(&th, fs)), 13.0);
                                                                        ui.vertical(|ui| {
                                                                            ui.spacing_mut().item_spacing.y = 1.0;
                                                                            ui.horizontal(|ui| {
                                                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                                                ui.label(RichText::new(&m_name).size(12.5).strong().color(th.text));
                                                                                if m.role == "owner" {
                                                                                    ui_kit::pill(ui, &th, "OWNER", th.accent, false);
                                                                                }
                                                                            });
                                                                            ui.label(RichText::new(format!("@{}", m.username)).size(10.0).color(th.muted));
                                                                        });
                                                                    });
                                                                }

                                                                if conv.kind == "group" {
                                                                    let in_grp: BTreeSet<&str> = members_snap.iter().map(|m| m.user_id.as_str()).collect();
                                                                    let invitable: Vec<&FriendOption> = friends_snap.iter().filter(|f| !in_grp.contains(f.user_id.as_str())).collect();
                                                                    if !invitable.is_empty() {
                                                                        ui_kit::divider(ui, &th);
                                                                        ui.label(RichText::new("INVITE FRIEND").size(10.0).strong().color(th.muted));
                                                                        for f in invitable {
                                                                            if ui_kit::ghost_btn(ui, &th, &format!("+ @{}", f.username), false).clicked() {
                                                                                actions.push(ChatAction::InviteMember { conv_id: conv_id.clone(), target_uid: f.user_id.clone() });
                                                                            }
                                                                        }
                                                                    }

                                                                    if conv.my_role == "owner" {
                                                                        ui_kit::divider(ui, &th);
                                                                        ui.label(RichText::new("GROUP SETTINGS").size(10.0).strong().color(th.muted));
                                                                        ui_kit::text_input(ui, &th, &mut st.rename_buf, "Group name", ui.available_width(), has_bg);
                                                                        ui.horizontal_wrapped(|ui| {
                                                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                                                            for hex in ACCENT_PALETTE {
                                                                                let sel = st.rename_accent.eq_ignore_ascii_case(hex);
                                                                                let sz = if sel { 21.0 } else { 17.0 };
                                                                                let (r, resp) = ui.allocate_exact_size(egui::vec2(sz, sz), Sense::click());
                                                                                ui.painter().rect_filled(r, Rounding::same(5.0), parse_hex_color(hex, th.accent));
                                                                                if sel {
                                                                                    ui.painter().rect_stroke(r, Rounding::same(5.0), Stroke::new(2.0_f32, Color32::WHITE));
                                                                                }
                                                                                if resp.clicked() {
                                                                                    st.rename_accent = hex.to_string();
                                                                                }
                                                                            }
                                                                        });
                                                                        if ui_kit::accent_btn(ui, &th, "Save Changes", !st.rename_buf.trim().is_empty()).clicked() {
                                                                            actions.push(ChatAction::RenameGroup {
                                                                                conv_id: conv_id.clone(),
                                                                                title: st.rename_buf.trim().to_string(),
                                                                                accent: st.rename_accent.clone(),
                                                                            });
                                                                        }
                                                                    }

                                                                    ui_kit::divider(ui, &th);
                                                                    if st.confirm_leave_conv.as_deref() == Some(conv_id.as_str()) {
                                                                        ui.horizontal(|ui| {
                                                                            if danger_button(ui, &th, "Confirm Leave") {
                                                                                actions.push(ChatAction::LeaveGroup(conv_id.clone()));
                                                                                st.confirm_leave_conv = None;
                                                                            }
                                                                            if ui_kit::ghost_btn(ui, &th, "Cancel", false).clicked() {
                                                                                st.confirm_leave_conv = None;
                                                                            }
                                                                        });
                                                                    } else if danger_button(ui, &th, "Leave Group") {
                                                                        st.confirm_leave_conv = Some(conv_id.clone());
                                                                    }
                                                                }
                                                            }
                                                            InspectorTab::StatsFeed => {
                                                                let cards: Vec<&ChatMessage> = all_msgs_snap
                                                                    .iter()
                                                                    .rev()
                                                                    .filter(|m| m.msg_type == "stats" && m.deleted_at.is_none())
                                                                    .collect();
                                                                if cards.is_empty() {
                                                                    ui.label(RichText::new("No stats cards shared here yet. Use Share Stats or /stats.").size(11.5).color(th.muted));
                                                                } else {
                                                                    for cm in cards {
                                                                        let (t, g, a) = extract_stats_totals(&cm.meta);
                                                                        let d = cm.meta.get("day").and_then(|v| v.as_str()).unwrap_or("");
                                                                        egui::Frame::none()
                                                                            .fill(ui_kit::card_fill(&th, has_bg))
                                                                            .stroke(ui_kit::hairline(&th))
                                                                            .rounding(Rounding::same(9.0))
                                                                            .inner_margin(Margin::same(10.0))
                                                                            .show(ui, |ui| {
                                                                                ui.spacing_mut().item_spacing.y = 4.0;
                                                                                ui.horizontal(|ui| {
                                                                                    ui.label(RichText::new(friendly_label(&cm.sender_display_name, &cm.sender_username)).size(11.5).strong().color(th.text));
                                                                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                                                        ui.label(RichText::new(d).size(9.5).color(th.muted));
                                                                                    });
                                                                                });
                                                                                ui.label(RichText::new(ui_kit::fmt_hm_nice(t)).size(15.0).strong().color(th.text));
                                                                                ui_kit::stacked_bar(ui, &th, g, a, ui.available_width(), 6.0);
                                                                            });
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    });
                                            });
                                    },
                                );
                            }
                        }
                    });
                });

            ui.painter().set(
                shell_slot,
                Shape::rect_filled(shell_out.response.rect, shell_r, ui_kit::frosted_panel(&th, has_bg, 0.72)),
            );
            ui.painter().rect_stroke(shell_out.response.rect, shell_r, ui_kit::hairline(&th));

            // ==================== MODALS: + DM / + Group ====================
            if st.show_new_dm {
                let open = ui_kit::modal_card(&ctx, &th, "modal_new_dm_v2", "Start a Direct Message", 360.0, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    if friends_snap.is_empty() {
                        ui.label(RichText::new("No accepted friends yet.").size(12.5).color(th.muted));
                        if ui_kit::accent_btn(ui, &th, "Open Friends Tab", true).clicked() {
                            actions.push(ChatAction::OpenFriends);
                            st.show_new_dm = false;
                        }
                    } else {
                        for f in &friends_snap {
                            let name = friendly_label(&f.display_name, &f.username);
                            let acc = parse_hex_color(&f.accent_color, th.accent);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui_kit::avatar(ui, &th, &name, acc, Some(ui_kit::presence_color(&th, &f.effective_state)), 14.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(RichText::new(&name).size(13.0).strong().color(th.text));
                                    ui.label(RichText::new(format!("@{}", f.username)).size(10.5).color(th.muted));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui_kit::accent_btn(ui, &th, "Message", true).clicked() {
                                        actions.push(ChatAction::StartDm(f.user_id.clone()));
                                    }
                                });
                            });
                        }
                    }
                });
                if !open {
                    st.show_new_dm = false;
                }
            }

            if st.show_create_group {
                let open = ui_kit::modal_card(&ctx, &th, "modal_create_group_v2", "Create Group Chat", 396.0, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
                    ui.label(RichText::new("GROUP NAME").size(10.0).strong().color(th.muted));
                    ui_kit::text_input(ui, &th, &mut st.group_title_buf, "e.g. Weekend Squad", ui.available_width(), false);

                    ui.label(RichText::new("ACCENT COLOR").size(10.0).strong().color(th.muted));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for hex in ACCENT_PALETTE {
                            let sel = st.group_accent.eq_ignore_ascii_case(hex);
                            let sz = if sel { 24.0 } else { 20.0 };
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(sz, sz), Sense::click());
                            ui.painter().rect_filled(r, Rounding::same(6.0), parse_hex_color(hex, th.accent));
                            if sel {
                                ui.painter().rect_stroke(r, Rounding::same(6.0), Stroke::new(2.0_f32, Color32::WHITE));
                            }
                            if resp.clicked() {
                                st.group_accent = hex.to_string();
                            }
                        }
                    });

                    if !friends_snap.is_empty() {
                        ui.label(RichText::new("INVITE FRIENDS (OPTIONAL)").size(10.0).strong().color(th.muted));
                        for f in &friends_snap {
                            let mut checked = st.group_selected_members.contains(&f.user_id);
                            let lbl = format!("{} (@{})", friendly_label(&f.display_name, &f.username), f.username);
                            if ui.checkbox(&mut checked, lbl).changed() {
                                if checked {
                                    st.group_selected_members.insert(f.user_id.clone());
                                } else {
                                    st.group_selected_members.remove(&f.user_id);
                                }
                            }
                        }
                    }

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui_kit::accent_btn(ui, &th, "Create Group", !st.group_title_buf.trim().is_empty()).clicked() {
                            actions.push(ChatAction::CreateGroup {
                                title: st.group_title_buf.trim().to_string(),
                                accent: st.group_accent.clone(),
                                members: st.group_selected_members.iter().cloned().collect(),
                            });
                        }
                        if ui_kit::ghost_btn(ui, &th, "Cancel", false).clicked() {
                            st.show_create_group = false;
                        }
                    });
                });
                if !open {
                    st.show_create_group = false;
                }
            }
        }

        // ==================== Execute deferred network & cache actions (no lock held) ====================
        for act in actions {
            match act {
                ChatAction::OpenFriends => self.tab = Tab::Social,
                ChatAction::RefreshAll => {
                    let cid = chat_slot().selected_conv_id.clone();
                    spawn_refresh_conversations(&ctx, true);
                    if let Some(c) = cid {
                        spawn_refresh_messages(&ctx, c, false);
                    }
                }
                ChatAction::SelectConv(cid) => {
                    {
                        let mut st = chat_slot();
                        switch_to_conversation_locked(&mut st, cid.clone());
                    }
                    spawn_refresh_messages(&ctx, cid, true);
                }
                ChatAction::TogglePinConv(cid) => {
                    let mut st = chat_slot();
                    if !st.pinned_convs.remove(&cid) {
                        st.pinned_convs.insert(cid);
                    }
                    persist_cache_now(&st);
                }
                ChatAction::ToggleMuteConv(cid) => {
                    let mut st = chat_slot();
                    if !st.muted_convs.remove(&cid) {
                        st.muted_convs.insert(cid);
                    }
                    st.total_unread = sum_unread(&st.conversations, &st.muted_convs);
                    persist_cache_now(&st);
                }
                ChatAction::LoadOlder { conv_id, before } => spawn_load_older(&ctx, conv_id, before),
                ChatAction::StartDm(target_uid) => open_dm_with(&ctx, &target_uid),
                ChatAction::CreateGroup { title, accent, members } => {
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        let res = online::rpc("create_group_chat", json!({ "p_title": title, "p_accent": accent, "p_members": members }))?;
                        let conv_id = res.as_str().map(|s| s.to_string()).ok_or("Unexpected server response.")?;
                        {
                            let mut st = chat_slot();
                            st.show_create_group = false;
                            st.group_title_buf.clear();
                            st.group_selected_members.clear();
                            switch_to_conversation_locked(&mut st, conv_id.clone());
                        }
                        spawn_refresh_conversations(&ctx2, true);
                        spawn_refresh_messages(&ctx2, conv_id, true);
                        Ok(format!("Group \"{title}\" created."))
                    });
                }
                ChatAction::InviteMember { conv_id, target_uid } => {
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        let res = online::rpc("add_group_member", json!({ "p_conv": conv_id, "p_target": target_uid }))?;
                        spawn_refresh_conversations(&ctx2, true);
                        spawn_refresh_messages(&ctx2, conv_id, false);
                        Ok(match res.as_str().unwrap_or("") {
                            "added" => "Friend added to group.".to_string(),
                            "already_member" => "Already in this group.".to_string(),
                            _ => "Member list updated.".to_string(),
                        })
                    });
                }
                ChatAction::RenameGroup { conv_id, title, accent } => {
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        online::rpc("rename_group_chat", json!({ "p_conv": conv_id, "p_title": title, "p_accent": accent }))?;
                        spawn_refresh_conversations(&ctx2, false);
                        spawn_refresh_messages(&ctx2, conv_id, false);
                        Ok("Group updated.".to_string())
                    });
                }
                ChatAction::LeaveGroup(conv_id) => {
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        online::rpc("leave_group_chat", json!({ "p_conv": conv_id }))?;
                        {
                            let mut st = chat_slot();
                            st.show_inspector = false;
                            st.selected_conv_id = None;
                            st.messages.clear();
                            st.members.clear();
                            st.msg_cache.remove(&conv_id);
                            st.pinned_convs.remove(&conv_id);
                            st.muted_convs.remove(&conv_id);
                            persist_cache_now(&st);
                        }
                        spawn_refresh_conversations(&ctx2, true);
                        Ok("You left the group.".to_string())
                    });
                }
                ChatAction::SendText { conv_id, body, reply_to } => {
                    let me = online::signed_in_user_id().unwrap_or_default();
                    let local_msg = make_local_msg(&me, &my_id_name, &my_handle_clean, "text", body.clone(), json!({}), reply_to.clone());
                    let local_id = local_msg.id.clone();
                    {
                        let mut st = chat_slot();
                        st.unread_snapshot = None;
                        st.messages.push(local_msg);
                        st.want_scroll_bottom = true;
                    }
                    let reply_id = reply_to.map(|(id, _)| id);
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        match online::rpc(
                            "send_chat_message",
                            json!({ "p_conv": conv_id, "p_body": body, "p_msg_type": "text", "p_meta": {}, "p_reply_to": reply_id }),
                        ) {
                            Ok(_) => {
                                {
                                    let mut st = chat_slot();
                                    st.messages.retain(|m| m.id != local_id);
                                }
                                spawn_refresh_messages(&ctx2, conv_id, true);
                                spawn_refresh_conversations(&ctx2, false);
                                Ok(String::new())
                            }
                            Err(e) => {
                                let mut st = chat_slot();
                                if let Some(m) = st.messages.iter_mut().find(|m| m.id == local_id) {
                                    m.local_state = LocalMsgState::Failed(e.clone());
                                }
                                Err(format!("Send failed: {e}"))
                            }
                        }
                    });
                }
                ChatAction::SendStats { conv_id, caption, reply_to } => {
                    let today = today_str();
                    let (g, a) = self
                        .db
                        .daily_totals(&today, &today)
                        .ok()
                        .and_then(|mut v| v.pop().map(|(_, g, a)| (g, a)))
                        .unwrap_or((0, 0));
                    let cur_prog = self
                        .live
                        .as_ref()
                        .and_then(|l| self.rows.iter().find(|r| r.key == l.key).map(|r| r.name.clone()));
                    let meta = json!({
                        "day": today,
                        "total_seconds": g + a,
                        "games_seconds": g,
                        "apps_seconds": a,
                        "current_program": cur_prog
                    });
                    let me = online::signed_in_user_id().unwrap_or_default();
                    let local_msg = make_local_msg(&me, &my_id_name, &my_handle_clean, "stats", caption.clone(), meta.clone(), reply_to.clone());
                    let local_id = local_msg.id.clone();
                    {
                        let mut st = chat_slot();
                        st.unread_snapshot = None;
                        st.messages.push(local_msg);
                        st.want_scroll_bottom = true;
                    }
                    let reply_id = reply_to.map(|(id, _)| id);
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        match online::rpc(
                            "send_chat_message",
                            json!({ "p_conv": conv_id, "p_body": caption, "p_msg_type": "stats", "p_meta": meta, "p_reply_to": reply_id }),
                        ) {
                            Ok(_) => {
                                {
                                    let mut st = chat_slot();
                                    st.messages.retain(|m| m.id != local_id);
                                }
                                spawn_refresh_messages(&ctx2, conv_id, true);
                                spawn_refresh_conversations(&ctx2, false);
                                Ok("Shared today's stats card!".to_string())
                            }
                            Err(e) => {
                                let mut st = chat_slot();
                                if let Some(m) = st.messages.iter_mut().find(|m| m.id == local_id) {
                                    m.local_state = LocalMsgState::Failed(e.clone());
                                }
                                Err(format!("Could not share stats: {e}"))
                            }
                        }
                    });
                }
                ChatAction::RetryLocal(local_id) => {
                    let retry_info = {
                        let mut st = chat_slot();
                        let cid = st.selected_conv_id.clone();
                        let msg = st.messages.iter_mut().find(|m| m.id == local_id).map(|m| {
                            m.local_state = LocalMsgState::Sending;
                            (m.msg_type.clone(), m.body.clone(), m.meta.clone(), m.reply_to_id.clone())
                        });
                        cid.zip(msg)
                    };
                    if let Some((conv_id, (mt, body, meta, reply_id))) = retry_info {
                        let ctx2 = ctx.clone();
                        spawn_chat_action(&ctx, move || {
                            match online::rpc(
                                "send_chat_message",
                                json!({ "p_conv": conv_id, "p_body": body, "p_msg_type": mt, "p_meta": meta, "p_reply_to": reply_id }),
                            ) {
                                Ok(_) => {
                                    chat_slot().messages.retain(|m| m.id != local_id);
                                    spawn_refresh_messages(&ctx2, conv_id, true);
                                    spawn_refresh_conversations(&ctx2, false);
                                    Ok(String::new())
                                }
                                Err(e) => {
                                    if let Some(m) = chat_slot().messages.iter_mut().find(|m| m.id == local_id) {
                                        m.local_state = LocalMsgState::Failed(e.clone());
                                    }
                                    Err(format!("Retry failed: {e}"))
                                }
                            }
                        });
                    }
                }
                ChatAction::DismissLocal(local_id) => {
                    chat_slot().messages.retain(|m| m.id != local_id);
                }
                ChatAction::EditMsg { msg_id, body } => {
                    let cid = {
                        let mut st = chat_slot();
                        if let Some(m) = st.messages.iter_mut().find(|m| m.id == msg_id) {
                            m.body = body.clone();
                            m.edited_at = Some(Local::now().to_rfc3339());
                        }
                        st.editing_msg_id = None;
                        st.editing_buf.clear();
                        st.selected_conv_id.clone()
                    };
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        online::rpc("edit_chat_message", json!({ "p_msg_id": msg_id, "p_body": body }))?;
                        if let Some(c) = cid { spawn_refresh_messages(&ctx2, c, false); }
                        Ok(String::new())
                    });
                }
                ChatAction::DeleteMsg(msg_id) => {
                    let cid = {
                        let mut st = chat_slot();
                        if let Some(m) = st.messages.iter_mut().find(|m| m.id == msg_id) {
                            m.deleted_at = Some(Local::now().to_rfc3339());
                        }
                        st.selected_conv_id.clone()
                    };
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        online::rpc("delete_chat_message", json!({ "p_msg_id": msg_id }))?;
                        if let Some(c) = cid { spawn_refresh_messages(&ctx2, c, false); }
                        spawn_refresh_conversations(&ctx2, false);
                        Ok(String::new())
                    });
                }
                ChatAction::ToggleReaction { msg_id, emoji } => {
                    let cid = {
                        let mut st = chat_slot();
                        apply_optimistic_reaction(&mut st.messages, &msg_id, &emoji);
                        st.selected_conv_id.clone()
                    };
                    let ctx2 = ctx.clone();
                    spawn_chat_action(&ctx, move || {
                        online::rpc("toggle_message_reaction", json!({ "p_msg_id": msg_id, "p_emoji": emoji }))?;
                        if let Some(c) = cid { spawn_refresh_messages(&ctx2, c, false); }
                        Ok(String::new())
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_parses_with_fallback() {
        let fb = Color32::from_rgb(1, 2, 3);
        assert_eq!(parse_hex_color("#3b82f6", fb), Color32::from_rgb(59, 130, 246));
        assert_eq!(parse_hex_color("invalid", fb), fb);
    }

    #[test]
    fn friendly_label_deduplicates_username() {
        assert_eq!(friendly_label("galb", "galb"), "galb");
        assert_eq!(friendly_label("", "galb"), "galb");
        assert_eq!(friendly_label("Guru", "galbrena108"), "Guru");
    }

    #[test]
    fn stats_meta_totals_fall_back_safely() {
        let meta = json!({ "games_seconds": 600, "apps_seconds": 1200 });
        assert_eq!(extract_stats_totals(&meta), (1800, 600, 1200));
        assert_eq!(extract_stats_totals(&json!({})), (0, 0, 0));
    }

    #[test]
    fn unread_sum_excludes_muted_and_negatives() {
        let convs = vec![
            Conversation { conversation_id: "a".into(), unread_count: 2, ..Default::default() },
            Conversation { conversation_id: "b".into(), unread_count: 4, ..Default::default() },
            Conversation { conversation_id: "c".into(), unread_count: -1, ..Default::default() },
        ];
        let mut muted = BTreeSet::new();
        muted.insert("b".into());
        assert_eq!(sum_unread(&convs, &muted), 2);
    }

    #[test]
    fn slash_commands_parse_cleanly() {
        assert!(matches!(parse_slash_command("/stats big grind"), Some(SlashCmd::Stats(s)) if s == "big grind"));
        assert!(matches!(parse_slash_command("/gg"), Some(SlashCmd::SendText(s)) if s == "**GG!**"));
        assert!(matches!(parse_slash_command("/playing"), Some(SlashCmd::Playing)));
        assert!(parse_slash_command("hello /stats").is_none());
    }

    #[test]
    fn optimistic_reaction_toggles_and_removes_zero() {
        let mut msgs = vec![ChatMessage { id: "m1".into(), ..Default::default() }];
        apply_optimistic_reaction(&mut msgs, "m1", "GG");
        assert_eq!(msgs[0].reactions.len(), 1);
        assert_eq!(msgs[0].reactions[0].count, 1);
        assert!(msgs[0].reactions[0].mine);
        apply_optimistic_reaction(&mut msgs, "m1", "GG");
        assert!(msgs[0].reactions.is_empty());
    }

    #[test]
    fn merge_preserves_inflight_local_messages() {
        let existing = vec![ChatMessage {
            id: "local-1".into(),
            body: "sending".into(),
            local_state: LocalMsgState::Sending,
            ..Default::default()
        }];
        let server = vec![ChatMessage { id: "srv-1".into(), body: "old".into(), ..Default::default() }];
        let merged = merge_server_messages(&existing, server);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[1].id, "local-1");
    }
}