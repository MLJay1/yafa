mod common;

use std::fs;
use std::path::Path;

use common::{TestFontSpec, build_test_font, build_zip};
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, FamilyDetails, FamilyManifest, FontFormat, IngestNotice,
    IngestOptions, IssueSeverity, LicenseKind, YafaPaths, YafaState, ingest_and_settle_source,
    reconcile_startup,
};

fn test_paths(tmp: &TempDir) -> YafaPaths {
    YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"))
}

#[test]
fn reconciles_adversarial_zip_with_dedupe_and_cleanup() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    // Static dual-format pair: should keep .otf, skip .ttf
    let static_ttf = build_test_font(
        &TestFontSpec::default()
            .with_family("Editorial Pair")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf)
            .with_designer("Studio A"),
    );
    let static_otf = build_test_font(
        &TestFontSpec::default()
            .with_family("Editorial Pair")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf)
            .with_designer("Studio A"),
    );

    // Variable dual-format pair: should keep .ttf, skip .otf
    let var_ttf = build_test_font(
        &TestFontSpec::default()
            .with_family("Flex Variable")
            .with_subfamily("Regular")
            .with_format(FontFormat::Ttf)
            .with_axis(b"wght", "Weight", 100.0, 400.0, 900.0),
    );
    let var_otf = build_test_font(
        &TestFontSpec::default()
            .with_family("Flex Variable")
            .with_subfamily("Regular")
            .with_format(FontFormat::Otf)
            .with_axis(b"wght", "Weight", 100.0, 400.0, 900.0),
    );

    let license_bytes = b"SIL Open Font License, Version 1.1\nhttps://scripts.sil.org/OFL";
    let zip_bytes = build_zip(&[
        ("__MACOSX/._ghost.ttf", b"junk"),
        (".DS_Store", b"junk"),
        ("Thumbs.db", b"junk"),
        ("../evil.ttf", &static_ttf),
        ("pack/LICENSE.txt", license_bytes),
        ("pack/EditorialPair-Regular.ttf", &static_ttf),
        ("pack/EditorialPair-Regular.otf", &static_otf),
        ("pack/FlexVariable-VF.ttf", &var_ttf),
        ("pack/FlexVariable-VF.otf", &var_otf),
        ("pack/webfont.woff2", b"wOF2fake"),
        ("pack/corrupt.ttf", b"not-a-font"),
    ]);

    let zip_path = paths.inbox.join("bundle.zip");
    common::write_settled(&zip_path, &zip_bytes);

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();

    let report = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    // The archive also holds files that were not imported, so it is set aside, not deleted.
    assert!(!zip_path.exists());
    assert_eq!(
        fs::read(paths.inbox.join("_skipped").join("bundle.zip")).unwrap(),
        zip_bytes
    );
    // Zip slip path must not exist outside library.
    assert!(!paths.library.join("evil.ttf").exists());
    assert!(!tmp.path().join("evil.ttf").exists());

    // Static kept .otf, Variable kept .ttf.
    let editorial_dir = paths.family_dir("editorial-pair");
    assert!(editorial_dir.join("EditorialPair-Regular.otf").exists());
    assert!(!editorial_dir.join("EditorialPair-Regular.ttf").exists());
    assert!(editorial_dir.join("LICENSE.txt").exists());

    let flex_dir = paths.family_dir("flex-variable");
    assert!(flex_dir.join("FlexVariable-VF.ttf").exists());
    assert!(!flex_dir.join("FlexVariable-VF.otf").exists());
    assert!(flex_dir.join("LICENSE.txt").exists());

    // License inferred from LICENSE.txt.
    let manifest = FamilyManifest::load(&paths.family_manifest("editorial-pair")).unwrap();
    assert_eq!(manifest.license, LicenseKind::Ofl);
    assert_eq!(manifest.license_text_file.as_deref(), Some("LICENSE.txt"));

    // Expected notices emitted.
    let dual_dedupe_count = report
        .notices
        .iter()
        .filter(|n| matches!(n, IngestNotice::DualFormatDeduped { .. }))
        .count();
    assert_eq!(dual_dedupe_count, 2);
    assert!(
        report
            .notices
            .iter()
            .any(|n| matches!(n, IngestNotice::WebfontSkipped { .. }))
    );
    assert!(
        report
            .notices
            .iter()
            .any(|n| matches!(n, IngestNotice::CorruptFontSkipped { .. }))
    );
    assert!(
        report
            .notices
            .iter()
            .any(|n| matches!(n, IngestNotice::UnsafeArchivePathSkipped { .. }))
    );

    // Second run with no changes skips re-parsing all files.
    let second = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert_eq!(second.indexed_new_or_updated, 0);
    assert_eq!(second.unchanged_skipped, 2);
}

