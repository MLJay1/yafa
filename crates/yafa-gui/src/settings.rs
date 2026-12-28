//! The settings window.

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image, mouse_area, opaque, row, slider, space, text,
};
use iced::{Alignment, Background, Element, Length};
use yafa_core::{
    AppIcon, AppTheme, Appearance, FormatPreference, NerdFontVariant, PreviewAlignment,
};
use yafa_sources::{ALL_PROVIDERS, ProviderTagSupport};

use crate::library::describe_age;
use crate::state::{AppState, Message};
use crate::theme::{
    Palette, accent, accent_btn_style, accent_slider_style, active_green, bg_base, bg_elevated,
    choice_btn_style, ghost_btn_style, hairline, hairline_border, on_accent, text_muted,
    text_primary, warn_amber,
};
use crate::widgets::{modal, modal_panel, slider_reset, view_toggle_switch};

const ICON_CREDIT_URL: &str = "https://www.flaticon.com/free-icons/letter-y";

/// Floating modal window centered over an opaque dimmed backdrop, disabling all input
/// to the workspace behind it until closed.
pub(crate) fn view_settings_modal(state: &AppState) -> Element<'_, Message> {
    let header = row![
        text("Settings & Font Providers")
            .size(20)
            .color(text_primary()),
        space::horizontal(),
        button(
            container(
                text("✕")
                    .size(14)
                    .color(text_muted())
                    .wrapping(Wrapping::None)
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(32.0))
        .padding(0)
        .on_press(Message::ToggleSettings)
        .style(ghost_btn_style(false)),
    ]
    .align_y(Alignment::Center);

    let preferences = &state.yafa_state.preferences;
    let format_btn = |label, preference| {
        choice_btn(
            label,
            72.0,
            preferences.format_preference == preference,
            Message::SetFormatPreference(preference),
        )
    };
    let alignment_btn = |label, alignment| {
        choice_btn(
            label,
            62.0,
            preferences.preview_alignment == alignment,
            Message::SetPreviewAlignment(alignment),
        )
    };

    let general_col = column![
        text("APPEARANCE").size(11).color(text_muted()),
        view_theme_setting(state.appearance),
        view_contrast_setting(state.appearance),
        view_icon_setting(state.appearance.icon),
        space::vertical().height(4),
        text("PREVIEWS").size(11).color(text_muted()),
        setting_box(
            "Edit text inside previews",
            on_off(preferences.edit_previews, Message::ToggleEditPreviews),
            "Click a preview to type your own text into it. When this is off, a click anywhere on a card selects it.",
        ),
        setting_box(
            "Text alignment",
            row![
                alignment_btn("Left", PreviewAlignment::Left),
                alignment_btn("Center", PreviewAlignment::Center),
                alignment_btn("Right", PreviewAlignment::Right),
            ]
            .spacing(6),
            "Where the sample text sits in cards, lists, the overview and comparisons.",
        ),
        view_preview_cache_setting(state),
        space::vertical().height(4),
        text("INSTALLATION").size(11).color(text_muted()),
        setting_box(
            "Activate fonts on install",
            on_off(
                preferences.activate_on_install,
                Message::ToggleActivateOnInstall
            ),
            "Automatically activate newly installed fonts in the OS so they appear in design apps right away.",
        ),
        setting_box(
            "Preferred download format",
            row![
                format_btn("Variable", FormatPreference::VariablePreferred),
                format_btn("Static", FormatPreference::StaticPreferred),
            ]
            .spacing(6),
            "Prefer variable or static font files when online providers offer both.",
        ),
        view_nerd_font_setting(state),
        setting_box(
            "Convert .woff2 webfonts on import",
            on_off(
                preferences.convert_woff2_on_import,
                Message::ToggleConvertWoff2
            ),
            "Decompress .woff2 files to desktop .ttf/.otf automatically when dropped into inbox or onto the window.",
        ),
    ]
    .spacing(10);

    let mut providers_col = column![
        text("ONLINE FONT PROVIDERS").size(11).color(text_muted()),
        text("Toggle sources individually. Tag compatibility indicates whether mood and style tags work consistently in yafa.")
            .size(12)
            .color(text_muted()),
    ]
    .spacing(10);

    for info in ALL_PROVIDERS {
        let enabled = state.is_provider_enabled(info.id);
        let count = state.cached_count_for_provider(info.id);
        let (badge_label, badge_color) = match info.tag_support {
            ProviderTagSupport::Full => ("Full tags", active_green()),
            ProviderTagSupport::Curated => ("Curated tags", accent()),
            ProviderTagSupport::CategoryOnly => ("Category only — no mood tags", warn_amber()),
        };

        let failure = state
            .visible_provider_failures()
            .find(|failure| failure.provider_id == info.id);

        let synced_label = match state.provider_last_synced.get(info.id) {
            Some(&ts) if ts > 0 => format!("Synced {}", describe_age(ts)),
            _ => "Not synced yet".to_string(),
        };

        providers_col = providers_col.push(outlined(
            column![
                row![
                    text(info.display_name).size(14).color(text_primary()),
                    space::horizontal(),
                    view_toggle_switch(
                        enabled,
                        "On",
                        "Off",
                        accent(),
                        text_muted(),
                        Message::ToggleProvider(info.id.to_string()),
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    text(badge_label).size(11).color(badge_color),
                    space::horizontal().width(12),
                    text(format!("{count} cached")).size(11).color(text_muted()),
                    space::horizontal().width(12),
                    text(synced_label).size(11).color(text_muted()),
                ],
                text(info.tag_support_note).size(11).color(text_muted()),
            ]
            .push(failure.map(|failure| {
                text(format!("Last refresh failed: {}.", failure.reason))
                    .size(11)
                    .color(warn_amber())
            }))
            .spacing(6),
        ));
    }

    let library_info = state
        .paths
        .as_ref()
        .map(|p| p.root.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Not configured".to_string());

    let mut library_row = row![
        column![
            text("LIBRARY FOLDER").size(10).color(text_muted()),
            text(library_info).size(12).color(text_primary()),
        ]
        .spacing(4)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(paths) = &state.paths {
        library_row = library_row
            .push(
                button(
                    container(
                        text("Change Folder…")
                            .size(11)
                            .color(accent())
                            .wrapping(Wrapping::None),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(28.0))
                .padding([0, 12])
                .on_press(Message::PickNewLibraryFolder)
                .style(ghost_btn_style(false)),
            )
            .push(
                button(
                    container(
                        text("Reveal Folder")
                            .size(11)
                            .color(text_primary())
                            .wrapping(Wrapping::None),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(28.0))
                .padding([0, 12])
                .on_press(Message::RevealPath(paths.root.clone()))
                .style(ghost_btn_style(false)),
            );
    }

    let modal_card = opaque(
        mouse_area(
            modal_panel(
                container(
                    column![
                        header,
                        general_col,
                        providers_col,
                        library_row,
                        row![
                            icon_credit(),
                            space::horizontal(),
                            button(
                                container(
                                    text("Done")
                                        .size(12)
                                        .color(on_accent())
                                        .wrapping(Wrapping::None)
                                )
                                .center_y(Length::Fill)
                            )
                            .height(Length::Fixed(34.0))
                            .padding([0, 22])
                            .on_press(Message::ToggleSettings)
                            .style(accent_btn_style()),
                        ]
                        .align_y(Alignment::Center),
                    ]
                    .spacing(18),
                )
                .padding(26),
            )
            .width(Length::Fixed(620.0))
            .max_height(680.0),
        )
        .on_press(Message::Noop),
    );

    modal(modal_card, Message::ToggleSettings)
}

/// The credit that Flaticon's free license asks for. See `assets/icon/README.md`.
fn icon_credit<'a>() -> Element<'a, Message> {
    button(
        text("Letter y icons created by NajmunNahar - Flaticon")
            .size(11)
            .wrapping(Wrapping::None),
    )
    .padding(0)
    .on_press(Message::OpenExternalUrl(ICON_CREDIT_URL.to_string()))
    .style(|_, status| button::Style {
        text_color: match status {
            button::Status::Hovered | button::Status::Pressed => text_primary(),
            _ => text_muted(),
        },
        ..button::Style::default()
    })
    .into()
}

fn on_off<'a>(is_on: bool, message: Message) -> Element<'a, Message> {
    view_toggle_switch(is_on, "On", "Off", accent(), text_muted(), message)
}

fn choice_btn<'a>(
    label: &'a str,
    width: f32,
    chosen: bool,
    message: Message,
) -> Element<'a, Message> {
    button(
        container(
            text(label)
                .size(11)
                .color(if chosen { on_accent() } else { text_muted() })
                .wrapping(Wrapping::None),
        )
        .center(Length::Fill),
    )
    .width(Length::Fixed(width))
    .height(Length::Fixed(28.0))
    .padding(0)
    .on_press(message)
    .style(choice_btn_style(chosen))
    .into()
}

/// One setting: its name, what it is set to and a sentence about it.
fn setting_box<'a>(
    title: &'a str,
    control: impl Into<Element<'a, Message>>,
    description: &'a str,
) -> Element<'a, Message> {
    outlined(
        column![
            row![
                text(title).size(14).color(text_primary()),
                space::horizontal(),
                control.into(),
            ]
            .align_y(Alignment::Center),
            text(description).size(11).color(text_muted()),
        ]
        .spacing(6),
    )
}

fn outlined<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(14)
        .style(|_| container::Style {
            background: Some(Background::Color(bg_base())),
            border: hairline_border(hairline()),
            ..Default::default()
        })
        .into()
}

