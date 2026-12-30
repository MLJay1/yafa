//! Startup, recovery and save-guard behavior with a fake OS layer and temporary folders.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::Mutex;

use common::{TestFontSpec, build_test_font};
use tempfile::TempDir;
use yafa_core::{
    ActiveSelection, CacheDb, CollisionPolicy, FamilyDetails, FamilyManifest, FontFormat,
    FontStyle, FormatPreference, IngestOptions, IngestReport, InstallFamily, LibraryProblem,
    LicenseKind, YafaPaths, YafaState, ingest_with_options,
};
use yafa_gui::{
    AllFonts, AppEffect, AppState, DetailsLookup, DoubleKind, Fix, FontLink, LibrarySnapshot,
    LoadOptions, LoadStatus, Message, NavView, Rebuild, Recovery, SyncScope, SystemFamily,
    apply_message, copy_system_family, fill_missing_details, find_doubles, import_dropped_paths,
    import_linked_fonts, link_family, load_library, move_system_fonts, read_library, read_versions,
    rebuild_family, recover_library, rediscover_details, resolve_collision, save_edits,
    save_family_details, save_update_checks, uninstall_families,
};
use yafa_os::{
    ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont, OsFontManager,
    Removal, SystemFontEntry, SystemFontOrigin,
};
use yafa_sources::{FontSourceOffer, InstalledVersion, ProviderKind, UpdateStatus};

#[path = "../../yafa-core/tests/common/mod.rs"]
mod common;

/// The active fonts, and the names of files it refuses to activate.
#[derive(Default)]
struct FakeOs(Mutex<BTreeSet<(String, String)>>, Mutex<BTreeSet<String>>);

impl FakeOs {
    fn active(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|(s, _)| s.clone())
            .collect()
    }
}

impl OsFontManager for FakeOs {
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> yafa_os::Result<ActivationReport> {
        let mut report = ActivationReport::default();
        for t in targets {
            if self.1.lock().unwrap().contains(&t.filename) {
                continue;
            }
            let key = (t.family_slug.clone(), t.filename.clone());
            self.0.lock().unwrap().insert(key);
            report.activated.push(t.source_path.clone());
        }
        Ok(report)
    }
    fn deactivate_fonts(
        &self,
        targets: &[(String, String)],
    ) -> yafa_os::Result<DeactivationReport> {
        for key in targets {
            self.0.lock().unwrap().remove(key);
        }
        Ok(DeactivationReport::default())
    }
    fn list_active_managed(&self) -> yafa_os::Result<Vec<ManagedActiveFont>> {
        let active = self.0.lock().unwrap();
        Ok(active
            .iter()
            .map(|(slug, name)| ManagedActiveFont {
                family_slug: slug.clone(),
                filename: name.clone(),
                active_path: Path::new(slug).join(name),
                is_registered: true,
            })
            .collect())
    }
    fn is_up_to_date(&self, _: &ActivationTarget, _: &ManagedActiveFont) -> bool {
        true
    }
    fn system_font_files(&self) -> yafa_os::Result<Vec<(PathBuf, SystemFontOrigin)>> {
        Ok(Vec::new())
    }
    fn remove_system_font(
        &self,
        path: &Path,
        trash: &mut dyn FnMut(&Path) -> yafa_os::Result<()>,
    ) -> yafa_os::Result<()> {
        trash(path)
    }
    fn removal_of(&self, path: &Path) -> Removal {
        let name = path.file_name().unwrap().to_string_lossy();
        if name.starts_with("Everyone") {
            Removal::NeedsAdmin
        } else {
            Removal::Allowed
        }
    }
    fn remove_for_everyone(&self, paths: &[PathBuf]) -> yafa_os::Result<()> {
        if self.1.lock().unwrap().contains("permission") {
            return Err(yafa_os::OsError::NotPermitted);
        }
        for path in paths {
            if !path.ends_with("EveryoneOpen.ttf") {
                fs::remove_file(path).unwrap();
            }
        }
        Ok(())
    }
    fn flush_os_cache(&self) -> yafa_os::Result<()> {
        Ok(())
    }
}

struct Lab {
    _tmp: TempDir,
    paths: YafaPaths,
    os: FakeOs,
}

impl Lab {
    /// A library that was opened once: Lato and JetBrains Mono active, one favorite.
    fn used() -> Self {
        let tmp = TempDir::new().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        for name in ["Lato-Regular.ttf", "JetBrainsMono-Regular.ttf"] {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures")
                .join(name);
            fs::write(paths.inbox.join(name), fs::read(fixture).unwrap()).unwrap();
        }
        let mut state = YafaState::default();
        state.set_favorite("lato", true);
        state.save(&paths.state_file).unwrap();

        let lab = Self {
            _tmp: tmp,
            paths,
            os: FakeOs::default(),
        };
        let snap = lab.load();
        assert_eq!(snap.problem, None);
        assert!(snap.issues.is_empty(), "{:?}", snap.issues);
        assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);
        lab
    }

    fn load(&self) -> LibrarySnapshot {
        let options = LoadOptions {
            previously_used: true,
            allow_empty_library: false,
        };
        load_library(self.paths.clone(), Some(&self.os), options)
    }

    fn recover(&self, recovery: Recovery) -> LibrarySnapshot {
        recover_library(self.paths.clone(), Some(&self.os), recovery)
    }

    fn saved_state(&self) -> YafaState {
        YafaState::load(&self.paths.state_file).unwrap()
    }
}

#[test]
fn unreadable_state_changes_nothing_and_can_be_restored() {
    let lab = Lab::used();
    let good = lab.saved_state();
    let conflict = b"<<<<<<< HEAD\nfavorites = []\n";
    fs::write(&lab.paths.state_file, conflict).unwrap();

    let snap = lab.load();
    assert!(matches!(
        snap.problem,
        Some(LibraryProblem::StateUnreadable { .. })
    ));
    assert!(snap.backup_age.is_some());
    assert_eq!(snap.state, good, "the last known state is shown");
    assert_eq!(snap.local_families.len(), 2);
    assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);
    assert_eq!(fs::read(&lab.paths.state_file).unwrap(), conflict);

    let snap = lab.recover(Recovery::RestoreBackup);
    assert_eq!(snap.problem, None);
    assert_eq!(lab.saved_state(), good);
    assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);
}

#[test]
fn unplugged_library_keeps_fonts_active_and_comes_back() {
    let lab = Lab::used();
    let good = lab.saved_state();
    let away = lab.paths.root.with_extension("away");
    fs::rename(&lab.paths.root, &away).unwrap();

    let snap = lab.load();
    assert!(matches!(
        snap.problem,
        Some(LibraryProblem::FolderMissing { .. })
    ));
    assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);

    fs::rename(&away, &lab.paths.root).unwrap();
    assert_eq!(lab.load().problem, None);
    assert_eq!(lab.saved_state(), good);
}

#[test]
fn emptied_library_keeps_fonts_active_until_confirmed() {
    let lab = Lab::used();
    fs::remove_dir_all(&lab.paths.library).unwrap();

    let snap = lab.load();
    assert!(matches!(
        snap.problem,
        Some(LibraryProblem::LibraryEmpty { .. })
    ));
    assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);

    let snap = lab.recover(Recovery::AcceptEmptyLibrary);
    assert_eq!(snap.problem, None);
    assert!(lab.os.active().is_empty());
    assert_eq!(snap.missing_active, ["jetbrains-mono", "lato"]);
}

