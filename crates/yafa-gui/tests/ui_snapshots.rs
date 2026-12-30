//! Headless `tiny-skia` UI snapshot harness for visual verification of `yafa-gui`.
//!
//! Renders real `iced` widget trees off-screen with zero OS windows, zero cursor movement,
//! and zero desktop focus interruption so visual UI regressions can be verified silently.
//! Mouse and keyboard only exist as events that are handed to these widgets.
//!
//! The snapshots are only written on request, to `target/ui-snapshots`:
//! `cargo test -p yafa-gui --test ui_snapshots -- --ignored`

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::advanced::widget::operation::{
    Operation, Outcome, Scrollable, black_box, focusable, text_input,
};
use iced::event::Status;
use iced::keyboard::{self, Modifiers, key};
use iced::widget::Id;
use iced::{Color, Event, Font, Pixels, Point, Rectangle, Size, Vector, window};
use iced_runtime::core::renderer::{self, Headless};
use iced_runtime::core::{clipboard, mouse};
use iced_runtime::user_interface::{self, UserInterface};
use yafa_core::{
    AppIcon, AppPalette, AxisInfo, Design, FamilyCollision, FamilySummary, FontFormat, FontStyle,
    FormatPreference, GridLayout, IndexedFontFile, LibraryIssue, LibraryProblem, LicenseKind,
    NerdFontVariant, PreviewAlignment, StartView, YafaPaths,
};
use yafa_gui::lettering::TERMINAL_FONT;
use yafa_gui::shortcuts::{KeyPress, ShortcutAction};
use yafa_gui::theme::{app_theme, bg_base};
use yafa_gui::view;
use yafa_gui::{
    AppEffect, AppState, BatchAction, CatalogSyncResult, CompareChange, CopyKind, DetailsField,
    Double, DoubleKind, Fix, GlyphTile, InstallEnd, InstallFilter, LoadStatus, Message,
    MoveProgress, MoveStep, NavView, OverviewMode, OverviewPictures, PendingCollision, Picture,
    PreviewFont, ProviderFailure, Rebuild, RenderedText, SettingsPage, SortOrder, SpecimenBitmap,
    SystemFamily, ToastNotice, Work, apply_message,
};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};
use yafa_render::{FontRenderer, RenderRequest, RenderedSpecimen};
use yafa_sources::{
    AppVersion, CacheStats, CatalogStyle, DownloadProgress, FontSourceOffer, LinkedFonts,
    LocalStatus, MergedCatalogFamily, ProviderKind,
};

const WINDOW: Size = Size::new(1320.0, 860.0);

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn to_bitmap(specimen: &RenderedSpecimen, scale: f32) -> SpecimenBitmap {
    SpecimenBitmap {
        width: specimen.width,
        height: specimen.height,
        rgba: specimen.rgba.clone(),
        scale,
    }
}

fn request(path: &Path, text: &str, size_px: f32) -> RenderRequest {
    RenderRequest::new(path.to_string_lossy().into_owned(), text, size_px)
}

/// What the runtime prepares for the view.
struct Handles {
    cards: HashMap<String, Picture>,
    card_preview: Option<Picture>,
    drawer: Option<Picture>,
    waterfall: Vec<Picture>,
    glyphs: Vec<Picture>,
    compare: HashMap<String, Picture>,
}

impl Handles {
    fn of(state: &AppState, fonts: &FontRenderer) -> Self {
        let render = |path: &Path, request: RenderRequest| {
            let scale = state.scale_factor;
            let request = request.scaled(scale);
            let specimen = fonts.render_from_path(path, &request).ok()?;
            Some(Picture::new(&to_bitmap(&specimen, scale)))
        };
        let mut cards = HashMap::new();
        let (fg, bg) = state.card_colors();
        for card in state.filtered_cards() {
            let Some(path) = &card.local_preview_path else {
                continue;
            };
            let text = state.display_text_for_card(&card.name);
            let request = request(path, &text, state.effective_render_font_size())
                .with_max_width(Some(state.max_render_width_px()))
                .with_colors(fg, bg)
                .with_padding(6);
            cards.extend(render(path, request).map(|handle| (card.id.clone(), handle)));
        }

        let (fg, bg) = state.canvas_colors();
        let drawer = state.drawer.as_ref();
        let drawer_path = drawer.and_then(|d| d.local_font_path());
        let drawer_handle = drawer.zip(drawer_path.as_ref()).and_then(|(d, path)| {
            let request = request(path, &d.modal_text, d.modal_size_px)
                .with_letter_spacing(d.letter_spacing_em)
                .with_line_height(d.line_height)
                .with_variations(d.variations())
                .with_features(d.features())
                .with_wrap_width((d.mode == OverviewMode::Paragraph).then_some(760))
                .with_max_width(Some(1200))
                .with_colors(fg, bg)
                .with_padding(12);
            render(path, request)
        });
        let lines = drawer.iter().flat_map(|d| &d.waterfall);
        let tiles = drawer.iter().flat_map(|d| &d.glyph_tiles);

        let compared = state.compare_items.iter();
        let compare = compared
            .filter_map(|item| Some((item.card_id.clone(), Picture::new(item.bitmap.as_ref()?))))
            .collect();

        let edited = state.active_preview.as_ref();
        Self {
            cards,
            card_preview: edited.and_then(|p| Some(Picture::new(&p.rendered.as_ref()?.bitmap))),
            drawer: drawer_handle,
            waterfall: lines.map(Picture::new).collect(),
            glyphs: tiles.map(|tile| Picture::new(&tile.bitmap)).collect(),
            compare,
        }
    }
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

/// The app without a window. Messages change the state, and text is rendered at once.
struct Lab {
    renderer: iced::Renderer,
    fonts: FontRenderer,
    state: AppState,
    cache: user_interface::Cache,
    ids: [Id; 3],
    cursor: mouse::Cursor,
    scale: f32,
    window: Size,
    effects: Vec<AppEffect>,
    /// How far the clock of this window is ahead.
    passed: Duration,
}

impl Lab {
    async fn new(state: AppState) -> Self {
        iced::advanced::graphics::text::font_system()
            .write()
            .expect("no thread panicked with the fonts")
            .load_font(TERMINAL_FONT.into());
        let renderer =
            <iced::Renderer as Headless>::new(Font::DEFAULT, Pixels(16.0), Some("tiny-skia"))
                .await
                .expect("create headless tiny-skia renderer");
        Self {
            renderer,
            fonts: FontRenderer::default(),
            state,
            cache: user_interface::Cache::new(),
            ids: [Id::unique(), Id::unique(), Id::unique()],
            cursor: mouse::Cursor::Unavailable,
            scale: 1.0,
            window: WINDOW,
            effects: Vec::new(),
            passed: Duration::ZERO,
        }
    }

    /// Continues with another state in a fresh window.
    fn show(&mut self, state: AppState) {
        self.state = state;
        self.cache = user_interface::Cache::new();
        self.cursor = mouse::Cursor::Unavailable;
        self.scale = 1.0;
        self.window = WINDOW;
    }

    fn set_window(&mut self, window: Size) {
        self.window = window;
        self.send(Message::WindowResized {
            width: window.width as u32,
            height: window.height as u32,
        });
    }

    fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
        self.send(Message::ScaleFactorChanged(scale));
    }

    fn with_ui<T>(
        &mut self,
        run: impl FnOnce(
            &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
            mouse::Cursor,
        ) -> T,
    ) -> T {
        let handles = Handles::of(&self.state, &self.fonts);
        let [search, card_preview, grid] = &self.ids;
        let element = view::view(
            &self.state,
            search,
            card_preview,
            grid,
            &handles.cards,
            handles.card_preview.as_ref(),
            OverviewPictures {
                specimen: handles.drawer.as_ref(),
                waterfall: handles.waterfall.iter().collect(),
                glyphs: handles.glyphs.iter().collect(),
            },
            |card_id| handles.compare.get(card_id),
        );
        let cache = std::mem::take(&mut self.cache);
        let mut ui = UserInterface::build(element, self.window, cache, &mut self.renderer);
        let result = run(&mut ui, &mut self.renderer, self.cursor);
        self.cache = ui.into_cache();
        result
    }

    fn send(&mut self, message: Message) {
        let effects = apply_message(&mut self.state, message);
        for effect in effects {
            match &effect {
                AppEffect::RenderCardPreviewSpecimen { .. } => self.render_edited_text(&effect),
                AppEffect::RenderWaterfall { .. } => self.render_waterfall(&effect),
                AppEffect::RenderGlyphTiles { .. } => self.render_glyph_tiles(&effect),
                AppEffect::RenderCompareSpecimen { .. } => self.render_compared_text(&effect),
                AppEffect::FocusCardPreviewInput => {
                    let id = self.ids[1].clone();
                    self.with_ui(|ui, renderer, _| {
                        ui.operate(renderer, &mut focusable::focus::<()>(id.clone()));
                        ui.operate(renderer, &mut text_input::select_all::<()>(id));
                    });
                }
                AppEffect::Unfocus => {
                    self.with_ui(|ui, renderer, _| {
                        ui.operate(renderer, &mut focusable::unfocus::<()>());
                    });
                }
                AppEffect::UndoUnlessTyping if !self.is_typing() => self.send(Message::UndoLast),
                _ => {}
            }
            self.effects.push(effect);
        }
    }

    /// Whether a text field has the focus.
    fn is_typing(&mut self) -> bool {
        self.with_ui(|ui, renderer, _| {
            let mut fields = focusable::count();
            ui.operate(renderer, &mut black_box(&mut fields));
            matches!(fields.finish(), Outcome::Some(count) if count.focused.is_some())
        })
    }

    fn render_edited_text(&mut self, effect: &AppEffect) {
        let AppEffect::RenderCardPreviewSpecimen {
            card_id,
            font: PreviewFont::Local { path, face_index },
            text,
            placeholder,
            font_size_px,
            max_width_px,
            variations,
            foreground,
            background,
        } = effect
        else {
            return;
        };
        let shown = if text.is_empty() { placeholder } else { text };
        let request = request(path, shown, *font_size_px)
            .with_face_index(*face_index)
            .with_variations(variations.clone())
            .with_max_width(Some(*max_width_px))
            .with_colors(*foreground, *background)
            .with_padding(6)
            .scaled(self.state.scale_factor);
        // The library folder of the demo doesn't exist.
        let demo_file = fixture_path("OpenSans-VF.ttf");
        let file = if path.exists() { path } else { &demo_file };
        let specimen = self.fonts.render_from_path(file, &request).unwrap();
        let scale = self.state.scale_factor;
        let stops = specimen.caret_stops.iter();
        self.send(Message::CardPreviewRendered {
            card_id: card_id.clone(),
            font: PreviewFont::local_face(path.clone(), *face_index),
            rendered: RenderedText {
                text: text.clone(),
                bitmap: to_bitmap(&specimen, self.state.scale_factor),
                caret_stops: stops.map(|stop| stop / scale).collect(),
            },
        });
    }

