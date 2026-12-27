//! The settings window.

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, opaque, row, space, text};
use iced::{Alignment, Background, Element, Length};
use yafa_core::{FormatPreference, NerdFontVariant, PreviewAlignment};
use yafa_sources::{ALL_PROVIDERS, ProviderTagSupport};

use crate::library::describe_age;
use crate::state::{AppState, Message};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, CREAM, HAIRLINE, INK_DARK, TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER,
    choice_btn_style, cream_btn_style, ghost_btn_style, hairline_border,
};
use crate::widgets::{modal, modal_panel, view_toggle_switch};

/// Floating modal window centered over an opaque dimmed backdrop, disabling all input
/// to the workspace behind it until closed.
pub(crate) fn view_settings_modal(state: &AppState) -> Element<'_, Message> {
    let header = row![
        text("Settings & Font Providers")
            .size(20)
            .color(TEXT_PRIMARY),
        space::horizontal(),
        button(
            container(
                text("✕")
                    .size(14)
                    .color(TEXT_MUTED)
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
        text("PREVIEWS").size(11).color(TEXT_MUTED),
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
        text("INSTALLATION").size(11).color(TEXT_MUTED),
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
        text("ONLINE FONT PROVIDERS").size(11).color(TEXT_MUTED),
        text("Toggle sources individually. Tag compatibility indicates whether mood and style tags work consistently in yafa.")
            .size(12)
            .color(TEXT_MUTED),
    ]
    .spacing(10);

    for info in ALL_PROVIDERS {
        let enabled = state.is_provider_enabled(info.id);
        let count = state.cached_count_for_provider(info.id);
        let (badge_label, badge_color) = match info.tag_support {
            ProviderTagSupport::Full => ("Full tags", ACTIVE_GREEN),
            ProviderTagSupport::Curated => ("Curated tags", CREAM),
            ProviderTagSupport::CategoryOnly => ("Category only — no mood tags", WARN_AMBER),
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
                    text(info.display_name).size(14).color(TEXT_PRIMARY),
                    space::horizontal(),
                    view_toggle_switch(
                        enabled,
                        "On",
                        "Off",
                        CREAM,
                        Message::ToggleProvider(info.id.to_string()),
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    text(badge_label).size(11).color(badge_color),
                    space::horizontal().width(12),
                    text(format!("{count} cached")).size(11).color(TEXT_MUTED),
                    space::horizontal().width(12),
                    text(synced_label).size(11).color(TEXT_MUTED),
                ],
                text(info.tag_support_note).size(11).color(TEXT_MUTED),
            ]
            .push(failure.map(|failure| {
                text(format!("Last refresh failed: {}.", failure.reason))
                    .size(11)
                    .color(WARN_AMBER)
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
            text("LIBRARY FOLDER").size(10).color(TEXT_MUTED),
            text(library_info).size(12).color(TEXT_PRIMARY),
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
                            .color(CREAM)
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
                            .color(TEXT_PRIMARY)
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
                            space::horizontal(),
                            button(
                                container(
                                    text("Done")
                                        .size(12)
                                        .color(INK_DARK)
                                        .wrapping(Wrapping::None)
                                )
                                .center_y(Length::Fill)
                            )
                            .height(Length::Fixed(34.0))
                            .padding([0, 22])
                            .on_press(Message::ToggleSettings)
                            .style(cream_btn_style()),
                        ],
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

fn on_off<'a>(is_on: bool, message: Message) -> Element<'a, Message> {
    view_toggle_switch(is_on, "On", "Off", CREAM, message)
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
                .color(if chosen { INK_DARK } else { TEXT_MUTED })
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
                text(title).size(14).color(TEXT_PRIMARY),
                space::horizontal(),
                control.into(),
            ]
            .align_y(Alignment::Center),
            text(description).size(11).color(TEXT_MUTED),
        ]
        .spacing(6),
    )
}

fn outlined<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(14)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASE)),
            border: hairline_border(HAIRLINE),
            ..Default::default()
        })
        .into()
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
                text("Preview disk cache").size(14).color(TEXT_PRIMARY),
                space::horizontal(),
                button(
                    container(
                        text("Clear Cache")
                            .size(11)
                            .color(TEXT_PRIMARY)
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
                text(usage_label).size(11).color(TEXT_MUTED),
                space::horizontal(),
                caps,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    )
}
