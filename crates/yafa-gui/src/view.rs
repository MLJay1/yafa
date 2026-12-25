use std::collections::{HashMap, HashSet};

use iced::mouse::Interaction;
use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, column, container, image, mouse_area, opaque, row, scrollable, slider, space,
    stack, text, text_input,
};
use iced::{Alignment, Background, Color, ContentFit, Element, Length, Padding};
use yafa_core::{ActiveMode, ActiveSelection, LicenseKind};
use yafa_sources::{ALL_PROVIDERS, LocalStatus, ProviderTagSupport};

use crate::state::{
    AppState, CanvasTheme, CardPreviewState, DrawerState, FontCardItem, MAX_FONT_SIZE_PX,
    MIN_FONT_SIZE_PX, Message, NavView, SamplePreset, Screen, SortOrder,
};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, BG_ELEVATED, BG_SURFACE, CREAM, HAIRLINE, HAIRLINE_HOVER, INK_DARK,
    PAPER_LIGHT, TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER, hairline_border, subtle_border,
};

/// Top-level `iced` view builder.
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    state: &'a AppState,
    search_input_id: &Id,
    card_preview_input_id: &Id,
    scrollable_id: &Id,
    card_handles: &'a HashMap<String, image::Handle>,
    card_preview_handle: Option<&'a image::Handle>,
    drawer_handle: Option<&'a image::Handle>,
    glyph_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    match &state.screen {
        Screen::Onboarding {
            folder_input,
            error,
        } => view_onboarding(folder_input, error.as_deref()),
        Screen::Workspace => view_workspace(
            state,
            search_input_id,
            card_preview_input_id,
            scrollable_id,
            card_handles,
            card_preview_handle,
            drawer_handle,
            glyph_handle,
        ),
    }
}

fn view_onboarding<'a>(folder_input: &'a str, error: Option<&'a str>) -> Element<'a, Message> {
    let mut card = column![
        text("yafa").size(40).color(TEXT_PRIMARY),
        text("Yet Another Font App — local-first, cross-platform font studio")
            .size(14)
            .color(TEXT_MUTED),
        space::vertical().height(12),
        text("PORTABLE LIBRARY FOLDER").size(11).color(TEXT_MUTED),
        row![
            text_input("Path to YafaFonts", folder_input)
                .on_input(Message::OnboardingPathChanged)
                .padding(12)
                .width(Length::Fill)
                .style(minimal_input_style),
            button(
                text("Browse…")
                    .size(13)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None)
            )
            .on_press(Message::PickFolderPressed)
            .padding([12, 18])
            .style(ghost_btn_style(false)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text("Fonts live in library/, drops auto-ingest from inbox/, and yafa.toml syncs cleanly across Windows & Linux.")
            .size(12)
            .color(TEXT_MUTED),
    ]
    .spacing(12)
    .max_width(580);

    if let Some(err) = error {
        card = card.push(text(err).size(12).color(WARN_AMBER));
    }

    card = card.push(
        row![
            space::horizontal(),
            button(
                text("Get Started")
                    .size(13)
                    .color(INK_DARK)
                    .wrapping(Wrapping::None)
            )
            .on_press(Message::ConfirmOnboarding)
            .padding([12, 26])
            .style(cream_btn_style()),
        ]
        .align_y(Alignment::Center),
    );

    container(container(card).padding(36).style(|_| container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    }))
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        ..Default::default()
    })
    .into()
}

/// Clean 2-pane workspace (Left Sidebar + Full-Width Center Grid) wrapped in a permanent
/// root `stack!` so floating modals (Font Overview & Settings) block all background input
/// via `opaque(...)` without ever resetting `scrollable` scroll position.
#[allow(clippy::too_many_arguments)]
fn view_workspace<'a>(
    state: &'a AppState,
    search_input_id: &Id,
    card_preview_input_id: &Id,
    scrollable_id: &Id,
    card_handles: &'a HashMap<String, image::Handle>,
    card_preview_handle: Option<&'a image::Handle>,
    drawer_handle: Option<&'a image::Handle>,
    glyph_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let sidebar = view_sidebar(state);
    let controls = view_controls(state, search_input_id);
    let meta_bar = view_meta_bar(state);
    let grid = view_grid(
        state,
        scrollable_id,
        card_preview_input_id,
        card_handles,
        card_preview_handle,
    );

    let center_pane = column![controls, meta_bar, grid]
        .width(Length::Fill)
        .height(Length::Fill);

    let panes = row![sidebar, center_pane]
        .width(Length::Fill)
        .height(Length::Fill);

    let workspace = container(panes)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASE)),
            ..Default::default()
        });

    let mut root_layers = stack![workspace].width(Length::Fill).height(Length::Fill);

    if let Some(drawer) = &state.drawer {
        root_layers = root_layers.push(view_overview_modal(
            state,
            drawer,
            drawer_handle,
            glyph_handle,
        ));
    }

    if state.show_settings {
        root_layers = root_layers.push(view_settings_modal(state));
    }

    root_layers.into()
}

