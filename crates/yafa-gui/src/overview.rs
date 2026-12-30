//! The font overview with its specimen, styles, glyphs and metadata.

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, slider, space, text_editor,
};
use iced::{Alignment, Background, Element, Length, Size};
use yafa_core::{
    ActiveMode, ActiveSelection, AxisInfo, FormatPreference, LicenseKind, PreviewAlignment,
};
use yafa_os::SystemFontOrigin;
use yafa_render::FontInspection;

use crate::colors::wide_color_button;
use crate::copy::{CopyKind, attribution};
use crate::doubles::view_double_note;
use crate::installs::{InstallJob, listed};
use crate::lettering::{label_font, text, text_input};
use crate::library::Rebuild;
use crate::state::{
    AppState, DetailsEditor, DetailsField, DrawerState, GLYPHS_PER_PAGE, Message, NavView,
    OverviewMode, WATERFALL_SIZES_PX, code_point,
};
use crate::theme::{
    Palette, accent, accent_btn_style, accent_slider_style, active_green, bg_base, bg_elevated,
    choice_btn_style, choice_ink, control_border, danger_red, ghost_btn_style, hairline,
    minimal_editor_style, minimal_input_style, on_accent, text_muted, text_primary, tile_style,
    transparent_btn_style, warn_amber,
};
use crate::tooltip::tip;
use crate::widgets::{
    OverviewPictures, Picture, active_hint, caption, dropdown, horizontal, label_btn, modal,
    modal_panel, preview_note, section_divider, slider_reset, small_btn, specimen_image,
    style_dropdown, view_toggle_switch,
};

