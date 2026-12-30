//! Noticing downloaded fonts, with a temporary folder.

use std::fs;
use std::path::PathBuf;

use common::{TestFontSpec, build_test_font, build_zip};
use tempfile::TempDir;
use yafa_gui::downloads::Downloads;
use yafa_gui::{AppEffect, AppState, Message, apply_message};

#[path = "../../yafa-core/tests/common/mod.rs"]
mod common;

#[test]
fn only_complete_new_downloads_with_fonts_are_reported() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("Downloads");
    let font = build_test_font(&TestFontSpec::default());
    let archive = build_zip(&[("Font.ttf", &font), ("readme.txt", b"Hello")]);
    let mut downloads = Downloads::default();

    // The folder may appear later. What is in it by then isn't new.
    assert!(downloads.look(&folder).is_empty());
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("old.zip"), &archive).unwrap();
    for _ in 0..3 {
        assert!(downloads.look(&folder).is_empty());
    }

    // A slow download: an empty file, then one that still grows.
    let new = folder.join("New.ZIP");
    let steps: [&[u8]; 3] = [b"", &archive[..archive.len() / 2], &archive];
    for bytes in steps {
        fs::write(&new, bytes).unwrap();
        assert!(downloads.look(&folder).is_empty());
        if bytes.len() < archive.len() {
            assert!(downloads.look(&folder).is_empty());
        }
    }
    assert_eq!(downloads.look(&folder), [new]);
    assert!(downloads.look(&folder).is_empty());

    fs::write(folder.join("photos.zip"), build_zip(&[("a.jpg", b"x")])).unwrap();
    fs::write(folder.join("broken.ttf"), b"no font").unwrap();
    fs::write(folder.join("font.ttf"), &font).unwrap();
    assert!(downloads.look(&folder).is_empty());
    assert_eq!(downloads.look(&folder), [folder.join("font.ttf")]);

    // The same name again is another download.
    fs::remove_file(folder.join("font.ttf")).unwrap();
    assert!(downloads.look(&folder).is_empty());
    fs::write(folder.join("font.ttf"), &font).unwrap();
    assert!(downloads.look(&folder).is_empty());
    assert_eq!(downloads.look(&folder), [folder.join("font.ttf")]);
}

#[test]
fn downloads_are_offered_only_if_wanted_and_not_made_by_yafa() {
    let paths = yafa_core::YafaPaths::from_roots("Fonts".into(), "cache".into());
    let mut state = AppState::workspace(paths);
    let (font, export) = (PathBuf::from("font.zip"), PathBuf::from("export.zip"));
    let both = Message::FontsDownloaded(vec![font.clone(), export.clone()]);
    apply_message(&mut state, both.clone());
    assert!(state.downloads.is_empty());

    assert_eq!(
        apply_message(&mut state, Message::ToggleWatchDownloads),
        [AppEffect::SaveWatchDownloads(true)]
    );
    let exported = Message::FamiliesExported {
        title: "Kit".into(),
        path: export,
        result: Err("The disk is full".into()),
    };
    apply_message(&mut state, exported);
    apply_message(&mut state, both.clone());
    apply_message(&mut state, both);
    assert_eq!(state.downloads, std::slice::from_ref(&font));

    let effects = apply_message(&mut state, Message::ImportDownloads);
    assert_eq!(effects, [AppEffect::ImportDroppedPaths(vec![font])]);
    assert!(state.downloads.is_empty());
}
