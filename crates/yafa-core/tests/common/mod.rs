#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

use yafa_core::{FontFormat, FontStyle};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone)]
pub struct TestAxis {
    pub tag: [u8; 4],
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

#[derive(Debug, Clone)]
pub struct TestFontSpec {
    pub family: String,
    pub subfamily: String,
    pub typographic_family: Option<String>,
    pub typographic_subfamily: Option<String>,
    pub full_name: Option<String>,
    pub postscript_name: Option<String>,
    pub designer: Option<String>,
    pub manufacturer: Option<String>,
    pub license: Option<String>,
    pub license_url: Option<String>,
    pub version: Option<String>,
    pub format: FontFormat,
    pub weight: u16,
    pub width_class: u16,
    pub style: FontStyle,
    pub axes: Vec<TestAxis>,
}

impl Default for TestFontSpec {
    fn default() -> Self {
        Self {
            family: "Test Sans".to_string(),
            subfamily: "Regular".to_string(),
            typographic_family: None,
            typographic_subfamily: None,
            full_name: None,
            postscript_name: None,
            designer: Some("Ada Lovelace".to_string()),
            manufacturer: Some("Yafa Foundry".to_string()),
            license: None,
            license_url: None,
            version: Some("Version 1.000".to_string()),
            format: FontFormat::Ttf,
            weight: 400,
            width_class: 5,
            style: FontStyle::Normal,
            axes: Vec::new(),
        }
    }
}

impl TestFontSpec {
    pub fn with_family(mut self, name: &str) -> Self {
        self.family = name.to_string();
        self
    }

    pub fn with_subfamily(mut self, name: &str) -> Self {
        self.subfamily = name.to_string();
        self
    }

    pub fn with_format(mut self, format: FontFormat) -> Self {
        self.format = format;
        self
    }

    pub fn with_weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    pub fn with_style(mut self, style: FontStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_designer(mut self, designer: &str) -> Self {
        self.designer = Some(designer.to_string());
        self
    }

    pub fn with_license(mut self, license: &str) -> Self {
        self.license = Some(license.to_string());
        self
    }

    pub fn with_typographic(mut self, family: &str, subfamily: &str) -> Self {
        self.typographic_family = Some(family.to_string());
        self.typographic_subfamily = Some(subfamily.to_string());
        self
    }

    pub fn with_axis(
        mut self,
        tag: &[u8; 4],
        name: &str,
        min: f32,
        default: f32,
        max: f32,
    ) -> Self {
        self.axes.push(TestAxis {
            tag: *tag,
            name: name.to_string(),
            min,
            default,
            max,
        });
        self
    }
}

/// Builds a minimal valid SFNT binary (`.ttf` or `.otf`) readable by `skrifa`.
pub fn build_test_font(spec: &TestFontSpec) -> Vec<u8> {
    let tables = build_tables(spec);
    let sfnt_version: [u8; 4] = match spec.format {
        FontFormat::Ttf => [0x00, 0x01, 0x00, 0x00],
        FontFormat::Otf => *b"OTTO",
    };

    let num_tables = tables.len() as u16;
    let header_len = 12 + 16 * tables.len();
    let mut out = Vec::with_capacity(header_len + 512);
    out.extend_from_slice(&sfnt_version);
    push_u16(&mut out, num_tables);
    push_u16(&mut out, 0); // searchRange
    push_u16(&mut out, 0); // entrySelector
    push_u16(&mut out, 0); // rangeShift

    let mut offset = header_len as u32;
    let mut payloads = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        push_u32(&mut out, 0); // checksum
        push_u32(&mut out, offset);
        push_u32(&mut out, data.len() as u32);

        let padded_len = (data.len() + 3) & !3;
        payloads.push((data, padded_len));
        offset += padded_len as u32;
    }

    for (data, padded_len) in payloads {
        out.extend_from_slice(data);
        out.resize(out.len() + (padded_len - data.len()), 0);
    }

