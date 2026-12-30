//! The filters in use beside the number of fonts, and the panel with all there are.

use iced::widget::{column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Element, Length, Padding};
use yafa_core::{LicenseKind, script_label};

use crate::facets::{Choice, InstallFilter};
use crate::lettering::text;
use crate::overview::license_label;
use crate::state::{AppState, Message};
use crate::theme::{
    accent, choice_btn_style, choice_ink, floating_style, ghost_btn_style, text_muted, text_primary,
};
use crate::tooltip::tip;
use crate::widgets::{caption, label_btn, section_divider, slim_scrollable};

const CHIP_HEIGHT: f32 = 24.0;
/// Shown in the bar as long as there is no filter.
const QUICK_CHOICES: usize = 6;

pub(crate) fn chip<'a>(
    label: impl text::IntoFragment<'a>,
    is_on: bool,
    message: Message,
) -> Element<'a, Message> {
    let color = choice_ink(is_on);
    label_btn(label, 11.0, color, CHIP_HEIGHT)
        .padding([0, 8])
        .on_press(message)
        .style(choice_btn_style(is_on))
        .into()
}

pub(crate) fn view_filter_button(state: &AppState) -> Element<'_, Message> {
    let count = state.effective_filters().count();
    let label = if count > 0 {
        format!("Filters & Tags ({count}) ▾")
    } else {
        "Filters & Tags ▾".to_string()
    };
    let color = if count > 0 { accent() } else { text_primary() };
    let button = label_btn(label, 11.0, color, CHIP_HEIGHT)
        .padding([0, 10])
        .on_press(Message::ToggleFilterPanel)
        .style(ghost_btn_style(state.show_filters || count > 0));
    tip(
        button,
        "Narrow down by category, mood, language, source, license and more",
    )
}

/// The filters in use, or the most common ones to start with.
pub(crate) fn bar_chips(state: &AppState) -> Vec<Element<'_, Message>> {
    let filters = state.effective_filters();
    if filters.count() == 0 {
        let quick = state.filter_options.classifications.iter();
        return quick
            .take(QUICK_CHOICES)
            .map(|(tag, count)| {
                let label = format!("{tag} · {count}");
                chip(label, false, Message::ToggleTag(tag.clone()))
            })
            .collect();
    }

    let clear = label_btn("Clear all", 11.0, text_primary(), CHIP_HEIGHT)
        .padding([0, 8])
        .on_press(Message::ClearFilters)
        .style(ghost_btn_style(false));
    let mut chips = vec![clear.into()];
    if filters.install != InstallFilter::All {
        let label = format!("{} ×", filters.install.label());
        chips.push(chip(
            label,
            true,
            Message::SetInstallFilter(InstallFilter::All),
        ));
    }
    let removable = |label: &str, message| chip(format!("{label} ×"), true, message);
    for source in filters.sources {
        chips.push(removable(&source, Message::ToggleSource(source.clone())));
    }
    for license in filters.licenses {
        let label = match license_name(&license) {
            "Unknown" => "Unknown license",
            name => name,
        };
        chips.push(removable(label, Message::ToggleLicense(license.clone())));
    }
    for script in filters.scripts {
        let label = script_label(&script);
        chips.push(removable(label, Message::ToggleScript(script.clone())));
    }
    for tag in filters.tags {
        chips.push(removable(&tag, Message::ToggleTag(tag.clone())));
    }
    chips
}

