---
description: Workspace rules, architecture invariants, and headless visual verification for Yafa.
---

# Yafa Workspace Rules

## Architecture & Crate Boundaries
- **`yafa-core`**: Portable library folder (`YafaFonts/`), `yafa.toml` / `family.toml` / `config.toml` models, SQLite WAL + FTS5 index, OpenType metadata parsing, archive ingest, and startup reconciliation. UI-independent.
- **`yafa-os`**: Platform-specific OS font activation/deactivation, read-only system font discovery, OS Trash / Recycle Bin deletion, safe URL opening, file manager reveal, the choice of the graphics card, and Win32 window helpers. Keep platform `#[cfg(target_os = ...)]` logic here rather than scattering OS glue in `yafa-gui`.
- **`yafa-sources`**: Online font providers, ETag/TTL catalog sync, cross-source deduplication, canonical tags, streaming downloads, and bounded atomic preview disk cache.
- **`yafa-render`**: Off-thread `rustybuzz` + `skrifa` + `zeno` specimen, waterfall, and glyph rasterizer with bounded LRU caches.
- **`yafa-gui`**: Pure-Rust `iced 0.14` desktop app. `crates/yafa-gui/src/state/reducer.rs` (`apply_message`) must stay pure — no filesystem, OS, or network I/O; return `AppEffect`s and execute all side effects in `crates/yafa-gui/src/runtime.rs`.

## Branding vs. Technical Identifiers
- **User-facing text** always capitalizes **Yafa** (never lowercase `yafa`, all-caps `YAFA`, or `studio`). Use **System** (not `OS System`) for built-in OS fonts.
- **Technical identifiers and paths stay lowercase** for backwards compatibility: crate names (`yafa-*`), binary name (`yafa` / `yafa.exe`), `yafa.toml`, OS config/cache paths (`%APPDATA%\yafa`, `%LOCALAPPDATA%\yafa`, `~/.config/yafa`, `~/.cache/yafa`), active font folders (`.../fonts/yafa`), Windows registry markers (`[yafa:...]`), and Linux `application_id = "yafa"`.

## Data Safety & Security Invariants
- **`YafaFonts/` is the strict portable source of truth**; OS cache (`cache.db`, `preview-cache/`) is disposable and must remain safe to delete.
- **Never lose user files on ingest**: delete an incoming source only when every font in it is verifiably imported or an on-disk duplicate; move unimported files to `inbox/_skipped/`.
- **Never overwrite an unreadable `yafa.toml`**: put the library on hold until the user checks again, restores a backup, or resets explicitly.
- **Diff-based state writes**: persist `yafa.toml` edits as before/after diffs (`edits.rs` + `YafaState::apply_edit`) serialized via `LibraryAccess` so concurrent reloads or external sync edits are never clobbered.
- **Respect `FamilyManifest::details_edited`**: automated refreshes, imports, or metadata rediscovery must never overwrite user-edited details.
- **Trash only**: uninstalls and file replacements always move files to OS Trash / Recycle Bin (`yafa_os::move_to_trash`), never permanent delete.
- **Safe external URLs**: every external link must go through `yafa_os::open_web_url` (`http`/`https` only, no shell command interpolation).

## Mandatory Headless UI Verification
- **When:** after layout, styling, widget, or modal changes in `crates/yafa-gui`, render headless snapshots and look at them **before** finishing the build or reporting completion. Skip this for pure logic, refactors, and minor copy-only tweaks.
- **Never hijack the user's desktop**: do not launch visible GUI windows to the foreground, call `SetForegroundWindow`/`HWND_TOPMOST`, or simulate real mouse/keyboard input (`SetCursorPos`, `mouse_event`, `keybd_event`) on the user's session. Render only with the off-screen `tiny-skia` harness (`crates/yafa-gui/tests/ui_snapshots.rs`).
- **Run only what is affected:** each `snapshots_of_…` test draws one group of scenes, and the harness filters by test name (not by single scene):
  `cargo test -p yafa-gui --test ui_snapshots -- --ignored snapshots_of_selections snapshots_of_the_settings`
  To find the right test, search the file for the name of the PNG or the message you changed. Run all of them only for changes to shared widgets or the theme.
- **Look at few pictures:** inspect only the directly affected PNGs in `target/ui-snapshots/`, typically 2–5 scenes across dark/light and the minimum window size (`900×600`) where relevant. Never sweep through unrelated snapshots.
- **Keep them cheap:** read PNGs with `MediaResolution: "medium"`. Use `"high"` only where fine pixel detail matters (borders, icons, font rendering).

## Startup on Windows
- The window opens hidden and appears with its first picture (`crates/yafa-gui/src/startup.rs`). Never set `maximized` or `visible` in the window settings there: winit would show an empty frame.
- `choose_graphics_card` makes Yafa draw with the graphics card that runs the main display. Asking all cards wakes up a sleeping second one, which takes about two seconds. Keep slow work out of `main` and `YafaApp::boot`.

## `iced 0.14` Layout & Widget Invariants
- Calling `.center_x(Length::Fill)` or `.center_y(Length::Fill)` on a `container` **overwrites** any preceding `.width(Length::Fixed(...))` or `.height(Length::Fixed(...))`. Pass the fixed `Length` directly to `.center_x(Length::Fixed(...))` / `.center_y(Length::Fixed(...))`, or use `.align_x` / `.align_y`.
- Keep floating modals inside the permanent root `stack!` wrapped in `opaque(...)` so background input is blocked without resetting `scrollable` positions.
- Keep optional banners/bars isolated in keyed or dedicated containers (and use `VirtualColumn` for the virtualized grid) so conditional elements never reset scroll offset or widget state.

## Quality & Repo Hygiene Gates
- Before finishing any task, run and pass:
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - Headless UI snapshots + PNG inspection for visual changes, as described above
- When touching OS or `#[cfg(...)]` code, ensure both Windows and Linux paths stay clean and warning-free.
- Keep the Git repository clean and professional: do not commit temporary audit reports, milestone logs, or scratch files.
