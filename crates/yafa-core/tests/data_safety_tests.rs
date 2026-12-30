//! Regression tests: yafa must never delete user files or forget user state on its own.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{TestFontSpec, build_test_font, build_zip, write_settled};
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, IssueSeverity, LibraryProblem, ReconcileOptions, ReconcileReport,
    YafaPaths, YafaState, latest_state_backup, open_library_state, reconcile_library,
    reconcile_startup, record_state_backup, replace_library_state,
};

struct Lab {
    _tmp: TempDir,
    paths: YafaPaths,
    db: CacheDb,
    state: YafaState,
}

impl Lab {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        let db = CacheDb::open(&paths.cache_db).unwrap();
        Self {
            _tmp: tmp,
            paths,
            db,
            state: YafaState::default(),
        }
    }

    fn drop_in_inbox(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.paths.inbox.join(name);
        write_settled(&path, bytes);
        path
    }

    fn reconcile(&mut self) -> ReconcileReport {
        reconcile_startup(
            &self.paths,
            &mut self.db,
            &mut self.state,
            CollisionPolicy::Prompt,
        )
        .expect("reconcile never fails because of a single item")
    }

    fn skipped(&self, name: &str) -> PathBuf {
        self.paths.inbox.join("_skipped").join(name)
    }
}

fn font(family: &str) -> Vec<u8> {
    build_test_font(&TestFontSpec::default().with_family(family))
}

fn assert_content(path: &Path, expected: &[u8]) {
    let actual = fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(actual == expected, "{} changed", path.display());
}

#[test]
fn files_that_cannot_be_imported_are_moved_never_deleted() {
    let mut lab = Lab::new();
    let truncated = font("Half Copied")[..200].to_vec();
    let files: [(&str, &[u8]); 4] = [
        ("Web.woff2", b"wOF2data"),
        ("invoice.pdf", b"%PDF-1.7"),
        ("half.ttf", &truncated),
        ("broken.zip", b"PK\x03\x04garbage"),
    ];
    for (name, bytes) in files {
        lab.drop_in_inbox(name, bytes);
    }

    let report = lab.reconcile();

    assert!(report.ingested_files.is_empty());
    for (name, bytes) in files {
        assert!(!lab.paths.inbox.join(name).exists());
        assert_content(&lab.skipped(name), bytes);
        let issue = report.issues.iter().find(|i| i.subject == name).unwrap();
        assert_eq!(issue.severity, IssueSeverity::Warning);
    }

    // Set-aside files are not looked at again.
    assert!(lab.reconcile().issues.is_empty());
}

#[test]
fn skipped_files_with_the_same_name_do_not_replace_each_other() {
    let mut lab = Lab::new();
    lab.drop_in_inbox("notes.pdf", b"first");
    lab.reconcile();
    lab.drop_in_inbox("notes.pdf", b"second");
    lab.reconcile();

    assert_content(&lab.skipped("notes.pdf"), b"first");
    assert_content(&lab.skipped("notes (2).pdf"), b"second");
}

#[test]
fn folder_keeps_everything_that_was_not_imported() {
    let mut lab = Lab::new();
    let bytes = font("Folder Sans");
    lab.drop_in_inbox("pack/fonts/FolderSans.ttf", &bytes);
    lab.drop_in_inbox("pack/fonts/FolderSans.woff", b"wOFF");
    lab.drop_in_inbox("pack/notes/todo.txt", b"remember");
    lab.drop_in_inbox("pack/.hidden", b"mine");
    lab.drop_in_inbox("pack/Thumbs.db", b"junk");

    let report = lab.reconcile();

    assert_eq!(report.ingested_files.len(), 1);
    assert_content(
        &lab.paths.library.join("folder-sans/FolderSans.ttf"),
        &bytes,
    );
    assert!(!lab.paths.inbox.join("pack").exists());
    assert_content(&lab.skipped("pack/fonts/FolderSans.woff"), b"wOFF");
    assert_content(&lab.skipped("pack/notes/todo.txt"), b"remember");
    assert_content(&lab.skipped("pack/.hidden"), b"mine");
    assert!(!lab.skipped("pack/fonts/FolderSans.ttf").exists());
}

