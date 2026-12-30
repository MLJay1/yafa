//! Highlighting font cards the way a file manager does, and acting on all of them at once.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::sync::Arc;

use iced::widget::{Id, column, container, opaque, pick_list, row};
use iced::{Alignment, Element, Length};
use yafa_core::normalize_tag;
use yafa_sources::{FontSourceOffer, LocalStatus};

use crate::doubles::Double;
use crate::filter_panel::chip;
use crate::installs::{InstallJob, plural};
use crate::lettering::{text, text_input};
use crate::library::Rebuild;
use crate::shortcuts::ShortcutAction;
use crate::state::{
    AppEffect, AppState, CompareFontItem, FontCardItem, MAX_COMPARE_FONTS, Message, NavView,
};
use crate::theme::{
    accent, accent_btn_style, danger_btn_style, danger_red, dropdown_style, floating_style,
    ghost_btn_style, menu_style, minimal_input_style, on_accent, text_primary,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{label_btn, slim_scrollable};

/// Installing more fonts than this at once has to be confirmed.
const MAX_UNCONFIRMED_INSTALLS: usize = 10;

/// Something to do with all selected fonts. Fonts it makes no sense for are left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchAction {
    Activate,
    Deactivate,
    Install,
    SetFavorite(bool),
    AddToCollection(String),
    /// Opens the new collection, so that it can be named.
    AddToNewCollection,
    RemoveFromCollection(String),
    AddTag(String),
    RemoveTag(String),
    Compare,
    Export,
    Uninstall,
    /// System fonts that were installed without yafa.
    MoveToLibrary,
}

impl BatchAction {
    /// Whether `yafa.toml`, the library or the active fonts change.
    pub(crate) fn changes_library(&self) -> bool {
        !matches!(self, Self::Compare | Self::Export)
    }
}

/// What the user is asked to confirm.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfirmAction {
    /// Slugs and names of installed fonts.
    Uninstall(Vec<(String, String)>),
    /// Slugs and names of active fonts.
    Deactivate(Vec<(String, String)>),
    /// The name of a collection.
    DeleteCollection(String),
    /// Keep only one of several copies of a font.
    Resolve {
        double: Box<Double>,
        /// Some of its files are installed for everyone on this computer.
        needs_admin: bool,
    },
    /// Slugs and names of system fonts.
    MoveToLibrary {
        fonts: Vec<(String, String)>,
        /// How many of them are installed for everyone on this computer.
        for_everyone: usize,
        /// How many others were selected with them.
        staying: usize,
    },
    /// Slugs, names and where to get them.
    Install(Vec<(String, String, FontSourceOffer)>),
    /// Other files for an installed font.
    Rebuild {
        slug: String,
        name: String,
        rebuild: Rebuild,
        offer: Box<FontSourceOffer>,
    },
}

/// How many of the selected fonts are in which state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SelectionSummary {
    pub total: usize,
    pub installable: usize,
    pub movable: usize,
    pub active: usize,
    pub inactive: usize,
    pub favorites: usize,
}

/// "Lato" or "5 fonts".
pub(crate) fn name_or_count(names: &[&str]) -> String {
    match names {
        [name] => name.to_string(),
        _ => plural(names.len(), "font"),
    }
}

/// "Move to My Library" or "Move 3 to My Library" if not all fonts are meant.
pub(crate) fn with_count(verb: &str, rest: &str, count: usize, total: usize) -> String {
    if count == total {
        format!("{verb}{rest}")
    } else {
        format!("{verb} {count}{rest}")
    }
}

pub(crate) fn active_label(what: &str, is_active: bool) -> String {
    let verb = if is_active {
        "Activated"
    } else {
        "Deactivated"
    };
    format!("{verb} {what}.")
}

pub(crate) fn favorite_label(what: &str, is_favorite: bool) -> String {
    if is_favorite {
        format!("Added {what} to favorites.")
    } else {
        format!("Removed {what} from favorites.")
    }
}

