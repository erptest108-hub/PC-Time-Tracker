# Changelog

## 1.1.1
### Fixed
- Unit test for game/app split corrected (a name-only program is an app until it is marked as a game).
- Settings no longer shows the full data folder path (the Open data folder button still works).
- Compiler warnings removed (explicit f32 literals, egui ComboBox id API).

## 1.1.0
### Added
- Game library page: cover tiles (grid) or rows (list), search, favourites, filters
  (All, Favourites, Running, Not played), and sorting (last played, most played, name, sessions).
- Play button: starts a game straight from its folder.
- Live "Running" timer on the game that is in the foreground.
- Session tracking: every continuous run of a program is stored, with session count, longest session,
  and last played. Recent sessions list on the Overview.
- Better game names: Wuthering Waves, Genshin Impact, Honkai: Star Rail, Valorant and others, plus
  Unreal "Client-Win64-Shipping" builds named from their install folder. New programs also read their
  Windows ProductName.
- Unreal shipping builds are detected as games even when unknown.
- Apps page: Windows shell processes hidden (toggle to show), "Move them to Games" for fullscreen apps.
- Keyboard-free, one-click move between Games and Apps from any row.

### Changed
- Programs are identified by full path, so two different games with the same exe name no longer clash.
- Existing usage.db is upgraded automatically (table rebuild) and names are recalculated once.
- The UI redraws every second so timers stay live.

## 1.0.0
- System tray: closing the window keeps tracking; tray menu (Open, Pause, Quit).
- Start with Windows (optionally hidden in the tray); single-instance protection.
- History page: month calendar heatmap, per-day breakdown, one-year heatmap. History kept forever.
- Ranges: Today, 7/30/90 days, 1 year, All time, with "vs previous period" trend.
- Insights: streaks, record day, weekday averages, busiest hours, most used.
- Games and Apps: browse for .exe (multi-select), drag and drop, search, sort, rename, stop tracking, delete.
- 12 themes plus full colour, roundness, text size, and compact customisation; "Surprise me".
- Daily limits for games and total screen time with a pop-up warning; CSV export; database backup.
- GitHub Actions workflow that builds and publishes the .exe.

## 0.1.0
- First version: overview, games, apps, settings.
