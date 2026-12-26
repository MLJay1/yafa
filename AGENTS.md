---
description: Workspace rules for yafa GUI development and headless visual verification.
---

# yafa Workspace Rules

## Mandatory Headless UI Verification
- Whenever UI code in `crates/yafa-gui` is modified, visually verify the rendered UI with screenshots **before** finishing the build or reporting completion.
- **Never hijack the user's desktop**: do not launch visible GUI windows to the foreground, call `SetForegroundWindow`/`HWND_TOPMOST`, or simulate real mouse/keyboard input (`SetCursorPos`, `mouse_event`, `keybd_event`) on the user's session.
- Always render UI screenshots **headlessly / off-screen** using the `tiny-skia` snapshot harness (`crates/yafa-gui/tests/ui_snapshots.rs`) and inspect every generated PNG with `read_file`.

## `iced 0.14` Layout Invariant
- Calling `.center_x(Length::Fill)` or `.center_y(Length::Fill)` on a `container` **overwrites** any preceding `.width(Length::Fixed(...))` or `.height(Length::Fixed(...))`. Pass the fixed `Length` directly to `.center_x(Length::Fixed(...))` / `.center_y(Length::Fixed(...))`, or use `.align_x` / `.align_y`.
