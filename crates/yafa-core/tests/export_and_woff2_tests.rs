mod common;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;

use common::{TestFontSpec, build_test_font, build_zip, write_settled};
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, ExportReport, FamilyManifest, FontFormat, IngestNotice,
    IngestOptions, KnownFonts, LicenseKind, YafaError, YafaPaths, YafaState, export_collection_zip,
    ingest_and_settle_source, ingest_with_options, parse_font_bytes, reconcile_startup,
};
use zip::ZipArchive;

fn test_paths(tmp: &TempDir) -> YafaPaths {
    YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"))
}

/// Wraps an uncompressed payload in a valid RFC 7932 Brotli stream using an uncompressed
/// meta-block followed by an empty last meta-block.
fn brotli_uncompressed(data: &[u8]) -> Vec<u8> {
    assert!(!data.is_empty() && data.len() <= 65536);
    let mlen_minus_1 = (data.len() - 1) as u32;
    // Bit layout (LSB-first):
    // bit 0:     WBITS = 0 (16)
    // bit 1:     ISLAST = 0
    // bits 2..4: MNIBBLES = 00 (4 nibbles = 16-bit MLEN)
    // bits 4..20: MLEN - 1 (16 bits)
    // bit 20:    ISUNCOMPRESSED = 1
    // bits 21..24: 0 padding to byte boundary
    let header_bits: u32 = (mlen_minus_1 << 4) | (1 << 20);
    let mut out = Vec::with_capacity(3 + data.len() + 1);
    out.push((header_bits & 0xff) as u8);
    out.push(((header_bits >> 8) & 0xff) as u8);
    out.push(((header_bits >> 16) & 0xff) as u8);
    out.extend_from_slice(data);
    // Final empty meta-block: ISLAST=1 (bit 0), ISLASTEMPTY=1 (bit 1), zero-padded.
    out.push(0x03);
    out
}

/// Encodes a u32 in WOFF2 UIntBase128 format.
fn push_uint_base128(out: &mut Vec<u8>, value: u32) {
    let mut chunks = Vec::new();
    let mut v = value;
    loop {
        chunks.push((v & 0x7f) as u8);
        v >>= 7;
        if v == 0 {
            break;
        }
    }
    chunks.reverse();
    for (i, chunk) in chunks.iter().enumerate() {
        if i + 1 < chunks.len() {
            out.push(chunk | 0x80);
        } else {
            out.push(*chunk);
        }
    }
}

/// Builds a valid WOFF2 container wrapping a minimal SFNT built by `build_test_font`.
fn build_test_woff2(spec: &TestFontSpec) -> Vec<u8> {
    let sfnt = build_test_font(spec);
    let flavor = &sfnt[0..4];
    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;

    // Parse table records from the SFNT header.
    let mut raw_tables: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(num_tables + 1);
    for i in 0..num_tables {
        let rec_off = 12 + i * 16;
        let tag: [u8; 4] = sfnt[rec_off..rec_off + 4].try_into().unwrap();
        let offset = u32::from_be_bytes([
            sfnt[rec_off + 8],
            sfnt[rec_off + 9],
            sfnt[rec_off + 10],
            sfnt[rec_off + 11],
        ]) as usize;
        let length = u32::from_be_bytes([
            sfnt[rec_off + 12],
            sfnt[rec_off + 13],
            sfnt[rec_off + 14],
            sfnt[rec_off + 15],
        ]) as usize;
        raw_tables.push((tag, sfnt[offset..offset + length].to_vec()));
    }
    // WOFF2 requires `loca` alongside `glyf` (both with null transform version 3).
    if raw_tables.iter().any(|(tag, _)| tag == b"glyf")
        && !raw_tables.iter().any(|(tag, _)| tag == b"loca")
    {
        raw_tables.push((*b"loca", vec![0u8; 4]));
        raw_tables.sort_by_key(|(tag, _)| *tag);
    }

    let num_tables = raw_tables.len();
    let total_sfnt_size: usize = 12
        + 16 * num_tables
        + raw_tables
            .iter()
            .map(|(_, data)| (data.len() + 3) & !3)
            .sum::<usize>();

    let mut table_dir = Vec::new();
    let mut table_stream = Vec::new();
    for (tag, table_bytes) in &raw_tables {
        let length = table_bytes.len() as u32;
        table_stream.extend_from_slice(table_bytes);

        // Known table tags in WOFF2 spec Table 1:
        // 1=head, 5=name, 6=OS/2, 10=glyf, 11=loca, 13=CFF , 63=arbitrary 4-byte tag.
        // For `glyf` (10) and `loca` (11), transform version 3 (0b11 << 6) means null transform.
        // For other tables, transform version 0 means null transform.
        let (known_idx, transform_bits): (u8, u8) = match tag {
            b"head" => (1, 0),
            b"name" => (5, 0),
            b"OS/2" => (6, 0),
            b"glyf" => (10, 3),
            b"loca" => (11, 3),
            b"CFF " => (13, 0),
            _ => (63, 0),
        };
        table_dir.push((transform_bits << 6) | known_idx);
        if known_idx == 63 {
            table_dir.extend_from_slice(tag);
        }
        push_uint_base128(&mut table_dir, length);
    }

    let compressed = brotli_uncompressed(&table_stream);
    let raw_len = 48 + table_dir.len() + compressed.len();
    let total_length = ((raw_len + 3) & !3) as u32;

    let mut out = Vec::with_capacity(total_length as usize);
    out.extend_from_slice(b"wOF2"); // signature
    out.extend_from_slice(flavor); // flavor
    out.extend_from_slice(&total_length.to_be_bytes()); // length
    out.extend_from_slice(&(num_tables as u16).to_be_bytes()); // numTables
    out.extend_from_slice(&0u16.to_be_bytes()); // reserved
    out.extend_from_slice(&(total_sfnt_size as u32).to_be_bytes()); // totalSfntSize
    out.extend_from_slice(&(compressed.len() as u32).to_be_bytes()); // totalCompressedSize
    out.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
    out.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // metaLength
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOrigLength
    out.extend_from_slice(&0u32.to_be_bytes()); // privOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // privLength
    out.extend_from_slice(&table_dir);
    out.extend_from_slice(&compressed);
    out.resize(total_length as usize, 0);
    out
}