/// All themes side by side, each in its own colors.
fn view_theme_setting<'a>(appearance: Appearance) -> Element<'a, Message> {
    let tiles = AppTheme::ALL.map(|theme| {
        let is_chosen = appearance.theme == theme;
        let colors = Palette::of(Appearance {
            theme,
            ..appearance
        });
        let line = |width: f32, color| {
            container(space::horizontal())
                .width(width)
                .height(3)
                .style(move |_| container::Style {
                    background: Some(Background::Color(color)),
                    ..Default::default()
                })
        };
        let sample = row![
            text("Aa").size(18).color(colors.text_primary),
            column![
                line(22.0, colors.accent),
                line(28.0, colors.text_muted),
                line(18.0, colors.text_muted),
            ]
            .spacing(4),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let sample = container(sample)
            .center_x(Length::Fill)
            .center_y(Length::Fixed(44.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(colors.bg_base)),
                border: hairline_border(colors.hairline),
                ..Default::default()
            });
        let label = text(theme.label())
            .size(11)
            .color(if is_chosen {
                on_accent()
            } else {
                text_primary()
            })
            .wrapping(Wrapping::None);
        button(
            column![sample, label]
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([5, 5])
        .on_press(Message::SetTheme(theme))
        .style(choice_btn_style(is_chosen))
        .into()
    });
    outlined(
        column![
            text("Theme").size(14).color(text_primary()),
            row(tiles).spacing(6),
        ]
        .spacing(10),
    )
}

/// The icons side by side, in the size a taskbar shows them on a sharp display.
fn view_icon_setting<'a>(chosen: AppIcon) -> Element<'a, Message> {
    const SIZE: f32 = 48.0;
    let tiles = AppIcon::ALL.map(|icon| {
        let is_chosen = icon == chosen;
        let picture =
            crate::icon::picture(icon).map(|picture| image(picture).width(SIZE).height(SIZE));
        let label = text(icon.label())
            .size(11)
            .color(if is_chosen {
                on_accent()
            } else {
                text_primary()
            })
            .wrapping(Wrapping::None);
        let sample = container(column![].push(picture))
            .center_x(Length::Fill)
            .center_y(Length::Fixed(SIZE + 16.0))
            .style(|_| container::Style {
                background: Some(Background::Color(bg_elevated())),
                border: hairline_border(hairline()),
                ..Default::default()
            });
        button(
            column![sample, label]
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fixed(110.0))
        .padding([5, 5])
        .on_press(Message::SetIcon(icon))
        .style(choice_btn_style(is_chosen))
        .into()
    });
    outlined(
        row![
            column![
                text("App icon").size(14).color(text_primary()),
                text("For the title bar and the taskbar while yafa is open. The program file and pinned shortcuts keep their icon.")
                    .size(11)
                    .color(text_muted()),
            ]
            .spacing(6)
            .width(Length::Fill),
            row(tiles).spacing(6),
        ]
        .spacing(16),
    )
}

/// Everything around the slider shows its effect at once.
fn view_contrast_setting<'a>(appearance: Appearance) -> Element<'a, Message> {
    let contrast = f32::from(appearance.contrast);
    setting_box(
        "Contrast",
        row![
            slider_reset(contrast, 0.0, |value| Message::SetContrast(value as u8)),
            text(if appearance.contrast == 0 {
                "Standard".to_string()
            } else {
                format!("+{contrast:.0}%")
            })
            .size(11)
            .color(text_primary())
            .wrapping(Wrapping::None)
            .width(52)
            .align_x(Alignment::End),
            slider(
                0.0..=f32::from(Appearance::MAX_CONTRAST),
                contrast,
                |value| Message::SetContrast(value as u8)
            )
            .step(5.0_f32)
            .width(190)
            .style(accent_slider_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        "Makes secondary text like this sentence, and the lines around things, stand out more from the background.",
    )
}

/// Chooses which Nerd Fonts builds are installed besides the standard one.
fn view_nerd_font_setting(state: &AppState) -> Element<'_, Message> {
    let extras = &state.yafa_state.preferences.nerd_font_extras;
    let toggle = |label, variant| {
        let message = Message::ToggleNerdFontExtra(variant);
        choice_btn(label, 68.0, extras.contains(&variant), message)
    };
    setting_box(
        "Extra Nerd Fonts builds",
        row![
            toggle("Mono", NerdFontVariant::Mono),
            toggle("Propo", NerdFontVariant::Propo),
        ]
        .spacing(6),
        "The standard build is always installed. Mono squeezes icons into one character cell, Propo gives them their natural width.",
    )
}

/// Preview disk cache usage, configurable size cap, and one-click clear in Settings.
fn view_preview_cache_setting(state: &AppState) -> Element<'_, Message> {
    let cap_mb = state.yafa_state.preferences.preview_cache_max_mb;
    let usage_label = match state.preview_cache_stats {
        Some(stats) => {
            let mb = stats.total_bytes as f64 / (1024.0 * 1024.0);
            format!(
                "{mb:.1} MB used across {} cached preview{}",
                stats.file_count,
                if stats.file_count == 1 { "" } else { "s" }
            )
        }
        None => "Checking cache disk usage…".to_string(),
    };

    let mut caps = row![].spacing(6).align_y(Alignment::Center);
    for (mb, label) in [
        (100_u64, "100 MB"),
        (200_u64, "200 MB"),
        (500_u64, "500 MB"),
        (1024_u64, "1 GB"),
    ] {
        caps = caps.push(choice_btn(
            label,
            58.0,
            cap_mb == mb,
            Message::SetPreviewCacheCapMb(mb),
        ));
    }

    outlined(
        column![
            row![
                text("Preview disk cache").size(14).color(text_primary()),
                space::horizontal(),
                button(
                    container(
                        text("Clear Cache")
                            .size(11)
                            .color(text_primary())
                            .wrapping(Wrapping::None)
                    )
                    .center_y(Length::Fill)
                )
                .height(Length::Fixed(26.0))
                .padding([0, 12])
                .on_press(Message::ClearPreviewCache)
                .style(ghost_btn_style(false)),
            ]
            .align_y(Alignment::Center),
            row![
                text(usage_label).size(11).color(text_muted()),
                space::horizontal(),
                caps,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    )
}
