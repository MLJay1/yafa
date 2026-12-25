use yafa_gui::YafaApp;

fn main() -> iced::Result {
    iced::application(YafaApp::boot, YafaApp::update, YafaApp::view)
        .title(YafaApp::title)
        .theme(YafaApp::theme)
        .subscription(YafaApp::subscription)
        .window_size((1320.0, 860.0))
        .run()
}