impl FontCardItem {
    /// Whether the font is in the library folder.
    pub(crate) fn is_in_library(&self) -> bool {
        self.source_view != NavView::System && self.local_status != LocalStatus::NotInstalled
    }
}

impl AppState {
    pub fn is_selected(&self, card_id: &str) -> bool {
        self.selected_cards.contains(card_id)
    }

    /// Selected cards in the order they are shown.
    fn selected_items(&self) -> Vec<Arc<FontCardItem>> {
        self.cached_cards
            .iter()
            .filter(|card| self.is_selected(&card.id))
            .cloned()
            .collect()
    }

    pub(crate) fn is_installable(&self, card: &FontCardItem) -> bool {
        card.local_status == LocalStatus::NotInstalled
            && card.primary_offer.is_some()
            && !self
                .install_job(&card.slug)
                .is_some_and(InstallJob::is_running)
    }

    pub(crate) fn is_movable(&self, card: &FontCardItem) -> bool {
        card.is_movable && !self.copying_system_fonts.contains(&card.slug)
    }

    pub(crate) fn selection_summary(&self) -> SelectionSummary {
        self.selection_summary_cached
    }

    pub(crate) fn refresh_selection_summary(&mut self) {
        if self.selected_cards.is_empty() {
            self.selection_summary_cached = SelectionSummary::default();
            return;
        }
        let mut summary = SelectionSummary::default();
        for card in &self.cached_cards {
            if !self.is_selected(&card.id) {
                continue;
            }
            summary.total += 1;
            summary.favorites += usize::from(card.is_favorite);
            summary.movable += usize::from(self.is_movable(card));
            if card.is_in_library() {
                if card.local_status == LocalStatus::Active {
                    summary.active += 1;
                } else {
                    summary.inactive += 1;
                }
            } else {
                summary.installable += usize::from(self.is_installable(card));
            }
        }
        self.selection_summary_cached = summary;
    }

    /// A click on a card: selects it alone, with Ctrl in addition, with Shift up to there.
    pub(crate) fn press_card(&mut self, card_id: &str) {
        if let Some(idx) = self.position_of(card_id) {
            self.select_card(idx, self.modifiers.command(), self.modifiers.shift());
        }
    }

    /// Selects a card and nothing else, whichever keys are held. Returns whether it is there.
    pub(crate) fn select_only(&mut self, card_id: &str) -> bool {
        let place = self.position_of(card_id);
        if let Some(idx) = place {
            self.select_card(idx, false, false);
        }
        place.is_some()
    }

    /// Moves there with the arrow keys. Shift extends the selection.
    pub(crate) fn focus_card(&mut self, idx: usize) {
        self.select_card(idx, false, self.modifiers.shift());
    }

    fn position_of(&self, card_id: &str) -> Option<usize> {
        self.cached_cards.iter().position(|card| card.id == card_id)
    }

    fn select_card(&mut self, idx: usize, add: bool, range: bool) {
        let Some(card_id) = self.cached_cards.get(idx).map(|card| card.id.clone()) else {
            return;
        };
        if self
            .active_preview
            .as_ref()
            .is_some_and(|preview| preview.card_id != card_id)
        {
            self.active_preview = None;
        }
        let anchor = self
            .selection_anchor
            .as_deref()
            .filter(|_| range)
            .and_then(|id| self.position_of(id));
        if !add {
            self.selected_cards.clear();
        }
        if let Some(anchor) = anchor {
            let cards = &self.cached_cards[anchor.min(idx)..=anchor.max(idx)];
            self.selected_cards
                .extend(cards.iter().map(|card| card.id.clone()));
        } else {
            // With Ctrl, a second click takes the card out again.
            if !self.selected_cards.remove(&card_id) {
                self.selected_cards.insert(card_id.clone());
            }
            self.selection_anchor = Some(card_id);
        }
        self.focused_card_idx = Some(idx);
        self.refresh_selection_summary();
    }

