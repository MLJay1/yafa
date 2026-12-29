//! Checks where the window may be placed, gives it an icon, and can keep it out of sight.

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

/// Shows an icon for the window in the taskbar and when switching between windows. `rgba` has
/// four bytes for each of its pixels.
///
/// # Safety
///
/// `window` has to be the handle (`HWND`) of a window that exists.
#[cfg(target_os = "windows")]
pub unsafe fn set_taskbar_icon(window: isize, rgba: &[u8], width: u32, height: u32) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, HICON, ICON_BIG, SendMessageW, WM_SETICON,
    };

    // Larger ones are no icons, and their sizes could overflow.
    if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
        return false;
    }
    let pixels = width as usize * height as usize;
    if rgba.len() != pixels * 4 {
        return false;
    }
    let bgra: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [b, g, r, a])
        .collect();
    // Ignored for icons with an opacity, but it has to be there: one bit for each pixel in rows
    // of whole 16-bit words.
    let mask = vec![0_u8; (width as usize).div_ceil(16) * 2 * height as usize];
    // SAFETY: Both images are as large as the size and 32 bits per pixel ask for, and are only
    // read during the call.
    let icon = unsafe {
        CreateIcon(
            std::ptr::null_mut(),
            width as i32,
            height as i32,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        )
    };
    if icon.is_null() {
        return false;
    }
    // SAFETY: The caller vouches for the window. The icon exists, and is not destroyed as long
    // as the window uses it. The one that is returned came from an earlier call of this function,
    // because nothing else in Yafa sets the big icon.
    unsafe {
        let previous = SendMessageW(window as HWND, WM_SETICON, ICON_BIG as usize, icon as isize);
        if previous != 0 {
            DestroyIcon(previous as HICON);
        }
    }
    true
}

/// Other systems take the icon from the desktop entry.
///
/// # Safety
///
/// None of it is used.
#[cfg(not(target_os = "windows"))]
pub unsafe fn set_taskbar_icon(_window: isize, _rgba: &[u8], _width: u32, _height: u32) -> bool {
    false
}

/// Keeps a window out of sight, although it is open and draws, or shows it again.
///
/// # Safety
///
/// `window` has to be the handle (`HWND`) of a window that exists.
#[cfg(target_os = "windows")]
pub unsafe fn set_cloaked(window: isize, is_cloaked: bool) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmFlush, DwmSetWindowAttribute};
    use windows_sys::core::BOOL;

    if !is_cloaked {
        // What the window has drawn last may still be on its way.
        // SAFETY: It only waits for the next picture of the screen.
        unsafe { DwmFlush() };
    }
    let value = BOOL::from(is_cloaked);
    // SAFETY: The caller vouches for the window. The value is of the type that belongs to the
    // attribute.
    let result = unsafe {
        DwmSetWindowAttribute(
            window as HWND,
            DWMWA_CLOAK as u32,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    result >= 0
}

/// Other systems show a window together with its first picture.
///
/// # Safety
///
/// None of it is used.
#[cfg(not(target_os = "windows"))]
pub unsafe fn set_cloaked(_window: isize, _is_cloaked: bool) -> bool {
    false
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::{is_on_a_screen, set_cloaked, set_taskbar_icon};

    /// With a window that only receives messages and is never on a screen.
    #[test]
    fn a_window_gets_its_icon() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, ICON_BIG, SendMessageW, WM_GETICON,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let nothing = std::ptr::null_mut();
        // SAFETY: The class name ends with a zero, and the window is only used until it is
        // destroyed at the end.
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                nothing,
                nothing,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let icon = || SendMessageW(window, WM_GETICON, ICON_BIG as usize, 0);
            assert_eq!(icon(), 0);
            assert!(!set_taskbar_icon(window as isize, &[0; 5], 48, 48));
            assert!(set_taskbar_icon(
                window as isize,
                &[90; 48 * 48 * 4],
                48,
                48
            ));
            let first = icon();
            assert_ne!(first, 0);
            assert!(set_taskbar_icon(window as isize, &[9; 48 * 48 * 4], 48, 48));
            assert_ne!(icon(), 0);
            DestroyWindow(window);
        }
    }

    /// The window is never shown, but it can be cloaked nevertheless.
    #[test]
    fn a_window_can_be_kept_out_of_sight() {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_POPUP,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let nothing = std::ptr::null_mut();
        // SAFETY: The class name ends with a zero, `cloaked` has the size that is given, and the
        // window is only used until it is destroyed at the end.
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                nothing,
                nothing,
                nothing,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let is_cloaked = || {
                let mut cloaked = 0_u32;
                let target = (&raw mut cloaked).cast();
                DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, target, 4);
                cloaked != 0
            };
            assert!(set_cloaked(window as isize, true));
            assert!(is_cloaked());
            assert!(set_cloaked(window as isize, false));
            assert!(!is_cloaked());
            DestroyWindow(window);
        }
    }

    #[test]
    fn a_position_far_outside_is_not_on_a_screen() {
        assert!(is_on_a_screen(0, 0, 1000));
        assert!(!is_on_a_screen(-32_000, -32_000, 1000));
        assert!(!is_on_a_screen(200_000, 0, 1000));
    }
}
