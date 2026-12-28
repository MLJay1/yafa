//! The app icons to choose from. `assets/icon/make_icon.py` draws them.

use std::sync::LazyLock;

use iced::widget::image;
use iced::window;
use yafa_core::AppIcon;

/// Pixels as rows of red, green, blue and opacity.
pub(crate) struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn decode(image: &[u8]) -> Option<Pixels> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(image))
        .read_info()
        .ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    Some(Pixels {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// For the title bar and the taskbar.
pub(crate) fn window_pixels(icon: AppIcon) -> Option<Pixels> {
    decode(match icon {
        AppIcon::Letter => include_bytes!("../../../assets/icon/letter-48.png"),
        AppIcon::Tile => include_bytes!("../../../assets/icon/tile-48.png"),
        AppIcon::DarkTile => include_bytes!("../../../assets/icon/dark-tile-48.png"),
    })
}

pub fn window_icon(icon: AppIcon) -> Option<window::Icon> {
    let Pixels {
        width,
        height,
        rgba,
    } = window_pixels(icon)?;
    window::icon::from_rgba(rgba, width, height).ok()
}

/// For the settings. The same handle every time, or the image would be uploaded to the graphics
/// card again and again.
pub(crate) fn picture(icon: AppIcon) -> Option<image::Handle> {
    static LETTER: LazyLock<Option<image::Handle>> =
        LazyLock::new(|| handle(include_bytes!("../../../assets/icon/letter-128.png")));
    static TILE: LazyLock<Option<image::Handle>> =
        LazyLock::new(|| handle(include_bytes!("../../../assets/icon/tile-128.png")));
    static DARK_TILE: LazyLock<Option<image::Handle>> =
        LazyLock::new(|| handle(include_bytes!("../../../assets/icon/dark-tile-128.png")));
    match icon {
        AppIcon::Letter => LETTER.clone(),
        AppIcon::Tile => TILE.clone(),
        AppIcon::DarkTile => DARK_TILE.clone(),
    }
}

fn handle(image: &[u8]) -> Option<image::Handle> {
    let pixels = decode(image)?;
    Some(image::Handle::from_rgba(
        pixels.width,
        pixels.height,
        pixels.rgba,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_its_images() {
        let mut images = Vec::new();
        for icon in AppIcon::ALL {
            assert!(window_icon(icon).is_some() && picture(icon).is_some());
            let pixels = window_pixels(icon).unwrap();
            assert_eq!((pixels.width, pixels.height), (48, 48));
            assert!(!images.contains(&pixels.rgba));
            images.push(pixels.rgba);
        }
    }
}