    out
}

/// Builds a valid multi-face OpenType Collection (`.ttc`) containing all provided specs.
pub fn build_test_ttc(specs: &[TestFontSpec]) -> Vec<u8> {
    let face_tables: Vec<_> = specs.iter().map(build_tables).collect();
    let num_fonts = specs.len();

    let ttc_header_len = 12 + 4 * num_fonts;
    let mut dir_offsets = Vec::with_capacity(num_fonts);
    let mut cursor = ttc_header_len;
    for tables in &face_tables {
        dir_offsets.push(cursor as u32);
        cursor += 12 + 16 * tables.len();
    }

    let mut table_data_section = Vec::new();
    let mut table_offsets: Vec<Vec<(u32, u32)>> = Vec::with_capacity(num_fonts);
    for tables in &face_tables {
        let mut offsets = Vec::with_capacity(tables.len());
        for (_, data) in tables {
            let abs_offset = (cursor + table_data_section.len()) as u32;
            let len = data.len() as u32;
            let padded_len = (data.len() + 3) & !3;
            table_data_section.extend_from_slice(data);
            table_data_section.resize(table_data_section.len() + (padded_len - data.len()), 0);
            offsets.push((abs_offset, len));
        }
        table_offsets.push(offsets);
    }

    let mut out = Vec::with_capacity(cursor + table_data_section.len());
    out.extend_from_slice(b"ttcf");
    push_u16(&mut out, 1); // majorVersion
    push_u16(&mut out, 0); // minorVersion
    push_u32(&mut out, num_fonts as u32);
    for dir_off in dir_offsets {
        push_u32(&mut out, dir_off);
    }

    for (idx, tables) in face_tables.iter().enumerate() {
        let sfnt_version: [u8; 4] = match specs[idx].format {
            FontFormat::Ttf => [0x00, 0x01, 0x00, 0x00],
            FontFormat::Otf => *b"OTTO",
        };
        out.extend_from_slice(&sfnt_version);
        push_u16(&mut out, tables.len() as u16);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);

        for (t_idx, (tag, _)) in tables.iter().enumerate() {
            let (abs_offset, len) = table_offsets[idx][t_idx];
            out.extend_from_slice(tag);
            push_u32(&mut out, 0);
            push_u32(&mut out, abs_offset);
            push_u32(&mut out, len);
        }
    }

    out.extend_from_slice(&table_data_section);
    out
}

/// Builds an in-memory ZIP archive with the given `(entry_path, bytes)` pairs.
pub fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buf);
        let options = SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer.start_file(*name, options).expect("start zip entry");
            writer.write_all(bytes).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    buf.into_inner()
}

fn build_tables(spec: &TestFontSpec) -> Vec<([u8; 4], Vec<u8>)> {
    let mut tables = Vec::new();

    match spec.format {
        FontFormat::Otf => tables.push((*b"CFF ", vec![1, 0, 4, 1])),
        FontFormat::Ttf => tables.push((*b"glyf", vec![0, 0, 0, 0])),
    }
    tables.push((*b"OS/2", build_os2_table(spec)));
    if !spec.axes.is_empty() {
        tables.push((*b"fvar", build_fvar_table(&spec.axes)));
    }
    tables.push((*b"head", build_head_table()));
    tables.push((*b"name", build_name_table(spec)));

    // SFNT directory records must be sorted ascending by 4-byte tag.
    tables.sort_by_key(|(tag, _)| *tag);
    tables
}

fn build_head_table() -> Vec<u8> {
    let mut buf = vec![0u8; 54];
    write_u16(&mut buf, 0, 1); // majorVersion
    write_u16(&mut buf, 2, 0); // minorVersion
    write_u32(&mut buf, 12, 0x5F0F_3CF5); // magicNumber
    write_u16(&mut buf, 18, 1000); // unitsPerEm
    buf
}

fn build_os2_table(spec: &TestFontSpec) -> Vec<u8> {
    let mut buf = vec![0u8; 96];
    write_u16(&mut buf, 0, 4); // version
    write_u16(&mut buf, 4, spec.weight); // usWeightClass
    write_u16(&mut buf, 6, spec.width_class); // usWidthClass
    let fs_selection: u16 = match spec.style {
        FontStyle::Normal => 0x0040,  // REGULAR
        FontStyle::Italic => 0x0001,  // ITALIC
        FontStyle::Oblique => 0x0200, // OBLIQUE
    };
    write_u16(&mut buf, 62, fs_selection);
    buf
}

