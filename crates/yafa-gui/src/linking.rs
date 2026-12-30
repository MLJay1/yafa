//! Linking an installed font to one from the online lists by hand, for fonts that have another
//! name there or didn't come from there. After that, Yafa can look for new versions of it.

use iced::widget::{column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Element, Length, Padding};
use yafa_core::{FamilySummary, slugify_family};
use yafa_sources::{FontSourceOffer, MergedCatalogFamily};

use crate::lettering::{text, text_input};
use crate::library::Rebuild;
use crate::selection::ConfirmAction;
use crate::state::{
    AppEffect, AppState, LibrarySnapshot, LoadStatus, Message, ToastNotice, offers_of,
};
use crate::theme::{dialog_style, ghost_btn_style, minimal_input_style, text_muted, text_primary};
use crate::widgets::{label_btn, modal, section_divider, slim_scrollable, small_btn};

const MAX_RESULTS: usize = 30;

/// Open while the user looks for the online font that an installed one is the same as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPicker {
    /// Of the installed font.
    pub slug: String,
    pub name: String,
    pub query: String,
    pub is_saving: bool,
}

/// A font as an online source has it.
#[derive(Debug, Clone, PartialEq)]
pub struct FontLink {
    /// Its slug in the online lists.
    pub font: String,
    pub offer: FontSourceOffer,
}

/// The slug of an installed font in the online lists.
pub(crate) fn online_slug(family: &FamilySummary) -> &str {
    family.source_font.as_deref().unwrap_or(&family.slug)
}

/// How well an online font fits what the user looks for, or none if it doesn't. "Font Awesome 6
/// Free" also finds "Font Awesome", because downloads are often named after the start.
fn fit(online: &str, wanted: &str) -> Option<usize> {
    if online == wanted {
        return Some(usize::MAX);
    }
    let online_words: Vec<&str> = online.split('-').collect();
    let wanted_words: Vec<&str> = wanted.split('-').collect();
    let shared = online_words
        .iter()
        .zip(&wanted_words)
        .take_while(|(a, b)| a == b)
        .count();
    // The last word may still be being typed.
    let (last, whole) = wanted_words.split_last()?;
    let has_all = whole.iter().all(|word| online_words.contains(word))
        && online_words.iter().any(|word| word.starts_with(last));
    (has_all || shared == online_words.len()).then_some(shared)
}

impl AppState {
    fn drawer_family(&self) -> Option<&FamilySummary> {
        let drawer = self.drawer.as_ref().filter(|drawer| drawer.is_installed)?;
        self.local_families.iter().find(|f| f.slug == drawer.slug)
    }

    /// Whether the font in the overview comes from no source that Yafa could ask for updates, or
    /// has been linked by hand.
    pub(crate) fn can_link(&self) -> bool {
        self.catalog_status == LoadStatus::Done
            && self.drawer_family().is_some_and(|family| {
                family.source_font.is_some() || !self.has_source_with_updates(family)
            })
    }

    fn has_source_with_updates(&self, family: &FamilySummary) -> bool {
        let online = online_slug(family);
        let online = self.online_families.iter().find(|f| f.slug == online);
        online.is_some_and(|online| {
            offers_of(online).any(|offer| {
                family.source.as_deref() == Some(offer.provider.as_str())
                    && offer.download_url.is_some()
            })
        })
    }

    /// Whether the font in the overview has been linked to one with another name.
    pub(crate) fn is_linked(&self) -> bool {
        self.drawer_family()
            .is_some_and(|family| family.source_font.is_some())
    }

    pub(crate) fn open_link_picker(&mut self) {
        if self.can_link()
            && let Some(family) = self.drawer_family()
        {
            self.linking = Some(LinkPicker {
                slug: family.slug.clone(),
                name: family.name.clone(),
                query: family.name.clone(),
                is_saving: false,
            });
        }
    }

    /// What the installed font could be, with what fits best first.
    fn link_candidates(&self, query: &str) -> Vec<(&MergedCatalogFamily, Vec<&FontSourceOffer>)> {
        if !query.chars().any(char::is_alphanumeric) {
            return Vec::new();
        }
        let wanted = slugify_family(query);
        let mut found: Vec<_> = self
            .online_families
            .iter()
            .filter_map(|family| Some((fit(&family.slug, &wanted)?, family)))
            .filter_map(|(fit, family)| {
                let offers: Vec<&FontSourceOffer> = offers_of(family)
                    .filter(|offer| {
                        offer.download_url.is_some()
                            && self.is_provider_enabled(offer.provider.as_str())
                    })
                    .collect();
                (!offers.is_empty()).then_some((fit, family, offers))
            })
            .collect();
        found.sort_by(|(a, x, _), (b, y, _)| {
            (b.cmp(a))
                .then_with(|| x.slug.len().cmp(&y.slug.len()))
                .then_with(|| x.slug.cmp(&y.slug))
        });
        found.truncate(MAX_RESULTS);
        found
            .into_iter()
            .map(|(_, f, offers)| (f, offers))
            .collect()
    }

