# Master Prompt v11 — PC Time Tracker Responsive, Visual & Release Audit (Rust + egui 0.29 + Supabase)

## 0. Session Brief
- **Goal:** Ship a zero-warning, multi-aspect-ratio polished v2.0.0 release.
- **Verification claim:** compiled | ran | owner-verified | not verified

## 1. Viewport & Aspect-Ratio Matrix
- **Ultrawide (2560x1080):** Cap max readable widths so cards/timelines never sprawl.
- **Standard (1920x1080, 1440x900):** Crisp multi-column balance, zero bottom clipping.
- **Compact (1280x720, 1024x768):** Wrapping toolbars, scrollable nav, clean grid column scaling.
- **Split / Minimum (960x1040, min 820x560):** Zero single-char vertical wrapping, clamped scrollable modals, single-pane fallback for Chat/Friends inspectors below width threshold.

## 2. Non-Negotiable Architecture Rules
1. **No fragile `horizontal` + `right_to_left` squeezing:** Multi-control toolbars, sub-tab strips, and banners must use `horizontal_wrapped` with consistent spacing; reset `item_spacing` inside every child container.
2. **Never leak `Layout::bottom_up` into cards:** Always force `Layout::top_down` inside cards rendered in bottom-up containers and wrap nav lists in `ScrollArea::vertical()`.
3. **Viewport-safe bounds everywhere:** Clamp modal widths to `screen_rect().width() - 32.0`, scroll modal bodies inside `screen_rect().height() - 130.0`, bound multi-line composer height, and enforce `with_min_inner_size` in `main.rs`.
4. **One Theme, zero hardcoded clashing colors:** No raw `BLURPLE`, navy constants, or `#000000` boxes; drive all surfaces, pills, banners, and bars from `Theme` + `src/ui_kit.rs` (WCAG AA >= 4.5:1).
5. **Honest labels & unified durations:** Use `fmt_hm_nice` (`5h 48m`) everywhere; clearly distinguish `LOCAL` vs `SYNCED` totals and `HIDDEN` (privacy off) vs `OFFLINE` (away).
6. **Thread, cache & secret safety:** Never hold a `MutexGuard` across RPCs; keep per-conversation cache + generation counters + optimistic retry; zero secrets committed or printed.
7. **Release Gate:** 0 compiler warnings, all unit tests passing, secret scan clean, release exe smoke-tested across 16:9 + 4:3 + split-screen before tagging.