fn build_fvar_table(axes: &[TestAxis]) -> Vec<u8> {
    let axis_count = axes.len() as u16;
    let mut buf = Vec::with_capacity(16 + axes.len() * 20);
    push_u16(&mut buf, 1); // majorVersion
    push_u16(&mut buf, 0); // minorVersion
    push_u16(&mut buf, 16); // axesArrayOffset
    push_u16(&mut buf, 2); // reserved
    push_u16(&mut buf, axis_count);
    push_u16(&mut buf, 20); // axisSize
    push_u16(&mut buf, 0); // instanceCount
    push_u16(&mut buf, 4 + 4 * axis_count); // instanceSize

    for (idx, axis) in axes.iter().enumerate() {
        buf.extend_from_slice(&axis.tag);
        push_i32(&mut buf, to_fixed_16_16(axis.min));
        push_i32(&mut buf, to_fixed_16_16(axis.default));
        push_i32(&mut buf, to_fixed_16_16(axis.max));
        push_u16(&mut buf, 0); // flags
        push_u16(&mut buf, 256 + idx as u16); // axisNameID
    }
    buf
}

fn build_name_table(spec: &TestFontSpec) -> Vec<u8> {
    let mut entries: Vec<(u16, &str)> = vec![(1, &spec.family), (2, &spec.subfamily)];
    if let Some(v) = &spec.full_name {
        entries.push((4, v));
    }
    if let Some(v) = &spec.version {
        entries.push((5, v));
    }
    if let Some(v) = &spec.postscript_name {
        entries.push((6, v));
    }
    if let Some(v) = &spec.manufacturer {
        entries.push((8, v));
    }
    if let Some(v) = &spec.designer {
        entries.push((9, v));
    }
    if let Some(v) = &spec.license {
        entries.push((13, v));
    }
    if let Some(v) = &spec.license_url {
        entries.push((14, v));
    }
    if let Some(v) = &spec.typographic_family {
        entries.push((16, v));
    }
    if let Some(v) = &spec.typographic_subfamily {
        entries.push((17, v));
    }
    for (idx, axis) in spec.axes.iter().enumerate() {
        entries.push((256 + idx as u16, &axis.name));
    }

    entries.sort_by_key(|(id, _)| *id);

    let count = entries.len() as u16;
    let storage_offset = 6 + 12 * entries.len() as u16;

    let mut string_data = Vec::new();
    let mut records = Vec::with_capacity(entries.len() * 12);
    for (name_id, text) in entries {
        let offset = string_data.len() as u16;
        for unit in text.encode_utf16() {
            push_u16(&mut string_data, unit);
        }
        let length = (string_data.len() as u16) - offset;

        push_u16(&mut records, 3); // platformID = Windows
        push_u16(&mut records, 1); // encodingID = Unicode BMP
        push_u16(&mut records, 0x0409); // languageID = en-US
        push_u16(&mut records, name_id);
        push_u16(&mut records, length);
        push_u16(&mut records, offset);
    }

    let mut buf = Vec::with_capacity(6 + records.len() + string_data.len());
    push_u16(&mut buf, 0); // format
    push_u16(&mut buf, count);
    push_u16(&mut buf, storage_offset);
    buf.extend_from_slice(&records);
    buf.extend_from_slice(&string_data);
    buf
}

fn to_fixed_16_16(val: f32) -> i32 {
    (val * 65536.0).round() as i32
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn write_u16(buf: &mut [u8], offset: usize, v: u16) {
    buf[offset..offset + 2].copy_from_slice(&v.to_be_bytes());
}

fn write_u32(buf: &mut [u8], offset: usize, v: u32) {
    buf[offset..offset + 4].copy_from_slice(&v.to_be_bytes());
}

/// Writes a file that looks like it was finished a while ago. Platforms without mandatory
/// file locks leave freshly modified files alone because they may still be copied.
pub fn write_settled(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}
