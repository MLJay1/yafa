use std::collections::{BTreeSet, HashSet};

use tempfile::TempDir;
use yafa_core::{
    ActiveSelection, AppConfig, AppIcon, AppPalette, Appearance, Design, FamilyManifest,
    FormatPreference, GridLayout, LicenseKind, StartView, ViewLayouts, WindowGeometry, YafaState,
    parse_hex_color,
};

#[test]
fn app_config_round_trip() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("yafa").join("config.toml");

    let cfg = AppConfig {
        library_path: tmp.path().join("YafaFonts"),
        window: None,
        appearance: Default::default(),
        layouts: Default::default(),
        start_view: Default::default(),
        app_updates: Default::default(),
        watch_downloads: false,
    };
    cfg.save(&cfg_path).expect("save config");

    let loaded = AppConfig::load(&cfg_path).expect("load config");
    assert_eq!(loaded, cfg);

    // Atomic rewrite should overwrite cleanly.
    let updated = AppConfig {
        library_path: tmp.path().join("CustomFonts"),
        window: Some(WindowGeometry {
            width: 1280,
            height: 800,
            x: Some(120),
            y: Some(-40),
            maximized: false,
        }),
        appearance: Default::default(),
        layouts: Default::default(),
        start_view: Default::default(),
        app_updates: Default::default(),
        watch_downloads: false,
    };
    updated.save(&cfg_path).expect("overwrite config");
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), updated);
}

#[test]
fn app_config_backward_compat_and_window_geometry_round_trip() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");

    // Legacy config.toml without `[window]` deserializes with `window: None`.
    let legacy_root = tmp.path().join("LegacyFonts");
    std::fs::write(
        &cfg_path,
        format!(
            "library_path = {:?}\n",
            legacy_root.to_string_lossy().as_ref()
        ),
    )
    .unwrap();
    let loaded_legacy = AppConfig::load(&cfg_path).expect("load legacy config");
    assert_eq!(loaded_legacy.library_path, legacy_root);
    assert_eq!(loaded_legacy.window, None);

    // Saving with `window: None` omits the `[window]` table.
    loaded_legacy.save(&cfg_path).unwrap();
    let serialized_no_win = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(!serialized_no_win.contains("window"));

    // WindowGeometry without x/y omits optional coordinates and round-trips.
    let no_pos = AppConfig {
        library_path: legacy_root.clone(),
        window: Some(WindowGeometry {
            width: 1024,
            height: 700,
            x: None,
            y: None,
            maximized: false,
        }),
        appearance: Default::default(),
        layouts: Default::default(),
        start_view: Default::default(),
        app_updates: Default::default(),
        watch_downloads: false,
    };
    no_pos.save(&cfg_path).unwrap();
    let serialized_no_pos = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(!serialized_no_pos.contains("x ="));
    assert!(!serialized_no_pos.contains("y ="));
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), no_pos);

    // WindowGeometry with explicit position round-trips cleanly.
    let with_pos = AppConfig {
        library_path: legacy_root,
        window: Some(WindowGeometry {
            width: 1440,
            height: 900,
            x: Some(0),
            y: Some(64),
            maximized: false,
        }),
        appearance: Default::default(),
        layouts: Default::default(),
        start_view: Default::default(),
        app_updates: Default::default(),
        watch_downloads: false,
    };
    with_pos.save(&cfg_path).unwrap();
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), with_pos);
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
        source_font: None,
        source_version: None,
        source_url: Some("https://www.fontshare.com/fonts/clash-display".to_string()),
        designer: Some("Indian Type Foundry".to_string()),
        foundry: Some("Indian Type Foundry".to_string()),
        license: LicenseKind::ItfFree,
        license_text_file: Some("LICENSE.txt".to_string()),
        tags: BTreeSet::from(["display".to_string(), "modern".to_string()]),
        notes: Some(
            "Used for the \"Aurora\" posters.\nAsk before printing: 50 % black?".to_string(),
        ),
        details_edited: true,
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

