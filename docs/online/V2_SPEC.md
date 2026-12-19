# PC Time Tracker v2.0.0 — Master Build Prompt & Spec

## Goal
Upgrade PC Time Tracker from a private screen-time tracker with basic friends into a cohesive, Discord-inspired social companion ready for a clean GitHub v2.0.0 release—without sacrificing privacy-first defaults or readability over wallpapers.

## Core UX Fixes
1. **Unmistakable Sharing Status Indicator (Single Source of Truth)**
   - Replace conflicting `PRIVATE` + green `Visible` buttons with ONE live indicator pill + expandable checklist:
     - `OFF · PRIVATE` (red/muted): Nobody can see online status, game name, or history.
     - `OFF · INVISIBLE` (grey): Appears offline to everyone while still tracking locally.
     - `OFF · PAUSED` (amber): Sharing temporarily paused on this PC.
     - `ON · FRIENDS` (blue): Shows exactly which items are shared (Presence / Game / Screen Time / Streak).
     - `ON · PUBLIC` (green): Visible to Discover + Friends with active toggles shown cleanly.
2. **Non-Overlapping Discord 2-Row Header**
   - Row 1: Navigation tabs (`Friends`, `Chat`, `Leaderboard`, `Discover`, `Requests (N)`, `Privacy`, `Notes`, `Blocked`).
   - Row 2: Global Sharing Status chip + quick switcher (`Private` / `Friends` / `Public` / `Invisible` / `Pause`) + `Sync 30d` / `Refresh`. Zero `right_to_left` collisions at 900px min width.
3. **Clean Roster & Inspector**
   - Fix `LOCKED` badge sizing/contrast on offline rows.
   - Add `Message` button on friend rows and inspector to jump straight into a 1:1 DM.
   - Keep persistent right-hand inspector with KPIs, 7d/30d stacked chart, daily rows, custom status, and private friend note.

## New v2.0.0 Social Features
4. **Direct Messages & Group Chats (`src/chat.rs` + Schema v3)**
   - 1:1 DMs with accepted friends (block-enforced via RLS + RPCs).
   - Group chats: create named group with accent color, invite accepted friends, rename group, leave group, owner/member roles.
   - Messages: send/receive, edit own, delete own, reply-to quote, emoji reactions (`👍`, `🔥`, `🎮`, `😂`, `❤️`), unread counters per conversation & sidebar badge.
   - Rich "Share Stats Card" button to drop Today's total / Top Game snapshot right into a DM or group chat.
   - Clean smart polling (3s when chat open, 20s in background) with instant optimistic UI feedback.
5. **Friends Leaderboard & Comparison**
   - Today & 7-day ranked table (Total / Games / Apps / Streak) strictly showing opted-in friends + yourself.
   - Highlight active shared game (`ALSO PLAYING`) and quick compare delta (`+1h 12m vs @friend`).
6. **Whole-App Polish & Release Hygiene**
   - Replace static `Player One` sidebar footer with live signed-in avatar, `@username`, live sharing dot, and quick click-to-Privacy.
   - Add crisp vector icons for `Friends` and `Chat` in `src/widgets.rs`.
   - Bump `Cargo.toml` to `2.0.0`, verify secret-free `.gitignore`, update `README.md` / `CHANGELOG.md`, run `cargo test` + `cargo build --release`, and push git tag `v2.0.0`.