#[test]
fn auto_ingests_loose_file_in_library_and_skips_exact_duplicates() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let font_bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Loose Drop")
            .with_subfamily("Regular"),
    );

    let loose_path = paths.library.join("LooseDrop-Regular.ttf");
    fs::write(&loose_path, &font_bytes).unwrap();
    // Unrelated non-font file in library/ should remain untouched.
    let readme_path = paths.library.join("README.txt");
    fs::write(&readme_path, b"keep me").unwrap();

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();

    let report = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert!(!loose_path.exists());
    assert!(readme_path.exists());
    assert!(
        paths
            .family_dir("loose-drop")
            .join("LooseDrop-Regular.ttf")
            .exists()
    );
    assert_eq!(report.indexed_new_or_updated, 1);

    // Dropping exact SHA-256 duplicate into inbox should be silently skipped.
    fs::write(paths.inbox.join("copy.ttf"), &font_bytes).unwrap();
    let dup_report =
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert_eq!(dup_report.duplicates_skipped, 1);
    assert!(dup_report.collisions.is_empty());
    assert!(!paths.inbox.join("copy.ttf").exists());
}

#[test]
fn handles_filename_collisions_under_prompt_skip_and_overwrite() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let v1 = build_test_font(
        &TestFontSpec::default()
            .with_family("Collide Sans")
            .with_subfamily("Regular")
            .with_designer("Designer v1"),
    );
    let v2 = build_test_font(
        &TestFontSpec::default()
            .with_family("Collide Sans")
            .with_subfamily("Regular")
            .with_designer("Designer v2"),
    );

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();

    fs::write(paths.inbox.join("CollideSans-Regular.ttf"), &v1).unwrap();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    let installed = paths
        .family_dir("collide-sans")
        .join("CollideSans-Regular.ttf");
    assert_eq!(fs::read(&installed).unwrap(), v1);

    // Prompt: keeps existing file, records collision, preserves inbox file.
    let inbox_v2 = paths.inbox.join("CollideSans-Regular.ttf");
    fs::write(&inbox_v2, &v2).unwrap();
    let prompt_report =
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert_eq!(prompt_report.collisions.len(), 1);
    assert_eq!(fs::read(&installed).unwrap(), v1);
    assert!(inbox_v2.exists());

    // Skip: leaves existing file untouched, does not record collision prompt.
    let skip_report =
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Skip).unwrap();
    assert!(skip_report.collisions.is_empty());
    assert_eq!(fs::read(&installed).unwrap(), v1);

    // Overwrite: does nothing without a place for the old file.
    fs::write(&inbox_v2, &v2).unwrap();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Overwrite).unwrap();
    assert_eq!(fs::read(&installed).unwrap(), v1);
    assert!(inbox_v2.exists());

    // Otherwise, it receives the old file before the new one takes its place.
    let trash = tmp.path().join("trash.ttf");
    let discard = |file: &Path| fs::rename(file, &trash).map_err(|err| err.to_string());
    let overwrite = IngestOptions {
        discard: Some(&discard),
        ..options(CollisionPolicy::Overwrite, "inbox")
    };
    let mut known = db.known_font_paths(&paths.library).unwrap();
    ingest_and_settle_source(&inbox_v2, &paths, &mut known, &overwrite, true).unwrap();
    assert_eq!(fs::read(&installed).unwrap(), v2);
    assert_eq!(fs::read(&trash).unwrap(), v1);
    assert!(!inbox_v2.exists());
}

