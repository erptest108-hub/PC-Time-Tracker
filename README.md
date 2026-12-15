# PC Time Tracker

A small, fast Windows app that tracks how long you use each program.

- **Overview**: total screen time, games vs apps split, last 7 days chart, top activities
- **Games tab**: auto-detects installed games (Steam, Epic, GOG, EA, Xbox) and lets you add others by hand
- **Apps tab**: everything else you use, tracked automatically
- **Ranges**: Today, last 7 days, last 30 days
- **Settings**: pause tracking, idle timeout, erase history
- **Low resource use**: Rust + egui (no browser engine), SQLite storage, redraws only every 2 seconds

---

## Step 1 - Install Rust

1. Go to https://rustup.rs and download `rustup-init.exe`.
2. Run it and press **Enter** to accept the defaults.
3. When it finishes, close and reopen your terminal (PowerShell or Command Prompt).
4. Check it worked:
   ```
   cargo --version
   ```

## Step 2 - Install the C++ build tools (Windows needs this)

Rust uses Microsoft's linker on Windows.

1. Download **Build Tools for Visual Studio** from https://visualstudio.microsoft.com/visual-cpp-build-tools/
2. Run it, tick **Desktop development with C++**, and click Install (about 6 GB; takes a while).

## Step 3 - Put the project in place

Copy the `pc-time-tracker` folder somewhere easy, like `C:\Projects\pc-time-tracker`. It should contain:

```
pc-time-tracker/
  Cargo.toml
  README.md
  src/
    main.rs      <- the UI and app layout
    tracker.rs   <- watches the active window and idle time
    db.rs        <- SQLite storage
    detect.rs    <- game detection and naming
```

## Step 4 - Run it (test mode)

Open PowerShell inside the project folder (in File Explorer: click the address bar, type `powershell`, press Enter) and run:

```
cargo run --release
```

The first build downloads and compiles everything, which takes a few minutes. Later builds are fast. Leave the window open and use your PC normally; the Overview fills in within a minute.

## Step 5 - Build the final .exe

```
cargo build --release
```

Your program is at `target\release\pc-time-tracker.exe`. It's a single file (roughly 5 to 10 MB) and needs no installer. You can copy it anywhere and double-click it.

## Step 6 - Start it automatically with Windows (optional)

1. Press **Win + R**, type `shell:startup`, press Enter.
2. Right-click `pc-time-tracker.exe` in `target\release`, choose **Send to > Desktop (create shortcut)**.
3. Drag that shortcut into the Startup folder you just opened.

Your data is stored in `%APPDATA%\PCTimeTracker\usage.db`. Uninstalling is just deleting the .exe and that folder.

---

## How it works

Once per second the tracker thread asks Windows which window is in front, finds that program's `.exe` file, and adds one second to it. If you haven't touched the keyboard or mouse for longer than your idle setting (default 5 minutes), nothing is counted. Results are saved to the database every 30 seconds to keep disk writes minimal.

**Game detection** looks at where the `.exe` lives:
- `...\steamapps\common\...` (Steam, any drive)
- `...\Epic Games\...` (the Epic launcher itself is excluded)
- `...\GOG Games\...`, `...\GOG Galaxy\Games\...`
- `...\EA Games\...`, `...\XboxGames\...`, `...\Ubisoft Game Launcher\games\...`

If a program runs **fullscreen** and isn't a known game, it's flagged in the Apps tab as "maybe a game?". You can change any category with the dropdown. Your manual choice is remembered and never overwritten by auto-detection.

## Customizing

| What you want | Where to change it |
|---|---|
| Other game folders | `GAME_MARKERS` list in `src/detect.rs` |
| Colours | `GAME_COLOR` and `APP_COLOR` at the top of `src/main.rs` |
| Default idle timeout | `unwrap_or(5)` in `main()` in `src/main.rs` (minutes) |
| Window size | `with_inner_size` in `main()` in `src/main.rs` |
| Save frequency | `ticks >= 30` in `src/tracker.rs` (seconds) |

After any change, run `cargo run --release` again.

## Troubleshooting

- **"link.exe not found" or linker errors**: you skipped Step 2. Install the C++ build tools, then reopen the terminal.
- **Compile errors after updating Rust**: run `cargo update` once, then `cargo build --release`.
- **Some programs show as "-"**: Windows blocks reading the path of a few protected system processes. This is normal.
- **Battle.net, Riot and standalone launchers**: these install games in different places, so auto-detection may miss them. Add the game's `.exe` manually in the Games tab using its full path or just its file name.

---

## Ideas for next features

1. **System tray**: close the window and keep tracking quietly (add the `tray-icon` crate).
2. **Daily limits**: a Windows notification when you pass a set time for games (`notify-rust` crate).
3. **Browser sites**: break down browser time by website using the window title.
4. **Export**: save any range to CSV.
5. **Sessions**: show how many separate times you played each game and for how long.
6. **Weekly report**: compare this week with last week.
7. **Auto-start toggle**: set the Windows startup entry from inside Settings.
8. **Password lock** on the Erase History button.
