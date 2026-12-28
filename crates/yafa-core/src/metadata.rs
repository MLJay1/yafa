use std::fs;
use std::path::Path;

use skrifa::attribute::Style;
use skrifa::raw::types::Tag;
use skrifa::raw::{FileRef, TableProvider};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::error::{Result, YafaError};
use crate::model::{AxisInfo, FontFormat, FontStyle, ParsedFontMetadata};
use crate::script::scripts_with_letters;

/// Parses OpenType metadata from raw `.ttf`, `.otf`, or `.ttc` bytes.
///
/// Single-face fonts return a 1-element `Vec`; font collections (`.ttc`) return
/// one entry per face with sequential `face_index`.
pub fn parse_font_bytes(data: &[u8]) -> Result<Vec<ParsedFontMetadata>> {
    let file_ref = FileRef::new(data)
        .map_err(|e| YafaError::invalid_font(format!("failed to read SFNT header: {e}")))?;

    let mut faces = Vec::new();
    match file_ref {
        FileRef::Font(font) => {
            faces.push(extract_face_metadata(&font, 0)?);
        }
        FileRef::Collection(collection) => {
            for (idx, font_result) in collection.iter().enumerate() {
                let font = font_result.map_err(|e| {
                    YafaError::invalid_font(format!("failed to read TTC face {idx}: {e}"))
                })?;
                faces.push(extract_face_metadata(&font, idx as u32)?);
            }
        }
    }

    if faces.is_empty() {
        return Err(YafaError::invalid_font("font contains no faces"));
    }

    Ok(faces)
}

/// Reads a font file from disk and parses OpenType metadata for all faces.
pub fn parse_font_file(path: &Path) -> Result<Vec<ParsedFontMetadata>> {
    let data = fs::read(path).map_err(|e| YafaError::io(path, e))?;
    parse_font_bytes(&data)
}

fn extract_face_metadata(font: &FontRef<'_>, face_index: u32) -> Result<ParsedFontMetadata> {
    let family_name = read_string(font, StringId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| read_string(font, StringId::FAMILY_NAME))
        .ok_or_else(|| YafaError::invalid_font("font is missing a non-empty family name"))?;

    let subfamily_name = read_string(font, StringId::TYPOGRAPHIC_SUBFAMILY_NAME)
        .or_else(|| read_string(font, StringId::SUBFAMILY_NAME))
        .unwrap_or_else(|| "Regular".to_string());

    let full_name = read_string(font, StringId::FULL_NAME);
    let version = read_string(font, StringId::VERSION_STRING);
    let postscript_name = read_string(font, StringId::POSTSCRIPT_NAME);
    let manufacturer = read_string(font, StringId::MANUFACTURER);
    let designer = read_string(font, StringId::DESIGNER);
    let license = read_string(font, StringId::LICENSE_DESCRIPTION);
    let license_url = read_string(font, StringId::LICENSE_URL);

    let format = detect_format(font);

    let axes: Vec<AxisInfo> = font
        .axes()
        .iter()
        .map(|axis| AxisInfo {
            tag: axis.tag().to_string(),
            name: read_string(font, axis.name_id()),
            min_value: axis.min_value(),
            default_value: axis.default_value(),
            max_value: axis.max_value(),
        })
        .collect();
    let is_variable = !axes.is_empty();

    let attributes = font.attributes();
    let raw_weight = attributes.weight.value().round();
    let weight = if raw_weight <= 0.0 {
        400
    } else {
        raw_weight.clamp(1.0, 1000.0) as u16
    };
    let width = attributes.stretch.percentage();
    let style = match attributes.style {
        Style::Normal => FontStyle::Normal,
        Style::Italic => FontStyle::Italic,
        Style::Oblique(_) => FontStyle::Oblique,
    };

    let charmap = font.charmap();
    let scripts = scripts_with_letters(|letter| charmap.map(letter).is_some());

    Ok(ParsedFontMetadata {
        family_name,
        subfamily_name,
        full_name,
        postscript_name,
        designer,
        manufacturer,
        license,
        license_url,
        version,
        format,
        is_variable,
        axes,
        weight,
        width,
        style,
        face_index,
        scripts,
    })
}

fn read_string(font: &FontRef<'_>, id: StringId) -> Option<String> {
    let raw = font.localized_strings(id).english_or_first()?.to_string();
    let cleaned = raw.replace('\0', "");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn detect_format(font: &FontRef<'_>) -> FontFormat {
    if font.data_for_tag(Tag::new(b"CFF ")).is_some()
        || font.data_for_tag(Tag::new(b"CFF2")).is_some()
    {
        FontFormat::Otf
    } else {
        FontFormat::Ttf
    }
}
