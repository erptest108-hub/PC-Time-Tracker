# Changelog

## 1.7.0
### Fixed
- Tabs (Games, Apps and others) froze when opened. Chameleon colours decoded every cover on the UI
  thread, every frame, and failed decodes were retried every frame. Colours are now computed in the
  background, cached, and failures are retried after 5 seconds.
- Scanning Steam and Epic installs froze the window while it searched. It runs in the background now.
- Choosing a cover picture or a wallpaper froze the window while the picture was resized. Both run in the background now.
- Finding a launcher froze the window while it searched folders. It runs in the background now.
- Release builds used a size-optimised setting that made image decoding several times slower. Speed is optimised now.
### Added
- Slow-frame log: any part of the screen that takes over 150 ms is written to
  %APPDATA%\PCTimeTracker\slow_frames.log, naming the part. Send this file with a freeze report.

## 1.6.0
## 1.5.0
### Added
- Overlay pill: a small always-on-top pill with a daily-goal ring, the running game and its live timer.
  Double-click it to open the full panel. Drag it anywhere, and close it with ×.
- The shortcut opens either the full panel or the pill (choose in the Overlay tab).
- "Left off" note per game, shown in the full overlay while the game runs.
- Status tag per game (Playing, Backlog, On hold, Completed, Endless, Dropped), shown on the poster.
- Reminders: 20-20-20 eye breaks (quiet), a bedtime nudge once a day, and a daily goal.
- Smooth hover animation on posters.
### Fixed
- The pill reads "Nothing running" correctly when no game is live, instead of a blank line.
- Removed a leftover placeholder line from the overlay settings.

## 1.4.0
### Added
- Overlay: a small always-on-top window, shown or hidden with a global shortcut (Ctrl+Shift+O by default).
  It works while a game has focus. It shows the running game with a live timer, today's totals,
  a 7-day strip, the games limit, and Pause and Open buttons. Drag it by its title.
- Overlay tab: choose the shortcut (five presets, with a warning if another program uses it),
  the corner, and which pieces to show.
- Open the overlay automatically when a game starts (off by default, so it never surprises you).
- Break reminders: after a set number of minutes in one session, a Windows alert sounds and the overlay opens.
- Settings are saved, so the overlay keeps your choices after a restart.

## 1.3.0
### Added
- Gamer FX panel (Appearance): Arcade, Hype, Clean and Minimal looks; accent glow, poster width,
  spacing, animations, time stats on posters, background picture with darkening.
- Cover sources: SteamGridDB API key (free account) so games outside Steam, such as Wuthering Waves
  from the Kuro launcher, can get a poster. Steam is tried first.
- "Name to search for the cover" box on the hero panel, to correct a wrong match.
- Steam matches that are clearly a different game are refused instead of saved.
- Three more gamer themes: Valorant Red, Cyber Mint, Synthwave.
- "Refresh names from Windows" on the Apps page (names you typed are never changed).
### Fixed
- Poster cards: Play and the menu now sit in a footer under the poster instead of over the artwork.
- The tracker no longer tracks itself (including downloaded copies named "pc-time-tracker (4).exe").
- Build folders named "target", "release", "debug", "out", "dist", "app" are no longer used as program names.
- Browsers, chat and media apps (Chrome, Brave, Discord, Spotify, etc.) are not flagged as possible games.
- Symbols that rendered as boxes (⋮, ＋, ▦, ☰) replaced with text or drawn shapes.

## 1.2.0
### Added
- Gamer shelf: portrait poster cards with a dark info band, LIVE badge with a pulse, hover and selected borders.
- Now-playing banner with a large monospace session timer.
- Hero panel for the selected game: art, stats, rename, cover actions, favourite, move, stop tracking, delete (with confirmation).
- Custom covers: "Set cover…" picks any PNG, JPG, WEBP or BMP and stores a copy in your data folder.
- "Find cover online": looks the game up in the Steam store and saves its poster (only when you click it).
- App icons: each program's own icon is extracted from its .exe in the background.
- Rename programs: double-click a name, press ✎, or use the hero panel / ⋮ menu.
- Themes "Neon Arcade" (new default for new installs) and "Ember Lobby".
### Fixed
- Game cards no longer spill sideways off the window: each card stacks top-to-bottom and the column count follows the window width.
- Deleting a game now asks for confirmation.

## 1.1.1
- Unit test corrected, compiler warnings removed, Settings no longer shows the data folder path.

## 1.1.0
- Game library, sessions, favourites, friendly names (Wuthering Waves etc.), Apps page without shell noise.

## 1.0.0
- System tray, full history calendar, insights, themes, daily limits, CSV export, backups.

## 0.1.0
- First version.