#[test]
fn export_collection_zip_bundles_fonts_licenses_readme_and_tracks_missing() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    // Family 1: installed with 2 fonts + LICENSE.txt + manifest + junk file (junk excluded)
    let alpha_dir = paths.family_dir("alpha-sans");
    fs::create_dir_all(&alpha_dir).unwrap();
    let alpha_reg = build_test_font(
        &TestFontSpec::default()
            .with_family("Alpha Sans")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf),
    );
    let alpha_bold = build_test_font(
        &TestFontSpec::default()
            .with_family("Alpha Sans")
            .with_subfamily("Bold")
            .with_weight(700)
            .with_format(FontFormat::Otf),
    );
    let alpha_lic = b"SIL Open Font License, Version 1.1\n";
    fs::write(alpha_dir.join("AlphaSans-Regular.otf"), &alpha_reg).unwrap();
    fs::write(alpha_dir.join("AlphaSans-Bold.otf"), &alpha_bold).unwrap();
    fs::write(alpha_dir.join("LICENSE.txt"), alpha_lic).unwrap();
    fs::write(alpha_dir.join(".DS_Store"), b"junk").unwrap();
    fs::write(alpha_dir.join("notes.txt"), b"not a font or license").unwrap();

    let alpha_manifest = FamilyManifest {
        schema_version: 1,
        slug: "alpha-sans".to_string(),
        name: "Alpha Sans".to_string(),
        source: Some("fontshare".to_string()),
        source_font: None,
        source_version: None,
        source_url: Some("https://example.com/alpha-sans".to_string()),
        designer: Some("Ada Lovelace".to_string()),
        foundry: Some("Alpha Foundry".to_string()),
        license: LicenseKind::Ofl,
        license_text_file: Some("LICENSE.txt".to_string()),
        tags: BTreeSet::new(),
        notes: None,
        details_edited: false,
    };
    alpha_manifest
        .save(&paths.family_manifest("alpha-sans"))
        .unwrap();

    // Family 2: installed with 1 font and no manifest
    let beta_dir = paths.family_dir("beta-mono");
    fs::create_dir_all(&beta_dir).unwrap();
    let beta_reg = build_test_font(
        &TestFontSpec::default()
            .with_family("Beta Mono")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf),
    );
    fs::write(beta_dir.join("BetaMono-Regular.ttf"), &beta_reg).unwrap();

    // Family 3: folder exists, but has no font files (only a stray license) -> missing
    let empty_dir = paths.family_dir("empty-family");
    fs::create_dir_all(&empty_dir).unwrap();
    fs::write(empty_dir.join("LICENSE.txt"), b"orphan license").unwrap();

    // Family 4: not installed at all -> missing
    let mut state = YafaState::default();
    state.add_to_collection("Brand Kit 2026", "alpha-sans");
    state.add_to_collection("Brand Kit 2026", "beta-mono");
    state.add_to_collection("Brand Kit 2026", "empty-family");
    state.add_to_collection("Brand Kit 2026", "ghost-serif");

    let output_zip = tmp.path().join("exports").join("brand-kit.zip");
    // Pre-create an existing file to verify atomic overwrite works cleanly on Windows.
    fs::create_dir_all(output_zip.parent().unwrap()).unwrap();
    fs::write(&output_zip, b"stale zip bytes").unwrap();

    let report = export_collection_zip("Brand Kit 2026", &state, &paths, &output_zip).unwrap();
    assert_eq!(
        report,
        ExportReport {
            families_exported: 2,
            files_exported: 4, // 2 alpha fonts + 1 alpha license + 1 beta font
            missing_families: vec!["empty-family".to_string(), "ghost-serif".to_string()],
        }
    );

    // Inspect ZIP archive contents.
    let file = File::open(&output_zip).unwrap();
    let mut archive = ZipArchive::new(file).unwrap();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        names.push(archive.by_index(i).unwrap().name().unwrap().into_owned());
    }
    assert_eq!(
        names,
        vec![
            "brand-kit-2026/alpha-sans/AlphaSans-Bold.otf",
            "brand-kit-2026/alpha-sans/AlphaSans-Regular.otf",
            "brand-kit-2026/alpha-sans/LICENSE.txt",
            "brand-kit-2026/beta-mono/BetaMono-Regular.ttf",
            "brand-kit-2026/README.txt",
        ]
    );

    let read_entry = |archive: &mut ZipArchive<File>, name: &str| -> Vec<u8> {
        let mut entry = archive.by_name(name).unwrap();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        buf
    };

    assert_eq!(
        read_entry(
            &mut archive,
            "brand-kit-2026/alpha-sans/AlphaSans-Regular.otf"
        ),
        alpha_reg
    );
    assert_eq!(
        read_entry(&mut archive, "brand-kit-2026/alpha-sans/AlphaSans-Bold.otf"),
        alpha_bold
    );
    assert_eq!(
        read_entry(&mut archive, "brand-kit-2026/alpha-sans/LICENSE.txt"),
        alpha_lic
    );
    assert_eq!(
        read_entry(
            &mut archive,
            "brand-kit-2026/beta-mono/BetaMono-Regular.ttf"
        ),
        beta_reg
    );

    let readme = String::from_utf8(read_entry(&mut archive, "brand-kit-2026/README.txt")).unwrap();
    assert!(readme.contains("Brand Kit 2026"));
    assert!(readme.contains("Alpha Sans"));
    assert!(readme.contains("Alpha Foundry"));
    assert!(readme.contains("ofl"));
    assert!(readme.contains("https://example.com/alpha-sans"));
    assert!(readme.contains("beta-mono"));
    assert!(readme.contains("empty-family"));
    assert!(readme.contains("ghost-serif"));

    // Unknown collection returns YafaError::Config.
    let err = export_collection_zip("Does Not Exist", &state, &paths, &output_zip).unwrap_err();
    assert!(matches!(err, YafaError::Config(_)));
}

