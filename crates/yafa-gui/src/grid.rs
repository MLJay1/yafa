//! The scrolling grid or list of font cards.

use std::collections::HashMap;
use std::hash::Hash;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::mouse::Interaction;
use iced::widget::text::Wrapping;
use iced::widget::{Id, button, column, container, mouse_area, row, slider, space};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Padding, Point, Rectangle,
    Renderer, Size, Theme, Vector,
};
use yafa_core::{Design, LicenseKind};
use yafa_os::SystemFontOrigin;
use yafa_sources::LocalStatus;

use crate::dashes;
use crate::design::{design, shape};
use crate::installs::{InstallJob, plural};
use crate::lettering::{label_font, text};
use crate::shortcuts::ShortcutAction;
use crate::specimen_input::SpecimenInput;
use crate::state::{
    AppState, CARD_FOOTER_HEIGHT, CARD_HEADER_HEIGHT, CARD_PADDING, CARD_SPACING, CardPreviewState,
    FontCardItem, Message, NavView, RenderedText,
};
use crate::theme::{
    Palette, accent_btn_style, card_action_btn_style, card_shadow, hairline, on_accent,
    slider_style_on, text_muted, text_primary, transparent_btn_style,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{
    Picture, active_hint, horizontal, missing_preview, slim_scrollable, specimen_image,
    style_dropdown, truncate_label, view_toggle_switch,
};

pub(crate) fn view_grid<'a>(
    state: &'a AppState,
    scrollable_id: &Id,
    card_preview_input_id: &Id,
    card_handles: &'a HashMap<String, Picture>,
    card_preview_handle: Option<&'a Picture>,
) -> Element<'a, Message> {
    let cards = state.filtered_cards();
    if cards.is_empty()
        && let Some(label) = state.loading_label()
    {
        return container(text(label).size(18).color(text_muted()))
            .center(Length::Fill)
            .into();
    }
    if cards.is_empty() {
        let (title, subtitle, cta_label, cta_msg) = if state.has_active_filters() {
            (
                "No matching fonts".to_string(),
                "Try clearing filters, switching from Exact to Fuzzy search, or adjusting your query.".to_string(),
                "Reset All",
                Message::ResetFilters,
            )
        } else if state.favorites_only {
            (
                "No favorites yet".to_string(),
                "Click ☆ on any font card or overview to save your favorites here.".to_string(),
                "Browse Online",
                Message::SelectView(NavView::BrowseOnline),
            )
        } else if let Some(col) = &state.selected_collection {
            (
                format!("Collection '{col}' is empty"),
                "Right-click a font and choose Add to Collection, or use the overview of a font."
                    .to_string(),
                "Close Collection",
                Message::SelectCollection(None),
            )
        } else {
            match state.active_view {
                NavView::MyLibrary => (
                    "Your library is empty".to_string(),
                    "Install fonts from Browse Online, or add your own with Import Fonts… or by dropping them here.".to_string(),
                    "Browse Online",
                    Message::SelectView(NavView::BrowseOnline),
                ),
                NavView::Active => (
                    "No active fonts".to_string(),
                    "Activate fonts from My Library or install online fonts with Activate on Install enabled.".to_string(),
                    "My Library",
                    Message::SelectView(NavView::MyLibrary),
                ),
                NavView::System => (
                    "No system fonts found".to_string(),
                    "Click Refresh to rescan installed OS and user fonts.".to_string(),
                    "Refresh",
                    Message::RefreshCatalogPressed,
                ),
                NavView::BrowseOnline => (
                    "No online fonts loaded".to_string(),
                    "Enable providers in Settings or click Refresh to sync online catalogs.".to_string(),
                    "Refresh",
                    Message::RefreshCatalogPressed,
                ),
            }
        };

        return container(
            column![
                text(title).size(18).color(text_primary()),
                text(subtitle).size(12).color(text_muted()),
                button(
                    text(cta_label)
                        .font(label_font(false))
                        .size(12)
                        .color(on_accent())
                        .wrapping(Wrapping::None)
                )
                .padding([8, 18])
                .on_press(cta_msg)
                .style(accent_btn_style()),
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

    let cols = state.effective_columns();
    let total_rows = cards.len().div_ceil(cols);
    let row_range = state.visible_row_range(cards.len());
    let card_h = state.card_height();
    let top_pad = row_range.start as f32 * card_h;
    let mut bottom_pad = total_rows.saturating_sub(row_range.end) as f32 * card_h;
    // Room to scroll the last row out from under what floats there.
    bottom_pad += state.covered_height();

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum GridSlot {
        TopPad,
        Row {
            compact: bool,
            cols: usize,
            index: usize,
        },
        BottomPad,
    }

    let mut keys: Vec<GridSlot> = Vec::with_capacity(row_range.len() + 2);
    let mut children: Vec<Element<'a, Message>> = Vec::with_capacity(row_range.len() + 2);
    keys.push(GridSlot::TopPad);
    children.push(space::vertical().height(top_pad).into());

    for r in row_range {
        let start = r * cols;
        let end = (start + cols).min(cards.len());
        let mut grid_row = row![].spacing(0).width(Length::Fill);
        for (offset, card) in cards[start..end].iter().enumerate() {
            let look = CardLook::of(state, card, start + offset);
            let handle = card_handles.get(&card.id);
            let preview = state
                .active_preview
                .as_ref()
                .filter(|p| p.card_id == card.id);
            grid_row = grid_row.push(match (preview, state.layout().is_list()) {
                (None, false) => view_card(state, card, handle, look),
                (None, true) => view_compact_row(state, card, handle, look),
                (Some(preview), is_compact) => {
                    let line = preview.rendered.as_ref().zip(card_preview_handle);
                    let editor = view_editor(state, preview, line, card_preview_input_id, look);
                    if is_compact {
                        view_active_compact_row(state, preview, editor, look)
                    } else {
                        view_active_card(state, preview, editor, look)
                    }
                }
            });
        }
        for _ in end..start + cols {
            grid_row = grid_row.push(space::horizontal().height(card_h));
        }
        keys.push(GridSlot::Row {
            compact: state.layout().is_list(),
            cols,
            index: r,
        });
        children.push(grid_row.into());
    }

    keys.push(GridSlot::BottomPad);
    children.push(space::vertical().height(bottom_pad).into());

    let list_col: Element<'a, Message> = VirtualColumn { keys, children }.into();
    let list_col = container(list_col).padding(Padding::from([0.0, state.grid_inset()]));

    let grid = slim_scrollable(list_col)
        .id(scrollable_id.clone())
        .height(Length::Fill)
        .width(Length::Fill)
        .on_scroll(|viewport| Message::ViewportScrolled {
            offset_y: viewport.absolute_offset().y,
            viewport_height: viewport.bounds().height,
        });
    // Reached by clicks beside the cards.
    mouse_area(grid).on_press(Message::ClearSelection).into()
}

/// The previews have a small margin of their own. This one lines the text around them up.
const TEXT_INSET: f32 = 6.0;

/// Colors of a card in its current state.
#[derive(Clone, Copy)]
struct CardLook {
    background: Color,
    line: Color,
    /// Marks selected cards and the one the keyboard is on.
    bar: Option<Color>,
    /// The last card of a row needs no line to the next one.
    has_line_beside: bool,
    /// For the most important text.
    ink: Color,
    /// For details, which stand out only while the card is used.
    detail: Color,
    /// For everything else.
    colors: Palette,
    is_highlighted: bool,
    /// See [`AppState::card_gap`].
    gap: f32,
    /// How round the corners are, if there is a gap.
    radius: f32,
}

impl CardLook {
    fn of(state: &AppState, card: &FontCardItem, idx: usize) -> Self {
        let is_selected = state.is_selected(&card.id);
        let is_focused = state.focused_card_idx == Some(idx);
        let is_hovered = state.hovered_card.as_deref() == Some(card.id.as_str());
        let colors = state.canvas_palette();
        let (paper, ink) = (colors.bg_base, colors.accent);
        let mut tint = match (is_selected, is_focused) {
            // Among several, this shows which one the keyboard is on.
            (true, true) => 0.13,
            (true, false) => 0.09,
            _ => 0.0,
        };
        if state.card_gap() > 0.0 {
            // The outline says it as well.
            tint *= 0.5;
        }
        if is_hovered {
            tint += 0.035;
        }
        let tinted = |color: Color| {
            let mix = |from: f32, to: f32| from + (to - from) * tint;
            Color::from_rgb(
                mix(color.r, ink.r),
                mix(color.g, ink.g),
                mix(color.b, ink.b),
            )
        };
        Self {
            background: tinted(paper),
            // Has to stand out from the background of a selected card as well.
            line: tinted(hairline()),
            bar: match (is_selected, is_focused) {
                (true, _) => Some(ink),
                (false, true) => Some(colors.text_muted),
                _ => None,
            },
            has_line_beside: design() != Design::Swiss
                && !(idx + 1).is_multiple_of(state.effective_columns()),
            ink,
            detail: if is_hovered || is_selected || is_focused {
                ink
            } else {
                colors.text_muted
            },
            colors,
            is_highlighted: is_hovered || is_selected,
            gap: state.card_gap(),
            radius: if state.layout().is_list() {
                shape().tile
            } else {
                shape().card
            },
        }
    }

    /// Fills a card and separates it from the others.
    fn frame<'a>(
        self,
        content: impl Into<Element<'a, Message>>,
        height: f32,
        padding: Padding,
    ) -> Element<'a, Message> {
        if self.gap > 0.0 {
            self.frame_apart(content, height, padding)
        } else {
            self.frame_with_lines(content, height, padding)
        }
    }

    /// With an outline of its own, and some space around it.
    fn frame_apart<'a>(
        self,
        content: impl Into<Element<'a, Message>>,
        height: f32,
        padding: Padding,
    ) -> Element<'a, Message> {
        let has_outline = design() != Design::Soft;
        let card = container(content)
            .width(Length::Fill)
            .center_y(Length::Fill)
            .padding(padding)
            .style(move |_| container::Style {
                background: Some(Background::Color(self.background)),
                border: Border {
                    color: self.bar.unwrap_or(if has_outline {
                        self.line
                    } else {
                        Color::TRANSPARENT
                    }),
                    width: shape().line + f32::from(u8::from(self.bar.is_some())),
                    radius: self.radius.into(),
                },
                shadow: card_shadow(),
                ..Default::default()
            });
        container(card)
            .width(Length::Fill)
            .height(Length::Fixed(height))
            .padding(self.gap / 2.0)
            .into()
    }

    /// The line below a card and the one beside it belong to this card alone, so neighbors share
    /// them, selected or not.
    fn frame_with_lines<'a>(
        self,
        content: impl Into<Element<'a, Message>>,
        height: f32,
        padding: Padding,
    ) -> Element<'a, Message> {
        const LINE: f32 = 1.0;
        const BAR: f32 = 3.0;
        let filled = |color: Color| move |_: &Theme| container::Style::from(color);
        let line_beside = if self.has_line_beside { LINE } else { 0.0 };
        let card = container(content)
            .center_y(Length::Fill)
            .width(Length::Fill)
            .padding(Padding {
                top: padding.top,
                right: padding.right - line_beside,
                bottom: padding.bottom - LINE,
                left: padding.left - BAR,
            })
            .style(filled(self.background));
        // Beside the card, not behind it: there it would shine through at uneven edges.
        let bar = container(space::vertical())
            .width(Length::Fixed(BAR))
            .height(Length::Fill)
            .style(filled(self.bar.unwrap_or(self.background)));
        if design() == Design::Terminal {
            let beside = self.has_line_beside.then(|| dashes::vertical(self.line));
            return column![
                row![bar, card].push(beside).height(Length::Fill),
                dashes::horizontal(self.line)
            ]
            .height(Length::Fixed(height))
            .into();
        }
        container(row![bar, card])
            .width(Length::Fill)
            .height(Length::Fixed(height))
            .padding(Padding::ZERO.right(line_beside).bottom(LINE))
            .style(filled(self.line))
            .into()
    }
}

