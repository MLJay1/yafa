use std::collections::HashMap;

use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, column, container, hover, keyed_column, opaque, progress_bar, row, slider, space,
    stack,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use yafa_core::{Design, GridLayout, IssueSeverity, LibraryProblem};
use yafa_os::SystemFontOrigin;
use yafa_sources::ProviderKind;

use crate::activity::view_activity;
use crate::colors::{color_button, view_color_panel};
use crate::compare::view_compare_modal;
use crate::context_menu::{RightPresses, view_context_menu};
use crate::design::{design, shape};
use crate::dialogs::{
    view_active_bar, view_collection_bar, view_collision_modal, view_confirm_modal,
    view_drag_drop_overlay, view_toast,
};
use crate::doubles::view_doubles;
use crate::filter_panel::{bar_chips, chip, view_filter_button, view_filter_panel};
use crate::grid::view_grid;
use crate::installs::{InstallJob, InstallStatus, plural};
use crate::lettering::{label_font, text, text_input};
use crate::library::describe_problem;
use crate::linking::view_link_picker;
use crate::overview::view_overview_modal;
use crate::selection::view_selection_bar;
use crate::settings::view_settings_modal;
use crate::settings::{layout_hint, release_url};
use crate::shortcut_views::view_shortcuts;
use crate::shortcuts::ShortcutAction;
use crate::side_scroll::SideScroll;
use crate::state::{
    AppState, CanvasTheme, MAX_FONT_SIZE_PX, MAX_INSTALL_LIST_HEIGHT, MIN_FONT_SIZE_PX, Message,
    NavView, SIDEBAR_WIDTH, SamplePreset, Screen, SortOrder, SystemOriginFilter,
};
use crate::theme::{
    CONTENT_LINE, accent, accent_btn_style, accent_slider_style, active_green, bar_style,
    bg_surface, bg_window, choice_btn_style, choice_ink, content_bg, content_edge_style,
    content_style, control_label_style, control_line, danger_btn_style, danger_red, floating_style,
    ghost_btn_style, hairline, menu_entry_style, minimal_input_style, nav_btn_style, nav_ink,
    on_accent, sidebar_style, text_muted, text_primary, tile_style, transparent_btn_style,
    use_appearance, warn_amber,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{
    OverviewPictures, Picture, caption, dot, label_btn, nav_btn, notice_bar, section_divider,
    slim_scrollable, small_btn, toggle_track, truncate_label, vertical_divider,
};

/// Top-level `iced` view builder.
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    state: &'a AppState,
    search_input_id: &Id,
    card_preview_input_id: &Id,
    scrollable_id: &Id,
    card_handles: &'a HashMap<String, Picture>,
    card_preview_handle: Option<&'a Picture>,
    overview_pictures: OverviewPictures<'a>,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
) -> Element<'a, Message> {
    use_appearance(state.appearance);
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
            overview_pictures,
            compare_handle,
        ),
    }
}

