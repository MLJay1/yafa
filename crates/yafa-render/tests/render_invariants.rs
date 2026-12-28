use std::path::PathBuf;
use std::sync::Arc;

use yafa_render::{FontRenderer, RenderRequest, SpecimenCache};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn static_ttf_and_otf_render_without_clipping_or_notdef() {
    let renderer = FontRenderer::default();

    let ttf_req = RenderRequest::new("lato", "Hamburg AV To Café €", 42.0);
    let ttf = renderer
        .render_from_path(&fixture_path("Lato-Regular.ttf"), &ttf_req)
        .expect("render static ttf");
    assert!(ttf.width > 0 && ttf.height > 0);
    assert!(ttf.ink_sum > 0);
    assert!(!ttf.clipped, "static ttf clipped");
    assert!(!ttf.has_notdef, "static ttf emitted .notdef");

    let otf_req = RenderRequest::new("source-sans", "Hamburg AV To Café €", 42.0);
    let otf = renderer
        .render_from_path(&fixture_path("SourceSans3-Regular.otf"), &otf_req)
        .expect("render static otf (CFF)");
    assert!(otf.width > 0 && otf.height > 0);
    assert!(otf.ink_sum > 0);
    assert!(!otf.clipped, "static otf clipped");
    assert!(!otf.has_notdef, "static otf emitted .notdef");
}

#[test]
fn variable_weight_increases_ink_density_and_width_increases_advance() {
    let renderer = FontRenderer::default();
    let path = fixture_path("OpenSans-VF.ttf");

    let light = renderer
        .render_from_path(
            &path,
            &RenderRequest::new("opensans-vf", "Hamburgefonstiv", 48.0)
                .with_variations(vec![("wght".into(), 300.0), ("wdth".into(), 100.0)]),
        )
        .unwrap();
    let regular = renderer
        .render_from_path(
            &path,
            &RenderRequest::new("opensans-vf", "Hamburgefonstiv", 48.0)
                .with_variations(vec![("wght".into(), 500.0), ("wdth".into(), 100.0)]),
        )
        .unwrap();
    let bold = renderer
        .render_from_path(
            &path,
            &RenderRequest::new("opensans-vf", "Hamburgefonstiv", 48.0)
                .with_variations(vec![("wght".into(), 800.0), ("wdth".into(), 100.0)]),
        )
        .unwrap();

    assert!(!light.clipped && !regular.clipped && !bold.clipped);
    assert!(
        light.ink_sum < regular.ink_sum && regular.ink_sum < bold.ink_sum,
        "expected monotonic ink density: light={} regular={} bold={}",
        light.ink_sum,
        regular.ink_sum,
        bold.ink_sum
    );

    let narrow = renderer
        .render_from_path(
            &path,
            &RenderRequest::new("opensans-vf", "Hamburgefonstiv", 48.0)
                .with_variations(vec![("wght".into(), 400.0), ("wdth".into(), 75.0)]),
        )
        .unwrap();
    let wide = renderer
        .render_from_path(
            &path,
            &RenderRequest::new("opensans-vf", "Hamburgefonstiv", 48.0)
                .with_variations(vec![("wght".into(), 400.0), ("wdth".into(), 100.0)]),
        )
        .unwrap();

    assert!(
        narrow.advance_width_px < wide.advance_width_px,
        "expected wdth=75 advance ({}) < wdth=100 advance ({})",
        narrow.advance_width_px,
        wide.advance_width_px
    );
}

#[test]
fn kerning_narrows_advance_width_for_av_and_to() {
    let renderer = FontRenderer::default();
    let path = fixture_path("Lato-Regular.ttf");

    let a = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "A", 48.0))
        .unwrap();
    let v = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "V", 48.0))
        .unwrap();
    let av = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "AV", 48.0))
        .unwrap();
    assert!(
        av.advance_width_px < a.advance_width_px + v.advance_width_px,
        "expected kerned AV ({}) < A ({}) + V ({})",
        av.advance_width_px,
        a.advance_width_px,
        v.advance_width_px
    );

    let t = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "T", 48.0))
        .unwrap();
    let o = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "o", 48.0))
        .unwrap();
    let to = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "To", 48.0))
        .unwrap();
    assert!(
        to.advance_width_px < t.advance_width_px + o.advance_width_px,
        "expected kerned To ({}) < T ({}) + o ({})",
        to.advance_width_px,
        t.advance_width_px,
        o.advance_width_px
    );
}