fn view_sidebar(state: &AppState) -> Element<'_, Message> {
    let active_count = state.yafa_state.active.len();
    let online_count = state.online_families.len();
    let library_count = state.local_families.len();
    let system_count = {
        let mut set = HashSet::new();
        for f in &state.system_fonts {
            set.insert(f.family_name.as_str());
        }
        set.len()
    };

    let nav_item = |label: &'static str, count: usize, target: NavView| {
        let active = state.active_view == target && !state.favorites_only;
        let fg = if active { INK_DARK } else { TEXT_PRIMARY };
        let muted = if active { INK_DARK } else { TEXT_MUTED };
        button(
            row![
                text(label).size(13).color(fg).wrapping(Wrapping::None),
                space::horizontal(),
                text(format!("{count}"))
                    .size(11)
                    .color(muted)
                    .wrapping(Wrapping::None),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fixed(38.0))
        .padding([8, 14])
        .on_press(Message::SelectView(target))
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if active {
                CREAM
            } else if matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            })),
            text_color: fg,
            border: hairline_border(if active { CREAM } else { HAIRLINE }),
            ..Default::default()
        })
    };

    let fav_active = state.favorites_only;
    let fav_btn = button(
        row![
            text("Favorites")
                .size(13)
                .color(if fav_active { INK_DARK } else { TEXT_PRIMARY })
                .wrapping(Wrapping::None),
            space::horizontal(),
            text(format!("★ {}", state.yafa_state.favorites.len()))
                .size(11)
                .color(if fav_active { INK_DARK } else { CREAM })
                .wrapping(Wrapping::None),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(38.0))
    .padding([8, 14])
    .on_press(Message::ToggleFavoritesOnly)
    .style(move |_, status| button::Style {
        background: Some(Background::Color(if fav_active {
            CREAM
        } else if matches!(status, button::Status::Hovered) {
            BG_ELEVATED
        } else {
            BG_BASE
        })),
        text_color: if fav_active { INK_DARK } else { TEXT_PRIMARY },
        border: hairline_border(if fav_active { CREAM } else { HAIRLINE }),
        ..Default::default()
    });

    let mut collections_col = column![
        text("COLLECTIONS").size(10).color(TEXT_MUTED),
        button(
            text("All Fonts")
                .size(12)
                .color(if state.selected_collection.is_none() {
                    CREAM
                } else {
                    TEXT_MUTED
                })
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fixed(30.0))
        .padding([6, 10])
        .on_press(Message::SelectCollection(None))
        .style(ghost_btn_style(state.selected_collection.is_none())),
    ]
    .spacing(4);

    for (name, members) in &state.yafa_state.collections {
        let is_selected = state.selected_collection.as_deref() == Some(name.as_str());
        collections_col = collections_col.push(
            button(
                row![
                    text(name)
                        .size(12)
                        .color(if is_selected { CREAM } else { TEXT_MUTED })
                        .wrapping(Wrapping::None),
                    space::horizontal(),
                    text(format!("{}", members.len()))
                        .size(10)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(30.0))
            .padding([6, 10])
            .on_press(Message::SelectCollection(Some(name.clone())))
            .style(ghost_btn_style(is_selected)),
        );
    }

    let create_col = row![
        text_input("New collection…", &state.new_collection_input)
            .on_input(Message::NewCollectionInputChanged)
            .on_submit(Message::CreateCollection)
            .size(12)
            .padding([6, 8])
            .width(Length::Fill)
            .style(minimal_input_style),
        button(
            text("+")
                .size(13)
                .color(TEXT_PRIMARY)
                .wrapping(Wrapping::None)
        )
        .on_press(Message::CreateCollection)
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(30.0))
        .padding([5, 10])
        .style(ghost_btn_style(false)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    // Fixed single-line height + Wrapping::None guarantees zero layout shift between states.
    let refresh_label = if state.is_syncing_catalog {
        "Syncing…"
    } else {
        "Refresh"
    };

    let status_text = state.status_banner.as_deref().unwrap_or("Ready");

    let sidebar_col = column![
        row![
            text("yafa").size(26).color(TEXT_PRIMARY),
            space::horizontal(),
            text("studio").size(11).color(TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
        space::vertical().height(10),
        nav_item("Browse Online", online_count, NavView::BrowseOnline),
        nav_item("My Library", library_count, NavView::MyLibrary),
        nav_item("Active", active_count, NavView::Active),
        nav_item("System", system_count, NavView::System),
        fav_btn,
        space::vertical().height(14),
        scrollable(collections_col).height(Length::Fill),
        create_col,
        space::vertical().height(10),
        container(text(status_text).size(11).color(TEXT_MUTED)).height(Length::Fixed(30.0)),
        row![
            button(
                container(
                    text("Settings")
                        .size(12)
                        .color(TEXT_PRIMARY)
                        .wrapping(Wrapping::None)
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
            )
            .width(Length::Fill)
            .height(Length::Fixed(36.0))
            .padding([0, 8])
            .on_press(Message::ToggleSettings)
            .style(ghost_btn_style(state.show_settings)),
            button(
                container(
                    text(refresh_label)
                        .size(12)
                        .color(if state.is_syncing_catalog {
                            CREAM
                        } else {
                            TEXT_PRIMARY
                        })
                        .wrapping(Wrapping::None)
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
            )
            .width(Length::Fill)
            .height(Length::Fixed(36.0))
            .padding([0, 8])
            .on_press(Message::RefreshCatalogPressed)
            .style(ghost_btn_style(state.is_syncing_catalog)),
        ]
        .spacing(6),
    ]
    .spacing(6)
    .height(Length::Fill);

    container(sidebar_col)
        .width(232)
        .height(Length::Fill)
        .padding(16)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASE)),
            border: hairline_border(HAIRLINE),
            ..Default::default()
        })
        .into()
}

fn view_controls<'a>(state: &'a AppState, search_input_id: &Id) -> Element<'a, Message> {
    // Row 1: Search | Fixed-width Exact/Fuzzy | Fixed-width Commercial-safe | Size slider
    let search = text_input(
        "Search fonts, \"exact phrase\", or tags (e.g. nova serif)…",
        &state.search_query,
    )
    .id(search_input_id.clone())
    .on_input(Message::SearchChanged)
    .size(13)
    .padding([10, 14])
    .width(Length::FillPortion(4))
    .style(minimal_input_style);

    let exact_active = state.search_exact;
    let exact_btn = button(
        container(
            text(if exact_active { "Exact" } else { "Fuzzy" })
                .size(11)
                .color(if exact_active { INK_DARK } else { TEXT_MUTED })
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(64.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .on_press(Message::ToggleSearchExact)
    .style(move |_, status| button::Style {
        background: Some(Background::Color(if exact_active {
            CREAM
        } else if matches!(status, button::Status::Hovered) {
            BG_ELEVATED
        } else {
            BG_BASE
        })),
        text_color: if exact_active { INK_DARK } else { TEXT_MUTED },
        border: subtle_border(if exact_active { CREAM } else { HAIRLINE }),
        ..Default::default()
    });

    let safe_active = state.commercial_safe_only;
    let safe_btn = button(
        container(
            text(if safe_active {
                "Commercial-safe"
            } else {
                "All licenses"
            })
            .size(11)
            .color(if safe_active {
                ACTIVE_GREEN
            } else {
                WARN_AMBER
            })
            .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(122.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .on_press(Message::ToggleCommercialSafe)
    .style(ghost_btn_style(false));

    let size_control = row![
        text(format!("{:.0}px", state.font_size_px))
            .size(12)
            .color(TEXT_PRIMARY)
            .wrapping(Wrapping::None)
            .width(42),
        slider(
            MIN_FONT_SIZE_PX..=MAX_FONT_SIZE_PX,
            state.font_size_px,
            Message::FontSizeChanged
        )
        .step(1.0_f32)
        .width(150),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let row1 = container(
        row![search, exact_btn, safe_btn, size_control]
            .spacing(10)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([6, 16]))
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    });

    // Row 2: Your Text | Presets | Columns (1/2/3) | Fixed-width Canvas | Reset All
    let sample = text_input("Your Text", &state.sample_text)
        .on_input(Message::SampleTextChanged)
        .size(13)
        .padding([10, 14])
        .width(Length::FillPortion(3))
        .style(minimal_input_style);

    let preset_btn = |label: &'static str, target: SamplePreset| {
        let active = state.sample_preset == target;
        button(
            text(label)
                .size(12)
                .color(if active { CREAM } else { TEXT_MUTED })
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(30.0))
        .padding([6, 9])
        .on_press(Message::SelectSamplePreset(target))
        .style(transparent_btn_style())
    };

    let col_btn = |n: u8| {
        let active = state.grid_columns == n;
        button(
            container(
                text(format!("{n} col"))
                    .size(11)
                    .color(if active { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(46.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .on_press(Message::SetGridColumns(n))
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if active {
                CREAM
            } else if matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            })),
            text_color: if active { INK_DARK } else { TEXT_MUTED },
            border: subtle_border(if active { CREAM } else { HAIRLINE }),
            ..Default::default()
        })
    };

    let canvas_label = match state.canvas_theme {
        CanvasTheme::Dark => "◐ Dark",
        CanvasTheme::Light => "◑ Light",
    };
    let canvas_btn = button(
        container(
            text(canvas_label)
                .size(12)
                .color(CREAM)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(78.0))
    .height(Length::Fixed(28.0))
    .padding(0)
    .on_press(Message::ToggleCanvasTheme)
    .style(ghost_btn_style(false));

    let reset_btn = button(
        text("Reset All")
            .size(12)
            .color(TEXT_MUTED)
            .wrapping(Wrapping::None),
    )
    .height(Length::Fixed(28.0))
    .padding([5, 10])
    .on_press(Message::ResetFilters)
    .style(transparent_btn_style());

    let row2 = container(
        row![
            sample,
            preset_btn("Names", SamplePreset::Names),
            preset_btn("Headline", SamplePreset::Headline),
            preset_btn("Pangram", SamplePreset::Pangram),
            row![col_btn(1), col_btn(2), col_btn(3)].spacing(4),
            canvas_btn,
            reset_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([6, 16]))
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    });

    column![row1, row2].width(Length::Fill).into()
}

fn view_meta_bar(state: &AppState) -> Element<'_, Message> {
    let count = state.filtered_cards().len();

    let mut chips = row![
        text(format!("{count}"))
            .size(16)
            .color(TEXT_PRIMARY)
            .wrapping(Wrapping::None)
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    chips = chips.push(space::horizontal().width(8));

    // Data-driven populated tags with real counts — zero dead 0-font tags!
    for (tag, tag_count) in state.available_tags.iter().take(12) {
        let active = state.selected_tags.contains(tag.as_str());
        let label = format!("{tag} · {tag_count}");
        chips = chips.push(
            button(
                text(label)
                    .size(11)
                    .color(if active { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(24.0))
            .padding([3, 8])
            .on_press(Message::ToggleTag(tag.clone()))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if active {
                    CREAM
                } else if matches!(status, button::Status::Hovered) {
                    BG_ELEVATED
                } else {
                    BG_BASE
                })),
                text_color: if active { INK_DARK } else { TEXT_MUTED },
                border: subtle_border(if active { CREAM } else { HAIRLINE }),
                ..Default::default()
            }),
        );
    }

    let mut sort_row = row![
        text("Sort")
            .size(11)
            .color(TEXT_MUTED)
            .wrapping(Wrapping::None)
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    for &order in SortOrder::ALL {
        let active = state.sort_order == order;
        let label = if order == SortOrder::Random && active {
            "Random ↻"
        } else {
            order.label()
        };
        let mut btn = button(
            container(
                text(label)
                    .size(11)
                    .color(if active { CREAM } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .height(Length::Fixed(24.0))
        .padding([2, 6])
        .on_press(Message::SetSortOrder(order))
        .style(transparent_btn_style());
        if order == SortOrder::Random {
            btn = btn.width(Length::Fixed(68.0));
        }
        sort_row = sort_row.push(btn);
    }

    sort_row = sort_row.push(
        button(
            container(
                text("↑")
                    .size(12)
                    .color(if state.scroll_offset_y > 80.0 {
                        CREAM
                    } else {
                        TEXT_MUTED
                    })
                    .wrapping(Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .on_press(Message::ScrollToTop)
        .style(ghost_btn_style(false)),
    );

    let tag_strip = scrollable(chips)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::hidden(),
        ))
        .width(Length::Fill);

    container(
        row![tag_strip, sort_row]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 16])
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    })
    .into()
}

fn view_grid<'a>(
    state: &'a AppState,
    scrollable_id: &Id,
    card_preview_input_id: &Id,
    card_handles: &'a HashMap<String, image::Handle>,
    card_preview_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let cards = state.filtered_cards();
    if cards.is_empty() {
        return container(
            column![
                text("No matching fonts").size(18).color(TEXT_PRIMARY),
                text("Try clearing filters, switching from Exact to Fuzzy search, or enabling providers in Settings.")
                    .size(12)
                    .color(TEXT_MUTED),
                button(text("Reset All").size(12).color(INK_DARK).wrapping(Wrapping::None))
                    .padding([8, 18])
                    .on_press(Message::ResetFilters)
                    .style(cream_btn_style()),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    let cols = state.grid_columns.clamp(1, 3) as usize;
    let total_rows = cards.len().div_ceil(cols);
    let row_range = state.visible_row_range(cards.len());
    let card_h = state.card_height();
    let top_pad = row_range.start as f32 * card_h;
    let bottom_pad = total_rows.saturating_sub(row_range.end) as f32 * card_h;

    let mut list_col = column![space::vertical().height(top_pad)]
        .spacing(0)
        .width(Length::Fill);

    for r in row_range {
        let start = r * cols;
        let end = (start + cols).min(cards.len());
        let mut grid_row = row![].spacing(0).width(Length::Fill);
        for card in &cards[start..end] {
            if let Some(preview) = &state.active_preview
                && preview.card_id == card.id
            {
                grid_row = grid_row.push(view_active_preview_card(
                    state,
                    card,
                    preview,
                    card_preview_input_id,
                    card_preview_handle.or_else(|| card_handles.get(&card.id)),
                ));
            } else {
                grid_row = grid_row.push(view_card(state, card, card_handles.get(&card.id)));
            }
        }
        for _ in end..start + cols {
            grid_row = grid_row.push(
                container(space::horizontal())
                    .width(Length::Fill)
                    .height(Length::Fixed(card_h)),
            );
        }
        list_col = list_col.push(grid_row);
    }

    list_col = list_col.push(space::vertical().height(bottom_pad));

    scrollable(list_col)
        .id(scrollable_id.clone())
        .height(Length::Fill)
        .width(Length::Fill)
        .on_scroll(|viewport| Message::ViewportScrolled {
            offset_y: viewport.absolute_offset().y,
            viewport_height: viewport.bounds().height,
        })
        .into()
}

/// Standard grid card:
/// - Clicking the **top headline bar / font name** opens the Floating Font Overview modal.
/// - Clicking the **specimen body** starts Fontshare-style Inline Live Preview inside the card.
fn view_card<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    cached_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let is_hovered = state.hovered_card.as_deref() == Some(card.id.as_str());
    let card_h = state.card_height();
    let preview_h = state.preview_area_height();

    let border_color = if is_hovered { HAIRLINE_HOVER } else { HAIRLINE };
    let meta_color = if is_hovered { TEXT_PRIMARY } else { TEXT_MUTED };

    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };

    let fav_btn = button(
        text(if card.is_favorite { "★" } else { "☆" })
            .size(12)
            .color(if card.is_favorite { CREAM } else { meta_color })
            .wrapping(Wrapping::None),
    )
    .padding([0, 4])
    .on_press(Message::ToggleFavorite(card.slug.clone()))
    .style(transparent_btn_style());

    let mut right_meta = row![
        text(format!(
            "{} style{}",
            card.style_count,
            if card.style_count == 1 { "" } else { "s" }
        ))
        .size(11)
        .color(meta_color)
        .wrapping(Wrapping::None),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if card.is_variable {
        right_meta = right_meta.push(
            text("Variable")
                .size(11)
                .color(meta_color)
                .wrapping(Wrapping::None),
        );
    }

    // Top headline space opens the floating Font Overview modal.
    let header_bar = mouse_area(
        container(
            row![
                text(&card.name)
                    .size(12)
                    .color(meta_color)
                    .wrapping(Wrapping::None),
                fav_btn,
                space::horizontal(),
                right_meta,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([2, 0]),
    )
    .on_press(Message::OpenDrawer(card.slug.clone()))
    .interaction(Interaction::Pointer);

    let preview_content: Element<'a, Message> = if let Some(handle) = cached_handle {
        image(handle.clone())
            .height(Length::Fixed((preview_h - 4.0).max(20.0)))
            .width(Length::Fill)
            .content_fit(ContentFit::ScaleDown)
            .into()
    } else {
        text(state.display_text_for_card(&card.name))
            .size((state.font_size_px * 0.72).clamp(16.0, 56.0))
            .color(match state.canvas_theme {
                CanvasTheme::Dark => TEXT_PRIMARY,
                CanvasTheme::Light => INK_DARK,
            })
            .into()
    };

    // Clicking the card's specimen body activates Fontshare-style inline live preview.
    let preview_box = mouse_area(
        container(preview_content)
            .width(Length::Fill)
            .height(Length::Fixed(preview_h))
            .align_y(Alignment::Center)
            .align_x(Alignment::Start),
    )
    .on_press(Message::ActivateCardPreview(card.id.clone()))
    .interaction(Interaction::Text);

    let foundry_label = card
        .foundry
        .as_deref()
        .or(card.designer.as_deref())
        .unwrap_or(&card.source_name);

    let is_installing = state.installing_slugs.contains(&card.slug);

    // Fixed-height, single-line action button so state changes never shift card layout.
    let action_btn: Element<'a, Message> = match (card.source_view, card.local_status) {
        (NavView::System, _) => container(
            text("System")
                .size(11)
                .color(meta_color)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .align_y(Alignment::Center)
        .into(),
        (NavView::BrowseOnline, LocalStatus::NotInstalled) => button(
            text(if is_installing {
                "Installing…"
            } else {
                "Install"
            })
            .size(11)
            .color(if is_installing || is_hovered {
                CREAM
            } else {
                TEXT_MUTED
            })
            .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([2, 8])
        .on_press(Message::InstallOnlineFamily(card.slug.clone()))
        .style(transparent_btn_style())
        .into(),
        (_, LocalStatus::Active) => button(
            text("Active")
                .size(11)
                .color(ACTIVE_GREEN)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([2, 8])
        .on_press(Message::ToggleFamilyActive(card.slug.clone()))
        .style(transparent_btn_style())
        .into(),
        _ => button(
            text("Activate")
                .size(11)
                .color(if is_hovered { CREAM } else { TEXT_MUTED })
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([2, 8])
        .on_press(Message::ToggleFamilyActive(card.slug.clone()))
        .style(transparent_btn_style())
        .into(),
    };

    let footer_row = row![
        text(format!("By {foundry_label}"))
            .size(11)
            .color(meta_color)
            .wrapping(Wrapping::None),
        space::horizontal(),
        action_btn,
    ]
    .align_y(Alignment::Center);

    let inner = container(
        column![header_bar, preview_box, footer_row]
            .spacing(6)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(card_h))
    .padding(Padding::from([14, 20]))
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas_bg)),
        border: hairline_border(border_color),
        ..Default::default()
    });

    mouse_area(inner)
        .on_enter(Message::CardHovered(Some(card.id.clone())))
        .on_exit(Message::CardHovered(None))
        .into()
}

/// Fontshare-style inline live preview active inside a single card.
fn view_active_preview_card<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    preview: &'a CardPreviewState,
    input_id: &Id,
    handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let card_h = state.card_height();
    let preview_h = state.preview_area_height();
    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };
    let fg = match state.canvas_theme {
        CanvasTheme::Dark => CREAM,
        CanvasTheme::Light => INK_DARK,
    };

    let style_label = if preview.styles.len() > 1 {
        format!("{} ◄", preview.active_style_label())
    } else {
        preview.active_style_label().to_string()
    };

    let mut top_bar = row![
        button(
            text(style_label)
                .size(12)
                .color(fg)
                .wrapping(Wrapping::None)
        )
        .height(Length::Fixed(22.0))
        .padding([1, 4])
        .on_press(Message::CardPreviewCycleStyle)
        .style(transparent_btn_style()),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some((min_w, cur_w, max_w)) = preview.weight_axis {
        top_bar = top_bar.push(
            row![
                text("Weight").size(11).color(fg).wrapping(Wrapping::None),
                slider(min_w..=max_w, cur_w, Message::CardPreviewWeightChanged)
                    .step(1.0_f32)
                    .width(120),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    top_bar = top_bar.push(
        button(
            text("✕")
                .size(12)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([1, 6])
        .on_press(Message::CloseCardPreview)
        .style(transparent_btn_style()),
    );

    let specimen_img_h = (preview_h - 30.0).max(20.0);
    let rendered_specimen: Element<'a, Message> = if let Some(h) = handle {
        image(h.clone())
            .height(Length::Fixed(specimen_img_h))
            .width(Length::Fill)
            .content_fit(ContentFit::ScaleDown)
            .into()
    } else {
        text(if preview.text.trim().is_empty() {
            &preview.font_name
        } else {
            &preview.text
        })
        .size((state.font_size_px * 0.65).clamp(15.0, 44.0))
        .color(fg)
        .into()
    };

    let live_input = text_input("Type your own text…", &preview.text)
        .id(input_id.clone())
        .on_input(Message::CardPreviewTextChanged)
        .size(12)
        .padding([3, 8])
        .width(Length::Fill)
        .style(inline_preview_input_style(state.canvas_theme));

    let center_box = container(
        column![
            container(rendered_specimen)
                .width(Length::Fill)
                .height(Length::Fixed(specimen_img_h))
                .align_y(Alignment::Center)
                .align_x(Alignment::Start),
            live_input,
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .height(Length::Fixed(preview_h));

    let bottom_bar = row![
        button(
            text("Apply to All")
                .size(11)
                .color(fg)
                .wrapping(Wrapping::None)
        )
        .height(Length::Fixed(22.0))
        .padding([2, 4])
        .on_press(Message::CardPreviewApplyToAll)
        .style(transparent_btn_style()),
        button(text("Reset").size(11).color(fg).wrapping(Wrapping::None))
            .height(Length::Fixed(22.0))
            .padding([2, 6])
            .on_press(Message::CardPreviewReset)
            .style(transparent_btn_style()),
        space::horizontal(),
        button(
            text("View Family")
                .size(11)
                .color(fg)
                .wrapping(Wrapping::None)
        )
        .height(Length::Fixed(22.0))
        .padding([2, 6])
        .on_press(Message::OpenDrawer(card.slug.clone()))
        .style(transparent_btn_style()),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    container(
        column![top_bar, center_box, bottom_bar]
            .spacing(6)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(card_h))
    .padding(Padding::from([14, 20]))
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas_bg)),
        border: hairline_border(CREAM),
        ..Default::default()
    })
    .into()
}

/// Centered floating Font Overview modal (breathable, scrollable, generous whitespace)
/// rendered over an `opaque` dimmed backdrop that disables all background input.
fn view_overview_modal<'a>(
    state: &'a AppState,
    drawer: &'a DrawerState,
    drawer_handle: Option<&'a image::Handle>,
    glyph_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let is_fav = state.yafa_state.favorites.contains(&drawer.slug);
    let is_active = state.yafa_state.active.contains_key(&drawer.slug);
    let is_installing = state.installing_slugs.contains(&drawer.slug);
    let foundry_label = drawer
        .foundry
        .as_deref()
        .or(drawer.designer.as_deref())
        .unwrap_or("Unknown Foundry");

    // --- Top Header ---
    let mut subtitle_bits = vec![
        format!("By {foundry_label}"),
        drawer.source_name.clone(),
        license_label(drawer.license).to_string(),
    ];
    if let Some(insp) = &drawer.inspection {
        subtitle_bits.push(format!("{} glyphs", insp.glyph_count));
    }

    let mut header_actions = row![
        button(
            container(
                text(if is_fav { "★ Saved" } else { "☆ Save" })
                    .size(12)
                    .color(if is_fav { INK_DARK } else { TEXT_PRIMARY })
                    .wrapping(Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(86.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .on_press(Message::ToggleFavorite(drawer.slug.clone()))
        .style(move |_, status| button::Style {
            background: Some(Background::Color(if is_fav {
                CREAM
            } else if matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            })),
            text_color: if is_fav { INK_DARK } else { TEXT_PRIMARY },
            border: hairline_border(if is_fav { CREAM } else { HAIRLINE }),
            ..Default::default()
        }),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if drawer.is_installed {
        header_actions = header_actions.push(
            button(
                container(
                    text(if is_active { "Active" } else { "Activate" })
                        .size(12)
                        .color(if is_active { ACTIVE_GREEN } else { INK_DARK })
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(104.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::ToggleFamilyActive(drawer.slug.clone()))
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if is_active {
                    BG_BASE
                } else if matches!(status, button::Status::Hovered) {
                    TEXT_PRIMARY
                } else {
                    CREAM
                })),
                text_color: if is_active { ACTIVE_GREEN } else { INK_DARK },
                border: hairline_border(if is_active { ACTIVE_GREEN } else { CREAM }),
                ..Default::default()
            }),
        );
        // Reveal in Folder ONLY appears when the font is locally installed.
        header_actions = header_actions.push(
            button(
                container(
                    text("Reveal in Folder")
                        .size(12)
                        .color(TEXT_PRIMARY)
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(128.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::RevealInFolder(drawer.slug.clone()))
            .style(ghost_btn_style(false)),
        );
    } else if !drawer.offers.is_empty() {
        header_actions = header_actions.push(
            button(
                container(
                    text(if is_installing {
                        "Installing…"
                    } else {
                        "Install Family"
                    })
                    .size(12)
                    .color(INK_DARK)
                    .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(122.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::InstallOnlineFamily(drawer.slug.clone()))
            .style(cream_btn_style()),
        );
    }

    if let Some(url) = &drawer.source_url {
        header_actions = header_actions.push(
            button(
                container(
                    text("Source ↗")
                        .size(12)
                        .color(CREAM)
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(86.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::OpenExternalUrl(url.clone()))
            .style(ghost_btn_style(false)),
        );
    }

    header_actions = header_actions.push(
        button(
            container(
                text("✕")
                    .size(14)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .on_press(Message::CloseDrawer)
        .style(ghost_btn_style(false)),
    );

    let header = row![
        column![
            text(&drawer.name).size(30).color(TEXT_PRIMARY),
            text(subtitle_bits.join("  ·  ")).size(12).color(TEXT_MUTED),
        ]
        .spacing(6),
        space::horizontal(),
        header_actions,
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    // --- Live Specimen Playground ---
    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };
    let preview: Element<'a, Message> = if let Some(handle) = drawer_handle {
        image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fixed(140.0))
            .content_fit(ContentFit::ScaleDown)
            .into()
    } else {
        text(&drawer.modal_text)
            .size(drawer.modal_size_px.clamp(22.0, 64.0))
            .color(match state.canvas_theme {
                CanvasTheme::Dark => TEXT_PRIMARY,
                CanvasTheme::Light => INK_DARK,
            })
            .into()
    };

    let specimen_section = column![
        container(preview)
            .width(Length::Fill)
            .height(Length::Fixed(168.0))
            .padding([18, 24])
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(canvas_bg)),
                border: hairline_border(HAIRLINE),
                ..Default::default()
            }),
        row![
            text_input("Type specimen text…", &drawer.modal_text)
                .on_input(Message::ModalTextChanged)
                .size(13)
                .padding([10, 14])
                .width(Length::Fill)
                .style(minimal_input_style),
            text(format!("{:.0}px", drawer.modal_size_px))
                .size(12)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None)
                .width(44),
            slider(
                18.0_f32..=120.0_f32,
                drawer.modal_size_px,
                Message::ModalFontSizeChanged
            )
            .step(1.0_f32)
            .width(160),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    let mut body = column![header, section_divider(), specimen_section].spacing(22);

    // --- Variable Axes Sliders ---
    if !drawer.axes.is_empty() {
        let mut axes_grid = column![
            row![
                text("VARIABLE AXES").size(11).color(TEXT_MUTED),
                space::horizontal(),
                button(
                    text("Reset Axes")
                        .size(11)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None)
                )
                .height(Length::Fixed(24.0))
                .padding([3, 10])
                .on_press(Message::ResetAxes)
                .style(ghost_btn_style(false)),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(12);

        for axis in &drawer.axes {
            let current = drawer
                .axis_values
                .get(&axis.tag)
                .copied()
                .unwrap_or(axis.default_value);
            let label = axis.name.as_deref().unwrap_or(&axis.tag);
            let tag = axis.tag.clone();
            let max = if axis.max_value <= axis.min_value {
                axis.min_value + 1.0
            } else {
                axis.max_value
            };
            axes_grid = axes_grid.push(
                row![
                    text(format!("{label} ({})", axis.tag))
                        .size(12)
                        .color(TEXT_PRIMARY)
                        .width(170),
                    slider(axis.min_value..=max, current, move |v| {
                        Message::AxisChanged {
                            tag: tag.clone(),
                            value: v,
                        }
                    })
                    .step(1.0_f32)
                    .width(Length::Fill),
                    text(format!("{current:.0}"))
                        .size(12)
                        .color(CREAM)
                        .width(48),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            );
        }
        body = body.push(section_divider()).push(axes_grid);
    }

    // --- OpenType Features & Alternate Glyphs ---
    if let Some(insp) = &drawer.inspection
        && !insp.features.is_empty()
    {
        let mut feat_rows = column![
            text("OPENTYPE FEATURES & ALTERNATE GLYPHS")
                .size(11)
                .color(TEXT_MUTED),
            text("Toggle stylistic sets, ligatures, small caps, figures, and alternates live.")
                .size(11)
                .color(TEXT_MUTED),
        ]
        .spacing(10);

        for chunk in insp.features.chunks(4) {
            let mut r = row![].spacing(8);
            for feat in chunk {
                let enabled = drawer
                    .feature_overrides
                    .get(&feat.tag)
                    .copied()
                    .unwrap_or(feat.default_enabled);
                r = r.push(
                    button(
                        row![
                            text(&feat.tag)
                                .size(11)
                                .color(if enabled { INK_DARK } else { CREAM })
                                .wrapping(Wrapping::None),
                            text(&feat.label)
                                .size(11)
                                .color(if enabled { INK_DARK } else { TEXT_MUTED })
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .height(Length::Fixed(30.0))
                    .padding([5, 10])
                    .on_press(Message::ToggleOpenTypeFeature(feat.tag.clone()))
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(if enabled {
                            CREAM
                        } else if matches!(status, button::Status::Hovered) {
                            BG_ELEVATED
                        } else {
                            BG_BASE
                        })),
                        text_color: if enabled { INK_DARK } else { TEXT_PRIMARY },
                        border: subtle_border(if enabled { CREAM } else { HAIRLINE }),
                        ..Default::default()
                    }),
                );
            }
            feat_rows = feat_rows.push(r);
        }

        body = body.push(section_divider()).push(feat_rows);
    }

    // --- Family Styles / Waterfall ---
    if !drawer.styles.is_empty() || !drawer.files.is_empty() {
        let mut styles_section = column![
            text(format!(
                "FAMILY STYLES ({})",
                if !drawer.files.is_empty() {
                    drawer.files.len()
                } else {
                    drawer.styles.len()
                }
            ))
            .size(11)
            .color(TEXT_MUTED),
        ]
        .spacing(10);

        if !drawer.files.is_empty() {
            for (idx, file) in drawer.files.iter().enumerate() {
                let is_selected = idx == drawer.selected_style_idx;
                let file_active = match state.yafa_state.active.get(&drawer.slug) {
                    Some(ActiveSelection::Mode(ActiveMode::All)) => true,
                    Some(ActiveSelection::Files(set)) => set.contains(&file.filename),
                    None => false,
                };
                styles_section = styles_section.push(
                    container(
                        row![
                            button(
                                row![
                                    text(&file.subfamily).size(13).color(if is_selected {
                                        CREAM
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                    text(format!(
                                        "{} · {}",
                                        file.weight,
                                        file.format.as_str().to_uppercase()
                                    ))
                                    .size(11)
                                    .color(TEXT_MUTED),
                                ]
                                .spacing(10)
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([4, 6])
                            .on_press(Message::SelectModalStyle(idx))
                            .style(transparent_btn_style()),
                            button(
                                container(
                                    text(if file_active { "Active" } else { "Off" })
                                        .size(11)
                                        .color(if file_active {
                                            ACTIVE_GREEN
                                        } else {
                                            TEXT_MUTED
                                        })
                                        .wrapping(Wrapping::None),
                                )
                                .width(Length::Fill)
                                .height(Length::Fill)
                                .center_x(Length::Fill)
                                .center_y(Length::Fill),
                            )
                            .width(Length::Fixed(64.0))
                            .height(Length::Fixed(26.0))
                            .padding(0)
                            .on_press(Message::ToggleFileActive {
                                slug: drawer.slug.clone(),
                                filename: file.filename.clone(),
                            })
                            .style(ghost_btn_style(false)),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 12])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if is_selected {
                            BG_ELEVATED
                        } else {
                            BG_BASE
                        })),
                        border: hairline_border(if is_selected { CREAM } else { HAIRLINE }),
                        ..Default::default()
                    }),
                );
            }
        } else {
            for chunk in drawer.styles.chunks(4) {
                let base_idx = chunk.as_ptr() as usize - drawer.styles.as_ptr() as usize;
                let base_i = base_idx / std::mem::size_of::<crate::state::PreviewStyleOption>();
                let mut r = row![].spacing(8);
                for (offset, st) in chunk.iter().enumerate() {
                    let idx = base_i + offset;
                    let selected = idx == drawer.selected_style_idx;
                    r = r.push(
                        button(
                            text(&st.label)
                                .size(12)
                                .color(if selected { INK_DARK } else { TEXT_PRIMARY })
                                .wrapping(Wrapping::None),
                        )
                        .height(Length::Fixed(32.0))
                        .padding([6, 12])
                        .on_press(Message::SelectModalStyle(idx))
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(if selected {
                                CREAM
                            } else if matches!(status, button::Status::Hovered) {
                                BG_ELEVATED
                            } else {
                                BG_BASE
                            })),
                            text_color: if selected { INK_DARK } else { TEXT_PRIMARY },
                            border: hairline_border(if selected { CREAM } else { HAIRLINE }),
                            ..Default::default()
                        }),
                    );
                }
                styles_section = styles_section.push(r);
            }
        }

        body = body.push(section_divider()).push(styles_section);
    }

    // --- Character Set & Glyph Map ---
    if let Some(insp) = &drawer.inspection
        && !insp.charset_groups.is_empty()
    {
        let mut group_tabs = row![].spacing(6);
        for (idx, grp) in insp.charset_groups.iter().enumerate() {
            let active = idx == drawer.selected_charset_idx;
            group_tabs = group_tabs.push(
                button(
                    text(&grp.label)
                        .size(11)
                        .color(if active { INK_DARK } else { TEXT_MUTED })
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(26.0))
                .padding([4, 10])
                .on_press(Message::SelectCharsetGroup(idx))
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(if active {
                        CREAM
                    } else if matches!(status, button::Status::Hovered) {
                        BG_ELEVATED
                    } else {
                        BG_BASE
                    })),
                    text_color: if active { INK_DARK } else { TEXT_MUTED },
                    border: subtle_border(if active { CREAM } else { HAIRLINE }),
                    ..Default::default()
                }),
            );
        }

        let glyph_visual: Element<'a, Message> = if let Some(gh) = glyph_handle {
            image(gh.clone())
                .width(Length::Fill)
                .height(Length::Fixed(56.0))
                .content_fit(ContentFit::ScaleDown)
                .into()
        } else if let Some(grp) = insp.charset_groups.get(drawer.selected_charset_idx) {
            text(&grp.sample).size(18).color(TEXT_PRIMARY).into()
        } else {
            space::vertical().height(1).into()
        };

        let charset_section = column![
            row![
                text("CHARACTER SET & GLYPHS").size(11).color(TEXT_MUTED),
                space::horizontal(),
                group_tabs,
            ]
            .align_y(Alignment::Center),
            container(glyph_visual)
                .width(Length::Fill)
                .padding([16, 20])
                .style(move |_| container::Style {
                    background: Some(Background::Color(canvas_bg)),
                    border: hairline_border(HAIRLINE),
                    ..Default::default()
                }),
        ]
        .spacing(12);

        body = body.push(section_divider()).push(charset_section);
    }

    // --- Metadata, Alternative Sources, Collections & Custom Tags ---
    let mut left_meta = column![
        text("DETAILS & SOURCES").size(11).color(TEXT_MUTED),
        meta_kv("FOUNDRY", foundry_label),
        meta_kv("SOURCE", &drawer.source_name),
        meta_kv("LICENSE", license_label(drawer.license)),
    ]
    .spacing(8)
    .width(Length::FillPortion(1));

    if let (Some(foundry), Some(designer)) = (&drawer.foundry, &drawer.designer)
        && foundry != designer
    {
        left_meta = left_meta.push(meta_kv("DESIGNER", designer));
    }

    if drawer.offers.len() > 1 {
        let mut alt_row = row![].spacing(6);
        for (idx, offer) in drawer.offers.iter().enumerate() {
            let selected = idx == drawer.selected_source_idx;
            alt_row = alt_row.push(
                button(
                    text(offer.provider.display_name())
                        .size(11)
                        .color(if selected { INK_DARK } else { TEXT_MUTED })
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(26.0))
                .padding([4, 10])
                .on_press(Message::SelectSourceOffer(idx))
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(if selected { CREAM } else { BG_BASE })),
                    text_color: if selected { INK_DARK } else { TEXT_MUTED },
                    border: subtle_border(if selected { CREAM } else { HAIRLINE }),
                    ..Default::default()
                }),
            );
        }
        left_meta = left_meta
            .push(space::vertical().height(6))
            .push(text("SWITCH SOURCE").size(10).color(TEXT_MUTED))
            .push(alt_row);
    }

    let existing_custom = state
        .yafa_state
        .custom_tags
        .get(&drawer.slug)
        .map(|s| s.iter().cloned().collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    let custom_is_empty = existing_custom.is_empty();

    let mut right_meta = column![
        text("CUSTOM TAGS").size(11).color(TEXT_MUTED),
        text(if custom_is_empty {
            "No custom tags yet".to_string()
        } else {
            existing_custom
        })
        .size(12)
        .color(if custom_is_empty {
            TEXT_MUTED
        } else {
            TEXT_PRIMARY
        }),
        row![
            text_input("Add custom tag…", &drawer.custom_tag_input)
                .on_input(Message::CustomTagInputChanged)
                .on_submit(Message::AddCustomTag)
                .size(12)
                .padding([8, 10])
                .width(Length::Fill)
                .style(minimal_input_style),
            button(
                text("Add")
                    .size(11)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None)
            )
            .height(Length::Fixed(32.0))
            .padding([6, 14])
            .on_press(Message::AddCustomTag)
            .style(ghost_btn_style(false)),
        ]
        .spacing(6),
    ]
    .spacing(8)
    .width(Length::FillPortion(1));

    if !state.yafa_state.collections.is_empty() {
        let mut col_chips = row![].spacing(6);
        for (col_name, members) in &state.yafa_state.collections {
            let in_col = members.contains(&drawer.slug);
            col_chips = col_chips.push(
                button(
                    text(format!("{} {col_name}", if in_col { "✓" } else { "+" }))
                        .size(11)
                        .color(if in_col { INK_DARK } else { TEXT_MUTED })
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(26.0))
                .padding([4, 10])
                .on_press(Message::ToggleCollectionMembership {
                    collection: col_name.clone(),
                    slug: drawer.slug.clone(),
                })
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(if in_col { CREAM } else { BG_BASE })),
                    text_color: if in_col { INK_DARK } else { TEXT_MUTED },
                    border: subtle_border(if in_col { CREAM } else { HAIRLINE }),
                    ..Default::default()
                }),
            );
        }
        right_meta = right_meta
            .push(space::vertical().height(6))
            .push(text("COLLECTIONS").size(10).color(TEXT_MUTED))
            .push(col_chips);
    }

    body = body
        .push(section_divider())
        .push(row![left_meta, right_meta].spacing(28));

    if let Some(lic) = &drawer.license_text {
        body = body.push(section_divider()).push(
            column![
                text("LICENSE FILE").size(11).color(TEXT_MUTED),
                container(text(lic).size(11).color(TEXT_MUTED))
                    .padding(14)
                    .width(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(Background::Color(BG_BASE)),
                        border: hairline_border(HAIRLINE),
                        ..Default::default()
                    }),
            ]
            .spacing(8),
        );
    }

    let modal_card = opaque(
        mouse_area(
            container(scrollable(container(body).padding(32)))
                .width(Length::Fixed(860.0))
                .max_height(740.0)
                .style(|_| container::Style {
                    background: Some(Background::Color(BG_SURFACE)),
                    border: hairline_border(HAIRLINE_HOVER),
                    ..Default::default()
                }),
        )
        .on_press(Message::Noop),
    );

    opaque(
        mouse_area(
            container(modal_card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .padding(24)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.76))),
                    ..Default::default()
                }),
        )
        .on_press(Message::CloseDrawer),
    )
}

