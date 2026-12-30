//! The menu that a right click on a font opens at the mouse pointer.

use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, pin, responsive, row, space, stack,
};
use iced::{
    Alignment, Background, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme,
};
use yafa_sources::LocalStatus;

use crate::installs::InstallJob;
use crate::lettering::text;
use crate::selection::{BatchAction, SelectionSummary, with_count};
use crate::state::{AppState, FontCardItem, MAX_COMPARE_FONTS, Message, NavView};
use crate::theme::{
    danger_red, floating_style, hairline, menu_entry_style, text_muted, text_primary,
};
use crate::widgets::{slim_scrollable, truncate_label};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardMenu {
    /// Where the mouse was.
    at: Point,
    /// The font it is about, or `None` for all that are selected.
    card_id: Option<String>,
    /// Whether the collections are shown beside it.
    pub shows_collections: bool,
}

/// A line of the menu.
#[derive(Debug, Clone)]
pub enum MenuEntry {
    /// What the menu is about.
    Title(String),
    /// Between groups of actions.
    Line,
    Action(String, Message),
    /// Something that can't be undone.
    Danger(String, Message),
    /// Says why an action is missing.
    Note(&'static str),
    /// Opens the list of collections.
    Collections,
}

impl MenuEntry {
    fn height(&self) -> f32 {
        match self {
            Self::Line => 9.0,
            _ => ENTRY_HEIGHT,
        }
    }
}

const MENU_WIDTH: f32 = 208.0;
const ENTRY_HEIGHT: f32 = 28.0;
const PADDING: f32 = 5.0;
/// Longer lists of collections are scrolled.
const MAX_COLLECTIONS_HEIGHT: f32 = 10.5 * ENTRY_HEIGHT;
/// Between a menu and the edge of the window.
const MARGIN: f32 = 8.0;

impl AppState {
    /// Opens the menu for a font, or for all selected ones if it is one of them.
    pub(crate) fn open_context_menu(&mut self, card_id: &str) {
        let is_about_selection = self.is_selected(card_id) && self.selected_cards.len() > 1;
        if !is_about_selection && !self.select_only(card_id) {
            return;
        }
        self.context_menu = Some(CardMenu {
            at: self.pointer,
            card_id: (!is_about_selection).then(|| card_id.to_string()),
            shows_collections: false,
        });
    }

    /// Closes the menu if its fonts are no longer there.
    pub(crate) fn check_context_menu(&mut self) {
        let is_gone = match &self.context_menu {
            None => false,
            Some(menu) => match &menu.card_id {
                Some(id) => !self.cached_cards.iter().any(|card| card.id == *id),
                None => self.selected_cards.len() < 2,
            },
        };
        if is_gone {
            self.context_menu = None;
        }
    }

    /// The lines of the open menu. Empty if there is none.
    pub fn context_menu_entries(&self) -> Vec<MenuEntry> {
        let Some(menu) = &self.context_menu else {
            return Vec::new();
        };
        match &menu.card_id {
            Some(id) => {
                let card = self.cached_cards.iter().find(|card| card.id == *id);
                card.map_or_else(Vec::new, |card| self.entries_for_card(card))
            }
            None => self.entries_for_selection(),
        }
    }

