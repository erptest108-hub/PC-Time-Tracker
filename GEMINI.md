# PC Time Tracker (v1.5.1) — Project Context

- **Stack:** Rust + `eframe` / `egui` 0.29.1 + `rusqlite` + Win32 APIs (`windows` crate).
- **Data Storage:** User SQLite database (`usage.db`) and compressed media (`media/cover_<id>.jpg`, `media/icon_<id>.png`) live in `%APPDATA%\pc-time-tracker` (never inside the repo).
- **Key Modules:**
  - `src/main.rs`: Entry point, single-instance guard, `ViewportBuilder` with custom 64x64 RGBA window/taskbar icon (`media::window_icon()`).
  - `src/app.rs`: Main `App` state, Discord-inspired sidebar with Rich Presence status card, `Ctrl+K` Quick Switcher, and tab router.
  - `src/fx.rs`: Discord Nitro-style gradient backdrops, user profile/status settings, card surface modes (`Solid`, `Glass`, `Minimal`), poster aspect ratios (`2:3`, `1:1`, `16:9`), density (`Compact`, `Cozy`, `Spacious`), and corner rounding.
  - `src/media.rs`: Magic-byte JPEG compression (`image::load_from_memory` -> `<=600x900` JPEG), `.exe` icon extraction, dominant cover color extraction, and multi-source online cover search (SteamGridDB + Steam Store CDN + iTunes).
  - `src/library.rs`: Games & Apps views, poster grid with smooth gradient scrims, Art-Rich Collector Shelf, interactive Online Artwork Gallery modal, and Hero showcase.
  - `src/overlay.rs`: Click-through Win32 `SetWindowRgn` rounded overlay (`Ctrl+Shift+O`) with Ambient Pill & Tactical HUD Drawer.
  - `src/tracker.rs` & `src/db.rs`: Foreground window tracker (3s commit threshold) and SQLite persistence with `optimize_storage()` (`VACUUM` + WAL truncate).