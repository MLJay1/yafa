//! `sync_active_fonts` behavior with an in-memory OS layer; touches no real OS state.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tempfile::TempDir;
use yafa_core::{CacheDb, CollisionPolicy, YafaPaths, YafaState, reconcile_startup};
use yafa_os::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, Result, SystemFontOrigin, scan_system_fonts, sync_active_fonts,
};

type Key = (String, String);

/// Keeps "active" copies in a folder, like the Windows manager, without registering them.
struct FakeOs {
    dir: PathBuf,
    rejects: BTreeSet<String>,
    active: Mutex<BTreeMap<Key, PathBuf>>,
}

impl FakeOs {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            rejects: BTreeSet::new(),
            active: Mutex::default(),
        }
    }

    fn copy_of(&self, filename: &str) -> Option<Vec<u8>> {
        let active = self.active.lock().unwrap();
        let (_, path) = active.iter().find(|((_, name), _)| name == filename)?;
        fs::read(path).ok()
    }
}

impl OsFontManager for FakeOs {
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport> {
        let mut report = ActivationReport::default();
        for t in targets {
            if self.rejects.contains(&t.filename) {
                report.failed.push(ActivationFailure {
                    family_slug: t.family_slug.clone(),
                    filename: t.filename.clone(),
                    reason: "rejected".into(),
                });
                continue;
            }
            let path = self.dir.join(&t.family_slug).join(&t.filename);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(&t.source_path, &path).unwrap();
            let key = (t.family_slug.clone(), t.filename.clone());
            self.active.lock().unwrap().insert(key, path.clone());
            report.activated.push(path);
        }
        Ok(report)
    }

    fn deactivate_fonts(&self, targets: &[Key]) -> Result<DeactivationReport> {
        let mut report = DeactivationReport::default();
        for key in targets {
            if let Some(path) = self.active.lock().unwrap().remove(key) {
                fs::remove_file(&path).unwrap();
                report.deactivated.push(path);
            }
        }
        Ok(report)
    }

    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        let active = self.active.lock().unwrap();
        Ok(active
            .iter()
            .map(|((slug, name), path)| ManagedActiveFont {
                family_slug: slug.clone(),
                filename: name.clone(),
                active_path: path.clone(),
                is_registered: true,
            })
            .collect())
    }

    /// Every file in the folder next to the active copies.
    fn system_font_files(&self) -> Result<Vec<(PathBuf, SystemFontOrigin)>> {
        let entries = fs::read_dir(self.dir.with_file_name("system"));
        Ok(entries
            .into_iter()
            .flatten()
            .map(|entry| (entry.unwrap().path(), SystemFontOrigin::UserInstalled))
            .collect())
    }

    fn flush_os_cache(&self) -> Result<()> {
        Ok(())
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    fs::read(dir.join(name)).unwrap()
}

struct Lab {
    _tmp: TempDir,
    paths: YafaPaths,
    db: CacheDb,
    state: YafaState,
    os: FakeOs,
}

/// Library with Lato and JetBrains Mono, both active.
fn lab() -> Lab {
    let tmp = TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    for (slug, file) in [
        ("lato", "Lato-Regular.ttf"),
        ("mono", "JetBrainsMono-Regular.ttf"),
    ] {
        fs::create_dir_all(paths.family_dir(slug)).unwrap();
        fs::write(paths.family_dir(slug).join(file), fixture(file)).unwrap();
    }
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();
    let mut lab = Lab {
        os: FakeOs::new(tmp.path().join("os")),
        _tmp: tmp,
        paths,
        db,
        state: YafaState::default(),
    };
    lab.state.set_family_active("lato", true);
    lab.state.set_family_active("mono", true);
    lab.reconcile();
    lab
}

impl Lab {
    fn reconcile(&mut self) {
        let policy = CollisionPolicy::Prompt;
        reconcile_startup(&self.paths, &mut self.db, &mut self.state, policy).unwrap();
    }

    fn sync(&self) -> yafa_os::SyncReport {
        sync_active_fonts(&self.os, &self.paths, &self.db, &self.state).unwrap()
    }
}

