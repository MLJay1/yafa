//! The font overview with its specimen, styles, glyphs and metadata.

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, slider, space, text, text_input,
};
use iced::{Alignment, Background, Element, Length, Size};
use yafa_core::{ActiveMode, ActiveSelection, AxisInfo, LicenseKind, PreviewAlignment};
use yafa_os::SystemFontOrigin;

use crate::copy::{CopyKind, attribution};
use crate::state::{AppState, CanvasTheme, DrawerState, Message, NavView};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, BG_ELEVATED, CREAM, DANGER_RED, HAIRLINE, INK_DARK, PAPER_LIGHT,
    TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER, choice_btn_style, cream_btn_style, cream_slider_style,
    ghost_btn_style, hairline_border, minimal_input_style, transparent_btn_style,
};
use crate::widgets::{
    Picture, horizontal, label_btn, modal, modal_panel, preview_note, section_divider,
    slider_reset, specimen_image, style_dropdown, view_toggle_switch,
};

/// Centered floating Font Overview modal (breathable, scrollable, generous whitespace)
/// rendered over an `opaque` dimmed backdrop that disables all background input.
pub(crate) fn view_overview_modal<'a>(
    state: &'a AppState,
    drawer: &'a DrawerState,
    drawer_handle: Option<&'a Picture>,
    glyph_handle: Option<&'a Picture>,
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

    let in_compare = state.is_in_compare(&drawer.slug);
    let mut primary_actions = row![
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
        .width(Length::Fixed(82.0))
        .height(Length::Fixed(34.0))
        .padding(0)
        .on_press(Message::ToggleFavorite(drawer.slug.clone()))
        .style(choice_btn_style(is_fav)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut secondary_actions = row![
        button(
            container(
                text(if in_compare {
                    "⇄ In Compare"
                } else {
                    "⇄ Add to Compare"
                })
                .size(11)
                .color(if in_compare { INK_DARK } else { TEXT_PRIMARY })
                .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(28.0))
        .padding([0, 12])
        .on_press(Message::ToggleCompareFont(drawer.slug.clone()))
        .style(choice_btn_style(in_compare)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if drawer.is_installed {
        primary_actions = primary_actions.push(view_toggle_switch(
            is_active,
            "Active",
            "Off",
            ACTIVE_GREEN,
            Message::ToggleFamilyActive(drawer.slug.clone()),
        ));
        // Reveal in Folder ONLY appears when the font is locally installed.
        secondary_actions = secondary_actions.push(
            button(
                container(
                    text("Reveal in Folder")
                        .size(11)
                        .color(TEXT_PRIMARY)
                        .wrapping(Wrapping::None),
                )
                .center_y(Length::Fill),
            )
            .height(Length::Fixed(28.0))
            .padding([0, 12])
            .on_press(Message::RevealInFolder(drawer.slug.clone()))
            .style(ghost_btn_style(false)),
        );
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
        primary_actions = primary_actions.push(
            button(
                container(
                    text(label)
                        .size(12)
                        .color(if can_copy { INK_DARK } else { TEXT_MUTED })
                        .wrapping(Wrapping::None),
                )
                .center(Length::Fill),
            )
            .width(Length::Fixed(144.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .on_press_maybe(can_copy.then_some(Message::CopySystemFontToLibrary))
            .style(move |theme, status| {
                if can_copy {
                    cream_btn_style()(theme, status)
                } else {
                    ghost_btn_style(false)(theme, status)
                }
            }),
        );
        if let Some(sys_path) = drawer.local_font_path() {
            secondary_actions = secondary_actions.push(
                button(
                    container(
                        text("Reveal in Folder")
                            .size(11)
                            .color(TEXT_PRIMARY)
                            .wrapping(Wrapping::None),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(28.0))
                .padding([0, 12])
                .on_press(Message::RevealPath(sys_path))
                .style(ghost_btn_style(false)),
            );
        }
    } else if !drawer.offers.is_empty() {
        primary_actions = primary_actions.push(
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
        secondary_actions = secondary_actions.push(
            button(
                container(
                    text("Source ↗")
                        .size(11)
                        .color(CREAM)
                        .wrapping(Wrapping::None),
                )
                .center_y(Length::Fill),
            )
            .height(Length::Fixed(28.0))
            .padding([0, 12])
            .on_press(Message::OpenExternalUrl(url.clone()))
            .style(ghost_btn_style(false)),
        );
    }

    let copy_btn = |label: &'static str, kind| {
        label_btn(label, 11.0, TEXT_PRIMARY, 28.0)
            .on_press(Message::CopyFontInfo(kind))
            .style(ghost_btn_style(false))
    };
    let mut copy_actions = row![
        text("Copy").size(11).color(TEXT_MUTED),
        copy_btn("Name", CopyKind::Name),
        copy_btn("CSS", CopyKind::Css),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if drawer.license_text.is_some() {
        copy_actions = copy_actions.push(copy_btn("License", CopyKind::License));
    } else if attribution(drawer, known_license(drawer.license)).is_some() {
        copy_actions = copy_actions.push(copy_btn("Credits", CopyKind::License));
    }
    secondary_actions = secondary_actions
        .push(space::horizontal().width(4))
        .push(copy_actions);

    if drawer.is_installed {
        secondary_actions = secondary_actions.push(space::horizontal()).push(
            button(
                container(
                    text("Uninstall")
                        .size(11)
                        .color(DANGER_RED)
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
    }

    primary_actions = primary_actions.push(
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

    let header = column![
        row![
            column![
                text(&drawer.name).size(30).color(TEXT_PRIMARY),
                text(subtitle_bits.join("  ·  ")).size(12).color(TEXT_MUTED),
            ]
            .spacing(6)
            .width(Length::Fill),
            primary_actions,
        ]
        .spacing(16)
        .align_y(Alignment::Center),
        secondary_actions,
    ]
    .spacing(12);

    // --- Live Specimen Playground ---
    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };
    let alignment = state.yafa_state.preferences.preview_alignment;
    let box_height = if drawer.paragraph_mode { 220.0 } else { 168.0 };
    let img_height = if drawer.paragraph_mode { 188.0 } else { 140.0 };
    let preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, drawer.font().as_ref()) {
            text(note).size(14).color(TEXT_MUTED).into()
        } else if let Some(handle) = drawer_handle {
            specimen_image(handle, alignment)
                .height(Length::Fixed(img_height))
                .into()
        } else {
            text(&drawer.modal_text)
                .size(drawer.modal_size_px.clamp(14.0, 64.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(match state.canvas_theme {
                    CanvasTheme::Dark => TEXT_PRIMARY,
                    CanvasTheme::Light => INK_DARK,
                })
                .into()
        };

    let mode_toggle = |label: &'static str, paragraph: bool| {
        let active = drawer.paragraph_mode == paragraph;
        button(
            container(
                text(label)
                    .size(11)
                    .color(if active { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .center_y(Length::Fill),
        )
        .height(Length::Fixed(26.0))
        .padding([0, 10])
        .on_press(Message::SetModalParagraphMode(paragraph))
        .style(choice_btn_style(active))
    };

    // Beside the preview, so that both can be seen while switching between styles.
    let style_width = if drawer.paragraph_mode { 150.0 } else { 196.0 };
    let style_choice = (drawer.styles.len() > 1).then(|| {
        style_dropdown(
            &drawer.styles,
            drawer.selected_style_idx,
            Size::new(style_width, 26.0),
            TEXT_PRIMARY,
            Message::SelectModalStyle,
        )
    });
    // A fixed width keeps the reset button in place while the value changes.
    let slider_label = |label: String, width: f32| {
        text(label)
            .size(11)
            .color(TEXT_MUTED)
            .wrapping(Wrapping::None)
            .width(width)
            .align_x(Alignment::End)
    };
    let track_slider_w = if drawer.paragraph_mode { 88 } else { 108 };
    let mut typography_bar = row![
        mode_toggle("Headline", false),
        mode_toggle("Paragraph", true),
    ]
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
    .push(
        slider(
            -0.08_f32..=0.25_f32,
            drawer.letter_spacing_em,
            Message::ModalLetterSpacingChanged,
        )
        .step(0.01_f32)
        .width(track_slider_w)
        .style(cream_slider_style),
    )
    .spacing(6)
    .align_y(Alignment::Center);

    if drawer.paragraph_mode {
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
            .push(
                slider(
                    1.0_f32..=2.2_f32,
                    drawer.line_height,
                    Message::ModalLineHeightChanged,
                )
                .step(0.05_f32)
                .width(84)
                .style(cream_slider_style),
            );
    }

    let coverage_badge: Element<'a, Message> = match &drawer.coverage_result {
        Some(cov) if cov.is_complete() => text(format!("✓ All {} supported", cov.supported.len()))
            .size(11)
            .color(ACTIVE_GREEN)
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
            .color(WARN_AMBER)
            .wrapping(Wrapping::None)
            .into()
        }
        None => text("Check glyph coverage for any language or symbol")
            .size(11)
            .color(TEXT_MUTED)
            .wrapping(Wrapping::None)
            .into(),
    };

    let specimen_section = column![
        typography_bar,
        container(preview)
            .padding([18, 24])
            .width(Length::Fill)
            .align_x(horizontal(alignment))
            .center_y(Length::Fixed(box_height))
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
            slider(
                12.0_f32..=120.0_f32,
                drawer.modal_size_px,
                Message::ModalFontSizeChanged
            )
            .step(1.0_f32)
            .width(150)
            .style(cream_slider_style),
        ]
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
            coverage_badge,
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
                text("VARIABLE AXES").size(11).color(TEXT_MUTED),
                space::horizontal(),
                button(
                    container(
                        text("Reset Axes")
                            .size(11)
                            .color(TEXT_MUTED)
                            .wrapping(Wrapping::None)
                    )
                    .center_y(Length::Fill)
                )
                .height(Length::Fixed(24.0))
                .padding([0, 10])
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
                    container(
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
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(30.0))
                .padding([0, 10])
                .on_press(Message::ToggleOpenTypeFeature(feat.tag.clone()))
                .style(choice_btn_style(enabled)),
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

    // --- Installed Files ---
    if !drawer.files.is_empty() {
        let mut styles_section = column![
            text(format!("FAMILY STYLES ({})", drawer.files.len()))
                .size(11)
                .color(TEXT_MUTED),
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
                    container(
                        text(&grp.label)
                            .size(11)
                            .color(if active { INK_DARK } else { TEXT_MUTED })
                            .wrapping(Wrapping::None),
                    )
                    .center_y(Length::Fill),
                )
                .height(Length::Fixed(26.0))
                .padding([0, 10])
                .on_press(Message::SelectCharsetGroup(idx))
                .style(choice_btn_style(active)),
            );
        }

        let glyph_fallback_color = match state.canvas_theme {
            CanvasTheme::Dark => TEXT_PRIMARY,
            CanvasTheme::Light => INK_DARK,
        };
        let glyph_visual: Element<'a, Message> = if let Some(gh) = glyph_handle {
            specimen_image(gh, PreviewAlignment::Left)
                .height(Length::Fixed(56.0))
                .into()
        } else if let Some(grp) = insp.charset_groups.get(drawer.selected_charset_idx) {
            text(&grp.sample)
                .size(18)
                .color(glyph_fallback_color)
                .into()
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
                        container(
                            text(offer.provider.display_name())
                                .size(11)
                                .color(if selected { INK_DARK } else { TEXT_MUTED })
                                .wrapping(Wrapping::None),
                        )
                        .center_y(Length::Fill),
                    )
                    .height(Length::Fixed(26.0))
                    .padding([0, 10])
                    .on_press(Message::SelectSourceOffer(idx))
                    .style(choice_btn_style(selected)),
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
                        container(
                            text(format!("{tag} ×"))
                                .size(11)
                                .color(CREAM)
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
                        .size(11)
                        .color(TEXT_PRIMARY)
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
                                .size(11)
                                .color(if in_col { INK_DARK } else { TEXT_MUTED })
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
                .width(Length::Fill)
                .max_width(860.0)
                .max_height(740.0),
        )
        .on_press(Message::Noop),
    );

    modal(modal_card, Message::CloseDrawer)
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

/// The license by name, unless it isn't known.
pub(crate) fn known_license(kind: LicenseKind) -> Option<&'static str> {
    (kind != LicenseKind::Unknown).then(|| license_label(kind))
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