/// Floating modal window centered over an opaque dimmed backdrop, disabling all input
/// to the workspace behind it until closed.
fn view_settings_modal(state: &AppState) -> Element<'_, Message> {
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

        providers_col = providers_col.push(
            container(
                column![
                    row![
                        text(info.display_name).size(14).color(TEXT_PRIMARY),
                        space::horizontal(),
                        button(
                            container(
                                text(if enabled { "Enabled" } else { "Disabled" })
                                    .size(11)
                                    .color(if enabled { INK_DARK } else { TEXT_MUTED })
                                    .wrapping(Wrapping::None),
                            )
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .center_x(Length::Fill)
                            .center_y(Length::Fill),
                        )
                        .width(Length::Fixed(80.0))
                        .height(Length::Fixed(28.0))
                        .padding(0)
                        .on_press(Message::ToggleProvider(info.id.to_string()))
                        .style(move |_, _| button::Style {
                            background: Some(Background::Color(if enabled {
                                CREAM
                            } else {
                                BG_BASE
                            })),
                            text_color: if enabled { INK_DARK } else { TEXT_MUTED },
                            border: subtle_border(if enabled { CREAM } else { HAIRLINE }),
                            ..Default::default()
                        }),
                    ]
                    .align_y(Alignment::Center),
                    row![
                        text(badge_label).size(11).color(badge_color),
                        space::horizontal().width(12),
                        text(format!("{count} cached")).size(11).color(TEXT_MUTED),
                    ],
                    text(info.tag_support_note).size(11).color(TEXT_MUTED),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding(14)
            .style(|_| container::Style {
                background: Some(Background::Color(BG_BASE)),
                border: hairline_border(HAIRLINE),
                ..Default::default()
            }),
        );
    }

    let library_info = state
        .paths
        .as_ref()
        .map(|p| p.root.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Not configured".to_string());

    let modal_card = opaque(
        mouse_area(
            container(scrollable(
                container(
                    column![
                        header,
                        providers_col,
                        column![
                            text("LIBRARY FOLDER").size(10).color(TEXT_MUTED),
                            text(library_info).size(12).color(TEXT_PRIMARY),
                        ]
                        .spacing(4),
                        row![
                            space::horizontal(),
                            button(
                                text("Done")
                                    .size(12)
                                    .color(INK_DARK)
                                    .wrapping(Wrapping::None)
                            )
                            .height(Length::Fixed(34.0))
                            .padding([8, 22])
                            .on_press(Message::ToggleSettings)
                            .style(cream_btn_style()),
                        ],
                    ]
                    .spacing(18),
                )
                .padding(26),
            ))
            .width(Length::Fixed(620.0))
            .max_height(680.0)
            .style(|_| container::Style {
                background: Some(Background::Color(BG_SURFACE)),
                border: hairline_border(HAIRLINE_HOVER),
                ..Default::default()
            }),
        )
        .on_press(Message::Noop),
    );

    opaque(
        mouse_area(
            container(modal_card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.74))),
                    ..Default::default()
                }),
        )
        .on_press(Message::ToggleSettings),
    )
}

