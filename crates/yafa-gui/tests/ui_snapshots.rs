//! Headless `tiny-skia` UI snapshot harness for visual verification of `yafa-gui`.
//!
//! Renders real `iced` widget trees off-screen with zero OS windows, zero cursor movement,
//! and zero desktop focus interruption so visual UI regressions can be verified silently.
//!
//! Run with:
//! `cargo test -p yafa-gui --test ui_snapshots -- --ignored`

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use iced::widget::{Id, image};
use iced::{Color, Event, Font, Pixels, Point, Size};
use iced_runtime::core::renderer::{self, Headless};
use iced_runtime::core::{clipboard, mouse};
use iced_runtime::user_interface::{self, UserInterface};
use yafa_core::{
    AxisInfo, FamilyCollision, FamilySummary, FontFormat, FontStyle, IndexedFontFile, LibraryIssue,
    LibraryProblem, LicenseKind, NerdFontVariant, YafaPaths,
};
use yafa_gui::theme::{BG_BASE, app_theme};
use yafa_gui::view;
use yafa_gui::{
    AppState, InstallEnd, LoadStatus, Message, NavView, PendingCollision, PreviewFont,
    ProviderFailure, ToastNotice, UndoAction, apply_message,
};
use yafa_os::{SystemFontEntry, SystemFontOrigin};
use yafa_render::{FontRenderer, RenderRequest};
use yafa_sources::{
    CatalogStyle, DownloadProgress, FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind,
};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn render_handle(
    font_renderer: &FontRenderer,
    font_path: &Path,
    text: &str,
    size_px: f32,
    fg: [u8; 4],
    bg: [u8; 4],
) -> Option<image::Handle> {
    let req = RenderRequest::new(font_path.to_string_lossy().into_owned(), text, size_px)
        .with_max_width(Some(900))
        .with_colors(fg, bg)
        .with_padding(6);
    let spec = font_renderer.render_from_path(font_path, &req).ok()?;
    Some(image::Handle::from_rgba(
        spec.width,
        spec.height,
        spec.rgba.clone(),
    ))
}

fn render_handles_for_state(
    state: &AppState,
    font_renderer: &FontRenderer,
) -> (
    HashMap<String, image::Handle>,
    Option<image::Handle>,
    Option<image::Handle>,
) {
    let (fg, bg) = state.canvas_theme.colors();
    let size_px = state.effective_render_font_size();
    let mut card_handles = HashMap::new();
    for card in state.filtered_cards() {
        if let Some(path) = &card.local_preview_path
            && let Some(h) = render_handle(
                font_renderer,
                path,
                &state.display_text_for_card(&card.name),
                size_px,
                fg,
                bg,
            )
        {
            card_handles.insert(card.id.clone(), h);
        }
    }

    let drawer_handle = state.drawer.as_ref().and_then(|d| {
        let path = d.local_font_path()?;
        render_handle(font_renderer, &path, &d.modal_text, d.modal_size_px, fg, bg)
    });

    let glyph_handle = state.drawer.as_ref().and_then(|d| {
        let path = d.local_font_path()?;
        let grp = d
            .inspection
            .as_ref()?
            .charset_groups
            .get(d.selected_charset_idx)?;
        render_handle(font_renderer, &path, &grp.sample, 28.0, fg, bg)
    });

    (card_handles, drawer_handle, glyph_handle)
}

fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create snapshot dir");
    }
    let file = File::create(path).expect("create png");
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().expect("write png header");
    png_writer.write_image_data(rgba).expect("write png data");
}

fn capture_state_png(
    renderer: &mut iced::Renderer,
    font_renderer: &FontRenderer,
    state: &AppState,
    out_path: &Path,
    width: u32,
    height: u32,
) {
    capture_scrolled_png(
        renderer,
        font_renderer,
        state,
        out_path,
        (width, height),
        None,
    );
}

