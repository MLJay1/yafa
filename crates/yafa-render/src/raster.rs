use std::collections::BTreeSet;

use rustybuzz::{Feature, UnicodeBuffer, Variation};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag as SkrifaTag;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Format, Mask, Origin, Point};

use crate::error::{RenderError, Result};
use crate::types::{
    CharsetGroup, FontInspection, InspectedAxis, OpenTypeFeatureInfo, RenderRequest,
    RenderedSpecimen,
};

/// Inspects a font binary's variable axes, user-facing OpenType features (GSUB/GPOS),
/// glyph count, and mapped character sets.
pub fn inspect_font_bytes(font_bytes: &[u8], face_index: u32) -> Result<FontInspection> {
    let sk_font = FontRef::from_index(font_bytes, face_index)
        .map_err(|e| RenderError::InvalidFont(format!("skrifa failed to parse font face: {e}")))?;

    let glyph_count = sk_font
        .metrics(Size::unscaled(), LocationRef::default())
        .glyph_count;

    let axes: Vec<InspectedAxis> = sk_font
        .axes()
        .iter()
        .map(|a| {
            let name = sk_font
                .localized_strings(a.name_id())
                .english_or_first()
                .map(|s| s.to_string());
            InspectedAxis {
                tag: a.tag().to_string(),
                name,
                min_value: a.min_value(),
                default_value: a.default_value(),
                max_value: a.max_value(),
            }
        })
        .collect();

    let mut raw_tags = BTreeSet::new();
    if let Ok(gsub) = sk_font.gsub()
        && let Ok(fl) = gsub.feature_list()
    {
        for rec in fl.feature_records() {
            raw_tags.insert(rec.feature_tag().to_string());
        }
    }
    if let Ok(gpos) = sk_font.gpos()
        && let Ok(fl) = gpos.feature_list()
    {
        for rec in fl.feature_records() {
            raw_tags.insert(rec.feature_tag().to_string());
        }
    }

    let features: Vec<OpenTypeFeatureInfo> = raw_tags
        .into_iter()
        .filter_map(|tag| {
            let (label, default_enabled) = describe_opentype_feature(&tag)?;
            Some(OpenTypeFeatureInfo {
                tag,
                label,
                default_enabled,
            })
        })
        .collect();

    let charmap = sk_font.charmap();
    let has_char = |c: char| charmap.map(c).is_some_and(|gid| gid != GlyphId::NOTDEF);

    let candidates: &[(&str, &str)] = &[
        ("Uppercase", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        ("Lowercase", "abcdefghijklmnopqrstuvwxyz"),
        ("Numerals", "0123456789"),
        (
            "Punctuation & Currency",
            "!?&%$€£¥@#§*+-=×÷/\\()[]{}.,:;\"'—–•…",
        ),
        (
            "Extended Latin",
            "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÑÒÓÔÕÖØÙÚÛÜÝßàáâãäåæçèéêëìíîïñòóôõöøùúûüýÿŒœŠšŽž",
        ),
    ];

    let mut charset_groups = Vec::new();
    for (label, chars) in candidates {
        let supported: String = chars.chars().filter(|&c| has_char(c)).collect();
        if !supported.is_empty() {
            charset_groups.push(CharsetGroup {
                label: (*label).to_string(),
                sample: supported,
            });
        }
    }

    Ok(FontInspection {
        glyph_count,
        axes,
        features,
        charset_groups,
    })
}

fn describe_opentype_feature(tag: &str) -> Option<(String, bool)> {
    let info = match tag {
        "liga" => ("Standard Ligatures", true),
        "clig" => ("Contextual Ligatures", true),
        "calt" => ("Contextual Alternates", true),
        "dlig" => ("Discretionary Ligatures", false),
        "hlig" => ("Historical Ligatures", false),
        "salt" => ("Stylistic Alternates", false),
        "swsh" => ("Swash Alternates", false),
        "smcp" => ("Small Caps", false),
        "c2sc" => ("Caps to Small Caps", false),
        "onum" => ("Oldstyle Figures", false),
        "lnum" => ("Lining Figures", false),
        "tnum" => ("Tabular Figures", false),
        "pnum" => ("Proportional Figures", false),
        "zero" => ("Slashed Zero", false),
        "frac" => ("Fractions", false),
        "ordn" => ("Ordinals", false),
        "sups" => ("Superscript", false),
        "subs" => ("Subscript", false),
        "titl" => ("Titling Alternates", false),
        "case" => ("Case-Sensitive Forms", false),
        "aalt" => ("Access All Alternates", false),
        _ if tag.len() == 4
            && tag.starts_with("ss")
            && tag[2..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            return Some((format!("Stylistic Set {}", &tag[2..]), false));
        }
        _ if tag.len() == 4
            && tag.starts_with("cv")
            && tag[2..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            return Some((format!("Character Variant {}", &tag[2..]), false));
        }
        _ => return None,
    };
    Some((info.0.to_string(), info.1))
}

/// Shapes `req.text` with `rustybuzz`, extracts outlines with `skrifa`, and rasterizes
/// an anti-aliased RGBA8 specimen strip using `zeno`.
pub fn render_specimen_bytes(font_bytes: &[u8], req: &RenderRequest) -> Result<RenderedSpecimen> {
    let font_size = req.font_size_px.max(1.0);

    // Parse skrifa FontRef first so we can fold unmapped case characters on all-caps/unicase fonts.
    let sk_font = FontRef::from_index(font_bytes, req.face_index)
        .map_err(|e| RenderError::InvalidFont(format!("skrifa failed to parse font face: {e}")))?;

    let shaped_text = apply_unicase_fallback(&sk_font, &req.text);

    // 1. Shape text with rustybuzz (honoring variable axis settings, GPOS kerning, GSUB ligatures).
    let mut rb_face = rustybuzz::Face::from_slice(font_bytes, req.face_index)
        .ok_or_else(|| RenderError::InvalidFont("rustybuzz failed to parse font face".into()))?;

    let rb_variations: Vec<Variation> = req
        .variations
        .iter()
        .filter_map(|(tag, value)| {
            let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
            Some(Variation {
                tag: rustybuzz::ttf_parser::Tag::from_bytes(&bytes),
                value: *value,
            })
        })
        .collect();
    if !rb_variations.is_empty() {
        rb_face.set_variations(&rb_variations);
    }

    let upem = rb_face.units_per_em().max(1) as f32;
    let scale = font_size / upem;

    let rb_features: Vec<Feature> = req
        .features
        .iter()
        .filter_map(|(tag, enabled)| {
            let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
            Some(Feature::new(
                rustybuzz::ttf_parser::Tag::from_bytes(&bytes),
                u32::from(*enabled),
                ..,
            ))
        })
        .collect();

    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(&shaped_text);
    let glyph_buffer = rustybuzz::shape(&rb_face, &rb_features, buffer);

    let infos = glyph_buffer.glyph_infos();
    let positions = glyph_buffer.glyph_positions();

    let mut glyph_ids = Vec::with_capacity(infos.len());
    let mut has_notdef = false;
    let mut total_advance_px = 0.0f32;
    for (info, pos) in infos.iter().zip(positions.iter()) {
        glyph_ids.push(info.glyph_id);
        if info.glyph_id == 0 {
            has_notdef = true;
        }
        total_advance_px += pos.x_advance as f32 * scale;
    }

    // 2. Extract vector outlines with skrifa at matching size + variation coordinates.
    let sk_settings: Vec<(SkrifaTag, f32)> = req
        .variations
        .iter()
        .filter_map(|(tag, value)| {
            let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
            Some((SkrifaTag::new(&bytes), *value))
        })
        .collect();
    let location = sk_font.axes().location(sk_settings);
    let location_ref = LocationRef::from(&location);

    let size = Size::new(font_size);
    let metrics = sk_font.metrics(size, location_ref);
    let ascent = metrics.ascent.max(font_size * 0.7);
    let descent = metrics.descent.min(-font_size * 0.2);

    let outlines = sk_font.outline_glyphs();
    let mut pen = ZenoPen::default();
    let mut cursor_x = 0.0f32;
    let mut cursor_y = 0.0f32;

    for (info, pos) in infos.iter().zip(positions.iter()) {
        let origin_x = cursor_x + pos.x_offset as f32 * scale;
        let origin_y = cursor_y - pos.y_offset as f32 * scale;
        pen.set_origin(origin_x, origin_y);

        if let Some(glyph) = outlines.get(GlyphId::new(info.glyph_id)) {
            let _ = glyph.draw(DrawSettings::unhinted(size, location_ref), &mut pen);
        }

        cursor_x += pos.x_advance as f32 * scale;
        cursor_y -= pos.y_advance as f32 * scale;
    }

    // 3. Size canvas tightly around union of vertical metrics and transformed outline extrema.
    let pad = req.padding_px as f32;
    let (raw_left, raw_right, raw_top, raw_bottom) = match pen.bounds {
        Some((min_x, min_y, max_x, max_y)) => (
            min_x.min(0.0),
            max_x.max(total_advance_px),
            min_y.min(-ascent),
            max_y.max(-descent),
        ),
        None => (0.0, total_advance_px.max(1.0), -ascent, -descent),
    };

    let natural_width = (raw_right - raw_left + pad * 2.0).ceil().max(1.0) as u32;
    let height = (raw_bottom - raw_top + pad * 2.0).ceil().max(1.0) as u32;

    let (width, width_clipped) = match req.max_width_px {
        Some(max_w) if max_w > 0 && natural_width > max_w => (max_w, true),
        _ => (natural_width, false),
    };

    let shift_x = -raw_left + pad;
    let shift_y = -raw_top + pad;

    let mut commands = pen.commands;
    shift_commands(&mut commands, shift_x, shift_y);

    let clipped = width_clipped
        || pen.bounds.is_some_and(|(min_x, min_y, max_x, max_y)| {
            min_x + shift_x < -0.5
                || min_y + shift_y < -0.5
                || max_x + shift_x > width as f32 + 0.5
                || max_y + shift_y > height as f32 + 0.5
        });

    // 4. Rasterize anti-aliased alpha mask with zeno.
    let mut alpha = vec![0u8; (width as usize) * (height as usize)];
    if !commands.is_empty() {
        Mask::new(&commands)
            .format(Format::Alpha)
            .origin(Origin::TopLeft)
            .size(width, height)
            .render_into(&mut alpha, None);
    }

    let ink_sum: u64 = alpha.iter().map(|&a| a as u64).sum();
    let rgba = composite_rgba(&alpha, req.foreground, req.background);
    let content_hash = hash_specimen(width, height, &rgba);

    Ok(RenderedSpecimen {
        width,
        height,
        rgba,
        advance_width_px: total_advance_px,
        glyph_ids,
        has_notdef,
        ink_sum,
        clipped,
        content_hash,
    })
}

#[derive(Default)]
struct ZenoPen {
    commands: Vec<Command>,
    origin_x: f32,
    origin_y: f32,
    bounds: Option<(f32, f32, f32, f32)>,
}

impl ZenoPen {
    fn set_origin(&mut self, x: f32, y: f32) {
        self.origin_x = x;
        self.origin_y = y;
    }

    fn transform(&mut self, x: f32, y: f32) -> Point {
        // Convert font Y-up coordinates into screen Y-down coordinates.
        let sx = self.origin_x + x;
        let sy = self.origin_y - y;
        self.bounds = Some(match self.bounds {
            Some((min_x, min_y, max_x, max_y)) => {
                (min_x.min(sx), min_y.min(sy), max_x.max(sx), max_y.max(sy))
            }
            None => (sx, sy, sx, sy),
        });
        Point::new(sx, sy)
    }
}

impl OutlinePen for ZenoPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.transform(x, y);
        self.commands.push(Command::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.transform(x, y);
        self.commands.push(Command::LineTo(p));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let c = self.transform(cx0, cy0);
        let p = self.transform(x, y);
        self.commands.push(Command::QuadTo(c, p));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let c0 = self.transform(cx0, cy0);
        let c1 = self.transform(cx1, cy1);
        let p = self.transform(x, y);
        self.commands.push(Command::CurveTo(c0, c1, p));
    }

    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

fn shift_commands(commands: &mut [Command], dx: f32, dy: f32) {
    let shift = |p: &mut Point| {
        p.x += dx;
        p.y += dy;
    };
    for cmd in commands {
        match cmd {
            Command::MoveTo(p) | Command::LineTo(p) => shift(p),
            Command::QuadTo(c, p) => {
                shift(c);
                shift(p);
            }
            Command::CurveTo(c0, c1, p) => {
                shift(c0);
                shift(c1);
                shift(p);
            }
            Command::Close => {}
        }
    }
}

fn composite_rgba(alpha_mask: &[u8], fg: [u8; 4], bg: [u8; 4]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(alpha_mask.len() * 4);
    let fg_a = fg[3] as f32 / 255.0;
    let bg_a = bg[3] as f32 / 255.0;

    for &cov in alpha_mask {
        let src_a = (cov as f32 / 255.0) * fg_a;
        let out_a = src_a + bg_a * (1.0 - src_a);
        if out_a <= 0.0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let blend = |f: u8, b: u8| -> u8 {
                let c = (f as f32 * src_a + b as f32 * bg_a * (1.0 - src_a)) / out_a;
                c.round().clamp(0.0, 255.0) as u8
            };
            rgba.push(blend(fg[0], bg[0]));
            rgba.push(blend(fg[1], bg[1]));
            rgba.push(blend(fg[2], bg[2]));
            rgba.push((out_a * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }

    rgba
}

fn apply_unicase_fallback(font: &FontRef<'_>, text: &str) -> String {
    let charmap = font.charmap();
    let has_glyph = |c: char| charmap.map(c).is_some_and(|gid| gid != GlyphId::NOTDEF);
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if has_glyph(ch) {
            out.push(ch);
            continue;
        }
        // On all-caps or unicase display fonts, fold unmapped case characters to the mapped case.
        if ch.is_lowercase() {
            let mut upper = ch.to_uppercase();
            if let Some(u) = upper.next()
                && upper.next().is_none()
                && has_glyph(u)
            {
                out.push(u);
                continue;
            }
        } else if ch.is_uppercase() {
            let mut lower = ch.to_lowercase();
            if let Some(l) = lower.next()
                && lower.next().is_none()
                && has_glyph(l)
            {
                out.push(l);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn hash_specimen(width: u32, height: u32, rgba: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    feed(&width.to_le_bytes());
    feed(&height.to_le_bytes());
    feed(rgba);
    hash
}