#[test]
fn starting_fresh_keeps_the_old_file() {
    let lab = Lab::used();
    fs::write(&lab.paths.state_file, b"broken = ").unwrap();

    let snap = lab.recover(Recovery::StartFresh);
    assert_eq!(snap.problem, None);
    assert_eq!(snap.state, YafaState::default());
    let kept = fs::read_dir(&lab.paths.root)
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("yafa.toml.replaced-")
        })
        .unwrap();
    assert_eq!(fs::read(kept.path()).unwrap(), b"broken = ");
}

fn saves(effects: &[AppEffect]) -> bool {
    effects.iter().any(|e| {
        matches!(
            e,
            AppEffect::SaveStateOnly
                | AppEffect::SaveAndSyncActive
                | AppEffect::InstallOffer { .. }
        )
    })
}

#[test]
fn nothing_is_saved_before_the_library_has_loaded_or_while_it_needs_attention() {
    let lab = Lab::used();
    let mut state = AppState::workspace(lab.paths.clone());
    let edits = || {
        [
            Message::ToggleFavorite("inter".into()),
            Message::ToggleFamilyActive("lato".into()),
            Message::ToggleCommercialSafe,
            Message::SelectSamplePreset(yafa_gui::SamplePreset::Pangram),
            Message::ResetFilters,
        ]
    };

    state.library_loading = true;
    for edit in edits() {
        assert!(!saves(&apply_message(&mut state, edit)));
    }
    assert!(state.yafa_state.favorites.is_empty());
    assert!(state.status_banner.is_some());

    // Loading ends: edits apply to the real state and are saved.
    apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));
    let effects = apply_message(&mut state, Message::ToggleFavorite("inter".into()));
    assert!(saves(&effects));
    assert!(state.yafa_state.favorites.contains("lato"));

    // A problem found on reload blocks saving again.
    fs::write(&lab.paths.state_file, b"broken = ").unwrap();
    apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));
    for edit in edits() {
        assert!(!saves(&apply_message(&mut state, edit)));
    }
}

#[test]
fn missing_active_fonts_stay_listed_until_forgotten() {
    let lab = Lab::used();
    fs::remove_dir_all(lab.paths.library.join("lato")).unwrap();
    let mut state = AppState::workspace(lab.paths.clone());
    apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));

    assert_eq!(state.missing_active, ["lato"]);
    assert!(lab.saved_state().active.contains_key("lato"));
    assert_eq!(state.active_local_count(), 1);

    let effects = apply_message(&mut state, Message::ForgetMissingFonts);
    assert!(saves(&effects));
    assert!(state.missing_active.is_empty());
    assert!(!state.yafa_state.active.contains_key("lato"));
}

#[test]
fn commercial_safe_filter_never_hides_fonts_on_this_machine() {
    let lab = Lab::used();
    let mut state = AppState::workspace(lab.paths.clone());
    let mut snap = lab.load();
    for fam in &mut snap.local_families {
        fam.license = LicenseKind::Unknown;
    }
    apply_message(&mut state, Message::LibraryReloaded(Box::new(snap)));
    assert!(state.commercial_safe_only);

    for view in [NavView::MyLibrary, NavView::Active] {
        apply_message(&mut state, Message::SelectView(view));
        assert_eq!(state.filtered_cards().len(), 2, "{view:?}");
        assert!(!state.license_filter_applies());
    }
    apply_message(&mut state, Message::ToggleFavoritesOnly);
    assert_eq!(state.filtered_cards().len(), 1);
}

#[test]
fn the_library_is_shown_before_everything_else_has_loaded() {
    let lab = Lab::used();
    let mut state = AppState::workspace(lab.paths.clone());
    state.library_loading = true;
    assert_eq!(state.loading_label(), Some("Loading your library…"));

    // The index is enough to show the library, but not to change it.
    let index = read_library(lab.paths.clone()).unwrap();
    let effects = apply_message(&mut state, Message::LibraryIndexRead(Box::new(index)));
    assert_eq!(state.filtered_cards().len(), 2);
    assert_eq!(state.loading_label(), None);
    assert!(state.save_block_reason().is_some());
    assert!(effects.contains(&AppEffect::LoadCatalog));
    assert!(effects.contains(&AppEffect::ScanSystemFonts));

    let effects = apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));
    assert!(state.save_block_reason().is_none());
    assert!(!effects.contains(&AppEffect::LoadCatalog), "only once");
    assert!(!effects.contains(&AppEffect::ScanSystemFonts), "only once");
    assert!(!saves(&effects));

    // Views that are still loading say so instead of claiming to be empty.
    for (view, label) in [
        (NavView::BrowseOnline, "Loading online fonts…"),
        (NavView::System, "Loading system fonts…"),
    ] {
        apply_message(&mut state, Message::SelectView(view));
        assert_eq!(state.loading_label(), Some(label));
    }
    apply_message(&mut state, Message::SystemFontsScanned(Vec::new()));
    assert_eq!(state.loading_label(), None);
    let effects = apply_message(&mut state, Message::CatalogLoaded(Ok(Vec::new())));
    assert_eq!(effects, [AppEffect::SyncCatalog(SyncScope::Outdated)]);
    assert_eq!(state.catalog_status, LoadStatus::Done);
}

#[test]
fn edits_made_while_the_library_reloads_are_kept() {
    let lab = Lab::used();
    let mut state = AppState::workspace(lab.paths.clone());
    apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));

    // The reload has read the file already when the user clicks.
    let reload = lab.load();
    apply_message(&mut state, Message::ToggleFavorite("inter".into()));
    apply_message(&mut state, Message::ToggleFamilyActive("lato".into()));
    let effects = apply_message(&mut state, Message::LibraryReloaded(Box::new(reload)));
    let is_as_clicked = |yafa: &YafaState| {
        yafa.favorites.contains("inter")
            && yafa.favorites.contains("lato")
            && !yafa.active.contains_key("lato")
    };
    assert!(is_as_clicked(&state.yafa_state));
    assert!(saves(&effects), "the edits still have to be saved");

    // Meanwhile a sync app changed the file. Both changes end up in it.
    let mut synced = lab.saved_state();
    synced.set_favorite("from-elsewhere", true);
    synced.save(&lab.paths.state_file).unwrap();
    let edits = state.edits.unsaved().to_vec();
    save_edits(&lab.paths, &edits, 0).unwrap();
    let saved = lab.saved_state();
    assert!(is_as_clicked(&saved) && saved.favorites.contains("from-elsewhere"));

    let revision = edits.last().unwrap().revision;
    apply_message(
        &mut state,
        Message::StateSaved {
            revision,
            problem: None,
        },
    );
    let mut snap = lab.load();
    snap.saved_revision = revision;
    snap.sequence = 2;
    let effects = apply_message(&mut state, Message::LibraryReloaded(Box::new(snap)));
    assert_eq!(state.yafa_state, lab.saved_state());
    assert!(!saves(&effects));

    // A snapshot that was overtaken by a newer one is ignored.
    let mut old = lab.load();
    old.sequence = 1;
    old.local_families.clear();
    apply_message(&mut state, Message::LibraryReloaded(Box::new(old)));
    assert_eq!(state.local_families.len(), 2);
}