#[test]
fn woff2_import_is_opt_in_and_converts_otf_ttf_from_file_zip_and_dir() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let otf_woff2 = build_test_woff2(
        &TestFontSpec::default()
            .with_family("Web OTF Sans")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf),
    );
    let ttf_woff2 = build_test_woff2(
        &TestFontSpec::default()
            .with_family("Web TTF Mono")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf),
    );
    let dir_woff2 = build_test_woff2(
        &TestFontSpec::default()
            .with_family("Web Dir Serif")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf),
    );

    let known = KnownFonts::new();

    // 1. Standalone WOFF2 with convert_woff2 = false -> skipped with WebfontSkipped.
    let standalone = tmp.path().join("WebOTF.woff2");
    fs::write(&standalone, &otf_woff2).unwrap();

    let skipped = ingest_with_options(
        &standalone,
        &paths,
        &known,
        &IngestOptions {
            convert_woff2: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(skipped.installed_files.is_empty());
    assert_eq!(skipped.leftovers, vec!["WebOTF.woff2"]);
    assert!(
        skipped
            .notices
            .iter()
            .any(|n| matches!(n, IngestNotice::WebfontSkipped { .. }))
    );

    // 2. Standalone WOFF2 with convert_woff2 = true -> decompressed and saved as .otf.
    let converted = ingest_with_options(
        &standalone,
        &paths,
        &known,
        &IngestOptions {
            convert_woff2: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        converted.leftovers.is_empty(),
        "unexpected leftovers={:?}, notices={:?}",
        converted.leftovers,
        converted.notices
    );
    assert_eq!(converted.consumed, vec!["WebOTF.woff2"]);
    let installed_otf = paths.family_dir("web-otf-sans").join("WebOTF.otf");
    assert!(installed_otf.exists());
    let parsed_otf = parse_font_bytes(&fs::read(&installed_otf).unwrap()).unwrap();
    assert_eq!(parsed_otf[0].family_name, "Web OTF Sans");
    assert_eq!(parsed_otf[0].format, FontFormat::Otf);

    // 3. ZIP containing TTF-flavored .woff2, corrupt .woff2, and .woff (v1).
    let zip_bytes = build_zip(&[
        ("fonts/WebTTF.woff2", &ttf_woff2),
        ("fonts/broken.woff2", b"wOF2-corrupt-bytes"),
        ("fonts/legacy.woff", b"wOFF-legacy"),
    ]);
    let zip_path = tmp.path().join("webfonts.zip");
    fs::write(&zip_path, &zip_bytes).unwrap();

    let zip_report = ingest_with_options(
        &zip_path,
        &paths,
        &known,
        &IngestOptions {
            convert_woff2: true,
            ..Default::default()
        },
    )
    .unwrap();
    let installed_ttf = paths.family_dir("web-ttf-mono").join("WebTTF.ttf");
    assert!(installed_ttf.exists());
    let parsed_ttf = parse_font_bytes(&fs::read(&installed_ttf).unwrap()).unwrap();
    assert_eq!(parsed_ttf[0].family_name, "Web TTF Mono");
    assert_eq!(parsed_ttf[0].format, FontFormat::Ttf);
    assert!(
        zip_report
            .notices
            .iter()
            .any(|n| matches!(n, IngestNotice::CorruptFontSkipped { path, .. } if path == "fonts/broken.woff2"))
    );
    assert!(zip_report.notices.iter().any(
        |n| matches!(n, IngestNotice::WebfontSkipped { path } if path == "fonts/legacy.woff")
    ));
    assert_eq!(zip_report.consumed, vec!["fonts/WebTTF.woff2"]);
    assert_eq!(
        zip_report.leftovers,
        vec!["fonts/broken.woff2", "fonts/legacy.woff"]
    );

    // 4. Directory containing a valid .woff2.
    let src_dir = tmp.path().join("webdir");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("WebDir.woff2"), &dir_woff2).unwrap();

    let dir_report = ingest_with_options(
        &src_dir,
        &paths,
        &known,
        &IngestOptions {
            convert_woff2: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(dir_report.leftovers.is_empty());
    assert!(
        paths
            .family_dir("web-dir-serif")
            .join("WebDir.otf")
            .exists()
    );
}

#[test]
fn reconcile_and_settle_respect_convert_woff2_preference() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let valid_woff2 = build_test_woff2(
        &TestFontSpec::default()
            .with_family("Inbox Woff")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf),
    );
    let settle_woff2 = build_test_woff2(
        &TestFontSpec::default()
            .with_family("Settled Woff")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf),
    );

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    assert!(!state.preferences.convert_woff2_on_import);

    // Enable WOFF2 conversion in preferences, verify TOML round-trip & apply_edit.
    let before = state.clone();
    state.preferences.convert_woff2_on_import = true;
    state.save(&paths.state_file).unwrap();
    let reloaded = YafaState::load(&paths.state_file).unwrap();
    assert!(reloaded.preferences.convert_woff2_on_import);
    let mut merged = before.clone();
    merged.apply_edit(&before, &state);
    assert!(merged.preferences.convert_woff2_on_import);

    // Drop valid + corrupt .woff2 in inbox and reconcile.
    let valid_inbox = paths.inbox.join("InboxWoff.woff2");
    let corrupt_inbox = paths.inbox.join("Broken.woff2");
    write_settled(&valid_inbox, &valid_woff2);
    write_settled(&corrupt_inbox, b"wOF2-broken");

    let report = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert!(!valid_inbox.exists());
    assert!(!corrupt_inbox.exists());
    assert!(
        paths
            .family_dir("inbox-woff")
            .join("InboxWoff.otf")
            .exists()
    );
    assert!(paths.inbox.join("_skipped").join("Broken.woff2").exists());
    assert!(report.ingested_families.contains("inbox-woff"));

    // Verify ingest_and_settle_source directly.
    let ext_woff2 = tmp.path().join("SettledWoff.woff2");
    fs::write(&ext_woff2, &settle_woff2).unwrap();
    let (rep, issues) = ingest_and_settle_source(
        &ext_woff2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &IngestOptions {
            convert_woff2: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert!(issues.is_empty());
    assert_eq!(rep.installed_files.len(), 1);
    assert!(
        paths
            .family_dir("settled-woff")
            .join("SettledWoff.ttf")
            .exists()
    );
    assert!(ext_woff2.exists());
}