    pub(crate) fn select_all_cards(&mut self) {
        self.active_preview = None;
        self.selected_cards = self
            .cached_cards
            .iter()
            .map(|card| card.id.clone())
            .collect();
        self.refresh_selection_summary();
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selected_cards.clear();
        self.selection_anchor = None;
        self.focused_card_idx = None;
        self.batch_tag_input = None;
        self.selection_summary_cached = SelectionSummary::default();
    }

    /// Replaces the cards on display. Whatever is no longer among them can't stay selected.
    pub(crate) fn show_cards(&mut self, cards: Vec<Arc<FontCardItem>>) {
        let focused = self
            .focused_card_idx
            .and_then(|idx| self.cached_cards.get(idx))
            .map(|card| card.id.clone());
        self.cached_cards = cards;
        self.focused_card_idx = focused.and_then(|id| self.position_of(&id));
        if !self.selected_cards.is_empty() {
            let shown: HashSet<&str> = self.cached_cards.iter().map(|c| c.id.as_str()).collect();
            self.selected_cards.retain(|id| shown.contains(id.as_str()));
        }
        self.refresh_selection_summary();
        self.check_context_menu();
    }

    pub(crate) fn run_batch(&mut self, action: BatchAction) -> Vec<AppEffect> {
        let mut effects = Vec::new();
        let selected = self.selected_items();
        let names: Vec<&str> = selected.iter().map(|card| card.name.as_str()).collect();
        let fonts = name_or_count(&names);
        match action {
            BatchAction::Activate | BatchAction::Deactivate => {
                let activate = action == BatchAction::Activate;
                let mut changed = Vec::new();
                for card in selected.iter().filter(|card| card.is_in_library()) {
                    if (card.local_status == LocalStatus::Active) != activate {
                        self.yafa_state.set_family_active(&card.slug, activate);
                        changed.push(card.name.as_str());
                    }
                }
                if !changed.is_empty() {
                    self.refresh_local_statuses();
                    self.update_cards(&mut effects);
                    self.notify_undoable(active_label(&name_or_count(&changed), activate));
                    effects.push(AppEffect::SaveAndSyncActive);
                }
            }
            BatchAction::Install => {
                let fonts: Vec<_> = selected
                    .iter()
                    .filter(|card| self.is_installable(card))
                    .filter_map(|card| {
                        let offer = card.primary_offer.clone()?;
                        Some((card.slug.clone(), card.name.clone(), offer))
                    })
                    .collect();
                if fonts.len() > MAX_UNCONFIRMED_INSTALLS {
                    self.confirm = Some(ConfirmAction::Install(fonts));
                } else {
                    for (slug, name, offer) in fonts {
                        effects.extend(self.start_install(slug, name, offer, None));
                    }
                }
            }
            BatchAction::SetFavorite(is_favorite) => {
                for card in &selected {
                    self.yafa_state.set_favorite(&card.slug, is_favorite);
                }
                self.update_cards(&mut effects);
                self.undoable = Some(favorite_label(&fonts, is_favorite));
                effects.push(AppEffect::SaveStateOnly);
            }
            BatchAction::AddToCollection(name) => {
                for card in &selected {
                    self.yafa_state.add_to_collection(&name, &card.slug);
                }
                self.update_cards(&mut effects);
                self.notify_undoable(format!("Added {fonts} to '{name}'."));
                effects.push(AppEffect::SaveStateOnly);
            }
            BatchAction::AddToNewCollection => {
                if selected.is_empty() {
                    return effects;
                }
                let name = self.free_collection_name();
                for card in &selected {
                    self.yafa_state.add_to_collection(&name, &card.slug);
                }
                self.undoable = Some(format!("Added {fonts} to '{name}'."));
                self.favorites_only = false;
                self.selected_collection = Some(name.clone());
                self.renaming_collection = Some((name.clone(), name));
                self.clear_selection();
                self.scroll_offset_y = 0.0;
                self.update_cards(&mut effects);
                effects.push(AppEffect::SaveStateOnly);
                effects.push(AppEffect::ScrollToTop);
                effects.push(AppEffect::FocusRenameInput);
            }
            BatchAction::RemoveFromCollection(name) => {
                if let Some(members) = self.yafa_state.collections.get_mut(&name) {
                    for card in &selected {
                        members.remove(&card.slug);
                    }
                    self.update_cards(&mut effects);
                    self.notify_undoable(format!("Removed {fonts} from '{name}'."));
                    effects.push(AppEffect::SaveStateOnly);
                }
            }
            BatchAction::AddTag(tag) => {
                let tag = normalize_tag(&tag);
                if tag.is_empty() || selected.is_empty() {
                    return effects;
                }
                for card in &selected {
                    self.yafa_state.add_custom_tag(&card.slug, &tag);
                }
                if let Some(input) = &mut self.batch_tag_input {
                    input.clear();
                }
                self.update_cards(&mut effects);
                self.notify_undoable(format!("Tagged {fonts} with '{tag}'."));
                effects.push(AppEffect::SaveStateOnly);
            }
            BatchAction::RemoveTag(tag) => {
                for card in &selected {
                    self.remove_custom_tag(&card.slug, &tag);
                }
                self.update_cards(&mut effects);
                self.notify_undoable(format!("Removed the tag '{tag}' from {fonts}."));
                effects.push(AppEffect::SaveStateOnly);
            }
            BatchAction::Compare => {
                self.compare_items.clear();
                for card in selected.iter().take(MAX_COMPARE_FONTS) {
                    let idx = self.compare_items.len();
                    let size_px = CompareFontItem::initial_size(self.compare_pairing_mode, idx);
                    let styles = self.build_style_options(card);
                    self.compare_items
                        .extend(CompareFontItem::of(card, styles, size_px));
                }
                self.open_compare_modal(&mut effects);
            }
            BatchAction::Export => {
                let families: BTreeSet<String> = selected
                    .iter()
                    .filter(|card| card.is_in_library())
                    .map(|card| card.slug.clone())
                    .collect();
                if !families.is_empty() {
                    effects.push(AppEffect::ExportFamiliesDialog {
                        title: "Selected fonts".to_string(),
                        families,
                        default_filename: "selected-fonts.zip".to_string(),
                    });
                }
            }
            BatchAction::Uninstall => {
                let families: Vec<_> = selected
                    .iter()
                    .filter(|card| card.is_in_library())
                    .map(|card| (card.slug.clone(), card.name.clone()))
                    .collect();
                if !families.is_empty() {
                    self.ask_to_uninstall(families, &mut effects);
                }
            }
            BatchAction::MoveToLibrary => {
                let fonts: Vec<_> = selected
                    .iter()
                    .filter(|card| self.is_movable(card))
                    .map(|card| (card.slug.clone(), card.name.clone()))
                    .collect();
                let staying = selected.len() - fonts.len();
                self.ask_to_move(fonts, staying);
            }
        }
        effects
    }