#[test]
fn deletion_prunes_sqlite_fts_but_keeps_active_entries() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Temporary Serif")
            .with_subfamily("Regular"),
    );

    fs::write(paths.inbox.join("TempSerif.ttf"), &bytes).unwrap();
    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    state.set_family_active("temporary-serif", true);
    assert_eq!(db.list_all_families().unwrap().len(), 1);

    // Delete font file directly from disk.
    fs::remove_file(paths.family_dir("temporary-serif").join("TempSerif.ttf")).unwrap();

    let report = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert_eq!(report.removed_files, vec!["temporary-serif/TempSerif.ttf"]);
    assert_eq!(report.removed_families, vec!["temporary-serif"]);
    assert!(!report.state_modified);
    assert_eq!(report.missing_active_entries, vec!["temporary-serif"]);
    assert!(state.active.contains_key("temporary-serif"));
    assert!(db.list_all_families().unwrap().is_empty());
}

#[test]
fn reconcile_respects_activate_on_install_preference_and_syncs_custom_tags() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let font_a = build_test_font(
        &TestFontSpec::default()
            .with_family("Auto Active Sans")
            .with_subfamily("Regular"),
    );
    let font_b = build_test_font(
        &TestFontSpec::default()
            .with_family("Manual Inactive Sans")
            .with_subfamily("Regular"),
    );

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    assert!(state.preferences.activate_on_install);

    // With activate_on_install = true (default), newly ingested inbox font activates automatically.
    fs::write(paths.inbox.join("AutoActive.ttf"), &font_a).unwrap();
    let rep_a = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert!(rep_a.state_modified);
    assert!(state.active.contains_key("auto-active-sans"));

    // With activate_on_install = false, newly ingested inbox font stays inactive.
    state.preferences.activate_on_install = false;
    fs::write(paths.inbox.join("ManualInactive.ttf"), &font_b).unwrap();
    let rep_b = reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    assert!(!state.active.contains_key("manual-inactive-sans"));
    assert_eq!(rep_b.ingested_families.len(), 1);

    // Adding a custom tag in yafa.toml should sync into FTS on next reconcile even without file changes.
    state.add_custom_tag("auto-active-sans", "brand-hero");
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    let hits = db
        .search_local_families(&yafa_core::SearchQuery {
            text: Some("brand".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].slug, "auto-active-sans");

    // Removing the last custom tag must also clear it from cache.db and FTS on next reconcile.
    state.remove_custom_tag("auto-active-sans", "brand-hero");
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
    let after_remove = db
        .search_local_families(&yafa_core::SearchQuery {
            text: Some("brand".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(after_remove.is_empty());
}

#[test]
fn intra_batch_filename_collisions_preserve_both_fonts() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let regular = build_test_font(
        &TestFontSpec::default()
            .with_family("Twin Name")
            .with_subfamily("Regular"),
    );
    let bold = build_test_font(
        &TestFontSpec::default()
            .with_family("Twin Name")
            .with_subfamily("Bold"),
    );
    let zip_bytes = build_zip(&[("regular/Font.ttf", &regular), ("bold/Font.ttf", &bold)]);
    let zip_path = paths.inbox.join("twin.zip");
    common::write_settled(&zip_path, &zip_bytes);

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    let report =
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Overwrite).unwrap();
    assert!(report.collisions.is_empty());
    let files = db.list_family_files("twin-name").unwrap();
    assert_eq!(files.len(), 2, "both intra-batch fonts must be preserved");
}

#[test]
fn fontshare_license_file_is_recognized_and_kept() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let font = build_test_font(&TestFontSpec::default().with_family("Clash Test"));
    let zip_bytes = build_zip(&[
        ("Clash_Complete/Fonts/OTF/Clash.otf", &font),
        (
            "Clash_Complete/License/FFL.txt",
            b"Fontshare\n\nITF Free Font License (FFL)\nVersion 2.0\n\nNotice to User\n\n\
              Indian Type Foundry designs, produces and distributes font software",
        ),
    ]);
    let zip_path = paths.inbox.join("clash.zip");
    common::write_settled(&zip_path, &zip_bytes);

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    let manifest = FamilyManifest::load(&paths.family_manifest("clash-test")).unwrap();
    assert_eq!(manifest.license, LicenseKind::ItfFree);
    assert!(paths.family_dir("clash-test").join("FFL.txt").exists());
    // Everything in the archive was imported, so nothing is left to set aside.
    assert!(!paths.inbox.join("_skipped").join("clash.zip").exists());
}

