use std::collections::HashMap;

use iced::mouse::Interaction;
use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, column, container, image, mouse_area, opaque, progress_bar, row, scrollable,
    slider, space, stack, text, text_input,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding};
use yafa_core::{
    ActiveMode, ActiveSelection, FormatPreference, IssueSeverity, LibraryProblem, LicenseKind,
    NerdFontVariant,
};
use yafa_os::SystemFontOrigin;
use yafa_sources::{ALL_PROVIDERS, LocalStatus, ProviderKind, ProviderTagSupport};

use crate::dialogs::{
    view_collection_bar, view_collision_modal, view_drag_drop_overlay, view_toast_banner,
    view_toggle_switch, view_uninstall_confirm_modal,
};
use crate::installs::{InstallJob, plural};
use crate::library::describe_problem;
use crate::state::{
    AppState, CanvasTheme, CardPreviewState, DrawerState, FontCardItem, MAX_FONT_SIZE_PX,
    MIN_FONT_SIZE_PX, Message, NavView, PreviewFont, SamplePreset, Screen, SortOrder,
    SystemOriginFilter,
};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, BG_ELEVATED, BG_SURFACE, CREAM, DANGER_RED, HAIRLINE, HAIRLINE_HOVER,
    INK_DARK, PAPER_LIGHT, TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER, cream_slider_style,
    hairline_border, slim_scrollbar_style, subtle_border,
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
                .on_submit(Message::ConfirmOnboarding)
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

    let center_pane = column![controls, meta_bar]
        .push(view_collection_bar(state))
        .push(view_toast_banner(state))
        .push(
            state
                .library_problem
                .as_ref()
                .map(|p| view_library_problem(state, p)),
        )
        .push(view_library_issues(state))
        .push(view_provider_failures(state))
        .push(view_installs(state))
        .push(grid)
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

    if let Some(collision_modal) = view_collision_modal(state) {
        root_layers = root_layers.push(collision_modal);
    }

    if let Some((_, name)) = &state.confirm_uninstall {
        root_layers = root_layers.push(view_uninstall_confirm_modal(name));
    }

    if state.drag_hovered {
        root_layers = root_layers.push(view_drag_drop_overlay());
    }

    root_layers.into()
}

/// Explains why the library is on hold and offers the ways out.
fn view_library_problem<'a>(state: &'a AppState, problem: &LibraryProblem) -> Element<'a, Message> {
    let (title, detail) = describe_problem(problem);
    let mut actions = row![small_btn("Check again", Message::CheckLibraryAgain, true)].spacing(8);

    if state.confirm_start_fresh {
        actions = row![
            text("Favorites, collections and active fonts will be reset. The old file is kept.")
                .size(12)
                .color(WARN_AMBER),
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
            text(title).size(14).color(WARN_AMBER),
            text(detail).size(12).color(TEXT_PRIMARY),
            actions,
        ]
        .spacing(10),
        WARN_AMBER,
    )
}

/// One-line summary of import and activation notes, expandable to the full list.
fn view_library_issues(state: &AppState) -> Option<Element<'_, Message>> {
    let missing = state.missing_active.len();
    let total = state.library_issues.len() + usize::from(missing > 0);
    if total == 0 {
        return None;
    }
    let has_warning = missing > 0
        || state
            .library_issues
            .iter()
            .any(|i| i.severity == IssueSeverity::Warning);
    let accent = if has_warning { WARN_AMBER } else { HAIRLINE };

    let summary = row![
        text(format!(
            "{total} note{} about your library",
            if total == 1 { "" } else { "s" }
        ))
        .size(12)
        .color(if has_warning {
            WARN_AMBER
        } else {
            TEXT_PRIMARY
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
                            .color(TEXT_PRIMARY),
                        text(format!(
                            "{}. They are activated again as soon as the files are back.",
                            state.missing_active.join(", ")
                        ))
                        .size(12)
                        .color(TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    small_btn("Forget them", Message::ForgetMissingFonts, false),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        for issue in &state.library_issues {
            list = list.push(
                column![
                    text(&issue.subject).size(12).color(TEXT_PRIMARY),
                    text(&issue.detail).size(12).color(TEXT_MUTED),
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
            column![text(title).size(12).color(WARN_AMBER), list]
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
        WARN_AMBER,
    ))
}

fn failure_line<'a>(who: String, reason: &'a str) -> Element<'a, Message> {
    text(format!("{who}: {reason}."))
        .size(12)
        .color(TEXT_MUTED)
        .into()
}

fn provider_name(id: &str) -> String {
    ProviderKind::from_id(id).display_name().to_string()
}

/// Running and failed installs.
fn view_installs(state: &AppState) -> Option<Element<'_, Message>> {
    if state.installs.is_empty() {
        return None;
    }
    // Leaves room for the scrollbar once there are more jobs than fit.
    let scrollbar_room = if state.installs.len() > 3 { 14 } else { 0 };
    let mut list = column![]
        .spacing(8)
        .padding(Padding::ZERO.right(scrollbar_room));
    for job in &state.installs {
        list = list.push(view_install_job(job));
    }
    let accent = if state.installs.iter().any(|job| !job.is_running()) {
        WARN_AMBER
    } else {
        HAIRLINE
    };
    Some(notice_panel(
        container(slim_scrollable(list)).max_height(124),
        accent,
    ))
}

fn view_install_job(job: &InstallJob) -> Element<'_, Message> {
    let line = row![].spacing(12).align_y(Alignment::Center);
    if !job.is_running() {
        return line
            .push(
                column![
                    text(format!("{} was not installed", job.name))
                        .size(12)
                        .color(WARN_AMBER),
                    text(job.detail()).size(12).color(TEXT_MUTED),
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

    let line = line
        .push(
            text(truncate_label(&job.name, 34))
                .size(12)
                .color(TEXT_PRIMARY)
                .wrapping(Wrapping::None)
                .width(Length::Fixed(230.0)),
        )
        .push(
            progress_bar(0.0..=1.0, job.fraction().unwrap_or(0.0))
                .length(Length::Fill)
                .girth(Length::Fixed(4.0))
                .style(|_| progress_bar::Style {
                    background: Background::Color(HAIRLINE),
                    bar: Background::Color(CREAM),
                    border: Border::default(),
                }),
        )
        .push(
            text(job.detail())
                .size(12)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None)
                .width(Length::Fixed(130.0)),
        );
    let action: Element<'_, Message> = if job.can_cancel() {
        small_btn("Cancel", Message::CancelInstall(job.slug.clone()), false)
    } else {
        space::horizontal().into()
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
    container(content)
        .width(Length::Fill)
        .padding([10, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(BG_SURFACE)),
            border: hairline_border(accent),
            ..Default::default()
        })
        .into()
}

fn small_btn<'a>(
    label: impl text::IntoFragment<'a>,
    message: Message,
    primary: bool,
) -> Element<'a, Message> {
    let color = if primary { INK_DARK } else { TEXT_PRIMARY };
    let btn = button(text(label).size(12).color(color).wrapping(Wrapping::None))
        .padding([5, 12])
        .on_press(message);
    if primary {
        btn.style(cream_btn_style()).into()
    } else {
        btn.style(ghost_btn_style(false)).into()
    }
}