/// With `scrolled`, the mouse wheel is turned by so many pixels at the given position first.
/// The image is then rendered at 125 %, where thin lines are most likely to go wrong.
fn capture_scrolled_png(
    renderer: &mut iced::Renderer,
    font_renderer: &FontRenderer,
    state: &AppState,
    out_path: &Path,
    (width, height): (u32, u32),
    scrolled: Option<(Point, f32)>,
) {
    let (card_handles, drawer_handle, glyph_handle) =
        render_handles_for_state(state, font_renderer);
    let search_id = Id::unique();
    let preview_id = Id::unique();
    let scroll_id = Id::unique();
    let theme = app_theme();
    let bounds = Size::new(width as f32, height as f32);

    let element = view::view(
        state,
        &search_id,
        &preview_id,
        &scroll_id,
        &card_handles,
        None,
        drawer_handle.as_ref(),
        glyph_handle.as_ref(),
    );

    let mut ui = UserInterface::build(element, bounds, user_interface::Cache::new(), renderer);
    let mut cursor = mouse::Cursor::Unavailable;
    if let Some((position, pixels)) = scrolled {
        cursor = mouse::Cursor::Available(position);
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -pixels },
        });
        let moved = Event::Mouse(mouse::Event::CursorMoved { position });
        let _ = ui.update(
            &[moved, wheel],
            cursor,
            renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
    }
    ui.draw(
        renderer,
        &theme,
        &renderer::Style {
            text_color: Color::WHITE,
        },
        cursor,
    );

    let scale = if scrolled.is_some() { 1.25 } else { 1.0 };
    let (width, height) = (
        (width as f32 * scale) as u32,
        (height as f32 * scale) as u32,
    );
    let rgba = renderer.screenshot(Size::new(width, height), scale, BG_BASE);
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    save_png(out_path, width, height, &rgba);
}