#[test]
fn edits_to_family_toml_are_picked_up_without_a_font_change() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    let dir = paths.family_dir("lato");
    fs::create_dir_all(&dir).unwrap();
    let font = build_test_font(&TestFontSpec::default().with_family("Lato"));
    fs::write(dir.join("Lato.ttf"), font).unwrap();
    let mut scan = |db: &mut CacheDb| {
        reconcile_startup(&paths, db, &mut state, CollisionPolicy::Prompt).unwrap()
    };
    let family = |db: &CacheDb| db.list_all_families().unwrap().remove(0);
    scan(&mut db);
    rusqlite::Connection::open(&paths.cache_db)
        .unwrap()
        .execute("UPDATE local_families SET updated_at = 5", [])
        .unwrap();

    let manifest_path = paths.family_manifest("lato");
    let mut manifest = FamilyManifest::load(&manifest_path).unwrap();
    manifest.name = "Lato Renamed".into();
    manifest.license = LicenseKind::Ofl;
    manifest.save(&manifest_path).unwrap();
    let report = scan(&mut db);
    assert_eq!(report.indexed_new_or_updated, 0);
    let second = family(&db);
    assert_eq!(
        (second.name.as_str(), second.license),
        ("Lato Renamed", LicenseKind::Ofl)
    );
    assert_eq!(second.updated_at, 5, "sorted by font date");

    // A file with a mistake is reported every time, and the last good version stays.
    fs::write(&manifest_path, "name = ").unwrap();
    for _ in 0..2 {
        assert_eq!(scan(&mut db).issues.len(), 1);
        assert_eq!(family(&db).name, "Lato Renamed");
    }
    manifest.save(&manifest_path).unwrap();
    assert!(scan(&mut db).issues.is_empty());
}