#[test]
fn coding_ligatures_merge_glyphs_and_diacritics_render_cleanly() {
    let renderer = FontRenderer::default();
    let path = fixture_path("JetBrainsMono-Regular.ttf");

    let arrow = renderer
        .render_from_path(&path, &RenderRequest::new("jbmono", "->", 36.0))
        .unwrap();
    assert!(
        arrow.glyph_ids.len() < 2 || arrow.glyph_ids.iter().any(|&id| id != 0),
        "expected arrow glyphs to shape cleanly"
    );
    assert!(!arrow.has_notdef);
    assert!(arrow.ink_sum > 0);
    assert!(!arrow.clipped);

    let neq = renderer
        .render_from_path(&path, &RenderRequest::new("jbmono", "!==", 36.0))
        .unwrap();
    assert!(!neq.has_notdef);
    assert!(neq.ink_sum > 0);
    assert!(!neq.clipped);

    let uni = renderer
        .render_from_path(&path, &RenderRequest::new("jbmono", "Café € äöü", 36.0))
        .unwrap();
    assert!(!uni.has_notdef, "diacritics or euro emitted .notdef");
    assert!(uni.ink_sum > 0);
    assert!(!uni.clipped);
}

#[test]
fn pixel_hash_is_deterministic_and_lru_cache_evicts() {
    let renderer = FontRenderer::default();
    let path = fixture_path("Lato-Regular.ttf");
    let req = RenderRequest::new("lato", "Deterministic", 36.0);

    let first = renderer.render_from_path(&path, &req).unwrap();
    let second = renderer.render_from_path(&path, &req).unwrap();
    assert_eq!(first.content_hash, second.content_hash);
    assert!(Arc::ptr_eq(&first, &second), "expected LRU cache hit");

    // Verify bounded eviction directly.
    let single_size = first.byte_size();
    let mut cache = SpecimenCache::new(single_size + 16);
    let k1 = req.cache_key();
    let k2 = RenderRequest::new("lato", "Other", 36.0).cache_key();
    cache.insert(k1.clone(), Arc::clone(&first));
    assert_eq!(cache.len(), 1);
    cache.insert(k2.clone(), Arc::clone(&first));
    assert_eq!(cache.len(), 1);
    assert!(cache.get(&k1).is_none());
    assert!(cache.get(&k2).is_some());
}

