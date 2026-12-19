# Master Prompt v12 — PC Time Tracker Production Polish & Release Gate (Rust + egui 0.29 + Supabase)

## 0. Session Brief
- **Goal:** Deliver a flagship-quality, zero-warning, multi-aspect-ratio polished v2.0.0 release.
- **Verification claim:** compiled | ran | owner-verified | not verified

## 1. Viewport & Aspect-Ratio Matrix
- **Ultrawide (2560x1080):** Cap readable line widths; scale game case cards gracefully without sprawling voids.
- **Standard (1920x1080, 1440x900):** Balanced hero composition, crisp footer rhythm, zero clipped bottom rows.
- **Compact (1280x720, 1024x768):** Wrapping toolbars, scrollable nav above compact footer, dynamic recent chips.
- **Split / Minimum (960x1040, min 720x500):** Zero vertical char wrapping, clamped scrollable modals, bounded composer height, clean narrow chat rails.

## 2. Production UI/UX Rules
1. **No `Layout::bottom_up` around `Frame`/`card_styled`:** Always pin footers using `top_down` layout with a measured push spacer so cards hug their content with zero dead vertical space.
2. **Hero & card composition:** Anchor titles and stats next to artwork (never float a title alone in a wide empty gap); use soft multi-stop/vignette accents instead of hard concentric circles.
3. **Zero premature truncation:** Let `RECENTLY PLAYED` chips and list names expand into available horizontal space before ellipsizing.
4. **WCAG AA >= 4.5:1 everywhere:** Verify contrast on active nav count pills, `Merged (N)` controls, secondary range tabs, and cover-card metadata over wallpapers.
5. **Crisp microcopy & unified controls:** Full-width footer primary button (`Pause`/`Resume`), compact clickable status pill (`Hidden`/`Live`), uniform toolbar heights/radii, `20h ago` (never `Last 20h ago`), and `fmt_hm_nice` (`5h 48m`) everywhere.
6. **One Theme, honest data:** Drive all chrome from `Theme` + `src/ui_kit.rs`; distinguish `LOCAL` vs `SYNCED` totals and `HIDDEN` vs `OFFLINE`.
7. **Safety & Release Gate:** Never hold a `MutexGuard` across RPCs; 0 compiler warnings, all unit tests passing, clean redacted secret scan, backup before DB edits, and release exe smoke test across wide + split-screen before tagging.