fn build_demo_state() -> AppState {
    let paths = YafaPaths::from_roots(
        PathBuf::from(r"C:\Users\Demo\YafaFonts"),
        PathBuf::from(r"C:\Users\Demo\AppData\Local\yafa"),
    );
    let mut state = AppState::workspace(paths);

    let jb = fixture_path("JetBrainsMono-Regular.ttf");
    let lato = fixture_path("Lato-Regular.ttf");
    let opensans = fixture_path("OpenSans-VF.ttf");
    let sourcesans = fixture_path("SourceSans3-Regular.otf");

    state.local_families = vec![
        FamilySummary {
            slug: "open-sans".into(),
            name: "Open Sans".into(),
            designer: Some("Steve Matteson".into()),
            foundry: Some("Ascender".into()),
            source: Some("google_fonts".into()),
            source_url: Some("https://fonts.google.com/specimen/Open+Sans".into()),
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: true,
            style_count: 2,
            tags: BTreeSet::from(["sans-serif".into(), "variable".into()]),
            axes: vec![AxisInfo {
                tag: "wght".into(),
                name: Some("Weight".into()),
                min_value: 300.0,
                default_value: 400.0,
                max_value: 800.0,
            }],
            updated_at: 300,
        },
        FamilySummary {
            slug: "jetbrains-mono".into(),
            name: "JetBrains Mono".into(),
            designer: Some("Philipp Nurullin".into()),
            foundry: Some("JetBrains".into()),
            source: Some("google_fonts".into()),
            source_url: None,
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: BTreeSet::from(["monospace".into(), "coding".into()]),
            axes: Vec::new(),
            updated_at: 200,
        },
    ];
    state
        .local_preview_files
        .insert("open-sans".into(), opensans.clone());
    state
        .local_preview_files
        .insert("jetbrains-mono".into(), jb.clone());
    state.local_files_by_family.insert(
        "open-sans".into(),
        vec![IndexedFontFile {
            rel_path: "open-sans/OpenSans-VF.ttf".into(),
            family_slug: "open-sans".into(),
            filename: "OpenSans-VF.ttf".into(),
            size: 100,
            mtime_secs: 0,
            mtime_nanos: 0,
            sha256: "a".into(),
            format: FontFormat::Ttf,
            subfamily: "Regular".into(),
            full_name: Some("Open Sans Regular".into()),
            postscript_name: None,
            weight: 400,
            width: 100.0,
            style: FontStyle::Normal,
            is_variable: true,
            axes: vec![AxisInfo {
                tag: "wght".into(),
                name: Some("Weight".into()),
                min_value: 300.0,
                default_value: 400.0,
                max_value: 800.0,
            }],
        }],
    );
    state.yafa_state.set_family_active("open-sans", true);

    state.system_fonts = vec![
        SystemFontEntry {
            family_name: "Open Sans".into(),
            subfamily_name: "Variable".into(),
            designer: Some("Steve Matteson".into()),
            foundry: Some("Ascender".into()),
            path: opensans,
            format: FontFormat::Ttf,
            is_variable: true,
            axes: vec![AxisInfo {
                tag: "wght".into(),
                name: Some("Weight".into()),
                min_value: 300.0,
                default_value: 400.0,
                max_value: 800.0,
            }],
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
        },
        SystemFontEntry {
            family_name: "JetBrains Mono".into(),
            subfamily_name: "Regular".into(),
            designer: Some("Philipp Nurullin".into()),
            foundry: Some("JetBrains".into()),
            path: jb,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
        },
        SystemFontEntry {
            family_name: "Lato".into(),
            subfamily_name: "Regular".into(),
            designer: None,
            foundry: None,
            path: lato,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
        },
        SystemFontEntry {
            family_name: "Source Sans 3".into(),
            subfamily_name: "Regular".into(),
            designer: Some("Paul D. Hunt".into()),
            foundry: Some("Adobe".into()),
            path: sourcesans,
            format: FontFormat::Otf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
        },
    ];

    state.rebuild_filtered_cards();
    state
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn render_headless_ui_snapshots() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("ui-snapshots");
    let mut renderer =
        <iced::Renderer as Headless>::new(Font::DEFAULT, Pixels(16.0), Some("tiny-skia"))
            .await
            .expect("create headless tiny-skia renderer");
    let font_renderer = FontRenderer::default();
    let mut state = build_demo_state();

    // 1. My Library 2-col grid
    capture_state_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("01_library_grid.png"),
        1320,
        860,
    );

    // 2. System 2-col grid
    apply_message(&mut state, Message::SelectView(NavView::System));
    capture_state_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("02_system_grid.png"),
        1320,
        860,
    );

    // 3. System Compact List mode
    apply_message(&mut state, Message::SetCompactList(true));
    capture_state_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("03_system_compact_list.png"),
        1320,
        860,
    );

    // 4. Font Overview modal (with real inspected features + charset)
    apply_message(&mut state, Message::OpenDrawer("system:open-sans".into()));
    if let Some(path) = state.drawer.as_ref().and_then(|d| d.local_font_path())
        && let Ok(insp) = font_renderer.inspect_from_path(&path.to_string_lossy(), &path, 0)
    {
        apply_message(
            &mut state,
            Message::FontInspected {
                font: PreviewFont::Local(path),
                inspection: insp,
            },
        );
    }
    capture_state_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("04_overview_modal.png"),
        1320,
        860,
    );

    // 16. The same, scrolled down
    capture_scrolled_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("16_overview_scrolled.png"),
        (1320, 860),
        Some((Point::new(660.0, 700.0), 420.0)),
    );

    // 5. Settings modal
    apply_message(&mut state, Message::CloseDrawer);
    apply_message(&mut state, Message::ToggleSettings);
    capture_state_png(
        &mut renderer,
        &font_renderer,
        &state,
        &out_dir.join("05_settings_modal.png"),
        1320,
        860,
    );

    // 6. Library on hold: unreadable yafa.toml with a backup available
    let library_file = PathBuf::from(r"C:\Users\Demo\YafaFonts\yafa.toml");
    let mut state = build_demo_state();
    state.library_problem = Some(LibraryProblem::StateUnreadable {
        path: library_file,
        reason: "TOML parse error".into(),
    });
    state.backup_age = Some("2 hours ago".into());
    let mut capture = |state: &AppState, name: &str| {
        capture_state_png(
            &mut renderer,
            &font_renderer,
            state,
            &out_dir.join(name),
            1320,
            860,
        );
    };
    capture(&state, "06_library_problem.png");

    // 7. Same, asking before everything is reset
    apply_message(&mut state, Message::AskStartFresh(true));
    capture(&state, "07_start_fresh_confirm.png");

    // 8. Import notes (collapsed, then expanded) and license warnings on local fonts
    let mut state = build_demo_state();
    state.local_families[1].license = LicenseKind::Unknown;
    state.rebuild_filtered_cards();
    state.library_issues = vec![
        LibraryIssue::info(
            "clash-display.zip",
            "Imported 7 font file(s). Not imported: Fonts/WEB/css/clash-display.css, \
             Fonts/WEB/README.md, Fonts/WEB/fonts/ClashDisplay-Bold.eot and 21 more. \
             Moved to inbox/_skipped.",
        ),
        LibraryIssue::warning(
            "invoice.pdf",
            "No installable fonts found. Not imported: invoice.pdf. Moved to inbox/_skipped.",
        ),
    ];
    state.missing_active = vec!["merriweather".into()];
    capture(&state, "08_library_notes.png");
    apply_message(&mut state, Message::ToggleIssueDetails);
    capture(&state, "09_library_notes_expanded.png");
    apply_message(&mut state, Message::DismissIssues);
    apply_message(&mut state, Message::SetCompactList(true));
    capture(&state, "10_library_compact_license.png");

    // 11. Browse Online: failed sources, missing previews, running and failed installs
    let mut state = build_online_state();
    capture(&state, "11_online_problems.png");
    apply_message(&mut state, Message::SetCompactList(true));
    capture(&state, "12_online_compact.png");
    apply_message(&mut state, Message::DismissProviderFailures);
    apply_message(&mut state, Message::SetCompactList(false));
    apply_message(
        &mut state,
        Message::ActivateCardPreview("online:clash-display".into()),
    );
    // Opening the card tries again; this is the second failure.
    apply_message(
        &mut state,
        Message::PreviewFailed(PreviewFont::Online(
            "https://example.com/clash-display/Regular.ttf".into(),
        )),
    );
    capture(&state, "13_online_active_preview_failed.png");

    // 14. Overview of an online font while it is being installed
    apply_message(
        &mut state,
        Message::OpenDrawer("online:anomaly-mono".into()),
    );
    capture(&state, "14_online_overview.png");

    // 15. Settings: extra Nerd Fonts builds and a source that could not be refreshed
    let mut state = build_online_state();
    apply_message(
        &mut state,
        Message::ToggleNerdFontExtra(NerdFontVariant::Mono),
    );
    state.provider_failures[0].provider_id = "google_fonts".into();
    apply_message(&mut state, Message::ToggleSettings);
    capture(&state, "15_settings_sources.png");

    // 17. The library is on display while online and system fonts are being loaded
    let mut state = build_demo_state();
    state.system_fonts.clear();
    state.catalog_status = LoadStatus::Loading;
    state.system_fonts_status = LoadStatus::Loading;
    apply_message(&mut state, Message::SelectView(NavView::System));
    capture(&state, "17_loading.png");

    // 18. Collection action bar (1-click Activate All, Rename, Delete), Undo toast, and keyboard focus ring
    let mut state = build_demo_state();
    state.yafa_state.add_to_collection("Brand Kit", "open-sans");
    state
        .yafa_state
        .add_to_collection("Brand Kit", "jetbrains-mono");
    apply_message(
        &mut state,
        Message::SelectCollection(Some("Brand Kit".into())),
    );
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: 0 });
    state.toast = Some(
        ToastNotice::info("Deleted collection 'Old Pitch'.").with_undo(
            UndoAction::RestoreCollection {
                name: "Old Pitch".into(),
                members: BTreeSet::new(),
            },
        ),
    );
    capture(&state, "18_collection_bar_and_toast.png");

    // 19. Font Update / Collision dialog (Update, Keep both, Skip + Apply to all)
    let mut state = build_demo_state();
    state.pending_collisions = vec![
        PendingCollision {
            collision: FamilyCollision {
                family_slug: "open-sans".into(),
                incoming_source: PathBuf::from(r"C:\Users\Demo\YafaFonts\inbox\OpenSans-v3.zip"),
                target_path: PathBuf::from(
                    r"C:\Users\Demo\YafaFonts\library\open-sans\OpenSans-VF.ttf",
                ),
                incoming_sha256: "8f31c9a2e4017b54d2".into(),
                existing_sha256: "1a90fe44c0b81203ab".into(),
            },
            settle_in_place: true,
        },
        PendingCollision {
            collision: FamilyCollision {
                family_slug: "jetbrains-mono".into(),
                incoming_source: PathBuf::from(r"C:\Users\Demo\Downloads\JetBrainsMono.ttf"),
                target_path: PathBuf::from(
                    r"C:\Users\Demo\YafaFonts\library\jetbrains-mono\JetBrainsMono-Regular.ttf",
                ),
                incoming_sha256: "7bc104f9201a88de11".into(),
                existing_sha256: "004e5ab12c9134fd90".into(),
            },
            settle_in_place: false,
        },
    ];
    capture(&state, "19_collision_modal.png");

    // 20. Uninstall confirmation modal over local Font Overview modal
    let mut state = build_demo_state();
    apply_message(&mut state, Message::OpenDrawer("local:open-sans".into()));
    apply_message(
        &mut state,
        Message::AskUninstallFamily {
            slug: "open-sans".into(),
            name: "Open Sans".into(),
        },
    );
    capture(&state, "20_uninstall_confirm.png");

    // 21. Window drag-and-drop overlay
    let mut state = build_demo_state();
    apply_message(&mut state, Message::DragFileHovered(true));
    capture(&state, "21_drag_drop_overlay.png");
}