    /// The file behind a preview. The library folder of the demo doesn't exist.
    fn demo_file(font: &PreviewFont) -> Option<PathBuf> {
        match font {
            PreviewFont::Local { path, .. } if path.exists() => Some(path.clone()),
            PreviewFont::Local { .. } => Some(fixture_path("OpenSans-VF.ttf")),
            PreviewFont::Online(_) => None,
        }
    }

    fn render_waterfall(&mut self, effect: &AppEffect) {
        let AppEffect::RenderWaterfall {
            font,
            text,
            sizes_px,
            max_width_px,
            letter_spacing_em,
            variations,
            features,
            foreground,
            background,
        } = effect
        else {
            return;
        };
        let Some(path) = Self::demo_file(font) else {
            return;
        };
        let scale = self.state.scale_factor;
        let lines = sizes_px.iter().map(|size| {
            let request = request(&path, text, *size)
                .with_letter_spacing(*letter_spacing_em)
                .with_variations(variations.clone())
                .with_features(features.clone())
                .with_max_width(Some(*max_width_px))
                .with_colors(*foreground, *background)
                .with_padding(2)
                .scaled(scale);
            to_bitmap(
                &self.fonts.render_from_path(&path, &request).unwrap(),
                scale,
            )
        });
        let lines = lines.collect();
        self.send(Message::WaterfallRendered {
            font: font.clone(),
            lines,
        });
    }

    fn render_glyph_tiles(&mut self, effect: &AppEffect) {
        let AppEffect::RenderGlyphTiles {
            font,
            characters,
            font_size_px,
            variations,
            features,
            foreground,
            background,
        } = effect
        else {
            return;
        };
        let Some(path) = Self::demo_file(font) else {
            return;
        };
        let scale = self.state.scale_factor;
        let tiles = characters.iter().map(|&character| {
            let request = request(&path, &character.to_string(), *font_size_px)
                .with_variations(variations.clone())
                .with_features(features.clone())
                .with_colors(*foreground, *background)
                .with_padding(2)
                .scaled(scale);
            let specimen = self.fonts.render_from_path(&path, &request).unwrap();
            GlyphTile {
                character,
                glyph_id: specimen.glyph_ids.first().copied(),
                bitmap: to_bitmap(&specimen, scale),
            }
        });
        let tiles = tiles.collect();
        self.send(Message::GlyphTilesRendered {
            font: font.clone(),
            tiles,
        });
    }

    fn render_compared_text(&mut self, effect: &AppEffect) {
        let AppEffect::RenderCompareSpecimen {
            card_id,
            font: PreviewFont::Local { path, face_index },
            text,
            font_size_px,
            letter_spacing_em,
            line_height,
            variations,
            wrap_width_px,
            align,
            max_width_px,
            foreground,
            background,
        } = effect
        else {
            return;
        };
        let font = PreviewFont::local_face(path.clone(), *face_index);
        let file = Self::demo_file(&font).unwrap();
        let request = request(&file, text, *font_size_px)
            .with_face_index(*face_index)
            .with_variations(variations.clone())
            .with_letter_spacing(*letter_spacing_em)
            .with_line_height(*line_height)
            .with_wrap_width(*wrap_width_px)
            .with_align(*align)
            .with_max_width(Some(*max_width_px))
            .with_colors(*foreground, *background)
            .with_padding(10)
            .scaled(self.state.scale_factor);
        let specimen = self.fonts.render_from_path(&file, &request).unwrap();
        self.send(Message::CompareSpecimenRendered {
            card_id: card_id.clone(),
            font,
            bitmap: to_bitmap(&specimen, self.state.scale_factor),
        });
    }

    fn event(&mut self, event: Event) -> Status {
        let mut messages = Vec::new();
        let now = Instant::now() + self.passed;
        let status = self.with_ui(|ui, renderer, cursor| {
            // The app redraws after every event as well.
            let redraw = Event::Window(window::Event::RedrawRequested(now));
            let [status, _] = [event, redraw].map(|event| {
                let mut clipboard = clipboard::Null;
                let (_, statuses) =
                    ui.update(&[event], cursor, renderer, &mut clipboard, &mut messages);
                statuses[0]
            });
            status
        });
        for message in messages {
            self.send(message);
        }
        status
    }

    fn move_to(&mut self, x: f32, y: f32) {
        let position = Point::new(x, y);
        self.cursor = mouse::Cursor::Available(position);
        self.event(Event::Mouse(mouse::Event::CursorMoved { position }));
    }

    fn press(&mut self) {
        let left = mouse::Button::Left;
        self.event(Event::Mouse(mouse::Event::ButtonPressed(left)));
    }

    fn release(&mut self) {
        let left = mouse::Button::Left;
        self.event(Event::Mouse(mouse::Event::ButtonReleased(left)));
    }

    fn click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.press();
        self.release();
    }

    /// Both clicks at once. Only two within 300 ms are a double click, and on a busy computer it
    /// can take longer to draw everything in between.
    fn double_click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        let left = mouse::Button::Left;
        let click = [
            mouse::Event::ButtonPressed(left),
            mouse::Event::ButtonReleased(left),
        ];
        let events = [click, click].concat();
        let events: Vec<Event> = events.into_iter().map(Event::Mouse).collect();
        let mut messages = Vec::new();
        self.with_ui(|ui, renderer, cursor| {
            let mut clipboard = clipboard::Null;
            let _ = ui.update(&events, cursor, renderer, &mut clipboard, &mut messages);
        });
        for message in messages {
            self.send(message);
        }
    }

    fn right_click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        let right = mouse::Button::Right;
        self.event(Event::Mouse(mouse::Event::ButtonPressed(right)));
        self.event(Event::Mouse(mouse::Event::ButtonReleased(right)));
    }

    fn hold(&mut self, modifiers: Modifiers) {
        // The runtime hands this event to the state.
        self.send(Message::ModifiersChanged(modifiers));
        self.event(Event::Keyboard(keyboard::Event::ModifiersChanged(
            modifiers,
        )));
    }

    fn scroll(&mut self, pixels: f32) {
        self.event(Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -pixels },
        }));
    }

    /// Like the runtime, hands on what no text field has used.
    fn key(&mut self, key: keyboard::Key, text: Option<&str>) {
        self.press_key(key.clone(), key, Modifiers::empty(), text);
    }

    /// Rests with the mouse on something until its tooltip appears.
    fn point_at(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.passed += Duration::from_secs(1);
        self.redraw();
    }

    fn redraw(&mut self) {
        let redraw = Event::Window(window::Event::RedrawRequested(Instant::now() + self.passed));
        self.event(redraw);
    }

    fn press_key(
        &mut self,
        key: keyboard::Key,
        modified_key: keyboard::Key,
        modifiers: Modifiers,
        text: Option<&str>,
    ) {
        let press = KeyPress {
            key: key.clone(),
            modified_key: modified_key.clone(),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            modifiers,
        };
        let status = self.event(Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        }));
        if status == Status::Ignored {
            self.send(Message::KeyPressed(press));
        }
    }

    fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            let letter = letter.to_string();
            self.key(keyboard::Key::Character((&*letter).into()), Some(&letter));
        }
    }

    fn edited_text(&self) -> Option<&str> {
        Some(&self.state.active_preview.as_ref()?.text)
    }

    fn selected(&self) -> Vec<&str> {
        let cards = self.state.filtered_cards().iter();
        cards
            .filter(|card| self.state.is_selected(&card.id))
            .map(|card| card.slug.as_str())
            .collect()
    }

    fn capture(&mut self, name: &str) {
        let (size, rgba) = self.screenshot();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
        save_png(&dir.join(name), size.width, size.height, &rgba);
    }

    fn screenshot(&mut self) -> (Size<u32>, Vec<u8>) {
        let (scale, theme) = (self.scale, app_theme(self.state.appearance.palette));
        let size = Size::new(
            (self.window.width * scale) as u32,
            (self.window.height * scale) as u32,
        );
        let style = renderer::Style {
            text_color: Color::WHITE,
        };
        let now = Instant::now() + self.passed;
        let rgba = self.with_ui(|ui, renderer, cursor| {
            // Menus find their place in the first update.
            let redraw = Event::Window(window::Event::RedrawRequested(now));
            let mut clipboard = clipboard::Null;
            let _ = ui.update(&[redraw], cursor, renderer, &mut clipboard, &mut Vec::new());
            ui.draw(renderer, &theme, &style, cursor);
            renderer.screenshot(size, scale, bg_base())
        });
        assert_eq!(rgba.len(), (size.width * size.height * 4) as usize);
        (size, rgba)
    }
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
            source_font: None,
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
            scripts: Default::default(),
            notes: None,
        },
        FamilySummary {
            slug: "jetbrains-mono".into(),
            name: "JetBrains Mono".into(),
            designer: Some("Philipp Nurullin".into()),
            foundry: Some("JetBrains".into()),
            source: Some("google_fonts".into()),
            source_font: None,
            source_url: None,
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: BTreeSet::from(["monospace".into(), "coding".into()]),
            axes: Vec::new(),
            updated_at: 200,
            scripts: Default::default(),
            notes: None,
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
            scripts: Default::default(),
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
            face_index: 0,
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
            removal: Removal::Allowed,
            scripts: Default::default(),
        },
        SystemFontEntry {
            family_name: "JetBrains Mono".into(),
            subfamily_name: "Regular".into(),
            designer: Some("Philipp Nurullin".into()),
            foundry: Some("JetBrains".into()),
            path: jb,
            face_index: 0,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
            removal: Removal::NeedsAdmin,
            scripts: Default::default(),
        },
        SystemFontEntry {
            family_name: "Lato".into(),
            subfamily_name: "Regular".into(),
            designer: None,
            foundry: None,
            path: lato,
            face_index: 0,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
            removal: Removal::Allowed,
            scripts: Default::default(),
        },
        SystemFontEntry {
            family_name: "Source Sans 3".into(),
            subfamily_name: "Regular".into(),
            designer: Some("Paul D. Hunt".into()),
            foundry: Some("Adobe".into()),
            path: sourcesans,
            face_index: 0,
            format: FontFormat::Otf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
            removal: Removal::Never,
            scripts: Default::default(),
        },
    ];

    state.rebuild_filtered_cards();
    state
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
            version: None,
            preview_font_url: styles.first().and_then(|s| s.download_url.clone()),
            styles,
            missing_charsets: missing_charsets.iter().map(|s| s.to_string()).collect(),
        },
        alternative_sources: Vec::new(),
        popularity_score: None,
        date_added: None,
        local_status: LocalStatus::NotInstalled,
        slug,
        scripts: Default::default(),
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

/// Four installed fonts in two columns, of which Open Sans is active and has three styles.
fn build_library_state() -> AppState {
    let mut state = build_demo_state();
    for (slug, name, file) in [
        ("lato", "Lato", "Lato-Regular.ttf"),
        ("source-sans-3", "Source Sans 3", "SourceSans3-Regular.otf"),
    ] {
        let mut family = state.local_families[1].clone();
        family.slug = slug.into();
        family.name = name.into();
        family.foundry = Some("Example Foundry".into());
        state.local_families.push(family);
        state
            .local_preview_files
            .insert(slug.into(), fixture_path(file));
    }
    let files = state.local_files_by_family.get_mut("open-sans").unwrap();
    for style in ["Condensed Light", "Condensed Bold Italic"] {
        let mut file = files[0].clone();
        file.filename = format!("OpenSans-{style}.ttf");
        file.subfamily = style.into();
        file.full_name = Some(format!("Open Sans {style}"));
        files.push(file);
    }
    state.rebuild_filtered_cards();
    state
}