#[test]
fn collision_policy_keep_both_preserves_existing_and_numbers_new_versions() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let v1 = build_test_font(
        &TestFontSpec::default()
            .with_family("Dual Version")
            .with_subfamily("Regular")
            .with_designer("Designer v1"),
    );
    let v2 = build_test_font(
        &TestFontSpec::default()
            .with_family("Dual Version")
            .with_subfamily("Regular")
            .with_designer("Designer v2"),
    );
    let v3 = build_test_font(
        &TestFontSpec::default()
            .with_family("Dual Version")
            .with_subfamily("Regular")
            .with_designer("Designer v3"),
    );

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();

    fs::write(paths.inbox.join("DualVersion-Regular.ttf"), &v1).unwrap();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    let family_dir = paths.family_dir("dual-version");
    let first = family_dir.join("DualVersion-Regular.ttf");
    assert_eq!(fs::read(&first).unwrap(), v1);

    // Second version under KeepBoth writes "(2)" copy and consumes inbox source.
    let inbox_v2 = paths.inbox.join("DualVersion-Regular.ttf");
    fs::write(&inbox_v2, &v2).unwrap();
    let (rep2, issues2) = ingest_and_settle_source(
        &inbox_v2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::KeepBoth, "inbox"),
        true,
    )
    .unwrap();
    assert!(issues2.is_empty(), "{issues2:?}");
    assert!(rep2.collisions.is_empty());
    assert!(!inbox_v2.exists());
    let second = family_dir.join("DualVersion-Regular (2).ttf");
    assert_eq!(rep2.installed_files, vec![second.clone()]);
    assert!(rep2.touched_families.contains("dual-version"));
    assert_eq!(rep2.installed_hashes.len(), 1);
    assert_eq!(fs::read(&first).unwrap(), v1);
    assert_eq!(fs::read(&second).unwrap(), v2);

    // Third distinct version under KeepBoth writes "(3)" copy.
    let inbox_v3 = paths.inbox.join("DualVersion-Regular.ttf");
    fs::write(&inbox_v3, &v3).unwrap();
    let (rep3, issues3) = ingest_and_settle_source(
        &inbox_v3,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::KeepBoth, "inbox"),
        true,
    )
    .unwrap();
    assert!(issues3.is_empty(), "{issues3:?}");
    assert!(!inbox_v3.exists());
    let third = family_dir.join("DualVersion-Regular (3).ttf");
    assert_eq!(rep3.installed_files, vec![third.clone()]);
    assert_eq!(fs::read(&first).unwrap(), v1);
    assert_eq!(fs::read(&second).unwrap(), v2);
    assert_eq!(fs::read(&third).unwrap(), v3);

    // Re-ingesting exact copy of v2 is detected as a duplicate, not a "(4)" copy.
    let dup_v2 = paths.inbox.join("DualVersion-Regular.ttf");
    fs::write(&dup_v2, &v2).unwrap();
    let (rep_dup, issues_dup) = ingest_and_settle_source(
        &dup_v2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::KeepBoth, "inbox"),
        true,
    )
    .unwrap();
    assert!(issues_dup.is_empty(), "{issues_dup:?}");
    assert_eq!(rep_dup.duplicates_skipped, 1);
    assert!(rep_dup.installed_files.is_empty());
    assert!(!family_dir.join("DualVersion-Regular (4).ttf").exists());
}

/// Files that are replaced are gone, unlike in the app.
fn options(policy: CollisionPolicy, source_label: &str) -> IngestOptions<'_> {
    IngestOptions {
        policy,
        discard: Some(&|file| fs::remove_file(file).map_err(|err| err.to_string())),
        source_label: Some(source_label),
        ..Default::default()
    }
}

