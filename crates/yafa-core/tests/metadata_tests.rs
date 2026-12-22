mod common;

use common::{TestFontSpec, build_test_font, build_test_ttc};
use yafa_core::{FontFormat, FontStyle, YafaError, parse_font_bytes};

#[test]
fn parses_static_ttf_metadata() {
    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Clash Display")
            .with_subfamily("Semibold")
            .with_weight(600)
            .with_style(FontStyle::Normal)
            .with_format(FontFormat::Ttf)
            .with_designer("Indian Type Foundry")
            .with_license("SIL Open Font License 1.1"),
    );

    let faces = parse_font_bytes(&bytes).expect("parse static ttf");
    assert_eq!(faces.len(), 1);
    let m = &faces[0];
    assert_eq!(m.family_name, "Clash Display");
    assert_eq!(m.subfamily_name, "Semibold");
    assert_eq!(m.family_slug(), "clash-display");
    assert_eq!(m.format, FontFormat::Ttf);
    assert!(!m.is_variable);
    assert!(m.axes.is_empty());
    assert_eq!(m.weight, 600);
    assert_eq!(m.style, FontStyle::Normal);
    assert_eq!(m.designer.as_deref(), Some("Indian Type Foundry"));
    assert_eq!(m.face_index, 0);
}

#[test]
fn parses_static_otf_metadata() {
    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Syne")
            .with_subfamily("Bold Italic")
            .with_weight(700)
            .with_style(FontStyle::Italic)
            .with_format(FontFormat::Otf),
    );

    let faces = parse_font_bytes(&bytes).expect("parse static otf");
    assert_eq!(faces.len(), 1);
    let m = &faces[0];
    assert_eq!(m.format, FontFormat::Otf);
    assert_eq!(m.weight, 700);
    assert_eq!(m.style, FontStyle::Italic);
}

#[test]
fn prefers_typographic_name_ids_16_and_17() {
    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Satoshi Thin")
            .with_subfamily("Regular")
            .with_typographic("Satoshi", "Thin"),
    );

    let faces = parse_font_bytes(&bytes).expect("parse typographic names");
    assert_eq!(faces[0].family_name, "Satoshi");
    assert_eq!(faces[0].subfamily_name, "Thin");
    assert_eq!(faces[0].family_slug(), "satoshi");
}

#[test]
fn falls_back_to_name_ids_1_and_2() {
    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Fallback Sans")
            .with_subfamily("Medium"),
    );

    let faces = parse_font_bytes(&bytes).expect("parse fallback names");
    assert_eq!(faces[0].family_name, "Fallback Sans");
    assert_eq!(faces[0].subfamily_name, "Medium");
}

#[test]
fn parses_variable_font_axes() {
    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Inter")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf)
            .with_axis(b"wght", "Weight", 100.0, 400.0, 900.0)
            .with_axis(b"wdth", "Width", 75.0, 100.0, 125.0),
    );

    let faces = parse_font_bytes(&bytes).expect("parse variable font");
    assert_eq!(faces.len(), 1);
    let m = &faces[0];
    assert!(m.is_variable);
    assert_eq!(m.axes.len(), 2);

    assert_eq!(m.axes[0].tag, "wght");
    assert_eq!(m.axes[0].name.as_deref(), Some("Weight"));
    assert_eq!(m.axes[0].min_value, 100.0);
    assert_eq!(m.axes[0].default_value, 400.0);
    assert_eq!(m.axes[0].max_value, 900.0);

    assert_eq!(m.axes[1].tag, "wdth");
    assert_eq!(m.axes[1].name.as_deref(), Some("Width"));
    assert_eq!(m.axes[1].min_value, 75.0);
    assert_eq!(m.axes[1].default_value, 100.0);
    assert_eq!(m.axes[1].max_value, 125.0);
}

#[test]
fn parses_multi_face_ttc_collection() {
    let ttc = build_test_ttc(&[
        TestFontSpec::default()
            .with_family("Mono Duo")
            .with_subfamily("Regular")
            .with_weight(400),
        TestFontSpec::default()
            .with_family("Mono Duo")
            .with_subfamily("Bold")
            .with_weight(700),
    ]);

    let faces = parse_font_bytes(&ttc).expect("parse ttc");
    assert_eq!(faces.len(), 2);
    assert_eq!(faces[0].face_index, 0);
    assert_eq!(faces[0].subfamily_name, "Regular");
    assert_eq!(faces[0].weight, 400);
    assert_eq!(faces[1].face_index, 1);
    assert_eq!(faces[1].subfamily_name, "Bold");
    assert_eq!(faces[1].weight, 700);
}

#[test]
fn rejects_truncated_corrupt_font_bytes() {
    let err = parse_font_bytes(&[0x00, 0x01, 0x00, 0x00, 0xDE, 0xAD])
        .expect_err("corrupt bytes must fail");
    assert!(matches!(err, YafaError::InvalidFont { .. }));
}
