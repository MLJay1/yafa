use std::collections::{BTreeSet, HashSet};

use tempfile::TempDir;
use yafa_core::{
    ActiveSelection, AppConfig, FamilyManifest, FormatPreference, LicenseKind, YafaState,
};

#[test]
fn app_config_round_trip() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("yafa").join("config.toml");

    let cfg = AppConfig {
        library_path: tmp.path().join("YafaFonts"),
    };
    cfg.save(&cfg_path).expect("save config");

    let loaded = AppConfig::load(&cfg_path).expect("load config");
    assert_eq!(loaded, cfg);

    // Atomic rewrite should overwrite cleanly.
    let updated = AppConfig {
        library_path: tmp.path().join("CustomFonts"),
    };
    updated.save(&cfg_path).expect("overwrite config");
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), updated);
}

#[test]
fn yafa_state_round_trip_and_deterministic_toml() {
    let tmp = TempDir::new().unwrap();
    let state_path = tmp.path().join("yafa.toml");

    let mut state = YafaState::default();
    state.preferences.format_preference = FormatPreference::VariablePreferred;
    state.preferences.commercial_safe_only = true;
    state.preferences.preview_cache_max_mb = 250;
    state.preferences.sample_text = Some("Sphinx of black quartz".to_string());

    state.set_favorite("inter", true);
    state.set_favorite("clash-display", true);
    state.add_to_collection("Headlines", "clash-display");
    state.add_custom_tag("inter", "  UI Clean ");
    state.set_family_active("inter", true);
    state.set_file_active("syne", "Syne-Bold.otf", true);
    state.set_file_active("syne", "Syne-Regular.otf", true);

    state.save(&state_path).expect("save state");
    let loaded = YafaState::load(&state_path).expect("load state");
    assert_eq!(loaded, state);

    assert_eq!(loaded.active.get("inter"), Some(&ActiveSelection::all()));
    assert_eq!(
        loaded.active.get("syne"),
        Some(&ActiveSelection::files([
            "Syne-Bold.otf".to_string(),
            "Syne-Regular.otf".to_string(),
        ]))
    );
    assert!(loaded.custom_tags["inter"].contains("ui-clean"));

    // Verify deterministic serialization.
    let first_text = std::fs::read_to_string(&state_path).unwrap();
    loaded.save(&state_path).unwrap();
    let second_text = std::fs::read_to_string(&state_path).unwrap();
    assert_eq!(first_text, second_text);
}

#[test]
fn missing_active_entries_are_reported_and_only_removed_on_request() {
    let mut state = YafaState::default();
    state.set_family_active("deleted-family", true);
    state.set_file_active("partial-family", "Keep.otf", true);
    state.set_file_active("partial-family", "Gone.otf", true);
    state.set_file_active("now-empty", "Removed.ttf", true);

    let existing_families: HashSet<String> = ["partial-family", "now-empty"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let existing_rel_paths: HashSet<String> = ["partial-family/Keep.otf"]
        .into_iter()
        .map(str::to_string)
        .collect();

    let before = state.clone();
    let missing = state.missing_active_entries(&existing_rel_paths, &existing_families);
    assert_eq!(
        missing,
        [
            "deleted-family",
            "now-empty/Removed.ttf",
            "partial-family/Gone.otf"
        ]
    );
    assert_eq!(state, before);

    state.forget_active_entries(&missing);
    assert_eq!(state.active.len(), 1);
    assert_eq!(
        state.active.get("partial-family"),
        Some(&ActiveSelection::files(["Keep.otf".to_string()]))
    );
}

#[test]
fn family_manifest_round_trip() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("family.toml");

    let manifest = FamilyManifest {
        schema_version: 1,
        slug: "clash-display".to_string(),
        name: "Clash Display".to_string(),
        source: Some("fontshare".to_string()),
        source_url: Some("https://www.fontshare.com/fonts/clash-display".to_string()),
        designer: Some("Indian Type Foundry".to_string()),
        foundry: Some("Indian Type Foundry".to_string()),
        license: LicenseKind::ItfFree,
        license_text_file: Some("LICENSE.txt".to_string()),
        tags: BTreeSet::from(["display".to_string(), "modern".to_string()]),
    };

    manifest.save(&path).expect("save manifest");
    let loaded = FamilyManifest::load(&path).expect("load manifest");
    assert_eq!(loaded, manifest);
}

#[test]
fn activate_on_install_defaults_true_and_round_trips_and_custom_tag_removal() {
    let tmp = TempDir::new().unwrap();
    let state_path = tmp.path().join("yafa.toml");

    // Older yafa.toml without activate_on_install should default to true.
    std::fs::write(
        &state_path,
        "schema_version = 1\n[preferences]\ncommercial_safe_only = true\n",
    )
    .unwrap();
    let loaded_legacy = YafaState::load(&state_path).expect("load legacy state");
    assert!(loaded_legacy.preferences.activate_on_install);

    // Explicitly toggling to false persists cleanly.
    let mut state = YafaState::default();
    assert!(state.preferences.activate_on_install);
    state.preferences.activate_on_install = false;
    state.add_custom_tag("inter", "Editorial");
    state.add_custom_tag("inter", "Clean");
    state.remove_custom_tag("inter", "editorial");
    assert!(!state.custom_tags["inter"].contains("editorial"));
    assert!(state.custom_tags["inter"].contains("clean"));
    state.remove_custom_tag("inter", "clean");
    assert!(!state.custom_tags.contains_key("inter"));

    state.save(&state_path).unwrap();
    let loaded = YafaState::load(&state_path).unwrap();
    assert!(!loaded.preferences.activate_on_install);
}
