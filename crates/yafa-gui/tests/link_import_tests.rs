//! Importing fonts from a link, up to the download.

use yafa_core::YafaPaths;
use yafa_gui::{AppEffect, AppState, Message, apply_message};
use yafa_sources::LinkedFonts;

const LINK: &str = "https://github.com/ada/readerly";

fn fonts(name: &str) -> LinkedFonts {
    LinkedFonts {
        name: name.into(),
        files: vec![(String::new(), format!("https://example.com/{name}"))],
        licenses: Vec::new(),
        is_folder: false,
        size: None,
        page: LINK.into(),
    }
}

fn found(names: &[&str]) -> Message {
    Message::LinkedFontsFound {
        link: LINK.into(),
        result: Ok(names.iter().map(|name| fonts(name)).collect()),
    }
}

fn looking() -> AppState {
    let paths = YafaPaths::from_roots("Fonts".into(), "cache".into());
    let mut state = AppState::workspace(paths);
    let effects = apply_message(&mut state, Message::OpenLinkImport);
    assert_eq!(effects, [AppEffect::FocusLinkInput]);
    apply_message(&mut state, Message::LinkTyped(LINK.into()));
    let effects = apply_message(&mut state, Message::FindLinkedFonts);
    assert_eq!(effects, [AppEffect::FindLinkedFonts(LINK.into())]);
    state
}

#[test]
fn only_a_single_download_starts_without_a_question() {
    let mut state = looking();
    assert_eq!(apply_message(&mut state, found(&["a.zip", "b.zip"])), []);
    assert_eq!(state.link_import.as_ref().unwrap().found.len(), 2);

    let mut state = looking();
    let effects = apply_message(&mut state, found(&["a.zip"]));
    let download = AppEffect::DownloadLinked(Box::new(fonts("a.zip")));
    assert_eq!(effects, [download]);
    assert!(state.link_import.is_none());
}

#[test]
fn late_answers_are_ignored() {
    let mut state = looking();
    apply_message(&mut state, Message::LinkTyped("https://example.com".into()));
    assert_eq!(apply_message(&mut state, found(&["a.zip"])), []);
    apply_message(&mut state, Message::CloseLinkImport);
    assert_eq!(apply_message(&mut state, found(&["a.zip"])), []);
    assert!(state.link_import.is_none());

    let mut state = looking();
    apply_message(&mut state, found(&["a.zip"]));
    let id = fonts("a.zip").id().to_string();
    apply_message(&mut state, Message::CancelLinked(id));
    let failed = Message::LinkedDownloaded {
        fonts: Box::new(fonts("a.zip")),
        result: Err("no connection".into()),
    };
    apply_message(&mut state, failed);
    assert!(state.link_import.is_none());
}

#[test]
fn a_failed_download_opens_the_window_again_with_the_link() {
    let mut state = looking();
    apply_message(&mut state, found(&["a.zip"]));
    let failed = Message::LinkedDownloaded {
        fonts: Box::new(fonts("a.zip")),
        result: Err("no connection".into()),
    };
    let effects = apply_message(&mut state, failed);
    assert_eq!(effects, [AppEffect::FocusLinkInput]);
    let window = state.link_import.unwrap();
    assert_eq!(window.link, LINK);
    assert_eq!(window.problem.as_deref(), Some("no connection"));
}