/// Makes a whole card react to the mouse. Buttons and the preview text come first.
fn card_area<'a>(card_id: &str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    mouse_area(content)
        .on_press(Message::CardPressed(card_id.to_string()))
        .on_double_click(Message::CardDoubleClicked(card_id.to_string()))
        .on_right_press(Message::CardRightPressed(card_id.to_string()))
        .on_enter(Message::CardHoverEnter(card_id.to_string()))
        .on_exit(Message::CardHoverExit(card_id.to_string()))
        .into()
}

fn small_text<'a>(content: impl text::IntoFragment<'a>, color: Color) -> text::Text<'a> {
    text(content).size(11).color(color).wrapping(Wrapping::None)
}

/// A button on a card that looks like text.
fn text_btn<'a>(label: &'a str, color: Color, message: Message) -> Element<'a, Message> {
    button(container(small_text(label, color)).center_y(Length::Fill))
        .height(Length::Fixed(CARD_HEADER_HEIGHT))
        .padding([0, 6])
        .on_press(message)
        .style(card_action_btn_style(color))
        .into()
}

fn view_button<'a>(
    state: &AppState,
    label: &'static str,
    card: &FontCardItem,
    look: CardLook,
) -> Element<'a, Message> {
    let button = text_btn(label, look.detail, Message::OpenDrawer(card.id.clone()));
    with_tooltip(
        button,
        "All styles, characters and details",
        state.shortcut(ShortcutAction::OpenOverview),
        Side::Below,
    )
}