fn minimal_uppercase_only_ttf() -> Vec<u8> {
    // Two glyphs: 0 (.notdef) and 1 ('A'), with a simple square contour and cmap mapping only 'A' (0x41).
    let mut head = vec![0u8; 54];
    head[0..2].copy_from_slice(&1u16.to_be_bytes()); // majorVersion
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magic
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[36..38].copy_from_slice(&0i16.to_be_bytes()); // xMin
    head[38..40].copy_from_slice(&0i16.to_be_bytes()); // yMin
    head[40..42].copy_from_slice(&600i16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&700i16.to_be_bytes()); // yMax
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // indexToLocFormat = long (u32)

    let mut hhea = vec![0u8; 36];
    hhea[0..2].copy_from_slice(&1u16.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes()); // ascender
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes()); // descender
    hhea[10..12].copy_from_slice(&600u16.to_be_bytes()); // advanceWidthMax
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes()); // numberOfHMetrics

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&2u16.to_be_bytes()); // numGlyphs = 2
    maxp[6..8].copy_from_slice(&4u16.to_be_bytes()); // maxPoints
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes()); // maxContours

    // hmtx: 2 glyphs, each (advanceWidth=600, lsb=50).
    let mut hmtx = Vec::new();
    for _ in 0..2 {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&50i16.to_be_bytes());
    }

    // Simple 4-point square glyph: (50,0) -> (550,0) -> (550,700) -> (50,700).
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours
    glyph.extend_from_slice(&50i16.to_be_bytes()); // xMin
    glyph.extend_from_slice(&0i16.to_be_bytes()); // yMin
    glyph.extend_from_slice(&550i16.to_be_bytes()); // xMax
    glyph.extend_from_slice(&700i16.to_be_bytes()); // yMax
    glyph.extend_from_slice(&3u16.to_be_bytes()); // endPtsOfContours[0]
    glyph.extend_from_slice(&0u16.to_be_bytes()); // instructionLength
    // Flags: 4 on-curve points using 16-bit deltas (0x01).
    glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    // X deltas: +50, +500, 0, -500
    for dx in [50i16, 500, 0, -500] {
        glyph.extend_from_slice(&dx.to_be_bytes());
    }
    // Y deltas: 0, 0, +700, 0
    for dy in [0i16, 0, 700, 0] {
        glyph.extend_from_slice(&dy.to_be_bytes());
    }
    while glyph.len() % 4 != 0 {
        glyph.push(0);
    }

    let mut glyf = Vec::new();
    let g0_off = 0u32;
    glyf.extend_from_slice(&glyph);
    let g1_off = glyf.len() as u32;
    glyf.extend_from_slice(&glyph);
    let g_end = glyf.len() as u32;

    let mut loca = Vec::new();
    for off in [g0_off, g1_off, g_end] {
        loca.extend_from_slice(&off.to_be_bytes());
    }

    // cmap format 4 mapping ONLY 0x0041 ('A') -> glyph 1 (and sentinel 0xFFFF).
    let mut fmt4 = Vec::new();
    let seg_count = 2u16;
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // format
    fmt4.extend_from_slice(&32u16.to_be_bytes()); // length
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // language
    fmt4.extend_from_slice(&(seg_count * 2).to_be_bytes()); // segCountX2
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // searchRange
    fmt4.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // endCode[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[1]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes()); // startCode[0]
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[1]
    fmt4.extend_from_slice(&((-0x0040i16) as u16).to_be_bytes()); // idDelta[0]: 0x41 + (-0x40) = 1
    fmt4.extend_from_slice(&1u16.to_be_bytes()); // idDelta[1]: 0xFFFF + 1 = 0
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]

    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes()); // version
    cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
    cmap.extend_from_slice(&3u16.to_be_bytes()); // platformID (Windows)
    cmap.extend_from_slice(&1u16.to_be_bytes()); // encodingID (Unicode BMP)
    cmap.extend_from_slice(&12u32.to_be_bytes()); // offset
    cmap.extend_from_slice(&fmt4);

    let tables: [([u8; 4], Vec<u8>); 7] = [
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    for v in [tables.len() as u16, 64, 2, 48] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = (12 + 16 * tables.len()) as u32;
    let mut payloads = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&offset.to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let padded = (data.len() + 3) & !3;
        payloads.push((data, padded));
        offset += padded as u32;
    }
    for (data, padded) in payloads {
        out.extend_from_slice(data);
        out.resize(out.len() + (padded - data.len()), 0);
    }
    out
}

#[test]
fn unicase_fallback_maps_lowercase_on_all_caps_fonts_without_notdef() {
    let bytes = minimal_uppercase_only_ttf();
    let req = RenderRequest::new("caps-only", "Aa", 36.0);
    let rendered = yafa_render::render_specimen_bytes(&bytes, &req).expect("render uppercase font");
    assert!(!rendered.has_notdef, "lowercase 'a' should fold to 'A'");
    assert_eq!(rendered.glyph_ids, vec![1, 1]);
    assert!(rendered.ink_sum > 0);
}

