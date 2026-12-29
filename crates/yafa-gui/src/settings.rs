//! The settings window.

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image, keyed_column, mouse_area, opaque, row, slider, space, text,
};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use yafa_core::{
    AppIcon, AppTheme, Appearance, FormatPreference, GridLayout, NerdFontVariant, PreviewAlignment,
    StartView, ViewLayouts,
};
use yafa_sources::{ALL_PROVIDERS, ProviderTagSupport};

use crate::library::describe_age;
use crate::shortcut_views::view_shortcut_settings;
use crate::shortcuts::ShortcutAction;
use crate::state::{AppState, Message, SettingsPage};
use crate::theme::{
    Palette, accent, accent_slider_style, active_green, bg_base, bg_elevated, bg_surface,
    choice_btn_style, ghost_btn_style, hairline, hairline_border, hairline_hover, on_accent,
    text_muted, text_primary, warn_amber,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{
    label_btn, modal, section_divider, slider_reset, slim_scrollable, view_toggle_switch,
};

const ICON_CREDIT_URL: &str = "https://www.flaticon.com/free-icons/letter-y";

/// The modal has the same size on every page, so that nothing jumps.
const WIDTH: f32 = 820.0;
const HEIGHT: f32 = 640.0;
const PAGES_WIDTH: f32 = 196.0;

/// Floating modal window centered over an opaque dimmed backdrop, disabling all input
/// to the workspace behind it until closed. The pages are on the left, the open one is on the
/// right.
pub(crate) fn view_settings_modal(state: &AppState) -> Element<'_, Message> {
    let page = state.settings_page;
    let pages = SettingsPage::ALL.map(|page| view_page_button(page, page == state.settings_page));
    let sidebar = container(
        column![
            container(text("Settings").size(20).color(text_primary())).padding([0, 10]),
            column(pages).spacing(4),
        ]
        .spacing(20),
    )
    .width(Length::Fixed(PAGES_WIDTH))
    .height(Length::Fill)
    .padding(Padding::from([21, 12]))
    .style(|_| container::Style {
        background: Some(Background::Color(bg_base())),
        ..Default::default()
    });

    let close = label_btn("✕", 14.0, text_muted(), 32.0)
        .padding([0, 10])
        .on_press(Message::ToggleSettings)
        .style(ghost_btn_style(false));
    let close = with_tooltip(
        close,
        "Close. Everything is saved already.",
        state.shortcut(ShortcutAction::OpenSettings),
        Side::Below,
    );
    let header = container(
        row![
            text(page.label()).size(16).color(text_primary()),
            space::horizontal(),
            close,
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([18, 24]).bottom(14));

    let settings = match page {
        SettingsPage::Appearance => view_appearance_page(state),
        SettingsPage::Views => view_views_page(state),
        SettingsPage::Installing => view_installing_page(state),
        SettingsPage::Sources => view_sources_page(state),
        SettingsPage::Storage => view_storage_page(state),
        SettingsPage::Shortcuts => view_shortcut_settings(state),
    };
    let settings = container(settings)
        .width(Length::Fill)
        .padding(Padding::from([20, 24]).bottom(24));
    // The key makes iced start at the top of another page.
    let settings = keyed_column([(page as usize, slim_scrollable(settings).into())])
        .width(Length::Fill)
        .height(Length::Fill);

    let content = row![
        sidebar,
        vertical_divider(),
        column![header, section_divider(), settings].width(Length::Fill),
    ];
    let panel = container(content)
        .max_width(WIDTH)
        .max_height(HEIGHT)
        // Nothing covers the outline.
        .padding(1)
        .style(|_| container::Style {
            background: Some(Background::Color(bg_surface())),
            border: hairline_border(hairline_hover()),
            ..Default::default()
        });
    let modal_card = opaque(mouse_area(panel).on_press(Message::Noop));

    modal(modal_card, Message::ToggleSettings)
}

fn view_page_button<'a>(page: SettingsPage, is_open: bool) -> Element<'a, Message> {
    let color = if is_open { on_accent() } else { text_primary() };
    let button = label_btn(page.label(), 13.0, color, 34.0)
        .width(Length::Fill)
        .padding([0, 10])
        .on_press(Message::ShowSettingsPage(page))
        .style(move |theme, status| {
            let is_marked = is_open || matches!(status, button::Status::Hovered);
            let style = choice_btn_style(is_open)(theme, status);
            button::Style {
                background: style.background.filter(|_| is_marked),
                border: Border::default(),
                ..style
            }
        });
    with_tooltip(button, page.hint(), None, Side::Right)
}

fn vertical_divider<'a>() -> Element<'a, Message> {
    container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(hairline())),
            ..Default::default()
        })
        .into()
}