#[test]
fn saving_never_replaces_a_file_it_cannot_read() {
    let lab = Lab::used();
    let mut state = AppState::workspace(lab.paths.clone());
    apply_message(&mut state, Message::LibraryReloaded(Box::new(lab.load())));
    apply_message(&mut state, Message::ToggleFavorite("inter".into()));
    let edits = state.edits.unsaved().to_vec();

    let conflict = b"<<<<<<< HEAD\n";
    fs::write(&lab.paths.state_file, conflict).unwrap();
    let problem = save_edits(&lab.paths, &edits, 0).unwrap_err();
    assert_eq!(problem, "Not saved: yafa.toml can't be read.");
    assert_eq!(fs::read(&lab.paths.state_file).unwrap(), conflict);

    // A file that is gone is written again completely, not with this one edit only.
    fs::remove_file(&lab.paths.state_file).unwrap();
    save_edits(&lab.paths, &edits, 0).unwrap();
    assert_eq!(lab.saved_state(), state.yafa_state);
    assert!(state.yafa_state.active.contains_key("lato"));
}

#[test]
fn an_empty_library_opens_with_the_online_fonts() {
    let tmp = TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    let snap = || load_library(paths.clone(), None, LoadOptions::default());
    let start = || {
        let mut state = AppState::workspace(paths.clone());
        state.library_loading = true;
        apply_message(&mut state, Message::LibraryReloaded(Box::new(snap())));
        state
    };
    let catalog = || {
        let offer = yafa_sources::FontSourceOffer {
            provider: yafa_sources::ProviderKind::Fontshare,
            provider_font_id: "x".into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: None,
            is_variable: false,
            download_url: None,
            version: None,
            preview_font_url: None,
            styles: Vec::new(),
            missing_charsets: Vec::new(),
        };
        Message::CatalogLoaded(Ok(vec![yafa_sources::MergedCatalogFamily {
            id: "x".into(),
            slug: "x".into(),
            name: "X".into(),
            designer: None,
            foundry: None,
            license: LicenseKind::Ofl,
            tags: BTreeSet::new(),
            tag_weights: Default::default(),
            is_variable: false,
            axes: Vec::new(),
            primary_source: offer,
            alternative_sources: Vec::new(),
            local_status: yafa_sources::LocalStatus::NotInstalled,
            popularity_score: None,
            date_added: None,
            scripts: Default::default(),
        }]))
    };

    let mut state = start();
    assert_eq!(state.active_view, NavView::MyLibrary);
    apply_message(&mut state, catalog());
    assert_eq!(state.active_view, NavView::BrowseOnline);

    // Unless the user went somewhere already.
    let mut state = start();
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    apply_message(&mut state, catalog());
    assert_eq!(state.active_view, NavView::MyLibrary);
}

#[test]
fn uninstall_deactivates_trashes_and_allows_emptying_library() {
    let lab = Lab::used();
    let mut state = lab.saved_state();
    state.add_to_collection("Work", "lato");
    state.add_custom_tag("lato", "clean");
    state.save(&lab.paths.state_file).unwrap();

    // Uninstall Lato: OS deactivation runs BEFORE trash_fn is invoked.
    let mut trashed = Vec::new();
    let lato = ["lato".to_string()];
    let (report, snap) = uninstall_families(lab.paths.clone(), Some(&lab.os), &lato, |dir| {
        assert_eq!(lab.os.active(), ["jetbrains-mono"]);
        trashed.push(dir.to_path_buf());
        fs::remove_dir_all(dir).map_err(|e| e.to_string())
    })
    .unwrap();
    assert_eq!(report.removed.keys().collect::<Vec<_>>(), ["lato"]);
    assert!(report.failed.is_empty());
    assert_eq!(trashed, [lab.paths.family_dir("lato")]);
    assert_eq!(snap.problem, None);
    assert_eq!(snap.local_families.len(), 1);
    assert!(!lab.saved_state().favorites.contains("lato"));
    assert!(!lab.saved_state().collections["Work"].contains("lato"));
    assert!(!lab.saved_state().custom_tags.contains_key("lato"));

    // Uninstalling the VERY LAST font must not trip the empty-library guard!
    let last = ["jetbrains-mono".to_string()];
    let (_, snap) = uninstall_families(lab.paths.clone(), Some(&lab.os), &last, |dir| {
        fs::remove_dir_all(dir).map_err(|e| e.to_string())
    })
    .unwrap();
    assert_eq!(snap.problem, None);
    assert!(snap.local_families.is_empty());
    assert!(lab.os.active().is_empty());
}

#[test]
fn changes_synced_during_an_operation_stay() {
    let lab = Lab::used();
    let lato = ["lato".to_string()];
    uninstall_families(lab.paths.clone(), Some(&lab.os), &lato, |dir| {
        let mut synced = lab.saved_state();
        synced.add_to_collection("From my laptop", "jetbrains-mono");
        synced.save(&lab.paths.state_file).unwrap();
        fs::remove_dir_all(dir).map_err(|e| e.to_string())
    })
    .unwrap();
    let state = lab.saved_state();
    assert!(state.collections.contains_key("From my laptop"));
    assert!(!state.active.contains_key("lato"));
}

#[test]
fn a_font_that_cannot_be_moved_to_the_trash_keeps_everything() {
    let lab = Lab::used();
    let mut state = lab.saved_state();
    state.add_to_collection("Work", "lato");
    state.add_to_collection("Work", "jetbrains-mono");
    state.save(&lab.paths.state_file).unwrap();
    let was_active = lab.os.active();
    assert!(was_active.contains(&"lato".to_string()));

    let both = ["lato".to_string(), "jetbrains-mono".to_string()];
    let (report, snap) = uninstall_families(lab.paths.clone(), Some(&lab.os), &both, |dir| {
        if dir.ends_with("lato") {
            return Err("file is in use".to_string());
        }
        fs::remove_dir_all(dir).map_err(|e| e.to_string())
    })
    .unwrap();

    assert_eq!(
        report.removed.keys().collect::<Vec<_>>(),
        ["jetbrains-mono"]
    );
    assert_eq!(report.failed.len(), 1);
    let toast = report.toast();
    assert!(toast.is_warning && toast.message.contains("file is in use"));
    let left: Vec<_> = snap.local_families.iter().map(|f| &f.slug).collect();
    assert_eq!(left, ["lato"]);
    assert_eq!(lab.os.active(), ["lato"]);
    let members = lab.saved_state().collections["Work"].clone();
    assert_eq!(members.into_iter().collect::<Vec<_>>(), ["lato"]);
}

#[test]
fn fonts_from_a_link_remember_where_they_are_from() {
    let lab = Lab::used();
    let download = TempDir::new().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let name = "SourceSans3-Regular.otf";
    fs::copy(fixtures.join(name), download.path().join(name)).unwrap();
    let page = "https://github.com/ada/source-sans";
    let snap = import_linked_fonts(lab.paths.clone(), Some(&lab.os), download.path(), page);
    assert!(snap.unwrap().issues.is_empty());
    let manifest = lab.paths.family_dir("source-sans-3").join("family.toml");
    let manifest = fs::read_to_string(manifest).unwrap();
    assert!(manifest.contains(page), "{manifest}");
    assert!(manifest.contains("source = \"link\""), "{manifest}");
}

