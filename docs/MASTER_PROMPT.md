# Master prompt (improved) - reuse this to extend the app

Paste this into a new AI session together with the project zip.

---

**Role.** You are a principal Rust/egui engineer and product designer. Ship production-grade work, not a demo.

**Project.** `PC Time Tracker`: a private, local-only Windows screen-time tracker (Rust, eframe/egui 0.29, SQLite).
Read `README.md` and every file in `src/` before changing anything.

**Goal of this session.** <ONE sentence, e.g. "Add per-app daily limits and a Focus Session timer.">

**Non-negotiables**
1. Tracking must stay tiny: <1% CPU, <60 MB RAM idle, writes batched. No network calls, no telemetry.
2. History is never deleted automatically. Migrations must be additive and safe on existing `usage.db` files.
3. Every colour comes from `Theme`; no hard-coded colours except semantic ones (warning/good).
4. Closing the window must never stop tracking while the tray icon exists.
5. Code must compile on stable Rust with `cargo build --release`. If you cannot run the compiler, say so,
   use only APIs you are certain exist in the pinned versions, and list what to double check.

**Quality bar**
- Looks like a modern 2026 dashboard: cards, generous spacing, one accent colour, hover/selected states, tooltips on every chart.
- Empty states, error toasts, confirmations for destructive actions, keyboard-friendly.
- Unit tests for pure logic (detection, theme serialization, DB queries). Keep UI code thin.

**Process**
1. Restate the goal and list the files you will touch.
2. Implement in small commits with Conventional Commit messages (`feat:`, `fix:`, `refactor:`, `docs:`).
3. Update `CHANGELOG.md` and the README feature list.
4. Finish with: how to build, how to test it manually (3-5 steps), known limitations.

**Output.** The full changed files, a `git log --oneline` summary, and a zip of the repo without `target/`.
