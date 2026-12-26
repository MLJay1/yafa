---
name: verify-ui-headless
description: >-
  Renders headless off-screen UI screenshots of yafa-gui using iced's tiny-skia
  software renderer and inspects them visually. Use after any change to yafa-gui
  layout, styling, modals, or views.
---

# Headless UI Visual Verification (`yafa-gui`)

Verify `yafa-gui` visual changes completely off-screen without opening OS windows or disturbing the user's desktop.

## Steps

1. **Ensure the modified view or modal is covered** in `crates/yafa-gui/tests/ui_snapshots.rs`.
   - If you added a new view, filter bar, modal, or layout mode, add a `capture_state_png(...)` call for it before running.
2. **Run clippy** (sandboxed):
   `cargo clippy --workspace --all-targets -- -D warnings`
3. **Generate headless screenshots**:
   `cargo test -p yafa-gui --test ui_snapshots -- --ignored --nocapture`
   *(On Windows, if MSVC `link.exe` is outside the sandbox, run the test/link step with `BypassSandbox: true`; the renderer itself opens zero windows and never touches the desktop.)*
4. **Visually inspect every rendered PNG** in `target/ui-snapshots/` using `read_file` with `ImageOptions.MediaResolution: "high"` (or `"medium"`):
   - Check toolbar/row heights, alignment, text clipping/truncation, modal bounds, and specimen rendering.
   - Fix any visual defects and re-run steps 2–4 until every screenshot is clean.