fn view_onboarding<'a>(folder_input: &'a str, error: Option<&'a str>) -> Element<'a, Message> {
    let mut card = column![
        text("Yafa").size(40).color(text_primary()),
        text("Yet Another Font App — local-first, cross-platform font manager")
            .size(14)
            .color(text_muted()),
        space::vertical().height(12),
        caption("Portable library folder", 11.0),
        row![
            text_input("Path to YafaFonts", folder_input)
                .on_input(Message::OnboardingPathChanged)
                .on_submit(Message::ConfirmOnboarding)
                .padding(12)
                .width(Length::Fill)
                .style(minimal_input_style),
            button(
                text("Browse…").font(label_font(false))
                    .size(13)
                    .color(text_primary())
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
            .color(text_muted()),
    ]
    .spacing(12)
    .max_width(580);

    if let Some(err) = error {
        card = card.push(text(err).size(12).color(warn_amber()));
    }

    card = card.push(
        row![
            space::horizontal(),
            button(
                text("Get Started")
                    .font(label_font(false))
                    .size(13)
                    .color(on_accent())
                    .wrapping(Wrapping::None)
            )
            .on_press(Message::ConfirmOnboarding)
            .padding([12, 26])
            .style(accent_btn_style()),
        ]
        .align_y(Alignment::Center),
    );

    container(
        container(card)
            .padding(36)
            .style(|_| tile_style(bg_surface(), hairline())),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(|_| container::Style::from(bg_window()))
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
    card_handles: &'a HashMap<String, Picture>,
    card_preview_handle: Option<&'a Picture>,
    overview_pictures: OverviewPictures<'a>,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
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

    // In a column of their own, because iced recognizes a widget by its place among its
    // neighbours. A note that comes or goes would otherwise move the grid back to its top.
    let notes = column![view_collection_bar(state)]
        .push(view_active_bar(state))
        .push(
            state
                .library_problem
                .as_ref()
                .map(|p| view_library_problem(state, p)),
        )
        .push(view_library_issues(state))
        .push(view_provider_failures(state))
        .push(view_app_update(state))
        .push(view_downloads(state))
        .push(view_font_updates(state))
        .width(Length::Fill);

    let center_pane = column![controls, meta_bar, notes]
        .push(stack![grid, view_floating(state)].push(view_filter_panel(state)))
        .width(Length::Fill)
        .height(Length::Fill);

    let line = if design() == Design::Fluent {
        CONTENT_LINE
    } else {
        0.0
    };
    let center_pane = container(container(center_pane).style(|_| content_style()))
        .padding(Padding::ZERO.top(line).left(line))
        .style(|_| content_edge_style());
    let panes = row![sidebar]
        .push(has_dividers().then(vertical_divider))
        .push(center_pane)
        .width(Length::Fill)
        .height(Length::Fill);

    let workspace = container(panes)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style::from(bg_window()));

    let right_presses = Element::new(RightPresses);
    let mut root_layers = stack![workspace, right_presses]
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(drawer) = &state.drawer {
        root_layers = root_layers.push(view_overview_modal(state, drawer, overview_pictures));
    }

    if let Some(compare_modal) = view_compare_modal(state, compare_handle) {
        root_layers = root_layers.push(compare_modal);
    }

    if state.show_settings {
        root_layers = root_layers.push(view_settings_modal(state));
    }

    if let Some(color_panel) = view_color_panel(state) {
        root_layers = root_layers.push(color_panel);
    }

    if state.show_shortcuts {
        root_layers = root_layers.push(view_shortcuts(state));
    }

    if let Some(doubles) = &state.doubles {
        root_layers = root_layers.push(view_doubles(state, doubles));
    }

    if let Some(picker) = &state.linking {
        root_layers = root_layers.push(view_link_picker(state, picker));
    }

    if state.show_activity {
        root_layers = root_layers.push(view_activity(state));
    }

    if let Some(collision_modal) = view_collision_modal(state) {
        root_layers = root_layers.push(collision_modal);
    }

    if let Some(action) = &state.confirm {
        root_layers = root_layers.push(view_confirm_modal(action, state.is_cancel_chosen));
    }

    // Keep toasts above modals so notifications triggered inside Settings/Overview/Compare are
    // visible and clickable.
    if let Some(toast) = view_toast(state) {
        let bottom_offset = if state.has_dialog_open() {
            24.0
        } else {
            let covered = state.covered_height();
            if covered > 0.0 { covered } else { 24.0 }
        };
        let left_offset = if state.has_dialog_open() { 24.0 } else { 244.0 };
        root_layers = root_layers.push(
            container(toast)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(Padding {
                    top: 0.0,
                    right: 24.0,
                    bottom: bottom_offset,
                    left: left_offset,
                }),
        );
    }

    if let Some(menu) = view_context_menu(state) {
        root_layers = root_layers.push(menu);
    }

    if state.drag_hovered {
        root_layers = root_layers.push(view_drag_drop_overlay());
    }

    root_layers.into()
}

/// Installs and the actions for selected fonts, in front of the lower edge of the grid.
/// They come and go without moving the fonts.
fn view_floating(state: &AppState) -> Element<'_, Message> {
    // The keys tell iced which is which. Without them, a new bar would scroll the installs
    // back to the first one.
    let floating = [view_installs(state), view_selection_bar(state)];
    let floating = (0..)
        .zip(floating)
        .filter_map(|(key, element)| Some((key, element?)));
    container(
        keyed_column(floating)
            .spacing(10)
            .align_items(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(16)
    .align_x(Alignment::Center)
    .align_y(Alignment::End)
    .into()
}

/// Explains why the library is on hold and offers the ways out.
fn view_library_problem<'a>(state: &'a AppState, problem: &LibraryProblem) -> Element<'a, Message> {
    let (title, detail) = describe_problem(problem);
    let mut actions = row![small_btn("Check again", Message::CheckLibraryAgain, true)].spacing(8);

    if state.confirm_start_fresh {
        actions = row![
            text("Favorites, collections and active fonts will be reset. The old file is kept.")
                .size(12)
                .color(warn_amber()),
            small_btn("Reset", Message::StartFresh, true),
            small_btn("Cancel", Message::AskStartFresh(false), false),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
    } else if matches!(problem, LibraryProblem::LibraryEmpty { .. }) {
        actions = actions.push(small_btn(
            "It's meant to be empty",
            Message::AcceptEmptyLibrary,
            false,
        ));
    } else {
        if let Some(age) = &state.backup_age
            && !matches!(problem, LibraryProblem::FolderMissing { .. })
        {
            actions = actions.push(small_btn(
                format!("Restore backup ({age})"),
                Message::RestoreStateBackup,
                false,
            ));
        }
        actions = actions.push(small_btn(
            "Start fresh…",
            Message::AskStartFresh(true),
            false,
        ));
    }

    notice_panel(
        column![
            text(title).size(14).color(warn_amber()),
            text(detail).size(12).color(text_primary()),
            actions,
        ]
        .spacing(10),
        warn_amber(),
    )
}

/// One-line summary of import and activation notes, expandable to the full list.
fn view_library_issues(state: &AppState) -> Option<Element<'_, Message>> {
    let missing = state.missing_active.len();
    let in_use: usize = state.fonts_in_use.iter().map(|f| f.files.len()).sum();
    let total = state.library_issues.len() + usize::from(missing > 0) + usize::from(in_use > 0);
    if total == 0 {
        return None;
    }
    let has_warning = missing > 0
        || in_use > 0
        || state
            .library_issues
            .iter()
            .any(|i| i.severity == IssueSeverity::Warning);
    let accent = if has_warning {
        warn_amber()
    } else {
        hairline()
    };

    let summary = row![
        text(format!(
            "{total} note{} about your library",
            if total == 1 { "" } else { "s" }
        ))
        .size(12)
        .color(if has_warning {
            warn_amber()
        } else {
            text_primary()
        }),
        space::horizontal(),
        small_btn(
            if state.show_issue_details {
                "Hide"
            } else {
                "Details"
            },
            Message::ToggleIssueDetails,
            false,
        ),
        small_btn("Copy", Message::CopyIssues, false),
        small_btn("Dismiss", Message::DismissIssues, false),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut content = column![summary].spacing(10);
    if state.show_issue_details {
        let mut list = column![].spacing(8).padding(Padding::ZERO.right(14));
        if missing > 0 {
            list = list.push(
                row![
                    column![
                        text("Active fonts not in the library")
                            .size(12)
                            .color(text_primary()),
                        text(format!(
                            "{}. They are activated again as soon as the files are back.",
                            state.missing_active.join(", ")
                        ))
                        .size(12)
                        .color(text_muted()),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    small_btn("Forget them", Message::ForgetMissingFonts, false),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if in_use > 0 {
            let mut names: Vec<_> = state.fonts_in_use.iter().map(|f| f.name.as_str()).collect();
            let others = names.len().saturating_sub(5);
            names.truncate(5);
            let mut fonts = names.join(", ");
            if others > 0 {
                fonts.push_str(&format!(" and {others} more"));
            }
            let retry = if state.is_retrying_move() {
                "Trying…"
            } else {
                "Try again"
            };
            list =
                list.push(
                    row![
                        column![
                        text(format!("{} could not be removed", plural(in_use, "old file")))
                            .size(12)
                            .color(text_primary()),
                        text(format!(
                            "{fonts}: copied to My Library, but also still installed the old way. \
                             Close programs that show fonts, such as browsers or Office, then \
                             try again. For fonts of everyone on this computer, Windows also \
                             asks for your permission."
                        ))
                        .size(12)
                        .color(text_muted()),
                    ]
                        .spacing(2)
                        .width(Length::Fill),
                        small_btn(retry, Message::RetryMove, false),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
        }
        for issue in &state.library_issues {
            list = list.push(
                column![
                    text(&issue.subject).size(12).color(text_primary()),
                    text(&issue.detail).size(12).color(text_muted()),
                ]
                .spacing(2)
                .width(Length::Fill),
            );
        }
        content = content.push(container(slim_scrollable(list)).max_height(200));
    }
    Some(notice_panel(content, accent))
}

/// Says which online sources are missing or outdated, and why.
fn view_provider_failures(state: &AppState) -> Option<Element<'_, Message>> {
    if state.active_view != NavView::BrowseOnline {
        return None;
    }
    let failures: Vec<_> = state.visible_provider_failures().collect();
    let first = failures.first()?;

    let mut list = column![].spacing(4);
    if failures.iter().all(|f| f.reason == first.reason) && failures.len() > 1 {
        let names: Vec<_> = failures
            .iter()
            .map(|f| provider_name(&f.provider_id))
            .collect();
        list = list.push(failure_line(names.join(", "), &first.reason));
    } else {
        for failure in &failures {
            list = list.push(failure_line(
                provider_name(&failure.provider_id),
                &failure.reason,
            ));
        }
    }
    let title = match failures.len() {
        1 => "One online source could not be refreshed".to_string(),
        n => format!("{n} online sources could not be refreshed"),
    };

    Some(notice_panel(
        row![
            column![text(title).size(12).color(warn_amber()), list]
                .spacing(6)
                .width(Length::Fill),
            small_btn(
                if state.is_syncing_catalog {
                    "Retrying…"
                } else {
                    "Retry"
                },
                Message::RetryFailedProviders,
                true
            ),
            small_btn("Dismiss", Message::DismissProviderFailures, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        warn_amber(),
    ))
}

/// Tells about a new version of Yafa.
fn view_app_update(state: &AppState) -> Option<Element<'_, Message>> {
    let version = state.announced_app_version()?;
    let title = format!("Yafa {version} is available");
    let own = concat!("You have version ", env!("CARGO_PKG_VERSION"), ".");
    Some(notice_panel(
        row![
            column![
                text(title).size(12).color(text_primary()),
                text(own).size(12).color(text_muted()),
            ]
            .spacing(4)
            .width(Length::Fill),
            tip(
                small_btn(
                    "Download…",
                    Message::OpenExternalUrl(release_url(version)),
                    true
                ),
                "Open the page of this version in your browser",
            ),
            small_btn("Dismiss", Message::DismissAppUpdate, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        hairline(),
    ))
}

/// Offers to import fonts that the user has downloaded with a browser.
fn view_downloads(state: &AppState) -> Option<Element<'_, Message>> {
    let title = match &state.downloads[..] {
        [] => return None,
        [file] => format!(
            "You have downloaded {}",
            file.file_name().unwrap_or_default().to_string_lossy()
        ),
        files => format!("You have downloaded {} files with fonts", files.len()),
    };
    Some(notice_panel(
        row![
            column![
                text(title).size(12).color(text_primary()),
                text("Import into My Library? The originals stay in your downloads folder.")
                    .size(12)
                    .color(text_muted()),
            ]
            .spacing(4)
            .width(Length::Fill),
            small_btn("Import", Message::ImportDownloads, true),
            small_btn("Dismiss", Message::DismissDownloads, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        hairline(),
    ))
}

/// Tells about new versions of fonts in the library.
fn view_font_updates(state: &AppState) -> Option<Element<'_, Message>> {
    let is_library = state.active_view == NavView::MyLibrary
        && !state.favorites_only
        && state.selected_collection.is_none();
    if !is_library || state.updates_dismissed {
        return None;
    }
    let fonts = state.outdated_fonts();
    let names: Vec<&str> = fonts.iter().map(|font| font.name.as_str()).collect();
    let (title, action) = match names[..] {
        [] => return None,
        [name] => (format!("There is a new version of {name}"), "Update"),
        _ => (
            format!("{} fonts have a new version", names.len()),
            "Update All",
        ),
    };
    const MAX_LISTED: usize = 6;
    let list = (names.len() > 1).then(|| {
        let mut list = names[..names.len().min(MAX_LISTED)].join(", ");
        if names.len() > MAX_LISTED {
            list.push_str(&format!(" and {} more", names.len() - MAX_LISTED));
        }
        text(list).size(12).color(text_muted())
    });
    Some(notice_panel(
        row![
            column![text(title).size(12).color(text_primary())]
                .push(list)
                .spacing(4)
                .width(Length::Fill),
            small_btn(action, Message::UpdateAllFonts, true),
            small_btn("Dismiss", Message::DismissUpdates, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        hairline(),
    ))
}

fn failure_line<'a>(who: String, reason: &'a str) -> Element<'a, Message> {
    text(format!("{who}: {reason}."))
        .size(12)
        .color(text_muted())
        .into()
}

fn provider_name(id: &str) -> String {
    ProviderKind::from_id(id).display_name().to_string()
}

/// Running and failed installs, and other work whose progress is known.
fn view_installs(state: &AppState) -> Option<Element<'_, Message>> {
    if state.install_lines() == 0 {
        return None;
    }
    // Fonts that are not being downloaded yet are only counted.
    let is_waiting = |job: &&InstallJob| job.status == InstallStatus::Waiting;
    let waiting = state.installs.iter().filter(is_waiting).count();
    // Leaves room for the scrollbar once there are more jobs than fit.
    let scrollbar_room = if state.install_lines() > 3 { 14 } else { 0 };
    let mut list = column![]
        .spacing(8)
        .padding(Padding::ZERO.right(scrollbar_room));
    for (work, detail, fraction) in state.activity.in_progress() {
        list = list.push(view_progress(&work.title, fraction, detail, None));
    }
    for job in state.installs.iter().filter(|job| !is_waiting(job)) {
        list = list.push(view_install_job(job));
    }
    if waiting == 1 {
        for job in state.installs.iter().filter(is_waiting) {
            list = list.push(view_install_job(job));
        }
    } else if waiting > 1 {
        list = list.push(
            row![
                text(format!("{waiting} more waiting"))
                    .size(12)
                    .color(text_muted())
                    .width(Length::Fill),
                small_btn("Cancel all", Message::CancelAllInstalls, false),
            ]
            .align_y(Alignment::Center),
        );
    }
    let has_failed = state.installs.iter().any(|job| !job.is_running());
    let outline = has_failed.then(warn_amber);
    Some(opaque(
        container(container(slim_scrollable(list)).max_height(MAX_INSTALL_LIST_HEIGHT))
            .max_width(720)
            .padding([10, 14])
            .style(move |_| floating_style(outline)),
    ))
}

pub(crate) fn view_install_job(job: &InstallJob) -> Element<'_, Message> {
    let line = row![].spacing(12).align_y(Alignment::Center);
    if !job.is_running() {
        return line
            .push(
                column![
                    text(format!("{} was not {}", job.name, job.verb()))
                        .size(12)
                        .color(warn_amber()),
                    text(job.detail()).size(12).color(text_muted()),
                ]
                .spacing(2)
                .width(Length::Fill),
            )
            .push(small_btn(
                "Retry",
                Message::RetryInstall(job.slug.clone()),
                true,
            ))
            .push(small_btn(
                "Dismiss",
                Message::DismissInstall(job.slug.clone()),
                false,
            ))
            .into();
    }

    let cancel = job
        .can_cancel()
        .then(|| Message::CancelInstall(job.slug.clone()));
    let fraction = job.fraction().unwrap_or(0.0);
    view_progress(&job.name, fraction, job.detail(), cancel)
}

/// One line about something that is being done, with a bar.
pub(crate) fn view_progress<'a>(
    title: &str,
    fraction: f32,
    detail: impl text::IntoFragment<'a>,
    cancel: Option<Message>,
) -> Element<'a, Message> {
    let line = row![]
        .spacing(12)
        .align_y(Alignment::Center)
        .push(
            text(truncate_label(title, 34))
                .size(12)
                .color(text_primary())
                .wrapping(Wrapping::None)
                .width(Length::Fixed(200.0)),
        )
        .push(
            progress_bar(0.0..=1.0, fraction)
                .length(Length::Fill)
                .girth(Length::Fixed(4.0))
                .style(|_| progress_bar::Style {
                    background: Background::Color(hairline()),
                    bar: Background::Color(accent()),
                    border: Border::default(),
                }),
        )
        .push(
            text(detail)
                .size(12)
                .color(text_muted())
                .wrapping(Wrapping::None)
                .width(Length::Fixed(160.0)),
        );
    let action: Element<'_, Message> = match cancel {
        Some(cancel) => small_btn("Cancel", cancel, false),
        None => space::horizontal().into(),
    };
    line.push(
        container(action)
            .width(Length::Fixed(72.0))
            .height(Length::Fixed(26.0))
            .align_x(Alignment::End),
    )
    .into()
}

fn notice_panel<'a>(
    content: impl Into<Element<'a, Message>>,
    accent: Color,
) -> Element<'a, Message> {
    notice_bar(content.into(), 10.0, Some(accent))
}

fn view_sidebar(state: &AppState) -> Element<'_, Message> {
    let active_count = state.active_local_count();
    let online_count = state.enabled_online_count();
    let library_count = state.local_families.len();
    let (system_count, _, _) = state.system_family_counts();

    let nav_button =
        |label: &'static str, count: String, active: bool, hint: &'static str, message| {
            let fg = nav_ink(active);
            let muted = if active && design() != Design::Fluent {
                fg
            } else {
                text_muted()
            };
            let content = row![
                text(label)
                    .size(shape().nav_text)
                    .font(label_font(active))
                    .color(fg)
                    .wrapping(Wrapping::None),
                space::horizontal(),
                text(count).size(11).color(muted).wrapping(Wrapping::None),
            ]
            .align_y(Alignment::Center);
            let button = nav_btn(content, active, shape().nav_height, 14.0)
                .on_press(message)
                .style(nav_btn_style(active));
            with_tooltip(button, hint, None, Side::Right)
        };
    let nav_item = |label: &'static str, count: usize, target: NavView, hint| {
        let count = if state.is_view_loading(target) {
            "…".to_string()
        } else {
            count.to_string()
        };
        let active = state.active_view == target
            && !state.favorites_only
            && state.selected_collection.is_none();
        nav_button(label, count, active, hint, Message::SelectView(target))
    };
    let fav_btn = nav_button(
        "Favorites",
        format!("★ {}", state.yafa_state.favorites.len()),
        state.favorites_only,
        "Everything you marked with ★, installed or not",
        Message::ToggleFavoritesOnly,
    );

    let mut collections_col = column![caption("Collections", 10.0)].spacing(4);

    for name in state.yafa_state.collections.keys() {
        collections_col = collections_col.push(view_collection_row(state, name));
    }

    let create_col = row![
        text_input("New collection…", &state.new_collection_input)
            .on_input(Message::NewCollectionInputChanged)
            .on_submit(Message::CreateCollection)
            .size(12)
            .padding([6, 8])
            .width(Length::Fill)
            .style(minimal_input_style),
        with_tooltip(
            button(
                text("+")
                    .font(label_font(false))
                    .size(13)
                    .color(text_primary())
                    .wrapping(Wrapping::None)
            )
            .on_press(Message::CreateCollection)
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(30.0))
            .padding([5, 10])
            .style(ghost_btn_style(false)),
            "Create a collection with this name",
            None,
            Side::Right,
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    // Fixed single-line height + Wrapping::None guarantees zero layout shift between states.
    let is_refreshing = state.is_syncing_catalog || state.is_refreshing();
    let refresh_label = if state.is_syncing_catalog {
        "Syncing…"
    } else if is_refreshing {
        "Checking…"
    } else {
        "Refresh"
    };
    let refresh_hint = if state.refreshes_catalog() {
        "Load the newest online fonts and look for changes in your library and the system"
    } else {
        "Look for changes in your library and the system. In Browse Online, this also loads the \
         newest online fonts."
    };

    let status_text = state.status_banner.as_deref().unwrap_or("Ready");
    let status_lower = status_text.to_ascii_lowercase();
    let status_color = if status_lower.contains("failed") || status_lower.contains("error") {
        warn_amber()
    } else {
        text_muted()
    };

    let navigation = column![
        nav_item(
            "Browse Online",
            online_count,
            NavView::BrowseOnline,
            "Free fonts to preview and install"
        ),
        nav_item(
            "My Library",
            library_count,
            NavView::MyLibrary,
            "All fonts in your library folder"
        ),
        nav_item(
            "Active",
            active_count,
            NavView::Active,
            "Fonts from your library that other apps can use right now"
        ),
        nav_item(
            "System",
            system_count,
            NavView::System,
            "Fonts that were installed without Yafa. They can't be switched off here."
        ),
        fav_btn,
    ]
    .spacing(shape().nav_gap);

    let sidebar_col = column![
        navigation,
        space::vertical().height(14),
        // The bar gets its own space instead of covering the switches.
        slim_scrollable(collections_col)
            .spacing(0)
            .height(Length::Fill),
        create_col,
        space::vertical().height(10),
        with_tooltip(
            button(text(status_text).size(11).color(status_color))
                .width(Length::Fill)
                .height(Length::Fixed(34.0))
                .padding(0)
                .clip(true)
                .on_press(Message::ToggleActivity)
                .style(transparent_btn_style()),
            "See what Yafa is doing and has done",
            None,
            Side::Right,
        ),
        row![
            with_tooltip(
                button(
                    container(
                        text("Import Fonts…")
                            .font(label_font(false))
                            .size(12)
                            .color(text_primary())
                            .wrapping(Wrapping::None)
                    )
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                )
                .width(Length::Fill)
                .height(Length::Fixed(36.0))
                .padding([0, 8])
                .on_press(Message::ImportFilesPressed)
                .style(ghost_btn_style(false)),
                "Copy font files or .zip archives into your library",
                state.shortcut(ShortcutAction::ImportFonts),
                Side::Right,
            ),
            with_tooltip(
                label_btn("Folder…", 12.0, text_primary(), 36.0)
                    .on_press(Message::ImportFolderPressed)
                    .style(ghost_btn_style(false)),
                "Import all fonts in a folder",
                None,
                Side::Right,
            ),
        ]
        .spacing(6),
        row![
            with_tooltip(
                button(
                    container(
                        text("Settings")
                            .font(label_font(false))
                            .size(12)
                            .color(text_primary())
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
                "Appearance, installing, font sources and shortcuts",
                state.shortcut(ShortcutAction::OpenSettings),
                Side::Right,
            ),
            with_tooltip(
                button(
                    container(
                        text(refresh_label)
                            .font(label_font(false))
                            .size(12)
                            .color(if is_refreshing {
                                accent()
                            } else {
                                text_primary()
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
                .style(ghost_btn_style(is_refreshing)),
                refresh_hint,
                state.shortcut(ShortcutAction::RefreshCatalog),
                Side::Right,
            ),
        ]
        .spacing(6),
    ]
    .spacing(6)
    .height(Length::Fill);

    container(sidebar_col)
        .width(SIDEBAR_WIDTH)
        .height(Length::Fill)
        .padding(16)
        .style(|_| sidebar_style())
        .into()
}

/// A collection in the sidebar: how much of it is active, a switch for all of it, and a button
/// to delete it that appears under the mouse.
fn view_collection_row<'a>(state: &AppState, name: &str) -> Element<'a, Message> {
    let is_selected = state.selected_collection.as_deref() == Some(name);
    let is_confirming = state.confirm_delete_collection.as_deref() == Some(name);
    let (total, local, active) = state.collection_local_stats(name);
    let (color, knob_place) = if active == 0 {
        (text_muted(), Alignment::Start)
    } else if active < local {
        (warn_amber(), Alignment::Center)
    } else {
        (active_green(), Alignment::End)
    };
    let faded = |color: Color, is_faded: bool| color.scale_alpha(if is_faded { 0.45 } else { 1.0 });

    let label = row![
        dot(7.0, faded(color, active == 0)),
        text(truncate_label(name, if is_confirming { 11 } else { 14 }))
            .size(12)
            .color(if is_selected { accent() } else { text_muted() })
            .wrapping(Wrapping::None),
        space::horizontal(),
        text(total.to_string())
            .size(10)
            .color(text_muted())
            .wrapping(Wrapping::None),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    let select = button(container(label).center_y(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(COLLECTION_ROW_HEIGHT))
        .padding([0, 10])
        // A second click goes back to the fonts of the view above.
        .on_press(Message::SelectCollection(
            (!is_selected).then(|| name.to_string()),
        ))
        .style(move |theme, status| {
            if design() == Design::Editorial {
                ghost_btn_style(is_selected)(theme, status)
            } else {
                nav_btn_style(is_selected)(theme, status)
            }
        });

    let row = row![].spacing(4).align_y(Alignment::Center);
    if is_confirming {
        let delete = Message::DeleteCollection(name.to_string());
        return row
            .push(select)
            .push(
                collection_button("✓", danger_red())
                    .on_press(delete)
                    .style(danger_btn_style(false)),
            )
            .push(
                collection_button("×", text_muted())
                    .on_press(Message::AskDeleteCollection(None))
                    .style(ghost_btn_style(false)),
            )
            .into();
    }

    // Takes the place of the number while the mouse is there.
    let delete = collection_button("×", text_primary())
        .on_press(Message::AskDeleteCollection(Some(name.to_string())))
        .style(|theme, status| button::Style {
            background: Some(Background::Color(bg_surface())),
            ..ghost_btn_style(false)(theme, status)
        });
    let fonts = plural(total, "font");
    let summary = format!("{name}: {fonts}, {local} installed, {active} active");
    let row = row.push(with_tooltip(
        hover(
            select,
            container(with_tooltip(
                delete,
                "Delete this collection. The fonts stay.",
                None,
                Side::Right,
            ))
            .width(Length::Fill)
            .align_x(Alignment::End),
        ),
        summary,
        None,
        Side::Right,
    ));
    if local == 0 {
        // Nothing to activate, but the rows stay equally wide.
        return row
            .push(space::horizontal().width(COLLECTION_SWITCH_WIDTH))
            .into();
    }
    let set_active = Message::SetCollectionActive {
        collection: name.to_string(),
        active: active < local,
    };
    let switch = button(container(toggle_track(knob_place, color)).center(Length::Fill))
        .width(Length::Fixed(COLLECTION_SWITCH_WIDTH))
        .height(Length::Fixed(COLLECTION_ROW_HEIGHT))
        .padding(0)
        .on_press(set_active)
        .style(menu_entry_style(text_primary(), false));
    let hint = if active < local {
        "Activate all fonts in this collection"
    } else {
        "Deactivate all fonts in this collection"
    };
    row.push(with_tooltip(switch, hint, None, Side::Right))
        .into()
}

const COLLECTION_ROW_HEIGHT: f32 = 30.0;
const COLLECTION_SWITCH_WIDTH: f32 = 38.0;

fn collection_button<'a>(icon: &'static str, color: Color) -> button::Button<'a, Message> {
    let icon = text(icon).size(12).color(color).wrapping(Wrapping::None);
    button(container(icon).center(Length::Fill))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(COLLECTION_ROW_HEIGHT))
        .padding(0)
}

fn view_controls<'a>(state: &'a AppState, search_input_id: &Id) -> Element<'a, Message> {
    // Row 1: Search (+ Clear) | Fixed-width Exact/Fuzzy | Fixed-width Commercial-safe | Size slider
    let search_input = text_input(
        "Search fonts, \"exact phrase\", or tags (e.g. nova serif)…",
        &state.search_query,
    )
    .id(search_input_id.clone())
    .on_input(Message::SearchChanged)
    .size(13)
    .padding([10, 14])
    .width(Length::Fill)
    .style(minimal_input_style);

    let search_input = with_tooltip(
        search_input,
        "Search by name, maker, tag, style or note",
        state.shortcut(ShortcutAction::FocusSearch),
        Side::Below,
    );
    let mut search_row = row![search_input]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(4));
    if !state.search_query.is_empty() {
        search_row = search_row.push(
            button(
                container(
                    text("✕")
                        .font(label_font(false))
                        .size(11)
                        .color(text_muted())
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(32.0))
            .padding(0)
            .on_press(Message::ClearSearch)
            .style(ghost_btn_style(false)),
        );
    }

    let exact_active = state.search_exact;
    let exact_btn = button(
        container(
            text(if exact_active { "Exact" } else { "Fuzzy" })
                .font(label_font(false))
                .size(11)
                .color(if exact_active {
                    on_accent()
                } else {
                    text_muted()
                })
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
    .style(choice_btn_style(exact_active));
    let exact_btn = tip(
        exact_btn,
        if exact_active {
            "Only exact matches. Click to forgive typos again."
        } else {
            "Forgives typos. Click to find only exact matches."
        },
    );

    let safe_active = state.commercial_safe_only;
    let safe_btn: Element<'a, Message> = if !state.license_filter_applies() {
        let label = container(
            text("All licenses")
                .size(11)
                .color(text_muted())
                .wrapping(Wrapping::None),
        )
        .center_x(Length::Fixed(122.0))
        .center_y(Length::Fixed(32.0))
        .style(|_| control_label_style(content_bg(), control_line()));
        tip(label, "Fonts you already have are always listed")
    } else {
        let button = button(
            container(
                text(if safe_active {
                    "Commercial-safe"
                } else {
                    "All licenses"
                })
                .font(label_font(false))
                .size(11)
                .color(if safe_active {
                    active_green()
                } else {
                    warn_amber()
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
        tip(
            button,
            if safe_active {
                "Hides fonts for personal use only. Click to show all licenses."
            } else {
                "Includes fonts for personal use only. Click to hide them."
            },
        )
    };

    let size_control = row![
        text(format!("{:.0}px", state.font_size_px))
            .size(12)
            .color(text_primary())
            .wrapping(Wrapping::None)
            .width(42),
        tip(
            slider(
                MIN_FONT_SIZE_PX..=MAX_FONT_SIZE_PX,
                state.font_size_px,
                Message::FontSizeChanged
            )
            .step(1.0_f32)
            .width(150)
            .style(accent_slider_style),
            "Size of the previews"
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let row1 = container(
        row![search_row, exact_btn, safe_btn, size_control]
            .spacing(10)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([6, 16]))
    .style(|_| bar_style());

    // Row 2: Your Text (+ Clear) | Presets | Columns (1/2/3) | Fixed-width Canvas | Reset All
    let sample_input = text_input("Your Text", &state.sample_text)
        .on_input(Message::SampleTextChanged)
        .size(13)
        .padding([10, 14])
        .width(Length::Fill)
        .style(minimal_input_style);

    let mut sample_row = row![sample_input]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(3));
    if !state.sample_text.is_empty() {
        sample_row = sample_row.push(
            button(
                container(
                    text("✕")
                        .font(label_font(false))
                        .size(11)
                        .color(text_muted())
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(32.0))
            .padding(0)
            .on_press(Message::ClearSampleText)
            .style(ghost_btn_style(false)),
        );
    }

    let preset_btn = |label: &'static str, target: SamplePreset, hint: &'static str| {
        let active = state.sample_preset == target;
        let color = choice_ink(active);
        let button = label_btn(label, 11.0, color, 28.0)
            .padding([0, 10])
            .on_press(Message::SelectSamplePreset(target))
            .style(choice_btn_style(active));
        tip(button, hint)
    };

    let layouts = GridLayout::ALL.map(|layout| {
        let active = state.layout() == layout;
        let color = choice_ink(active);
        let label = text(layout.label())
            .font(label_font(false))
            .size(11)
            .color(color)
            .wrapping(Wrapping::None);
        let button = button(container(label).center(Length::Fill))
            .width(Length::Fixed(46.0))
            .height(Length::Fixed(28.0))
            .padding(0)
            .on_press(Message::SetLayout(layout))
            .style(choice_btn_style(active));
        // The keys switch between the list and columns.
        let shortcut = layout
            .is_list()
            .then(|| state.shortcut(ShortcutAction::ToggleList));
        with_tooltip(button, layout_hint(layout), shortcut.flatten(), Side::Below)
    });

    let (canvas_icon, canvas_name) = match state.canvas_theme {
        _ if state.has_preview_colors() => ("⇄", "Swap"),
        CanvasTheme::Dark => ("◐", "Dark"),
        CanvasTheme::Light => ("◑", "Light"),
    };
    // Small windows need the space for the sample text.
    let is_narrow = state.window_geometry.is_some_and(|w| w.width < 1040);
    let (canvas_label, canvas_width) = if is_narrow {
        (canvas_icon.to_string(), 30.0)
    } else {
        (format!("{canvas_icon} {canvas_name}"), 72.0)
    };
    let canvas_btn = button(
        container(
            text(canvas_label)
                .font(label_font(false))
                .size(12)
                .color(accent())
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(canvas_width))
    .height(Length::Fixed(28.0))
    .padding(0)
    .on_press(Message::ToggleCanvasTheme)
    .style(ghost_btn_style(false));
    let canvas_btn = with_tooltip(
        canvas_btn,
        if state.has_preview_colors() {
            "Swap the colors of text and background in previews"
        } else {
            "Previews on a dark or light background"
        },
        state.shortcut(ShortcutAction::ToggleCanvasTheme),
        Side::Below,
    );

    let reset_btn = button(
        container(
            text("Reset")
                .font(label_font(false))
                .size(12)
                .color(text_muted())
                .wrapping(Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(28.0))
    .padding([0, 10])
    .on_press(Message::ResetFilters)
    .style(transparent_btn_style());
    let reset_btn = tip(
        reset_btn,
        "Clear the search, all filters, your text and the size",
    );

    let row2 = container(
        row![
            sample_row,
            row![
                preset_btn(
                    "Names",
                    SamplePreset::Names,
                    "Show every font with its own name"
                ),
                preset_btn(
                    "Headline",
                    SamplePreset::Headline,
                    "Show every font with a short headline"
                ),
                preset_btn(
                    "Pangram",
                    SamplePreset::Pangram,
                    "Show a sentence with every letter from A to Z"
                ),
            ]
            .spacing(4),
            row(layouts).spacing(4),
            row![canvas_btn, color_button(state)].spacing(4),
            reset_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([6, 16]))
    .style(|_| bar_style());

    column![row1, row2].width(Length::Fill).into()
}

/// Whether lines separate the sidebar, the controls and the fonts.
fn has_dividers() -> bool {
    !matches!(design(), Design::Editorial | Design::Fluent | Design::Soft)
}

fn sort_hint(state: &AppState, order: SortOrder, is_active: bool) -> String {
    let is_library = matches!(state.active_view, NavView::MyLibrary | NavView::Active)
        && !state.favorites_only
        && state.selected_collection.is_none();
    let hint = match order {
        SortOrder::Popular => "Most popular first",
        SortOrder::LeastPopular => "Least popular first",
        SortOrder::Recent if is_library => "Last added to your library first",
        SortOrder::Recent => "Newest first",
        SortOrder::Oldest if is_library => "First added to your library first",
        SortOrder::Oldest => "Oldest first",
        SortOrder::Alphabetical => "By name from A to Z",
        SortOrder::ReverseAlphabetical => "By name from Z to A",
        SortOrder::MostStyles => "Families with the most styles first",
        SortOrder::FewestStyles => "Families with the fewest styles first",
        SortOrder::Random => "In random order, to discover something new",
    };
    match order {
        _ if !is_active => hint.to_string(),
        SortOrder::Random => "Click to shuffle again".to_string(),
        _ => format!("{hint}. Click to reverse."),
    }
}

fn view_meta_bar(state: &AppState) -> Element<'_, Message> {
    let is_loading = state.loading_label().is_some();
    let or_dots = |count: usize| {
        if is_loading && count == 0 {
            "…".to_string()
        } else {
            count.to_string()
        }
    };
    let count = or_dots(state.filtered_cards().len());

    // Wide enough for thousands of fonts, so that nothing beside it moves with every filter.
    let count = text(count)
        .size(16)
        .width(Length::Fixed(38.0))
        .color(text_primary())
        .wrapping(Wrapping::None);
    let mut chips = row![].spacing(5).align_y(Alignment::Center);

    // In System view, surface crisp origin filter pills differentiating built-in OS fonts
    // from pre-existing user/third-party installed fonts.
    if state.active_view == NavView::System
        && !state.favorites_only
        && state.selected_collection.is_none()
    {
        let (total_sys, user_sys, os_sys) = state.system_family_counts();
        for (filter, label) in [
            (
                SystemOriginFilter::All,
                format!("All · {}", or_dots(total_sys)),
            ),
            (
                SystemOriginFilter::UserInstalled,
                format!(
                    "{} · {}",
                    SystemFontOrigin::UserInstalled.label(),
                    or_dots(user_sys)
                ),
            ),
            (
                SystemOriginFilter::OsBundled,
                format!(
                    "{} · {}",
                    SystemFontOrigin::OsBundled.label(),
                    or_dots(os_sys)
                ),
            ),
        ] {
            let active = state.system_origin_filter == filter;
            let hint = match filter {
                SystemOriginFilter::All => "All fonts on this computer",
                SystemOriginFilter::UserInstalled => "Added by you or by other programs",
                SystemOriginFilter::OsBundled => "Came with the operating system",
            };
            let chip = chip(label, active, Message::SetSystemOriginFilter(filter));
            chips = chips.push(tip(chip, hint));
        }
        chips = chips.push(space::horizontal().width(8));
    }

    chips = chips.extend(bar_chips(state));

    let mut sort_row = row![].spacing(4).align_y(Alignment::Center);
    if !state.compare_items.is_empty() {
        sort_row = sort_row
            .push(with_tooltip(
                label_btn(
                    format!("⇄ Compare ({})", state.compare_items.len()),
                    11.0,
                    on_accent(),
                    24.0,
                )
                .padding([0, 10])
                .on_press(Message::OpenCompareModal)
                .style(accent_btn_style()),
                "See the fonts you marked with ⇄ side by side",
                state.shortcut(ShortcutAction::OpenCompare),
                Side::Below,
            ))
            .push(space::horizontal().width(8));
    }
    sort_row = sort_row.push(
        text("Sort")
            .size(11)
            .color(text_muted())
            .wrapping(Wrapping::None),
    );
    for &order in SortOrder::ALL {
        let is_active = [order, order.reversed()].contains(&state.sort_order);
        let shown = if is_active { state.sort_order } else { order };
        let color = if is_active { accent() } else { text_muted() };
        // The icon is always there, so that nothing moves with a click.
        let icon_color = color.scale_alpha(if is_active { 1.0 } else { 0.55 });
        let part = |content, size: f32, color| {
            text(content)
                .size(size)
                .color(color)
                .wrapping(Wrapping::None)
        };
        // This one comes from another font, in which it is larger and higher up.
        let (icon_size, icon_top) = if order == SortOrder::Random {
            (10.0, 2.0)
        } else {
            (11.0, 0.0)
        };
        let icon = shown.icon().map(|icon| {
            container(part(icon, icon_size, icon_color)).padding(Padding::ZERO.top(icon_top))
        });
        let label = row![part(shown.label(), 11.0, color)]
            .push(icon)
            .spacing(3)
            .align_y(Alignment::Center);
        let btn = button(container(label).center_y(Length::Fill))
            .height(Length::Fixed(24.0))
            .padding([2, 6])
            .on_press(Message::SetSortOrder(shown))
            .style(transparent_btn_style());
        sort_row = sort_row.push(tip(btn, sort_hint(state, shown, is_active)));
    }

    sort_row = sort_row.push(tip(
        button(
            container(
                text("↑")
                    .font(label_font(false))
                    .size(12)
                    .color(if state.scroll_offset_y > 80.0 {
                        accent()
                    } else {
                        text_muted()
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
        "Back to the first font",
    ));

    let bar = container(
        row![
            count,
            view_filter_button(state),
            SideScroll::new(chips, content_bg()),
            sort_row
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 16])
    .style(|_| bar_style());
    // The other designs have a box or a gap there.
    let line = has_dividers().then(section_divider);
    column![bar].push(line).into()
}