#[test]
fn drag_and_drop_import_and_collision_resolution_preserve_originals() {
    let lab = Lab::used();
    let external = TempDir::new().unwrap();

    // Drop a brand-new font from outside YafaFonts: original stays untouched!
    let source_sans =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/SourceSans3-Regular.otf");
    let dropped_new = external.path().join("SourceSans3-Regular.otf");
    fs::write(&dropped_new, fs::read(&source_sans).unwrap()).unwrap();

    let snap = import_dropped_paths(
        lab.paths.clone(),
        Some(&lab.os),
        std::slice::from_ref(&dropped_new),
    )
    .unwrap();
    assert!(
        dropped_new.exists(),
        "external dropped file must remain untouched"
    );
    assert!(snap.collisions.is_empty());
    assert!(
        snap.local_families
            .iter()
            .any(|f| f.slug == "source-sans-3")
    );

    // Create a filename collision: same filename as existing Lato-Regular.ttf, different bytes
    // (using OpenSans-VF bytes renamed to Lato-Regular.ttf? No, metadata slug is parsed from font
    // bytes, so alter a safe non-table byte or drop OpenSans-VF then collide with same filename).
    let open_sans_bytes = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/OpenSans-VF.ttf"),
    )
    .unwrap();
    let dropped_v1 = external.path().join("OpenSans-VF.ttf");
    fs::write(&dropped_v1, &open_sans_bytes).unwrap();
    import_dropped_paths(
        lab.paths.clone(),
        Some(&lab.os),
        std::slice::from_ref(&dropped_v1),
    )
    .unwrap();

    // Modify existing library copy slightly so hash differs while filename matches.
    let lib_file = lab.paths.family_dir("open-sans").join("OpenSans-VF.ttf");
    let mut modified = open_sans_bytes.clone();
    modified.push(0);
    fs::write(&lib_file, &modified).unwrap();

    // Dropping original again triggers a collision without touching either file.
    let snap = import_dropped_paths(
        lab.paths.clone(),
        Some(&lab.os),
        std::slice::from_ref(&dropped_v1),
    )
    .unwrap();
    assert_eq!(snap.collisions.len(), 1);
    assert!(dropped_v1.exists());
    assert_eq!(fs::read(&lib_file).unwrap(), modified);

    // Resolve with KeepBoth -> creates "OpenSans-VF (2).ttf" alongside existing copy.
    let snap = resolve_collision(
        lab.paths.clone(),
        Some(&lab.os),
        &dropped_v1,
        CollisionPolicy::KeepBoth,
        false,
        &delete,
    )
    .unwrap();
    assert!(dropped_v1.exists(), "external file still untouched");
    assert!(
        lab.paths
            .family_dir("open-sans")
            .join("OpenSans-VF (2).ttf")
            .exists()
    );
    assert!(snap.notice.as_deref().unwrap_or("").contains("Kept both"));

    // Resolve with Overwrite using a new v3 copy -> replaces lib_file with v3 bytes.
    let mut v3_bytes = open_sans_bytes;
    v3_bytes.extend_from_slice(&[0, 0]);
    let inbox_copy = lab.paths.inbox.join("OpenSans-VF.ttf");
    fs::write(&inbox_copy, &v3_bytes).unwrap();
    let snap = resolve_collision(
        lab.paths.clone(),
        Some(&lab.os),
        &inbox_copy,
        CollisionPolicy::Overwrite,
        true,
        &|file| {
            assert_eq!(fs::read(file).unwrap(), modified);
            Err("no recycle bin".to_string())
        },
    )
    .unwrap();
    assert!(
        snap.issues
            .iter()
            .any(|i| i.detail.contains("no recycle bin"))
    );
    assert!(inbox_copy.exists());
    assert_eq!(fs::read(&lib_file).unwrap(), modified);

    let snap = resolve_collision(
        lab.paths.clone(),
        Some(&lab.os),
        &inbox_copy,
        CollisionPolicy::Overwrite,
        true,
        &delete,
    )
    .unwrap();
    assert!(!inbox_copy.exists(), "consumed inbox copy is removed");
    assert_eq!(fs::read(&lib_file).unwrap(), v3_bytes);
    assert!(snap.notice.as_deref().unwrap_or("").contains("Updated"));
}

#[test]
fn a_system_font_is_copied_without_touching_or_activating_it() {
    let lab = Lab::used();
    let system = TempDir::new().unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/SourceSans3-Regular.otf");
    let bytes = fs::read(fixture).unwrap();
    // Two different files of the same name, as in the font folders of Windows and the user.
    let files: Vec<PathBuf> = ["windows", "user"]
        .iter()
        .enumerate()
        .map(|(n, dir)| {
            let path = system.path().join(dir).join("Source.otf");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, [&bytes[..], &vec![0; n]].concat()).unwrap();
            path
        })
        .collect();
    let before: Vec<_> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    let copy = |slug, name| {
        let family = InstallFamily { slug, name };
        copy_system_family(lab.paths.clone(), Some(&lab.os), family, &files)
    };

    let snap = copy("source-sans", "Source Sans").unwrap();
    assert_eq!(
        snap.notice.as_deref(),
        Some("Copied 'Source Sans' to My Library (2 font files).")
    );
    assert!(snap.issues.is_empty(), "{:?}", snap.issues);
    let family = snap.local_families.iter().find(|f| f.slug == "source-sans");
    assert_eq!(family.unwrap().source.as_deref(), Some("system"));
    assert_eq!(snap.local_files_by_family["source-sans"].len(), 2);
    let after: Vec<_> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    assert_eq!(after, before);
    assert_eq!(lab.os.active(), ["jetbrains-mono", "lato"]);
    assert!(!lab.saved_state().active.contains_key("source-sans"));

    let again = copy("other-name", "Other Name").unwrap_err();
    assert!(again.contains("already in your library"), "{again}");
    assert!(!lab.paths.family_dir("other-name").exists());
}

#[test]
fn fonts_for_everyone_stay_unless_the_user_permits_it_and_the_copy_is_active() {
    let lab = Lab::used();
    let system = TempDir::new().unwrap();
    let install = |slug: &str, file: &str| {
        let path = system.path().join(file);
        let font = build_test_font(&TestFontSpec {
            family: slug.into(),
            ..Default::default()
        });
        fs::write(&path, font).unwrap();
        SystemFamily {
            slug: slug.into(),
            name: slug.into(),
            files: vec![path],
            keep_newest: false,
        }
    };
    let families = [
        install("shared", "Everyone.ttf"),
        install("open", "EveryoneOpen.ttf"),
        install("refused", "EveryoneRefused.ttf"),
    ];
    let refuse = |name: &str| lab.os.1.lock().unwrap().insert(name.into());
    let run = || {
        let paths = lab.paths.clone();
        let trash = |_: &Path| panic!("these need permission");
        let (report, _) =
            move_system_fonts(paths, &lab.os, &families, trash, |_| {}, |_| {}).unwrap();
        report
    };
    let is_there = || [0, 1, 2].map(|i: usize| families[i].files[0].exists());
    refuse("EveryoneRefused.ttf");

    refuse("permission");
    let report = run();
    assert!(report.is_refused && report.moved.is_empty());
    assert_eq!(report.in_use, families[..2]);
    assert_eq!(is_there(), [true; 3]);

    lab.os.1.lock().unwrap().remove("permission");
    let report = run();
    assert_eq!(report.moved, ["shared".to_string()].into());
    assert_eq!(report.in_use, families[1..2]);
    assert_eq!(is_there(), [false, true, true]);
    assert!(lab.paths.family_dir("shared").exists());
}