fn view_sidebar(state: &AppState) -> Element<'_, Message> {
    let active_count = state.active_local_count();
    let online_count = state.enabled_online_count();
    let library_count = state.local_families.len();
    let (system_count, _, _) = state.system_family_counts();

    let nav_item = |label: &'static str, count: usize, target: NavView| {
        let count = if state.is_view_loading(target) {
            "…".to_string()
        } else {
            count.to_string()
        };
        let active = state.active_view == target
            && !state.favorites_only
            && state.selected_collection.is_none();
        let fg = if active { INK_DARK } else { TEXT_PRIMARY };
        let muted = if active { INK_DARK } else { TEXT_MUTED };
        button(
            row![
                text(label).size(13).color(fg).wrapping(Wrapping::None),
                space::horizontal(),
                text(count).size(11).color(muted).wrapping(Wrapping::None),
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
        let is_confirming = state.confirm_delete_collection.as_deref() == Some(name.as_str());
        let mut col_row = row![
            button(
                row![
                    text(truncate_label(name, if is_confirming { 11 } else { 15 }))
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
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        if is_confirming {
            col_row = col_row
                .push(
                    button(
                        container(
                            text("✓")
                                .size(11)
                                .color(DANGER_RED)
                                .wrapping(Wrapping::None),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                    )
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(30.0))
                    .padding(0)
                    .on_press(Message::DeleteCollection(name.clone()))
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(
                            if matches!(status, button::Status::Hovered) {
                                DANGER_RED.scale_alpha(0.22)
                            } else {
                                DANGER_RED.scale_alpha(0.10)
                            },
                        )),
                        text_color: DANGER_RED,
                        border: hairline_border(DANGER_RED),
                        ..Default::default()
                    }),
                )
                .push(
                    button(
                        container(
                            text("×")
                                .size(12)
                                .color(TEXT_MUTED)
                                .wrapping(Wrapping::None),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .center_x(Length::Fill)
                        .center_y(Length::Fill),
                    )
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(30.0))
                    .padding(0)
                    .on_press(Message::AskDeleteCollection(None))
                    .style(ghost_btn_style(false)),
                );
        } else {
            col_row = col_row.push(
                button(
                    container(
                        text("×")
                            .size(12)
                            .color(TEXT_MUTED)
                            .wrapping(Wrapping::None),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
                )
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(30.0))
                .padding(0)
                .on_press(Message::AskDeleteCollection(Some(name.clone())))
                .style(ghost_btn_style(false)),
            );
        }
        collections_col = collections_col.push(col_row);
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
    let status_lower = status_text.to_ascii_lowercase();
    let status_color = if status_lower.contains("failed") || status_lower.contains("error") {
        WARN_AMBER
    } else {
        TEXT_MUTED
    };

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
        slim_scrollable(collections_col).height(Length::Fill),
        create_col,
        space::vertical().height(10),
        container(text(status_text).size(11).color(status_color)).height(Length::Fixed(34.0)),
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

    let mut search_row = row![search_input]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(4));
    if !state.search_query.is_empty() {
        search_row = search_row.push(
            button(
                container(
                    text("✕")
                        .size(11)
                        .color(TEXT_MUTED)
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
    let safe_btn: Element<'a, Message> = if !state.license_filter_applies() {
        container(
            text("All licenses")
                .size(11)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .center_x(Length::Fixed(122.0))
        .center_y(Length::Fixed(32.0))
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASE)),
            border: hairline_border(HAIRLINE),
            ..Default::default()
        })
        .into()
    } else {
        button(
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
        .style(ghost_btn_style(false))
        .into()
    };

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
        .width(150)
        .style(cream_slider_style),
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
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    });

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
                        .size(11)
                        .color(TEXT_MUTED)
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

    let preset_btn = |label: &'static str, target: SamplePreset| {
        let active = state.sample_preset == target;
        button(
            container(
                text(label)
                    .size(11)
                    .color(if active { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .center_y(Length::Fill),
        )
        .height(Length::Fixed(28.0))
        .padding([0, 10])
        .on_press(Message::SelectSamplePreset(target))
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

    let compact_active = state.compact_list;
    let compact_btn = button(
        container(
            text("List")
                .size(11)
                .color(if compact_active { INK_DARK } else { TEXT_MUTED })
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
    .on_press(Message::SetCompactList(true))
    .style(move |_, status| button::Style {
        background: Some(Background::Color(if compact_active {
            CREAM
        } else if matches!(status, button::Status::Hovered) {
            BG_ELEVATED
        } else {
            BG_BASE
        })),
        text_color: if compact_active { INK_DARK } else { TEXT_MUTED },
        border: subtle_border(if compact_active { CREAM } else { HAIRLINE }),
        ..Default::default()
    });

    let col_btn = |n: u8| {
        let active = !state.compact_list && state.grid_columns == n;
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
            sample_row,
            row![
                preset_btn("Names", SamplePreset::Names),
                preset_btn("Headline", SamplePreset::Headline),
                preset_btn("Pangram", SamplePreset::Pangram),
            ]
            .spacing(4),
            row![compact_btn, col_btn(1), col_btn(2), col_btn(3)].spacing(4),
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
    let is_loading = state.loading_label().is_some();
    let or_dots = |count: usize| {
        if is_loading && count == 0 {
            "…".to_string()
        } else {
            count.to_string()
        }
    };
    let count = or_dots(state.filtered_cards().len());

    let mut chips = row![
        text(count)
            .size(16)
            .color(TEXT_PRIMARY)
            .wrapping(Wrapping::None)
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    chips = chips.push(space::horizontal().width(8));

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
                format!("User Installed · {}", or_dots(user_sys)),
            ),
            (
                SystemOriginFilter::OsBundled,
                format!("OS System · {}", or_dots(os_sys)),
            ),
        ] {
            let active = state.system_origin_filter == filter;
            chips = chips.push(
                button(
                    text(label)
                        .size(11)
                        .color(if active { INK_DARK } else { TEXT_PRIMARY })
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(24.0))
                .padding([3, 9])
                .on_press(Message::SetSystemOriginFilter(filter))
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(if active {
                        CREAM
                    } else if matches!(status, button::Status::Hovered) {
                        BG_ELEVATED
                    } else {
                        BG_BASE
                    })),
                    text_color: if active { INK_DARK } else { TEXT_PRIMARY },
                    border: subtle_border(if active { CREAM } else { HAIRLINE }),
                    ..Default::default()
                }),
            );
        }
        chips = chips.push(space::horizontal().width(8));
    }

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
        let is_alpha_group = order == SortOrder::Alphabetical;
        let active = state.sort_order == order
            || (is_alpha_group && state.sort_order == SortOrder::ReverseAlphabetical);
        let label = if order == SortOrder::Random && active {
            "Random ↻"
        } else if is_alpha_group && state.sort_order == SortOrder::ReverseAlphabetical {
            "Z–A"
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
    if cards.is_empty()
        && let Some(label) = state.loading_label()
    {
        return container(text(label).size(18).color(TEXT_MUTED))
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
                "Open any font's overview modal to assign it to this collection.".to_string(),
                "All Fonts",
                Message::SelectCollection(None),
            )
        } else {
            match state.active_view {
                NavView::MyLibrary => (
                    "Your library is empty".to_string(),
                    "Install fonts from Browse Online or drop .ttf/.otf/.zip files into YafaFonts/inbox/.".to_string(),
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
                text(title).size(18).color(TEXT_PRIMARY),
                text(subtitle).size(12).color(TEXT_MUTED),
                button(
                    text(cta_label)
                        .size(12)
                        .color(INK_DARK)
                        .wrapping(Wrapping::None)
                )
                .padding([8, 18])
                .on_press(cta_msg)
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

    let cols = state.effective_columns();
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
        for (offset, card) in cards[start..end].iter().enumerate() {
            let card_idx = start + offset;
            let is_focused = state.focused_card_idx == Some(card_idx);
            if state.compact_list {
                if let Some(preview) = &state.active_preview
                    && preview.card_id == card.id
                {
                    grid_row = grid_row.push(view_active_compact_preview_row(
                        state,
                        card,
                        preview,
                        card_preview_input_id,
                        card_preview_handle.or_else(|| card_handles.get(&card.id)),
                    ));
                } else {
                    grid_row = grid_row.push(view_compact_row(
                        state,
                        card,
                        card_handles.get(&card.id),
                        is_focused,
                    ));
                }
            } else if let Some(preview) = &state.active_preview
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
                grid_row = grid_row.push(view_card(
                    state,
                    card,
                    card_handles.get(&card.id),
                    is_focused,
                ));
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

    slim_scrollable(list_col)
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
    is_focused: bool,
) -> Element<'a, Message> {
    let is_hovered = state.hovered_card.as_deref() == Some(card.id.as_str());
    let card_h = state.card_height();
    let preview_h = state.preview_area_height();

    let border_color = if is_focused {
        CREAM
    } else if is_hovered {
        HAIRLINE_HOVER
    } else {
        HAIRLINE
    };
    let border_width = if is_focused { 2.0 } else { 1.0 };
    let meta_color = if is_hovered || is_focused {
        TEXT_PRIMARY
    } else {
        TEXT_MUTED
    };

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

    let mut right_meta = row![].spacing(10).align_y(Alignment::Center);
    if card.style_count > 0 {
        right_meta = right_meta.push(
            text(plural(card.style_count, "style"))
                .size(11)
                .color(meta_color)
                .wrapping(Wrapping::None),
        );
    }
    if card.is_variable {
        right_meta = right_meta.push(
            text("Variable")
                .size(11)
                .color(meta_color)
                .wrapping(Wrapping::None),
        );
    }

    let max_title_chars = match state.grid_columns {
        1 => 64,
        2 => 32,
        _ => 20,
    };
    let max_foundry_chars = match state.grid_columns {
        1 => 60,
        2 => 30,
        _ => 18,
    };

    // Top headline space opens the floating Font Overview modal.
    let header_bar = mouse_area(
        container(
            row![
                text(truncate_label(&card.name, max_title_chars))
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
    .on_press(Message::OpenDrawer(card.id.clone()))
    .interaction(Interaction::Pointer);

    let preview_note = preview_note(state, card.font().as_ref());
    let preview_content: Element<'a, Message> = if let Some(note) = preview_note {
        column![
            text(state.display_text_for_card(&card.name))
                .size((state.font_size_px * 0.64).clamp(15.0, 44.0))
                .color(TEXT_MUTED),
            text(note).size(10).color(TEXT_MUTED),
        ]
        .spacing(4)
        .into()
    } else if let Some(handle) = cached_handle {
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

    let foundry_text = match card.foundry.as_deref().or(card.designer.as_deref()) {
        Some(f) if !f.trim().is_empty() => format!("By {}", truncate_label(f, max_foundry_chars)),
        _ if card.source_view == NavView::System => String::new(),
        _ => format!(
            "By {}",
            truncate_label(&card.source_name, max_foundry_chars)
        ),
    };

    let install = state.install_job(&card.slug).filter(|job| job.is_running());

    // Fixed-height, single-line action button so state changes never shift card layout.
    let action_btn = build_card_action(card, install, is_hovered, meta_color);

    let footer_row = row![
        text(foundry_text)
            .size(11)
            .color(meta_color)
            .wrapping(Wrapping::None),
        space::horizontal(),
    ]
    .push(license_warning(card))
    .push(action_btn)
    .spacing(10)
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
        border: Border {
            color: border_color,
            width: border_width,
            radius: 0.0.into(),
        },
        ..Default::default()
    });

    mouse_area(inner)
        .on_enter(Message::CardHoverEnter(card.id.clone()))
        .on_exit(Message::CardHoverExit(card.id.clone()))
        .into()
}

/// Why there is no picture of a font, if that won't change by waiting.
fn preview_note(state: &AppState, font: Option<&PreviewFont>) -> Option<&'static str> {
    if font.is_none() {
        Some(if state.active_view == NavView::BrowseOnline {
            "No preview before installing"
        } else {
            "No preview available"
        })
    } else if state.is_preview_failed(font) {
        Some("Preview unavailable")
    } else {
        None
    }
}

/// Marks fonts that may not be free for commercial work. OS fonts carry no license data.
fn license_warning<'a>(card: &FontCardItem) -> Option<Element<'a, Message>> {
    let label = match card.license {
        _ if card.source_view == NavView::System => return None,
        LicenseKind::Unknown => "License unknown",
        LicenseKind::PersonalOnly => "Personal use only",
        _ => return None,
    };
    Some(
        text(label)
            .size(11)
            .color(WARN_AMBER)
            .wrapping(Wrapping::None)
            .into(),
    )
}

fn build_card_action<'a>(
    card: &'a FontCardItem,
    install: Option<&InstallJob>,
    is_hovered: bool,
    meta_color: Color,
) -> Element<'a, Message> {
    match (card.source_view, card.local_status) {
        (NavView::System, _) => {
            let (badge_text, badge_color) = match card.system_origin {
                Some(SystemFontOrigin::UserInstalled) => ("User Installed", CREAM),
                _ => ("OS System", meta_color),
            };
            container(
                text(badge_text)
                    .size(11)
                    .color(badge_color)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(22.0))
            .align_y(Alignment::Center)
            .into()
        }
        (NavView::BrowseOnline, LocalStatus::NotInstalled) => button(
            text(match install {
                Some(job) => job.button_label(),
                None => "Install".to_string(),
            })
            .size(11)
            .color(if install.is_some() || is_hovered {
                CREAM
            } else {
                TEXT_MUTED
            })
            .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([2, 8])
        .on_press_maybe(
            install
                .is_none()
                .then(|| Message::InstallOnlineFamily(card.slug.clone())),
        )
        .style(card_action_btn_style(CREAM))
        .into(),
        (_, LocalStatus::Active) => view_toggle_switch(
            true,
            "Active",
            "Off",
            ACTIVE_GREEN,
            Message::ToggleFamilyActive(card.slug.clone()),
        ),
        _ => view_toggle_switch(
            false,
            "Active",
            "Off",
            ACTIVE_GREEN,
            Message::ToggleFamilyActive(card.slug.clone()),
        ),
    }
}

/// Dense single-column compact list row displaying many fonts simultaneously:
/// `[ ★ Font Name ]  [ Live Specimen Strip ]  [ Styles · Var ]  [ Action / Origin ]`
fn view_compact_row<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    cached_handle: Option<&'a image::Handle>,
    is_focused: bool,
) -> Element<'a, Message> {
    let is_hovered = state.hovered_card.as_deref() == Some(card.id.as_str());
    let row_h = state.card_height();
    let specimen_h = (row_h - 14.0).max(24.0);
    let border_color = if is_focused {
        CREAM
    } else if is_hovered {
        HAIRLINE_HOVER
    } else {
        HAIRLINE
    };
    let border_width = if is_focused { 2.0 } else { 1.0 };
    let meta_color = if is_hovered || is_focused {
        TEXT_PRIMARY
    } else {
        TEXT_MUTED
    };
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

    let name_cell = mouse_area(
        container(
            row![
                fav_btn,
                text(truncate_label(&card.name, 22))
                    .size(12)
                    .color(if is_hovered {
                        match state.canvas_theme {
                            CanvasTheme::Dark => CREAM,
                            CanvasTheme::Light => INK_DARK,
                        }
                    } else {
                        match state.canvas_theme {
                            CanvasTheme::Dark => TEXT_PRIMARY,
                            CanvasTheme::Light => INK_DARK,
                        }
                    })
                    .wrapping(Wrapping::None),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(210.0))
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .on_press(Message::OpenDrawer(card.id.clone()))
    .interaction(Interaction::Pointer);

    let preview_note = preview_note(state, card.font().as_ref());
    let preview_content: Element<'a, Message> = if let Some(note) = preview_note {
        row![
            text(state.display_text_for_card(&card.name))
                .size(14)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
            text(note)
                .size(10)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    } else if let Some(handle) = cached_handle {
        image(handle.clone())
            .height(Length::Fixed(specimen_h))
            .width(Length::Shrink)
            .content_fit(ContentFit::ScaleDown)
            .into()
    } else {
        text(state.display_text_for_card(&card.name))
            .size(state.effective_render_font_size().clamp(15.0, 26.0))
            .color(match state.canvas_theme {
                CanvasTheme::Dark => TEXT_PRIMARY,
                CanvasTheme::Light => INK_DARK,
            })
            .wrapping(Wrapping::None)
            .into()
    };

    let specimen_cell = mouse_area(
        container(preview_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .align_x(Alignment::Start),
    )
    .on_press(Message::ActivateCardPreview(card.id.clone()))
    .interaction(Interaction::Text);

    let style_txt = match (card.style_count, card.is_variable) {
        (0, true) => "Variable".to_string(),
        (0, false) => String::new(),
        (count, true) => format!("{count} · Var"),
        (count, false) => plural(count, "style"),
    };

    let install = state.install_job(&card.slug).filter(|job| job.is_running());
    let action_btn = build_card_action(card, install, is_hovered, meta_color);

    let right_meta = row![
        container(license_warning(card).unwrap_or_else(|| space::horizontal().width(0).into())),
        container(
            text(style_txt)
                .size(11)
                .color(meta_color)
                .wrapping(Wrapping::None)
        )
        .width(Length::Fixed(74.0))
        .align_x(Alignment::End),
        container(action_btn)
            .width(Length::Fixed(96.0))
            .align_x(Alignment::End),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let inner = container(
        row![name_cell, specimen_cell, right_meta]
            .spacing(14)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(row_h))
    .padding(Padding::from([0, 18]))
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas_bg)),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 0.0.into(),
        },
        ..Default::default()
    });

    mouse_area(inner)
        .on_enter(Message::CardHoverEnter(card.id.clone()))
        .on_exit(Message::CardHoverExit(card.id.clone()))
        .into()
}

