# PC Time Tracker 1.0

A fast, private, themeable screen-time tracker for Windows. Rust + egui + SQLite. Everything stays on your PC.

## Features
- **Runs quietly in the system tray.** Closing the window keeps tracking. Tray menu: Open, Pause/Resume, Quit.
- **Start with Windows** (hidden in the tray if you like) - one checkbox in Settings.
- **Full history forever.** The **History** page has a month calendar (colour = how much you used the PC), click any day for its breakdown, plus a one-year heatmap and a "jump to first day" button.
- **Overview** with ranges Today / 7 / 30 / 90 days / 1 year / All time, trend vs the previous period, games-vs-apps donut, daily chart.
- **Insights**: streaks, record day, average by weekday, busiest hours of the day.
- **Games & Apps**: auto-detects Steam, Epic, GOG, EA, Xbox, Riot, Rockstar. **Browse for an .exe** with the normal Windows file picker (multi-select), or **drag & drop** it onto the window. Search, sort, rename, stop tracking, delete.
- **12 themes + full customization**: Midnight, Fiery, Bubblegum (girly), Badass, Ocean, Forest, Sunset, Cyberpunk, Lavender, Daylight, Mono, Gold. Every colour is editable, plus corner roundness, text size, compact mode, and a "Surprise me" generator.
- **Daily limits** for games and total screen time with a pop-up warning.
- **Export to CSV**, **backup the database**, ignore list, idle detection.

## Build it (Windows)
1. Install Rust from https://rustup.rs and the **Build Tools for Visual Studio** (tick *Desktop development with C++*).
2. In the project folder:
   ```
   cargo run --release      # try it
   cargo build --release    # final exe: target\release\pc-time-tracker.exe
   ```
   The `.exe` is one file (about 6 to 12 MB). Copy it anywhere.
3. **No toolchain?** Push this repo to GitHub: the included workflow (`.github/workflows/build.yml`) builds the `.exe` for you. Download it from the Actions run, or tag a release (`git tag v1.0.1 && git push --tags`) and it is attached to the Release page automatically.

Data lives in `%APPDATA%\PCTimeTracker\usage.db`. Uninstall = delete the exe and that folder.

## "Why is my project folder 500 MB?"
That is normal for Rust. The `target\` folder holds compiler caches (debug + release builds of every dependency). The finished `.exe` is only a few MB. Reclaim the space any time with `cargo clean`. Never commit `target\` (it is in `.gitignore`).

## Git workflow
```
git log --oneline          # history of how the app was built
git checkout -b feature/x  # work on a branch
git commit -m "feat: ..."  # Conventional Commits
git tag v1.0.1             # release
```
Versions follow SemVer; see `CHANGELOG.md`. To extend the app with an AI assistant, use `docs/MASTER_PROMPT.md`.

## Project layout
```
src/main.rs      startup, single instance, tray wiring
src/app.rs       state, sidebar, every page
src/widgets.rs   cards, charts, donut, bars
src/theme.rs     12 presets + theme engine
src/tracker.rs   background thread (active window, idle, limits)
src/db.rs        SQLite (history, hourly stats, settings)
src/system.rs    tray, autostart, window show/hide, icon
src/detect.rs    game detection
```

## Notes & limits
- Tray tooltip and the in-app numbers refresh while the window is open or when the tracker wakes the UI (about every 30 s).
- Only `.exe` files can be added (not `.lnk` shortcuts). Use the game's real exe.
- A few protected system processes can't be read by Windows and show as "-".

## Troubleshooting
- **linker `link.exe` not found**: install the C++ build tools, reopen the terminal.
- **Compile error**: copy the full message into your AI chat with `docs/MASTER_PROMPT.md`; it is usually a one-line fix.
- **Window "disappeared"**: it is in the tray (bottom-right, maybe under the ^ arrow). Click the icon, or launch the exe again.