fn section_divider<'a>() -> Element<'a, Message> {
    container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(HAIRLINE)),
            ..Default::default()
        })
        .into()
}

fn meta_kv<'a>(label: &'static str, value: &'a str) -> Element<'a, Message> {
    row![
        text(label)
            .size(10)
            .color(TEXT_MUTED)
            .wrapping(Wrapping::None)
            .width(78),
        text(value).size(12).color(TEXT_PRIMARY),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn license_label(kind: LicenseKind) -> &'static str {
    match kind {
        LicenseKind::Ofl => "SIL OFL 1.1",
        LicenseKind::Apache => "Apache 2.0",
        LicenseKind::Mit => "MIT",
        LicenseKind::ItfFree => "ITF Free Font License",
        LicenseKind::PublicDomain => "Public Domain / CC0",
        LicenseKind::CommercialFree => "Commercial Free",
        LicenseKind::PersonalOnly => "Personal Use Only",
        LicenseKind::Unknown => "Unknown",
    }
}

fn cream_btn_style() -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                TEXT_PRIMARY
            } else {
                CREAM
            },
        )),
        text_color: INK_DARK,
        border: hairline_border(CREAM),
        ..Default::default()
    }
}

fn ghost_btn_style(active: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(
            if active || matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            },
        )),
        text_color: if active { CREAM } else { TEXT_PRIMARY },
        border: hairline_border(HAIRLINE),
        ..Default::default()
    }
}