#[test]
fn ingest_and_settle_source_never_deletes_or_moves_external_files() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();

    let external_dir = tmp.path().join("Desktop");
    fs::create_dir_all(&external_dir).unwrap();

    let valid_bytes = build_test_font(
        &TestFontSpec::default()
            .with_family("Drag Drop Sans")
            .with_subfamily("Regular"),
    );
    let valid_path = external_dir.join("DragDrop.ttf");
    fs::write(&valid_path, &valid_bytes).unwrap();

    let webfont_path = external_dir.join("WebOnly.woff2");
    fs::write(&webfont_path, b"wOF2fake").unwrap();

    let corrupt_path = external_dir.join("Broken.ttf");
    fs::write(&corrupt_path, b"not-a-valid-font").unwrap();

    let notes_path = external_dir.join("readme.pdf");
    fs::write(&notes_path, b"%PDF-1.7").unwrap();

    let broken_zip_path = external_dir.join("damaged.zip");
    fs::write(&broken_zip_path, b"PK\x03\x04corrupt").unwrap();

    // 1. Valid font imported, external file untouched.
    let (rep_valid, issues_valid) = ingest_and_settle_source(
        &valid_path,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "drag-drop"),
        false,
    )
    .unwrap();
    assert_eq!(rep_valid.installed_files.len(), 1);
    assert!(issues_valid.is_empty(), "{issues_valid:?}");
    assert_eq!(fs::read(&valid_path).unwrap(), valid_bytes);
    assert!(
        paths
            .family_dir("drag-drop-sans")
            .join("DragDrop.ttf")
            .exists()
    );

    // 2. Webfont reported as warning issue, external file untouched and not moved to _skipped.
    let (rep_web, issues_web) = ingest_and_settle_source(
        &webfont_path,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "drag-drop"),
        false,
    )
    .unwrap();
    assert!(rep_web.installed_files.is_empty());
    assert_eq!(issues_web.len(), 1);
    assert_eq!(issues_web[0].severity, IssueSeverity::Warning);
    assert_eq!(issues_web[0].subject, "WebOnly.woff2");
    assert!(issues_web[0].detail.contains(".woff2"));
    assert_eq!(fs::read(&webfont_path).unwrap(), b"wOF2fake");
    assert!(!paths.inbox.join("_skipped").exists());

    // 3. Corrupt font reported as warning issue, external file untouched.
    let (_, issues_corrupt) = ingest_and_settle_source(
        &corrupt_path,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "drag-drop"),
        false,
    )
    .unwrap();
    assert_eq!(issues_corrupt.len(), 1);
    assert_eq!(issues_corrupt[0].severity, IssueSeverity::Warning);
    assert_eq!(issues_corrupt[0].subject, "Broken.ttf");
    assert_eq!(fs::read(&corrupt_path).unwrap(), b"not-a-valid-font");

    // 4. Non-font file reported as warning issue, external file untouched.
    let (_, issues_notes) = ingest_and_settle_source(
        &notes_path,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "drag-drop"),
        false,
    )
    .unwrap();
    assert_eq!(issues_notes.len(), 1);
    assert_eq!(issues_notes[0].severity, IssueSeverity::Warning);
    assert_eq!(issues_notes[0].subject, "readme.pdf");
    assert_eq!(fs::read(&notes_path).unwrap(), b"%PDF-1.7");

    // 5. Broken zip reported as warning issue, external file untouched.
    let (_, issues_zip) = ingest_and_settle_source(
        &broken_zip_path,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "drag-drop"),
        false,
    )
    .unwrap();
    assert_eq!(issues_zip.len(), 1);
    assert_eq!(issues_zip[0].severity, IssueSeverity::Warning);
    assert_eq!(issues_zip[0].subject, "damaged.zip");
    assert_eq!(fs::read(&broken_zip_path).unwrap(), b"PK\x03\x04corrupt");
    assert!(!paths.inbox.join("_skipped").exists());
}

#[test]
fn ingest_and_settle_source_in_place_handles_skip_prompt_and_overwrite() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();

    let v1 = build_test_font(
        &TestFontSpec::default()
            .with_family("Settle Sans")
            .with_subfamily("Regular")
            .with_designer("Designer v1"),
    );
    let v2 = build_test_font(
        &TestFontSpec::default()
            .with_family("Settle Sans")
            .with_subfamily("Regular")
            .with_designer("Designer v2"),
    );

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();

    fs::write(paths.inbox.join("SettleSans-Regular.ttf"), &v1).unwrap();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    let installed = paths
        .family_dir("settle-sans")
        .join("SettleSans-Regular.ttf");
    assert_eq!(fs::read(&installed).unwrap(), v1);

    // 1. settle_in_place = true + Prompt: leaves inbox file in place and library untouched.
    let inbox_v2 = paths.inbox.join("SettleSans-Regular.ttf");
    fs::write(&inbox_v2, &v2).unwrap();
    let (rep_prompt, issues_prompt) = ingest_and_settle_source(
        &inbox_v2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Prompt, "inbox"),
        true,
    )
    .unwrap();
    assert_eq!(rep_prompt.collisions.len(), 1);
    assert_eq!(issues_prompt.len(), 1);
    assert!(inbox_v2.exists());
    assert_eq!(fs::read(&installed).unwrap(), v1);

    // 2. settle_in_place = true + Skip: moves inbox file to inbox/_skipped/ without deleting it.
    let (rep_skip, issues_skip) = ingest_and_settle_source(
        &inbox_v2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Skip, "inbox"),
        true,
    )
    .unwrap();
    assert!(rep_skip.collisions.is_empty());
    assert!(rep_skip.installed_files.is_empty());
    assert_eq!(issues_skip.len(), 1);
    assert!(!inbox_v2.exists());
    let skipped = paths.inbox.join("_skipped").join("SettleSans-Regular.ttf");
    assert_eq!(fs::read(&skipped).unwrap(), v2);
    assert_eq!(fs::read(&installed).unwrap(), v1);

    // 3. settle_in_place = true + Overwrite: updates library font and removes consumed inbox copy.
    fs::write(&inbox_v2, &v2).unwrap();
    let (rep_overwrite, issues_overwrite) = ingest_and_settle_source(
        &inbox_v2,
        &paths,
        &mut db.known_font_paths(&paths.library).unwrap(),
        &options(CollisionPolicy::Overwrite, "inbox"),
        true,
    )
    .unwrap();
    assert!(rep_overwrite.collisions.is_empty());
    assert_eq!(rep_overwrite.installed_files, vec![installed.clone()]);
    assert!(issues_overwrite.is_empty(), "{issues_overwrite:?}");
    assert!(!inbox_v2.exists());
    assert_eq!(fs::read(&installed).unwrap(), v2);
}