fn view_appearance_page(state: &AppState) -> Element<'_, Message> {
    column![
        view_theme_setting(state.appearance),
        view_contrast_setting(state.appearance),
        view_icon_setting(state.appearance.icon),
        icon_credit(),
    ]
    .spacing(10)
    .into()
}

fn view_views_page(state: &AppState) -> Element<'_, Message> {
    let preferences = &state.yafa_state.preferences;
    let alignment_btn = |label, alignment, hint: &'static str| {
        let button = choice_btn(
            label,
            62.0,
            preferences.preview_alignment == alignment,
            Message::SetPreviewAlignment(alignment),
        );
        tip(button, hint)
    };

    column![
        view_start_setting(state.start_view),
        view_layout_setting(&state.layouts),
        setting_box(
            "Edit text inside previews",
            tip(
                on_off(preferences.edit_previews, Message::ToggleEditPreviews),
                if preferences.edit_previews {
                    "Turn off to select fonts by clicking their preview"
                } else {
                    "Turn on to type into a preview by clicking it"
                }
            ),
            "Click a preview to type your own text into it. When this is off, a click anywhere on a card selects it.",
        ),
        setting_box(
            "Text alignment",
            row![
                alignment_btn("Left", PreviewAlignment::Left, "Previews start at the left edge"),
                alignment_btn("Center", PreviewAlignment::Center, "Previews sit in the middle"),
                alignment_btn("Right", PreviewAlignment::Right, "Previews end at the right edge, handy for right-to-left scripts"),
            ]
            .spacing(6),
            "Where the sample text sits in cards, lists, the overview and comparisons.",
        ),
    ]
    .spacing(10)
    .into()
}

fn view_installing_page(state: &AppState) -> Element<'_, Message> {
    let preferences = &state.yafa_state.preferences;
    let format_btn = |label, preference, hint: &'static str| {
        let button = choice_btn(
            label,
            72.0,
            preferences.format_preference == preference,
            Message::SetFormatPreference(preference),
        );
        tip(button, hint)
    };
    column![
        setting_box(
            "Activate fonts on install",
            tip(
                on_off(
                    preferences.activate_on_install,
                    Message::ToggleActivateOnInstall
                ),
                if preferences.activate_on_install {
                    "Turn off to only add new fonts to My Library and activate them yourself"
                } else {
                    "Turn on to use new fonts in other apps right away"
                }
            ),
            "Automatically activate newly installed fonts in the OS so they appear in design apps right away.",
        ),
        setting_box(
            "Preferred download format",
            row![
                format_btn(
                    "Variable",
                    FormatPreference::VariablePreferred,
                    "One file with every weight in between. Best for the web and current design apps."
                ),
                format_btn(
                    "Static",
                    FormatPreference::StaticPreferred,
                    "One file per style. Works everywhere, also in Office and older apps."
                ),
            ]
            .spacing(6),
            "Prefer variable or static font files when online providers offer both.",
        ),
        view_nerd_font_setting(state),
        setting_box(
            "Check for font updates",
            tip(
                on_off(
                    preferences.check_font_updates,
                    Message::ToggleUpdateChecks
                ),
                if preferences.check_font_updates {
                    "Turn off to only look for new versions yourself, in the overview of a font"
                } else {
                    "Turn on to see in My Library which fonts have a new version"
                }
            ),
            "Ask the sources of your installed fonts for new versions once a day. Nothing is replaced until you click Update.",
        ),
        setting_box(
            "Convert .woff2 webfonts on import",
            tip(
                on_off(
                    preferences.convert_woff2_on_import,
                    Message::ToggleConvertWoff2
                ),
                if preferences.convert_woff2_on_import {
                    "Turn off to leave .woff2 files out of imports"
                } else {
                    "Turn on to import web fonts. Windows can't use .woff2 files as they are."
                }
            ),
            "Decompress .woff2 files to desktop .ttf/.otf automatically when dropped into inbox or onto the window.",
        ),
    ]
    .spacing(10)
    .into()
}