fn favorite_and_compare<'a>(
    state: &AppState,
    card: &FontCardItem,
    look: CardLook,
) -> Element<'a, Message> {
    let icon = |icon: &'static str, is_on: bool, hint: &'static str, message| {
        let color = if is_on { look.ink } else { look.detail };
        let button = button(
            text(icon)
                .font(label_font(false))
                .size(12)
                .color(color)
                .wrapping(Wrapping::None),
        )
        .padding([0, 4])
        .on_press(message)
        .style(transparent_btn_style());
        tip(button, hint)
    };
    let is_compared = state.is_in_compare(&card.slug);
    row![
        icon(
            if card.is_favorite { "★" } else { "☆" },
            card.is_favorite,
            if card.is_favorite {
                "Remove from Favorites"
            } else {
                "Add to Favorites"
            },
            Message::ToggleFavorite(card.slug.clone()),
        ),
        icon(
            "⇄",
            is_compared,
            if is_compared {
                "Remove from Compare"
            } else {
                "Mark for Compare, to see up to 3 fonts side by side"
            },
            Message::ToggleCompareFont(card.id.clone()),
        ),
    ]
    .spacing(4)
    .into()
}

/// The sample text of a card that is not being edited.
fn view_specimen<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a Picture>,
    look: CardLook,
) -> Element<'a, Message> {
    let alignment = state.yafa_state.preferences.preview_alignment;
    let plain = |size: f32, color| {
        text(state.display_text_for_card(&card.name))
            .size(size)
            .color(color)
            .wrapping(Wrapping::None)
    };
    let size = state.effective_render_font_size();
    let missing = missing_preview(
        state,
        card.font().as_ref(),
        card.package_url(),
        10.0,
        look.colors.text_muted,
    );
    let content = if let Some(note) = missing {
        let name = plain((size * 0.64).clamp(14.0, 44.0), look.colors.text_muted);
        let content: Element<'a, Message> = if state.layout().is_list() {
            row![name, note]
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
        } else {
            column![name, note].spacing(4).into()
        };
        container(content).padding(Padding::from([0.0, TEXT_INSET]))
    } else if let Some(handle) = handle {
        specimen_image(handle, alignment)
    } else {
        container(plain(
            (size * 0.72).clamp(15.0, 56.0),
            look.colors.text_primary,
        ))
        .padding(Padding::from([0.0, TEXT_INSET]))
    };
    let content = content
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .align_x(horizontal(alignment))
        .align_y(Alignment::Center);

    // Otherwise the click belongs to the card.
    if state.yafa_state.preferences.edit_previews {
        let is_selecting = state.modifiers.command() || state.modifiers.shift();
        mouse_area(content)
            .on_press(Message::ActivateCardPreview(card.id.clone()))
            .interaction(if is_selecting {
                Interaction::None
            } else {
                Interaction::Text
            })
            .into()
    } else {
        content.into()
    }
}