/// Centered floating Font Overview modal (breathable, scrollable, generous whitespace)
/// rendered over an `opaque` dimmed backdrop that disables all background input.
pub(crate) fn view_overview_modal<'a>(
    state: &'a AppState,
    drawer: &'a DrawerState,
    pictures: OverviewPictures<'a>,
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
        Some(SystemFontOrigin::UserInstalled) => Some("User Installed (Pre-Yafa)"),
        Some(SystemFontOrigin::OsBundled) => Some("System (Built-in)"),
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

    let in_compare = state.is_in_compare(&drawer.slug);
    let mut primary_actions = row![tip(
        button(
            container(
                text(if is_fav { "★ Saved" } else { "☆ Save" })
                    .font(label_font(false))
                    .size(12)
                    .color(if is_fav {
                        choice_ink(true)
                    } else {
                        text_primary()
                    })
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
        .on_press(Message::ToggleFavorite(drawer.slug.clone()))
        .style(choice_btn_style(is_fav)),
        if is_fav {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        }
    ),]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut secondary_actions = row![tip(
        button(
            container(
                text(if in_compare {
                    "⇄ In Compare"
                } else {
                    "⇄ Add to Compare"
                })
                .font(label_font(false))
                .size(11)
                .color(if in_compare {
                    choice_ink(true)
                } else {
                    text_primary()
                })
                .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(28.0))
        .padding([0, 12])
        .on_press(Message::ToggleCompareFont(drawer.slug.clone()))
        .style(choice_btn_style(in_compare)),
        "See up to 3 fonts side by side"
    ),]
    .spacing(8)
    .align_y(Alignment::Center);

    if drawer.is_installed {
        primary_actions = primary_actions.push(tip(
            view_toggle_switch(
                is_active,
                "Active",
                "Off",
                active_green(),
                text_muted(),
                Message::ToggleFamilyActive(drawer.slug.clone()),
            ),
            active_hint(is_active),
        ));
        // Reveal in Folder ONLY appears when the font is locally installed.
        secondary_actions = secondary_actions.push(tip(
            label_btn("Reveal in Folder", 11.0, text_primary(), 28.0)
                .on_press(Message::RevealInFolder(drawer.slug.clone()))
                .style(ghost_btn_style(false)),
            "Show the font files in your library",
        ));
    } else if drawer.source_view == NavView::System {
        let in_library = state.is_in_library(&drawer.slug);
        let label = if in_library {
            "✓ In My Library"
        } else if state.copying_system_fonts.contains(&drawer.slug) {
            "Copying…"
        } else {
            "Copy to My Library"
        };
        let can_copy = label == "Copy to My Library";
        primary_actions = primary_actions.push(tip(
            button(
                container(
                    text(label)
                        .font(label_font(false))
                        .size(12)
                        .color(if can_copy { on_accent() } else { text_muted() })
                        .wrapping(Wrapping::None),
                )
                .center(Length::Fill),
            )
            .width(Length::Fixed(144.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press_maybe(can_copy.then(|| Message::CopySystemFontToLibrary(drawer.slug.clone())))
            .style(move |theme, status| {
                if can_copy {
                    accent_btn_style()(theme, status)
                } else {
                    ghost_btn_style(false)(theme, status)
                }
            }),
            "Then it can be tagged, collected and synced like your other fonts",
        ));
        if let Some(sys_path) = drawer.local_font_path() {
            secondary_actions = secondary_actions.push(tip(
                label_btn("Reveal in Folder", 11.0, text_primary(), 28.0)
                    .on_press(Message::RevealPath(sys_path))
                    .style(ghost_btn_style(false)),
                "Show the font file",
            ));
        }
    } else if !drawer.offers.is_empty() {
        primary_actions = primary_actions.push(tip(
            button(
                container(
                    text(match install {
                        Some(job) => job.button_label(),
                        None => "Install Family".to_string(),
                    })
                    .font(label_font(false))
                    .size(12)
                    .color(on_accent())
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
            .style(accent_btn_style()),
            "Download all styles into your library",
        ));
    }

    let mut search = state.provider_search().map(|(source, url)| {
        let hint = format!("Look for this font on the website of {source}");
        tip(
            label_btn(format!("Search on {source} ↗"), 11.0, accent(), 28.0)
                .on_press(Message::OpenExternalUrl(url))
                .style(ghost_btn_style(false)),
            hint,
        )
    });
    if search.is_some() {
        // Installed fonts have so many buttons that it gets a place below them.
        if !drawer.is_installed {
            secondary_actions = secondary_actions.push(search.take());
        }
    } else if let Some(url) = &drawer.source_url {
        secondary_actions = secondary_actions.push(tip(
            label_btn("Source ↗", 11.0, accent(), 28.0)
                .on_press(Message::OpenExternalUrl(url.clone()))
                .style(ghost_btn_style(false)),
            "Open the website of this font",
        ));
    }

    let copy_btn = |label: &'static str, kind, hint: &'static str| {
        let button = label_btn(label, 11.0, text_primary(), 28.0)
            .on_press(Message::CopyFontInfo(kind))
            .style(ghost_btn_style(false));
        tip(button, hint)
    };
    let mut copy_actions = row![
        text("Copy").size(11).color(text_muted()),
        copy_btn("Name", CopyKind::Name, "Copy the name of the font"),
        copy_btn(
            "CSS",
            CopyKind::Css,
            "Copy a font-family rule for a website"
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if drawer.license_text.is_some() {
        copy_actions = copy_actions.push(copy_btn(
            if drawer.is_license_readme {
                "Readme"
            } else {
                "License"
            },
            CopyKind::License,
            if drawer.is_license_readme {
                "Copy the whole readme"
            } else {
                "Copy the whole license text"
            },
        ));
    } else if attribution(drawer, known_license(drawer.license)).is_some() {
        copy_actions = copy_actions.push(copy_btn(
            "Credits",
            CopyKind::License,
            "Copy a line with name, maker and license",
        ));
    }
    secondary_actions = secondary_actions
        .push(space::horizontal().width(4))
        .push(copy_actions);

    if drawer.is_installed {
        let edit = label_btn("Edit Details", 11.0, text_primary(), 28.0)
            .on_press_maybe(drawer.editor.is_none().then_some(Message::EditDetails))
            .style(ghost_btn_style(drawer.editor.is_some()));
        let edit = tip(edit, "Change designer, foundry, license and your notes");
        secondary_actions = secondary_actions
            .push(space::horizontal())
            .push(edit)
            .push(tip(
                button(
                    container(
                        text("Uninstall")
                            .font(label_font(false))
                            .size(11)
                            .color(danger_red())
                            .wrapping(Wrapping::None),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(28.0))
                .padding([0, 12])
                .on_press(Message::AskUninstallFamily {
                    slug: drawer.slug.clone(),
                    name: drawer.name.clone(),
                })
                .style(|_, status| button::Style {
                    background: Some(Background::Color(
                        if matches!(status, button::Status::Hovered) {
                            danger_red().scale_alpha(0.18)
                        } else {
                            bg_base()
                        },
                    )),
                    text_color: danger_red(),
                    border: control_border(if matches!(status, button::Status::Hovered) {
                        danger_red()
                    } else {
                        hairline()
                    }),
                    ..Default::default()
                }),
                "Deactivate the font and move its files to the Recycle Bin",
            ));
    }

    primary_actions = primary_actions.push(
        button(
            container(
                text("✕")
                    .font(label_font(false))
                    .size(14)
                    .color(text_muted())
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

    let update = state.font_updates.get(&drawer.slug);
    let update = update.filter(|_| state.has_update(&drawer.slug) && drawer.is_installed);
    let new_version = update.map(|version| {
        row![
            text(format!("A new version is available{}", in_words(version)))
                .size(12)
                .color(active_green()),
            space::horizontal(),
            tip(
                small_btn("Update", Message::UpdateFont(drawer.slug.clone()), true),
                "Download it and put it in the place of the current files",
            ),
        ]
        .align_y(Alignment::Center)
    });
    let missing = state.missing_details();
    let missing_details = (!missing.is_empty() && drawer.editor.is_none()).then(|| {
        let is_looking = state.rediscovering.as_deref() == Some(&drawer.slug);
        let rediscover = label_btn(
            if is_looking {
                "Looking…"
            } else {
                "Rediscover"
            },
            11.0,
            text_primary(),
            28.0,
        )
        .on_press_maybe(
            state
                .rediscovering
                .is_none()
                .then_some(Message::RediscoverDetails),
        )
        .style(ghost_btn_style(false));
        row![
            text(format!("Still unknown: {}", listed(&missing)))
                .size(11)
                .color(text_muted()),
            space::horizontal(),
        ]
        .push(search)
        .push(tip(
            rediscover,
            "Look for this in the font files and the online sources",
        ))
        .spacing(8)
        .align_y(Alignment::Center)
    });

    let header = column![
        row![
            column![
                text(&drawer.name).size(30).color(text_primary()),
                text(subtitle_bits.join("  ·  "))
                    .size(12)
                    .color(text_muted()),
            ]
            .spacing(6)
            .width(Length::Fill),
            primary_actions,
        ]
        .spacing(16)
        .align_y(Alignment::Center),
        secondary_actions,
    ]
    .push(view_double_note(state))
    .push(new_version)
    .push(missing_details)
    .push(drawer.editor.as_ref().map(view_details_editor))
    .spacing(12);

    // --- Live Specimen Playground ---
    let canvas = state.canvas_palette();
    let alignment = state.yafa_state.preferences.preview_alignment;
    let is_paragraph = drawer.mode == OverviewMode::Paragraph;
    let is_waterfall = drawer.mode == OverviewMode::Waterfall;
    let box_height = match drawer.mode {
        OverviewMode::Headline => Length::Fixed(168.0),
        OverviewMode::Paragraph => Length::Fixed(220.0),
        OverviewMode::Waterfall => Length::Shrink,
    };
    let img_height = if is_paragraph { 188.0 } else { 140.0 };
    let preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, drawer.font().as_ref()) {
            text(note).size(14).color(canvas.text_muted).into()
        } else if is_waterfall {
            view_waterfall(&pictures.waterfall, alignment, canvas)
        } else if let Some(handle) = pictures.specimen {
            specimen_image(handle, alignment)
                .height(Length::Fixed(img_height))
                .into()
        } else {
            text(&drawer.modal_text)
                .size(drawer.modal_size_px.clamp(14.0, 64.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(canvas.text_primary)
                .into()
        };

    let modes = OverviewMode::ALL.map(|mode| {
        let is_active = drawer.mode == mode;
        let color = choice_ink(is_active);
        let button = label_btn(mode.label(), 11.0, color, 26.0)
            .padding([0, 10])
            .on_press(Message::SetModalMode(mode))
            .style(choice_btn_style(is_active));
        let hint = match mode {
            OverviewMode::Headline => "One large line",
            OverviewMode::Paragraph => "Running text over several lines",
            OverviewMode::Waterfall => "The same line in many sizes",
        };
        tip(button, hint)
    });

    // Beside the preview, so that both can be seen while switching between styles.
    let style_width = if is_paragraph { 130.0 } else { 196.0 };
    let style_choice = (drawer.styles.len() > 1).then(|| {
        style_dropdown(
            &drawer.styles,
            drawer.selected_style_idx,
            Size::new(style_width, 26.0),
            text_primary(),
            Message::SelectModalStyle,
        )
    });
    // A fixed width keeps the reset button in place while the value changes.
    let slider_label = |label: String, width: f32| {
        text(label)
            .size(11)
            .color(text_muted())
            .wrapping(Wrapping::None)
            .width(width)
            .align_x(Alignment::End)
    };
    let track_slider_w = if is_paragraph { 76 } else { 108 };
    let mut typography_bar = row(modes)
        .push(style_choice)
        .push(space::horizontal())
        .push(slider_reset(
            drawer.letter_spacing_em,
            DrawerState::DEFAULT_LETTER_SPACING_EM,
            Message::ModalLetterSpacingChanged,
        ))
        .push(slider_label(
            format!("Track {:+.2}em", drawer.letter_spacing_em),
            76.0,
        ))
        .push(tip(
            slider(
                -0.08_f32..=0.25_f32,
                drawer.letter_spacing_em,
                Message::ModalLetterSpacingChanged,
            )
            .step(0.01_f32)
            .width(track_slider_w)
            .style(accent_slider_style),
            "Tracking: the space between all letters",
        ))
        .spacing(6)
        .align_y(Alignment::Center);

    if is_paragraph {
        typography_bar = typography_bar
            .push(space::horizontal().width(6))
            .push(slider_reset(
                drawer.line_height,
                DrawerState::DEFAULT_LINE_HEIGHT,
                Message::ModalLineHeightChanged,
            ))
            .push(slider_label(
                format!("Line {:.2}×", drawer.line_height),
                56.0,
            ))
            .push(tip(
                slider(
                    1.0_f32..=2.2_f32,
                    drawer.line_height,
                    Message::ModalLineHeightChanged,
                )
                .step(0.05_f32)
                .width(70)
                .style(accent_slider_style),
                "Line height, compared to the size of the text",
            ));
    }

    let coverage_badge: Element<'a, Message> = match &drawer.coverage_result {
        Some(cov) if cov.is_complete() => text(format!("✓ All {} supported", cov.supported.len()))
            .size(11)
            .color(active_green())
            .wrapping(Wrapping::None)
            .into(),
        Some(cov) => {
            let missing_preview: String = cov
                .missing
                .iter()
                .take(12)
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            text(format!(
                "Missing ({}): {missing_preview}",
                cov.missing.len()
            ))
            .size(11)
            .color(warn_amber())
            .wrapping(Wrapping::None)
            .into()
        }
        None => text("Check glyph coverage for any language or symbol")
            .size(11)
            .color(text_muted())
            .wrapping(Wrapping::None)
            .into(),
    };

    let specimen_section = column![
        typography_bar,
        container(preview)
            .padding([18, 24])
            .width(Length::Fill)
            .align_x(horizontal(alignment))
            .center_y(box_height)
            .style(move |_| tile_style(canvas.bg_base, hairline())),
        row![
            text_input("Type specimen text…", &drawer.modal_text)
                .on_input(Message::ModalTextChanged)
                .size(13)
                .padding([10, 14])
                .width(Length::Fill)
                .style(minimal_input_style),
        ]
        // A waterfall has sizes of its own.
        .push((!is_waterfall).then(|| {
            row![
                row![
                    slider_reset(
                        drawer.modal_size_px,
                        drawer.default_size_px(),
                        Message::ModalFontSizeChanged,
                    ),
                    slider_label(format!("{:.0}px", drawer.modal_size_px), 34.0),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                tip(
                    slider(
                        12.0_f32..=120.0_f32,
                        drawer.modal_size_px,
                        Message::ModalFontSizeChanged
                    )
                    .step(1.0_f32)
                    .width(150)
                    .style(accent_slider_style),
                    "Size of the text"
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        }))
        .spacing(12)
        .align_y(Alignment::Center),
        row![
            text_input(
                "Check characters (e.g. äöüß€ or Привет)…",
                &drawer.coverage_input,
            )
            .on_input(Message::ModalCoverageInputChanged)
            .size(12)
            .padding([7, 12])
            .width(Length::Fixed(310.0))
            .style(minimal_input_style),
            container(coverage_badge).width(Length::Fill).clip(true),
            wide_color_button(state),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    let mut body = column![header, section_divider(), specimen_section].spacing(22);

    // --- Variable Axes Sliders ---
    if !drawer.axes.is_empty() {
        let mut axes_grid = column![
            row![
                caption("Variable axes", 11.0),
                space::horizontal(),
                tip(
                    label_btn("Reset Axes", 11.0, text_muted(), 24.0)
                        .padding([0, 10])
                        .on_press(Message::ResetAxes)
                        .style(ghost_btn_style(false)),
                    "Back to the default of every axis"
                ),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .push(view_named_instances(drawer));

        for axis in &drawer.axes {
            let current = drawer
                .axis_values
                .get(&axis.tag)
                .copied()
                .unwrap_or(axis.default_value);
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
                    text(axis_label(axis))
                        .size(12)
                        .color(text_primary())
                        .width(170),
                    slider(axis.min_value..=max, current, move |v| {
                        Message::AxisChanged {
                            tag: tag.clone(),
                            value: v,
                        }
                    })
                    .step(step)
                    .width(Length::Fill)
                    .style(accent_slider_style),
                    text(formatted_val).size(12).color(accent()).width(48),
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
            feat_chips = feat_chips.push(tip(
                button(
                    container(
                        row![
                            text(&feat.tag)
                                .size(11)
                                .color(if enabled { choice_ink(true) } else { accent() })
                                .wrapping(Wrapping::None),
                            text(&feat.label)
                                .size(11)
                                .color(choice_ink(enabled))
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(30.0))
                .padding([0, 10])
                .on_press(Message::ToggleOpenTypeFeature(feat.tag.clone()))
                .style(choice_btn_style(enabled)),
                format!(
                    "{} \"{}\" in the preview above",
                    if enabled { "Turn off" } else { "Turn on" },
                    feat.label
                ),
            ));
        }

        let feat_rows = column![
            caption("OpenType features & alternate glyphs", 11.0),
            text("Toggle stylistic sets, ligatures, small caps, figures, and alternates live.")
                .size(11)
                .color(text_muted()),
            feat_chips.wrap().vertical_spacing(8),
        ]
        .spacing(10);

        body = body.push(section_divider()).push(feat_rows);
    }

    // --- Installed Files ---
    if !drawer.files.is_empty() {
        let mut styles_section = column![
            row![
                caption(&format!("Family styles ({})", drawer.files.len()), 11.0),
                space::horizontal(),
                view_rebuild_choices(state, install),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10);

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
                                text(
                                    drawer
                                        .styles
                                        .get(idx)
                                        .map_or(&file.subfamily, |style| &style.label),
                                )
                                .size(13)
                                .color(if is_selected {
                                    accent()
                                } else {
                                    text_primary()
                                }),
                                text(format!(
                                    "{} · {}",
                                    file.weight,
                                    file.format.as_str().to_uppercase()
                                ))
                                .size(11)
                                .color(text_muted()),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding([4, 6])
                        .on_press(Message::SelectModalStyle(idx))
                        .style(transparent_btn_style()),
                        tip(
                            view_toggle_switch(
                                file_active,
                                "Active",
                                "Off",
                                active_green(),
                                text_muted(),
                                Message::ToggleFileActive {
                                    slug: drawer.slug.clone(),
                                    filename: file.filename.clone(),
                                },
                            ),
                            "Switches only this file, not the whole family"
                        ),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .style(move |_| {
                    tile_style(
                        if is_selected {
                            bg_elevated()
                        } else {
                            bg_base()
                        },
                        if is_selected { accent() } else { hairline() },
                    )
                }),
            );
        }

        body = body.push(section_divider()).push(styles_section);
    }

    // --- Character Set & Glyph Map ---
    if let Some(insp) = &drawer.inspection
        && !insp.charset_groups.is_empty()
    {
        let charset_section = view_glyph_browser(drawer, insp, &pictures.glyphs, canvas);
        body = body.push(section_divider()).push(charset_section);
    }

    // --- Metadata, Alternative Sources, Collections & Custom Tags ---
    let mut left_meta = column![caption("Details & sources", 11.0)]
        .spacing(8)
        .width(Length::FillPortion(1));
    if drawer.editor.is_none() {
        // The designer alone has a line of their own below.
        if drawer.foundry.is_some() || drawer.designer.is_none() {
            left_meta = left_meta.push(meta_kv("Foundry", foundry_label));
        }
        if let Some(designer) = &drawer.designer
            && drawer.foundry.as_ref() != Some(designer)
        {
            left_meta = left_meta.push(meta_kv("Designer", designer));
        }
        left_meta = left_meta.push(meta_kv("Source", &drawer.source_name));
        left_meta = left_meta.push(match origin_desc {
            Some(origin) => meta_kv("Origin", origin),
            None => meta_kv("License", license_label(drawer.license)),
        });
        if let Some(notes) = &drawer.notes {
            left_meta = left_meta.push(meta_kv("Notes", notes));
        }
    }

    if drawer.source_view == NavView::System
        && let Some(sys_path) = drawer.local_font_path()
    {
        let path_str = sys_path.to_string_lossy().into_owned();
        left_meta = left_meta.push(
            row![
                caption("File", 10.0).width(78),
                text(path_str).size(11).color(text_muted()),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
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
            .color(warn_amber()),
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
                alt_row = alt_row.push(tip(
                    button(
                        container(
                            text(offer.provider.display_name())
                                .font(label_font(false))
                                .size(11)
                                .color(choice_ink(selected))
                                .wrapping(Wrapping::None),
                        )
                        .center_y(Length::Fill),
                    )
                    .height(Length::Fixed(26.0))
                    .padding([0, 10])
                    .on_press(Message::SelectSourceOffer(idx))
                    .style(choice_btn_style(selected)),
                    "Preview and install the files from this source",
                ));
            }
            alt_col = alt_col.push(alt_row);
        }
        left_meta = left_meta
            .push(space::vertical().height(6))
            .push(caption("Switch source", 10.0))
            .push(alt_col);
    }

    let existing_custom_list: Vec<String> = state
        .yafa_state
        .custom_tags
        .get(&drawer.slug)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default();

    let mut right_meta = column![caption("Custom tags", 11.0)]
        .spacing(8)
        .width(Length::FillPortion(1));

    if existing_custom_list.is_empty() {
        right_meta = right_meta.push(text("No custom tags yet").size(12).color(text_muted()));
    } else {
        let mut tag_rows = column![].spacing(6);
        for chunk in existing_custom_list.chunks(3) {
            let mut r = row![].spacing(6);
            for tag in chunk {
                r = r.push(
                    button(
                        container(
                            text(format!("{tag} ×"))
                                .font(label_font(false))
                                .size(11)
                                .color(accent())
                                .wrapping(Wrapping::None),
                        )
                        .center_y(Length::Fill),
                    )
                    .height(Length::Fixed(24.0))
                    .padding([0, 8])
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
                container(
                    text("Add")
                        .font(label_font(false))
                        .size(11)
                        .color(text_primary())
                        .wrapping(Wrapping::None)
                )
                .center_y(Length::Fill)
            )
            .height(Length::Fixed(32.0))
            .padding([0, 14])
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
                        container(
                            text(format!("{} {col_name}", if in_col { "✓" } else { "+" }))
                                .font(label_font(false))
                                .size(11)
                                .color(choice_ink(in_col))
                                .wrapping(Wrapping::None),
                        )
                        .center_y(Length::Fill),
                    )
                    .height(Length::Fixed(26.0))
                    .padding([0, 10])
                    .on_press(Message::ToggleCollectionMembership {
                        collection: col_name.clone(),
                        slug: drawer.slug.clone(),
                    })
                    .style(choice_btn_style(in_col)),
                );
            }
            col_rows = col_rows.push(col_chips);
        }
        right_meta = right_meta
            .push(space::vertical().height(6))
            .push(caption("Collections", 10.0))
            .push(col_rows);
    }

    body = body
        .push(section_divider())
        .push(row![left_meta, right_meta].spacing(28));

    if let Some(lic) = &drawer.license_text {
        let title = if drawer.is_license_readme {
            "Readme"
        } else {
            "License file"
        };
        body = body.push(section_divider()).push(
            column![
                caption(title, 11.0),
                container(text(lic).size(11).color(text_muted()))
                    .padding(14)
                    .width(Length::Fill)
                    .style(|_| tile_style(bg_base(), hairline())),
            ]
            .spacing(8),
        );
    }

    let modal_card = opaque(
        mouse_area(
            modal_panel(container(body).padding(32))
                .width(Length::Fill)
                .max_width(860.0)
                .max_height(740.0),
        )
        .on_press(Message::Noop),
    );

    modal(modal_card, Message::CloseDrawer)
}

/// The sample text in several sizes, one below the other.
fn view_waterfall<'a>(
    lines: &[&'a Picture],
    alignment: PreviewAlignment,
    canvas: Palette,
) -> Element<'a, Message> {
    let rows = WATERFALL_SIZES_PX.iter().enumerate().map(|(idx, size)| {
        // Room for the line before it is there, so that little moves when it arrives.
        let height = lines
            .get(idx)
            .map_or(0.0, |line| line.size.height)
            .max(size * 1.45);
        let line: Element<'a, Message> = match lines.get(idx) {
            Some(line) => specimen_image(line, alignment)
                .height(Length::Fixed(height))
                .into(),
            None => space::vertical().height(height).into(),
        };
        let size = text(format!("{size:.0}px"))
            .size(10)
            .color(canvas.text_muted)
            .wrapping(Wrapping::None)
            .width(32);
        row![size, line]
            .spacing(14)
            .align_y(Alignment::Center)
            .into()
    });
    column(rows).spacing(2).width(Length::Fill).into()
}

/// The combinations of axis values that the maker of the font gave a name.
fn view_named_instances(drawer: &DrawerState) -> Option<Element<'_, Message>> {
    const MAX_CHIPS: usize = 12;
    let instances = &drawer.inspection.as_ref()?.named_instances;
    if instances.is_empty() {
        return None;
    }
    let current = instances
        .iter()
        .position(|instance| drawer.is_at_instance(instance));
    if instances.len() > MAX_CHIPS {
        let names = instances.iter().map(|instance| instance.name.as_str());
        let size = Size::new(230.0, 26.0);
        let choice = dropdown(
            names,
            current,
            size,
            text_primary(),
            Message::SelectNamedInstance,
        );
        let label = text("Named instance").size(12).color(text_primary());
        return Some(
            row![label.width(170), choice]
                .spacing(14)
                .align_y(Alignment::Center)
                .into(),
        );
    }
    let chips = instances.iter().enumerate().map(|(idx, instance)| {
        let is_current = current == Some(idx);
        let color = choice_ink(is_current);
        label_btn(&instance.name, 11.0, color, 26.0)
            .padding([0, 10])
            .on_press(Message::SelectNamedInstance(idx))
            .style(choice_btn_style(is_current))
            .into()
    });
    Some(row(chips).spacing(6).wrap().vertical_spacing(6).into())
}

/// All characters of the font in groups and pages. A click copies one.
fn view_glyph_browser<'a>(
    drawer: &'a DrawerState,
    inspection: &'a FontInspection,
    pictures: &[&'a Picture],
    canvas: Palette,
) -> Element<'a, Message> {
    const PER_ROW: usize = 12;
    let tabs = inspection
        .charset_groups
        .iter()
        .enumerate()
        .map(|(idx, group)| {
            let is_active = idx == drawer.selected_charset_idx;
            let color = choice_ink(is_active);
            label_btn(&group.label, 11.0, color, 26.0)
                .padding([0, 10])
                .on_press(Message::SelectCharsetGroup(idx))
                .style(choice_btn_style(is_active))
                .into()
        });

    let characters = drawer.glyphs_on_page();
    let total = drawer.glyph_count();
    let pages = total.div_ceil(GLYPHS_PER_PAGE);
    let tile = |idx: usize| -> Element<'a, Message> {
        let Some(&character) = characters.get(idx) else {
            return space::horizontal().into();
        };
        let glyph = container(space::horizontal())
            .width(Length::Fill)
            .height(Length::Fixed(42.0));
        let glyph = match pictures.get(idx) {
            Some(picture) => {
                specimen_image(picture, PreviewAlignment::Center).height(Length::Fixed(42.0))
            }
            None => glyph,
        };
        let code = text(code_point(character))
            .size(9)
            .color(canvas.text_muted)
            .wrapping(Wrapping::None);
        let content = column![glyph, code]
            .spacing(2)
            .align_x(Alignment::Center)
            .width(Length::Fill);
        mouse_area(
            button(content)
                .width(Length::Fill)
                .padding([4, 2])
                .on_press(Message::CopyGlyph(character))
                .style(move |_, status| {
                    let is_used = !matches!(status, button::Status::Active);
                    let ink = canvas.accent;
                    button::Style {
                        background: is_used.then(|| Background::Color(ink.scale_alpha(0.12))),
                        border: control_border(if is_used { ink } else { canvas.hairline }),
                        ..Default::default()
                    }
                }),
        )
        .on_enter(Message::GlyphPointedAt(character))
        .into()
    };
    // The last page is as high as the others, so the buttons below stay where they are.
    let shown = if pages > 1 {
        GLYPHS_PER_PAGE
    } else {
        characters.len()
    };
    let rows = (0..shown.div_ceil(PER_ROW)).map(|n| {
        let cells = (n * PER_ROW..(n + 1) * PER_ROW).map(&tile);
        row(cells).spacing(4).height(Length::Fixed(66.0)).into()
    });

    let details = match drawer.pointed_glyph {
        Some(character) => {
            let mut tiles = drawer.glyph_tiles.iter();
            let id = tiles
                .find(|tile| tile.character == character)
                .and_then(|tile| tile.glyph_id);
            let id = id.map_or(String::new(), |id| format!(" · glyph {id}"));
            format!("{}{id} · click to copy", code_point(character))
        }
        None => "Click a character to copy it.".to_string(),
    };
    let mut footer = row![
        text(details)
            .size(11)
            .color(text_muted())
            .wrapping(Wrapping::None)
            .width(Length::Fill)
    ]
    .spacing(8)
    .height(Length::Fixed(26.0))
    .align_y(Alignment::Center);
    if pages > 1 {
        let page = drawer.glyph_page;
        let turn = |label, to: Option<usize>| {
            let color = if to.is_some() {
                text_primary()
            } else {
                text_muted()
            };
            label_btn(label, 11.0, color, 26.0)
                .on_press_maybe(to.map(Message::SetGlyphPage))
                .style(ghost_btn_style(false))
        };
        let first = page * GLYPHS_PER_PAGE + 1;
        let last = first + characters.len().saturating_sub(1);
        footer = footer
            .push(
                text(format!("{first}–{last} of {total}"))
                    .size(11)
                    .color(text_muted())
                    .wrapping(Wrapping::None),
            )
            .push(turn("Previous", page.checked_sub(1)))
            .push(turn("Next", (page + 1 < pages).then_some(page + 1)));
    }

    column![
        caption("Character set & glyphs", 11.0),
        row(tabs).spacing(6).wrap().vertical_spacing(6),
        container(column(rows).spacing(4))
            .width(Length::Fill)
            .padding(12)
            .style(move |_| tile_style(canvas.bg_base, hairline())),
        footer,
    ]
    .spacing(12)
    .into()
}

fn meta_kv<'a>(label: &'static str, value: &'a str) -> Element<'a, Message> {
    row![
        // Beside the first line if there are several.
        container(meta_label(label)).center_y(Length::Fixed(16.0)),
        text(value)
            .size(12)
            .color(text_primary())
            .wrapping(Wrapping::WordOrGlyph)
            .width(Length::Fill),
    ]
    .spacing(8)
    .into()
}

fn meta_label<'a>(label: &'static str) -> Element<'a, Message> {
    caption(label, 10.0).width(78).into()
}

const LICENSES: [LicenseKind; 9] = [
    LicenseKind::Ofl,
    LicenseKind::Apache,
    LicenseKind::Mit,
    LicenseKind::ItfFree,
    LicenseKind::PublicDomain,
    LicenseKind::OpenSource,
    LicenseKind::CommercialFree,
    LicenseKind::PersonalOnly,
    LicenseKind::Unknown,
];

/// Between the name of the font and its preview while the user edits the details.
fn view_details_editor(editor: &DetailsEditor) -> Element<'_, Message> {
    let field = |label: &'static str, hint: &'static str, value: &str, field: DetailsField| {
        let input = text_input(hint, value)
            .size(12)
            .padding([7, 10])
            .width(Length::Fill)
            .style(minimal_input_style);
        let input = if editor.is_saving {
            input
        } else {
            input
                .on_input(move |input| Message::DetailsTyped(field, input))
                .on_submit(Message::SaveDetails)
        };
        row![meta_label(label), input]
            .spacing(8)
            .align_y(Alignment::Center)
    };
    let license = dropdown(
        LICENSES.into_iter().map(license_label),
        LICENSES.iter().position(|kind| *kind == editor.license),
        Size::new(210.0, 28.0),
        text_primary(),
        |idx| Message::SetDetailsLicense(LICENSES[idx]),
    );
    let mut notes = text_editor(&editor.notes)
        .placeholder("Where it is used, what you paid for…")
        .size(12)
        .padding([7, 10])
        .height(Length::Fixed(96.0))
        .style(minimal_editor_style);
    if !editor.is_saving {
        notes = notes.on_action(Message::NotesEdited);
    }
    let can_save = editor.is_changed() && !editor.is_saving;
    let save = if editor.is_saving {
        "Saving…"
    } else {
        "Save Details"
    };
    let save_color = if can_save { on_accent() } else { text_muted() };
    let buttons = row![
        space::horizontal(),
        label_btn("Cancel", 11.0, text_primary(), 28.0)
            .on_press_maybe((!editor.is_saving).then_some(Message::CancelDetails))
            .style(ghost_btn_style(false)),
        label_btn(save, 11.0, save_color, 28.0)
            .on_press_maybe(can_save.then_some(Message::SaveDetails))
            .style(move |theme, status| {
                if can_save {
                    accent_btn_style()(theme, status)
                } else {
                    ghost_btn_style(false)(theme, status)
                }
            }),
    ]
    .spacing(6);
    let fields = column![
        field(
            "Designer",
            "Who drew it",
            &editor.designer,
            DetailsField::Designer
        ),
        field(
            "Foundry",
            "Who publishes it",
            &editor.foundry,
            DetailsField::Foundry
        ),
        row![meta_label("License"), license]
            .spacing(8)
            .align_y(Alignment::Center),
        field(
            "Source URL",
            "https://…",
            &editor.source_url,
            DetailsField::SourceUrl
        ),
    ]
    .spacing(6)
    .width(Length::Fill);
    let notes = column![caption("Notes", 10.0), notes, buttons]
        .spacing(6)
        .width(Length::Fill);
    container(row![fields, notes].spacing(20))
        .padding(14)
        .style(|_| container::Style {
            border: control_border(hairline()),
            ..Default::default()
        })
        .into()
}

/// Buttons that get an installed font in the other format, or get it again.
fn view_rebuild_choices<'a>(
    state: &'a AppState,
    install: Option<&'a InstallJob>,
) -> Element<'a, Message> {
    if let Some(job) = install {
        return label_btn(job.button_label(), 11.0, text_muted(), 24.0)
            .padding([0, 10])
            .style(ghost_btn_style(false))
            .into();
    }
    let buttons = state.rebuild_choices().into_iter().map(|(rebuild, _)| {
        let (label, hint) = match rebuild {
            Rebuild::Switch(FormatPreference::VariablePreferred) => (
                "Switch to Variable…",
                "Replace the files with one that has every weight in between",
            ),
            Rebuild::Switch(FormatPreference::StaticPreferred) => (
                "Switch to Static…",
                "Replace the file with one per style, for older apps",
            ),
            Rebuild::Again(_) | Rebuild::Update(_) => {
                ("Re-download…", "Get the current version of these files")
            }
        };
        let button = label_btn(label, 11.0, text_primary(), 24.0)
            .padding([0, 10])
            .on_press(Message::AskRebuild(rebuild))
            .style(ghost_btn_style(false));
        tip(button, hint)
    });
    let check = state.can_check_for_update().then(|| {
        let is_checking = state.checking_update.as_deref() == state.drawer_slug();
        let label = if is_checking {
            "Checking…"
        } else {
            "Check for Updates"
        };
        let is_free = state.checking_update.is_none();
        let button = label_btn(label, 11.0, text_primary(), 24.0)
            .padding([0, 10])
            .on_press_maybe(is_free.then_some(Message::CheckForUpdate))
            .style(ghost_btn_style(false));
        tip(button, "Ask the source of this font for a new version")
    });
    let link = state.can_link().then(|| {
        let label = if state.is_linked() {
            "Change Link…"
        } else {
            "Link to a Source…"
        };
        let button = label_btn(label, 11.0, text_primary(), 24.0)
            .padding([0, 10])
            .on_press(Message::OpenLinkPicker)
            .style(ghost_btn_style(false));
        tip(button, "Choose where this font can be updated from")
    });
    row(check.into_iter().chain(buttons).chain(link))
        .spacing(6)
        .into()
}

/// Adds the number of a version. Many sources only have codes for them.
fn in_words(version: &str) -> String {
    let number = version.strip_prefix('v').unwrap_or(version);
    let is_number = |c: char| c.is_ascii_digit() || c == '.';
    if number.len() <= 12 && !number.is_empty() && number.chars().all(is_number) {
        format!(": {version}")
    } else {
        String::new()
    }
}

/// The license by name, unless it isn't known.
pub(crate) fn known_license(kind: LicenseKind) -> Option<&'static str> {
    (kind != LicenseKind::Unknown).then(|| license_label(kind))
}

pub(crate) fn license_label(kind: LicenseKind) -> &'static str {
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

/// The name of a variable axis. Many sources only give its tag.
fn axis_label(axis: &AxisInfo) -> String {
    let known = match axis.tag.as_str() {
        "wght" => "Weight",
        "wdth" => "Width",
        "opsz" => "Optical Size",
        "slnt" => "Slant",
        "ital" => "Italic",
        "GRAD" => "Grade",
        tag => tag,
    };
    let name = axis.name.as_deref().map(str::trim).unwrap_or_default();
    let name = if name.is_empty() || name == axis.tag {
        known
    } else {
        name
    };
    if name == axis.tag {
        name.to_string()
    } else {
        format!("{name} ({})", axis.tag)
    }
}