fn online_family(
    name: &str,
    provider: ProviderKind,
    license: LicenseKind,
    styles: &[&str],
    missing_charsets: &[&str],
) -> MergedCatalogFamily {
    let slug = name.to_lowercase().replace(' ', "-");
    let styles: Vec<_> = styles
        .iter()
        .map(|style| CatalogStyle {
            name: style.to_string(),
            weight: 400,
            style: FontStyle::Normal,
            format: FontFormat::Ttf,
            is_variable: false,
            download_url: Some(format!("https://example.com/{slug}/{style}.ttf")),
        })
        .collect();
    MergedCatalogFamily {
        id: slug.clone(),
        name: name.into(),
        designer: None,
        foundry: Some("Example Foundry".into()),
        license,
        is_variable: false,
        axes: Vec::new(),
        tags: BTreeSet::from(["sans-serif".into()]),
        tag_weights: Default::default(),
        primary_source: FontSourceOffer {
            provider,
            provider_font_id: slug.clone(),
            license,
            license_url: None,
            homepage_url: None,
            is_variable: false,
            download_url: Some(format!("https://example.com/{slug}.zip")),
            preview_font_url: styles.first().and_then(|s| s.download_url.clone()),
            styles,
            missing_charsets: missing_charsets.iter().map(|s| s.to_string()).collect(),
        },
        alternative_sources: Vec::new(),
        popularity_score: None,
        date_added: None,
        local_status: LocalStatus::NotInstalled,
        slug,
    }
}