#[test]
fn an_edit_only_changes_what_the_user_changed() {
    let mut before = YafaState::default();
    before.favorites.insert("old".into());
    before.set_family_active("lato", true);
    before
        .collections
        .insert("Web".into(), ["lato".into()].into());
    before
        .custom_tags
        .insert("lato".into(), ["a".into()].into());

    // Made in the app …
    let mut after = before.clone();
    after.favorites.remove("old");
    after.favorites.insert("mine".into());
    after.set_family_active("lato", false);
    after
        .collections
        .get_mut("Web")
        .unwrap()
        .insert("mono".into());
    after.custom_tags.remove("lato");
    after.preferences.sample_text = Some("Mine".into());

    // … while this happened in the file.
    let mut disk = before.clone();
    disk.set_family_active("installed", true);
    disk.favorites.insert("synced".into());
    disk.collections
        .get_mut("Web")
        .unwrap()
        .insert("inter".into());
    disk.collections.insert("Print".into(), BTreeSet::new());
    disk.custom_tags.get_mut("lato").unwrap().insert("b".into());
    disk.preferences.commercial_safe_only = !before.preferences.commercial_safe_only;

    let mut merged = disk.clone();
    merged.apply_edit(&before, &after);
    let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(merged.favorites, set(&["mine", "synced"]));
    assert!(!merged.active.contains_key("lato"));
    assert!(merged.active.contains_key("installed"));
    assert_eq!(merged.collections["Web"], set(&["inter", "lato", "mono"]));
    assert!(merged.collections.contains_key("Print"));
    assert_eq!(merged.custom_tags["lato"], set(&["b"]));
    assert_eq!(merged.preferences.sample_text.as_deref(), Some("Mine"));
    assert_eq!(
        merged.preferences.commercial_safe_only,
        disk.preferences.commercial_safe_only
    );

    // Applying the same edit again changes nothing, and no edit means no change.
    let again = merged.clone();
    merged.apply_edit(&before, &after);
    assert_eq!(merged, again);
    disk.apply_edit(&after, &after);
    assert_ne!(disk, merged);
    let mut same = before.clone();
    same.apply_edit(&before, &after);
    assert_eq!(same, after);
}

