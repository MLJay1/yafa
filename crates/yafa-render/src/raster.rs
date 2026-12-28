use std::collections::BTreeSet;

use rustybuzz::{Feature, UnicodeBuffer, Variation};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag as SkrifaTag;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use zeno::{Command, Format, Mask, Origin, Point};

use crate::error::{RenderError, Result};
use crate::types::{
    CharsetGroup, FontInspection, InspectedAxis, NamedInstanceInfo, OpenTypeFeatureInfo,
    RenderRequest, RenderedSpecimen, TextAlign, TextCoverage,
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

    let named_instances = sk_font
        .named_instances()
        .iter()
        .filter_map(|instance| {
            let name = sk_font
                .localized_strings(instance.subfamily_name_id())
                .english_or_first()?
                .to_string();
            let name = name.trim();
            let tags = axes.iter().map(|axis| axis.tag.clone());
            (!name.is_empty()).then(|| NamedInstanceInfo {
                name: name.to_string(),
                coordinates: tags.zip(instance.user_coords()).collect(),
            })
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
        (
            "Cyrillic",
            "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя",
        ),
        ("Greek", "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩαβγδεζηθικλμνξοπρστυφχψω"),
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

    // Control characters and spaces have nothing to show.
    let all: BTreeSet<char> = charmap
        .mappings()
        .filter(|(_, glyph)| *glyph != GlyphId::NOTDEF)
        .filter_map(|(code, _)| char::from_u32(code))
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    if !all.is_empty() {
        charset_groups.push(CharsetGroup {
            label: "All Mapped".to_string(),
            sample: all.into_iter().collect(),
        });
    }

    Ok(FontInspection {
        glyph_count,
        axes,
        named_instances,
        features,
        charset_groups,
    })
}

/// Checks which unique non-whitespace characters in `text` are mapped in the font's `cmap`.
pub fn check_text_coverage(font_bytes: &[u8], face_index: u32, text: &str) -> Result<TextCoverage> {
    let sk_font = FontRef::from_index(font_bytes, face_index)
        .map_err(|e| RenderError::InvalidFont(format!("skrifa failed to parse font face: {e}")))?;

    let charmap = sk_font.charmap();
    let mut seen = BTreeSet::new();
    let mut supported = Vec::new();
    let mut missing = Vec::new();

    for ch in text.chars() {
        if ch.is_whitespace() || !seen.insert(ch) {
            continue;
        }
        if charmap.map(ch).is_some_and(|gid| gid != GlyphId::NOTDEF) {
            supported.push(ch);
        } else {
            missing.push(ch);
        }
    }

    Ok(TextCoverage { supported, missing })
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

/// Hard upper bounds on rasterized specimen canvas dimensions to prevent OOM aborts on
/// malformed fonts or extreme request parameters.
const MAX_CANVAS_DIM_PX: u32 = 8192;
const MAX_CANVAS_PIXELS: usize = 16_000_000;

/// Shapes `req.text` with `rustybuzz`, extracts outlines with `skrifa`, and rasterizes
/// an anti-aliased RGBA8 specimen strip using `zeno`.
pub fn render_specimen_bytes(font_bytes: &[u8], req: &RenderRequest) -> Result<RenderedSpecimen> {
    render_specimen_with_face(font_bytes, None, req)
}

pub(crate) fn render_specimen_with_face(
    font_bytes: &[u8],
    cached_face: Option<&crate::worker::CachedRbFace>,
    req: &RenderRequest,
) -> Result<RenderedSpecimen> {
    let font_size = if req.font_size_px.is_finite() {
        req.font_size_px.clamp(1.0, 2048.0)
    } else {
        32.0
    };
    let letter_spacing_em = if req.letter_spacing_em.is_finite() {
        req.letter_spacing_em.clamp(-2.0, 10.0)
    } else {
        0.0
    };
    let line_height = if req.line_height.is_finite() {
        req.line_height.clamp(0.8, 3.0)
    } else {
        1.35
    };

    // Parse skrifa FontRef first so we can fold unmapped case characters on all-caps/unicase fonts.
    let sk_font = FontRef::from_index(font_bytes, req.face_index)
        .map_err(|e| RenderError::InvalidFont(format!("skrifa failed to parse font face: {e}")))?;

    let shaped_text = apply_unicase_fallback(&sk_font, &req.text);

    // 1. Shape text with rustybuzz (honoring variable axis settings, GPOS kerning, GSUB ligatures).
    let rb_variations: Vec<Variation> = req
        .variations
        .iter()
        .filter(|(_, value)| value.is_finite())
        .filter_map(|(tag, value)| {
            let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
            Some(Variation {
                tag: rustybuzz::ttf_parser::Tag::from_bytes(&bytes),
                value: *value,
            })
        })
        .collect();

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

    let tracking_px = letter_spacing_em * font_size;
    let pad = req.padding_px as f32;
    let max_line_advance = req
        .wrap_width_px
        .filter(|&w| w > 0)
        .map(|max_w| (max_w as f32 - pad * 2.0).max(font_size));

    let shape_all = |rb_face: &rustybuzz::Face<'_>| -> Vec<ShapedLine> {
        let upem = rb_face.units_per_em().max(1) as f32;
        let scale = font_size / upem;
        let shape = |text: &str| shape_line(rb_face, &rb_features, text, scale, tracking_px);

        let mut lines = Vec::new();
        if shaped_text.contains('\n') || max_line_advance.is_some() {
            for raw_para in shaped_text.split('\n') {
                let para = raw_para.strip_suffix('\r').unwrap_or(raw_para);
                let whole = shape(para);
                match max_line_advance {
                    Some(max_adv) if whole.advance_px > max_adv => {
                        wrap_paragraph(&whole, shape, para, max_adv, &mut lines);
                    }
                    _ => lines.push(whole),
                }
            }
        } else {
            lines.push(shape(&shaped_text));
        }
        lines
    };

    let shaped_lines = match cached_face {
        Some(cached) => cached.with_variations(&rb_variations, shape_all),
        None => {
            let mut owned_face = rustybuzz::Face::from_slice(font_bytes, req.face_index)
                .ok_or_else(|| {
                    RenderError::InvalidFont("rustybuzz failed to parse font face".into())
                })?;
            if !rb_variations.is_empty() {
                owned_face.set_variations(&rb_variations);
            }
            shape_all(&owned_face)
        }
    };

    let total_glyphs: usize = shaped_lines.iter().map(|line| line.glyphs.len()).sum();
    let mut glyph_ids = Vec::with_capacity(total_glyphs);
    let mut has_notdef = false;
    let mut max_advance_px = 0.0f32;
    for line in &shaped_lines {
        max_advance_px = max_advance_px.max(line.advance_px);
        for g in &line.glyphs {
            glyph_ids.push(g.glyph_id);
            if g.glyph_id == 0 {
                has_notdef = true;
            }
        }
    }

    // 2. Extract vector outlines with skrifa at matching size + variation coordinates.
    let sk_settings: Vec<(SkrifaTag, f32)> = req
        .variations
        .iter()
        .filter(|(_, value)| value.is_finite())
        .filter_map(|(tag, value)| {
            let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
            Some((SkrifaTag::new(&bytes), *value))
        })
        .collect();
    let location = sk_font.axes().location(sk_settings);
    let location_ref = LocationRef::from(&location);

    let size = Size::new(font_size);
    let metrics = sk_font.metrics(size, location_ref);
    let ascent = if metrics.ascent.is_finite() {
        metrics.ascent.clamp(font_size * 0.7, font_size * 4.0)
    } else {
        font_size * 0.8
    };
    let descent = if metrics.descent.is_finite() {
        metrics.descent.clamp(-font_size * 4.0, -font_size * 0.2)
    } else {
        -font_size * 0.25
    };
    let line_step_px = (font_size * line_height).max(font_size * 0.5);

    let outlines = sk_font.outline_glyphs();
    let mut pen = ZenoPen::default();
    let mut outlines_clipped = false;

    for (line_idx, line) in shaped_lines.iter().enumerate() {
        let baseline_y = line_idx as f32 * line_step_px;
        if baseline_y - ascent > MAX_CANVAS_DIM_PX as f32 {
            outlines_clipped = true;
            break;
        }
        let line_offset_x = match req.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (max_advance_px - line.advance_px) * 0.5,
            TextAlign::Right => max_advance_px - line.advance_px,
        };
        for g in &line.glyphs {
            pen.set_origin(line_offset_x + g.origin_x, baseline_y + g.origin_y_offset);
            if let Some(glyph) = outlines.get(GlyphId::new(g.glyph_id)) {
                let _ = glyph.draw(DrawSettings::unhinted(size, location_ref), &mut pen);
            }
        }
    }

    // 3. Size canvas tightly around union of vertical metrics and transformed outline extrema.
    let top_metric = -ascent;
    let bottom_metric = ((shaped_lines.len().saturating_sub(1)) as f32 * line_step_px) - descent;
    let (raw_left, raw_right, raw_top, raw_bottom) = match pen.bounds {
        Some((min_x, min_y, max_x, max_y)) => (
            min_x.min(0.0),
            max_x.max(max_advance_px),
            min_y.min(top_metric),
            max_y.max(bottom_metric),
        ),
        None => (0.0, max_advance_px.max(1.0), top_metric, bottom_metric),
    };

    let raw_width_f = (raw_right - raw_left + pad * 2.0).ceil();
    let raw_height_f = (raw_bottom - raw_top + pad * 2.0).ceil();
    let natural_width = if raw_width_f.is_finite() {
        raw_width_f.clamp(1.0, MAX_CANVAS_DIM_PX as f32) as u32
    } else {
        1
    };
    let mut height = if raw_height_f.is_finite() {
        raw_height_f.clamp(1.0, MAX_CANVAS_DIM_PX as f32) as u32
    } else {
        1
    };
    let mut dim_clipped = outlines_clipped
        || !raw_width_f.is_finite()
        || !raw_height_f.is_finite()
        || raw_width_f > MAX_CANVAS_DIM_PX as f32
        || raw_height_f > MAX_CANVAS_DIM_PX as f32;

    let (width, width_clipped) = match req.max_width_px {
        Some(max_w) if max_w > 0 && natural_width > max_w => (max_w.min(MAX_CANVAS_DIM_PX), true),
        _ => (natural_width, false),
    };
    let max_h_for_width = (MAX_CANVAS_PIXELS / (width as usize).max(1)).max(1) as u32;
    if height > max_h_for_width {
        height = max_h_for_width;
        dim_clipped = true;
    }

    let shift_x = -raw_left + pad;
    let shift_y = -raw_top + pad;

    let mut commands = pen.commands;
    shift_commands(&mut commands, shift_x, shift_y);

    let clipped = width_clipped
        || dim_clipped
        || pen.bounds.is_some_and(|(min_x, min_y, max_x, max_y)| {
            min_x + shift_x < -0.5
                || min_y + shift_y < -0.5
                || max_x + shift_x > width as f32 + 0.5
                || max_y + shift_y > height as f32 + 0.5
        });

    // 4. Rasterize anti-aliased alpha mask with zeno.
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_CANVAS_PIXELS)
        .ok_or_else(|| RenderError::InvalidFont("specimen canvas dimensions overflowed".into()))?;
    let mut alpha = vec![0u8; pixel_count];
    if !commands.is_empty() {
        Mask::new(&commands)
            .format(Format::Alpha)
            .origin(Origin::TopLeft)
            .size(width, height)
            .render_into(&mut alpha, None);
    }

    let caret_stops = match shaped_lines.as_slice() {
        [line] => line.caret_stops(&shaped_text, shift_x),
        _ => Vec::new(),
    };

    let ink_sum: u64 = alpha.iter().map(|&a| a as u64).sum();
    let rgba = composite_rgba(&alpha, req.foreground, req.background);
    let content_hash = hash_specimen(width, height, req.foreground, req.background, &alpha);

    Ok(RenderedSpecimen {
        width,
        height,
        rgba: rgba.into(),
        advance_width_px: max_advance_px,
        caret_stops,
        glyph_ids,
        has_notdef,
        ink_sum,
        clipped,
        content_hash,
    })
}