    fn free_collection_name(&self) -> String {
        let is_free = |name: &String| !self.yafa_state.collections.contains_key(name);
        std::iter::once("New collection".to_string())
            .chain((2..).map(|n| format!("New collection {n}")))
            .find(is_free)
            .expect("there are endless names")
    }
}

/// An entry of the "Add to collection" menu.
#[derive(Debug, Clone, PartialEq)]
enum CollectionChoice {
    Existing(String),
    New,
}

impl fmt::Display for CollectionChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Existing(name) => f.write_str(name),
            Self::New => f.write_str("New collection…"),
        }
    }
}

/// Whether [`view_selection_bar`] covers the bottom of the grid.
pub(crate) fn shows_selection_bar(state: &AppState) -> bool {
    state.selected_cards.len() > 1
}

/// Floats above the fonts while several are selected, with everything that can be done to them.
pub(crate) fn view_selection_bar(state: &AppState) -> Option<Element<'_, Message>> {
    if !shows_selection_bar(state) {
        return None;
    }
    let SelectionSummary {
        total,
        installable,
        movable,
        active,
        inactive,
        favorites,
    } = state.selection_summary();

    // Says how many fonts an action is about if it isn't all of them.
    let label = |verb: &str, count: usize| with_count(verb, "", count, total);
    let action = |label: String, action: BatchAction, is_primary: bool| {
        let (hint, shortcut) = match &action {
            BatchAction::Activate => (
                "Make them available in other apps",
                Some(ShortcutAction::ToggleActive),
            ),
            BatchAction::Deactivate => (
                "Remove them from other apps, but keep them in your library",
                (inactive == 0).then_some(ShortcutAction::ToggleActive),
            ),
            BatchAction::Install => ("Download them into your library", None),
            BatchAction::MoveToLibrary => {
                ("Let Yafa take care of them. Other apps keep them.", None)
            }
            BatchAction::SetFavorite(true) => ("Add all of them to Favorites", None),
            BatchAction::SetFavorite(false) => ("Remove all of them from Favorites", None),
            BatchAction::Compare => ("See them side by side", None),
            BatchAction::Export => ("Save their files as a .zip archive", None),
            _ => ("The fonts themselves stay", None),
        };
        let color = if is_primary {
            on_accent()
        } else {
            text_primary()
        };
        let button =
            label_btn(label, 12.0, color, BAR_BUTTON_HEIGHT).on_press(Message::Batch(action));
        let button = if is_primary {
            button.style(accent_btn_style())
        } else {
            button.style(ghost_btn_style(false))
        };
        with_tooltip(
            button,
            hint,
            shortcut.and_then(|s| state.shortcut(s)),
            Side::Below,
        )
    };

    let mut bar = row![
        container(
            text(format!("{total} selected"))
                .size(13)
                .color(accent())
                .wrapping(text::Wrapping::None)
        )
        .center_y(BAR_BUTTON_HEIGHT)
        .padding([0, 6])
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if installable > 0 {
        let install = action(label("Install", installable), BatchAction::Install, true);
        bar = bar.push(install);
    }
    if movable > 0 {
        let label = with_count("Move", " to My Library", movable, total);
        bar = bar.push(action(label, BatchAction::MoveToLibrary, true));
    }
    if inactive > 0 {
        bar = bar.push(action(
            label("Activate", inactive),
            BatchAction::Activate,
            installable == 0,
        ));
    }
    if active > 0 {
        let deactivate = action(label("Deactivate", active), BatchAction::Deactivate, false);
        bar = bar.push(deactivate);
    }
    let all_favorites = favorites == total;
    let favorite_label = if all_favorites {
        "Unfavorite"
    } else {
        "Favorite"
    };
    bar = bar.push(action(
        favorite_label.to_string(),
        BatchAction::SetFavorite(!all_favorites),
        false,
    ));

    let collections = state.yafa_state.collections.keys().cloned();
    let choices: Vec<_> = std::iter::once(CollectionChoice::New)
        .chain(collections.map(CollectionChoice::Existing))
        .collect();
    bar = bar.push(
        pick_list(choices, None::<CollectionChoice>, |choice| {
            Message::Batch(match choice {
                CollectionChoice::New => BatchAction::AddToNewCollection,
                CollectionChoice::Existing(name) => BatchAction::AddToCollection(name),
            })
        })
        .placeholder("Add to collection")
        .text_size(12)
        .padding([6, 12])
        .width(Length::Fixed(162.0))
        .style(dropdown_style(text_primary()))
        .menu_style(menu_style),
    );
    let is_tagging = state.batch_tag_input.is_some();
    bar = bar.push(tip(
        label_btn("Tag…", 12.0, text_primary(), BAR_BUTTON_HEIGHT)
            .on_press(Message::ToggleBatchTags)
            .style(ghost_btn_style(is_tagging)),
        "Add or remove your own tags",
    ));
    if let Some(name) = &state.selected_collection {
        let remove = BatchAction::RemoveFromCollection(name.clone());
        bar = bar.push(action("Remove from collection".to_string(), remove, false));
    }
    if total <= MAX_COMPARE_FONTS {
        bar = bar.push(action("Compare".to_string(), BatchAction::Compare, false));
    }
    let installed = active + inactive;
    if installed > 0 {
        bar = bar
            .push(action(
                label("Export", installed),
                BatchAction::Export,
                false,
            ))
            .push(with_tooltip(
                label_btn(
                    label("Uninstall", installed),
                    12.0,
                    danger_red(),
                    BAR_BUTTON_HEIGHT,
                )
                .on_press(Message::Batch(BatchAction::Uninstall))
                .style(danger_btn_style(false)),
                "Move their files to the Recycle Bin",
                state.shortcut(ShortcutAction::Uninstall),
                Side::Below,
            ));
    }
    bar = bar.push(tip(
        label_btn("✕", 12.0, text_primary(), BAR_BUTTON_HEIGHT)
            .on_press(Message::ClearSelection)
            .style(ghost_btn_style(false)),
        "Select nothing",
    ));

    Some(opaque(
        container(
            column![bar.wrap().vertical_spacing(6)]
                .push(
                    state
                        .batch_tag_input
                        .as_ref()
                        .map(|input| view_tags(state, input)),
                )
                .spacing(8),
        )
        .padding(10)
        .style(|_| floating_style(Some(accent()))),
    ))
}