/// A font card: name and details on top, the font in the middle, actions at the bottom.
fn view_card<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a Picture>,
    look: CardLook,
) -> Element<'a, Message> {
    let width = state.card_width();
    let (max_title_chars, max_foundry_chars) = match width {
        640.0.. => (64, 60),
        480.0.. => (32, 30),
        330.0.. => (18, 18),
        210.0.. => (14, 12),
        _ => (10, 9),
    };
    let is_narrow = width < 330.0;
    let view_label = if width < 480.0 { "View" } else { "View Family" };

    let mut details = row![].spacing(10).align_y(Alignment::Center);
    if width >= 480.0 {
        if card.style_count > 0 {
            details = details.push(small_text(plural(card.style_count, "style"), look.detail));
        }
        if card.is_variable {
            details = details.push(small_text("Variable", look.detail));
        }
    } else if !is_narrow {
        details = details.push(small_text(short_styles(card), look.detail));
    }
    let header = row![
        text(truncate_label(&card.name, max_title_chars))
            .size(12)
            .color(look.detail)
            .wrapping(Wrapping::None),
        favorite_and_compare(state, card, look),
        space::horizontal(),
        details,
        view_button(state, view_label, card, look),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let made_by = match card.foundry.as_deref().or(card.designer.as_deref()) {
        Some(name) if !name.trim().is_empty() => Some(name),
        _ if card.source_view == NavView::System => None,
        _ => Some(card.source_name.as_str()),
    };
    let update = update_button(state, card, look);
    let has_room = !is_narrow || update.is_none();
    let footer = row![]
        .push(made_by.filter(|_| has_room).map(|name| {
            let name = truncate_label(name, max_foundry_chars);
            small_text(format!("By {name}"), look.detail)
        }))
        .push(space::horizontal())
        .push(license_warning(card, look))
        .push(update)
        .push(build_card_action(state, card, look))
        .spacing(10)
        .align_y(Alignment::Center);

    let specimen = view_specimen(state, card, handle, look);
    card_area(&card.id, card_frame(state, header, specimen, footer, look))
}

