//! Background thread: once per second it asks Windows which window is in front,
//! finds that program's exe, and adds one second to it. Idle time is not counted.
//! Results are written to the database every 30 seconds to keep disk writes low.
//! This thread keeps running even when the window is hidden in the system tray.

use chrono::{Local, Timelike};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, MessageBoxW, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MB_TOPMOST,
};

use crate::db::Db;
use crate::detect::{display_name, exe_key};

/// State shared between the tracker thread, the UI and the tray menu.
pub struct TrackerState {
    pub paused: AtomicBool,
    pub quit: AtomicBool,
    pub idle_threshold_secs: AtomicU64,
    pub game_limit_secs: AtomicU64,  // 0 = no limit
    pub total_limit_secs: AtomicU64, // 0 = no limit
    pub limit_popup: AtomicBool,
    pub current: Mutex<String>,
}

impl TrackerState {
    pub fn new(idle_threshold_secs: u64) -> Self {
        Self {
            paused: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            idle_threshold_secs: AtomicU64::new(idle_threshold_secs),
            game_limit_secs: AtomicU64::new(0),
            total_limit_secs: AtomicU64::new(0),
            limit_popup: AtomicBool::new(true),
            current: Mutex::new(String::from("-")),
        }
    }
}

struct Pending {
    path: String,
    secs: i64,
    fullscreen: bool,
}

struct Snapshot {
    path: String,
    fullscreen: bool,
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

        // Keyed by (day, exe) so a flush right after midnight never mixes two days.
        let mut pending: HashMap<(String, String), Pending> = HashMap::new();
        let mut hours: HashMap<(String, u32), i64> = HashMap::new();
        let mut ignored: HashSet<String> = db.ignored_exes().into_iter().collect();
        let mut alerted = (String::new(), String::new());
        let mut ticks = 0u32;

        // Don't pop up an alert at launch for a limit that was already passed earlier today.
        check_limits(&db, &state, &Local::now().format("%Y-%m-%d").to_string(), &mut alerted, true);

        loop {
            thread::sleep(Duration::from_secs(1));

            if state.quit.load(Ordering::Relaxed) {
                flush(&db, &mut pending, &mut hours);
                std::process::exit(0);
            }

            let now = Local::now();
            let day = now.format("%Y-%m-%d").to_string();

            let label = if state.paused.load(Ordering::Relaxed) {
                "Paused".to_string()
            } else if idle_seconds() >= state.idle_threshold_secs.load(Ordering::Relaxed) {
                "Idle".to_string()
            } else if let Some(snap) = foreground() {
                let exe = exe_key(&snap.path);
                let name = display_name(&snap.path, &exe);
                if ignored.contains(&exe) {
                    format!("{name} (not tracked)")
                } else {
                    let entry = pending.entry((day.clone(), exe)).or_insert_with(|| Pending {
                        path: snap.path.clone(),
                        secs: 0,
                        fullscreen: false,
                    });
                    entry.secs += 1;
                    entry.fullscreen |= snap.fullscreen;
                    *hours.entry((day.clone(), now.hour())).or_insert(0) += 1;
                    name
                }
            } else {
                "-".to_string()
            };

            if let Ok(mut cur) = state.current.lock() {
                *cur = label;
            }

            ticks += 1;
            if ticks >= 30 {
                flush(&db, &mut pending, &mut hours);
                ignored = db.ignored_exes().into_iter().collect();
                check_limits(&db, &state, &day, &mut alerted, false);
                ticks = 0;
                ctx.request_repaint(); // refresh the UI / tray tooltip if it is visible
            }
        }
    });
}

fn flush(db: &Db, pending: &mut HashMap<(String, String), Pending>, hours: &mut HashMap<(String, u32), i64>) {
    if pending.is_empty() && hours.is_empty() {
        return;
    }
    db.begin();
    for ((day, exe), p) in pending.drain() {
        if let Ok(id) = db.ensure_app(&exe, &p.path) {
            if p.fullscreen {
                let _ = db.mark_suggested(id);
            }
            let _ = db.add_usage(&day, id, p.secs);
        }
    }
    for ((day, hour), secs) in hours.drain() {
        let _ = db.add_hourly(&day, hour, secs);
    }
    db.commit();
}

/// Pops up a native Windows message box once per day when a daily limit is passed.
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

fn popup(title: &str, body: &str) {
    let (t, b) = (HSTRING::from(title), HSTRING::from(body));
    // Own thread: the message box blocks until dismissed and must not stall tracking.
    thread::spawn(move || unsafe {
        MessageBoxW(None, &b, &t, MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST);
    });
}

/// Seconds since the last keyboard/mouse input.
pub fn idle_seconds() -> u64 {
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

/// The program in the foreground right now (None for desktop/lock screen/etc).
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
        Some(Snapshot { path, fullscreen: is_fullscreen(hwnd) })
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

/// True when the window covers its whole monitor - the usual sign of a game.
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