fn transparent_btn_style() -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    |_, _| button::Style {
        background: None,
        text_color: TEXT_PRIMARY,
        ..Default::default()
    }
}

fn minimal_input_style(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => HAIRLINE_HOVER,
        text_input::Status::Hovered => Color::from_rgb8(0x4A, 0x4A, 0x46),
        _ => Color::TRANSPARENT,
    };
    text_input::Style {
        background: Background::Color(BG_BASE),
        border: hairline_border(border_color),
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: Color::from_rgba8(0xFA, 0xF8, 0xDF, 0.25),
    }
}

fn inline_preview_input_style(
    theme: CanvasTheme,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let bg = match theme {
            CanvasTheme::Dark => BG_ELEVATED,
            CanvasTheme::Light => Color::from_rgb8(0xEB, 0xE8, 0xDA),
        };
        let fg = match theme {
            CanvasTheme::Dark => CREAM,
            CanvasTheme::Light => INK_DARK,
        };
        let border_color = match status {
            text_input::Status::Focused { .. } => CREAM,
            _ => HAIRLINE,
        };
        text_input::Style {
            background: Background::Color(bg),
            border: hairline_border(border_color),
            icon: TEXT_MUTED,
            placeholder: TEXT_MUTED,
            value: fg,
            selection: Color::from_rgba8(0xFA, 0xF8, 0xDF, 0.28),
        }
    }
}