/// Inline live preview active inside a single compact list row (keeps exact `card_height()`).
fn view_active_compact_preview_row<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    preview: &'a CardPreviewState,
    input_id: &Id,
    handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let row_h = state.card_height();
    let specimen_h = (row_h - 14.0).max(24.0);
    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };
    let fg = match state.canvas_theme {
        CanvasTheme::Dark => CREAM,
        CanvasTheme::Light => INK_DARK,
    };

    let live_input = text_input("Type text…", &preview.text)
        .id(input_id.clone())
        .on_input(Message::CardPreviewTextChanged)
        .size(12)
        .padding([4, 8])
        .width(Length::Fixed(185.0))
        .style(inline_preview_input_style(state.canvas_theme));

    let rendered_specimen: Element<'a, Message> =
        if let Some(note) = preview_note(state, preview.font().as_ref()) {
            text(note).size(12).color(TEXT_MUTED).into()
        } else if let Some(h) = handle {
            image(h.clone())
                .height(Length::Fixed(specimen_h))
                .width(Length::Shrink)
                .content_fit(ContentFit::ScaleDown)
                .into()
        } else {
            text(if preview.text.trim().is_empty() {
                &preview.font_name
            } else {
                &preview.text
            })
            .size(state.effective_render_font_size().clamp(15.0, 26.0))
            .color(fg)
            .wrapping(Wrapping::None)
            .into()
        };

    let mut controls = row![].spacing(8).align_y(Alignment::Center);
    if preview.styles.len() > 1 {
        controls = controls.push(
            button(
                text(format!(
                    "{} ◄",
                    truncate_label(preview.active_style_label(), 12)
                ))
                .size(11)
                .color(fg)
                .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(24.0))
            .padding([2, 6])
            .on_press(Message::CardPreviewCycleStyle)
            .style(transparent_btn_style()),
        );
    }
    if let Some((min_w, cur_w, max_w)) = preview.weight_slider() {
        controls = controls.push(
            slider(min_w..=max_w, cur_w, Message::CardPreviewWeightChanged)
                .step(1.0_f32)
                .width(84)
                .style(cream_slider_style),
        );
    }
    controls = controls
        .push(
            button(text("All").size(11).color(fg).wrapping(Wrapping::None))
                .height(Length::Fixed(24.0))
                .padding([2, 6])
                .on_press(Message::CardPreviewApplyToAll)
                .style(transparent_btn_style()),
        )
        .push(
            button(text("View").size(11).color(fg).wrapping(Wrapping::None))
                .height(Length::Fixed(24.0))
                .padding([2, 6])
                .on_press(Message::OpenDrawer(card.id.clone()))
                .style(transparent_btn_style()),
        )
        .push(
            button(
                text("✕")
                    .size(12)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(24.0))
            .padding([2, 6])
            .on_press(Message::CloseCardPreview)
            .style(transparent_btn_style()),
        );

    container(
        row![
            live_input,
            container(rendered_specimen)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .align_x(Alignment::Start),
            controls,
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(row_h))
    .padding(Padding::from([0, 18]))
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas_bg)),
        border: hairline_border(CREAM),
        ..Default::default()
    })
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

    if let Some((min_w, cur_w, max_w)) = preview.weight_slider() {
        top_bar = top_bar.push(
            row![
                text("Weight").size(11).color(fg).wrapping(Wrapping::None),
                slider(min_w..=max_w, cur_w, Message::CardPreviewWeightChanged)
                    .step(1.0_f32)
                    .width(120)
                    .style(cream_slider_style),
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
    let rendered_specimen: Element<'a, Message> =
        if let Some(note) = preview_note(state, preview.font().as_ref()) {
            text(note).size(12).color(TEXT_MUTED).into()
        } else if let Some(h) = handle {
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
        .on_press(Message::OpenDrawer(card.id.clone()))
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

/// Scrolls vertically with a thin bar that only stands out while it is used.
fn slim_scrollable<'a>(
    content: impl Into<Element<'a, Message>>,
) -> scrollable::Scrollable<'a, Message> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(5)
                .scroller_width(5)
                .margin(3),
        ))
        .style(slim_scrollbar_style)
}

