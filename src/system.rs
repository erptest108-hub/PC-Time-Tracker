//! Windows-specific glue: system tray, single instance, autostart, window show/hide, app icon.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::tracker::TrackerState;

pub const WINDOW_TITLE: &str = "PC Time Tracker";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "PCTimeTracker";

/// Returns false if another copy of the app is already running.
pub fn acquire_single_instance() -> bool {
    unsafe {
        let handle = CreateMutexW(None, true, w!("Local\\PCTimeTracker.SingleInstance"));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        // Keep the mutex alive for the whole process lifetime.
        std::mem::forget(handle);
        !already
    }
}

pub fn show_main_window() {
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), w!("PC Time Tracker")) {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
    }
}

pub fn hide_main_window() {
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), w!("PC Time Tracker")) {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

pub fn autostart_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

pub fn set_autostart(on: bool, minimized: bool) -> std::io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        let exe = std::env::current_exe()?;
        let mut cmd = format!("\"{}\"", exe.display());
        if minimized {
            cmd.push_str(" --minimized");
        }
        key.set_value(RUN_VALUE, &cmd.as_str())
    } else {
        match key.delete_value(RUN_VALUE) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

pub fn open_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

/// A small clock-face icon drawn in code, so no image files are needed.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let c = size as f32 / 2.0;
    let r = c - 1.0;
    let hand = (size as f32 / 14.0).max(1.0);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt();
            if d > r + 0.5 {
                continue;
            }
            let t = (x + y) as f32 / (2.0 * size as f32);
            let mut col = [
                124.0 + (45.0 - 124.0) * t,
                92.0 + (212.0 - 92.0) * t,
                255.0 + (191.0 - 255.0) * t,
            ];
            if d < r * 0.74 {
                col = [20.0, 22.0, 34.0];
            }
            let up = dx.abs() < hand && dy <= 0.0 && dy >= -r * 0.55;
            let right = dy.abs() < hand && dx >= 0.0 && dx <= r * 0.4;
            if up || right {
                col = [255.0, 255.0, 255.0];
            }
            let i = ((y * size + x) * 4) as usize;
            px[i] = col[0] as u8;
            px[i + 1] = col[1] as u8;
            px[i + 2] = col[2] as u8;
            px[i + 3] = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    px
}

/// The tray icon plus the one menu item the UI needs to relabel.
pub struct Tray {
    icon: TrayIcon,
    pause_item: MenuItem,
    last_paused: bool,
    last_tip: String,
}

impl Tray {
    /// Keep the menu text and hover tooltip in sync (cheap; only touches Windows when changed).
    pub fn sync(&mut self, paused: bool, tooltip: &str) {
        if paused != self.last_paused {
            self.pause_item.set_text(if paused { "Resume tracking" } else { "Pause tracking" });
            self.last_paused = paused;
        }
        if tooltip != self.last_tip {
            let _ = self.icon.set_tooltip(Some(tooltip));
            self.last_tip = tooltip.to_string();
        }
    }
}

/// Must be called on the main (UI) thread after the event loop has started.
pub fn create_tray(state: Arc<TrackerState>) -> Option<Tray> {
    let menu = Menu::new();
    let open = MenuItem::new("Open PC Time Tracker", true, None);
    let pause = MenuItem::new("Pause tracking", true, None);
    let quit = MenuItem::new("Quit (stops tracking)", true, None);
    menu.append_items(&[&open, &pause, &PredefinedMenuItem::separator(), &quit]).ok()?;

    let icon = Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("PC Time Tracker")
        .with_icon(icon)
        .build()
        .ok()?;

    let (open_id, pause_id, quit_id) = (open.id().clone(), pause.id().clone(), quit.id().clone());
    let st = state.clone();
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        if ev.id == open_id {
            show_main_window();
        } else if ev.id == pause_id {
            let now = st.paused.load(Ordering::Relaxed);
            st.paused.store(!now, Ordering::Relaxed);
        } else if ev.id == quit_id {
            st.quit.store(true, Ordering::Relaxed); // tracker flushes, then exits the process
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(4));
                std::process::exit(0); // fallback if the tracker thread is gone
            });
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
            show_main_window();
        }
    }));

    Some(Tray { icon: tray, pause_item: pause, last_paused: false, last_tip: String::new() })
}