#[test]
fn scripts_are_added_to_an_index_of_an_older_version() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/");
    let font = format!("{fixtures}OpenSans-VF.ttf");
    fs::copy(font, paths.library.join("OpenSans.ttf")).unwrap();
    let mut state = YafaState::default();
    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::KeepBoth).unwrap();
    let indexed = db.list_all_families().unwrap().remove(0);
    for script in ["latin", "latin-ext", "cyrillic", "greek"] {
        assert!(indexed.scripts.contains(script), "{:?}", indexed.scripts);
    }
    assert!(!indexed.scripts.contains("japanese"));
    drop(db);

    rusqlite::Connection::open(&paths.cache_db)
        .unwrap()
        .execute_batch(
            "ALTER TABLE local_families DROP COLUMN scripts_json;
             ALTER TABLE local_files DROP COLUMN scripts_json;
             ALTER TABLE local_families DROP COLUMN notes;
             ALTER TABLE local_families DROP COLUMN source_font;
             UPDATE local_families SET updated_at = 5;
             PRAGMA user_version = 6;",
        )
        .unwrap();
    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    assert!(db.list_all_families().unwrap()[0].scripts.is_empty());
    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::KeepBoth).unwrap();
    let upgraded = db.list_all_families().unwrap().remove(0);
    assert_eq!(upgraded.scripts, indexed.scripts);
    // It is no new font, so its place in a list sorted by date stays the same.
    assert_eq!(upgraded.updated_at, 5);
    assert!(db.files_without_scripts().unwrap().is_empty());
}

#[test]
fn edited_details_and_notes_survive_further_styles() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    let mut add = |style: &str| {
        let font = TestFontSpec::default()
            .with_family("Kept Sans")
            .with_subfamily(style)
            .with_designer("From The File")
            .with_license("SIL Open Font License, Version 1.1");
        let file = paths.inbox.join(format!("KeptSans-{style}.ttf"));
        common::write_settled(&file, &build_test_font(&font));
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
        db.list_all_families().unwrap().remove(0)
    };
    assert_eq!(add("Regular").designer.as_deref(), Some("From The File"));

    let file = paths.family_manifest("kept-sans");
    let mut manifest = FamilyManifest::load(&file).unwrap();
    manifest.set_details(FamilyDetails {
        foundry: Some("Studio".into()),
        license: LicenseKind::PersonalOnly,
        notes: Some("For the posters.".into()),
        ..FamilyDetails::default()
    });
    manifest.save(&file).unwrap();

    let family = add("Bold");
    assert_eq!(family.style_count, 2);
    assert_eq!(family.designer, None);
    assert_eq!(family.foundry.as_deref(), Some("Studio"));
    assert_eq!(family.license, LicenseKind::PersonalOnly);
    assert_eq!(family.notes.as_deref(), Some("For the posters."));
    assert_eq!(FamilyManifest::load(&file).unwrap(), manifest);
}