/// The library of [`build_library_state`], with files that really exist.
async fn library_lab() -> Lab {
    let mut state = build_library_state();
    // Styles are looked for in the library folder. Without them, the preview file is used.
    state.local_files_by_family.clear();
    state.rebuild_filtered_cards();
    state.edits.discard(&state.yafa_state);
    Lab::new(state).await
}

// Points in the window of `library_lab`. The first row of cards starts at 140 px.
const FIRST_NAME: (f32, f32) = (285.0, 165.0);
const FIRST_PREVIEW: (f32, f32) = (420.0, 215.0);
const SECOND_NAME: (f32, f32) = (810.0, 165.0);
const THIRD_NAME: (f32, f32) = (285.0, 304.0);

#[tokio::test]
async fn cards_are_selected_with_the_mouse_like_files() {
    let mut lab = library_lab().await;
    let order = ["jetbrains-mono", "lato", "open-sans", "source-sans-3"];
    lab.click(FIRST_NAME.0, FIRST_NAME.1);
    assert_eq!(lab.selected(), order[..1]);
    assert!(lab.state.active_preview.is_none() && lab.state.drawer.is_none());

    lab.hold(Modifiers::SHIFT);
    lab.click(THIRD_NAME.0, THIRD_NAME.1);
    assert_eq!(lab.selected(), order[..3]);
    lab.hold(Modifiers::COMMAND);
    lab.click(SECOND_NAME.0, SECOND_NAME.1);
    assert_eq!(lab.selected(), [order[0], order[2]]);
    // With Ctrl, the preview is as good a place to click as any other.
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    assert_eq!(lab.selected(), [order[2]]);
    assert!(lab.state.active_preview.is_none());

    // Beside the cards.
    lab.hold(Modifiers::empty());
    lab.click(700.0, 700.0);
    assert!(lab.selected().is_empty());
}

#[tokio::test]
async fn a_double_click_on_a_name_opens_the_overview() {
    let mut lab = library_lab().await;
    lab.double_click(SECOND_NAME.0, SECOND_NAME.1);
    assert_eq!(lab.state.drawer.as_ref().unwrap().slug, "lato");
}

#[tokio::test]
async fn text_is_edited_in_the_preview_itself() {
    edit_text_in_a_preview(1.0).await;
}

#[tokio::test]
async fn text_is_edited_in_the_same_places_on_a_sharp_display() {
    edit_text_in_a_preview(1.75).await;
}

async fn edit_text_in_a_preview(scale: f32) {
    let mut lab = library_lab().await;
    lab.set_scale(scale);
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    assert_eq!(lab.edited_text(), Some("JetBrains Mono"));

    // The first click selects everything, so typing starts a new text.
    lab.type_text("Hamburg");
    assert_eq!(lab.edited_text(), Some("Hamburg"));
    let preview = lab.state.active_preview.as_ref().unwrap();
    let stops = preview.rendered.as_ref().unwrap().caret_stops.clone();
    assert_eq!(stops.len(), 8);

    // A click puts the cursor between the letters that are there. The text starts at the
    // left edge of the card plus its padding.
    let left = 232.0 + 14.0;
    std::thread::sleep(std::time::Duration::from_millis(350)); // Or it is a double click.
    lab.click(left + stops[3] + 2.0, FIRST_PREVIEW.1);
    lab.type_text("X");
    assert_eq!(lab.edited_text(), Some("HamXburg"));

    // Dragging selects.
    std::thread::sleep(std::time::Duration::from_millis(350));
    lab.move_to(left + 1.0, FIRST_PREVIEW.1);
    lab.press();
    lab.move_to(left + stops[4] + 1.0, FIRST_PREVIEW.1);
    lab.release();
    lab.type_text("L");
    assert_eq!(lab.edited_text(), Some("Lburg"));

    // An empty preview shows the name, but doesn't contain it.
    for _ in 0..6 {
        lab.key(keyboard::Key::Named(key::Named::Backspace), None);
        lab.key(keyboard::Key::Named(key::Named::Delete), None);
    }
    assert_eq!(lab.edited_text(), Some(""));
    lab.type_text("a");
    assert_eq!(lab.edited_text(), Some("a"));
    assert!(
        lab.state.sample_text.is_empty(),
        "other cards are left alone"
    );

    // A click on another card ends editing.
    lab.click(SECOND_NAME.0, SECOND_NAME.1);
    assert_eq!(lab.edited_text(), None);
}