/// A field for a new tag, and the custom tags there are. Those of all selected fonts are marked.
fn view_tags<'a>(state: &'a AppState, input: &'a str) -> Element<'a, Message> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tags in state.yafa_state.custom_tags.values() {
        counts.extend(tags.iter().map(|tag| (tag.as_str(), 0)));
    }
    let selected = state.filtered_cards().iter();
    for card in selected.filter(|card| state.is_selected(&card.id)) {
        let tags = state.yafa_state.custom_tags.get(&card.slug);
        for tag in tags.into_iter().flatten() {
            *counts.entry(tag).or_default() += 1;
        }
    }
    let total = state.selection_summary().total;
    let chips = counts.into_iter().map(|(tag, count)| {
        let on_all = count == total;
        let (label, action) = if on_all {
            (format!("{tag} ×"), BatchAction::RemoveTag(tag.to_string()))
        } else {
            (format!("+ {tag}"), BatchAction::AddTag(tag.to_string()))
        };
        chip(label, on_all, Message::Batch(action))
    });

    let add = Message::Batch(BatchAction::AddTag(input.to_string()));
    let field = row![
        text_input("New tag…", input)
            .id(BATCH_TAG_INPUT_ID)
            .on_input(Message::BatchTagInputChanged)
            .on_submit(add.clone())
            .size(12)
            .padding([6, 10])
            .width(Length::Fixed(150.0))
            .style(minimal_input_style),
        label_btn("Add", 12.0, text_primary(), BAR_BUTTON_HEIGHT)
            .on_press(add)
            .style(ghost_btn_style(false)),
    ]
    .spacing(6);
    let chips = container(slim_scrollable(
        row(chips).spacing(5).wrap().vertical_spacing(5),
    ))
    .max_height(82);
    row![field, chips]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

/// The field for tagging all selected fonts. It has the focus as soon as it appears.
pub(crate) const BATCH_TAG_INPUT_ID: Id = Id::new("batch-tag");

const BAR_BUTTON_HEIGHT: f32 = 30.0;