    fn entries_for_card(&self, card: &FontCardItem) -> Vec<MenuEntry> {
        let action = |label: &str, message| MenuEntry::Action(label.to_string(), message);
        let slug = || card.slug.clone();
        let is_installed = card.is_in_library();

        let mut entries = vec![action("View Family", Message::OpenDrawer(card.id.clone()))];
        if is_installed {
            let label = if card.local_status == LocalStatus::Active {
                "Deactivate"
            } else {
                "Activate"
            };
            entries.push(action(label, Message::ToggleFamilyActive(slug())));
        } else if card.source_view == NavView::System {
            entries.push(if self.is_in_library(&card.slug) {
                MenuEntry::Note("In My Library")
            } else if self.copying_system_fonts.contains(&card.slug) {
                MenuEntry::Note("Copying…")
            } else {
                let copy = Message::CopySystemFontToLibrary(slug());
                action("Copy to My Library", copy)
            });
            if self.is_movable(card) {
                entries.push(action(
                    "Move to My Library…",
                    Message::Batch(BatchAction::MoveToLibrary),
                ));
            }
        } else if self
            .install_job(&card.slug)
            .is_some_and(InstallJob::is_running)
        {
            entries.push(MenuEntry::Note("Installing…"));
        } else if self.is_installable(card) {
            entries.push(action("Install", Message::InstallOnlineFamily(slug())));
        }

        entries.push(MenuEntry::Line);
        let favorite = if card.is_favorite {
            "Unfavorite"
        } else {
            "Favorite"
        };
        entries.push(action(favorite, Message::ToggleFavorite(slug())));
        entries.push(MenuEntry::Collections);
        let compare = Message::ToggleCompareFont(card.id.clone());
        if self.is_in_compare(&card.slug) {
            entries.push(action("Remove from Compare", compare));
        } else if self.compare_items.len() < MAX_COMPARE_FONTS {
            entries.push(action("Add to Compare", compare));
        } else {
            entries.push(MenuEntry::Note("Compare is full"));
        }

        if is_installed {
            entries.push(MenuEntry::Line);
            entries.push(action("Reveal in Folder", Message::RevealInFolder(slug())));
            let (slug, name) = (slug(), card.name.clone());
            let uninstall = Message::AskUninstallFamily { slug, name };
            entries.push(MenuEntry::Danger(
                self.uninstall_label("Uninstall"),
                uninstall,
            ));
        } else if card.source_view == NavView::System
            && let Some(path) = &card.local_preview_path
        {
            entries.push(MenuEntry::Line);
            entries.push(action(
                "Reveal in Folder",
                Message::RevealPath(path.clone()),
            ));
        }
        entries
    }

    fn entries_for_selection(&self) -> Vec<MenuEntry> {
        let SelectionSummary {
            total,
            installable,
            movable,
            active,
            inactive,
            favorites,
        } = self.selection_summary();
        let action = |label: String, action| MenuEntry::Action(label, Message::Batch(action));
        // Says how many fonts an action is about if it isn't all of them.
        let label = |verb: &str, count: usize| with_count(verb, "", count, total);

        let mut entries = vec![MenuEntry::Title(format!("{total} Fonts Selected"))];
        if installable > 0 {
            entries.push(action(label("Install", installable), BatchAction::Install));
        }
        if movable > 0 {
            let label = format!("{}…", with_count("Move", " to My Library", movable, total));
            entries.push(action(label, BatchAction::MoveToLibrary));
        }
        if inactive > 0 {
            entries.push(action(label("Activate", inactive), BatchAction::Activate));
        }
        if active > 0 {
            entries.push(action(label("Deactivate", active), BatchAction::Deactivate));
        }
        entries.push(MenuEntry::Line);
        let all_favorites = favorites == total;
        entries.push(action(
            if all_favorites {
                "Unfavorite"
            } else {
                "Favorite"
            }
            .to_string(),
            BatchAction::SetFavorite(!all_favorites),
        ));
        entries.push(MenuEntry::Collections);
        if total <= MAX_COMPARE_FONTS {
            entries.push(action("Compare".to_string(), BatchAction::Compare));
        }
        let installed = active + inactive;
        if installed > 0 {
            entries.push(MenuEntry::Line);
            let export = format!("{}…", label("Export", installed));
            entries.push(action(export, BatchAction::Export));
            entries.push(MenuEntry::Danger(
                self.uninstall_label(&label("Uninstall", installed)),
                Message::Batch(BatchAction::Uninstall),
            ));
        }
        entries
    }

    /// Three dots mean that there is a question first.
    fn uninstall_label(&self, label: &str) -> String {
        match self.yafa_state.preferences.confirm_uninstall {
            true => format!("{label}…"),
            false => label.to_string(),
        }
    }