fn view_sources_page(state: &AppState) -> Element<'_, Message> {
    let mut providers_col = column![
        text("Toggle sources individually. Tag compatibility indicates whether mood and style tags work consistently in Yafa.")
            .size(12)
            .color(text_muted()),
    ]
    .spacing(10);

    for info in ALL_PROVIDERS {
        let enabled = state.is_provider_enabled(info.id);
        let count = state.cached_count_for_provider(info.id);
        let (badge_label, badge_color, badge_hint) = match info.tag_support {
            ProviderTagSupport::Full => (
                "Full tags",
                active_green(),
                "Can be filtered by category, mood and style",
            ),
            ProviderTagSupport::Curated => {
                ("Curated tags", accent(), "Tags are chosen by hand for Yafa")
            }
            ProviderTagSupport::CategoryOnly => (
                "Category only — no mood tags",
                warn_amber(),
                "These fonts are missing when you filter by mood or style",
            ),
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
                    space::horizontal().width(12),
                ]
                .push(info.website_url.map(|url| {
                    tip(
                        web_link("Website ↗", url),
                        format!("Open the website of {} in your browser", info.display_name),
                    )
                }))
                .push(space::horizontal())
                .push(tip(
                    view_toggle_switch(
                        enabled,
                        "On",
                        "Off",
                        accent(),
                        text_muted(),
                        Message::ToggleProvider(info.id.to_string()),
                    ),
                    if enabled {
                        format!(
                            "Hide fonts from {} in Browse Online. Installed ones stay.",
                            info.display_name
                        )
                    } else {
                        format!("Show fonts from {} in Browse Online", info.display_name)
                    },
                ),)
                .align_y(Alignment::Center),
                row![
                    tip(text(badge_label).size(11).color(badge_color), badge_hint),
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

    providers_col.into()
}

fn view_storage_page(state: &AppState) -> Element<'_, Message> {
    column![
        view_library_setting(state),
        view_preview_cache_setting(state)
    ]
    .spacing(10)
    .into()
}

fn view_library_setting(state: &AppState) -> Element<'_, Message> {
    let folder = match &state.paths {
        Some(paths) => paths.root.to_string_lossy().into_owned(),
        None => "Not configured".to_string(),
    };
    let actions = state.paths.as_ref().map(|paths| {
        row![
            tip(
                label_btn("Change Folder…", 11.0, accent(), 28.0)
                    .on_press(Message::PickNewLibraryFolder)
                    .style(ghost_btn_style(false)),
                "Open another library, or start one in an empty folder. Your fonts are not moved.",
            ),
            tip(
                label_btn("Reveal Folder", 11.0, text_primary(), 28.0)
                    .on_press(Message::RevealPath(paths.root.clone()))
                    .style(ghost_btn_style(false)),
                "Show the folder with your fonts, favorites and collections",
            ),
        ]
        .spacing(6)
    });
    outlined(
        column![
            row![
                text("Library folder").size(14).color(text_primary()),
                space::horizontal(),
            ]
            .push(actions)
            .align_y(Alignment::Center),
            text(folder).size(12).color(text_primary()),
            text("Holds your fonts, favorites, tags and collections. Put it into a synced folder to use it on several computers.")
                .size(11)
                .color(text_muted()),
        ]
        .spacing(6),
    )
}

/// The credit that Flaticon's free license asks for. See `assets/icon/README.md`.
fn icon_credit<'a>() -> Element<'a, Message> {
    let credit = "Letter y icons created by NajmunNahar - Flaticon";
    web_link(credit, ICON_CREDIT_URL)
}