#[test]
fn system_fonts_are_only_removed_once_their_copies_are_active() {
    let lab = Lab::used();
    let mut state = lab.saved_state();
    state.set_family_active("jetbrains-mono", false);
    state.save(&lab.paths.state_file).unwrap();
    lab.os.1.lock().unwrap().insert("Refused.ttf".into());

    let system = TempDir::new().unwrap();
    let bin = TempDir::new().unwrap();
    let fixture = |name: &str| {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        fs::read(folder.join(name)).unwrap()
    };
    let font = |family: &str| {
        build_test_font(&TestFontSpec {
            family: family.into(),
            ..Default::default()
        })
    };
    let install = |slug: &str, files: &[(&str, Vec<u8>)]| SystemFamily {
        slug: slug.into(),
        name: slug.to_uppercase(),
        files: files
            .iter()
            .map(|(name, bytes)| {
                let path = system.path().join(name);
                fs::write(&path, bytes).unwrap();
                path
            })
            .collect(),
        keep_newest: false,
    };
    let source_sans = fixture("SourceSans3-Regular.otf");
    let mono = fixture("JetBrainsMono-Regular.ttf");
    let families = [
        install("source-sans", &[("Source.otf", source_sans.clone())]),
        // In the library already, but not active there.
        install("jetbrains-mono", &[("Mono.ttf", mono.clone())]),
        install(
            "lato",
            &[("Lato.ttf", [fixture("Lato-Regular.ttf"), vec![0]].concat())],
        ),
        install("damaged", &[("Damaged.ttf", b"not a font".to_vec())]),
        install("refused", &[("Refused.ttf", font("Refused"))]),
        install("locked", &[("Locked.ttf", font("Locked"))]),
        install("busy", &[("Busy.ttf", font("Busy"))]),
        install("open", &[("Open.ttf", font("Open"))]),
    ];
    let pauses = Cell::new(0);
    let trash = |path: &Path| {
        let name = path.file_name().unwrap();
        if name == "Locked.ttf" {
            return Err(yafa_os::OsError::Config("no Recycle Bin".into()));
        }
        // One program closes the file after a while, the other doesn't.
        if name == "Open.ttf" || name == "Busy.ttf" && pauses.get() < 2 {
            return Err(yafa_os::OsError::InUse);
        }
        fs::rename(path, bin.path().join(name)).unwrap();
        Ok(())
    };
    let pause = |_| pauses.set(pauses.get() + 1);
    let (report, snap) =
        move_system_fonts(lab.paths.clone(), &lab.os, &families, trash, pause, |_| {}).unwrap();

    let names = |dir: &Path| -> BTreeSet<String> {
        let files = fs::read_dir(dir).unwrap();
        files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let set = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    assert_eq!(
        names(bin.path()),
        set(&["Busy.ttf", "Mono.ttf", "Source.otf"])
    );
    let mut kept: BTreeSet<String> = set(&["Damaged.ttf", "Lato.ttf", "Locked.ttf", "Refused.ttf"]);
    assert_eq!(
        report.moved,
        set(&["BUSY", "JETBRAINS-MONO", "SOURCE-SANS"])
    );
    assert_eq!(report.in_use, families[7..]);
    let reported: BTreeSet<String> = report.kept.iter().map(|(file, _)| file.clone()).collect();
    assert_eq!(reported, kept);
    assert_eq!(snap.issues.len(), kept.len(), "{:?}", snap.issues);
    kept.insert("Open.ttf".into());
    assert_eq!(names(system.path()), kept);

    // Nothing is missing, neither in the library nor in other apps.
    let in_library = |slug: &str| {
        let files = fs::read_dir(lab.paths.family_dir(slug)).unwrap();
        files
            .map(|file| fs::read(file.unwrap().path()).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(in_library("source-sans").contains(&source_sans));
    assert!(in_library("jetbrains-mono").contains(&mono));
    assert_eq!(
        lab.os.active(),
        [
            "busy",
            "jetbrains-mono",
            "lato",
            "locked",
            "open",
            "source-sans"
        ]
    );

    // The notes about it outlast the next look at the library, and the rest can be tried again.
    let mut state = AppState::workspace(lab.paths.clone());
    let slugs: Vec<String> = families.iter().map(|family| family.slug.clone()).collect();
    let result = Ok((report, Box::new(snap)));
    apply_message(&mut state, Message::SystemFontsMoved { slugs, result });
    let mut later = load_library(lab.paths.clone(), Some(&lab.os), LoadOptions::again());
    later.sequence = 1;
    apply_message(&mut state, Message::LibraryReloaded(Box::new(later)));
    assert_eq!(state.library_issues.len(), kept.len() - 1);
    let effects = apply_message(&mut state, Message::RetryMove);
    assert_eq!(
        effects,
        [AppEffect::MoveSystemFonts(families[7..].to_vec())]
    );
    assert!(apply_message(&mut state, Message::RetryMove).is_empty());
}

#[test]
fn importing_a_folder_finds_nested_fonts_and_says_when_there_are_none() {
    let lab = Lab::used();
    let picked = TempDir::new().unwrap();
    let import = || {
        let folder = [picked.path().to_path_buf()];
        let snap = import_dropped_paths(lab.paths.clone(), Some(&lab.os), &folder).unwrap();
        snap.notice.unwrap()
    };
    assert_eq!(import(), "No fonts found to import.");

    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/SourceSans3-Regular.otf");
    fs::create_dir_all(picked.path().join("a/b")).unwrap();
    fs::copy(fixture, picked.path().join("a/b/Source.otf")).unwrap();
    assert_eq!(import(), "Imported 1 font file.");
}

/// Installs Kept Sans in the wanted format, like a download would.
fn add_kept_sans(
    lab: &Lab,
    db: &CacheDb,
    files: &[(&str, TestFontSpec)],
) -> Result<IngestReport, String> {
    let download = TempDir::new().unwrap();
    for (name, font) in files {
        fs::write(download.path().join(name), build_test_font(font)).unwrap();
    }
    let known_fonts = db.known_font_paths(&lab.paths.library).unwrap();
    let options = IngestOptions {
        policy: CollisionPolicy::Overwrite,
        discard: Some(&delete),
        source_label: Some("google_fonts"),
        family: Some(InstallFamily {
            slug: "kept-sans",
            name: "Kept Sans",
        }),
        ..IngestOptions::default()
    };
    ingest_with_options(download.path(), &lab.paths, &known_fonts, &options)
        .map_err(|err| err.to_string())
}

fn static_font(style: &str, weight: u16) -> TestFontSpec {
    let font = TestFontSpec::default().with_family("Kept Sans");
    font.with_subfamily(style).with_weight(weight)
}

fn variable_font() -> TestFontSpec {
    static_font("Regular", 400).with_axis(b"wght", "Weight", 100.0, 400.0, 700.0)
}

fn font_files(lab: &Lab) -> Vec<String> {
    let folder = fs::read_dir(lab.paths.family_dir("kept-sans")).unwrap();
    let mut names: Vec<String> = folder
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".ttf"))
        .collect();
    names.sort();
    names
}

fn delete(file: &Path) -> Result<(), String> {
    fs::remove_file(file).map_err(|err| err.to_string())
}

/// A library with a static Kept Sans, about which `yafa.toml` knows a lot.
fn lab_with_kept_sans() -> Lab {
    let lab = Lab::used();
    let db = CacheDb::open(&lab.paths.cache_db).unwrap();
    let fonts = [
        ("Kept-Regular.ttf", static_font("Regular", 400)),
        ("Kept-Bold.ttf", static_font("Bold", 700)),
        ("Kept-Black.ttf", static_font("Black", 900)),
    ];
    add_kept_sans(&lab, &db, &fonts).unwrap();
    drop(db);
    let mut state = lab.saved_state();
    state.set_favorite("kept-sans", true);
    state.add_to_collection("Work", "kept-sans");
    state.add_custom_tag("kept-sans", "client-a");
    let active = ["Kept-Bold.ttf", "Kept-Black.ttf"].map(String::from);
    let active = ActiveSelection::files(active);
    state.active.insert("kept-sans".into(), active);
    state.save(&lab.paths.state_file).unwrap();
    let details = FamilyDetails {
        designer: Some("Me".into()),
        notes: Some("For the poster".into()),
        ..FamilyDetails::default()
    };
    save_family_details(lab.paths.clone(), Some(&lab.os), "kept-sans", details).unwrap();
    lab
}

#[test]
fn switching_the_format_keeps_everything_known_about_a_font() {
    let lab = lab_with_kept_sans();
    let check = |snap: &LibrarySnapshot, active: &[&str]| {
        let state = lab.saved_state();
        assert_eq!(state, snap.state);
        assert!(state.favorites.contains("kept-sans"));
        assert!(state.collections["Work"].contains("kept-sans"));
        assert!(state.custom_tags["kept-sans"].contains("client-a"));
        let files = active.iter().map(|name| name.to_string());
        assert_eq!(state.active["kept-sans"], ActiveSelection::files(files));
        let family = snap.local_families.iter().find(|f| f.slug == "kept-sans");
        let family = family.unwrap();
        assert_eq!(family.notes.as_deref(), Some("For the poster"));
        assert_eq!(family.designer.as_deref(), Some("Me"));
        let is_active = |name: &&str| {
            let key = ("kept-sans".to_string(), name.to_string());
            lab.os.0.lock().unwrap().contains(&key)
        };
        assert!(active.iter().all(is_active));
        let count = lab.os.active().iter().filter(|s| *s == "kept-sans").count();
        assert_eq!(count, active.len());
    };

    // The variable font ends at 700, so Black is not included and stays.
    let to_variable = Rebuild::Switch(FormatPreference::VariablePreferred);
    let (report, snap) = rebuild_family(
        lab.paths.clone(),
        Some(&lab.os),
        "kept-sans",
        to_variable,
        |db| {
            // Files the OS has open could not be replaced.
            assert!(!lab.os.active().contains(&"kept-sans".to_string()));
            add_kept_sans(&lab, db, &[("Kept-VF.ttf", variable_font())])
        },
        delete,
    )
    .unwrap();
    assert_eq!((report.written, report.removed), (1, 2));
    assert!(report.has_wanted_format && report.not_removed.is_none());
    assert_eq!(font_files(&lab), ["Kept-Black.ttf", "Kept-VF.ttf"]);
    check(&snap, &["Kept-Black.ttf", "Kept-VF.ttf"]);

    // And back again.
    let to_static = Rebuild::Switch(FormatPreference::StaticPreferred);
    let (report, snap) = rebuild_family(
        lab.paths.clone(),
        Some(&lab.os),
        "kept-sans",
        to_static,
        |db| {
            let fonts = [
                ("Kept-Regular.ttf", static_font("Regular", 400)),
                ("Kept-Bold.ttf", static_font("Bold", 700)),
            ];
            add_kept_sans(&lab, db, &fonts)
        },
        delete,
    )
    .unwrap();
    assert_eq!((report.written, report.removed), (2, 1));
    let all = ["Kept-Black.ttf", "Kept-Bold.ttf", "Kept-Regular.ttf"];
    assert_eq!(font_files(&lab), all);
    check(&snap, &all);
}

#[test]
fn a_failed_format_switch_loses_no_file() {
    let lab = lab_with_kept_sans();
    let before = font_files(&lab);
    let state = lab.saved_state();
    let was_active = lab.os.active();
    let switch = |add: &dyn Fn(&CacheDb) -> Result<IngestReport, String>, trash| {
        let to_variable = Rebuild::Switch(FormatPreference::VariablePreferred);
        let paths = lab.paths.clone();
        rebuild_family(paths, Some(&lab.os), "kept-sans", to_variable, add, trash)
    };
    let in_use: fn(&Path) -> Result<(), String> = |_| Err("file is in use".into());

    let problem = switch(&|_| Err("disk full".into()), in_use).unwrap_err();
    assert_eq!(problem, "disk full");
    assert_eq!(font_files(&lab), before);
    assert_eq!(lab.saved_state(), state);
    assert_eq!(lab.os.active(), was_active, "active again");

    // The source only has static files, whatever its catalog says.
    let regular = [("Kept-Regular.ttf", static_font("Regular", 400))];
    let (report, _) = switch(&|db| add_kept_sans(&lab, db, &regular), in_use).unwrap();
    assert!(!report.has_wanted_format);
    assert_eq!((report.removed, report.not_removed), (0, None));
    assert_eq!(font_files(&lab), before);

    // Old files that can't be removed stay, and stay active.
    let variable = [("Kept-VF.ttf", variable_font())];
    let (report, snap) = switch(&|db| add_kept_sans(&lab, db, &variable), in_use).unwrap();
    assert_eq!(report.removed, 0);
    assert_eq!(report.not_removed.unwrap().1, "file is in use");
    assert_eq!(font_files(&lab).len(), 4);
    assert_eq!(snap.state, state);
    assert_eq!(lab.os.active(), was_active);
}

#[test]
fn details_are_saved_in_the_folder_of_the_font_and_survive_a_reload() {
    let lab = Lab::used();
    let details = FamilyDetails {
        designer: Some("Łukasz Dziedzic".into()),
        foundry: Some("tyPoland".into()),
        license: LicenseKind::Ofl,
        source_url: Some("https://www.latofonts.com".into()),
        notes: Some("Two lines\nabout \"Lato\"".into()),
    };
    let save = |details| save_family_details(lab.paths.clone(), Some(&lab.os), "lato", details);
    let saved = save(details.clone()).unwrap();
    assert_eq!(
        saved.notice.as_deref(),
        Some("Saved the details of 'Lato'.")
    );
    let of_lato = |snap: &LibrarySnapshot| {
        let lato = snap.local_families.iter().find(|f| f.slug == "lato");
        let lato = lato.unwrap().clone();
        FamilyDetails {
            designer: lato.designer,
            foundry: lato.foundry,
            license: lato.license,
            source_url: lato.source_url,
            notes: lato.notes,
        }
    };
    assert_eq!(of_lato(&saved), details);
    // Even if the index is lost, everything is in `family.toml`.
    fs::remove_file(&lab.paths.cache_db).unwrap();
    assert_eq!(of_lato(&lab.load()), details);
    // What was emptied stays empty.
    save(FamilyDetails::default()).unwrap();
    assert_eq!(of_lato(&lab.load()), FamilyDetails::default());

    let manifest = lab.paths.family_manifest("lato");
    fs::write(&manifest, "not = [valid").unwrap();
    let problem = save(details).unwrap_err();
    assert!(problem.starts_with("Not saved, because"), "{problem}");
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "not = [valid");
}