    /// The collections, and whether all fonts of the menu are in them already. Those fonts are
    /// selected, so that this works with the actions for a selection.
    pub fn context_menu_collections(&self) -> Vec<(String, bool, Message)> {
        let selected: Vec<_> = self
            .cached_cards
            .iter()
            .filter(|card| self.is_selected(&card.id))
            .collect();
        let collections = self.yafa_state.collections.iter();
        collections
            .map(|(name, members)| {
                let has_all = selected.iter().all(|card| members.contains(&card.slug));
                let action = if has_all {
                    BatchAction::RemoveFromCollection(name.clone())
                } else {
                    BatchAction::AddToCollection(name.clone())
                };
                (name.clone(), has_all, Message::Batch(action))
            })
            .collect()
    }
}

/// Lies in front of the window. A click beside the menu closes it; a right click on another font
/// goes through and opens the menu there.
pub(crate) fn view_context_menu(state: &AppState) -> Option<Element<'_, Message>> {
    let menu = state.context_menu.as_ref()?;
    let entries = state.context_menu_entries();
    if entries.is_empty() || state.has_modal_open() {
        return None;
    }
    let layer = responsive(move |window| {
        let height = entries.iter().map(MenuEntry::height).sum::<f32>() + 2.0 * PADDING;
        let at = place_menu(menu.at, Size::new(MENU_WIDTH, height), window);
        let lines = entries.iter().map(|entry| view_entry(entry, menu));
        let panel = panel(column(lines).into(), height);
        let mut layer = stack![pin(opaque(panel)).position(at)];

        if menu.shows_collections {
            let above = entries
                .iter()
                .take_while(|entry| !matches!(entry, MenuEntry::Collections));
            let top = at.y + above.map(MenuEntry::height).sum::<f32>();
            layer = layer.push(view_collections(state, Point::new(at.x, top), window));
        }
        layer.into()
    });
    Some(
        mouse_area(layer)
            .on_press(Message::CloseContextMenu)
            .on_scroll(|_| Message::CloseContextMenu)
            .into(),
    )
}

/// Beside the menu, which starts at `beside.x`.
fn view_collections<'a>(state: &AppState, beside: Point, window: Size) -> Element<'a, Message> {
    let collections = state.context_menu_collections();
    let new = Message::Batch(BatchAction::AddToNewCollection);
    let mut lines = column![entry_button("New Collection…", "", false, Some(new))];
    let mut list_height = 0.0;
    if !collections.is_empty() {
        let content_height = collections.len() as f32 * ENTRY_HEIGHT;
        list_height = content_height.min(MAX_COLLECTIONS_HEIGHT);
        // Leaves room for the scrollbar.
        let right = if content_height > list_height {
            10.0
        } else {
            0.0
        };
        let list = collections.into_iter().map(|(name, has_all, message)| {
            let mark = if has_all { "✓" } else { "" };
            entry_button(&truncate_label(&name, 22), mark, false, Some(message))
        });
        let list = column(list).padding(Padding::ZERO.right(right));
        lines = lines.push(view_line()).push(
            // At its end, the list must not pass the wheel on to what closes the menu.
            mouse_area(slim_scrollable(list).height(Length::Fixed(list_height)))
                .on_scroll(|_| Message::Noop),
        );
        list_height += MenuEntry::Line.height();
    }
    let height = ENTRY_HEIGHT + list_height + 2.0 * PADDING;
    let at = place_submenu(beside, Size::new(MENU_WIDTH, height), window);
    pin(opaque(panel(lines.into(), height))).position(at).into()
}

