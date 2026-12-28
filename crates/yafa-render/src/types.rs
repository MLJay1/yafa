use bytes::Bytes;

/// Horizontal alignment applied across lines of a multi-line specimen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Parameters for shaping and rasterizing a single font specimen strip.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderRequest {
    pub font_key: String,
    pub text: String,
    pub font_size_px: f32,
    /// OpenType variation axis settings (e.g. `("wght", 700.0)`).
    pub variations: Vec<(String, f32)>,
    /// OpenType GSUB/GPOS feature overrides (e.g. `("smcp", true)`, `("liga", false)`).
    pub features: Vec<(String, bool)>,
    pub foreground: [u8; 4],
    pub background: [u8; 4],
    pub max_width_px: Option<u32>,
    pub padding_px: u32,
    pub face_index: u32,
    pub letter_spacing_em: f32,
    pub line_height: f32,
    pub wrap_width_px: Option<u32>,
    pub align: TextAlign,
}

impl RenderRequest {
    pub fn new(font_key: impl Into<String>, text: impl Into<String>, font_size_px: f32) -> Self {
        Self {
            font_key: font_key.into(),
            text: text.into(),
            font_size_px,
            variations: Vec::new(),
            features: Vec::new(),
            foreground: [240, 242, 248, 255],
            background: [27, 29, 36, 255],
            max_width_px: None,
            padding_px: 12,
            face_index: 0,
            letter_spacing_em: 0.0,
            line_height: 1.35,
            wrap_width_px: None,
            align: TextAlign::Left,
        }
    }

    pub fn with_variations(mut self, variations: Vec<(String, f32)>) -> Self {
        self.variations = variations;
        self
    }

    pub fn with_features(mut self, features: Vec<(String, bool)>) -> Self {
        self.features = features;
        self
    }

    pub fn with_colors(mut self, foreground: [u8; 4], background: [u8; 4]) -> Self {
        self.foreground = foreground;
        self.background = background;
        self
    }

    pub fn with_max_width(mut self, max_width_px: Option<u32>) -> Self {
        self.max_width_px = max_width_px;
        self
    }

    pub fn with_padding(mut self, padding_px: u32) -> Self {
        self.padding_px = padding_px;
        self
    }

    pub fn with_letter_spacing(mut self, em: f32) -> Self {
        self.letter_spacing_em = em;
        self
    }

    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    pub fn with_wrap_width(mut self, wrap_width_px: Option<u32>) -> Self {
        self.wrap_width_px = wrap_width_px;
        self
    }

    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub fn with_face_index(mut self, face_index: u32) -> Self {
        self.face_index = face_index;
        self
    }

    /// The same image with `scale` times as many pixels in both directions, for displays that
    /// show more than one pixel per unit of length.
    pub fn scaled(mut self, scale: f32) -> Self {
        let scaled = |px: u32| (px as f32 * scale).round() as u32;
        self.font_size_px *= scale;
        self.padding_px = scaled(self.padding_px);
        self.max_width_px = self.max_width_px.map(scaled);
        self.wrap_width_px = self.wrap_width_px.map(scaled);
        self
    }

    pub fn cache_key(&self) -> SpecimenCacheKey {
        // Exact values: some axes only go from 0 to 1. Normalize `-0.0` so cache hits stay stable.
        let mut sorted_vars: Vec<(String, u32)> = self
            .variations
            .iter()
            .map(|(tag, val)| {
                let bits = if *val == 0.0 {
                    0.0f32.to_bits()
                } else {
                    val.to_bits()
                };
                (tag.clone(), bits)
            })
            .collect();
        sorted_vars.sort();

        let mut sorted_feats: Vec<(String, bool)> = self.features.clone();
        sorted_feats.sort();

        let letter_spacing_bits = if self.letter_spacing_em == 0.0 {
            0.0f32.to_bits()
        } else {
            self.letter_spacing_em.to_bits()
        };
        let line_height_bits = if self.line_height == 0.0 {
            0.0f32.to_bits()
        } else {
            self.line_height.to_bits()
        };

        SpecimenCacheKey {
            font_key: self.font_key.clone(),
            face_index: self.face_index,
            text: self.text.clone(),
            font_size_tenths: (self.font_size_px * 10.0).round() as i32,
            variation_bits: sorted_vars,
            features: sorted_feats,
            foreground: self.foreground,
            background: self.background,
            max_width_px: self.max_width_px,
            padding_px: self.padding_px,
            letter_spacing_bits,
            line_height_bits,
            wrap_width_px: self.wrap_width_px,
            align: self.align,
        }
    }
}

/// Deterministic hashable cache key for [`SpecimenCache`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpecimenCacheKey {
    pub font_key: String,
    pub face_index: u32,
    pub text: String,
    pub font_size_tenths: i32,
    pub variation_bits: Vec<(String, u32)>,
    pub features: Vec<(String, bool)>,
    pub foreground: [u8; 4],
    pub background: [u8; 4],
    pub max_width_px: Option<u32>,
    pub padding_px: u32,
    pub letter_spacing_bits: u32,
    pub line_height_bits: u32,
    pub wrap_width_px: Option<u32>,
    pub align: TextAlign,
}

/// OpenType typographic feature discovered in a font's GSUB/GPOS tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTypeFeatureInfo {
    pub tag: String,
    pub label: String,
    pub default_enabled: bool,
}

/// Variable axis discovered directly from the font's `fvar` table.
#[derive(Debug, Clone, PartialEq)]
pub struct InspectedAxis {
    pub tag: String,
    pub name: Option<String>,
    pub min_value: f32,
    pub default_value: f32,
    pub max_value: f32,
}

/// A ready-made combination of axis values from the font's `fvar` table, such as "Bold".
#[derive(Debug, Clone, PartialEq)]
pub struct NamedInstanceInfo {
    pub name: String,
    /// A value for every axis of the font.
    pub coordinates: Vec<(String, f32)>,
}

/// Supported character group extracted from the font's `cmap` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharsetGroup {
    pub label: String,
    pub sample: String,
}

/// Result of checking whether a font's `cmap` supports all non-whitespace characters in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextCoverage {
    pub supported: Vec<char>,
    pub missing: Vec<char>,
}

impl TextCoverage {
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }
}

/// Structural typographic details extracted from a font binary for the overview modal.
#[derive(Debug, Clone, PartialEq)]
pub struct FontInspection {
    pub glyph_count: u32,
    pub axes: Vec<InspectedAxis>,
    pub named_instances: Vec<NamedInstanceInfo>,
    pub features: Vec<OpenTypeFeatureInfo>,
    pub charset_groups: Vec<CharsetGroup>,
}

/// Rasterized RGBA8 specimen strip plus shaping/rasterization invariants.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedSpecimen {
    pub width: u32,
    pub height: u32,
    /// Shared, so that passing the image on doesn't copy it.
    pub rgba: Bytes,
    pub advance_width_px: f32,
    /// Where a text cursor goes in the image: before each character and after the last one.
    /// Empty if the text has several lines.
    pub caret_stops: Vec<f32>,
    pub glyph_ids: Vec<u32>,
    pub has_notdef: bool,
    pub ink_sum: u64,
    pub clipped: bool,
    pub content_hash: u64,
}

impl RenderedSpecimen {
    pub fn byte_size(&self) -> usize {
        self.rgba.len()
    }
}
