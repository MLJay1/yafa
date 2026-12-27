//! Checks where the window may be placed.

/// Whether a window with this position and width can be grabbed at its title bar. After a
/// monitor was unplugged, a remembered position may be on none of the remaining ones.
#[cfg(target_os = "windows")]
pub fn is_on_a_screen(x: i32, y: i32, width: u32) -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};

    /// A title bar is at least this high.
    const TITLE_BAR: i32 = 28;
    /// So much of it has to be visible.
    const GRIP: i32 = 80;

    let width = i32::try_from(width).unwrap_or(i32::MAX).max(2 * GRIP + 1);
    let title_bar = RECT {
        left: x.saturating_add(GRIP),
        top: y.saturating_add(TITLE_BAR / 2),
        right: x.saturating_add(width).saturating_sub(GRIP),
        bottom: y.saturating_add(TITLE_BAR),
    };
    // SAFETY: `title_bar` is a valid rectangle for the duration of the call.
    !unsafe { MonitorFromRect(&title_bar, MONITOR_DEFAULTTONULL) }.is_null()
}

/// Window managers on Linux keep windows reachable themselves.
#[cfg(not(target_os = "windows"))]
pub fn is_on_a_screen(_x: i32, _y: i32, _width: u32) -> bool {
    true
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::is_on_a_screen;

    #[test]
    fn a_position_far_outside_is_not_on_a_screen() {
        assert!(is_on_a_screen(0, 0, 1000));
        assert!(!is_on_a_screen(-32_000, -32_000, 1000));
        assert!(!is_on_a_screen(200_000, 0, 1000));
    }
}
