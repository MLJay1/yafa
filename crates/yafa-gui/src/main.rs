// A release is a window application: without this, Windows opens a console along with it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use iced::{Point, Size, window};
use yafa_core::{AppConfig, default_config_file};
use yafa_gui::YafaApp;

/// For the title bar and the taskbar. The file itself gets its icon in `build.rs`.
fn window_icon() -> Option<window::Icon> {
    let image = include_bytes!("../../../assets/icon/window.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(image))
        .read_info()
        .ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    window::icon::from_rgba(rgba, info.width, info.height).ok()
}

fn main() -> iced::Result {
    let mut settings = window::Settings {
        size: Size::new(1320.0, 860.0),
        min_size: Some(Size::new(900.0, 600.0)),
        icon: window_icon(),
        ..window::Settings::default()
    };

    // Lets the desktop find the icon and name in `yafa.desktop`.
    #[cfg(target_os = "linux")]
    {
        settings.platform_specific.application_id = "yafa".to_string();
    }

    if let Ok(cfg_path) = default_config_file()
        && let Ok(cfg) = AppConfig::load(&cfg_path)
        && let Some(geom) = cfg.window
    {
        let w = (geom.width as f32).clamp(900.0, 3840.0);
        let h = (geom.height as f32).clamp(600.0, 2160.0);
        settings.size = Size::new(w, h);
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
        .run();
    // Without a console nobody would see why the window doesn't open.
    if let Err(problem) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("yafa")
            .set_description(format!("yafa could not be started: {problem}"))
            .show();
    }
    result
}