#[test]
fn missing_details_come_from_the_files_and_online_sources() {
    let lab = Lab::used();
    let file = lab.paths.family_manifest("lato");
    let original = FamilyManifest::load(&file).unwrap();
    let online = FamilyDetails {
        designer: Some("Somebody".into()),
        foundry: Some("Online Foundry".into()),
        license: LicenseKind::Mit,
        source_url: Some("https://example.com/lato".into()),
        notes: None,
    };
    let lookup = DetailsLookup {
        slug: "lato".into(),
        online: Some(("Google Fonts".into(), online.clone())),
    };
    let fill = || fill_missing_details(lab.paths.clone(), Some(&lab.os), slice::from_ref(&lookup));
    let ask = |lookup| rediscover_details(lab.paths.clone(), Some(&lab.os), lookup);

    let mut empty = original.clone();
    empty.set_details(FamilyDetails::default());
    empty.save(&file).unwrap();
    // The user has emptied it, so only the user can ask for more.
    assert!(fill().is_none());
    assert_eq!(FamilyManifest::load(&file).unwrap(), empty);
    let found = ask(&lookup).unwrap();
    assert!(found.notice.starts_with("Added "), "{}", found.notice);
    assert!(found.notice.contains("from the font files"));
    let known = FamilyManifest::load(&file).unwrap();
    // The files know better.
    assert_eq!(known.designer, original.designer);
    assert!(known.designer.is_some());
    assert!(known.details_edited);
    assert!(known.details().missing().is_empty());
    let snap = found.snapshot.unwrap();
    let shown = snap.local_families.iter().find(|f| f.slug == "lato");
    assert_eq!(FamilyDetails::from(shown.unwrap()), known.details());
    let nothing = ask(&lookup).unwrap();
    assert!(nothing.snapshot.is_none());
    assert_eq!(
        nothing.notice,
        "Google Fonts doesn't know more about 'Lato'."
    );

    // Without asking, only what is missing is filled in.
    let mut partial = empty.clone();
    partial.details_edited = false;
    partial.foundry = Some("tyPoland".into());
    partial.save(&file).unwrap();
    assert!(fill().is_some());
    let expected = FamilyDetails {
        foundry: Some("tyPoland".into()),
        ..online
    };
    let filled = FamilyManifest::load(&file).unwrap();
    assert_eq!(filled.details(), expected);
    assert!(!filled.details_edited);
    assert!(fill().is_none());

    fs::write(&file, "not = [valid").unwrap();
    assert!(fill().is_none());
    assert!(ask(&lookup).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "not = [valid");
}