#[tokio::test]
async fn with_editing_turned_off_a_preview_is_part_of_the_card() {
    let mut lab = library_lab().await;
    lab.send(Message::ToggleEditPreviews);
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    assert_eq!(lab.edited_text(), None);
    assert_eq!(lab.selected(), ["jetbrains-mono"]);
    lab.double_click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    assert!(lab.state.drawer.is_some());
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_library() {
    let mut lab = Lab::new(build_demo_state()).await;
    lab.capture("01_library_grid.png");
    lab.send(Message::SelectView(NavView::System));
    lab.capture("02_system_grid.png");
    lab.send(Message::SetLayout(GridLayout::List));
    lab.capture("03_system_compact_list.png");

    // The library is on display while online and system fonts are being loaded
    let mut state = build_demo_state();
    state.system_fonts.clear();
    state.catalog_status = LoadStatus::Loading;
    state.system_fonts_status = LoadStatus::Loading;
    lab.show(state);
    lab.send(Message::SelectView(NavView::System));
    lab.capture("17_loading.png");

    // Collection action bar (1-click Activate All, Rename, Delete), Undo toast, and keyboard focus ring
    let mut state = build_demo_state();
    state.yafa_state.add_to_collection("Brand Kit", "open-sans");
    state
        .yafa_state
        .add_to_collection("Brand Kit", "jetbrains-mono");
    lab.show(state);
    lab.send(Message::SelectCollection(Some("Brand Kit".into())));
    lab.send(Message::FocusMove { dx: 0, dy: 0 });
    lab.state.toast = Some(ToastNotice::info("Deleted collection 'Old Pitch'.").with_undo(1));
    lab.capture("18_collection_bar_and_toast.png");
    lab.send(Message::DismissToast);
    lab.send(Message::StartRenameCollection("Brand Kit".into()));
    lab.capture("39_rename_collection.png");

    // Window drag-and-drop overlay
    lab.show(build_demo_state());
    lab.send(Message::DragFileHovered(true));
    lab.capture("21_drag_drop_overlay.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_overview() {
    // Font Overview modal (with real inspected features + charset)
    let mut lab = Lab::new(build_demo_state()).await;
    lab.send(Message::SelectView(NavView::System));
    lab.send(Message::OpenDrawer("system:open-sans".into()));
    let path = fixture_path("OpenSans-VF.ttf");
    let key = path.to_string_lossy();
    let inspection = lab.fonts.inspect_from_path(&key, &path, 0).unwrap();
    lab.send(Message::FontInspected {
        font: PreviewFont::local(path.clone()),
        inspection,
    });
    lab.capture("04_overview_modal.png");
    // Thin lines are most likely to go wrong at 125 %.
    lab.set_scale(1.25);
    lab.move_to(660.0, 700.0);
    lab.scroll(420.0);
    lab.capture("16_overview_scrolled.png");

    // The same system font while it is not in the library
    lab.show(build_demo_state());
    lab.send(Message::SelectView(NavView::System));
    lab.state.local_families.retain(|f| f.slug != "open-sans");
    lab.send(Message::OpenDrawer("system:open-sans".into()));
    lab.send(Message::CopyFontInfo(CopyKind::Css));
    lab.capture("53_system_overview_not_in_library.png");

    // A library without fonts
    lab.show(build_demo_state());
    lab.state.local_families.clear();
    lab.send(Message::SelectView(NavView::MyLibrary));
    lab.capture("54_empty_library.png");

    // Overview modal in Paragraph mode with tracking, line-height & live character coverage
    lab.show(build_demo_state());
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.send(Message::SetModalMode(OverviewMode::Paragraph));
    lab.send(Message::ModalLetterSpacingChanged(0.03));
    lab.send(Message::ModalLineHeightChanged(1.55));
    let text = "äöüß€ Привет";
    lab.send(Message::ModalCoverageInputChanged(text.into()));
    let fonts = &lab.fonts;
    let coverage = fonts.check_coverage_from_path(&key, &path, 0, text);
    let font = lab.state.drawer.as_ref().and_then(|d| d.font()).unwrap();
    lab.send(Message::TextCoverageChecked {
        font,
        text: text.into(),
        coverage: coverage.unwrap(),
    });
    lab.capture("22_overview_paragraph_and_coverage.png");

    // Compare & Pair Fonts modal, side by side and in Heading + Body pairing mode
    lab.show(build_demo_state());
    for card in ["local:open-sans", "local:jetbrains-mono"] {
        lab.send(Message::ToggleCompareFont(card.into()));
    }
    lab.send(Message::OpenCompareModal);
    lab.capture("38_compare_side_by_side.png");
    lab.send(Message::SetComparePairingMode(true));
    lab.capture("23_compare_modal.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_problems() {
    // Library on hold: unreadable yafa.toml with a backup available
    let mut state = build_demo_state();
    state.library_problem = Some(LibraryProblem::StateUnreadable {
        path: PathBuf::from(r"C:\Users\Demo\YafaFonts\yafa.toml"),
        reason: "TOML parse error".into(),
    });
    state.backup_age = Some("2 hours ago".into());
    let mut lab = Lab::new(state).await;
    lab.capture("06_library_problem.png");
    lab.send(Message::AskStartFresh(true));
    lab.capture("07_start_fresh_confirm.png");

    // Import notes (collapsed, then expanded) and license warnings on local fonts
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
    state.fonts_in_use = vec![SystemFamily {
        slug: "lato".into(),
        name: "Lato".into(),
        files: vec![PathBuf::from("Lato-Regular.ttf"), "Lato-Bold.ttf".into()],
        keep_newest: false,
    }];
    lab.show(state);
    lab.capture("08_library_notes.png");
    lab.send(Message::ToggleIssueDetails);
    lab.capture("09_library_notes_expanded.png");
    lab.send(Message::DismissIssues);
    lab.send(Message::SetLayout(GridLayout::List));
    lab.capture("10_library_compact_license.png");

    // Font Update / Collision dialog (Update, Keep both, Skip + Apply to all)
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
    lab.show(state);
    lab.capture("19_collision_modal.png");

    // Uninstall confirmation modal over local Font Overview modal
    lab.show(build_demo_state());
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.send(Message::AskUninstallFamily {
        slug: "open-sans".into(),
        name: "Open Sans".into(),
    });
    lab.capture("20_uninstall_confirm.png");
    lab.send(Message::SwitchConfirmButton);
    lab.capture("169_uninstall_cancel_chosen.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_activity() {
    let mut state = build_demo_state();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    state.now = now.unwrap().as_secs() as i64 - 200;
    let mut lab = Lab::new(state).await;
    lab.send(Message::SelectView(NavView::System));
    lab.send(Message::ToggleActivity);
    lab.capture("154_activity_empty.png");
    lab.send(Message::ToggleActivity);

    lab.send(Message::SyncFailed(
        "The font index could not be opened: disk I/O error".into(),
    ));
    lab.send(Message::CatalogSynced(Ok(CatalogSyncResult {
        families: Vec::new(),
        attempted: ["fontshare", "nerd_fonts"].map(String::from).into(),
        failures: vec![ProviderFailure {
            provider_id: "nerd_fonts".into(),
            reason: "could not connect to api.github.com".into(),
        }],
    })));
    lab.state.now += 180;
    lab.send(Message::SelectAllCards);
    lab.send(Message::Batch(BatchAction::MoveToLibrary));
    lab.send(Message::AcceptConfirm);
    let slugs: Vec<String> = match &lab.state.activity.running[0].work {
        Work::Move(slugs) => slugs.clone(),
        other => panic!("{other:?}"),
    };
    lab.send(Message::SystemFontsMoving {
        slugs,
        progress: MoveProgress {
            step: MoveStep::Copying,
            done: 72,
            total: 120,
        },
    });
    lab.capture("155_moving_fonts.png");
    lab.send(Message::ToggleActivity);
    lab.send(Message::ToggleActivityDetails(2));
    lab.capture("156_activity.png");
    lab.set_window(Size::new(900.0, 600.0));
    lab.capture("157_activity_smallest_window.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_online_fonts() {
    // Failed sources, missing previews, running and failed installs
    let mut lab = Lab::new(build_online_state()).await;
    lab.capture("11_online_problems.png");
    lab.send(Message::SetLayout(GridLayout::List));
    lab.capture("12_online_compact.png");
    lab.send(Message::DismissProviderFailures);
    lab.send(Message::SetLayout(GridLayout::TwoColumns));
    lab.send(Message::ActivateCardPreview("online:clash-display".into()));
    // Opening the card tries again; this is the second failure.
    lab.send(Message::PreviewFailed(PreviewFont::Online(
        "https://example.com/clash-display/Regular.ttf".into(),
    )));
    lab.capture("13_online_active_preview_failed.png");

    // Overview of an online font while it is being installed
    lab.send(Message::OpenDrawer("online:anomaly-mono".into()));
    lab.capture("14_online_overview.png");

    // A font that has to be downloaded for a preview
    lab.send(Message::OpenDrawer("online:hack-nerd-font".into()));
    lab.capture("182_show_preview.png");
    lab.send(Message::ShowPackage(
        "https://example.com/hack-nerd-font.zip".into(),
    ));
    lab.capture("183_loading_preview.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_settings() {
    let mut lab = Lab::new(build_demo_state()).await;
    lab.send(Message::ToggleSettings);
    lab.capture("05_settings_modal.png");

    // Extra Nerd Fonts builds and a source that could not be refreshed
    lab.show(build_online_state());
    lab.send(Message::ToggleNerdFontExtra(NerdFontVariant::Mono));
    lab.state.provider_failures[0].provider_id = "google_fonts".into();
    lab.send(Message::ToggleSettings);
    lab.send(Message::ShowSettingsPage(SettingsPage::Sources));
    lab.capture("15_settings_sources.png");

    // Preview Cache controls, WOFF2 toggle, Change Folder & sync timestamps
    lab.show(build_online_state());
    lab.send(Message::ToggleConvertWoff2);
    lab.send(Message::ToggleEditPreviews);
    lab.send(Message::SetPreviewAlignment(PreviewAlignment::Center));
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    lab.send(Message::DiagnosticsLoaded {
        cache_stats: CacheStats {
            file_count: 68,
            total_bytes: 44_354_560,
        },
        provider_sync_times: HashMap::from([
            ("google_fonts".into(), now_secs - 7200),
            ("fontshare".into(), now_secs - 1800),
        ]),
    });
    lab.send(Message::ToggleSettings);
    lab.send(Message::ShowSettingsPage(SettingsPage::Storage));
    lab.capture("24_settings_cache_and_sync.png");
    lab.send(Message::ShowSettingsPage(SettingsPage::Installing));
    lab.capture("124_settings_installing.png");
    lab.set_scale(1.25);
    lab.send(Message::ShowSettingsPage(SettingsPage::Sources));
    lab.move_to(700.0, 500.0);
    lab.scroll(2000.0);
    lab.capture("25_settings_scrolled.png");

    let newer = Message::AppVersionChecked {
        is_asked: false,
        result: Ok(AppVersion(9, 1, 0)),
    };
    lab.show(build_library_state());
    lab.send(newer);
    lab.capture("158_new_version_of_yafa.png");
    lab.send(Message::ToggleWatchDownloads);
    lab.send(Message::FontsDownloaded(vec!["elegant_script.zip".into()]));
    lab.capture("168_downloaded_font.png");
    lab.send(Message::ToggleSettings);
    lab.send(Message::ShowSettingsPage(SettingsPage::About));
    lab.set_window(Size::new(900.0, 600.0));
    lab.capture("159_settings_about_smallest_window.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_selections() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.state.yafa_state.add_to_collection("Brand Kit", "lato");
    lab.click(FIRST_NAME.0, FIRST_NAME.1);
    lab.capture("26_card_highlighted.png");
    lab.hold(Modifiers::SHIFT);
    lab.click(THIRD_NAME.0, THIRD_NAME.1);
    lab.hold(Modifiers::empty());
    lab.capture("27_selection_bar.png");
    lab.set_scale(1.25);
    lab.send(Message::ToggleCanvasTheme);
    lab.capture("28_selection_light_canvas.png");
    lab.send(Message::ToggleCanvasTheme);
    lab.send(Message::DeletePressed);
    lab.capture("29_batch_uninstall_confirm.png");

    lab.show(build_library_state());
    lab.send(Message::SetLayout(GridLayout::List));
    lab.send(Message::SelectAllCards);
    lab.send(Message::Batch(BatchAction::Activate));
    lab.capture("30_selection_compact.png");

    // Selected neighbors, one with the keyboard on it, and the mouse on another font.
    lab.show(build_library_state());
    lab.send(Message::SetLayout(GridLayout::List));
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.set_window(Size::new(900.0, 600.0));
    lab.click(420.0, 150.0);
    lab.hold(Modifiers::SHIFT);
    lab.click(420.0, 270.0);
    lab.hold(Modifiers::empty());
    lab.move_to(420.0, 330.0);
    lab.capture("125_selection_list_smallest_window.png");
    lab.set_window(WINDOW);

    lab.show(build_library_state());
    lab.state.yafa_state.add_to_collection("Brand Kit", "lato");
    lab.state
        .yafa_state
        .add_to_collection("Brand Kit", "open-sans");
    lab.send(Message::SelectCollection(Some("Brand Kit".into())));
    lab.send(Message::SelectAllCards);
    lab.capture("40_selection_in_collection.png");

    lab.show(build_online_state());
    lab.send(Message::SelectAllCards);
    lab.capture("31_selection_online.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_on_a_sharp_display() {
    let mut lab = library_lab().await;
    lab.set_scale(2.0);
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    lab.type_text("Hamburgefonstiv");
    lab.capture("41_editing_at_200_percent.png");

    // Without spaces, lines end between two characters.
    lab.set_scale(1.0);
    lab.send(Message::CloseCardPreview);
    lab.send(Message::OpenDrawer("local:lato".into()));
    lab.send(Message::SetModalMode(OverviewMode::Paragraph));
    lab.send(Message::ModalTextChanged(
        "Donaudampfschifffahrtsgesellschaftskapitänsmützenhalterung ohne Leerzeichen".into(),
    ));
    lab.send(Message::ModalFontSizeChanged(44.0));
    lab.capture("42_long_word_in_a_paragraph.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_editing() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    lab.capture("32_editing_selected.png");
    lab.type_text("Hamburgefonstiv");
    lab.capture("33_editing_caret.png");
    lab.send(Message::ToggleCanvasTheme);
    lab.send(Message::CardPreviewTextChanged("On paper".into()));
    lab.capture("34_editing_light_canvas.png");

    // The dropdown of styles, opened
    lab.show(build_library_state());
    lab.send(Message::ActivateCardPreview("local:open-sans".into()));
    lab.click(300.0, 326.0);
    lab.capture("35_editing_styles.png");

    lab.show(build_library_state());
    lab.send(Message::SetLayout(GridLayout::List));
    lab.send(Message::ActivateCardPreview("local:jetbrains-mono".into()));
    lab.capture("36_editing_compact.png");

    lab.show(build_library_state());
    lab.send(Message::SetPreviewAlignment(PreviewAlignment::Right));
    lab.send(Message::SetLayout(GridLayout::ThreeColumns));
    lab.send(Message::ActivateCardPreview("local:lato".into()));
    lab.set_scale(1.25);
    lab.capture("37_right_aligned_three_columns.png");
}

#[tokio::test]
async fn sliders_are_reset_and_styles_chosen_beside_the_preview() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    let controls = |lab: &Lab| {
        let drawer = lab.state.drawer.as_ref().unwrap();
        (drawer.letter_spacing_em, drawer.modal_size_px)
    };
    const TRACK_RESET: (f32, f32) = (845.0, 253.0);
    const SIZE_RESET: (f32, f32) = (843.0, 472.0);
    let initial = controls(&lab);

    // As long as nothing was changed, there is nothing to click.
    let before = lab.effects.len();
    lab.click(TRACK_RESET.0, TRACK_RESET.1);
    lab.click(SIZE_RESET.0, SIZE_RESET.1);
    assert_eq!(lab.effects.len(), before);

    lab.send(Message::ModalLetterSpacingChanged(0.1));
    lab.send(Message::ModalFontSizeChanged(100.0));
    lab.click(TRACK_RESET.0, TRACK_RESET.1);
    assert_eq!(controls(&lab), (initial.0, 100.0));
    lab.click(SIZE_RESET.0, SIZE_RESET.1);
    assert_eq!(controls(&lab), initial);

    // Another style keeps text and size, so that only the style differs.
    lab.send(Message::ModalFontSizeChanged(100.0));
    lab.click(498.0, 253.0);
    lab.capture("46_overview_style_menu.png");
    lab.click(498.0, 298.0);
    let drawer = lab.state.drawer.as_ref().unwrap();
    assert_eq!(drawer.selected_style_idx, 1);
    assert_eq!(drawer.modal_size_px, 100.0);

    // Each mode has a size of its own to go back to.
    lab.send(Message::SetModalMode(OverviewMode::Paragraph));
    assert_eq!(controls(&lab).1, 20.0);
    lab.send(Message::SetModalMode(OverviewMode::Headline));
    assert_eq!(controls(&lab), initial);
}

#[tokio::test]
async fn installs_and_notes_leave_the_list_where_it_is() {
    let mut state = build_demo_state();
    state.online_families = (10..50)
        .map(|n| {
            let name = format!("Font {n}");
            online_family(
                &name,
                ProviderKind::Fontsource,
                LicenseKind::Ofl,
                &["Regular"],
                &[],
            )
        })
        .collect();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let mut lab = Lab::new(state).await;
    lab.move_to(700.0, 600.0);
    lab.scroll(1500.0);
    assert_eq!(lab.state.scroll_offset_y, 1500.0);
    let height = lab.state.viewport_height;

    let slug = || "font-30".to_string();
    let changes = [
        Message::InstallOnlineFamily(slug()),
        Message::InstallSaving(slug()),
        Message::InstallFinished {
            slug: slug(),
            end: InstallEnd::Failed("example.com did not respond in time".into()),
        },
        Message::InstallOnlineFamily(slug()),
        Message::InstallFinished {
            slug: slug(),
            end: InstallEnd::Cancelled,
        },
    ];
    for (n, change) in (1..).zip(changes) {
        lab.send(change);
        // The list only tells where it is when it is scrolled.
        lab.scroll(1.0);
        assert_eq!(lab.state.scroll_offset_y, 1500.0 + n as f32, "change {n}");
        // Installs lie in front of the fonts instead of pushing them down.
        assert_eq!(lab.state.viewport_height, height, "change {n}");
    }

    // Notes stay in view above the list, however far it is scrolled.
    lab.state.provider_failures = vec![ProviderFailure {
        provider_id: "nerd_fonts".into(),
        reason: "could not connect to api.github.com".into(),
    }];
    lab.send(Message::InstallOnlineFamily(slug()));
    lab.scroll(1.0);
    assert_eq!(lab.state.scroll_offset_y, 1506.0);
    lab.capture("50_notes_and_installs_while_scrolled.png");

    // The last row can be scrolled out from under the installs.
    lab.move_to(700.0, 300.0);
    lab.scroll(100_000.0);
    let rows = lab.state.filtered_cards().len().div_ceil(2) as f32;
    let end_of_fonts = rows * lab.state.card_height() - lab.state.scroll_offset_y;
    assert!(end_of_fonts < lab.state.viewport_height - 60.0);
    lab.capture("51_last_fonts_above_the_installs.png");
}

/// More filters in use than there is room for, and a font to compare.
fn build_state_with_many_tags() -> AppState {
    let mut state = build_library_state();
    let tags = "sans-serif serif display monospace handwriting variable modern editorial friendly \
                vintage sci-fi coding artistic geometric grotesque slab";
    state.local_families[0].tags = tags.split(' ').map(str::to_string).collect();
    state.rebuild_filtered_cards();
    let compare = Message::ToggleCompareFont("local:open-sans".into());
    let choose = tags.split(' ').map(|tag| Message::ToggleTag(tag.into()));
    for message in std::iter::once(compare).chain(choose) {
        let _ = apply_message(&mut state, message);
    }
    state
}

/// Finds what is scrolled sideways, which only the tags are. Their place and width depend on the
/// fonts of the system.
#[derive(Default)]
struct FindTagBar(Option<Rectangle>);

impl Operation for FindTagBar {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if content_bounds.width > bounds.width {
            self.0 = Some(bounds);
        }
    }
}

fn find_tag_bar(lab: &mut Lab) -> Rectangle {
    let mut tag_bar = FindTagBar::default();
    lab.with_ui(|ui, renderer, _| ui.operate(renderer, &mut tag_bar));
    tag_bar.0.expect("more tags than there is room for")
}

#[tokio::test]
async fn tags_fade_out_completely_at_every_display_scale() {
    for scale in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0] {
        let mut lab = Lab::new(build_state_with_many_tags()).await;
        lab.set_scale(scale);
        let tag_bar = find_tag_bar(&mut lab);
        lab.move_to(tag_bar.center_x(), tag_bar.center_y());
        lab.scroll(130.0);
        lab.move_to(700.0, 700.0);
        if scale == 1.5 {
            lab.capture("52_selected_tags_fading_out.png");
        }

        let (size, rgba) = lab.screenshot();
        let brightness = |x: u32, y: u32| rgba[((y * size.width + x) * 4) as usize];
        let background = brightness((tag_bar.x * scale) as u32 - 5, (tag_bar.y * scale) as u32);
        let top = ((tag_bar.y - 4.0) * scale) as u32;
        let bottom = ((tag_bar.y + tag_bar.height + 4.0) * scale) as u32;
        let left = (tag_bar.x * scale) as u32;
        let right = ((tag_bar.x + tag_bar.width) * scale) as u32;
        // The tags without their upper and lower edge.
        let inside =
            ((tag_bar.y + 2.0) * scale) as u32..((tag_bar.y + tag_bar.height - 2.0) * scale) as u32;
        let fade = (28.0 * scale) as u32;
        for x in [left - 1, left, right - 1, right] {
            for y in top..bottom {
                let excess = brightness(x, y).abs_diff(background);
                assert!(excess < 24, "{excess} at {x}, {y}, scale {scale}");
            }
        }
        // The outline fades out as much as the rest of the tag.
        for x in (left..left + fade).chain(right - fade..right) {
            let tag = inside.clone().map(|y| brightness(x, y)).max().unwrap();
            for y in top..bottom {
                let excess = brightness(x, y).saturating_sub(tag);
                assert!(excess < 24, "{excess} at {x}, {y}, scale {scale}");
            }
        }
    }
}

#[tokio::test]
async fn the_middle_mouse_button_scrolls() {
    let middle = mouse::Button::Middle;
    let press = || Event::Mouse(mouse::Event::ButtonPressed(middle));
    let release = || Event::Mouse(mouse::Event::ButtonReleased(middle));
    let mut lab = Lab::new(build_online_state()).await;
    lab.set_window(Size::new(900.0, 600.0));
    let offset = |lab: &Lab| lab.state.scroll_offset_y;
    // How far the grid moves while nothing happens but the next frames.
    let drift = |lab: &mut Lab| {
        let before = offset(lab);
        for _ in 0..5 {
            lab.passed += Duration::from_millis(16);
            lab.redraw();
        }
        offset(lab) - before
    };

    // Held, moved and released.
    lab.move_to(500.0, 300.0);
    lab.event(press());
    lab.move_to(500.0, 340.0);
    assert!(drift(&mut lab) > 0.0);
    lab.capture("181_middle_scroll.png");
    lab.event(release());
    assert_eq!(drift(&mut lab), 0.0);

    // Clicked, moved, and clicked again.
    lab.move_to(500.0, 300.0);
    lab.event(press());
    lab.event(release());
    lab.move_to(500.0, 260.0);
    assert!(drift(&mut lab) < 0.0);
    lab.press();
    lab.release();
    assert_eq!(drift(&mut lab), 0.0);
    assert!(lab.state.drawer.is_none());
}

#[tokio::test]
async fn an_ordinary_mouse_wheel_reaches_the_last_tag() {
    let mut lab = Lab::new(build_state_with_many_tags()).await;
    let last_tag = lab.state.filters.tags.last().unwrap().clone();
    let tag_bar = find_tag_bar(&mut lab);
    let y = tag_bar.center_y();
    let (first, last) = (tag_bar.x + 12.0, tag_bar.x + tag_bar.width - 12.0);
    let wheel = |y| {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        })
    };

    lab.move_to(last, y);
    lab.capture("47_tags_from_the_start.png");
    lab.event(wheel(-3.0));
    lab.capture("48_tags_in_the_middle.png");
    for _ in 0..20 {
        lab.event(wheel(-1.0));
    }
    lab.capture("49_tags_at_the_end.png");
    lab.click(last, y);
    // A click on a filter in use removes it.
    assert!(!lab.state.filters.tags.contains(&last_tag));
    assert_eq!(lab.state.filters.tags.len(), 15);
    assert!(!lab.state.show_compare);

    // Back to the start, also with Shift held.
    lab.hold(Modifiers::SHIFT);
    for _ in 0..20 {
        lab.event(wheel(1.0));
    }
    lab.hold(Modifiers::empty());
    lab.click(first, y);
    // "Clear all" comes first.
    assert!(lab.state.filters.tags.is_empty());
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_type_controls() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.capture("43_overview_styles.png");
    lab.send(Message::ModalLetterSpacingChanged(0.25));
    lab.send(Message::ModalFontSizeChanged(80.0));
    lab.capture("44_overview_slider_resets.png");
    lab.send(Message::SetModalMode(OverviewMode::Paragraph));
    lab.send(Message::ModalLineHeightChanged(1.85));
    lab.capture("45_overview_paragraph_resets.png");
}

/// Online fonts with scripts, moods, several sources and custom tags.
fn build_state_with_filters() -> AppState {
    let mut state = build_online_state();
    let moods = "modern editorial friendly vintage sci-fi coding artistic geometric grotesque calm \
                 loud playful technical rounded condensed futuristic elegant \
                 luxury minimal bold organic cute sincere business magazines posters branding \
                 stencil pixel brush blackletter wide informal formal happy";
    let mut moods = moods.split(' ').cycle();
    let scripts = [
        "latin",
        "latin-ext",
        "cyrillic",
        "greek",
        "arabic",
        "japanese",
    ];
    for (idx, family) in state.online_families.iter_mut().enumerate() {
        family
            .tags
            .extend(moods.by_ref().take(20).map(str::to_string));
        let scripts = scripts.iter().take(2 + idx * 2);
        family.scripts = scripts.map(|script| script.to_string()).collect();
    }
    let slugs: Vec<_> = state
        .online_families
        .iter()
        .map(|f| f.slug.clone())
        .collect();
    for (slug, tag) in slugs.iter().zip(["client-a", "client-a", "for-headlines"]) {
        state.yafa_state.add_custom_tag(slug, tag);
    }
    state.rebuild_filtered_cards();
    let _ = apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    state
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_filters() {
    let mut lab = Lab::new(build_state_with_filters()).await;
    lab.send(Message::ToggleFilterPanel);
    lab.capture("55_filter_panel.png");
    lab.send(Message::SetMatchAny(true));
    lab.send(Message::SetInstallFilter(InstallFilter::NotInstalled));
    lab.send(Message::ToggleSource("Fontshare".into()));
    lab.send(Message::ToggleScript("latin-ext".into()));
    lab.send(Message::ToggleTag("client-a".into()));
    lab.capture("56_filter_panel_in_use.png");
    lab.send(Message::ToggleFilterPanel);
    lab.capture("57_filters_in_the_bar.png");

    let mut library = build_library_state();
    library.local_families[0].license = LicenseKind::Unknown;
    library.rebuild_filtered_cards();
    lab.show(library);
    lab.send(Message::ToggleLicense("unknown".into()));
    lab.send(Message::ToggleFilterPanel);
    lab.capture("58_filter_panel_of_the_library.png");

    lab.show(build_library_state());
    lab.send(Message::SelectAllCards);
    lab.send(Message::ToggleBatchTags);
    lab.capture("59_tagging_without_tags.png");
    let slug = lab.state.local_families[0].slug.clone();
    lab.state.yafa_state.add_custom_tag(&slug, "client-a");
    lab.send(Message::Batch(BatchAction::AddTag("Brand Kit".into())));
    lab.send(Message::DismissToast);
    lab.capture("60_tagging_selected_fonts.png");

    // The smallest window: the end of the panel is reached by scrolling.
    lab.show(build_state_with_filters());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::ToggleFilterPanel);
    lab.move_to(500.0, 450.0);
    lab.scroll(2000.0);
    lab.capture("61_filter_panel_scrolled.png");
}

#[tokio::test]
async fn the_filter_panel_is_used_with_the_mouse() {
    let mut lab = Lab::new(build_library_state()).await;
    let shown = lab.state.filtered_cards().len();
    let tag_bar_y = 119.0;
    // Right of the number of fonts.
    lab.click(340.0, tag_bar_y);
    assert!(lab.state.show_filters);
    // A click into the panel does not reach the fonts or close it.
    lab.click(256.0, 154.0);
    assert!(lab.state.show_filters);
    assert!(lab.selected().is_empty());
    // Beside the panel, it only closes it.
    lab.click(1200.0, 200.0);
    assert!(!lab.state.show_filters);
    assert!(lab.selected().is_empty());
    assert_eq!(lab.state.filtered_cards().len(), shown);
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_themes() {
    let mut lab = Lab::new(build_online_state()).await;
    // The numbers from 68 on were already taken when the last six were added.
    for (n, theme) in (62..68).chain(145..).zip(AppPalette::ALL) {
        lab.show(build_state_with_filters());
        lab.send(Message::SetPalette(theme));
        lab.send(Message::ToggleFilterPanel);
        lab.send(Message::ToggleTag("modern".into()));
        let name = theme.label().to_lowercase();
        lab.capture(&format!("{n}_theme_{name}.png"));
    }
    // The contrast at its highest, and in between
    lab.show(build_demo_state());
    lab.send(Message::ToggleSettings);
    lab.send(Message::SetContrast(100));
    lab.capture("68_settings_full_contrast.png");
    lab.show(build_library_state());
    lab.send(Message::SetContrast(50));
    lab.capture("69_library_half_contrast.png");

    // Previews that are the opposite of the window
    lab.show(build_library_state());
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::ToggleCanvasTheme);
    lab.click(THIRD_NAME.0, THIRD_NAME.1);
    lab.send(Message::ActivateCardPreview("local:open-sans".into()));
    lab.capture("70_paper_with_dark_previews.png");
    lab.show(build_library_state());
    lab.send(Message::SetContrast(100));
    lab.send(Message::ToggleCanvasTheme);
    lab.send(Message::ActivateCardPreview("local:open-sans".into()));
    lab.capture("71_full_contrast_with_light_previews.png");

    lab.show(build_library_state());
    lab.send(Message::SetPalette(AppPalette::Daylight));
    lab.send(Message::ToggleSettings);
    lab.capture("72_settings_daylight.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_designs() {
    let mut lab = Lab::new(build_library_state()).await;
    let looks = [
        (
            133,
            Design::Standard,
            AppPalette::Graphite,
            AppPalette::Daylight,
        ),
        (
            138,
            Design::Fluent,
            AppPalette::Obsidian,
            AppPalette::Daylight,
        ),
        (
            153,
            Design::Cupertino,
            AppPalette::Graphite,
            AppPalette::Daylight,
        ),
        (158, Design::Soft, AppPalette::Dusk, AppPalette::Blossom),
        (163, Design::Swiss, AppPalette::Obsidian, AppPalette::Paper),
        (
            168,
            Design::Terminal,
            AppPalette::Obsidian,
            AppPalette::Mint,
        ),
        (
            173,
            Design::Brutalist,
            AppPalette::Graphite,
            AppPalette::Apricot,
        ),
    ];
    for (first, design, dark, light) in looks {
        let name = design.label().to_lowercase();
        let capture = |lab: &mut Lab, n: usize, scene: &str| {
            lab.capture(&format!("{}_{name}_{scene}.png", first + n));
        };
        let show = |lab: &mut Lab, state: AppState, palette| {
            lab.show(state);
            lab.send(Message::SetDesign(design));
            lab.send(Message::SetPalette(palette));
        };
        show(&mut lab, build_library_state(), dark);
        lab.click(THIRD_NAME.0, THIRD_NAME.1);
        capture(&mut lab, 0, "library");
        lab.send(Message::ToggleSettings);
        capture(&mut lab, 1, "settings");
        show(&mut lab, build_library_state(), light);
        lab.send(Message::SetLayout(GridLayout::List));
        capture(&mut lab, 2, "list_light");
        show(&mut lab, build_state_with_filters(), light);
        lab.send(Message::ToggleFilterPanel);
        lab.send(Message::ToggleTag("modern".into()));
        capture(&mut lab, 3, "filters_light");
        show(&mut lab, build_demo_state(), dark);
        lab.send(Message::SelectView(NavView::System));
        open_inspected_overview(&mut lab);
        capture(&mut lab, 4, "overview");
    }
}

/// The overview of Open Sans with everything a look into its file finds.
fn open_inspected_overview(lab: &mut Lab) {
    lab.send(Message::OpenDrawer("system:open-sans".into()));
    let path = fixture_path("OpenSans-VF.ttf");
    let key = path.to_string_lossy();
    let inspection = lab.fonts.inspect_from_path(&key, &path, 0).unwrap();
    let font = lab.state.drawer.as_ref().and_then(|d| d.font()).unwrap();
    lab.send(Message::FontInspected { font, inspection });
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_type_specimen() {
    let mut lab = Lab::new(build_demo_state()).await;
    lab.send(Message::SelectView(NavView::System));
    open_inspected_overview(&mut lab);
    lab.send(Message::SetModalMode(OverviewMode::Waterfall));
    lab.capture("73_waterfall.png");
    lab.send(Message::SelectNamedInstance(1));
    lab.send(Message::ModalTextChanged(
        "A longer text does not fit into the box in the largest sizes".into(),
    ));
    lab.send(Message::SetPreviewAlignment(PreviewAlignment::Center));
    lab.send(Message::ToggleCanvasTheme);
    lab.capture("74_waterfall_centered_on_paper.png");

    // Named instances and the glyph browser
    lab.show(build_demo_state());
    lab.send(Message::SelectView(NavView::System));
    open_inspected_overview(&mut lab);
    lab.send(Message::SelectNamedInstance(3));
    lab.capture("75_named_instances.png");
    lab.move_to(660.0, 700.0);
    lab.scroll(480.0);
    lab.move_to(505.0, 400.0);
    lab.capture("76_glyph_browser.png");
    let groups = lab.state.drawer.as_ref().unwrap().inspection.as_ref();
    let last = groups.unwrap().charset_groups.len() - 1;
    lab.send(Message::SelectCharsetGroup(last));
    lab.send(Message::SetGlyphPage(5));
    lab.send(Message::CopyGlyph('ﬁ'));
    lab.capture("77_glyph_browser_all_mapped.png");

    // The smallest window, in a light theme
    lab.show(build_demo_state());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::SelectView(NavView::System));
    open_inspected_overview(&mut lab);
    lab.send(Message::SetModalMode(OverviewMode::Waterfall));
    lab.capture("78_waterfall_smallest_window.png");
    lab.move_to(450.0, 400.0);
    lab.scroll(850.0);
    lab.capture("79_glyph_browser_smallest_window.png");
}

/// The library with notes about Open Sans, which Google Fonts has in both formats.
fn build_state_with_notes() -> AppState {
    let mut state = build_library_state();
    let mut online = online_family(
        "Open Sans",
        ProviderKind::GoogleFonts,
        LicenseKind::Ofl,
        &["Regular"],
        &[],
    );
    online.is_variable = true;
    online.primary_source.is_variable = true;
    state.online_families = vec![online];
    state.local_families[0].notes = Some(
        "Body text of the Example rebrand. Use the condensed styles for tables only.\n\
         Ask the client before switching to another version."
            .into(),
    );
    state.rebuild_filtered_cards();
    state
}

const NEWSPRINT: ([u8; 4], [u8; 4]) = ([0x2B, 0x2A, 0x27, 255], [0xE4, 0xDC, 0xC8, 255]);
const PALE: ([u8; 4], [u8; 4]) = ([0xFF, 0xD2, 0x3F, 255], [255, 255, 255, 255]);

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_details_and_formats() {
    let mut lab = Lab::new(build_state_with_notes()).await;
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.capture("80_overview_notes_and_formats.png");
    lab.move_to(660.0, 700.0);
    lab.scroll(2000.0);
    lab.capture("94_overview_notes.png");
    lab.scroll(-2000.0);
    lab.send(Message::EditDetails);
    let foundry = "Ascender Corporation";
    lab.send(Message::DetailsTyped(DetailsField::Foundry, foundry.into()));
    lab.capture("81_details_editor.png");
    lab.send(Message::CancelDetails);
    let switch = Rebuild::Switch(FormatPreference::StaticPreferred);
    lab.send(Message::AskRebuild(switch));
    lab.capture("82_format_switch_confirm.png");

    lab.show(build_state_with_notes());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.send(Message::EditDetails);
    lab.capture("83_details_editor_smallest_window.png");

    // Nobody knows much about this font, not even its website.
    let state_with_gaps = || {
        let mut state = build_state_with_notes();
        state.online_families.clear();
        state.local_families[0].foundry = None;
        state.local_families[0].source_url = None;
        state.rebuild_filtered_cards();
        state
    };
    lab.show(state_with_gaps());
    lab.set_window(Size::new(1320.0, 860.0));
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.capture("126_overview_with_missing_details.png");
    lab.show(state_with_gaps());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.capture("127_missing_details_smallest_window.png");

    let state_with_updates = || {
        let mut state = build_state_with_notes();
        state.catalog_status = LoadStatus::Done;
        let updates = [("open-sans", "v44"), ("lato", "v25")];
        state.font_updates = updates
            .map(|(slug, version)| (slug.into(), version.into()))
            .into();
        state
    };
    lab.show(state_with_updates());
    lab.set_window(Size::new(1320.0, 860.0));
    lab.capture("128_library_with_updates.png");
    lab.send(Message::SetLayout(GridLayout::List));
    lab.capture("129_list_with_updates.png");
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.capture("130_overview_with_an_update.png");
    lab.show(state_with_updates());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::SetLayout(GridLayout::ThreeColumns));
    lab.capture("131_updates_smallest_window.png");
    // The one with the narrowest cards
    lab.send(Message::SetDesign(Design::Standard));
    lab.capture("143_updates_smallest_window_standard.png");
    lab.send(Message::SetDesign(Design::Editorial));
    lab.set_window(Size::new(1320.0, 860.0));
    lab.capture("132_updates_in_three_columns.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_preview_colors() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.send(Message::ToggleColorPanel);
    lab.capture("84_color_panel.png");
    lab.send(Message::ChoosePreviewColors(Some(NEWSPRINT)));
    lab.capture("85_color_panel_newsprint.png");
    lab.send(Message::ToggleColorPanel);
    lab.send(Message::ActivateCardPreview("local:open-sans".into()));
    lab.click(THIRD_NAME.0, THIRD_NAME.1);
    lab.capture("86_cards_in_newsprint.png");
    lab.send(Message::CloseCardPreview);
    lab.send(Message::SetLayout(GridLayout::List));
    lab.capture("87_list_in_newsprint.png");

    lab.send(Message::OpenDrawer("local:lato".into()));
    lab.send(Message::ToggleColorPanel);
    lab.capture("88_overview_in_newsprint.png");

    lab.show(build_library_state());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Daylight));
    lab.send(Message::ChoosePreviewColors(Some(PALE)));
    lab.send(Message::ToggleColorPanel);
    lab.capture("89_color_panel_smallest_window.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_compared_styles() {
    let mut lab = Lab::new(build_library_state()).await;
    for slug in ["open-sans", "lato", "source-sans-3"] {
        lab.send(Message::ToggleCompareFont(format!("local:{slug}")));
    }
    lab.send(Message::DismissToast);
    lab.send(Message::OpenCompareModal);
    let change = |slug: &str, change| Message::ChangeCompared {
        card_id: format!("local:{slug}"),
        change,
    };
    lab.send(change("open-sans", CompareChange::Weight(760.0)));
    lab.send(change("lato", CompareChange::LetterSpacing(0.12)));
    lab.send(change("source-sans-3", CompareChange::Size(48.0)));
    lab.capture("90_compare_styles.png");
    lab.send(Message::ChoosePreviewColors(Some(NEWSPRINT)));
    lab.send(Message::SetComparePairingMode(true));
    lab.send(change("open-sans", CompareChange::LetterSpacing(-0.03)));
    lab.send(change("lato", CompareChange::LineHeight(1.9)));
    lab.capture("91_compare_pair_in_newsprint.png");
    lab.send(Message::SetComparePairingMode(false));
    lab.set_window(Size::new(900.0, 600.0));
    lab.capture("92_compare_smallest_window.png");

    lab.show(build_library_state());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::SetPalette(AppPalette::Daylight));
    lab.send(Message::SetIcon(AppIcon::Tile));
    lab.send(Message::ToggleSettings);
    lab.move_to(600.0, 300.0);
    lab.scroll(200.0);
    lab.capture("93_icon_setting_smallest_window.png");
}

/// After a right click at `FIRST_NAME` in `library_lab`: the entry to activate it, and the one that
/// opens the list of collections.
const MENU_ACTIVATE: (f32, f32) = (350.0, 212.0);
const MENU_COLLECTIONS: (f32, f32) = (350.0, 277.0);

#[tokio::test]
async fn a_right_click_opens_a_menu_that_the_mouse_can_use() {
    let mut lab = library_lab().await;
    lab.state.yafa_state.add_to_collection("Client", "lato");
    lab.state.edits.discard(&lab.state.yafa_state);
    let is_open = |lab: &Lab| !lab.state.context_menu_entries().is_empty();
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    assert!(is_open(&lab));
    assert_eq!(lab.selected(), ["jetbrains-mono"]);
    let was_active = lab.state.active_local_count();
    lab.click(MENU_ACTIVATE.0, MENU_ACTIVATE.1);
    assert!(!is_open(&lab));
    assert_ne!(lab.state.active_local_count(), was_active);
    lab.send(Message::UndoPressed);
    assert_eq!(lab.state.active_local_count(), was_active);

    // Pointing at the entry is enough to open the list beside the menu.
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    lab.move_to(MENU_COLLECTIONS.0, MENU_COLLECTIONS.1);
    lab.click(MENU_COLLECTIONS.0 + 208.0, MENU_COLLECTIONS.1 + 37.0);
    let members = &lab.state.yafa_state.collections["Client"];
    assert!(members.contains("jetbrains-mono"), "{members:?}");

    // A click beside the menu only closes it, a right click opens it for another font.
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    lab.click(SECOND_NAME.0, SECOND_NAME.1);
    assert!(!is_open(&lab));
    assert_eq!(lab.selected(), ["jetbrains-mono"]);
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    lab.right_click(SECOND_NAME.0, SECOND_NAME.1);
    assert!(is_open(&lab));
    assert_eq!(lab.selected(), ["lato"]);
    // Not beside the fonts.
    lab.right_click(100.0, 600.0);
    assert!(!is_open(&lab));

    // The wheel closes it as well. Text that is being edited has the same menu.
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    lab.scroll(40.0);
    assert!(!is_open(&lab));
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    lab.right_click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    assert!(is_open(&lab) && lab.state.active_preview.is_some());
}

#[tokio::test]
async fn undo_leaves_text_fields_alone() {
    let mut lab = library_lab().await;
    lab.send(Message::ToggleFavorite("lato".into()));
    let is_favorite = |lab: &Lab| lab.state.yafa_state.favorites.contains("lato");
    let was_favorite = is_favorite(&lab);
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    lab.type_text("Hi");
    lab.send(Message::UndoPressed);
    assert_eq!(is_favorite(&lab), was_favorite);
    assert_eq!(lab.edited_text(), Some("Hi"));

    lab.click(SECOND_NAME.0, SECOND_NAME.1);
    lab.send(Message::UndoPressed);
    assert_ne!(is_favorite(&lab), was_favorite);
}

#[tokio::test]
async fn typing_never_triggers_shortcuts() {
    let mut lab = library_lab().await;
    let question_mark = |lab: &mut Lab| {
        let key = |key: &str| keyboard::Key::Character(key.into());
        lab.press_key(key("/"), key("?"), Modifiers::SHIFT, Some("?"));
    };
    lab.click(FIRST_PREVIEW.0, FIRST_PREVIEW.1);
    let was_active = lab.state.active_local_count();
    lab.type_text("a");
    lab.key(keyboard::Key::Named(key::Named::Space), Some(" "));
    question_mark(&mut lab);
    assert_eq!(lab.edited_text(), Some("a ?"));
    lab.key(keyboard::Key::Named(key::Named::Delete), None);
    assert!(!lab.state.show_shortcuts && lab.state.confirm.is_none());
    assert_eq!(lab.state.active_local_count(), was_active);

    lab.click(SECOND_NAME.0, SECOND_NAME.1);
    question_mark(&mut lab);
    assert!(lab.state.show_shortcuts);
}

/// The button for the settings, in the sidebar.
const SETTINGS_BUTTON: (f32, f32) = (64.0, 827.0);

#[tokio::test]
async fn a_tooltip_shows_its_text_beside_the_button_and_moves_nothing() {
    let mut lab = library_lab().await;
    lab.move_to(SETTINGS_BUTTON.0, SETTINGS_BUTTON.1);
    let (size, before) = lab.screenshot();
    lab.point_at(SETTINGS_BUTTON.0, SETTINGS_BUTTON.1);
    let (_, after) = lab.screenshot();
    let mut bright = 0;
    for (place, (old, new)) in before.chunks(4).zip(after.chunks(4)).enumerate() {
        let (x, y) = (place as u32 % size.width, place as u32 / size.width);
        if old != new {
            assert!(y > 700 && x < 600, "{x} {y}");
            bright += usize::from(new[..3].iter().all(|part| *part > 180));
        }
    }
    assert!(bright > 40, "no text: {bright}");

    lab.press();
    lab.release();
    assert!(lab.state.show_settings);
}

/// The library in several collections: all, some, none, and not even installed.
fn build_state_with_collections() -> AppState {
    let mut state = build_library_state();
    let collections: [(&str, &[&str]); 4] = [
        ("Brand Kit", &["open-sans", "lato"]),
        ("Client Pitch 2027", &["lato", "jetbrains-mono"]),
        ("Drafts", &["source-sans-3"]),
        ("Wishlist", &["satoshi", "clash-display"]),
    ];
    for (name, slugs) in collections {
        for slug in slugs {
            state.yafa_state.add_to_collection(name, slug);
        }
    }
    state.yafa_state.active.clear();
    for slug in ["open-sans", "lato"] {
        state.yafa_state.set_family_active(slug, true);
    }
    state.edits.discard(&state.yafa_state);
    state.rebuild_filtered_cards();
    state
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_the_context_menu() {
    let mut lab = Lab::new(build_state_with_collections()).await;
    lab.right_click(FIRST_NAME.0, FIRST_NAME.1);
    lab.move_to(MENU_ACTIVATE.0, MENU_ACTIVATE.1);
    lab.capture("95_context_menu.png");
    lab.move_to(MENU_COLLECTIONS.0, MENU_COLLECTIONS.1);
    lab.capture("96_context_menu_collections.png");

    lab.send(Message::EscapePressed);
    lab.send(Message::CardPressed("local:jetbrains-mono".into()));
    lab.hold(Modifiers::SHIFT);
    lab.send(Message::CardPressed("local:open-sans".into()));
    lab.hold(Modifiers::empty());
    // Close to the corner, where there is no room below and beside the mouse.
    lab.state.layouts.default = GridLayout::List;
    lab.set_window(Size::new(900.0, 600.0));
    lab.right_click(850.0, 205.0);
    lab.send(Message::ShowMenuCollections);
    lab.capture("97_context_menu_selection_smallest_window.png");

    // Below a note about the online sources.
    lab.show(build_online_state());
    lab.right_click(830.0, 290.0);
    lab.capture("98_context_menu_online.png");

    let mut state = build_demo_state();
    state.local_families.retain(|f| f.slug != "open-sans");
    lab.show(state);
    lab.send(Message::SetPalette(AppPalette::Daylight));
    lab.send(Message::SelectView(NavView::System));
    lab.right_click(THIRD_NAME.0, THIRD_NAME.1 + 30.0);
    lab.capture("99_context_menu_system.png");
    lab.send(Message::CloseContextMenu);
    lab.send(Message::SetPalette(AppPalette::Lavender));
    lab.send(Message::SelectAllCards);
    lab.right_click(THIRD_NAME.0, THIRD_NAME.1 + 30.0);
    lab.capture("151_context_menu_move_to_library.png");
    lab.send(Message::MenuChosen(Box::new(Message::Batch(
        BatchAction::MoveToLibrary,
    ))));
    lab.capture("152_move_to_library_confirm.png");
    lab.send(Message::CancelConfirm);
    let fonts = build_demo_state().system_fonts;
    lab.send(Message::SystemFontsScanned(fonts[3..].to_vec()));
    lab.send(Message::SystemFontsScanned(fonts));
    lab.capture("153_new_system_fonts.png");
    lab.send(Message::DismissToast);

    // More collections than fit.
    let mut state = build_state_with_collections();
    for number in 1..20 {
        let name = format!("Client {number} with a rather long name");
        state.yafa_state.add_to_collection(&name, "lato");
    }
    lab.show(state);
    lab.set_window(Size::new(900.0, 600.0));
    lab.right_click(700.0, 430.0);
    lab.send(Message::ShowMenuCollections);
    lab.capture("100_context_menu_many_collections.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_active_fonts_and_undo() {
    let mut lab = Lab::new(build_state_with_collections()).await;
    lab.send(Message::SelectView(NavView::Active));
    lab.capture("101_active_view.png");
    lab.send(Message::AskDeactivateAll);
    lab.capture("102_deactivate_all_confirm.png");
    lab.send(Message::AcceptConfirm);
    lab.capture("103_deactivated_all_toast.png");
    lab.send(Message::UndoPressed);
    lab.capture("104_undone_toast.png");

    // The button to delete a collection appears under the mouse.
    lab.show(build_state_with_collections());
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::SelectCollection(Some("Drafts".into())));
    lab.move_to(100.0, 420.0);
    lab.capture("105_sidebar_collections_light.png");
    lab.send(Message::AskDeleteCollection("Wishlist".into()));
    lab.capture("176_delete_collection_confirm.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_tooltips_and_shortcuts() {
    let mut lab = Lab::new(build_library_state()).await;
    lab.point_at(SETTINGS_BUTTON.0, SETTINGS_BUTTON.1);
    lab.capture("106_tooltip_sidebar.png");
    lab.point_at(956.0, 74.0);
    lab.capture("107_tooltip_list.png");
    lab.point_at(1291.0, 119.0);
    lab.capture("108_tooltip_at_the_edge.png");
    lab.point_at(1271.0, 165.0);
    lab.capture("109_tooltip_on_a_card.png");

    lab.send(Message::ToggleShortcuts);
    lab.capture("110_shortcuts.png");
    lab.send(Message::EditShortcuts);
    lab.capture("111_shortcut_settings.png");
    let ctrl = |lab: &mut Lab, letter: &str| {
        let key = keyboard::Key::Character(letter.into());
        lab.press_key(key.clone(), key, Modifiers::COMMAND, None);
    };
    lab.send(Message::EditShortcut(ShortcutAction::OpenSettings));
    ctrl(&mut lab, "k");
    lab.send(Message::EditShortcut(ShortcutAction::SelectAll));
    lab.key(keyboard::Key::Named(key::Named::Tab), None);
    lab.capture("112_shortcut_recording.png");
    ctrl(&mut lab, "f");
    lab.capture("113_shortcut_conflict.png");
    lab.send(Message::ResolveShortcutConflict { swap: false });
    lab.send(Message::SetPalette(AppPalette::Paper));
    lab.send(Message::ResetAllShortcuts);
    lab.move_to(660.0, 500.0);
    lab.scroll(2000.0);
    lab.capture("114_shortcut_reset_paper.png");
    lab.send(Message::ToggleSettings);
    // The new shortcut is in the tooltip at once.
    lab.point_at(SETTINGS_BUTTON.0, SETTINGS_BUTTON.1);
    lab.capture("115_tooltip_changed_shortcut.png");

    lab.show(build_library_state());
    lab.set_window(Size::new(900.0, 600.0));
    lab.send(Message::ToggleShortcuts);
    lab.capture("116_shortcuts_smallest_window.png");
    lab.send(Message::EditShortcuts);
    lab.capture("117_shortcut_settings_smallest_window.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_layouts_and_settings_tooltips() {
    let mut lab = Lab::new(build_online_state()).await;
    lab.send(Message::SetSortOrder(SortOrder::Popular));
    lab.send(Message::ToggleList);
    lab.capture("118_least_popular_list.png");
    lab.send(Message::SelectView(NavView::MyLibrary));
    lab.capture("119_library_keeps_its_columns.png");
    lab.send(Message::ToggleSettings);
    lab.point_at(950.0, 362.0);
    lab.capture("121_tooltip_contrast.png");
    lab.send(Message::ShowSettingsPage(SettingsPage::Views));
    lab.send(Message::SetStartView(StartView::Favorites));
    lab.send(Message::SetDefaultLayout(GridLayout::ThreeColumns));
    lab.point_at(838.0, 311.0);
    lab.capture("120_tooltip_default_layout.png");
    lab.point_at(350.0, 312.0);
    lab.capture("122_tooltip_settings_page.png");

    let mut lab = Lab::new(build_library_state()).await;
    lab.send(Message::OpenDrawer("local:open-sans".into()));
    lab.point_at(697.0, 181.0);
    lab.capture("123_tooltip_in_the_overview.png");
}

/// The pictures in `docs/images`. After a change of the interface, copy them there from
/// `target/ui-snapshots`.
#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn pictures_for_the_readme() {
    const SCALE: f32 = 1.5;
    let window = |lab: &mut Lab, height: f32| {
        lab.set_window(Size::new(1200.0, height));
        lab.set_scale(SCALE);
    };
    let library = || {
        let mut state = build_state_with_collections();
        state.yafa_state.set_favorite("lato", true);
        state.edits.discard(&state.yafa_state);
        // The preview files are the only ones that really exist.
        state.local_files_by_family.clear();
        for family in &mut state.local_families {
            let (foundry, class) = match family.slug.as_str() {
                "lato" => ("Łukasz Dziedzic", "sans-serif"),
                "source-sans-3" => ("Adobe", "sans-serif"),
                _ => continue,
            };
            family.foundry = Some(foundry.into());
            family.tags = BTreeSet::from([class.into()]);
        }
        state.rebuild_filtered_cards();
        state
    };
    let mut lab = Lab::new(library()).await;
    lab.send(Message::FontSizeChanged(76.0));
    window(&mut lab, 700.0);
    lab.capture("readme_library.png");

    lab.send(Message::OpenDrawer("local:open-sans".into()));
    let path = fixture_path("OpenSans-VF.ttf");
    let key = path.to_string_lossy();
    let inspection = lab.fonts.inspect_from_path(&key, &path, 0).unwrap();
    let font = lab.state.drawer.as_ref().and_then(|d| d.font()).unwrap();
    lab.send(Message::FontInspected { font, inspection });
    lab.send(Message::SelectNamedInstance(3));
    lab.send(Message::ModalTextChanged("Handgloves & Kerning".into()));
    window(&mut lab, 860.0);
    lab.capture("readme_overview.png");

    lab.show(library());
    for slug in ["open-sans", "lato"] {
        lab.send(Message::ToggleCompareFont(format!("local:{slug}")));
    }
    lab.send(Message::DismissToast);
    lab.send(Message::OpenCompareModal);
    lab.send(Message::ChangeCompared {
        card_id: "local:open-sans".into(),
        change: CompareChange::Weight(760.0),
    });
    lab.send(Message::ChoosePreviewColors(Some(NEWSPRINT)));
    lab.send(Message::SetComparePairingMode(true));
    window(&mut lab, 760.0);
    lab.capture("readme_compare.png");

    let mut state = build_state_with_filters();
    state.provider_failures.clear();
    state.installs.clear();
    lab.show(state);
    lab.send(Message::ToggleTag("geometric".into()));
    lab.send(Message::ToggleFilterPanel);
    window(&mut lab, 760.0);
    lab.capture("readme_filters.png");

    lab.show(library());
    lab.send(Message::SetDesign(Design::Cupertino));
    lab.send(Message::SetPalette(AppPalette::Sky));
    lab.send(Message::ToggleSettings);
    window(&mut lab, 760.0);
    lab.capture("readme_themes.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_duplicates_and_links() {
    let mut state = build_online_state();
    state.system_fonts_status = LoadStatus::Done;
    let mut lab = Lab::new(state).await;
    let double = |slug: &str, name: &str, kind, styles: &[&str], fix| Double {
        slug: slug.into(),
        name: name.into(),
        kind,
        styles: styles.iter().map(|line| line.to_string()).collect(),
        fix,
    };
    let statics = ["Regular", "Italic", "Bold"].map(|style| format!("OpenSans-{style}.ttf"));
    let found = vec![
        double(
            "lato",
            "Lato",
            DoubleKind::OtherVersionInSystem,
            &["Regular: version 2.015 in My Library, version 1.104 in System"],
            Fix::KeepLibrary,
        ),
        double(
            "jetbrains-mono",
            "JetBrains Mono",
            DoubleKind::SameInSystem,
            &[
                "Regular: version 2.304 in both",
                "Bold: version 2.304 in both",
            ],
            Fix::KeepLibrary,
        ),
        double(
            "open-sans",
            "Open Sans",
            DoubleKind::BothFormats,
            &["OpenSans-VF.ttf includes 3 static files"],
            Fix::TurnOff(statics.into()),
        ),
        double(
            "solo",
            "Solo",
            DoubleKind::TwiceInSystem,
            &["Regular: Solo.ttf (version 1.0), Solo-2.ttf (version 1.1)"],
            Fix::ByHand,
        ),
    ];
    lab.send(Message::ToggleSettings);
    lab.send(Message::ShowSettingsPage(SettingsPage::Storage));
    lab.capture("160_storage_settings.png");
    lab.send(Message::FindDoubles);
    lab.send(Message::DoublesFound(found.clone()));
    lab.capture("161_duplicates.png");
    lab.send(Message::ResolveDouble(Box::new(found[0].clone())));
    lab.capture("173_resolve_in_system.png");
    lab.send(Message::CancelConfirm);
    lab.send(Message::ShowDouble(Box::new(found[2].clone())));
    lab.capture("174_duplicate_in_overview.png");
    lab.send(Message::ResolveDouble(Box::new(found[2].clone())));
    lab.capture("175_resolve_in_library.png");
    lab.send(Message::CancelConfirm);
    assert!(lab.state.doubles.is_none() && !lab.state.show_settings);
    lab.state.local_families.iter_mut().for_each(|family| {
        family.source = Some("system".into());
    });
    lab.state.catalog_status = LoadStatus::Done;
    lab.set_window(Size::new(900.0, 600.0));
    lab.capture("162_font_without_a_source.png");
    lab.send(Message::OpenLinkPicker);
    lab.send(Message::LinkQueryTyped("c".into()));
    lab.capture("163_link_picker.png");
}

#[tokio::test]
#[ignore = "opt-in headless UI snapshot generator"]
async fn snapshots_of_importing_from_links() {
    let mut lab = Lab::new(build_online_state()).await;
    lab.set_window(Size::new(900.0, 600.0));
    let link = "https://github.com/nicoverbruggen/readerly";
    let look = |lab: &mut Lab, result| {
        lab.send(Message::LinkTyped(link.into()));
        lab.send(Message::FindLinkedFonts);
        let link = link.into();
        lab.send(Message::LinkedFontsFound { link, result });
    };
    lab.send(Message::OpenLinkImport);
    lab.capture("177_link_import.png");
    look(&mut lab, Err("GitHub can't be reached".into()));
    lab.capture("178_link_import_problem.png");
    let names = ["Readerly.zip", "KF_Readerly.zip", "Readerly_Web.zip"];
    let found = names.map(|name| LinkedFonts {
        name: name.into(),
        files: vec![(String::new(), format!("https://example.com/{name}"))],
        licenses: Vec::new(),
        is_folder: false,
        size: Some(1_300_000),
        page: link.into(),
    });
    look(&mut lab, Ok(found.to_vec()));
    lab.capture("179_link_import_choices.png");
    let id = found[0].id().to_string();
    lab.send(Message::DownloadLinked(Box::new(found[0].clone())));
    let progress = DownloadProgress {
        received: 650_000,
        total: Some(1_300_000),
        ..Default::default()
    };
    lab.send(Message::LinkedProgress { id, progress });
    lab.capture("180_link_download.png");
}
