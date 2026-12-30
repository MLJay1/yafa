// A release is a window application: without this, Windows opens a console along with it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use iced::{Point, Size, window};
use yafa_core::{AppConfig, WindowGeometry, default_config_file};
use yafa_gui::startup::{OPENS_HIDDEN, choose_graphics_card};
use yafa_gui::{YafaApp, window_icon};

fn main() -> iced::Result {
    // Yafa starts itself with administrator rights to remove fonts installed for everyone.
    if let Some(code) = yafa_os::run_admin_task() {
        std::process::exit(code);
    }

    // SAFETY: Nothing has started another thread yet.
    unsafe { choose_graphics_card() };
    yafa_gui::log_file::start();

    let mut settings = window::Settings {
        size: Size::new(
            WindowGeometry::DEFAULT.width as f32,
            WindowGeometry::DEFAULT.height as f32,
        ),
        min_size: Some(Size::new(900.0, 600.0)),
        visible: !OPENS_HIDDEN,
        ..window::Settings::default()
    };

    // Lets the desktop find the icon and name in `yafa.desktop`.
    #[cfg(target_os = "linux")]
    {
        settings.platform_specific.application_id = "yafa".to_string();
    }

    let config = default_config_file()
        .ok()
        .and_then(|path| AppConfig::load(&path).ok());
    let appearance = config.as_ref().map(|cfg| cfg.appearance);
    settings.icon = window_icon(appearance.unwrap_or_default().icon);
    if let Some(geom) = config
        .and_then(|cfg| cfg.window)
        .map(WindowGeometry::repaired)
    {
        let w = (geom.width as f32).clamp(900.0, 3840.0);
        let h = (geom.height as f32).clamp(600.0, 2160.0);
        settings.size = Size::new(w, h);
        // Otherwise it is maximized just before it is shown.
        settings.maximized = geom.maximized && !OPENS_HIDDEN;
        if let (Some(x), Some(y)) = (geom.x, geom.y)
            && yafa_os::is_on_a_screen(x, y, w as u32)
        {
            settings.position = window::Position::Specific(Point::new(x as f32, y as f32));
        }
    }

    let result = iced::application(YafaApp::boot, YafaApp::update, YafaApp::view)
        .title(YafaApp::title)
        .theme(YafaApp::theme)
        .subscription(YafaApp::subscription)
        .window(settings)
        .font(yafa_gui::lettering::TERMINAL_FONT)
        .run();
    // Without a console nobody would see why the window doesn't open.
    if let Err(problem) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Yafa")
            .set_description(format!("Yafa could not be started: {problem}"))
            .show();
    }
    result
}