    pub(crate) fn link_font(&mut self, link: Option<Box<FontLink>>, effects: &mut Vec<AppEffect>) {
        if let Some(picker) = &mut self.linking
            && !picker.is_saving
        {
            picker.is_saving = true;
            effects.push(AppEffect::LinkFont {
                slug: picker.slug.clone(),
                link,
            });
        }
    }

    pub(crate) fn font_linked(
        &mut self,
        slug: &str,
        source: Option<String>,
        result: Result<Box<LibrarySnapshot>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        let is_open = self.linking.as_ref().is_some_and(|open| open.slug == slug);
        match result {
            Ok(snapshot) => {
                if is_open {
                    self.linking = None;
                }
                self.looked_up_details.remove(slug);
                self.library_reloaded(snapshot, effects);
                let name = self.family_name(slug);
                let Some(source) = source else {
                    let done = format!("'{name}' is no longer linked to an online font.");
                    self.notify(ToastNotice::info(done));
                    return;
                };
                self.notify(ToastNotice::info(format!(
                    "'{name}' is linked to {source}. Yafa will look for new versions there."
                )));
                self.offer_current_files(slug);
            }
            Err(problem) => {
                if let Some(picker) = self.linking.as_mut().filter(|_| is_open) {
                    picker.is_saving = false;
                }
                self.notify(ToastNotice::warning(problem));
            }
        }
    }

    /// Nobody knows how old the files of a newly linked font are, so only a download makes sure
    /// that they are the current ones.
    fn offer_current_files(&mut self, slug: &str) {
        if self.drawer_slug() != Some(slug) || self.confirm.is_some() {
            return;
        }
        let choices = self.rebuild_choices();
        let again = choices
            .iter()
            .find(|(rebuild, _)| matches!(rebuild, Rebuild::Again(_)));
        let Some(&(rebuild, offer)) = again else {
            return;
        };
        self.confirm = Some(ConfirmAction::Rebuild {
            slug: slug.to_string(),
            name: self.family_name(slug),
            rebuild,
            offer: Box::new(offer.clone()),
        });
    }
}

pub(crate) fn view_link_picker<'a>(
    state: &'a AppState,
    picker: &'a LinkPicker,
) -> Element<'a, Message> {
    let header = row![
        text(format!("Link {}", picker.name))
            .size(20)
            .color(text_primary()),
        space::horizontal(),
        label_btn("✕", 14.0, text_muted(), 28.0)
            .padding([0, 9])
            .on_press(Message::CloseLinkPicker)
            .style(ghost_btn_style(false)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let hint = "Choose the online font that this one is the same as. Yafa then looks for new \
                versions there. Your files stay as they are until you update them.";
    let input = text_input("Name of the online font…", &picker.query)
        .on_input(Message::LinkQueryTyped)
        .size(13)
        .padding([8, 10])
        .style(minimal_input_style);

    let candidates = state.link_candidates(&picker.query);
    let results: Element<'_, Message> = if candidates.is_empty() {
        let empty = "No online font has this name. Try fewer words.";
        text(empty).size(12).color(text_muted()).into()
    } else {
        let rows = candidates.into_iter().map(|(family, offers)| {
            let buttons = offers.into_iter().map(|offer| {
                let link = FontLink {
                    font: family.slug.clone(),
                    offer: offer.clone(),
                };
                let choose = Message::LinkFont(Some(Box::new(link)));
                small_btn(offer.provider.display_name().to_string(), choose, false)
            });
            row![
                text(&family.name)
                    .size(13)
                    .color(text_primary())
                    .width(Length::FillPortion(2)),
                container(row(buttons).spacing(6).wrap()).align_right(Length::FillPortion(3)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
        });
        column(rows)
            .spacing(8)
            .padding(Padding::ZERO.right(14))
            .into()
    };

    let unlink = state.is_linked().then(|| {
        label_btn("Remove Link", 11.0, text_primary(), 28.0)
            .on_press_maybe((!picker.is_saving).then_some(Message::LinkFont(None)))
            .style(ghost_btn_style(false))
    });
    let content = column![
        header,
        section_divider(),
        text(hint).size(12).color(text_muted()),
        input,
        // A fixed height keeps the window still while the user types.
        container(slim_scrollable(results)).height(Length::Fixed(260.0)),
    ]
    .push(unlink)
    .spacing(14)
    .width(Length::Fill);
    let panel = container(content)
        .max_width(620)
        .padding(24)
        .style(|_| dialog_style(None));
    modal(
        opaque(mouse_area(panel).on_press(Message::Noop)),
        Message::CloseLinkPicker,
    )
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fonts_are_found_by_the_start_of_their_name_and_by_words() {
        assert_eq!(fit("font-awesome", "font-awesome-6-free"), Some(2));
        assert_eq!(fit("inter", "inter"), Some(usize::MAX));
        assert!(fit("ibm-plex-sans", "plex-sa").is_some());
        assert!(fit("source-sans-3", "source-serif").is_none());
        assert!(fit("font-diner-swanky", "font-awesome-6-free").is_none());
    }
}
