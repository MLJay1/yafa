//! The log is meant to be sent to others, so nothing personal may end up in it.

use std::path::PathBuf;

use yafa_core::{LibraryIssue, YafaPaths};
use yafa_gui::log_file::line_about;
use yafa_gui::{
    CatalogSyncResult, InstallEnd, InstallOutcome, LibrarySnapshot, Message, MoveReport,
    ProviderFailure, SystemFamily,
};

/// Everything the messages below contain that is about the user.
const PERSONAL: [&str; 6] = ["Ada", "Smith", "Users", "Secret", "ttf", "7777"];

const PROBLEM: &str = r"I/O error at 'C:\Users\Ada Smith\Secret (os error 7777) Grotesk.ttf': access denied (os error 5)";

fn snapshot() -> Box<LibrarySnapshot> {
    let root = PathBuf::from(r"C:\Users\Ada Smith\Secret");
    let mut snap = LibrarySnapshot::empty(YafaPaths::from_roots(root.clone(), root));
    snap.notice = Some("Imported Secret Grotesk.".into());
    snap.issues = vec![LibraryIssue::warning("Secret.ttf", PROBLEM)];
    snap.missing_active = vec!["Secret Grotesk".into()];
    snap.activation_problem = Some(PROBLEM.into());
    snap.local_files_by_family
        .insert("Secret".into(), Vec::new());
    Box::new(snap)
}

#[test]
fn the_log_contains_kinds_and_codes_of_errors_but_nothing_personal() {
    let problem = || PROBLEM.to_string();
    let family = SystemFamily {
        slug: "secret".into(),
        name: "Secret".into(),
        files: vec![PathBuf::from(r"C:\Users\Ada\Secret.ttf")],
        keep_newest: false,
    };
    let report = MoveReport {
        moved: ["Secret Sans".to_string()].into(),
        kept: vec![("Secret.ttf".into(), problem())],
        in_use: vec![family],
        is_refused: false,
    };
    let slugs = vec!["Secret".to_string()];
    let outcome = InstallOutcome {
        families: ["Secret".to_string()].into(),
        activation_problem: Some(problem()),
        ..Default::default()
    };
    let failure = ProviderFailure {
        provider_id: "Ada".into(),
        reason: problem(),
    };
    let with_code = [
        Message::SyncFailed(problem()),
        Message::LibraryReloaded(snapshot()),
        Message::FontsImported(Err(problem())),
        Message::FamiliesUninstalled(Err(problem())),
        Message::LinkedFontsFound {
            link: "https://example.com/Secret.zip".into(),
            result: Err(problem()),
        },
        Message::StateSaved {
            revision: 1,
            problem: Some(problem()),
        },
        Message::SystemFontsMoved {
            slugs: slugs.clone(),
            result: Ok((report, snapshot())),
        },
        Message::SystemFontsMoved {
            slugs,
            result: Err(problem()),
        },
        Message::InstallFinished {
            slug: "Secret".into(),
            end: InstallEnd::Done(outcome),
        },
        Message::InstallFinished {
            slug: "Secret".into(),
            end: InstallEnd::Failed(problem()),
        },
        Message::FamiliesExported {
            title: "Secret".into(),
            path: r"C:\Users\Ada\Secret.zip".into(),
            result: Err(problem()),
        },
        Message::CatalogSynced(Ok(CatalogSyncResult {
            families: Vec::new(),
            attempted: ["Ada".to_string()].into(),
            failures: vec![failure],
        })),
    ];
    for message in with_code {
        let line = line_about(&message).expect("problems are logged");
        assert!(line.contains("problem=io code=5"), "{line}");
        for word in PERSONAL {
            assert!(!line.contains(word), "{word} in {line}");
        }
    }

    let imported = Message::FontsImported(Ok(snapshot()));
    let line = line_about(&imported).unwrap();
    assert!(PERSONAL.iter().all(|word| !line.contains(word)), "{line}");
    for private in [
        Message::SearchChanged("Secret".into()),
        Message::SampleTextChanged("Secret".into()),
        Message::ToggleFavorite("Secret".into()),
    ] {
        assert_eq!(line_about(&private), None);
    }
}