#[test]
fn fully_imported_sources_are_cleaned_up() {
    let mut lab = Lab::new();
    lab.drop_in_inbox("dir/One.ttf", &font("Clean One"));
    lab.drop_in_inbox("dir/LICENSE.txt", b"SIL Open Font License");
    lab.drop_in_inbox("dir/.DS_Store", b"junk");
    let two = font("Clean Two");
    lab.drop_in_inbox(
        "two.zip",
        &build_zip(&[
            ("Two.ttf", &two),
            ("OFL.txt", b"SIL Open Font License"),
            ("__MACOSX/._Two.ttf", b"junk"),
        ]),
    );

    let report = lab.reconcile();

    assert_eq!(report.ingested_files.len(), 2);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert_eq!(fs::read_dir(&lab.paths.inbox).unwrap().count(), 0);
    assert!(lab.paths.library.join("clean-one/LICENSE.txt").exists());
    assert!(lab.paths.library.join("clean-two/OFL.txt").exists());
}

#[test]
fn additional_licenses_in_an_archive_are_not_lost() {
    let mut lab = Lab::new();
    let archive = build_zip(&[
        ("Multi.ttf", &font("Multi License")),
        ("OFL.txt", b"SIL Open Font License"),
        ("LICENSE-icons.txt", b"Icons: ask the author"),
    ]);
    lab.drop_in_inbox("multi.zip", &archive);

    lab.reconcile();

    assert!(lab.paths.library.join("multi-license/OFL.txt").exists());
    assert_content(&lab.skipped("multi.zip"), &archive);
}

#[cfg(windows)]
#[test]
fn files_still_being_written_are_left_alone() {
    use std::os::windows::fs::OpenOptionsExt;

    let mut lab = Lab::new();
    let bytes = font("Being Copied");
    let path = lab.drop_in_inbox("copying.ttf", &bytes);
    let writer = fs::OpenOptions::new()
        .write(true)
        .share_mode(1)
        .open(&path)
        .unwrap();

    let report = lab.reconcile();
    assert!(report.ingested_files.is_empty());
    assert!(path.exists());

    drop(writer);
    assert_eq!(lab.reconcile().ingested_files.len(), 1);
    assert!(!path.exists());
}

#[test]
fn re_adding_a_deleted_font_imports_it_again() {
    let mut lab = Lab::new();
    let bytes = font("Comeback");
    lab.drop_in_inbox("Comeback.ttf", &bytes);
    lab.drop_in_inbox("Other.ttf", &font("Other"));
    lab.reconcile();

    fs::remove_dir_all(lab.paths.library.join("comeback")).unwrap();
    lab.drop_in_inbox("Comeback.ttf", &bytes);
    let report = lab.reconcile();

    assert_eq!(report.duplicates_skipped, 0);
    assert_content(&lab.paths.library.join("comeback/Comeback.ttf"), &bytes);
    assert_eq!(lab.db.list_all_families().unwrap().len(), 2);
}

#[test]
fn one_bad_item_does_not_block_the_others() {
    let mut lab = Lab::new();
    lab.drop_in_inbox("Known.ttf", &font("Known Family"));
    lab.reconcile();

    // A sync conflict inside family.toml plus a damaged archive, next to good fonts.
    let manifest = lab.paths.family_manifest("known-family");
    let conflict = b"name = <<<<<<< conflict";
    fs::write(&manifest, conflict).unwrap();
    lab.drop_in_inbox("a-broken.zip", b"PK\x03\x04garbage");
    lab.drop_in_inbox(
        "Known-Bold.ttf",
        &build_test_font(
            &TestFontSpec::default()
                .with_family("Known Family")
                .with_subfamily("Bold"),
        ),
    );
    lab.drop_in_inbox("z-good.ttf", &font("Good Family"));

    let report = lab.reconcile();

    assert_eq!(report.ingested_files.len(), 2);
    assert_content(&manifest, conflict);
    let families = lab.db.list_all_families().unwrap();
    let known = families.iter().find(|f| f.slug == "known-family").unwrap();
    assert_eq!(
        (known.name.as_str(), known.style_count),
        ("Known Family", 2)
    );
    assert!(families.iter().any(|f| f.slug == "good-family"));
    assert!(report.issues.iter().any(|i| i.subject == "known-family"));
    assert!(report.issues.iter().any(|i| i.subject == "a-broken.zip"));
}

#[test]
fn archives_with_absurdly_many_files_are_set_aside_whole() {
    let mut lab = Lab::new();
    let font = font("Buried");
    let names: Vec<String> = (0..20_000).map(|n| format!("{n}.txt")).collect();
    let mut entries: Vec<(&str, &[u8])> = vec![("Buried.ttf", &font)];
    entries.extend(names.iter().map(|name| (name.as_str(), &b""[..])));
    let archive = build_zip(&entries);
    lab.drop_in_inbox("bomb.zip", &archive);

    let report = lab.reconcile();

    assert!(report.ingested_files.is_empty());
    assert_content(&lab.skipped("bomb.zip"), &archive);
    assert!(report.issues[0].detail.contains("20,000"));
}