#[test]
fn inspect_font_extracts_axes_features_and_charset_and_feature_toggle_changes_shaping() {
    let renderer = FontRenderer::default();
    let jb_path = fixture_path("JetBrainsMono-Regular.ttf");

    let insp = renderer
        .inspect_from_path("jbmono", &jb_path, 0)
        .expect("inspect JetBrainsMono");
    assert!(insp.glyph_count > 100);
    assert!(
        insp.charset_groups
            .iter()
            .any(|g| g.label == "Uppercase" && g.sample.contains('A'))
    );
    assert!(
        !insp.features.is_empty(),
        "expected user-facing OpenType features in JetBrainsMono"
    );

    // Toggling `calt` off vs on changes shaped glyphs for programming ligatures like `->`.
    let with_calt = renderer
        .render_from_path(
            &jb_path,
            &RenderRequest::new("jbmono", "->", 36.0)
                .with_features(vec![("calt".into(), true), ("liga".into(), true)]),
        )
        .unwrap();
    let without_calt = renderer
        .render_from_path(
            &jb_path,
            &RenderRequest::new("jbmono", "->", 36.0)
                .with_features(vec![("calt".into(), false), ("liga".into(), false)]),
        )
        .unwrap();
    assert_ne!(
        with_calt.glyph_ids, without_calt.glyph_ids,
        "disabling calt/liga should alter ligature glyph IDs"
    );

    // Inspecting a variable font discovers its variation axes directly from fvar.
    let vf_path = fixture_path("OpenSans-VF.ttf");
    let vf_insp = renderer
        .inspect_from_path("opensans-vf", &vf_path, 0)
        .expect("inspect OpenSans-VF");
    assert!(vf_insp.axes.iter().any(|a| a.tag == "wght"));
}

#[test]
fn small_axis_steps_are_different_images() {
    let key = |value: f32| {
        RenderRequest::new("casual", "Abc", 36.0)
            .with_variations(vec![("CASL".into(), value)])
            .cache_key()
    };
    assert_ne!(key(0.51), key(0.52));
    assert_eq!(key(0.51), key(0.51));
}

#[test]
fn letter_spacing_adjusts_advance_width_and_canvas_width() {
    let renderer = FontRenderer::default();
    let path = fixture_path("Lato-Regular.ttf");

    let base_req = RenderRequest::new("lato", "Hamburgefonstiv", 40.0);
    let tight_req = base_req.clone().with_letter_spacing(-0.06);
    let wide_req = base_req.clone().with_letter_spacing(0.18);

    assert_ne!(base_req.cache_key(), tight_req.cache_key());
    assert_ne!(base_req.cache_key(), wide_req.cache_key());

    let tight = renderer.render_from_path(&path, &tight_req).unwrap();
    let base = renderer.render_from_path(&path, &base_req).unwrap();
    let wide = renderer.render_from_path(&path, &wide_req).unwrap();

    assert!(!tight.clipped && !base.clipped && !wide.clipped);
    assert!(tight.ink_sum > 0 && base.ink_sum > 0 && wide.ink_sum > 0);
    assert!(
        tight.advance_width_px < base.advance_width_px
            && base.advance_width_px < wide.advance_width_px,
        "expected tight ({}) < base ({}) < wide ({})",
        tight.advance_width_px,
        base.advance_width_px,
        wide.advance_width_px
    );
    assert!(
        wide.width > base.width,
        "expected positive tracking width ({}) > base width ({})",
        wide.width,
        base.width
    );
}