/// Lies over the fonts, which change at once with every choice. A click beside it closes it.
pub(crate) fn view_filter_panel(state: &AppState) -> Option<Element<'_, Message>> {
    if !state.show_filters {
        return None;
    }
    let options = &state.filter_options;
    let filters = &state.filters;

    let mode = |label: &'static str, match_any: bool, hint: &'static str| {
        let is_on = filters.match_any == match_any;
        tip(chip(label, is_on, Message::SetMatchAny(match_any)), hint)
    };
    let clear = |label: &'static str, is_useful: bool, message| {
        let color = if is_useful {
            text_primary()
        } else {
            text_muted()
        };
        label_btn(label, 11.0, color, CHIP_HEIGHT)
            .padding([0, 8])
            .on_press_maybe(is_useful.then_some(message))
            .style(ghost_btn_style(false))
    };
    let header = row![
        text("Filters & Tags").size(15).color(text_primary()),
        space::horizontal(),
        muted("Match tags and scripts"),
        mode("All (AND)", false, "Only fonts with everything you choose"),
        mode("Any (OR)", true, "Fonts with at least one of your choices"),
        space::horizontal().width(8),
        clear("Clear Tags", !filters.tags.is_empty(), Message::ClearTags),
        clear("✕", true, Message::ToggleFilterPanel),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut sections = column![].spacing(16).padding(Padding::ZERO.right(14));
    if state.shows_install_filter() {
        let total = options.installed + options.not_installed;
        let choices = [
            (InstallFilter::All, total),
            (InstallFilter::Installed, options.installed),
            (InstallFilter::NotInstalled, options.not_installed),
        ];
        let chips = choices.map(|(choice, count)| {
            let label = format!("{} · {count}", choice.label());
            let is_on = filters.install == choice;
            chip(label, is_on, Message::SetInstallFilter(choice))
        });
        sections = sections.push(section("Install status", chips));
    }

    let chips = |choices: &[Choice],
                 is_on: &dyn Fn(&str) -> bool,
                 label: fn(&str) -> &str,
                 message: fn(String) -> Message| {
        let chip = |(value, count): &Choice| {
            let label = format!("{} · {count}", label(value));
            chip(label, is_on(value), message(value.clone()))
        };
        choices.iter().map(chip).collect::<Vec<_>>()
    };
    let has_tag = |tag: &str| filters.tags.contains(tag);
    let tags = |choices: &[Choice]| chips(choices, &has_tag, |tag| tag, Message::ToggleTag);
    if state.shows_source_filter() {
        let sources = chips(
            &options.sources,
            &|source| filters.sources.contains(source),
            |source| source,
            Message::ToggleSource,
        );
        sections = push_section(sections, "Source", sources);
    }
    if state.shows_license_filter() {
        let licenses = chips(
            &options.licenses,
            &|license| filters.licenses.contains(license),
            license_name,
            Message::ToggleLicense,
        );
        sections = push_section(sections, "License", licenses);
    }
    sections = push_section(sections, "Classification", tags(&options.classifications));
    sections = push_section(sections, "Mood & style", tags(&options.moods));
    let scripts = chips(
        &options.scripts,
        &|script| filters.scripts.contains(script),
        script_label,
        Message::ToggleScript,
    );
    sections = push_section(sections, "Script / language", scripts);
    let custom = tags(&options.custom_tags);
    sections = if custom.is_empty() {
        let hint = "None yet. Add them in the overview of a font, or with Tag… while several fonts are selected.";
        sections.push(column![caption("Custom tags", 10.0), muted(hint)].spacing(8))
    } else {
        sections.push(section("Custom tags", custom))
    };

    let panel =
        container(column![header, section_divider(), slim_scrollable(sections)].spacing(14))
            .max_width(680)
            .padding(18)
            .style(|_| floating_style(None));
    let backdrop = container(opaque(panel))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::new(16.0).top(6.0));
    Some(opaque(
        mouse_area(backdrop).on_press(Message::ToggleFilterPanel),
    ))
}

fn license_name(id: &str) -> &str {
    license_label(LicenseKind::from_str_lossy(id))
}

fn muted<'a>(content: &'a str) -> Element<'a, Message> {
    text(content).size(11).color(text_muted()).into()
}

fn section<'a>(
    title: &'static str,
    chips: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    let chips = row(chips).spacing(5).wrap().vertical_spacing(5);
    column![caption(title, 10.0), chips].spacing(8).into()
}

/// Leaves out a category without choices.
fn push_section<'a>(
    sections: iced::widget::Column<'a, Message>,
    title: &'static str,
    chips: Vec<Element<'a, Message>>,
) -> iced::widget::Column<'a, Message> {
    if chips.is_empty() {
        sections
    } else {
        sections.push(section(title, chips))
    }
}