/// Stacks the three parts of a card. Edited or not, they are always in the same place.
fn card_frame<'a>(
    state: &AppState,
    header: impl Into<Element<'a, Message>>,
    specimen: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
    look: CardLook,
) -> Element<'a, Message> {
    // There is no margin on the right, as the buttons there have one of their own.
    let bar = |content: Element<'a, Message>, height: f32| {
        container(content)
            .center_y(Length::Fixed(height))
            .width(Length::Fill)
            .padding(Padding::ZERO.left(TEXT_INSET))
    };
    let content = column![
        bar(header.into(), CARD_HEADER_HEIGHT),
        container(specimen).height(Length::Fixed(state.preview_area_height())),
        bar(footer.into(), CARD_FOOTER_HEIGHT),
    ]
    .spacing(CARD_SPACING);
    look.frame(content, state.card_height(), Padding::new(CARD_PADDING))
}

/// Marks fonts that may not be free for commercial work. OS fonts carry no license data.
fn license_warning<'a>(card: &FontCardItem, look: CardLook) -> Option<Element<'a, Message>> {
    let label = match card.license {
        _ if card.source_view == NavView::System => return None,
        LicenseKind::Unknown => "License unknown",
        LicenseKind::PersonalOnly => "Personal use only",
        _ => return None,
    };
    let hint = match card.license {
        LicenseKind::PersonalOnly => "Paid work needs another license from the maker",
        _ => "Check the terms of the maker before you use it for paid work",
    };
    Some(tip(small_text(label, look.colors.warn_amber), hint))
}

