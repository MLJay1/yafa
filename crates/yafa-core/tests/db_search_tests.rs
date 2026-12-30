mod common;

use std::collections::BTreeSet;
use std::fs;

use common::{TestFontSpec, build_test_font};
use rusqlite::Connection;
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, FamilyManifest, FontFormat, LicenseKind, SearchQuery, YafaPaths,
    YafaState, reconcile_startup,
};

#[test]
fn fts5_search_filters_and_special_characters() {
    let tmp = TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();

    let font_a = build_test_font(
        &TestFontSpec::default()
            .with_family("Clash Display")
            .with_subfamily("Semibold")
            .with_designer("Indian Type Foundry")
            .with_format(FontFormat::Otf)
            .with_license("ITF Free"),
    );
    let font_b = build_test_font(
        &TestFontSpec::default()
            .with_family("Inter Variable")
            .with_subfamily("Regular")
            .with_designer("Rasmus Andersson")
            .with_format(FontFormat::Ttf)
            .with_license("SIL Open Font License 1.1")
            .with_axis(b"wght", "Weight", 100.0, 400.0, 900.0),
    );
    let font_c = build_test_font(
        &TestFontSpec::default()
            .with_family("Demo Script")
            .with_subfamily("Italic")
            .with_designer("Demo Author")
            .with_format(FontFormat::Ttf)
            .with_license("Personal Use Only"),
    );

    fs::write(paths.inbox.join("ClashDisplay.otf"), &font_a).unwrap();
    fs::write(paths.inbox.join("Inter-VF.ttf"), &font_b).unwrap();
    fs::write(paths.inbox.join("DemoScript.ttf"), &font_c).unwrap();

    let mut db = CacheDb::open(&paths.cache_db).unwrap();
    let mut state = YafaState::default();
    state.add_custom_tag("inter-variable", "ui-friendly");

    reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    // Verify manifest tags and custom tag merging are reflected in FTS5.
    let mut manifest = FamilyManifest::load(&paths.family_manifest("clash-display")).unwrap();
    manifest.tags.insert("sci-fi".to_string());
    manifest
        .save(&paths.family_manifest("clash-display"))
        .unwrap();

    // Force refresh via re-ingest? Actually update via db check for custom_tags already indexed.
    let by_name = db
        .search_local_families(&SearchQuery {
            text: Some("cla".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name[0].slug, "clash-display");

    let by_designer = db
        .search_local_families(&SearchQuery {
            text: Some("Rasmus".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_designer.len(), 1);
    assert_eq!(by_designer[0].slug, "inter-variable");

    let by_subfamily = db
        .search_local_families(&SearchQuery {
            text: Some("semibold".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_subfamily.len(), 1);
    assert_eq!(by_subfamily[0].slug, "clash-display");

    let by_custom_tag = db
        .search_local_families(&SearchQuery {
            text: Some("ui-friendly".to_string()),
            tags: vec!["ui-friendly".to_string()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_custom_tag.len(), 1);
    assert_eq!(by_custom_tag[0].slug, "inter-variable");

    let var_only = db
        .search_local_families(&SearchQuery {
            variable_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(var_only.len(), 1);
    assert_eq!(var_only[0].slug, "inter-variable");

    let commercial_safe = db
        .search_local_families(&SearchQuery {
            commercial_safe_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(commercial_safe.len(), 2);
    assert!(
        commercial_safe
            .iter()
            .all(|f| f.license != LicenseKind::PersonalOnly)
    );

    let scoped = db
        .search_local_families(&SearchQuery {
            slugs: Some(BTreeSet::from(["demo-script".to_string()])),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].slug, "demo-script");

    // Special FTS5 operator characters must never return SQL errors.
    for tricky in ["sans-serif", "foo*bar", "\"quoted\"", "c++", "((()))"] {
        let res = db.search_local_families(&SearchQuery {
            text: Some(tricky.to_string()),
            ..Default::default()
        });
        assert!(res.is_ok(), "query '{tricky}' failed: {res:?}");
    }
}

#[test]
fn schema_version_mismatch_rebuilds_disposable_cache_db() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("cache.db");

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE stale_table (id INTEGER PRIMARY KEY);
             PRAGMA user_version = 999;",
        )
        .unwrap();
    }

    let db = CacheDb::open(&db_path).expect("rebuild db on version mismatch");
    assert!(db.list_all_families().unwrap().is_empty());

    // Confirm pending_cleanup helpers work on fresh schema.
    db.add_pending_cleanup("C:\\temp\\locked.ttf").unwrap();
    assert_eq!(
        db.list_pending_cleanup().unwrap(),
        vec!["C:\\temp\\locked.ttf"]
    );
    db.remove_pending_cleanup("C:\\temp\\locked.ttf").unwrap();
    assert!(db.list_pending_cleanup().unwrap().is_empty());
}

#[test]
fn upgrade_from_version_2_keeps_the_local_index_and_refetches_catalogs() {
    use yafa_core::{FamilyRecord, LicenseKind, ProviderSyncState};

    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cache.db");
    {
        let mut db = CacheDb::open(&path).unwrap();
        let family = FamilyRecord {
            slug: "kept".into(),
            name: "Kept".into(),
            designer: None,
            foundry: None,
            source: None,
            source_font: None,
            source_url: None,
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: Default::default(),
            axes: Vec::new(),
            scripts: Default::default(),
            notes: None,
        };
        db.upsert_family(&family, "Regular").unwrap();
        db.upsert_provider_sync_state(&ProviderSyncState {
            provider: "nerd_fonts".into(),
            etag: Some("old".into()),
            last_modified: None,
            last_synced_at: 1,
        })
        .unwrap();
    }
    Connection::open(&path)
        .unwrap()
        .execute_batch(OLDER_THAN_5)
        .unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(&format!("{OLDER_THAN_7} PRAGMA user_version = 2;"))
        .unwrap();

    let db = CacheDb::open(&path).unwrap();
    assert_eq!(db.list_all_families().unwrap().len(), 1);
    assert!(db.get_provider_sync_state("nerd_fonts").unwrap().is_none());
}

const OLDER_THAN_5: &str = "DROP TABLE family_manifests; DROP TABLE system_font_files;";
const OLDER_THAN_7: &str = "ALTER TABLE local_families DROP COLUMN scripts_json;
                            ALTER TABLE local_files DROP COLUMN scripts_json;
                            ALTER TABLE local_families DROP COLUMN notes;
                            ALTER TABLE local_families DROP COLUMN source_font;";

#[test]
fn upgrade_from_version_4_keeps_the_catalogs() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cache.db");
    let state = yafa_core::ProviderSyncState {
        provider: "fontshare".into(),
        etag: None,
        last_modified: None,
        last_synced_at: 1,
    };
    let font = yafa_core::CatalogCacheRow {
        id: "fontshare:satoshi".into(),
        slug: "satoshi".into(),
        provider: "fontshare".into(),
        name: "Satoshi".into(),
        designer: None,
        license: LicenseKind::ItfFree,
        is_variable: false,
        tags: Default::default(),
        metadata_json: "{}".into(),
        fetched_at: 1,
    };
    let mut db = CacheDb::open(&path).unwrap();
    db.upsert_provider_sync_state(&state).unwrap();
    db.replace_provider_catalog_entries("fontshare", &[font])
        .unwrap();
    drop(db);
    let old = Connection::open(&path).unwrap();
    old.execute_batch(OLDER_THAN_5).unwrap();
    old.execute_batch(OLDER_THAN_7).unwrap();
    old.execute_batch("PRAGMA user_version = 4;").unwrap();
    drop(old);

    // Several tasks open the database at the same time when the app starts.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| CacheDb::open(&path).unwrap());
        }
    });
    let db = CacheDb::open(&path).unwrap();
    assert_eq!(db.list_catalog_entries().unwrap().len(), 1);
    // It is loaded again soon, because the scripts are missing.
    assert!(db.get_provider_sync_state("fontshare").unwrap().is_none());
    assert!(db.manifest_stamps().unwrap().is_empty());
    assert!(db.system_font_files().unwrap().is_empty());
}

#[test]
fn upgrade_from_version_7_keeps_everything_but_reads_family_files_again() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cache.db");
    let state = yafa_core::ProviderSyncState {
        provider: "fontshare".into(),
        etag: None,
        last_modified: None,
        last_synced_at: 1,
    };
    let mut db = CacheDb::open(&path).unwrap();
    db.upsert_provider_sync_state(&state).unwrap();
    drop(db);
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "ALTER TABLE local_families DROP COLUMN notes;
         ALTER TABLE local_families DROP COLUMN source_font;
         PRAGMA user_version = 7;",
    )
    .unwrap();
    drop(old);

    let db = CacheDb::open(&path).unwrap();
    // The font lists are fetched again.
    assert!(db.get_provider_sync_state("fontshare").unwrap().is_none());
    assert!(db.manifest_stamps().unwrap().is_empty());
}

#[test]
fn a_database_reset_by_an_older_version_can_be_opened() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("cache.db");
    let file = yafa_core::SystemFontFile {
        stamp: yafa_core::FileStamp {
            size: 1,
            mtime_secs: 2,
            mtime_nanos: 3,
        },
        faces: Vec::new(),
    };
    CacheDb::open(&path)
        .unwrap()
        .update_system_font_files(&[("a.ttf".into(), file)], &[])
        .unwrap();
    // Older versions don't know the newest tables and leave them in place.
    let old = Connection::open(&path).unwrap();
    old.execute_batch(OLDER_THAN_7).unwrap();
    old.execute_batch("PRAGMA user_version = 4;").unwrap();
    drop(old);
    let db = CacheDb::open(&path).unwrap();
    assert!(db.system_font_files().unwrap().is_empty());
}

#[allow(clippy::result_large_err)]
#[test]
fn a_failed_batch_writes_nothing() {
    let mut db = CacheDb::open_in_memory().unwrap();
    let failed: yafa_core::Result<()> = db.batch(|db| {
        db.add_pending_cleanup("a.ttf")?;
        // Has its own transaction, which must be undone as well.
        db.delete_files(&["nothing".into()])?;
        Err(yafa_core::YafaError::invalid_font("stop"))
    });
    assert!(failed.is_err());
    assert!(db.list_pending_cleanup().unwrap().is_empty());
    db.batch(|db| db.add_pending_cleanup("b.ttf")).unwrap();
    assert_eq!(db.list_pending_cleanup().unwrap(), ["b.ttf"]);
}

#[test]
fn provider_sync_state_and_catalog_entries_round_trip_and_replace() {
    use yafa_core::{CatalogCacheRow, ProviderSyncState};

    let mut db = CacheDb::open_in_memory().unwrap();
    assert!(
        db.get_provider_sync_state("google_fonts")
            .unwrap()
            .is_none()
    );

    let sync_state = ProviderSyncState {
        provider: "google_fonts".to_string(),
        etag: Some("\"abc-123\"".to_string()),
        last_modified: Some("Mon, 21 Dec 2026 00:00:00 GMT".to_string()),
        last_synced_at: 1_797_800_000,
    };
    db.upsert_provider_sync_state(&sync_state).unwrap();
    assert_eq!(
        db.get_provider_sync_state("google_fonts").unwrap(),
        Some(sync_state.clone())
    );

    let row_a = CatalogCacheRow {
        id: "google_fonts:inter".to_string(),
        slug: "inter".to_string(),
        provider: "google_fonts".to_string(),
        name: "Inter".to_string(),
        designer: Some("Rasmus Andersson".to_string()),
        license: LicenseKind::Ofl,
        is_variable: true,
        tags: BTreeSet::from(["sans-serif".to_string(), "modern".to_string()]),
        metadata_json: "{}".to_string(),
        fetched_at: 1_797_800_000,
    };
    let row_b = CatalogCacheRow {
        id: "fontshare:satoshi".to_string(),
        slug: "satoshi".to_string(),
        provider: "fontshare".to_string(),
        name: "Satoshi".to_string(),
        designer: Some("Indian Type Foundry".to_string()),
        license: LicenseKind::ItfFree,
        is_variable: true,
        tags: BTreeSet::from(["sans-serif".to_string()]),
        metadata_json: "{}".to_string(),
        fetched_at: 1_797_800_000,
    };

    db.replace_provider_catalog_entries("google_fonts", std::slice::from_ref(&row_a))
        .unwrap();
    db.replace_provider_catalog_entries("fontshare", std::slice::from_ref(&row_b))
        .unwrap();
    assert_eq!(db.list_catalog_entries().unwrap().len(), 2);
    assert_eq!(
        db.list_catalog_entries_by_provider("google_fonts").unwrap(),
        vec![row_a]
    );

    // Replacing google_fonts drops old google_fonts rows without touching fontshare.
    let row_c = CatalogCacheRow {
        id: "google_fonts:syne".to_string(),
        slug: "syne".to_string(),
        provider: "google_fonts".to_string(),
        name: "Syne".to_string(),
        designer: Some("Bonjour Monde".to_string()),
        license: LicenseKind::Ofl,
        is_variable: true,
        tags: BTreeSet::from(["display".to_string()]),
        metadata_json: "{}".to_string(),
        fetched_at: 1_797_800_100,
    };
    db.replace_provider_catalog_entries("google_fonts", std::slice::from_ref(&row_c))
        .unwrap();
    assert_eq!(
        db.list_catalog_entries_by_provider("google_fonts").unwrap(),
        vec![row_c]
    );
    assert_eq!(
        db.list_catalog_entries_by_provider("fontshare").unwrap(),
        vec![row_b]
    );
}
