//! Importing fonts from a link: the user pastes the address of a project on GitHub or of a
//! download, chooses one of the downloads there, and Yafa puts its fonts into the library.

use std::sync::Arc;

use iced::widget::{Id, column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Element, Length, Padding};
use yafa_sources::{DownloadProgress, DownloadedBundle, LinkedFonts};

use crate::activity::{Outcome, Work};
use crate::installs::{InstallStatus, plural};
use crate::lettering::{text, text_input};
use crate::state::{AppEffect, AppState, Message};
use crate::theme::{
    dialog_style, ghost_btn_style, minimal_input_style, text_muted, text_primary, warn_amber,
};
use crate::widgets::{label_btn, modal, section_divider, slim_scrollable, small_btn};

pub(crate) const LINK_INPUT_ID: Id = Id::new("link-to-import");

/// The window, while it is open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkImport {
    pub link: String,
    pub is_looking: bool,
    /// What the user can choose from.
    pub found: Vec<LinkedFonts>,
    pub problem: Option<String>,
}

impl AppState {
    pub(crate) fn open_link_import(&mut self, effects: &mut Vec<AppEffect>) {
        self.link_import = Some(LinkImport::default());
        effects.push(AppEffect::FocusLinkInput);
    }

    pub(crate) fn link_typed(&mut self, link: String) {
        if self.link_import.is_some() {
            self.link_import = Some(LinkImport {
                link,
                ..LinkImport::default()
            });
        }
    }

    pub(crate) fn find_linked_fonts(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(window) = &mut self.link_import
            && !window.is_looking
            && !window.link.trim().is_empty()
        {
            window.is_looking = true;
            window.problem = None;
            window.found.clear();
            effects.push(AppEffect::FindLinkedFonts(window.link.clone()));
        }
    }

    pub(crate) fn linked_fonts_found(
        &mut self,
        link: &str,
        result: Result<Vec<LinkedFonts>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        // The user may have closed the window or typed something else by now.
        let is_asked = |window: &&mut LinkImport| window.is_looking && window.link == link;
        let Some(window) = self.link_import.as_mut().filter(is_asked) else {
            return;
        };
        window.is_looking = false;
        match result {
            Ok(mut found) if found.len() == 1 => {
                self.download_linked(found.remove(0), effects);
            }
            Ok(found) => window.found = found,
            Err(problem) => window.problem = Some(problem),
        }
    }

    /// Downloads in the background, so the window is not needed anymore.
    pub(crate) fn download_linked(&mut self, fonts: LinkedFonts, effects: &mut Vec<AppEffect>) {
        if let Some(window) = self.link_import.take() {
            self.last_link = window.link;
        }
        if self.is_downloading(&fonts) {
            return;
        }
        let work = Work::Link(fonts.id().to_string());
        let title = format!("Downloading {}", fonts.name);
        self.activity.start(work.clone(), title);
        self.activity.set_progress(&work, "Waiting".into(), 0.0);
        effects.push(AppEffect::DownloadLinked(Box::new(fonts)));
    }

    fn is_downloading(&self, fonts: &LinkedFonts) -> bool {
        let is_it = |work: &Work| matches!(work, Work::Link(id) if id == fonts.id());
        self.activity
            .running
            .iter()
            .any(|running| is_it(&running.work))
    }

    pub(crate) fn linked_progress(&mut self, id: String, progress: DownloadProgress) {
        let status = InstallStatus::Downloading(progress);
        let fraction = status.fraction().unwrap_or_default();
        let work = Work::Link(id);
        self.activity.set_progress(&work, status.detail(), fraction);
    }

    pub(crate) fn cancel_linked(&mut self, id: String, effects: &mut Vec<AppEffect>) {
        self.activity.end(&Work::Link(id.clone()));
        effects.push(AppEffect::CancelLinked(id));
    }

