#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! PC Time Tracker - private, themeable screen-time and game tracking for Windows.
//! Tracks in the background (system tray) and keeps your full history forever.

mod app;
mod db;
mod detect;
mod library;
mod fx;
mod overlay;
mod perf;
mod online;
mod social;
mod ui_kit;
mod chat;
mod media;
mod system;
mod theme;
mod tracker;
mod widgets;

use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

use app::{App, Cfg};
use db::Db;
use theme::Theme;
use tracker::TrackerState;

fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PCTimeTracker")
}

fn main() -> eframe::Result {
    crate::perf::start_watchdog();
    // Only one copy may run; a second launch just brings the first one to the front.
    if !system::acquire_single_instance() {
        system::show_main_window();
        return Ok(());
    }

    let data_dir = data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let db_path = data_dir.join("usage.db");

    let db = Db::open(&db_path).expect("could not open the database");
    let cfg = Cfg::load(&db);
    let theme = db
        .get_setting("theme")
        .and_then(|s| Theme::deserialize(&s))
        .unwrap_or_else(Theme::default_theme);

    let state = Arc::new(TrackerState::new(cfg.idle_minutes * 60));
    cfg.push_to_tracker(&state);

    // Windows startup launches us with --minimized so we go straight to the tray.
    let start_hidden = std::env::args().any(|a| a == "--minimized");

    let icon = egui::IconData { rgba: system::icon_rgba(64), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(system::WINDOW_TITLE)
            .with_inner_size([1180.0, 800.0])
            .with_min_inner_size([720.0, 500.0])
            .with_icon(Arc::new(icon))
            .with_visible(!start_hidden),
        ..Default::default()
    };

    eframe::run_native(
        system::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            theme.apply(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            overlay::start(&db, cc.egui_ctx.clone());
            online::start(cc.egui_ctx.clone());
            tracker::spawn(db_path, state.clone(), cc.egui_ctx.clone());
            let tray = system::create_tray(state.clone());
            if tray.is_none() && start_hidden {
                system::show_main_window(); // no tray = no way to reopen, so don't hide
            }
            Ok(Box::new(App::new(db, state, data_dir, theme, cfg, tray)))
        }),
    )
}