/// How many styles a font has, where there is little room.
fn short_styles(card: &FontCardItem) -> String {
    match (card.style_count, card.is_variable) {
        (0, true) => "Variable".to_string(),
        (0, false) => String::new(),
        (count, true) => format!("{count} · Var"),
        (count, false) => plural(count, "style"),
    }
}

/// Gets the new version of an installed font, if there is one.
fn update_button<'a>(
    state: &AppState,
    card: &FontCardItem,
    look: CardLook,
) -> Option<Element<'a, Message>> {
    let is_outdated = card.source_view != NavView::System && state.has_update(&card.slug);
    is_outdated.then(|| {
        let update = Message::UpdateFont(card.slug.clone());
        tip(
            text_btn("Update", look.colors.active_green, update),
            "There is a new version of this font",
        )
    })
}

/// Installs the font or switches it on and off, or says where it comes from.
fn build_card_action<'a>(
    state: &AppState,
    card: &FontCardItem,
    look: CardLook,
) -> Element<'a, Message> {
    let in_line = |content| {
        container(content)
            .center_y(Length::Fixed(CARD_FOOTER_HEIGHT))
            .padding([0, 8])
    };
    match (card.source_view, card.local_status) {
        (NavView::System, _) => in_line(match card.system_origin {
            Some(SystemFontOrigin::UserInstalled) => {
                small_text(SystemFontOrigin::UserInstalled.label(), look.ink)
            }
            _ => small_text(SystemFontOrigin::OsBundled.label(), look.detail),
        })
        .into(),
        (NavView::BrowseOnline, LocalStatus::NotInstalled) => {
            let install = state.install_job(&card.slug).filter(|job| job.is_running());
            let label = install.map_or_else(|| "Install".to_string(), InstallJob::button_label);
            let color = if install.is_some() || look.is_highlighted {
                look.ink
            } else {
                look.colors.text_muted
            };
            let button = button(in_line(small_text(label, color)))
                .height(Length::Fixed(CARD_FOOTER_HEIGHT))
                .padding(0)
                .on_press_maybe(
                    install
                        .is_none()
                        .then(|| Message::InstallOnlineFamily(card.slug.clone())),
                )
                .style(card_action_btn_style(look.ink));
            let hint = if state.yafa_state.preferences.activate_on_install {
                "Download into your library and activate"
            } else {
                "Download into your library"
            };
            tip(button, hint)
        }
        (_, status) => {
            let is_active = status == LocalStatus::Active;
            let switch = view_toggle_switch(
                is_active,
                "Active",
                "Off",
                look.colors.active_green,
                look.colors.text_muted,
                Message::ToggleFamilyActive(card.slug.clone()),
            );
            let shortcut = state.shortcut(ShortcutAction::ToggleActive);
            with_tooltip(switch, active_hint(is_active), shortcut, Side::Below)
        }
    }
}