fn web_link<'a>(label: &'a str, url: &str) -> Element<'a, Message> {
    button(text(label).size(11).wrapping(Wrapping::None))
        .padding(0)
        .on_press(Message::OpenExternalUrl(url.to_string()))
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
        let tile = button(
            column![sample, label]
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([5, 5])
        .on_press(Message::SetTheme(theme))
        .style(choice_btn_style(is_chosen));
        tip(tile, theme_hint(theme))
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
        let hint = match icon {
            AppIcon::Tile => "Stands out on a dark taskbar",
            AppIcon::DarkTile => "Stands out on a light taskbar",
            AppIcon::Letter => "Only the letter, with an outline",
        };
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
        let tile = button(
            column![sample, label]
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fixed(110.0))
        .padding([5, 5])
        .on_press(Message::SetIcon(icon))
        .style(choice_btn_style(is_chosen));
        tip(tile, hint)
    });
    outlined(
        row![
            column![
                text("App icon").size(14).color(text_primary()),
                text("For the title bar and the taskbar while Yafa is open. The program file and pinned shortcuts keep their icon.")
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

fn theme_hint(theme: AppTheme) -> &'static str {
    match theme {
        AppTheme::Obsidian => "Black with cream-colored text",
        AppTheme::Graphite => "Neutral dark gray",
        AppTheme::Midnight => "Dark blue",
        AppTheme::Espresso => "Dark brown",
        AppTheme::Paper => "Light and warm, like uncoated paper",
        AppTheme::Daylight => "Light and neutral",
    }
}

/// The entry of the sidebar that is open after the start.
fn view_start_setting<'a>(chosen: StartView) -> Element<'a, Message> {
    let choices = StartView::ALL.map(|view| {
        let label = view.label();
        let color = if view == chosen {
            on_accent()
        } else {
            text_muted()
        };
        let button = label_btn(label, 11.0, color, 28.0)
            .padding([0, 10])
            .on_press(Message::SetStartView(view))
            .style(choice_btn_style(view == chosen));
        tip(button, format!("Open Yafa with {label}"))
    });
    setting_box(
        "Start with",
        row(choices).spacing(6),
        "What you see when you open Yafa. While your library is empty, My Library gives way to Browse Online.",
    )
}

/// How the fonts are arranged in views the user hasn't changed.
fn view_layout_setting(layouts: &ViewLayouts) -> Element<'_, Message> {
    let choices = GridLayout::ALL.map(|layout| {
        let is_chosen = layouts.default == layout;
        let button = choice_btn(
            layout.label(),
            50.0,
            is_chosen,
            Message::SetDefaultLayout(layout),
        );
        tip(button, layout_hint(layout))
    });
    let has_others = layouts.views.values().any(|own| *own != layouts.default);
    let everywhere = has_others.then(|| {
        tip(
            label_btn("Use Everywhere", 11.0, text_primary(), 28.0)
                .on_press(Message::UseDefaultLayoutEverywhere)
                .style(ghost_btn_style(false)),
            "Forget what you chose in single views and show all of them like this",
        )
    });
    setting_box(
        "Default layout",
        row![]
            .push(everywhere)
            .push(space::horizontal().width(4))
            .extend(choices)
            .spacing(6)
            .align_y(Alignment::Center),
        "For views you haven't changed yet. Each one, like My Library or Browse Online, remembers what you last chose in it.",
    )
}

pub(crate) fn layout_hint(layout: GridLayout) -> &'static str {
    match layout {
        GridLayout::List => "One slim line per font, to see many at once",
        GridLayout::OneColumn => "One wide card per row, for long sample texts",
        GridLayout::TwoColumns => "Two cards side by side",
        GridLayout::ThreeColumns => "Three cards side by side",
    }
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
            tip(
                slider(
                    0.0..=f32::from(Appearance::MAX_CONTRAST),
                    contrast,
                    |value| Message::SetContrast(value as u8)
                )
                .step(5.0_f32)
                .width(190)
                .style(accent_slider_style),
                "Drag to the right if gray text is hard to read"
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        "Makes secondary text like this sentence, and the lines around things, stand out more from the background.",
    )
}

/// Chooses which Nerd Fonts builds are installed besides the standard one.
fn view_nerd_font_setting(state: &AppState) -> Element<'_, Message> {
    let extras = &state.yafa_state.preferences.nerd_font_extras;
    let toggle = |label, variant, hint: &'static str| {
        let message = Message::ToggleNerdFontExtra(variant);
        tip(
            choice_btn(label, 68.0, extras.contains(&variant), message),
            hint,
        )
    };
    setting_box(
        "Extra Nerd Fonts builds",
        row![
            toggle(
                "Mono",
                NerdFontVariant::Mono,
                "For terminals that cut off wide icons"
            ),
            toggle(
                "Propo",
                NerdFontVariant::Propo,
                "For text outside of terminals, such as menus and presentations"
            ),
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
        caps = caps.push(tip(
            choice_btn(label, 58.0, cap_mb == mb, Message::SetPreviewCacheCapMb(mb)),
            format!("Keep up to {label} of downloaded previews. The oldest ones go first."),
        ));
    }

    outlined(
        column![
            row![
                text("Preview disk cache").size(14).color(text_primary()),
                space::horizontal(),
                tip(
                    label_btn("Clear Cache", 11.0, text_primary(), 26.0)
                        .on_press(Message::ClearPreviewCache)
                        .style(ghost_btn_style(false)),
                    "Delete downloaded previews. They load again when needed, and your fonts stay."
                ),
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
