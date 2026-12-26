use iced::{Point, Size, window};
use yafa_core::{AppConfig, default_config_file};
use yafa_gui::YafaApp;

fn main() -> iced::Result {
    let mut settings = window::Settings {
        size: Size::new(1320.0, 860.0),
        min_size: Some(Size::new(900.0, 600.0)),
        ..window::Settings::default()
    };

    if let Ok(cfg_path) = default_config_file()
        && let Ok(cfg) = AppConfig::load(&cfg_path)
        && let Some(geom) = cfg.window
    {
        let w = (geom.width as f32).clamp(900.0, 3840.0);
        let h = (geom.height as f32).clamp(600.0, 2160.0);
        settings.size = Size::new(w, h);
        if let (Some(x), Some(y)) = (geom.x, geom.y)
            && (-3840..=7680).contains(&x)
            && (-2160..=4320).contains(&y)
        {
            settings.position = window::Position::Specific(Point::new(x as f32, y as f32));
        }
    }

    iced::application(YafaApp::boot, YafaApp::update, YafaApp::view)
        .title(YafaApp::title)
        .theme(YafaApp::theme)
        .subscription(YafaApp::subscription)
        .window(settings)
        .run()
}