#[test]
fn new_versions_are_remembered_until_they_are_installed() {
    let lab = Lab::used();
    let file = lab.paths.family_manifest("lato");
    let version = || FamilyManifest::load(&file).unwrap().source_version;
    let mut manifest = FamilyManifest::load(&file).unwrap();
    manifest.source = Some("google_fonts".into());
    manifest.save(&file).unwrap();
    let font = |slug: &str| InstalledVersion {
        slug: slug.into(),
        offer: FontSourceOffer {
            provider: ProviderKind::GoogleFonts,
            provider_font_id: slug.into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: None,
            is_variable: false,
            download_url: None,
            version: None,
            preview_font_url: None,
            styles: Vec::new(),
            missing_charsets: Vec::new(),
        },
        version: None,
        installed_at: None,
    };
    // The other font comes from somewhere else, and the last one is gone.
    let fonts = ["lato", "jetbrains-mono", "gone"].map(font).to_vec();
    let check = |answer: UpdateStatus| {
        let fonts = read_versions(&lab.paths, fonts.clone());
        assert_eq!(fonts.len(), 1);
        save_update_checks(lab.paths.clone(), Some(&lab.os), &fonts, &[answer]).unwrap()
    };
    let id = |id: &str| id.to_string();

    // Fonts from before versions were remembered get the one they are found to be.
    assert!(check(UpdateStatus::Failed(id("offline"))).is_none());
    assert_eq!(version(), None);
    assert!(check(UpdateStatus::UpToDate(id("v1"))).is_none());
    assert_eq!(version(), Some(id("v1")));

    let snap = check(UpdateStatus::Available(id("v2"))).unwrap();
    assert_eq!(snap.font_updates["lato"], "v2");
    assert_eq!(version(), Some(id("v1")));
    // Nothing new, and a failed check doesn't make it forget.
    assert!(check(UpdateStatus::Available(id("v2"))).is_none());
    assert!(check(UpdateStatus::Failed(id("offline"))).is_none());
    assert_eq!(lab.load().font_updates.len(), 1);

    // Another computer has updated the font in the synced folder.
    let mut manifest = FamilyManifest::load(&file).unwrap();
    manifest.source_version = Some(id("v2"));
    manifest.save(&file).unwrap();
    assert!(lab.load().font_updates.is_empty());
    assert!(check(UpdateStatus::UpToDate(id("v2"))).is_some());
}

#[test]
fn an_update_can_replace_static_fonts_with_a_variable_one() {
    let lab = lab_with_kept_sans();
    let update = |format| {
        let mut trashed = Vec::new();
        let (report, _) = rebuild_family(
            lab.paths.clone(),
            Some(&lab.os),
            "kept-sans",
            Rebuild::Update(format),
            |db| add_kept_sans(&lab, db, &[("Kept-VF.ttf", variable_font())]),
            |file| {
                trashed.push(file.to_path_buf());
                fs::remove_file(file).map_err(|err| err.to_string())
            },
        )
        .unwrap();
        (report, trashed.len())
    };
    // The new font isn't as heavy as the heaviest old one, which therefore stays.
    let (report, trashed) = update(FormatPreference::StaticPreferred);
    assert!(report.has_wanted_format);
    assert_eq!((report.written, report.removed, trashed), (1, 2, 2));
    let state = lab.saved_state();
    let active = ActiveSelection::files(["Kept-VF.ttf", "Kept-Black.ttf"].map(String::from));
    assert_eq!(state.active["kept-sans"], active);
}

#[test]
fn a_link_changes_only_where_a_font_comes_from() {
    let lab = Lab::used();
    let file = lab.paths.family_manifest("lato");
    let mut manifest = FamilyManifest::load(&file).unwrap();
    manifest.source_version = Some("v1".into());
    manifest.details_edited = true;
    manifest.source_url = Some("https://example.com/mine".into());
    manifest.save(&file).unwrap();
    let link = FontLink {
        font: "lato-2".into(),
        offer: FontSourceOffer {
            provider: ProviderKind::GoogleFonts,
            provider_font_id: "lato-2".into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: Some("https://example.com/theirs".into()),
            is_variable: false,
            download_url: None,
            version: None,
            preview_font_url: None,
            styles: Vec::new(),
            missing_charsets: Vec::new(),
        },
    };
    let set = |link| {
        let snap = link_family(lab.paths.clone(), Some(&lab.os), "lato", link).unwrap();
        let mut families = snap.local_families.into_iter();
        let lato = families.find(|family| family.slug == "lato").unwrap();
        (lato.source, lato.source_font)
    };
    let linked = (Some("google_fonts".into()), Some("lato-2".into()));
    assert_eq!(set(Some(&link)), linked);
    let expected = FamilyManifest {
        source: linked.0,
        source_font: linked.1,
        source_version: None,
        ..manifest
    };
    assert_eq!(FamilyManifest::load(&file).unwrap(), expected);
    assert_eq!(set(None), (None, None));

    fs::write(&file, "not = [valid").unwrap();
    assert!(link_family(lab.paths.clone(), None, "lato", None).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "not = [valid");
}

