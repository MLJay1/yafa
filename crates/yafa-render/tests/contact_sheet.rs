use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use yafa_render::{FontRenderer, RenderRequest};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
#[ignore = "opt-in visual contact sheet verification"]
fn render_composite_contact_sheet_png() {
    let renderer = FontRenderer::default();
    let bg = [20u8, 22, 28, 255];
    let fg = [238u8, 241, 247, 255];

    struct RowSpec<'a> {
        file: &'a str,
        text: &'a str,
        vars: &'a [(&'a str, f32)],
        key: &'a str,
    }

    let rows: &[RowSpec<'_>] = &[
        RowSpec {
            file: "Lato-Regular.ttf",
            text: "Static TTF + Kerning: AV To Wave",
            vars: &[],
            key: "lato",
        },
        RowSpec {
            file: "SourceSans3-Regular.otf",
            text: "Static OTF (CFF): Sphinx of black quartz",
            vars: &[],
            key: "sourcesans",
        },
        RowSpec {
            file: "OpenSans-VF.ttf",
            text: "Variable wght=300 wdth=75: Light Condensed",
            vars: &[("wght", 300.0), ("wdth", 75.0)],
            key: "opensans",
        },
        RowSpec {
            file: "OpenSans-VF.ttf",
            text: "Variable wght=400 wdth=100: Regular Normal",
            vars: &[("wght", 400.0), ("wdth", 100.0)],
            key: "opensans",
        },
        RowSpec {
            file: "OpenSans-VF.ttf",
            text: "Variable wght=800 wdth=100: ExtraBold Normal",
            vars: &[("wght", 800.0), ("wdth", 100.0)],
            key: "opensans",
        },
        RowSpec {
            file: "JetBrainsMono-Regular.ttf",
            text: "Ligatures & Unicode: a -> b !== c  Café € äöü",
            vars: &[],
            key: "jbmono",
        },
    ];

    let mut rendered = Vec::new();
    let mut sheet_w = 0u32;
    let mut sheet_h = 16u32;

    for row in rows {
        let vars = row
            .vars
            .iter()
            .map(|(t, v)| ((*t).to_string(), *v))
            .collect();
        let req = RenderRequest::new(row.key, row.text, 34.0)
            .with_variations(vars)
            .with_colors(fg, bg)
            .with_padding(14);
        let spec = renderer
            .render_from_path(&fixture_path(row.file), &req)
            .expect("render row");
        assert!(spec.ink_sum > 0, "empty row: {}", row.text);
        assert!(!spec.clipped, "clipped row: {}", row.text);
        assert!(!spec.has_notdef, ".notdef in row: {}", row.text);
        sheet_w = sheet_w.max(spec.width + 32);
        sheet_h += spec.height + 12;
        rendered.push(spec);
    }

    let mut canvas = vec![0u8; (sheet_w as usize) * (sheet_h as usize) * 4];
    for px in canvas.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&bg);
    }

    let mut y = 16u32;
    for spec in rendered {
        let x0 = 16u32;
        for row in 0..spec.height {
            let dst_start = (((y + row) * sheet_w + x0) * 4) as usize;
            let src_start = (row * spec.width * 4) as usize;
            let len = (spec.width * 4) as usize;
            canvas[dst_start..dst_start + len]
                .copy_from_slice(&spec.rgba[src_start..src_start + len]);
        }
        y += spec.height + 12;
    }

    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("yafa-render-contact-sheet.png");
    let file = File::create(&out_path).expect("create contact sheet png");
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, sheet_w, sheet_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write png header");
    writer.write_image_data(&canvas).expect("write png data");
}