/// Imports `files` and returns the licenses by family, with the file they are from.
fn licenses_after_import(
    files: &[(&str, &[u8])],
    is_archive: bool,
) -> Vec<(String, LicenseKind, Option<String>)> {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    paths.ensure_dirs().unwrap();
    let source = tmp
        .path()
        .join(if is_archive { "fonts.zip" } else { "fonts" });
    if is_archive {
        common::write_settled(&source, &build_zip(files));
    } else {
        for (name, bytes) in files {
            common::write_settled(&source.join(name), bytes);
        }
    }
    let mut known = Default::default();
    ingest_and_settle_source(
        &source,
        &paths,
        &mut known,
        &IngestOptions::default(),
        false,
    )
    .unwrap();
    let mut found = Vec::new();
    for entry in fs::read_dir(&paths.library).unwrap() {
        let slug = entry.unwrap().file_name().into_string().unwrap();
        let manifest = FamilyManifest::load(&paths.family_manifest(&slug)).unwrap();
        if let Some(file) = &manifest.license_text_file {
            assert!(paths.family_dir(&slug).join(file).exists());
        }
        found.push((slug, manifest.license, manifest.license_text_file));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn a_readme_says_what_a_font_may_be_used_for() {
    let font = build_test_font(&TestFontSpec::default().with_family("Hobby Script"));
    let license_of = |readme: &[u8]| {
        let files = [("Hobby.ttf", &font[..]), ("Read Me!.txt", readme)];
        let (_, license, file) = licenses_after_import(&files, true).remove(0);
        assert_eq!(file.as_deref(), Some("Read Me!.txt"));
        license
    };
    let personal = b"Free for personal use only. Contact me for a commercial license.";
    assert_eq!(license_of(personal), LicenseKind::PersonalOnly);
    // Nobody knows, so it has to be found under unknown licenses.
    assert_eq!(
        license_of(b"Thanks for the download!"),
        LicenseKind::Unknown
    );
    // With the apostrophe of Windows-1252, which isn't valid UTF-8.
    let old = b"You can\x92t use it: this font is not for commercial use.";
    assert_eq!(license_of(old), LicenseKind::PersonalOnly);

    // A real license counts more.
    let files = [
        ("Hobby.ttf", &font[..]),
        ("readme.txt", personal),
        ("OFL-License.txt", b"SIL Open Font License, Version 1.1"),
    ];
    let (_, license, file) = licenses_after_import(&files, true).remove(0);
    assert_eq!(license, LicenseKind::Ofl);
    assert_eq!(file.as_deref(), Some("OFL-License.txt"));
}

#[test]
fn texts_in_a_mixed_folder_do_not_license_other_fonts() {
    let font = |name: &str| build_test_font(&TestFontSpec::default().with_family(name));
    let (open, other, loose) = (font("Open Sans"), font("Other Serif"), font("Loose Mono"));
    let files: [(&str, &[u8]); 5] = [
        ("open/Open.ttf", &open),
        (
            "open/license/OFL-License.txt",
            b"SIL Open Font License, Version 1.1",
        ),
        ("Other.ttf", &other),
        ("Loose.ttf", &loose),
        ("readme.txt", b"This font is free for commercial use."),
    ];
    let found = licenses_after_import(&files, false);
    let licenses: Vec<_> = found
        .iter()
        .map(|(slug, kind, _)| (&slug[..], *kind))
        .collect();
    assert_eq!(
        licenses,
        [
            ("loose-mono", LicenseKind::Unknown),
            ("open-sans", LicenseKind::Ofl),
            ("other-serif", LicenseKind::Unknown),
        ]
    );
}