#[test]
fn fonts_that_exist_more_than_once_are_found() {
    let lab = lab_with_kept_sans();
    let system = lab.paths.root.parent().unwrap().join("system");
    fs::create_dir_all(&system).unwrap();
    let kept = lab.paths.family_dir("kept-sans");
    let entry = |name: &str, family: &str, style: &str, weight| SystemFontEntry {
        family_name: family.into(),
        subfamily_name: style.into(),
        designer: None,
        foundry: None,
        path: system.join(name),
        face_index: 0,
        format: FontFormat::Ttf,
        is_variable: false,
        axes: Vec::new(),
        weight,
        style: FontStyle::Normal,
        origin: SystemFontOrigin::UserInstalled,
        removal: Removal::Allowed,
        scripts: Default::default(),
    };
    let find = |system: Vec<SystemFontEntry>| {
        let snap = lab.load();
        let families = snap.local_families.into_iter();
        let fonts = AllFonts {
            library: lab.paths.library.clone(),
            families: families.map(|family| (family.slug, family.name)).collect(),
            files: snap.local_files_by_family,
            system,
        };
        let found = find_doubles(&fonts).into_iter();
        let found = found.map(|double| (double.slug, double.kind, double.fix));
        found.collect::<Vec<_>>()
    };
    let write =
        |path: PathBuf, font: TestFontSpec| fs::write(path, build_test_font(&font)).unwrap();
    let kept_sans = |kind, fix| ("kept-sans".to_string(), kind, fix);
    let off = |files: &[&str]| Fix::TurnOff(files.iter().map(|file| file.to_string()).collect());
    assert_eq!(find(Vec::new()), []);

    // The same file, then another one with the same style
    let bold = entry("Bold.ttf", "Kept Sans", "Bold", 700);
    fs::copy(kept.join("Kept-Bold.ttf"), &bold.path).unwrap();
    let same = kept_sans(DoubleKind::SameInSystem, Fix::KeepLibrary);
    assert_eq!(find(vec![bold.clone()]), [same]);
    let mut built_in = bold.clone();
    built_in.removal = Removal::Never;
    assert_eq!(
        find(vec![built_in]),
        [kept_sans(DoubleKind::SameInSystem, off(&["Kept-Bold.ttf"]))]
    );
    write(
        bold.path.clone(),
        static_font("Bold", 700).with_designer("Else"),
    );
    let other = |fix| [kept_sans(DoubleKind::OtherVersionInSystem, fix)];
    assert_eq!(find(vec![bold.clone()]), other(Fix::KeepLibrary));
    // A newer version is never thrown away.
    let newer = TestFontSpec {
        version: Some("Version 1.1".into()),
        ..static_font("Bold", 700)
    };
    write(bold.path.clone(), newer);
    assert_eq!(find(vec![bold.clone()]), other(off(&["Kept-Bold.ttf"])));
    // The system lacks most of what a variable font in the library can do.
    write(bold.path.clone(), variable_font());
    fs::rename(kept.join("Kept-Bold.ttf"), system.join("moved")).unwrap();
    let vf = kept.join("Kept-VF.ttf");
    write(vf.clone(), variable_font());
    write(bold.path.clone(), static_font("Bold", 700));
    let mut built_in = bold;
    built_in.removal = Removal::Never;
    let found = find(vec![built_in]);
    assert!(found.contains(&other(Fix::ByHand)[0]), "{found:?}");
    fs::remove_file(vf).unwrap();
    fs::rename(system.join("moved"), kept.join("Kept-Bold.ttf")).unwrap();

    // Another style isn't a double, and neither is one file with two entries.
    let thin = entry("Thin.ttf", "Kept Sans", "Thin", 100);
    write(thin.path.clone(), static_font("Thin", 100));
    let solo = entry("Solo.ttf", "Solo", "Regular", 400);
    let solo_font = || TestFontSpec::default().with_family("Solo");
    write(solo.path.clone(), solo_font().with_weight(400));
    assert_eq!(find(vec![thin, solo.clone(), solo.clone()]), []);
    let again = entry("Solo-2.ttf", "Solo", "Regular", 400);
    write(again.path.clone(), solo_font().with_weight(400));
    let twice = (
        "solo".to_string(),
        DoubleKind::TwiceInSystem,
        Fix::KeepLibrary,
    );
    assert_eq!(find(vec![solo, again]), [twice]);

    write(kept.join("Kept-VF.ttf"), variable_font());
    write(
        kept.join("Bold-2.ttf"),
        static_font("Bold", 700).with_designer("Else"),
    );
    let statics = off(&["Bold-2.ttf", "Kept-Bold.ttf", "Kept-Regular.ttf"]);
    let expected = [
        kept_sans(DoubleKind::TwiceInLibrary, off(&["Kept-Bold.ttf"])),
        kept_sans(DoubleKind::BothFormats, statics),
    ];
    assert_eq!(find(Vec::new()), expected);
}

#[test]
fn only_older_or_equal_system_files_are_dropped_for_those_in_the_library() {
    let lab = lab_with_kept_sans();
    let system = TempDir::new().unwrap();
    let bin = TempDir::new().unwrap();
    let install = |file: &str, version: &str, font: TestFontSpec| {
        let version = Some(format!("Version {version}"));
        let font = TestFontSpec { version, ..font };
        let path = system.path().join(file);
        fs::write(&path, build_test_font(&font)).unwrap();
        path
    };
    let solo = || TestFontSpec::default().with_family("Solo");
    let family = |slug: &str, files| SystemFamily {
        slug: slug.into(),
        name: slug.into(),
        files,
        keep_newest: true,
    };
    let families = [
        family(
            "kept-sans",
            vec![
                install("Bold.ttf", "0.9", static_font("Bold", 700)),
                install("Black.ttf", "1.1", static_font("Black", 900)),
                install("Thin.ttf", "1.0", static_font("Thin", 100)),
            ],
        ),
        family(
            "solo",
            vec![
                install("Solo-Old.ttf", "1.015", solo()),
                install("Solo-New.ttf", "1.1", solo()),
            ],
        ),
    ];
    let trash = |path: &Path| {
        fs::rename(path, bin.path().join(path.file_name().unwrap())).unwrap();
        Ok(())
    };
    let (report, _) =
        move_system_fonts(lab.paths.clone(), &lab.os, &families, trash, |_| {}, |_| {}).unwrap();

    // The library has an older Black, so nobody decides for the user.
    let kept: Vec<&str> = report.kept.iter().map(|(file, _)| &file[..]).collect();
    assert_eq!(kept, ["Black.ttf"]);
    assert!(system.path().join("Black.ttf").exists());
    let gone = ["Bold.ttf", "Thin.ttf", "Solo-Old.ttf", "Solo-New.ttf"];
    assert!(gone.iter().all(|file| bin.path().join(file).exists()));
    let files = [
        "Kept-Black.ttf",
        "Kept-Bold.ttf",
        "Kept-Regular.ttf",
        "Thin.ttf",
    ];
    assert_eq!(font_files(&lab), files);
    let solo = lab.paths.family_dir("solo");
    assert!(solo.join("Solo-New.ttf").exists() && !solo.join("Solo-Old.ttf").exists());
}