/// Dense single-column compact list row displaying many fonts simultaneously:
/// `[ ★ Font Name ]  [ Live Specimen Strip ]  [ Styles · Var ]  [ Action / Origin ]`
fn view_compact_row<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a Picture>,
    look: CardLook,
) -> Element<'a, Message> {
    let name = row![
        favorite_and_compare(state, card, look),
        text(truncate_label(&card.name, 20))
            .size(12)
            .color(look.ink)
            .wrapping(Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let row = row![
        container(name).width(Length::Fixed(COMPACT_NAME_WIDTH)),
        view_specimen(state, card, handle, look),
    ]
    .push(license_warning(card, look))
    .push(update_button(state, card, look))
    .push(
        container(small_text(short_styles(card), look.detail))
            .width(Length::Fixed(62.0))
            .align_x(Alignment::End),
    )
    .push(view_button(state, "View", card, look))
    .push(
        container(build_card_action(state, card, look))
            .width(Length::Fixed(98.0))
            .align_x(Alignment::End),
    );
    card_area(&card.id, compact_frame(state, row, look))
}

const COMPACT_NAME_WIDTH: f32 = 210.0;

fn compact_frame<'a>(
    state: &AppState,
    content: row::Row<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    let content = content.spacing(12).align_y(Alignment::Center);
    look.frame(content, state.card_height(), Padding::from([6, 18]))
}

/// The sample text of a card while it can be edited. It looks the same as before the click.
fn view_editor<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    line: Option<(&'a RenderedText, &'a Picture)>,
    input_id: &Id,
    look: CardLook,
) -> Element<'a, Message> {
    let card = state
        .cached_cards
        .iter()
        .find(|card| card.id == preview.card_id);
    let package_url = card.and_then(|card| card.package_url());
    let font = preview.font();
    let color = look.colors.text_muted;
    if let Some(note) = missing_preview(state, font.as_ref(), package_url, 12.0, color) {
        return container(note)
            .width(Length::Fill)
            .center_y(Length::Fill)
            .padding(Padding::from([0.0, TEXT_INSET]))
            .into();
    }
    SpecimenInput::new(input_id, &preview.text, line)
        .height(state.preview_area_height())
        .fit_width(state.max_render_width_px() as f32)
        .alignment(state.yafa_state.preferences.preview_alignment)
        .color(look.ink)
        .into()
}

const APPLY_HINT: &str = "Show this text in all previews";
const RESET_HINT: &str = "Back to the name of the font and its usual style";

fn weight_slider<'a>(
    preview: &CardPreviewState,
    look: CardLook,
    width: f32,
) -> Option<Element<'a, Message>> {
    let axis = preview.weight_slider()?;
    let range = axis.min..=axis.max;
    Some(
        slider(range, axis.value, Message::CardPreviewWeightChanged)
            .step(1.0_f32)
            .width(width)
            .style(slider_style_on(look.colors))
            .into(),
    )
}

fn view_active_card<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    editor: Element<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    let style_width = if state.effective_columns() >= 3 {
        132.0
    } else {
        190.0
    };
    let mut header = row![].spacing(8).align_y(Alignment::Center);
    if preview.styles.len() > 1 {
        header = header.push(style_dropdown(
            &preview.styles,
            preview.style_idx,
            Size::new(style_width, 21.0),
            look.ink,
            Message::CardPreviewSelectStyle,
        ));
    }
    // The text may say anything now, so this tells which font it is.
    let is_narrow = state.effective_columns() >= 3 && preview.styles.len() > 1;
    if !is_narrow {
        let name = truncate_label(&preview.font_name, 24);
        header = header.push(small_text(name, look.ink));
    }
    header = header.push(space::horizontal());
    if let Some(slider) = weight_slider(
        preview,
        look,
        if state.effective_columns() >= 3 {
            72.0
        } else {
            120.0
        },
    ) {
        header = header.push(small_text("Weight", look.ink)).push(slider);
    }
    header = header.push(text_btn("✕", look.ink, Message::CloseCardPreview));

    let footer = row![
        // Its own margin would add to the one of the card.
        container(tip(
            text_btn("Apply to All", look.ink, Message::CardPreviewApplyToAll),
            APPLY_HINT
        ))
        .padding(Padding::ZERO.left(-TEXT_INSET)),
        tip(
            text_btn("Reset", look.ink, Message::CardPreviewReset),
            RESET_HINT
        ),
        space::horizontal(),
        text_btn(
            "View Family",
            look.ink,
            Message::OpenDrawer(preview.card_id.clone())
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    card_area(
        &preview.card_id,
        card_frame(state, header, editor, footer, look),
    )
}

/// The same in a compact list row.
fn view_active_compact_row<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    editor: Element<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    let title = if preview.styles.len() > 1 {
        style_dropdown(
            &preview.styles,
            preview.style_idx,
            Size::new(190.0, 21.0),
            look.ink,
            Message::CardPreviewSelectStyle,
        )
    } else {
        small_text(truncate_label(&preview.font_name, 28), look.ink).into()
    };
    let style = container(title).width(Length::Fixed(COMPACT_NAME_WIDTH));
    let row = row![style, editor]
        .push(weight_slider(preview, look, 84.0))
        .push(
            row![
                tip(
                    text_btn("All", look.ink, Message::CardPreviewApplyToAll),
                    APPLY_HINT
                ),
                tip(
                    text_btn("Reset", look.ink, Message::CardPreviewReset),
                    RESET_HINT
                ),
                text_btn(
                    "View",
                    look.ink,
                    Message::OpenDrawer(preview.card_id.clone())
                ),
                text_btn("✕", look.ink, Message::CloseCardPreview),
            ]
            .spacing(2),
        );
    card_area(&preview.card_id, compact_frame(state, row, look))
}

