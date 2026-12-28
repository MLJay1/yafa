//! Lets Yafa start fast on Windows and shows the window only once it has something to show.

use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::window::raw_window_handle::RawWindowHandle;
use iced::{Task, window};

use crate::state::Message;

/// Whether the window opens out of sight and appears with its first picture.
///
/// Windows would show an empty frame first. A maximized one even appears before the graphics
/// are set up, vanishes, and comes back later.
pub const OPENS_HIDDEN: bool = cfg!(target_os = "windows");

/// Shown after this time even if nothing was drawn.
const PATIENCE: Duration = Duration::from_millis(1500);

/// The first ones may still have the size from before the window was maximized.
const FRAMES_BEFORE_SHOWN: u8 = 3;

/// The settings for the graphics that iced and the Vulkan loader read.
const BACKEND: &str = "WGPU_BACKEND";
const DRIVERS: &str = "VK_LOADER_DRIVERS_SELECT";
const LAYERS: &str = "VK_LOADER_LAYERS_DISABLE";

/// Other variables with which someone chooses the graphics on purpose.
const OTHER_CHOICES: [&str; 5] = [
    "ICED_BACKEND",
    "WGPU_POWER_PREF",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_DRIVERS_DISABLE",
];

static HAS_CHOSEN_GRAPHICS: AtomicBool = AtomicBool::new(false);

/// Draws with the graphics card that runs the main display.
///
/// Otherwise iced asks all cards for the fastest one. In a laptop with two of them that wakes up
/// the one that sleeps, which takes about two seconds and then costs battery all the time.
///
/// # Safety
///
/// No other thread may run yet, because this changes environment variables.
pub unsafe fn choose_graphics_card() {
    let mut choices = [BACKEND, DRIVERS, LAYERS].iter().chain(&OTHER_CHOICES);
    if choices.any(|name| env::var_os(name).is_some()) {
        return;
    }
    let Some(driver) = yafa_os::display_vulkan_driver() else {
        return;
    };
    // SAFETY: The caller makes sure that no other thread runs.
    unsafe {
        env::set_var(BACKEND, "vulkan");
        env::set_var(DRIVERS, driver);
        // Some drivers come with a layer that wakes up the other card. The rest are overlays for
        // games.
        env::set_var(LAYERS, "~implicit~");
    }
    HAS_CHOSEN_GRAPHICS.store(true, Ordering::Relaxed);
    // An old driver may be there but not good enough. Then iced has to look for itself.
    if !has_graphics_card() {
        forget_graphics_choice();
    }
}

fn has_graphics_card() -> bool {
    use iced::wgpu::{Backends, Instance, InstanceDescriptor, InstanceFlags};
    let instance = Instance::new(&InstanceDescriptor {
        backends: Backends::VULKAN,
        flags: InstanceFlags::empty(),
        ..InstanceDescriptor::default()
    });
    !instance.enumerate_adapters(Backends::VULKAN).is_empty()
}

/// Programs that Yafa starts, such as the browser, must not inherit the choice.
fn forget_graphics_choice() {
    if HAS_CHOSEN_GRAPHICS.swap(false, Ordering::Relaxed) {
        for name in [BACKEND, DRIVERS, LAYERS] {
            // SAFETY: Only Windows gets here, where this is safe at any time.
            unsafe { env::remove_var(name) };
        }
    }
}

/// Follows a window from its opening to the moment it can be shown.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Curtain {
    #[default]
    Closed,
    /// It draws, but nobody sees it yet.
    Drawing(u8),
    Open,
}

impl Curtain {
    /// The window exists and its graphics are set up.
    pub fn window_opened(&mut self, id: window::Id, is_maximized: bool) -> Task<Message> {
        forget_graphics_choice();
        if !OPENS_HIDDEN {
            *self = Self::Open;
            return Task::none();
        }
        *self = Self::Drawing(0);
        let mut show = with_handle(id, |handle| {
            // SAFETY: iced lends the window for the time of this call.
            unsafe { yafa_os::set_cloaked(handle, true) };
        })
        .chain(window::set_mode(id, window::Mode::Windowed));
        if is_maximized {
            show = show.chain(window::maximize(id, true));
        }
        let timeout = Task::future(async {
            tokio::time::sleep(PATIENCE).await;
            Message::WindowIsLate
        });
        Task::batch([show, timeout])
    }

    /// The window draws a picture.
    pub fn frame_drawn(&mut self, id: window::Id) -> Task<Message> {
        match self {
            Self::Drawing(frames) if *frames + 1 < FRAMES_BEFORE_SHOWN => {
                *frames += 1;
                Task::none()
            }
            Self::Drawing(_) => self.open(id),
            Self::Closed | Self::Open => Task::none(),
        }
    }

    /// Shows the window if that hasn't happened yet.
    pub fn open(&mut self, id: window::Id) -> Task<Message> {
        if !matches!(self, Self::Drawing(_)) {
            return Task::none();
        }
        *self = Self::Open;
        with_handle(id, |handle| {
            // SAFETY: iced lends the window for the time of this call.
            unsafe { yafa_os::set_cloaked(handle, false) };
        })
    }

    pub fn is_drawing(&self) -> bool {
        matches!(self, Self::Drawing(_))
    }
}

/// Runs `work` with the handle (`HWND`) of a window. Does nothing on other systems than Windows.
pub fn with_handle(id: window::Id, work: impl FnOnce(isize) + Send + 'static) -> Task<Message> {
    window::run(id, move |window| {
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            work(handle.hwnd.get());
        }
    })
    .discard()
}

#[cfg(test)]
mod tests {
    use iced::window;

    use super::{Curtain, OPENS_HIDDEN};

    #[test]
    fn the_window_appears_after_a_few_pictures() {
        let id = window::Id::unique();
        let mut curtain = Curtain::default();
        let _ = curtain.frame_drawn(id);
        assert_eq!(curtain, Curtain::Closed);
        let _ = curtain.window_opened(id, true);
        assert_eq!(curtain.is_drawing(), OPENS_HIDDEN);
        for _ in 0..3 {
            let _ = curtain.frame_drawn(id);
        }
        assert_eq!(curtain, Curtain::Open);
    }

    #[test]
    fn a_window_that_draws_nothing_appears_anyway() {
        let id = window::Id::unique();
        let mut curtain = Curtain::Drawing(0);
        let _ = curtain.open(id);
        assert_eq!(curtain, Curtain::Open);
    }
}