/// Outlined box for modals. Its content scrolls inside the outline and never covers it.
fn modal_panel<'a>(content: impl Into<Element<'a, Message>>) -> container::Container<'a, Message> {
    container(slim_scrollable(content))
        .padding(2)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SURFACE)),
            border: hairline_border(HAIRLINE_HOVER),
            ..Default::default()
        })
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
    let install = state
        .install_job(&drawer.slug)
        .filter(|job| job.is_running());
    let foundry_label = drawer
        .foundry
        .as_deref()
        .or(drawer.designer.as_deref())
        .unwrap_or("Unknown Foundry");

    // --- Top Header ---
    let origin_desc = match drawer.system_origin {
        Some(SystemFontOrigin::UserInstalled) => Some("User Installed (Pre-yafa)"),
        Some(SystemFontOrigin::OsBundled) => Some("OS System (Built-in)"),
        None => None,
    };
    let mut subtitle_bits = vec![
        format!("By {foundry_label}"),
        origin_desc
            .map(str::to_string)
            .unwrap_or_else(|| drawer.source_name.clone()),
    ];
    if drawer.source_view != NavView::System {
        subtitle_bits.push(license_label(drawer.license).to_string());
    }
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
        header_actions = header_actions.push(view_toggle_switch(
            is_active,
            "Active",
            "Off",
            ACTIVE_GREEN,
            Message::ToggleFamilyActive(drawer.slug.clone()),
        ));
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
            .width(Length::Fixed(120.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::RevealInFolder(drawer.slug.clone()))
            .style(ghost_btn_style(false)),
        );
        header_actions = header_actions.push(
            button(
                container(
                    text("Uninstall")
                        .size(12)
                        .color(DANGER_RED)
                        .wrapping(Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(Length::Fixed(82.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press(Message::AskUninstallFamily {
                slug: drawer.slug.clone(),
                name: drawer.name.clone(),
            })
            .style(|_, status| button::Style {
                background: Some(Background::Color(
                    if matches!(status, button::Status::Hovered) {
                        DANGER_RED.scale_alpha(0.18)
                    } else {
                        BG_BASE
                    },
                )),
                text_color: DANGER_RED,
                border: hairline_border(if matches!(status, button::Status::Hovered) {
                    DANGER_RED
                } else {
                    HAIRLINE
                }),
                ..Default::default()
            }),
        );
    } else if drawer.source_view == NavView::System {
        if let Some(sys_path) = drawer.local_font_path() {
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
                .on_press(Message::RevealPath(sys_path))
                .style(ghost_btn_style(false)),
            );
        }
    } else if !drawer.offers.is_empty() {
        header_actions = header_actions.push(
            button(
                container(
                    text(match install {
                        Some(job) => job.button_label(),
                        None => "Install Family".to_string(),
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
            .on_press_maybe(
                install
                    .is_none()
                    .then(|| Message::InstallOnlineFamily(drawer.slug.clone())),
            )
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
    let preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, drawer.font().as_ref()) {
            text(note).size(14).color(TEXT_MUTED).into()
        } else if let Some(handle) = drawer_handle {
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
            .padding([18, 24])
            .center_x(Length::Fill)
            .center_y(Length::Fixed(168.0))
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
            .width(160)
            .style(cream_slider_style),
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
            let span = max - axis.min_value;
            let (step, formatted_val) = if span <= 2.0 {
                (0.05_f32, format!("{current:.2}"))
            } else if span <= 20.0 {
                (0.5_f32, format!("{current:.1}"))
            } else {
                (1.0_f32, format!("{current:.0}"))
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
                    .step(step)
                    .width(Length::Fill)
                    .style(cream_slider_style),
                    text(formatted_val).size(12).color(CREAM).width(48),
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
        let mut feat_chips = row![].spacing(8);
        for feat in &insp.features {
            let enabled = drawer
                .feature_overrides
                .get(&feat.tag)
                .copied()
                .unwrap_or(feat.default_enabled);
            feat_chips = feat_chips.push(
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

        let feat_rows = column![
            text("OPENTYPE FEATURES & ALTERNATE GLYPHS")
                .size(11)
                .color(TEXT_MUTED),
            text("Toggle stylistic sets, ligatures, small caps, figures, and alternates live.")
                .size(11)
                .color(TEXT_MUTED),
            feat_chips.wrap().vertical_spacing(8),
        ]
        .spacing(10);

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
                styles_section =
                    styles_section.push(
                        container(
                            row![
                                button(
                                    row![
                                        text(
                                            drawer
                                                .styles
                                                .get(idx)
                                                .map_or(&file.subfamily, |style| &style.label),
                                        )
                                        .size(13)
                                        .color(if is_selected { CREAM } else { TEXT_PRIMARY }),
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
                                view_toggle_switch(
                                    file_active,
                                    "Active",
                                    "Off",
                                    ACTIVE_GREEN,
                                    Message::ToggleFileActive {
                                        slug: drawer.slug.clone(),
                                        filename: file.filename.clone(),
                                    },
                                ),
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
            for (chunk_idx, chunk) in drawer.styles.chunks(4).enumerate() {
                let base_i = chunk_idx * 4;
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
    ]
    .spacing(8)
    .width(Length::FillPortion(1));

    if let Some(origin_label) = origin_desc {
        left_meta = left_meta.push(meta_kv("ORIGIN", origin_label));
    } else {
        left_meta = left_meta.push(meta_kv("LICENSE", license_label(drawer.license)));
    }

    if drawer.source_view == NavView::System
        && let Some(sys_path) = drawer.local_font_path()
    {
        let path_str = sys_path.to_string_lossy().into_owned();
        left_meta = left_meta.push(
            row![
                text("FILE")
                    .size(10)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None)
                    .width(78),
                text(path_str).size(11).color(TEXT_MUTED),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    if let (Some(foundry), Some(designer)) = (&drawer.foundry, &drawer.designer)
        && foundry != designer
    {
        left_meta = left_meta.push(meta_kv("DESIGNER", designer));
    }

    if !drawer.is_installed
        && let Some(offer) = drawer.selected_offer()
        && !offer.missing_charsets.is_empty()
    {
        left_meta = left_meta.push(
            text(format!(
                "{} offers this font without: {}.",
                offer.provider.display_name(),
                offer.missing_charsets.join(", ")
            ))
            .size(12)
            .color(WARN_AMBER),
        );
    }

    if drawer.offers.len() > 1 {
        let mut alt_col = column![].spacing(6);
        for chunk in drawer.offers.chunks(3).enumerate() {
            let (ci, items) = chunk;
            let mut alt_row = row![].spacing(6);
            for (offset, offer) in items.iter().enumerate() {
                let idx = ci * 3 + offset;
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
            alt_col = alt_col.push(alt_row);
        }
        left_meta = left_meta
            .push(space::vertical().height(6))
            .push(text("SWITCH SOURCE").size(10).color(TEXT_MUTED))
            .push(alt_col);
    }

    let existing_custom_list: Vec<String> = state
        .yafa_state
        .custom_tags
        .get(&drawer.slug)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();

    let mut right_meta = column![text("CUSTOM TAGS").size(11).color(TEXT_MUTED)]
        .spacing(8)
        .width(Length::FillPortion(1));

    if existing_custom_list.is_empty() {
        right_meta = right_meta.push(text("No custom tags yet").size(12).color(TEXT_MUTED));
    } else {
        let mut tag_rows = column![].spacing(6);
        for chunk in existing_custom_list.chunks(3) {
            let mut r = row![].spacing(6);
            for tag in chunk {
                r = r.push(
                    button(
                        text(format!("{tag} ×"))
                            .size(11)
                            .color(CREAM)
                            .wrapping(Wrapping::None),
                    )
                    .height(Length::Fixed(24.0))
                    .padding([3, 8])
                    .on_press(Message::RemoveCustomTag {
                        slug: drawer.slug.clone(),
                        tag: tag.clone(),
                    })
                    .style(ghost_btn_style(false)),
                );
            }
            tag_rows = tag_rows.push(r);
        }
        right_meta = right_meta.push(tag_rows);
    }

    right_meta = right_meta.push(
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
    );

    if !state.yafa_state.collections.is_empty() {
        let collections_vec: Vec<(&String, bool)> = state
            .yafa_state
            .collections
            .iter()
            .map(|(col_name, members)| (col_name, members.contains(&drawer.slug)))
            .collect();
        let mut col_rows = column![].spacing(6);
        for chunk in collections_vec.chunks(3) {
            let mut col_chips = row![].spacing(6);
            for &(col_name, in_col) in chunk {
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
            col_rows = col_rows.push(col_chips);
        }
        right_meta = right_meta
            .push(space::vertical().height(6))
            .push(text("COLLECTIONS").size(10).color(TEXT_MUTED))
            .push(col_rows);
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
            modal_panel(container(body).padding(32))
                .width(Length::Fixed(860.0))
                .max_height(740.0),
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

    let activate_on_install = state.yafa_state.preferences.activate_on_install;
    let format_pref = state.yafa_state.preferences.format_preference;

    let general_col = column![
        text("GENERAL & INSTALLATION").size(11).color(TEXT_MUTED),
        container(
            column![
                row![
                    text("Activate fonts on install")
                        .size(14)
                        .color(TEXT_PRIMARY),
                    space::horizontal(),
                    view_toggle_switch(
                        activate_on_install,
                        "On",
                        "Off",
                        CREAM,
                        Message::ToggleActivateOnInstall,
                    ),
                ]
                .align_y(Alignment::Center),
                text("Automatically activate newly installed fonts in the OS so they appear in design apps right away.")
                    .size(11)
                    .color(TEXT_MUTED),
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
        container(
            column![
                row![
                    text("Preferred download format")
                        .size(14)
                        .color(TEXT_PRIMARY),
                    space::horizontal(),
                    row![
                        button(
                            container(
                                text("Variable")
                                    .size(11)
                                    .color(if format_pref == FormatPreference::VariablePreferred {
                                        INK_DARK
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
                        .width(Length::Fixed(72.0))
                        .height(Length::Fixed(28.0))
                        .padding(0)
                        .on_press(Message::SetFormatPreference(
                            FormatPreference::VariablePreferred
                        ))
                        .style(move |_, _| {
                            let active = format_pref == FormatPreference::VariablePreferred;
                            button::Style {
                                background: Some(Background::Color(if active {
                                    CREAM
                                } else {
                                    BG_BASE
                                })),
                                text_color: if active { INK_DARK } else { TEXT_MUTED },
                                border: subtle_border(if active { CREAM } else { HAIRLINE }),
                                ..Default::default()
                            }
                        }),
                        button(
                            container(
                                text("Static")
                                    .size(11)
                                    .color(if format_pref == FormatPreference::StaticPreferred {
                                        INK_DARK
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
                        .height(Length::Fixed(28.0))
                        .padding(0)
                        .on_press(Message::SetFormatPreference(
                            FormatPreference::StaticPreferred
                        ))
                        .style(move |_, _| {
                            let active = format_pref == FormatPreference::StaticPreferred;
                            button::Style {
                                background: Some(Background::Color(if active {
                                    CREAM
                                } else {
                                    BG_BASE
                                })),
                                text_color: if active { INK_DARK } else { TEXT_MUTED },
                                border: subtle_border(if active { CREAM } else { HAIRLINE }),
                                ..Default::default()
                            }
                        }),
                    ]
                    .spacing(6),
                ]
                .align_y(Alignment::Center),
                text("Prefer variable or static font files when online providers offer both.")
                    .size(11)
                    .color(TEXT_MUTED),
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
        view_nerd_font_setting(state),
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

        providers_col = providers_col.push(
            container(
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
                    ],
                    text(info.tag_support_note).size(11).color(TEXT_MUTED),
                ]
                .push(failure.map(|failure| {
                    text(format!("Last refresh failed: {}.", failure.reason))
                        .size(11)
                        .color(WARN_AMBER)
                }))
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
        library_row = library_row.push(
            button(
                text("Reveal Folder")
                    .size(11)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 12])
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
            )
            .width(Length::Fixed(620.0))
            .max_height(680.0),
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

/// Chooses which Nerd Fonts builds are installed besides the standard one.
fn view_nerd_font_setting(state: &AppState) -> Element<'_, Message> {
    let extras = &state.yafa_state.preferences.nerd_font_extras;
    let toggle = |label: &'static str, variant: NerdFontVariant| {
        let on = extras.contains(&variant);
        button(
            container(
                text(label)
                    .size(11)
                    .color(if on { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .center(Length::Fill),
        )
        .width(Length::Fixed(68.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .on_press(Message::ToggleNerdFontExtra(variant))
        .style(move |_, _| button::Style {
            background: Some(Background::Color(if on { CREAM } else { BG_BASE })),
            text_color: if on { INK_DARK } else { TEXT_MUTED },
            border: subtle_border(if on { CREAM } else { HAIRLINE }),
            ..Default::default()
        })
    };

    container(
        column![
            row![
                text("Extra Nerd Fonts builds").size(14).color(TEXT_PRIMARY),
                space::horizontal(),
                row![
                    toggle("Mono", NerdFontVariant::Mono),
                    toggle("Propo", NerdFontVariant::Propo),
                ]
                .spacing(6),
            ]
            .align_y(Alignment::Center),
            text("The standard build is always installed. Mono squeezes icons into one character cell, Propo gives them their natural width.")
                .size(11)
                .color(TEXT_MUTED),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .padding(14)
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    })
    .into()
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
        LicenseKind::OpenSource => "Open source (see license)",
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

fn card_action_btn_style(
    hover_border: Color,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            button::Style {
                background: Some(Background::Color(BG_ELEVATED)),
                text_color: hover_border,
                border: subtle_border(hover_border),
                ..Default::default()
            }
        } else {
            button::Style {
                background: None,
                text_color: TEXT_PRIMARY,
                ..Default::default()
            }
        }
    }
}

fn truncate_label(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", prefix.trim_end())
    } else {
        prefix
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