struct ShapedGlyph {
    glyph_id: u32,
    origin_x: f32,
    origin_y_offset: f32,
}

struct ShapedLine {
    glyphs: Vec<ShapedGlyph>,
    advance_px: f32,
    is_rtl: bool,
    /// Byte length of the text slice actually shaped into this line.
    shaped_len: usize,
    /// Characters that were shaped as a unit, in visual order.
    clusters: Vec<Cluster>,
}

struct Cluster {
    /// Byte offset of its first character in the text.
    start: usize,
    left: f32,
    right: f32,
}

impl ShapedLine {
    /// Positions before each character of `text` and after the last one. Characters that share
    /// a glyph, such as a ligature, divide its width between them.
    fn caret_stops(&self, text: &str, shift_x: f32) -> Vec<f32> {
        if self.clusters.is_empty() {
            let count = text.chars().count();
            return vec![shift_x; count + 1];
        }
        let is_rtl = self.is_rtl;
        let shaped_slice = text.get(..self.shaped_len).unwrap_or(text);

        // Sort by logical start byte and coalesce any reordered/split duplicate cluster starts.
        let mut sorted: Vec<(usize, f32, f32)> = self
            .clusters
            .iter()
            .map(|c| (c.start.min(shaped_slice.len()), c.left, c.right))
            .collect();
        sorted.sort_by_key(|(start, _, _)| *start);
        let mut coalesced: Vec<(usize, f32, f32)> = Vec::with_capacity(sorted.len());
        for (start, left, right) in sorted {
            if let Some(prev) = coalesced.last_mut()
                && prev.0 == start
            {
                prev.1 = prev.1.min(left);
                prev.2 = prev.2.max(right);
            } else {
                coalesced.push((start, left, right));
            }
        }

        let mut stops = Vec::with_capacity(text.chars().count() + 1);
        // Emit stops for any leading characters dropped by the shaper before the first cluster.
        if let Some(&(first_start, first_left, first_right)) = coalesced.first()
            && first_start > 0
            && let Some(prefix) = shaped_slice.get(..first_start)
        {
            let edge = shift_x + if is_rtl { first_right } else { first_left };
            for _ in prefix.chars() {
                stops.push(edge);
            }
        }

        for (i, &(start, left, right)) in coalesced.iter().enumerate() {
            let end = coalesced
                .get(i + 1)
                .map_or(shaped_slice.len(), |&(next_start, _, _)| next_start);
            let chars = shaped_slice
                .get(start..end)
                .map_or(1, |s| s.chars().count());
            let (from, to) = if is_rtl { (right, left) } else { (left, right) };
            stops.extend(
                (0..chars).map(|n| shift_x + from + (to - from) * n as f32 / chars.max(1) as f32),
            );
        }

        let end_edge = coalesced.last().map_or(shift_x, |&(_, left, right)| {
            shift_x + if is_rtl { left } else { right }
        });
        // Cover any trailing trimmed characters (e.g., trailing spaces or `\r`) + final caret stop.
        let trailing_chars = text
            .get(shaped_slice.len()..)
            .map_or(0, |s| s.chars().count());
        for _ in 0..=trailing_chars {
            stops.push(end_edge);
        }
        stops
    }
}