#[test]
fn multiline_newlines_and_paragraph_wrapping_scale_height_with_line_height() {
    let renderer = FontRenderer::default();
    let path = fixture_path("Lato-Regular.ttf");

    let single = renderer
        .render_from_path(&path, &RenderRequest::new("lato", "Hello World", 32.0))
        .unwrap();

    let explicit_compact_req =
        RenderRequest::new("lato", "Hello\nWorld\nThird", 32.0).with_line_height(1.1);
    let explicit_airy_req =
        RenderRequest::new("lato", "Hello\nWorld\nThird", 32.0).with_line_height(2.0);
    assert_ne!(
        explicit_compact_req.cache_key(),
        explicit_airy_req.cache_key()
    );

    let explicit_compact = renderer
        .render_from_path(&path, &explicit_compact_req)
        .unwrap();
    let explicit_airy = renderer
        .render_from_path(&path, &explicit_airy_req)
        .unwrap();

    assert!(!explicit_compact.clipped && !explicit_airy.clipped);
    assert!(!explicit_compact.has_notdef && !explicit_airy.has_notdef);
    assert!(explicit_compact.ink_sum > 0 && explicit_airy.ink_sum > 0);
    assert!(
        explicit_compact.height > single.height,
        "expected 3-line height ({}) > single-line height ({})",
        explicit_compact.height,
        single.height
    );
    assert!(
        explicit_airy.height > explicit_compact.height,
        "expected line_height=2.0 ({}) > line_height=1.1 ({})",
        explicit_airy.height,
        explicit_compact.height
    );

    let paragraph = "Sphinx of black quartz judge my vow while testing multi-line wrapping";
    let unwrapped = renderer
        .render_from_path(&path, &RenderRequest::new("lato", paragraph, 28.0))
        .unwrap();
    let wrapped_req = RenderRequest::new("lato", paragraph, 28.0)
        .with_wrap_width(Some(260))
        .with_line_height(1.35);
    let wrapped_tall_req = wrapped_req.clone().with_line_height(2.1);

    assert_ne!(
        RenderRequest::new("lato", paragraph, 28.0).cache_key(),
        wrapped_req.cache_key()
    );

    let wrapped = renderer.render_from_path(&path, &wrapped_req).unwrap();
    let wrapped_tall = renderer.render_from_path(&path, &wrapped_tall_req).unwrap();

    assert!(!wrapped.clipped && !wrapped_tall.clipped);
    assert!(!wrapped.has_notdef && !wrapped_tall.has_notdef);
    assert!(wrapped.ink_sum > 0 && wrapped_tall.ink_sum > 0);
    assert!(
        wrapped.width < unwrapped.width,
        "expected wrapped width ({}) < unwrapped width ({})",
        wrapped.width,
        unwrapped.width
    );
    assert!(
        wrapped.height > unwrapped.height,
        "expected wrapped height ({}) > unwrapped height ({})",
        wrapped.height,
        unwrapped.height
    );
    assert!(
        wrapped_tall.height > wrapped.height,
        "expected taller wrapped line_height ({}) > default wrapped ({})",
        wrapped_tall.height,
        wrapped.height
    );
}

#[test]
fn check_text_coverage_partitions_supported_and_missing_chars() {
    let renderer = FontRenderer::default();
    let path = fixture_path("Lato-Regular.ttf");

    let latin = renderer
        .check_coverage_from_path("lato", &path, 0, "Hello World 123!")
        .expect("check Latin coverage");
    assert!(latin.is_complete());
    assert!(latin.missing.is_empty());
    // Deduplicates and skips whitespace while preserving first-seen order.
    assert_eq!(
        latin.supported,
        vec!['H', 'e', 'l', 'o', 'W', 'r', 'd', '1', '2', '3', '!']
    );

    let mixed = renderer
        .check_coverage_from_path("lato", &path, 0, "Hi 你好 🚀 Hi")
        .expect("check mixed coverage");
    assert!(!mixed.is_complete());
    assert_eq!(mixed.supported, vec!['H', 'i']);
    assert_eq!(mixed.missing, vec!['你', '好', '🚀']);

    // Direct byte-slice helper agrees with FontRenderer method.
    let bytes = std::fs::read(&path).unwrap();
    let direct = yafa_render::check_text_coverage(&bytes, 0, "Hi 你好 🚀 Hi").unwrap();
    assert_eq!(direct, mixed);
}

#[test]
fn caret_stops_follow_the_letters() {
    let path = fixture_path("JetBrainsMono-Regular.ttf");
    let renderer = FontRenderer::default();
    let render = |text: &str| {
        let request = RenderRequest::new("mono", text, 40.0).with_padding(6);
        renderer.render_from_path(&path, &request).unwrap()
    };

    // One stop per gap, evenly spaced in a monospaced font and inside the image.
    let spec = render("aéb");
    assert_eq!(spec.caret_stops.len(), 4);
    let widths: Vec<f32> = spec.caret_stops.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(widths.iter().all(|w| (w - 24.0).abs() < 0.1), "{widths:?}");
    assert!(spec.caret_stops[0] >= 6.0 && *spec.caret_stops.last().unwrap() <= spec.width as f32);

    // The parts of a ligature can be reached separately.
    let spec = render("a->b");
    assert_eq!(spec.caret_stops.len(), 5);
    assert!(spec.caret_stops.windows(2).all(|w| w[1] > w[0]));

    assert_eq!(render("").caret_stops.len(), 1);
    assert!(render("a\nb").caret_stops.is_empty());
}

