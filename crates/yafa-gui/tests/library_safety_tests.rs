//! Startup, recovery and save-guard behavior with a fake OS layer and temporary folders.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use tempfile::TempDir;
use yafa_core::{LibraryProblem, LicenseKind, YafaPaths, YafaState};
use yafa_gui::{
    AppEffect, AppState, LibrarySnapshot, LoadOptions, Message, NavView, Recovery, apply_message,
    load_library, recover_library,
};
use yafa_os::{
    ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont, OsFontManager,
    Result, SystemFontEntry,
};

#[derive(Default)]
struct FakeOs(Mutex<BTreeSet<(String, String)>>);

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
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport> {
        let mut report = ActivationReport::default();
        for t in targets {
            let key = (t.family_slug.clone(), t.filename.clone());
            self.0.lock().unwrap().insert(key);
            report.activated.push(t.source_path.clone());
        }
        Ok(report)
    }
    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport> {
        for key in targets {
            self.0.lock().unwrap().remove(key);
        }
        Ok(DeactivationReport::default())
    }
    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        let active = self.0.lock().unwrap();
        Ok(active
            .iter()
            .map(|(slug, name)| ManagedActiveFont {
                family_slug: slug.clone(),
                filename: name.clone(),
                active_path: Path::new(slug).join(name),
            })
            .collect())
    }
    fn is_up_to_date(&self, _: &ActivationTarget, _: &ManagedActiveFont) -> bool {
        true
    }
    fn discover_system_fonts(&self) -> Result<Vec<SystemFontEntry>> {
        Ok(Vec::new())
    }
    fn flush_os_cache(&self) -> Result<()> {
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
