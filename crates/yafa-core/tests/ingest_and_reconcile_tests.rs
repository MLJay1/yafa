mod common;

use std::fs;

use common::{TestFontSpec, build_test_font, build_zip};
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, FamilyManifest, FontFormat, IngestNotice, LicenseKind, YafaPaths,
    YafaState, reconcile_startup,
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

    // Overwrite: replaces existing file on disk.
    fs::write(&inbox_v2, &v2).unwrap();
    let overwrite_report =
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Overwrite).unwrap();
    assert!(overwrite_report.collisions.is_empty());
    assert_eq!(fs::read(&installed).unwrap(), v2);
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