#[test]
fn activation_survives_a_temporarily_missing_family() {
    let mut lab = Lab::new();
    lab.drop_in_inbox("Away.ttf", &font("Away"));
    lab.drop_in_inbox("Stay.ttf", &font("Stay"));
    lab.reconcile();
    assert!(lab.state.active.contains_key("away"));

    let folder = lab.paths.library.join("away");
    let elsewhere = lab.paths.root.join("elsewhere");
    fs::rename(&folder, &elsewhere).unwrap();
    let report = lab.reconcile();
    assert_eq!(report.missing_active_entries, ["away"]);
    assert!(!report.state_modified);

    fs::rename(&elsewhere, &folder).unwrap();
    let report = lab.reconcile();
    assert!(report.missing_active_entries.is_empty());
    assert!(lab.state.active.contains_key("away"));
}

#[test]
fn an_emptied_library_changes_nothing_until_confirmed() {
    let mut lab = Lab::new();
    lab.drop_in_inbox("Only.ttf", &font("Only"));
    lab.reconcile();
    fs::remove_dir_all(lab.paths.library.join("only")).unwrap();
    let waiting = lab.drop_in_inbox("Next.ttf", &font("Next"));

    let report = lab.reconcile();
    assert_eq!(
        report.problem,
        Some(LibraryProblem::LibraryEmpty {
            path: lab.paths.library.clone(),
            indexed_files: 1,
        })
    );
    assert!(waiting.exists());
    assert_eq!(lab.db.list_all_families().unwrap().len(), 1);

    let options = ReconcileOptions {
        allow_empty_library: true,
        ..Default::default()
    };
    let report = reconcile_library(&lab.paths, &mut lab.db, &mut lab.state, options).unwrap();
    assert!(report.problem.is_none());
    assert_eq!(report.removed_families, ["only"]);
    assert_eq!(report.ingested_files.len(), 1);
}

#[test]
fn unreadable_state_is_reported_and_never_overwritten() {
    let lab = Lab::new();
    let mut state = YafaState::default();
    state.set_favorite("inter", true);
    state.save(&lab.paths.state_file).unwrap();
    assert_eq!(open_library_state(&lab.paths, true), Ok(state.clone()));
    record_state_backup(&lab.paths, &state).unwrap();

    let conflict = format!(
        "{}\n<<<<<<< HEAD\n",
        fs::read_to_string(&lab.paths.state_file).unwrap()
    );
    fs::write(&lab.paths.state_file, &conflict).unwrap();

    assert!(matches!(
        open_library_state(&lab.paths, true),
        Err(LibraryProblem::StateUnreadable { .. })
    ));
    assert!(YafaState::load_or_default(&lab.paths.state_file).is_err());
    assert!(YafaState::default().save(&lab.paths.state_file).is_err());
    assert_content(&lab.paths.state_file, conflict.as_bytes());

    // Restoring keeps the damaged file next to the new one.
    let backup = latest_state_backup(&lab.paths).unwrap();
    let moved = replace_library_state(&lab.paths, &backup.state)
        .unwrap()
        .unwrap();
    assert_content(&moved, conflict.as_bytes());
    assert_eq!(open_library_state(&lab.paths, true), Ok(state));
}

#[test]
fn missing_folder_or_state_is_not_a_new_library() {
    let lab = Lab::new();

    // Genuinely new, and known but never saved: both start empty.
    assert_eq!(
        open_library_state(&lab.paths, false),
        Ok(YafaState::default())
    );
    assert_eq!(
        open_library_state(&lab.paths, true),
        Ok(YafaState::default())
    );

    let mut state = YafaState::default();
    state.set_favorite("inter", true);
    record_state_backup(&lab.paths, &state).unwrap();
    assert!(matches!(
        open_library_state(&lab.paths, true),
        Err(LibraryProblem::StateMissing { .. })
    ));

    fs::remove_dir_all(&lab.paths.root).unwrap();
    assert!(matches!(
        open_library_state(&lab.paths, true),
        Err(LibraryProblem::FolderMissing { .. })
    ));
    assert!(!lab.paths.root.exists(), "must not recreate the folder");
}

#[test]
fn backups_are_distinct_versions_and_bounded() {
    let lab = Lab::new();
    let mut state = YafaState::default();
    for n in 0..30 {
        state.set_favorite(&format!("font-{n}"), true);
        record_state_backup(&lab.paths, &state).unwrap();
        record_state_backup(&lab.paths, &state).unwrap();
    }
    let newest = latest_state_backup(&lab.paths).unwrap();
    assert_eq!(newest.state, state);
    let kept = fs::read_dir(newest.path.parent().unwrap()).unwrap().count();
    assert_eq!(kept, 20);
}