fn build_online_state() -> AppState {
    let mut state = build_demo_state();
    state.online_families = vec![
        online_family(
            "Anomaly Mono",
            ProviderKind::Fontsource,
            LicenseKind::Ofl,
            &["Regular", "Bold"],
            &["Cyrillic", "Greek"],
        ),
        online_family(
            "Clash Display",
            ProviderKind::Fontshare,
            LicenseKind::ItfFree,
            &["Regular", "Medium", "Bold"],
            &[],
        ),
        online_family(
            "Hack Nerd Font",
            ProviderKind::NerdFonts,
            LicenseKind::Ofl,
            &[],
            &[],
        ),
        online_family(
            "Uncut Sans",
            ProviderKind::IndieFoundries,
            LicenseKind::Ofl,
            &["Regular"],
            &[],
        ),
    ];
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    apply_message(
        &mut state,
        Message::PreviewFailed(PreviewFont::Online(
            "https://example.com/clash-display/Regular.ttf".into(),
        )),
    );
    for slug in [
        "anomaly-mono",
        "clash-display",
        "hack-nerd-font",
        "uncut-sans",
    ] {
        apply_message(&mut state, Message::InstallOnlineFamily(slug.into()));
    }
    apply_message(
        &mut state,
        Message::InstallProgress {
            slug: "anomaly-mono".into(),
            progress: DownloadProgress {
                received: 45_600_000,
                total: Some(134_000_000),
                files_done: 0,
                files_total: 1,
            },
        },
    );
    apply_message(&mut state, Message::InstallSaving("uncut-sans".into()));
    apply_message(
        &mut state,
        Message::InstallFinished {
            slug: "clash-display".into(),
            end: InstallEnd::Failed("api.fontshare.com did not respond in time".into()),
        },
    );
    state.provider_failures = [
        ("nerd_fonts", "could not connect to api.github.com"),
        (
            "font_squirrel",
            "www.fontsquirrel.com answered with error 503",
        ),
    ]
    .map(|(id, reason)| ProviderFailure {
        provider_id: id.into(),
        reason: reason.into(),
    })
    .to_vec();
    state
}