fn panel(lines: Element<'_, Message>, height: f32) -> Element<'_, Message> {
    container(lines)
        .width(Length::Fixed(MENU_WIDTH))
        .height(Length::Fixed(height))
        .padding(PADDING)
        .style(|_| floating_style(None))
        .into()
}

fn view_entry<'a>(entry: &MenuEntry, menu: &CardMenu) -> Element<'a, Message> {
    match entry {
        MenuEntry::Title(title) => container(text(title.clone()).size(11).color(text_muted()))
            .padding([0, 10])
            .center_y(Length::Fixed(ENTRY_HEIGHT))
            .into(),
        MenuEntry::Line => view_line(),
        MenuEntry::Action(label, message) => entry_button(label, "", false, Some(message.clone())),
        MenuEntry::Danger(label, message) => entry_button(label, "", true, Some(message.clone())),
        MenuEntry::Note(note) => entry_button(note, "", false, None),
        MenuEntry::Collections => {
            let label = row![
                text("Add to Collection").size(12).wrapping(Wrapping::None),
                space::horizontal(),
                text("›").size(14).wrapping(Wrapping::None),
            ]
            .align_y(Alignment::Center);
            let is_open = menu.shows_collections;
            let entry = button(container(label).center_y(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fixed(ENTRY_HEIGHT))
                .padding([0, 10])
                .on_press(Message::ShowMenuCollections)
                .style(menu_entry_style(text_primary(), is_open));
            mouse_area(entry)
                .on_enter(Message::ShowMenuCollections)
                .into()
        }
    }
}

/// `mark` is shown at the right. Without a message the entry only informs.
fn entry_button<'a>(
    label: &str,
    mark: &'static str,
    is_danger: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let color = if is_danger {
        danger_red()
    } else if message.is_some() {
        text_primary()
    } else {
        text_muted()
    };
    let label = row![
        text(label.to_string()).size(12).wrapping(Wrapping::None),
        space::horizontal(),
        text(mark).size(12).wrapping(Wrapping::None),
    ];
    button(container(label).center_y(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(ENTRY_HEIGHT))
        .padding([0, 10])
        .on_press_maybe(message.map(|message| Message::MenuChosen(Box::new(message))))
        .style(menu_entry_style(color, false))
        .into()
}

fn view_line<'a>() -> Element<'a, Message> {
    let line = container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(hairline())),
            ..Default::default()
        });
    container(line)
        .padding([0, 10])
        .center_y(Length::Fixed(MenuEntry::Line.height()))
        .into()
}

/// Below and to the right of the mouse, or on the other side of it where there is no room.
fn place_menu(mouse: Point, menu: Size, window: Size) -> Point {
    let place = |mouse: f32, menu: f32, window: f32| {
        if mouse + menu + MARGIN <= window {
            mouse
        } else if mouse - menu >= MARGIN {
            mouse - menu
        } else {
            (window - menu - MARGIN).max(MARGIN)
        }
    };
    Point::new(
        place(mouse.x, menu.width, window.width),
        place(mouse.y, menu.height, window.height),
    )
}

/// To the right of the menu that starts at `beside.x`, or else to the left of it.
fn place_submenu(beside: Point, menu: Size, window: Size) -> Point {
    // The outlines lie on top of each other.
    let right = beside.x + MENU_WIDTH - 1.0;
    let x = if right + menu.width + MARGIN <= window.width {
        right
    } else {
        (beside.x - menu.width + 1.0).max(MARGIN)
    };
    let lowest = (window.height - menu.height - MARGIN).max(MARGIN);
    Point::new(x, beside.y.min(lowest))
}

/// Reports where in the window the right mouse button is pressed. Nothing else would know: inside
/// of something that scrolls, positions are relative to its content.
pub(crate) struct RightPresses;

impl Widget<Message, Theme, Renderer> for RightPresses {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let right_press = mouse::Event::ButtonPressed(mouse::Button::Right);
        if *event == Event::Mouse(right_press)
            && let Some(position) = cursor.position()
        {
            shell.publish(Message::RightPressed(position));
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(900.0, 600.0);
    const MENU: Size = Size::new(MENU_WIDTH, 250.0);

    #[test]
    fn menus_stay_inside_the_window() {
        let at = |x, y| place_menu(Point::new(x, y), MENU, WINDOW);
        assert_eq!(at(300.0, 200.0), Point::new(300.0, 200.0));
        assert_eq!(at(890.0, 590.0), Point::new(890.0 - MENU_WIDTH, 340.0));
        // Too high for either side of the mouse.
        let high = Size::new(MENU_WIDTH, 400.0);
        let place = place_menu(Point::new(300.0, 300.0), high, WINDOW);
        assert_eq!(place, Point::new(300.0, 192.0));

        for x in (0..=900).step_by(25) {
            for y in (0..=600).step_by(25) {
                let menu = at(x as f32, y as f32);
                let submenu = place_submenu(menu, MENU, WINDOW);
                for place in [menu, submenu] {
                    assert!(place.x >= 0.0 && place.y >= 0.0);
                    assert!(place.x + MENU.width <= WINDOW.width);
                    assert!(place.y + MENU.height <= WINDOW.height);
                }
                let overlap = MENU_WIDTH - (menu.x - submenu.x).abs();
                assert!(overlap <= 1.0, "both menus can be read at {x}, {y}");
            }
        }
    }
}
