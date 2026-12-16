# PC Time Tracker 1.2

A fast, private Windows app that tracks how long you use each program and game. Rust + egui + SQLite.
Everything stays on your PC: no account, no network, no telemetry.

## What it does
- **Games library**: cover tiles or a list, favourites, search, filters (All / Favourites / Running /
  Not played), sort by last played, most played, name, or sessions. Each game shows total time,
  sessions, longest session, and last played.
- **Play** starts a game from its folder. While a game is in the foreground, a **Running** timer counts up.
- **Friendly names**: "Client-Win64-Shipping.exe" shows as **Wuthering Waves**. Unknown Unreal games are
  named from their install folder. Rename anything from the ⋮ menu.
- **Apps**: everything else you use, without Windows shell noise. Fullscreen programs are flagged as
  possible games.
- **Overview**: totals, trend vs previous period, daily chart, games-vs-apps donut, recent sessions.
- **History**: a month calendar coloured by usage, click any day; one-year heatmap; history kept forever.
- **Insights**: streaks, record day, weekday averages, busiest hours.
- **System tray**: closing the window keeps tracking. Start with Windows (hidden in the tray if you like).
- **12 themes + full customisation** (colours, roundness, text size, compact mode, "Surprise me").
- **Daily limits** with a pop-up, CSV export, database backup, ignore list.

## Build it (Windows)
1. Install Rust (https://rustup.rs) and the **Build Tools for Visual Studio** (tick *Desktop development with C++*).
2. In the project folder:
   ```
   cargo test --release     # unit tests
   cargo run --release      # run it
   cargo build --release    # final exe: target\release\pc-time-tracker.exe
   ```
3. No toolchain? Push the repo to GitHub: the included workflow builds the .exe and attaches it to tagged releases.

Data lives in `%APPDATA%\PCTimeTracker\usage.db`. Uninstall = delete the exe and that folder.

## Upgrading from 1.0
Your database is upgraded automatically the first time 1.1 starts (the apps table is rebuilt; no history
is lost). Back up first if you want a safety copy: Settings > Back up database.

## Known limits
- Games started by their exe directly (Steam, Epic) may skip the launcher's DRM checks; use the
  launcher for those if it complains.
- UWP apps (Settings, Calculator, Store) appear under ApplicationFrameHost and are not split out.
- Only `.exe` files can be added, not `.lnk` shortcuts.
- Covers: your own picture, or "Find cover online" (Steam first, then SteamGridDB if you add a free key; only when you click it). Without a cover, each game gets a generated poster.
- Program icons are read from each .exe. Overlay mode is the next milestone (see docs/MASTER_PROMPT.md, roadmap).
- The first time a brand-new program is seen, its name is looked up with PowerShell (about 1 s).

## Git workflow
```
git log --oneline          # history of how the app was built
git tag                    # v1.0.0, v1.1.0
git checkout -b feature/x  # work on a branch
git commit -m "feat: ..."  # Conventional Commits
```
To extend the app with an AI assistant, use `docs/MASTER_PROMPT.md` (v2).

## Project layout
```
src/main.rs      startup, single instance, tray wiring
src/app.rs       shell: sidebar, Overview, History, Insights, Appearance, Settings
src/library.rs   Games library and Apps page
src/widgets.rs   cards, charts, donut, bars
src/theme.rs     presets and theme engine
src/tracker.rs   background thread: foreground app, sessions, limits
src/db.rs        SQLite: apps, usage, hourly, sessions, settings, migrations
src/detect.rs    naming and game detection
src/system.rs    tray, autostart, window show/hide, icon
```