    pub(crate) fn linked_downloaded(
        &mut self,
        fonts: LinkedFonts,
        result: Result<Arc<DownloadedBundle>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        if !self.is_downloading(&fonts) {
            return;
        }
        self.activity.end(&Work::Link(fonts.id().to_string()));
        let on_hold = self.save_block_reason().map(str::to_string);
        let result = result.and_then(|bundle| match on_hold {
            Some(reason) => Err(reason),
            None => Ok(bundle),
        });
        match result {
            Ok(bundle) => {
                self.status_banner = Some(format!("Importing {}…", fonts.name));
                self.activity
                    .start(Work::Import, format!("Importing {}", fonts.name));
                effects.push(AppEffect::ImportLinked {
                    bundle,
                    page: fonts.page,
                });
            }
            Err(problem) if self.has_modal_open() => {
                self.report_failure(format!("{} was not imported: {problem}", fonts.name));
            }
            // Mostly the link is wrong, so the user can correct it right away.
            Err(problem) => {
                let title = format!("{} was not imported: {problem}", fonts.name);
                self.log(Outcome::Failed, title, Vec::new());
                self.link_import = Some(LinkImport {
                    link: self.last_link.clone(),
                    problem: Some(problem),
                    ..LinkImport::default()
                });
                effects.push(AppEffect::FocusLinkInput);
            }
        }
    }
}

pub(crate) fn view_link_import(window: &LinkImport) -> Element<'_, Message> {
    let header = row![
        text("Import from a Link").size(20).color(text_primary()),
        space::horizontal(),
        label_btn("✕", 14.0, text_muted(), 28.0)
            .padding([0, 9])
            .on_press(Message::CloseLinkImport)
            .style(ghost_btn_style(false)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let hint = "Paste the address of a font project on GitHub, or the link of a download \
                (.zip, .ttf, .otf). On other websites, right-click the download button and copy \
                its link.";
    let input = text_input("https://github.com/…", &window.link)
        .id(LINK_INPUT_ID)
        .on_input(Message::LinkTyped)
        .on_submit(Message::FindLinkedFonts)
        .size(13)
        .padding([8, 10])
        .style(minimal_input_style);
    let find: Element<'_, Message> = if window.is_looking {
        text("Looking…").size(12).color(text_muted()).into()
    } else {
        let is_main = window.found.is_empty();
        small_btn("Find Fonts", Message::FindLinkedFonts, is_main)
    };

    let content = column![
        header,
        section_divider(),
        text(hint).size(12).color(text_muted()),
        row![input, find].spacing(10).align_y(Alignment::Center),
    ]
    .push(window.problem.as_ref().map(|problem| {
        text(format!("Not imported: {problem}."))
            .size(12)
            .color(warn_amber())
    }))
    .push((!window.found.is_empty()).then(|| view_choices(&window.found)))
    .spacing(14)
    .width(Length::Fill);
    let panel = container(content)
        .max_width(620)
        .padding(24)
        .style(|_| dialog_style(None));
    modal(
        opaque(mouse_area(panel).on_press(Message::Noop)),
        Message::CloseLinkImport,
    )
}

fn view_choices(found: &[LinkedFonts]) -> Element<'_, Message> {
    let rows = found.iter().enumerate().map(|(place, fonts)| {
        let count = fonts.font_count().map(|count| plural(count, "font file"));
        let size = fonts
            .size
            .map(|size| match size as f64 / (1024.0 * 1024.0) {
                size if size < 0.1 => "less than 0.1 MB".to_string(),
                size => format!("{size:.1} MB"),
            });
        let about: Vec<String> = count.into_iter().chain(size).collect();
        let import = Message::DownloadLinked(Box::new(fonts.clone()));
        row![
            column![
                text(&fonts.name).size(13).color(text_primary()),
                text(about.join(" · ")).size(11).color(text_muted()),
            ]
            .spacing(3)
            .width(Length::Fill),
            small_btn("Import", import, place == 0),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    });
    let rows = column(rows).spacing(12).padding(Padding::ZERO.right(14));
    column![
        text("There are several downloads. The first one is most likely the right one.")
            .size(12)
            .color(text_muted()),
        container(slim_scrollable(rows)).max_height(300),
    ]
    .spacing(12)
    .into()
}
