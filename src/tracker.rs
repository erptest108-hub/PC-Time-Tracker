//! Background thread: once per second it asks Windows which window is in front,
//! checks keyboard/mouse + XInput gamepad activity, captures sanitized window-title
//! contexts (browser sites / IDE projects), and records time, game sessions, and hourly activity.

use chrono::{Local, Timelike};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE, XUSER_MAX_COUNT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, MessageBoxW,
    MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
};

use crate::db::Db;
use crate::detect::{clean_stem, exe_key, is_system_exe};

pub const SESSION_GRACE_SECS: i64 = 300;
const MIN_COMMIT_SECS: i64 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct LiveSession {
    pub key: String,
    pub start: i64,
}

pub struct TrackerState {
    pub paused: AtomicBool,
    pub quit: AtomicBool,
    pub flushed: AtomicBool,
    pub idle_threshold_secs: AtomicU64,
    pub game_limit_secs: AtomicU64,
    pub total_limit_secs: AtomicU64,
    pub limit_popup: AtomicBool,
    pub current: Mutex<String>,
    pub live: Mutex<Option<LiveSession>>,
    last_pad_packet: AtomicU32,
    last_pad_tick_ms: AtomicU64,
}

impl TrackerState {
    pub fn new(idle_threshold_secs: u64) -> Self {
        Self {
            paused: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            flushed: AtomicBool::new(false),
            idle_threshold_secs: AtomicU64::new(idle_threshold_secs),
            game_limit_secs: AtomicU64::new(0),
            total_limit_secs: AtomicU64::new(0),
            limit_popup: AtomicBool::new(true),
            current: Mutex::new(String::from("-")),
            live: Mutex::new(None),
            last_pad_packet: AtomicU32::new(0),
            last_pad_tick_ms: AtomicU64::new(0),
        }
    }

    pub fn effective_idle_secs(&self) -> u64 {
        let kb_mouse = kb_mouse_idle_seconds();
        let now_ms = unsafe { GetTickCount64() };
        let mut packet_sum = 0u32;
        let mut any_connected = false;
        for idx in 0..XUSER_MAX_COUNT {
            let mut st = XINPUT_STATE::default();
            if unsafe { XInputGetState(idx, &mut st) } == 0 {
                any_connected = true;
                packet_sum = packet_sum.wrapping_add(st.dwPacketNumber);
            }
        }
        if any_connected {
            let prev = self.last_pad_packet.swap(packet_sum, Ordering::Relaxed);
            if packet_sum != prev {
                self.last_pad_tick_ms.store(now_ms, Ordering::Relaxed);
            }
        }
        let last_pad = self.last_pad_tick_ms.load(Ordering::Relaxed);
        if last_pad > 0 {
            let pad_idle = now_ms.saturating_sub(last_pad) / 1000;
            kb_mouse.min(pad_idle)
        } else {
            kb_mouse
        }
    }
}

struct Usage {
    path: String,
    exe: String,
    secs: i64,
    fullscreen: bool,
}

struct Sess {
    path: String,
    exe: String,
    day: String,
    start: i64,
    last: i64,
    active_secs: i64,
    row: Option<i64>,
}

struct Snapshot {
    path: String,
    title: String,
    fullscreen: bool,
}