fn shape_line(
    rb_face: &rustybuzz::Face<'_>,
    rb_features: &[Feature],
    text: &str,
    scale: f32,
    tracking_px: f32,
) -> ShapedLine {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let is_rtl = buffer.direction() == rustybuzz::Direction::RightToLeft;
    let glyph_buffer = rustybuzz::shape(rb_face, rb_features, buffer);

    let infos = glyph_buffer.glyph_infos();
    let positions = glyph_buffer.glyph_positions();

    let mut glyphs = Vec::with_capacity(infos.len());
    let mut cursor_x = 0.0f32;
    let mut cursor_y = 0.0f32;
    let mut clusters: Vec<Cluster> = Vec::with_capacity(infos.len());

    for (i, (info, pos)) in infos.iter().zip(positions.iter()).enumerate() {
        let start = info.cluster as usize;
        if clusters.last().is_none_or(|cluster| cluster.start != start) {
            clusters.push(Cluster {
                start,
                left: cursor_x,
                right: cursor_x,
            });
        }

        let origin_x = cursor_x + pos.x_offset as f32 * scale;
        let origin_y_offset = cursor_y - pos.y_offset as f32 * scale;
        glyphs.push(ShapedGlyph {
            glyph_id: info.glyph_id,
            origin_x,
            origin_y_offset,
        });

        let base_adv = pos.x_advance as f32 * scale;
        let has_next_cluster = infos
            .get(i + 1)
            .is_some_and(|next| next.cluster != info.cluster);

        if has_next_cluster && tracking_px != 0.0 {
            let next_x = cursor_x + base_adv + tracking_px;
            cursor_x = if tracking_px < 0.0 {
                next_x.max(clusters.last().map_or(0.0, |cluster| cluster.left))
            } else {
                next_x
            };
        } else {
            cursor_x += base_adv;
        }
        cursor_y -= pos.y_advance as f32 * scale;
        if let Some(cluster) = clusters.last_mut() {
            cluster.right = cursor_x;
        }
    }

    ShapedLine {
        glyphs,
        advance_px: cursor_x,
        is_rtl,
        shaped_len: text.len(),
        clusters,
    }
}

