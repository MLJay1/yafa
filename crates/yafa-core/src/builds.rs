//! Which font files can take the place of others. The same styles often come as one variable
//! font and as many static ones.

use crate::model::{FontStyle, ParsedFontMetadata, StyleDedupeKey};

/// What a font file has to offer.
#[derive(Debug, Clone, PartialEq)]
pub struct FontBuild {
    key: StyleDedupeKey,
    /// The family without the words that only tell the format.
    family: String,
    weights: (f32, f32),
    widths: (f32, f32),
}

impl FontBuild {
    pub fn of(font: &ParsedFontMetadata) -> Self {
        let key = font.style_dedupe_key();
        // Foundries often name the variable build "Clash Display Variable" or "Inter VF".
        let words = key.family_slug.split('-');
        let family = words
            .filter(|word| !matches!(*word, "variable" | "vf" | "var"))
            .collect::<Vec<_>>()
            .join("-");
        let range = |tag: &str, fixed: f32| {
            font.axes
                .iter()
                .find(|axis| axis.tag == tag)
                .map_or((fixed, fixed), |axis| (axis.min_value, axis.max_value))
        };
        Self {
            family,
            weights: range("wght", f32::from(font.weight)),
            widths: range("wdth", font.width),
            key,
        }
    }

    /// The family without the words that only tell the format.
    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn is_variable(&self) -> bool {
        self.key.is_variable
    }

    /// Whether this is the same style in the other format: a variable font that includes a
    /// static one, or a static one that is a part of a variable font.
    pub fn covers(&self, other: &Self) -> bool {
        // Widths are rounded in some files.
        const TOLERANCE: f32 = 1.0;
        let (variable, fixed) = match (self.is_variable(), other.is_variable()) {
            (true, false) => (self, other),
            (false, true) => (other, self),
            _ => return false,
        };
        let is_slanted = |build: &Self| build.key.style != FontStyle::Normal;
        let includes = |(min, max): (f32, f32), value: f32| {
            value >= min - TOLERANCE && value <= max + TOLERANCE
        };
        self.family == other.family
            && is_slanted(self) == is_slanted(other)
            && includes(variable.weights, fixed.weights.0)
            && includes(variable.widths, fixed.widths.0)
    }

    /// Whether this is another version of the same file.
    pub fn is_same_style(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AxisInfo, FontFormat};

    fn font(family: &str, style: &str, weight: u16, axes: &[(&str, f32, f32)]) -> FontBuild {
        FontBuild::of(&ParsedFontMetadata {
            family_name: family.into(),
            subfamily_name: style.into(),
            full_name: None,
            postscript_name: None,
            designer: None,
            manufacturer: None,
            license: None,
            license_url: None,
            version: None,
            format: FontFormat::Ttf,
            is_variable: !axes.is_empty(),
            axes: axes
                .iter()
                .map(|&(tag, min_value, max_value)| AxisInfo {
                    tag: tag.into(),
                    name: None,
                    min_value,
                    default_value: min_value,
                    max_value,
                })
                .collect(),
            weight,
            width: if style.contains("Condensed") {
                75.0
            } else {
                100.0
            },
            style: if style.contains("Italic") {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            face_index: 0,
            scripts: Default::default(),
        })
    }

    #[test]
    fn a_build_only_replaces_what_it_includes() {
        let variable = font("Inter Variable", "Regular", 400, &[("wght", 300.0, 700.0)]);
        let regular = font("Inter", "Regular", 400, &[]);
        let bold = font("Inter", "Bold", 700, &[]);
        assert!(variable.covers(&regular) && variable.covers(&bold));
        assert!(regular.covers(&variable), "the other way round as well");
        assert!(!regular.covers(&bold) && !regular.is_same_style(&bold));
        assert!(bold.is_same_style(&bold.clone()) && !bold.covers(&bold));

        for other in [
            font("Inter", "Black", 900, &[]),
            font("Inter", "Italic", 400, &[]),
            font("Inter", "Condensed Bold", 700, &[]),
            font("Inter Tight", "Bold", 700, &[]),
        ] {
            assert!(!variable.covers(&other), "{other:?}");
        }
        let wide = font(
            "Inter",
            "Regular",
            400,
            &[("wght", 100.0, 900.0), ("wdth", 75.0, 100.0)],
        );
        assert!(wide.covers(&font("Inter", "Condensed Bold", 700, &[])));
    }
}
