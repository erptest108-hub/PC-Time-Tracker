# Changelog

## 1.0.0
### Added
- System tray: close the window and tracking continues; tray menu (Open / Pause / Quit), left-click to open, live tooltip.
- Start with Windows (optionally hidden in the tray) toggle in Settings; single-instance protection.
- History page: month calendar heatmap, per-day breakdown, month stats, one-year heatmap. History is kept forever.
- Ranges: Today, 7 / 30 / 90 days, 1 year, All time, with "vs previous period" trend.
- Insights page: streaks, record day, weekday averages, busiest hours, most used.
- Games/Apps: native file browser (multi-select), drag & drop .exe, search, sort, rename, stop-tracking, delete.
- Appearance: 12 presets (Fiery, Bubblegum, Badass, Cyberpunk, ...), every colour editable, roundness, text size, compact mode, random theme.
- Daily limits for games / total with a pop-up warning; export CSV; database backup; ignore list.
- GitHub Actions workflow that builds and publishes the .exe.
### Changed
- Redesigned UI (sidebar navigation, cards, painted charts with tooltips, donut chart).
- Usage is keyed by (day, program) so a flush after midnight can't mix days.
- Slimmer dependency set (no accessibility/wayland/x11 code compiled).

## 0.1.0
- First version: overview, games, apps, settings.