fn clean_context_title(exe: &str, raw_title: &str) -> String {
    let mut t = raw_title.trim().to_string();
    if t.is_empty() {
        return String::new();
    }
    let suffixes = [
        " - Google Chrome",
        " - Brave",
        " - Microsoft\u{200b} Edge",
        " - Microsoft Edge",
        " — Mozilla Firefox",
        " - Mozilla Firefox",
        " - Opera",
        " - Vivaldi",
        " - Visual Studio Code",
        " - Cursor",
        " - Discord",
    ];
    for suf in suffixes {
        if let Some(stripped) = t.strip_suffix(suf) {
            t = stripped.trim().to_string();
            break;
        }
    }
    // Strip notification count prefix like "(3) YouTube"
    if t.starts_with('(') {
        if let Some(close) = t.find(") ") {
            if t[1..close].chars().all(|c| c.is_ascii_digit()) {
                t = t[close + 2..].trim().to_string();
            }
        }
    }

    let browsers = ["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "vivaldi.exe"];
    if browsers.contains(&exe) {
        // Take the site/app suffix after the last " - " or " | " (e.g. "Pull Requests - GitHub" -> "GitHub")
        if let Some((_, site)) = t.rsplit_once(" - ") {
            let s = site.trim();
            if !s.is_empty() && s.len() <= 42 {
                t = s.to_string();
            }
        } else if let Some((_, site)) = t.rsplit_once(" | ") {
            let s = site.trim();
            if !s.is_empty() && s.len() <= 42 {
                t = s.to_string();
            }
        }
    }

    if t.chars().count() > 54 {
        t = format!("{}…", t.chars().take(53).collect::<String>());
    }
    t
}

pub fn spawn(db_path: PathBuf, state: Arc<TrackerState>, ctx: egui::Context) {
    thread::spawn(move || {
        let db = match Db::open(&db_path) {
            Ok(db) => db,
            Err(e) => {
                eprintln!("tracker: could not open database: {e}");
                return;
            }
        };

        let mut usage: HashMap<(String, String), Usage> = HashMap::new(); // (day, key)
        let mut contexts: HashMap<(String, String, String, String), i64> = HashMap::new(); // (day, exe, path, title) -> secs
        let mut hours: HashMap<(String, u32), i64> = HashMap::new();
        let mut sessions: HashMap<String, Sess> = HashMap::new();
        let mut ignored: HashSet<String> = db.ignored_keys().into_iter().collect();
        let mut alerted = (String::new(), String::new());
        let mut ticks = 0u32;

        check_limits(&db, &state, &Local::now().format("%Y-%m-%d").to_string(), &mut alerted, true);

        loop {
            thread::sleep(Duration::from_secs(1));

            if state.quit.load(Ordering::Relaxed) {
                flush(&db, &mut usage, &mut contexts, &mut hours, &mut sessions, true);
                state.flushed.store(true, Ordering::Relaxed);
                return;
            }

            let now = Local::now();
            let ts = now.timestamp();
            let day = now.format("%Y-%m-%d").to_string();
            let mut live: Option<LiveSession> = None;

            let label = if state.paused.load(Ordering::Relaxed) {
                "Paused".to_string()
            } else if state.effective_idle_secs() >= state.idle_threshold_secs.load(Ordering::Relaxed) {
                "Idle".to_string()
            } else if let Some(snap) = foreground() {
                let exe = exe_key(&snap.path);
                let key = snap.path.to_lowercase();
                let name = clean_stem(&exe);
                if is_system_exe(&exe) {
                    "-".to_string()
                } else if ignored.contains(&key) || ignored.contains(&exe) {
                    format!("{name} (not tracked)")
                } else {
                    let u = usage.entry((day.clone(), key.clone())).or_insert_with(|| Usage {
                        path: snap.path.clone(),
                        exe: exe.clone(),
                        secs: 0,
                        fullscreen: false,
                    });
                    u.secs += 1;
                    u.fullscreen |= snap.fullscreen;
                    *hours.entry((day.clone(), now.hour())).or_insert(0) += 1;

                    let ctx_title = clean_context_title(&exe, &snap.title);
                    if !ctx_title.is_empty() {
                        *contexts
                            .entry((day.clone(), exe.clone(), snap.path.clone(), ctx_title))
                            .or_insert(0) += 1;
                    }

                    let s = sessions.entry(key.clone()).or_insert_with(|| Sess {
                        path: snap.path.clone(),
                        exe: exe.clone(),
                        day: day.clone(),
                        start: ts,
                        last: ts,
                        active_secs: 0,
                        row: None,
                    });
                    s.last = ts;
                    s.active_secs += 1;
                    if s.active_secs >= MIN_COMMIT_SECS {
                        live = Some(LiveSession { key, start: s.start });
                    }
                    name
                }
            } else {
                "-".to_string()
            };

            if let Ok(mut l) = state.live.lock() {
                *l = live;
            }
            if let Ok(mut cur) = state.current.lock() {
                *cur = label;
            }

            ticks += 1;
            if ticks >= 30 {
                flush(&db, &mut usage, &mut contexts, &mut hours, &mut sessions, false);
                ignored = db.ignored_keys().into_iter().collect();
                check_limits(&db, &state, &day, &mut alerted, false);
                ticks = 0;
                ctx.request_repaint();
            }
        }
    });
}

fn flush(
    db: &Db,
    usage: &mut HashMap<(String, String), Usage>,
    contexts: &mut HashMap<(String, String, String, String), i64>,
    hours: &mut HashMap<(String, u32), i64>,
    sessions: &mut HashMap<String, Sess>,
    force: bool,
) {
    if usage.is_empty() && contexts.is_empty() && hours.is_empty() && sessions.is_empty() {
        return;
    }
    let now = Local::now().timestamp();
    db.begin();
    for ((day, _), u) in usage.drain() {
        if let Ok(id) = db.ensure_app(&u.exe, &u.path) {
            if u.fullscreen && !crate::detect::is_known_app(&u.exe) {
                let _ = db.mark_suggested(id);
            }
            let _ = db.add_usage(&day, id, u.secs);
        }
    }
    for ((day, exe, path, title), secs) in contexts.drain() {
        if let Ok(id) = db.ensure_app(&exe, &path) {
            let _ = db.add_context(&day, id, &title, secs);
        }
    }
    for ((day, hour), secs) in hours.drain() {
        let _ = db.add_hourly(&day, hour, secs);
    }
    for s in sessions.values_mut() {
        if !force && s.active_secs < MIN_COMMIT_SECS {
            continue;
        }
        let Ok(id) = db.ensure_app(&s.exe, &s.path) else {
            continue;
        };
        match s.row {
            None => s.row = db.add_session(id, &s.day, s.start, s.last).ok(),
            Some(rid) => {
                let _ = db.end_session(rid, s.last);
            }
        }
    }
    db.commit();
    sessions.retain(|_, s| now - s.last <= SESSION_GRACE_SECS);
}

fn check_limits(db: &Db, st: &TrackerState, day: &str, alerted: &mut (String, String), silent: bool) {
    let (games, total) = db.day_split(day);
    let popup_on = st.limit_popup.load(Ordering::Relaxed);

    let gl = st.game_limit_secs.load(Ordering::Relaxed) as i64;
    if gl > 0 && games >= gl && alerted.0 != day {
        alerted.0 = day.to_string();
        if popup_on && !silent {
            popup("Game time limit reached", "You've reached your daily game-time limit. Time for a break!");
        }
    }
    let tl = st.total_limit_secs.load(Ordering::Relaxed) as i64;
    if tl > 0 && total >= tl && alerted.1 != day {
        alerted.1 = day.to_string();
        if popup_on && !silent {
            popup("Screen time limit reached", "You've reached your daily screen-time limit. Time to step away!");
        }
    }
}

pub(crate) fn popup(title: &str, body: &str) {
    let (t, b) = (HSTRING::from(title), HSTRING::from(body));
    thread::spawn(move || unsafe {
        MessageBoxW(None, &b, &t, MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST);
    });
}

pub fn kb_mouse_idle_seconds() -> u64 {
    unsafe {
        let mut info: LASTINPUTINFO = std::mem::zeroed();
        info.cbSize = size_of::<LASTINPUTINFO>() as u32;
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0;
        }
        let now = GetTickCount64() as u32;
        (now.wrapping_sub(info.dwTime) / 1000) as u64
    }
}

fn foreground() -> Option<Snapshot> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        if pid == 0 {
            return None;
        }
        let path = process_path(pid)?;
        let mut tbuf = [0u16; 512];
        let tlen = GetWindowTextW(hwnd, &mut tbuf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize])
        } else {
            String::new()
        };
        Some(Snapshot { path, title, fullscreen: is_fullscreen(hwnd) })
    }
}

unsafe fn process_path(pid: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
    let _ = CloseHandle(handle);
    ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

unsafe fn is_fullscreen(hwnd: HWND) -> bool {
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return false;
    }
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return false;
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}