#[test]
fn collection_and_family_state_helpers_work_and_replay_via_apply_edit() {
    let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    let hash_set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<HashSet<_>>();

    let mut state = YafaState::default();
    state.add_to_collection("Brand", "inter");
    state.add_to_collection("Brand", "syne");
    state.add_to_collection("Brand", "remote-only");
    state.add_to_collection("Solo", "inter");
    state.set_favorite("inter", true);
    state.set_favorite("syne", true);
    state.add_custom_tag("inter", "ui");
    state.set_family_active("inter", true);
    state.set_file_active("syne", "Syne-Bold.otf", true);

    // 1. rename_collection validation & happy path
    assert!(!state.rename_collection("Brand", ""));
    assert!(!state.rename_collection("Brand", "   "));
    assert!(!state.rename_collection("Brand", "Brand"));
    assert!(!state.rename_collection("Brand", "  Brand "));
    assert!(!state.rename_collection("Missing", "New"));
    assert!(!state.rename_collection("Brand", "Solo"));
    assert!(state.rename_collection("Brand", "  Identity  "));
    assert!(!state.collections.contains_key("Brand"));
    assert_eq!(
        state.collections["Identity"],
        set(&["inter", "remote-only", "syne"])
    );

    // 2. set_collection_active respects local_slugs and counts only actual changes
    let local = hash_set(&["inter", "syne"]);
    assert_eq!(state.set_collection_active("Missing", &local, true), 0);
    // "inter" is already ActiveSelection::all(), "syne" upgrades from Files -> All,
    // "remote-only" is ignored because it is not in `local`.
    assert_eq!(state.set_collection_active("Identity", &local, true), 1);
    assert_eq!(state.active.get("inter"), Some(&ActiveSelection::all()));
    assert_eq!(state.active.get("syne"), Some(&ActiveSelection::all()));
    assert!(!state.active.contains_key("remote-only"));
    // Activating again changes nothing.
    assert_eq!(state.set_collection_active("Identity", &local, true), 0);

    // Deactivating clears both local members and reports 2 changes.
    assert_eq!(state.set_collection_active("Identity", &local, false), 2);
    assert!(!state.active.contains_key("inter"));
    assert!(!state.active.contains_key("syne"));
    assert_eq!(state.set_collection_active("Identity", &local, false), 0);

    // 3. remove_family clears active, favorites, custom_tags, and all collections (keeping empty ones)
    state.set_family_active("inter", true);
    assert!(state.remove_family("inter"));
    assert!(!state.active.contains_key("inter"));
    assert!(!state.favorites.contains("inter"));
    assert!(!state.custom_tags.contains_key("inter"));
    assert_eq!(state.collections["Identity"], set(&["remote-only", "syne"]));
    assert!(state.collections.contains_key("Solo"));
    assert!(state.collections["Solo"].is_empty());
    assert!(!state.remove_family("inter"));

    // 4. apply_edit replays rename_collection, set_collection_active, and remove_family
    //    without clobbering concurrent changes on disk.
    let mut base = YafaState::default();
    base.add_to_collection("OldName", "alpha");
    base.add_to_collection("OldName", "beta");
    base.add_to_collection("KeepEmpty", "gamma");
    base.set_favorite("gamma", true);
    base.add_custom_tag("gamma", "display");
    base.set_family_active("gamma", true);

    // User edits on `base`:
    let mut edited = base.clone();
    assert!(edited.rename_collection("OldName", "Renamed"));
    assert_eq!(
        edited.set_collection_active("Renamed", &hash_set(&["alpha", "beta"]), true),
        2
    );
    assert!(edited.remove_family("gamma"));

    // Concurrent changes saved on disk:
    let mut disk = base.clone();
    disk.set_favorite("synced-font", true);
    disk.set_family_active("synced-font", true);
    disk.add_to_collection("SyncedCol", "synced-font");

    disk.apply_edit(&base, &edited);

    assert!(!disk.collections.contains_key("OldName"));
    assert_eq!(disk.collections["Renamed"], set(&["alpha", "beta"]));
    assert!(disk.collections.contains_key("KeepEmpty"));
    assert!(disk.collections["KeepEmpty"].is_empty());
    assert_eq!(disk.collections["SyncedCol"], set(&["synced-font"]));
    assert_eq!(disk.active.get("alpha"), Some(&ActiveSelection::all()));
    assert_eq!(disk.active.get("beta"), Some(&ActiveSelection::all()));
    assert_eq!(
        disk.active.get("synced-font"),
        Some(&ActiveSelection::all())
    );
    assert!(!disk.active.contains_key("gamma"));
    assert!(!disk.favorites.contains("gamma"));
    assert!(disk.favorites.contains("synced-font"));
    assert!(!disk.custom_tags.contains_key("gamma"));
}

#[test]
fn the_appearance_is_kept_and_unknown_choices_do_no_harm() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    let mut cfg = AppConfig {
        library_path: tmp.path().join("YafaFonts"),
        window: None,
        appearance: Appearance {
            design: Design::Fluent,
            palette: AppPalette::Midnight,
            contrast: 45,
            icon: AppIcon::DarkTile,
        },
        layouts: Default::default(),
        start_view: Default::default(),
        app_updates: Default::default(),
        watch_downloads: false,
    };
    cfg.save(&cfg_path).unwrap();
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), cfg);

    // Palettes were called themes before there were designs.
    let saved = std::fs::read_to_string(&cfg_path).unwrap();
    let older = saved.replace("design = \"fluent\"\n", "");
    assert_ne!(older, saved);
    std::fs::write(&cfg_path, older).unwrap();
    let loaded = AppConfig::load(&cfg_path).unwrap().appearance;
    assert_eq!(loaded.design, Design::Editorial);
    assert_eq!(loaded.palette, AppPalette::Midnight);

    // From a newer version of yafa.
    let newer = saved
        .replace("fluent", "baroque")
        .replace("midnight", "aurora")
        .replace("dark_tile", "hologram");
    std::fs::write(&cfg_path, newer).unwrap();
    cfg.appearance.design = Design::Editorial;
    cfg.appearance.palette = AppPalette::Obsidian;
    cfg.appearance.icon = AppIcon::Tile;
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), cfg);
}