#[test]
fn text_without_spaces_is_wrapped_too() {
    let path = fixture_path("Lato-Regular.ttf");
    let renderer = FontRenderer::default();
    let render = |text: &str, wrap_width: Option<u32>| {
        let request = RenderRequest::new("lato", text, 28.0)
            .with_padding(10)
            .with_wrap_width(wrap_width);
        renderer.render_from_path(&path, &request).unwrap()
    };
    let one_line = render("x", None).height;
    let two_lines = render("x\nx", None).height;

    for text in [
        "Donaudampfschifffahrtsgesellschaftskapitänsmütze",
        "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。",
        "Kurz Donaudampfschifffahrtsgesellschaftskapitän kurz",
    ] {
        let wrapped = render(text, Some(200));
        assert!(wrapped.height > two_lines, "{text}");
        assert!(wrapped.advance_width_px <= 180.0, "{text}");
        assert!(!wrapped.clipped, "{text}");
        // Nothing is lost but the spaces at the end of lines.
        let letters = text.chars().filter(|c| *c != ' ').count();
        let whole = render(text, None).glyph_ids.len();
        let lost = text.chars().count() - letters;
        assert!(
            wrapped.glyph_ids.len() + lost >= whole.min(letters),
            "{text}"
        );
    }

    // A line may end after a hyphen, and a letter wider than the line still gets one.
    let hyphens = render("eins-zwei-drei-vier", Some(200));
    assert!(hyphens.height > one_line && hyphens.advance_width_px <= 180.0);
    assert_eq!(render("WWW", Some(21)).glyph_ids.len(), 3);
    assert!(render("WWW", Some(21)).height > two_lines);
}

#[test]
fn a_sharper_image_has_the_same_layout() {
    let path = fixture_path("Lato-Regular.ttf");
    let renderer = FontRenderer::default();
    let request = RenderRequest::new("lato", "Sphinx of black quartz, judge my vow", 24.0)
        .with_padding(10)
        .with_wrap_width(Some(220));
    let normal = renderer.render_from_path(&path, &request).unwrap();
    let sharp = renderer
        .render_from_path(&path, &request.clone().scaled(2.0))
        .unwrap();

    assert_eq!(sharp.glyph_ids, normal.glyph_ids);
    assert!(sharp.width.abs_diff(normal.width * 2) <= 2);
    assert!(sharp.height.abs_diff(normal.height * 2) <= 2);
    assert_eq!(request.clone().scaled(1.0), request);
}

#[test]
fn inspection_lists_named_instances_and_all_mapped_characters() {
    let renderer = FontRenderer::default();
    let path = fixture_path("OpenSans-VF.ttf");
    let insp = renderer.inspect_from_path("opensans", &path, 0).unwrap();

    let bold = insp
        .named_instances
        .iter()
        .find(|instance| instance.name == "Bold")
        .expect("Open Sans has a named instance for bold");
    let tags: Vec<_> = insp.axes.iter().map(|axis| axis.tag.clone()).collect();
    let named: Vec<_> = bold
        .coordinates
        .iter()
        .map(|(tag, _)| tag.clone())
        .collect();
    assert_eq!(named, tags);
    assert!(bold.coordinates.contains(&("wght".into(), 700.0)));

    // Every other group is a part of the last one.
    let (all, others) = insp.charset_groups.split_last().unwrap();
    assert_eq!(all.label, "All Mapped");
    for group in others {
        assert!(group.sample.chars().all(|c| all.sample.contains(c)));
    }
    assert!(all.sample.chars().count() > 500);
    assert!(!all.sample.contains(char::is_whitespace));

    // A font without axes has no instances.
    let path = fixture_path("Lato-Regular.ttf");
    let insp = renderer.inspect_from_path("lato", &path, 0).unwrap();
    assert!(insp.named_instances.is_empty());
}