/// Breaks a paragraph into lines that are at most `max_line_advance` wide, where the rules of its
/// script allow it: after spaces and hyphens, or between Chinese and Japanese characters. A word
/// that is too long for a line is divided between any two letters.
///
/// `whole` is the paragraph as a single line. It is used to find out what fits, so that only
/// the final lines have to be shaped.
fn wrap_paragraph(
    whole: &ShapedLine,
    shape: impl Fn(&str) -> ShapedLine,
    paragraph: &str,
    max_line_advance: f32,
    out: &mut Vec<ShapedLine>,
) {
    // Where each cluster begins in the text, and how much room those before it take.
    let mut clusters: Vec<&Cluster> = whole.clusters.iter().collect();
    clusters.sort_by_key(|cluster| cluster.start);
    let mut edges = Vec::with_capacity(clusters.len() + 1);
    let mut advance = 0.0;
    for cluster in clusters {
        edges.push((cluster.start, advance));
        advance += cluster.right - cluster.left;
    }
    edges.push((paragraph.len(), advance));
    let advance_before = |at: usize| {
        let next = edges.partition_point(|(start, _)| *start < at);
        edges.get(next).map_or(advance, |(_, before)| *before)
    };

    let breaks: Vec<(usize, BreakOpportunity)> = linebreaks(paragraph).collect();
    let mut start = 0;
    while start < paragraph.len() {
        let line = |end: usize| paragraph[start..end].trim_end();
        let fits = |end: usize| {
            advance_before(start + line(end).len()) - advance_before(start) <= max_line_advance
        };
        let shape_if_it_fits = |end: usize| {
            let shaped = shape(line(end));
            (shaped.advance_px <= max_line_advance).then_some((end, shaped))
        };

        let from = breaks.partition_point(|(end, _)| *end <= start);
        let mut at_breaks = Vec::new();
        for (end, kind) in &breaks[from..] {
            if !fits(*end) {
                break;
            }
            at_breaks.push(*end);
            if *kind == BreakOpportunity::Mandatory {
                break;
            }
        }
        let from = edges.partition_point(|(end, _)| *end <= start);
        let inside_word = edges[from..].iter().map(|(end, _)| *end);

        // Letters at the end of a line can be a bit wider than within the paragraph, so the
        // longest line is not always the right one.
        let (end, shaped) = at_breaks
            .into_iter()
            .rev()
            .find_map(shape_if_it_fits)
            .or_else(|| {
                let ends: Vec<usize> = inside_word.clone().take_while(|end| fits(*end)).collect();
                ends.into_iter().rev().find_map(shape_if_it_fits)
            })
            .unwrap_or_else(|| {
                let end = inside_word.clone().next().unwrap_or(paragraph.len());
                (end, shape(line(end)))
            });
        out.push(shaped);
        start = end;
    }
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
        if sx.is_finite() && sy.is_finite() {
            self.bounds = Some(match self.bounds {
                Some((min_x, min_y, max_x, max_y)) => {
                    (min_x.min(sx), min_y.min(sy), max_x.max(sx), max_y.max(sy))
                }
                None => (sx, sy, sx, sy),
            });
            Point::new(sx, sy)
        } else {
            Point::new(0.0, 0.0)
        }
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
    let fg_a = fg[3] as f32 / 255.0;
    let bg_a = bg[3] as f32 / 255.0;

    // Precompute the 256 possible alpha-blend outcomes once instead of dividing per pixel.
    let mut lut = [[0u8; 4]; 256];
    for (cov, slot) in lut.iter_mut().enumerate() {
        let src_a = (cov as f32 / 255.0) * fg_a;
        let out_a = src_a + bg_a * (1.0 - src_a);
        *slot = if out_a <= 0.0 {
            // Keeps the text color, or edges get darker when the image is scaled.
            [fg[0], fg[1], fg[2], 0]
        } else {
            let blend = |f: u8, b: u8| -> u8 {
                let c = (f as f32 * src_a + b as f32 * bg_a * (1.0 - src_a)) / out_a;
                c.round().clamp(0.0, 255.0) as u8
            };
            [
                blend(fg[0], bg[0]),
                blend(fg[1], bg[1]),
                blend(fg[2], bg[2]),
                (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
            ]
        };
    }

    let mut rgba = vec![0u8; alpha_mask.len() * 4];
    for (&cov, dst) in alpha_mask.iter().zip(rgba.as_chunks_mut::<4>().0) {
        *dst = lut[cov as usize];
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

fn hash_specimen(width: u32, height: u32, fg: [u8; 4], bg: [u8; 4], alpha: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    feed(&width.to_le_bytes());
    feed(&height.to_le_bytes());
    feed(&fg);
    feed(&bg);
    feed(alpha);
    hash
}