#[test]
fn layouts_and_the_start_view_are_kept_and_unknown_ones_do_no_harm() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("config.toml");
    let views = [
        ("my_library", GridLayout::List),
        ("system", GridLayout::OneColumn),
    ];
    let views = views.map(|(view, layout)| (view.to_string(), layout));
    let mut cfg = AppConfig {
        library_path: tmp.path().join("YafaFonts"),
        window: None,
        appearance: Appearance::default(),
        layouts: ViewLayouts {
            default: GridLayout::ThreeColumns,
            views: views.into(),
        },
        start_view: StartView::Favorites,
        app_updates: Default::default(),
        watch_downloads: false,
    };
    cfg.save(&cfg_path).unwrap();
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), cfg);
    assert_eq!(cfg.layouts.of("my_library"), GridLayout::List);
    assert_eq!(cfg.layouts.of("active"), GridLayout::ThreeColumns);

    let newer = std::fs::read_to_string(&cfg_path).unwrap();
    let newer = newer
        .replace("one_column", "masonry")
        .replace("favorites", "recently_used");
    std::fs::write(&cfg_path, newer).unwrap();
    cfg.start_view = StartView::MyLibrary;
    let views = &mut cfg.layouts.views;
    views.insert("system".into(), GridLayout::TwoColumns);
    assert_eq!(AppConfig::load(&cfg_path).unwrap(), cfg);
}

#[test]
fn a_maximized_window_saved_by_an_older_version_is_recognized() {
    let old = |x, y| WindowGeometry {
        width: 1536,
        height: 889,
        x: Some(x),
        y: Some(y),
        maximized: false,
    };
    let repaired = old(-7, -7).repaired();
    assert!(repaired.maximized);
    assert_eq!((repaired.width, repaired.x), (1320, None));
    // Beside the left edge, at the top, or on a screen above the main one.
    for normal in [old(-7, 40), old(0, 0), old(100, -900)] {
        assert_eq!(normal.repaired(), normal);
    }
}

#[test]
fn shortcuts_are_merged_and_what_is_no_text_is_left_out() {
    let file = "[preferences.shortcuts]\nundo = \"Ctrl+U\"\nselect_all = 5\n";
    let mut state: YafaState = toml::from_str(file).unwrap();
    assert_eq!(state.preferences.shortcuts.len(), 1);
    assert_eq!(state.preferences.shortcuts["undo"], "Ctrl+U");

    // An edit on this computer keeps the shortcut that another one has changed.
    let before = YafaState::default();
    let mut after = before.clone();
    let shortcuts = &mut after.preferences.shortcuts;
    shortcuts.insert("focus_search".into(), "Ctrl+K".into());
    state.apply_edit(&before, &after);
    assert_eq!(state.preferences.shortcuts.len(), 2);
    state.apply_edit(&after, &before);
    assert_eq!(state.preferences.shortcuts.len(), 1);
}

#[test]
fn preview_colors_are_saved_as_text_and_an_invalid_one_is_left_out() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("yafa.toml");
    let mut state = YafaState::default();
    state.preferences.preview_fg = Some([0x1B, 0x2C, 0x3D, 255]);
    state.save(&path).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("#1B2C3D"), "{written}");
    assert_eq!(
        YafaState::load(&path).unwrap().preferences,
        state.preferences
    );

    std::fs::write(&path, written.replace("#1B2C3D", "blue-ish")).unwrap();
    assert_eq!(YafaState::load(&path).unwrap().preferences.preview_fg, None);

    assert_eq!(parse_hex_color(" fa0 "), Some([0xFF, 0xAA, 0, 255]));
    assert_eq!(parse_hex_color("#12345"), None);
    assert_eq!(parse_hex_color("#ä2345"), None);
}
