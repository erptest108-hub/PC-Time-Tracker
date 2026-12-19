//! Freeze diagnostics.
//! 1. Slow frames: any part of the screen that takes over 150 ms is appended to
//!    %APPDATA%\PCTimeTracker\slow_frames.log with its name.
//! 2. Watchdog: `mark("name")` records which section the screen is drawing. A background thread
//!    checks every half second. If the same section has not finished for 2 seconds, a
//!    "STUCK" line naming it is appended to the same log. That names the exact place of a freeze.
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static CURRENT: Mutex<(&'static str, Option<Instant>)> = Mutex::new(("startup", None));

pub fn log_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PCTimeTracker")
        .join("slow_frames.log")
}

fn append(line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = writeln!(f, "{line}");
    }
}

/// Records the section being drawn now. Cheap: one short lock.
pub fn mark(label: &'static str) {
    if let Ok(mut c) = CURRENT.lock() {
        *c = (label, Some(Instant::now()));
    }
}

/// Logs a section that took over 150 ms.
pub fn slow(label: &str, start: Instant) {
    let ms = start.elapsed().as_millis();
    if ms >= 150 {
        append(&format!("{ms:>6} ms  {label}"));
    }
}

/// Starts the watchdog thread. Call once at startup.
pub fn start_watchdog() {
    let _ = std::thread::Builder::new().name("watchdog".into()).spawn(|| {
        let mut last_label: &str = "";
        let mut last_report: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some((label, Some(since))) = CURRENT.lock().ok().map(|c| *c) else { continue };
            let age = since.elapsed();
            if age < Duration::from_secs(2) {
                continue;
            }
            let due = match last_report {
                None => true,
                Some(t) => t.elapsed() >= Duration::from_secs(2) || label != last_label,
            };
            if due {
                append(&format!("STUCK for {:.1} s in: {}", age.as_secs_f32(), label));
                last_report = Some(Instant::now());
                last_label = label;
            }
        }
    });
}

/// Appends one timestamped line to %APPDATA%\\PCTimeTracker\\diag.log. Used to diagnose the
/// overlay shortcut and launch targets. Never called per frame.
pub fn note(msg: &str) {
    let p = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PCTimeTracker")
        .join("diag.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S"), msg);
    }
}