/// Vertical column that always reconciles child widget `Tree`s by key `K`, even when the
/// sliding virtual-scroll window keeps the exact same child count.
///
/// Unlike `iced::widget::keyed_column` (which falls back to positional diffing when
/// `old.len() == new.len()`), this keeps `SpecimenInput` focus/caret and open dropdowns intact
/// as rows enter and leave the top/bottom of the viewport.
struct VirtualColumn<'a, K> {
    keys: Vec<K>,
    children: Vec<Element<'a, Message>>,
}

struct VirtualColumnState<K> {
    keys: Vec<K>,
}

impl<K: Copy + Eq + Hash + 'static> Widget<Message, Theme, Renderer> for VirtualColumn<'_, K> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<VirtualColumnState<K>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(VirtualColumnState {
            keys: self.keys.clone(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<VirtualColumnState<K>>();
        if state.keys == self.keys {
            tree.diff_children(&self.children);
            return;
        }
        let old_keys = std::mem::take(&mut state.keys);
        let old_children = std::mem::take(&mut tree.children);
        let mut pool: HashMap<K, Tree> = old_keys.into_iter().zip(old_children).collect();

        let mut next_children = Vec::with_capacity(self.children.len());
        for (&key, child) in self.keys.iter().zip(&self.children) {
            if let Some(mut existing) = pool.remove(&key) {
                existing.diff(child.as_widget());
                next_children.push(existing);
            } else {
                next_children.push(Tree::new(child));
            }
        }
        state.keys = self.keys.clone();
        tree.children = next_children;
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child_limits = limits.loose().height(Length::Shrink);
        let mut y = 0.0_f32;
        let mut max_w = 0.0_f32;
        let mut nodes = Vec::with_capacity(self.children.len());
        for (child, child_tree) in self.children.iter_mut().zip(&mut tree.children) {
            let mut node = child
                .as_widget_mut()
                .layout(child_tree, renderer, &child_limits);
            node.move_to_mut(Point::new(0.0, y));
            let sz = node.size();
            y += sz.height;
            max_w = max_w.max(sz.width);
            nodes.push(node);
        }
        let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(max_w, y));
        layout::Node::with_children(size, nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((child, state), layout)| {
                    child
                        .as_widget_mut()
                        .operate(state, layout, renderer, operation);
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((child, state), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, state), layout) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            if layout.bounds().intersection(viewport).is_some() {
                child
                    .as_widget()
                    .draw(state, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, K: Copy + Eq + Hash + 'static> From<VirtualColumn<'a, K>> for Element<'a, Message> {
    fn from(column: VirtualColumn<'a, K>) -> Self {
        Element::new(column)
    }
}