#[test]
fn changed_library_files_replace_the_active_copy() {
    let mut lab = lab();
    assert_eq!(lab.sync().activated, 2);
    let settled = lab.sync();
    assert_eq!((settled.activated, settled.updated), (0, 0));

    let new_version = fixture("OpenSans-VF.ttf");
    let library_file = lab.paths.family_dir("lato").join("Lato-Regular.ttf");
    fs::write(&library_file, &new_version).unwrap();
    lab.reconcile();

    let report = lab.sync();
    assert_eq!(report.updated, 1);
    assert!(report.failures.is_empty());
    assert!(lab.os.copy_of("Lato-Regular.ttf").unwrap() == new_version);
    assert_eq!(lab.sync().updated, 0);
}

#[test]
fn a_damaged_new_version_does_not_replace_a_working_font() {
    let lab = lab();
    lab.sync();
    let library_file = lab.paths.family_dir("lato").join("Lato-Regular.ttf");
    fs::write(&library_file, b"half synced").unwrap();

    let report = lab.sync();
    assert_eq!(report.updated, 0);
    assert_eq!(report.failures.len(), 1);
    assert!(lab.os.copy_of("Lato-Regular.ttf").unwrap() == fixture("Lato-Regular.ttf"));
}

#[test]
fn one_rejected_font_does_not_stop_the_others() {
    let mut lab = lab();
    lab.sync();

    lab.state.set_family_active("lato", false);
    lab.state.set_family_active("mono", false);
    lab.state.set_family_active("extra", true);
    for name in ["A.ttf", "B.ttf"] {
        let path = lab.paths.family_dir("extra").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, fixture("OpenSans-VF.ttf")).unwrap();
    }
    lab.os.rejects.insert("A.ttf".into());
    lab.reconcile();

    let report = lab.sync();
    assert_eq!((report.activated, report.deactivated), (1, 2));
    assert_eq!(report.failure_summary().as_deref(), Some("A.ttf: rejected"));
}

#[test]
fn an_unavailable_library_never_deactivates_fonts() {
    let lab = lab();
    lab.sync();
    fs::rename(&lab.paths.root, lab.paths.root.with_extension("away")).unwrap();

    assert!(sync_active_fonts(&lab.os, &lab.paths, &lab.db, &lab.state).is_err());
    assert!(lab.os.copy_of("Lato-Regular.ttf").is_some());
}

#[test]
fn unchanged_system_fonts_are_not_read_again() {
    let mut lab = lab();
    let dir = lab.os.dir.with_file_name("system");
    fs::create_dir_all(&dir).unwrap();
    let (lato, broken) = (dir.join("a.ttf"), dir.join("b.ttf"));
    fs::write(&lato, fixture("Lato-Regular.ttf")).unwrap();
    fs::write(&broken, b"not a font").unwrap();

    let families = |lab: &mut Lab| -> Vec<String> {
        let fonts = scan_system_fonts(&lab.os, Some(&mut lab.db)).unwrap();
        fonts.into_iter().map(|font| font.family_name).collect()
    };
    assert_eq!(families(&mut lab), ["Lato"]);
    let known = lab.db.system_font_files().unwrap();
    assert_eq!(known.len(), 2);
    assert!(known[broken.to_str().unwrap()].faces.is_empty());

    // What the cache says is used as long as size and time are the same.
    let key = lato.to_str().unwrap().to_owned();
    let mut remembered = known[&key].clone();
    remembered.faces[0].family_name = "From the cache".into();
    lab.db
        .update_system_font_files(&[(key, remembered)], &[])
        .unwrap();
    assert_eq!(families(&mut lab), ["From the cache"]);

    fs::write(&lato, fixture("JetBrainsMono-Regular.ttf")).unwrap();
    fs::remove_file(&broken).unwrap();
    assert_eq!(families(&mut lab), ["JetBrains Mono"]);
    assert_eq!(lab.db.system_font_files().unwrap().len(), 1);
    assert_eq!(lab.os.discover_system_fonts().unwrap().len(), 1);
}
